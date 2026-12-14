//! Portable provider backend.
use super::*;
use std::collections::HashMap;
use std::sync::{Arc, mpsc};

use base64::Engine;
use futures::StreamExt;
use rig_core::DynModel;
use rig_core::completion::message::{
    AssistantContent, DocumentSourceKind, Image, ImageMediaType, Message, ToolResultContent,
    UserContent,
};
use rig_core::completion::{CompletionRequest, ToolDefinition};
use rig_core::error::ProviderError;
use rig_core::operation::Completion;
use rig_core::streaming::{Item, StreamEvent};
impl ModelChoice {
    /// The longest reply to ask for, where rig sets none: Anthropic needs
    /// one in every request, and rig knows the limits of the models it was
    /// released with only.
    fn max_tokens(&self) -> Option<u64> {
        let known = rig_core::providers::anthropic::ANTHROPIC.default_max_tokens(self.model.trim());
        (self.provider == Provider::Anthropic && known.is_none()).then_some(ANTHROPIC_REPLY)
    }

    /// The rig model for this choice, with `key` where the provider needs one.
    fn connect(&self, key: Option<&str>) -> Result<DynModel<Completion>, String> {
        use rig_core::providers::{anthropic, gemini, ollama, openai};
        let key = key.unwrap_or_default().to_owned();
        if self.provider.needs_key() && key.trim().is_empty() {
            return Err("This model needs an API key.".to_owned());
        }
        let address = self
            .address
            .clone()
            .filter(|address| !address.trim().is_empty())
            .or_else(|| self.provider.default_address().map(str::to_owned));
        let model = self.model.trim();
        if model.is_empty() {
            return Err("Give the model's name.".to_owned());
        }
        Ok(match self.provider {
            // A cloud provider takes an address only to be reached
            // another way, as through a proxy or the recorded tests' server.
            Provider::Anthropic => {
                let mut config = anthropic::AnthropicConfig::new(key);
                if let Some(address) = address {
                    config.base_url = address;
                }
                // Each request starts with the same tools and instructions
                // and the conversation so far, so Anthropic reads most of it
                // from its cache, which it does only when asked. The other
                // providers cache a prefix they have seen on their own.
                let mut model = config.client().completion(model);
                model.wire = model.wire.with_automatic_caching();
                model.erase()
            }
            Provider::OpenAi => {
                let mut config = openai::OpenAIConfig::new(key);
                if let Some(address) = address {
                    config.base_url = address;
                }
                config.client().completion(model).erase()
            }
            Provider::Gemini => {
                let mut config = gemini::GeminiConfig::new(key);
                if let Some(address) = address {
                    config.base_url = address;
                }
                config.client().completion(model).erase()
            }
            Provider::Ollama => {
                let mut config = ollama::OllamaConfig::new();
                if let Some(address) = address {
                    config.base_url = address;
                }
                config.client().completion(model).erase()
            }
            // Chat Completions, which compatible servers speak, rather than
            // the Responses API rig picks for OpenAI's own.
            Provider::OpenAiCompatible => {
                let mut config = openai::OpenAIConfig::new(key);
                if let Some(address) = address {
                    config.base_url = address;
                }
                config.client().chat(model).erase()
            }
        })
    }
}
impl Problem {
    pub(super) fn of(error: &ProviderError) -> Problem {
        let response = match error {
            ProviderError::Http(_) => return Problem::Unreachable,
            ProviderError::InvalidAuthentication(_) => return Problem::Key,
            ProviderError::ProviderResponse(response) => response,
            other => return Problem::Other(other.to_string()),
        };
        Self::response(
            response.status.map(|s| s.as_u16()),
            &response.body,
            response.refusal,
        )
    }
}
/// A conversation with a model, on its own thread. Dropping it ends the
/// conversation.
pub struct Chat {
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    /// Wakes a turn under way to stop it.
    stop: Arc<tokio::sync::Notify>,
}

impl Chat {
    /// Starts a conversation with `choice`, which follows `instructions`
    /// and may call `tools`; `on_event` hears everything the chat says,
    /// on the chat's thread.
    pub fn start(
        choice: ModelChoice,
        key: Option<String>,
        instructions: String,
        tools: Vec<ToolSpec>,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Result<Chat, String> {
        let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (started, ready) = mpsc::channel();
        let stop = Arc::new(tokio::sync::Notify::new());
        let stopping = stop.clone();
        std::thread::Builder::new()
            .name("prev-assist".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = started.send(Err(error.to_string()));
                        return;
                    }
                };
                let model = match choice.connect(key.as_deref()) {
                    Ok(model) => model,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let _ = started.send(Ok(()));
                let conversation = Conversation {
                    model,
                    params: choice.request_params(),
                    max_tokens: choice.max_tokens(),
                    vision: choice.vision != Some(false),
                    pictures_in_results: choice.provider != Provider::Ollama,
                    context: choice.context(),
                    last_input: 0,
                    instructions,
                    tools: tools
                        .into_iter()
                        .map(|tool| ToolDefinition {
                            name: tool.name,
                            description: tool.description,
                            parameters: tool.schema,
                        })
                        .collect(),
                    history: Vec::new(),
                    waiting: HashMap::new(),
                };
                runtime.block_on(conversation.run(receiver, stopping, on_event));
            })
            .map_err(|error| error.to_string())?;
        ready
            .recv()
            .map_err(|_| "The assistant stopped.".to_owned())??;
        Ok(Chat { commands, stop })
    }

    /// Goes on with `choice` from the next turn, keeping the conversation.
    pub fn set_model(&self, choice: ModelChoice, key: Option<String>) {
        let _ = self.commands.send(Command::Model(choice, key));
    }

    /// Stops the turn under way, and any tool calls it is waiting for.
    pub fn stop(&self) {
        self.stop.notify_waiters();
        let _ = self.commands.send(Command::Stop);
    }

    /// The user says `text`.
    pub fn say(&self, text: impl Into<String>) {
        let _ = self.commands.send(Command::Say(text.into()));
    }

    /// The results of the tool calls of the last [`Event::ToolCalls`].
    pub fn results(&self, results: Vec<ToolResult>) {
        let _ = self.commands.send(Command::Results(results));
    }
}

/// Sends `choice` one short message, to check its name, address and key.
/// Blocks: call it off the interface thread.
pub fn test(choice: &ModelChoice, key: Option<&str>) -> Result<(), Problem> {
    let model = choice.connect(key).map_err(Problem::Other)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Problem::Other(error.to_string()))?;
    // No small cap on the reply: a reasoning model may think before its
    // OK, and one cut off before it says anything reads as a failure.
    let mut request = CompletionRequest::new(Message::user("Reply with OK."));
    if let Some(tokens) = choice.max_tokens() {
        request = request.max_tokens(tokens);
    }
    // With the chat's own parameters, so Ollama loads the model at the
    // context the chat will use, and does not load it again for it.
    if let Some(params) = choice.request_params() {
        request = request.additional_params(params);
    }
    runtime.block_on(async move {
        let mut tries = 0;
        loop {
            match model.call(request.clone()).await {
                Ok(_) => return Ok(()),
                Err(error) => match Problem::of(&error) {
                    // A new account's first requests often meet a limit
                    // that lifts within seconds: wait once and try again.
                    Problem::RateLimited(_) if tries == 0 => {
                        tries += 1;
                        tokio::time::sleep(RATE_WAIT).await;
                    }
                    problem => return Err(problem),
                },
            }
        }
    })
}

struct Conversation {
    model: DynModel<Completion>,
    params: Option<Value>,
    max_tokens: Option<u64>,
    /// Whether the model gets the tools' pictures.
    vision: bool,
    /// Whether pictures can go in a tool result, which Ollama refuses; there
    /// they follow the results in the same message.
    pictures_in_results: bool,
    /// The model's context, where known, and how much of it the last
    /// request took.
    context: Option<u64>,
    last_input: u64,
    instructions: String,
    tools: Vec<ToolDefinition>,
    history: Vec<Message>,
    /// The tool calls the last turn asked for, by the id prev knows them by.
    waiting: HashMap<String, rig_core::completion::message::ToolCall>,
}

impl Conversation {
    async fn run(
        mut self,
        mut commands: tokio::sync::mpsc::UnboundedReceiver<Command>,
        stop: Arc<tokio::sync::Notify>,
        on_event: impl Fn(Event),
    ) {
        while let Some(command) = commands.recv().await {
            match command {
                Command::Say(text) => {
                    self.answer_waiting();
                    if self.nearly_full() {
                        let stopped = tokio::select! {
                            () = self.compact(&on_event) => false,
                            () = stop.notified() => true,
                        };
                        if stopped {
                            self.history.push(Message::user(text));
                            on_event(Event::Stopped);
                            continue;
                        }
                    }
                    self.history.push(Message::user(text));
                }
                Command::Stop => {
                    self.answer_waiting();
                    continue;
                }
                Command::Model(choice, key) => {
                    match choice.connect(key.as_deref()) {
                        Ok(model) => {
                            self.model = model;
                            self.params = choice.request_params();
                            self.max_tokens = choice.max_tokens();
                            self.vision = choice.vision != Some(false);
                            self.pictures_in_results = choice.provider != Provider::Ollama;
                            self.context = choice.context();
                            self.forget_reasoning();
                        }
                        Err(error) => on_event(Event::Failed(Problem::Other(error))),
                    }
                    continue;
                }
                Command::Results(results) => {
                    let mut pictures = Vec::new();
                    let mut content: Vec<UserContent> = results
                        .into_iter()
                        .filter_map(|result| {
                            let call = self.waiting.remove(&result.id)?;
                            let mut result = result;
                            // Pictures that cannot go in a tool result follow it.
                            if self.vision && !self.pictures_in_results {
                                for part in &mut result.content {
                                    if let Content::Png(png) = part {
                                        pictures.push(std::mem::take(png));
                                        *part = Content::Text(
                                            "(The picture is in the message after the tool \
                                             results.)"
                                                .to_owned(),
                                        );
                                    }
                                }
                            }
                            Some(UserContent::tool_result(
                                call.id,
                                call.function.name,
                                tool_content(result, self.vision),
                            ))
                        })
                        .collect();
                    if content.is_empty() {
                        continue;
                    }
                    if !pictures.is_empty() {
                        content.push(UserContent::text("The pictures the tools gave:"));
                        content.extend(
                            pictures
                                .into_iter()
                                .map(|png| UserContent::Image(png_image(png))),
                        );
                    }
                    self.history.push(Message::User { content });
                }
            }
            tokio::select! {
                () = self.turn(&on_event) => {}
                () = stop.notified() => on_event(Event::Stopped),
            }
        }
    }

    /// Tells the model the tool calls it is still waiting for were
    /// stopped, as every call needs a result before the next message.
    fn answer_waiting(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        let content: Vec<UserContent> = self
            .waiting
            .drain()
            .map(|(_, call)| {
                UserContent::tool_result(
                    call.id,
                    call.function.name,
                    vec![ToolResultContent::text("The user stopped this.")],
                )
            })
            .collect();
        self.history.push(Message::User { content });
    }

    /// With `PREV_ASSIST_LOG` naming a file, adds a line of JSON to it for
    /// each request: what went in, the tokens it took and how many came
    /// from the provider's cache, how long it took and the tools it called,
    /// or whether it was for a summary, to compare one change to the
    /// assistant with another.
    fn log(
        &self,
        usage: &rig_core::completion::Usage,
        took: std::time::Duration,
        calls: &[rig_core::completion::message::ToolCall],
        summary: bool,
    ) {
        log_request(|| {
            serde_json::json!({
                "instructions": self.instructions.len(),
                "tools": serde_json::to_string(&self.tools).map_or(0, |tools| tools.len()),
                "messages": self.history.len(),
                "input_tokens": usage.input_tokens,
                "cached_tokens": usage.cached_input_tokens,
                "cache_written_tokens": usage.cache_creation_input_tokens,
                "output_tokens": usage.output_tokens,
                "seconds": (took.as_secs_f64() * 10.0).round() / 10.0,
                "calls": calls.iter().map(|call| call.function.name.to_string()).collect::<Vec<_>>(),
                "summary": summary,
            })
        });
    }

    /// Drops the last model's reasoning, which only it can read, when
    /// another model takes over.
    fn forget_reasoning(&mut self) {
        self.history.retain_mut(|message| {
            let Message::Assistant { content, .. } = message else {
                return true;
            };
            content.retain(|part| !matches!(part, AssistantContent::Reasoning(_)));
            !content.is_empty()
        });
    }

    /// Asks the model to go on from the history, telling prev what it says.
    async fn turn(&mut self, on_event: &impl Fn(Event)) {
        let mut shortened = false;
        loop {
            match self.attempt(on_event).await {
                Ok(()) => return,
                // Once, with the old results left out, if there are any.
                Err(Problem::ContextTooSmall)
                    if !shortened && shorten_old_results(&mut self.history, 1) =>
                {
                    shortened = true;
                    on_event(Event::Shortened);
                }
                Err(problem) => {
                    on_event(Event::Failed(problem));
                    return;
                }
            }
        }
    }

    /// One request for the turn, telling prev what the model says.
    async fn attempt(&mut self, on_event: &impl Fn(Event)) -> Result<(), Problem> {
        let Some((last, earlier)) = self.history.split_last() else {
            return Ok(());
        };
        let mut request = CompletionRequest::new(last.clone())
            .messages(earlier.to_vec())
            .preamble(self.instructions.clone())
            .tools(self.tools.clone());
        if let Some(params) = &self.params {
            request = request.additional_params(params.clone());
        }
        if let Some(tokens) = self.max_tokens {
            request = request.max_tokens(tokens);
        }
        let started = std::time::Instant::now();
        let mut stream = self
            .model
            .stream(request)
            .map_err(|error| Problem::of(&error))?;
        while let Some(item) = stream.next().await {
            match item.map_err(|error| Problem::of(&error))? {
                Item::Event(StreamEvent::Text { text, .. }) => on_event(Event::Text(text)),
                Item::Event(StreamEvent::Reasoning { text, .. }) => {
                    on_event(Event::Reasoning(text));
                }
                _ => {}
            }
        }
        let response = stream.finish().await.map_err(|error| Problem::of(&error))?;
        let calls: Vec<rig_core::completion::message::ToolCall> =
            response.tool_calls().cloned().collect();
        self.log(&response.usage, started.elapsed(), &calls, false);
        self.last_input = response.usage.input_tokens.unwrap_or(0);
        self.history.push(Message::Assistant {
            id: None,
            content: response.choice.clone(),
        });
        if calls.is_empty() {
            on_event(Event::Done);
            return Ok(());
        }
        let asked = calls
            .into_iter()
            .enumerate()
            .map(|(index, call)| {
                let id = format!("call-{}-{index}", self.history.len());
                let asked = ToolCall {
                    id: id.clone(),
                    name: call.function.name.to_string(),
                    arguments: call.function.arguments.clone(),
                };
                self.waiting.insert(id, call);
                asked
            })
            .collect();
        on_event(Event::ToolCalls(asked));
        Ok(())
    }

    /// Whether the last request took more than [`COMPACT_AT`] of the
    /// model's context, where it is known.
    fn nearly_full(&self) -> bool {
        self.context
            .is_some_and(|context| self.last_input as f64 > context as f64 * COMPACT_AT)
    }

    /// Has the model summarize the conversation before its last turn, and
    /// puts the summary in its place, so the chat goes on within the
    /// model's context; the last turn stays whole, for what the user says
    /// next to follow from it. Leaves out the old long results instead if
    /// no summary comes.
    async fn compact(&mut self, on_event: &impl Fn(Event)) {
        let Some(boundary) = turn_starts(&self.history)
            .last()
            .copied()
            .filter(|&at| at > 0)
        else {
            return;
        };
        on_event(Event::Compacting);
        // The same tools and instructions, and the conversation as it was,
        // so the provider reads them from its cache.
        let mut request = CompletionRequest::new(Message::user(COMPACT_PROMPT))
            .messages(self.history[..boundary].to_vec())
            .preamble(self.instructions.clone())
            .tools(self.tools.clone());
        if let Some(params) = &self.params {
            request = request.additional_params(params.clone());
        }
        if let Some(tokens) = self.max_tokens {
            request = request.max_tokens(tokens);
        }
        let started = std::time::Instant::now();
        let summary = match self.model.call(request).await {
            Ok(response) => {
                self.log(&response.usage, started.elapsed(), &[], true);
                text_of(&response.choice)
            }
            Err(_) => String::new(),
        };
        if summary.trim().is_empty() {
            if shorten_old_results(&mut self.history, 1) {
                on_event(Event::Shortened);
            }
            return;
        }
        let mut kept = self.history.split_off(boundary);
        if let Some(Message::User { content }) = kept.first_mut() {
            content.insert(
                0,
                UserContent::text(format!(
                    "(Our conversation before this was too long to keep, so here is your \
                     summary of it.)\n\n{}",
                    summary.trim()
                )),
            );
        }
        self.history = kept;
        // Not known again until the next request.
        self.last_input = 0;
        on_event(Event::Compacted);
    }
}

/// Where each turn starts: each thing the user said, rather than tool
/// results.
fn turn_starts(history: &[Message]) -> Vec<usize> {
    (0..history.len())
        .filter(|&index| {
            matches!(&history[index], Message::User { content }
                if !content.iter().any(|part| matches!(part, UserContent::ToolResult(_))))
        })
        .collect()
}

/// Leaves out the long tool results and pictures from before the last
/// `keep` turns, so the chat fits the model's context: the model can ask
/// for them again. Returns whether anything was left out.
fn shorten_old_results(history: &mut [Message], keep: usize) -> bool {
    let starts = turn_starts(history);
    let Some(&boundary) = starts
        .len()
        .checked_sub(keep)
        .and_then(|first| starts.get(first))
    else {
        return false;
    };
    let mut shortened = false;
    for message in &mut history[..boundary] {
        let Message::User { content } = message else {
            continue;
        };
        for part in content.iter_mut() {
            match part {
                UserContent::ToolResult(result) if long(&result.content) => {
                    result.content = vec![ToolResultContent::text(format!(
                        "(This {} result was left out to make room; call the tool again if \
                         it is needed.)",
                        result.name
                    ))];
                    shortened = true;
                }
                UserContent::Image(_) => {
                    *part = UserContent::text("(A picture, left out to make room.)");
                    shortened = true;
                }
                _ => {}
            }
        }
    }
    shortened
}

/// Whether a tool result is worth leaving out once it is old: a picture,
/// or more text than [`OLD_RESULT_LIMIT`].
fn long(content: &[ToolResultContent]) -> bool {
    let mut length = 0;
    for part in content {
        match part {
            ToolResultContent::Text(text) => length += text.text().len(),
            ToolResultContent::Image(_) => return true,
            other => length += serde_json::to_string(other).map_or(0, |json| json.len()),
        }
    }
    length > OLD_RESULT_LIMIT
}

/// A PNG as rig sends it on.
fn png_image(png: Vec<u8>) -> Image {
    Image {
        data: DocumentSourceKind::Base64(base64::engine::general_purpose::STANDARD.encode(png)),
        media_type: Some(ImageMediaType::PNG),
        detail: None,
        additional_params: None,
    }
}

/// A tool's result as rig sends it on.
fn tool_content(result: ToolResult, vision: bool) -> Vec<ToolResultContent> {
    let mut content: Vec<ToolResultContent> = result
        .content
        .into_iter()
        .map(|part| match part {
            Content::Text(text) => ToolResultContent::text(text),
            Content::Png(_) if !vision => ToolResultContent::text(
                "(A picture, left out: this model cannot see pictures. Read the text with \
                 page_text or search instead.)",
            ),
            Content::Png(png) => ToolResultContent::Image(png_image(png)),
        })
        .collect();
    if content.is_empty() {
        content.push(ToolResultContent::text(if result.failed {
            "The tool failed."
        } else {
            "Done."
        }));
    }
    content
}

/// Assistant content that is plain text.
fn text_of(content: &[AssistantContent]) -> String {
    content
        .iter()
        .filter_map(|part| match part {
            AssistantContent::Text(text) => Some(text.text()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_http_errors_keep_their_status() {
        let response = rig_core::ProviderResponseError::new(http::StatusCode::UNAUTHORIZED, "{}");
        assert_eq!(
            Problem::of(&ProviderError::ProviderResponse(response)),
            Problem::Key
        );
    }

    #[test]
    fn cloud_models_need_a_key_and_a_name() {
        let choice = |model: &str| ModelChoice {
            provider: Provider::Anthropic,
            model: model.to_owned(),
            address: None,
            context: None,
            vision: None,
        };
        assert!(choice("claude").connect(None).is_err());
        assert!(choice("").connect(Some("key")).is_err());
        assert!(choice("claude").connect(Some("key")).is_ok());
    }

    #[test]
    fn old_long_results_are_left_out() {
        let result = |text: &str| {
            UserContent::tool_result(
                rig_core::completion::message::LocalCallId::new().into(),
                "page_text".try_into().expect("a tool name"),
                vec![ToolResultContent::text(text)],
            )
        };
        let long_text = "word ".repeat(200);
        let mut history = vec![
            Message::user("What is on page 3?"),
            Message::User {
                content: vec![result(&long_text), result("Done.")],
            },
            Message::user("And page 4?"),
            Message::User {
                content: vec![result(&long_text)],
            },
        ];
        assert_eq!(turn_starts(&history), vec![0, 2]);
        // With both turns kept, nothing goes.
        let whole = format!("{history:?}");
        assert!(!shorten_old_results(&mut history, 2));
        assert_eq!(format!("{history:?}"), whole);
        assert!(shorten_old_results(&mut history, 1));
        let texts: Vec<String> = history
            .iter()
            .flat_map(|message| match message {
                Message::User { content } => content
                    .iter()
                    .filter_map(|part| match part {
                        UserContent::ToolResult(result) => match &result.content[0] {
                            ToolResultContent::Text(text) => Some(text.text().to_owned()),
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        // The first turn's long result goes, its short one stays, and the
        // last turn's is kept whole.
        assert!(texts[0].starts_with("(This page_text result was left out"));
        assert_eq!(texts[1], "Done.");
        assert_eq!(texts[2], long_text);
        // Nothing is left to leave out the second time.
        assert!(!shorten_old_results(&mut history, 1));
    }

    #[test]
    fn tool_results_keep_text_and_pictures() {
        let result = ToolResult {
            id: "a".to_owned(),
            content: vec![Content::Text("hi".to_owned()), Content::Png(vec![1, 2, 3])],
            failed: false,
        };
        let content = tool_content(result.clone(), true);
        assert_eq!(content.len(), 2);
        assert!(matches!(&content[1], ToolResultContent::Image(_)));
        // A model that cannot see gets a line in the picture's place.
        let content = tool_content(result, false);
        assert_eq!(content.len(), 2);
        assert!(!matches!(&content[1], ToolResultContent::Image(_)));
        let failed = ToolResult {
            id: "b".to_owned(),
            content: Vec::new(),
            failed: true,
        };
        assert_eq!(tool_content(failed, true).len(), 1);
    }
}
