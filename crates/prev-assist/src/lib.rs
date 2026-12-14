//! A conversation runs on its own worker. Events stream back to the panel,
//! which executes tools and sends their results to the worker.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{Chat, test};
#[cfg(not(target_os = "macos"))]
mod portable;
#[cfg(not(target_os = "macos"))]
pub use portable::{Chat, test};

mod models;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use models::{
    ModelInfo, billing_page, find_server, friendly_name, key_page, list, server_page,
};

/// Who serves a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    /// A local Ollama, at its address.
    Ollama,
    /// Any server that speaks OpenAI's chat API, at its address.
    OpenAiCompatible,
}

impl Provider {
    pub const ALL: [Provider; 5] = [
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::Gemini,
        Provider::Ollama,
        Provider::OpenAiCompatible,
    ];

    /// Whether the provider needs an API key.
    pub fn needs_key(self) -> bool {
        matches!(
            self,
            Provider::Anthropic | Provider::OpenAi | Provider::Gemini
        )
    }

    /// Whether the provider is reached at an address the user gives.
    /// Whether prev tells the server how much context to keep: Ollama
    /// takes it with each request, while other servers set their own.
    pub fn sets_context(self) -> bool {
        self == Provider::Ollama
    }

    pub fn needs_address(self) -> bool {
        matches!(self, Provider::Ollama | Provider::OpenAiCompatible)
    }

    /// The address used when none is given.
    pub fn default_address(self) -> Option<&'static str> {
        match self {
            Provider::Ollama => Some("http://localhost:11434"),
            Provider::OpenAiCompatible => Some("http://localhost:8080/v1"),
            _ => None,
        }
    }
}

/// A model to chat with: its provider, its name and, for a server the user
/// runs, its address. The key, when one is needed, is kept apart from this,
/// in the system keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ModelChoice {
    pub provider: Provider,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// How much a local model reads at once, in tokens, where its server
    /// takes it from prev: [`DEFAULT_CONTEXT`] when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u32>,
    /// Whether the model sees pictures: `Some(false)` gets the render
    /// tools' text without their pictures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
}

/// The context a local model gets unless Settings gives another, in
/// tokens. Ollama's own default, 4096, is too small for prev's tools, whose
/// definitions alone take about 9000; a larger one costs memory, as the
/// server keeps room for all of it.
pub const DEFAULT_CONTEXT: u32 = 32_768;

/// How long a trial waits before trying again after a rate limit.
const RATE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The longest reply asked of an Anthropic model we do not recognize, in
/// tokens: within every current Claude model's limit.
const ANTHROPIC_REPLY: u64 = 8_192;

/// The context sizes Settings offers.
pub const CONTEXT_SIZES: [u32; 6] = [8_192, 16_384, 32_768, 65_536, 131_072, 262_144];

impl ModelChoice {
    /// The model's context in tokens, where prev knows it: the one Settings
    /// gives, or the one prev gives a local server's model. A cloud
    /// model's is not known, as it differs from model to model, and is
    /// often far more than a chat needs.
    fn context(&self) -> Option<u64> {
        let default = match self.provider {
            Provider::Ollama | Provider::OpenAiCompatible => Some(DEFAULT_CONTEXT),
            _ => None,
        };
        self.context.or(default).map(u64::from)
    }

    /// What the provider needs in each request besides the messages.
    fn request_params(&self) -> Option<Value> {
        match self.provider {
            Provider::Ollama => Some(serde_json::json!({
                "num_ctx": self.context.unwrap_or(DEFAULT_CONTEXT),
            })),
            _ => None,
        }
    }
}
/// API keys, kept in the system's keychain: the Keychain on macOS, the
/// Credential Manager on Windows, and the Secret Service on Linux. Each
/// model's key is under its id, in `service`.
pub mod keys {
    fn entry(service: &str, id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(service, id).map_err(|error| error.to_string())
    }

    pub fn set(service: &str, id: &str, key: &str) -> Result<(), String> {
        entry(service, id)?
            .set_password(key)
            .map_err(|error| error.to_string())
    }

    /// The key kept for `id`, or `None` when there is none.
    pub fn get(service: &str, id: &str) -> Result<Option<String>, String> {
        match entry(service, id)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn delete(service: &str, id: &str) -> Result<(), String> {
        match entry(service, id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// A model name to show as an example for each provider.
pub fn example_model(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "claude-sonnet-5-5",
        Provider::OpenAi => "gpt-5.6",
        Provider::Gemini => "gemini-3.8-flash",
        Provider::Ollama => "qwen3.8",
        Provider::OpenAiCompatible => "local-model",
    }
}

/// A tool the model may call: prev's tool registry, as JSON schemas.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// What a tool gave back.
#[derive(Debug, Clone)]
pub enum Content {
    Text(String),
    Png(Vec<u8>),
}

/// A call the model asks prev to run.
#[derive(Debug, Clone)]
pub struct ToolCall {
    /// Tells this call's result from the others in the same turn.
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// A tool call's result, for the model.
#[derive(Debug, Clone)]
pub struct ToolResult {
    pub id: String,
    pub content: Vec<Content>,
    pub failed: bool,
}

/// What a chat tells prev.
#[derive(Debug, Clone)]
pub enum Event {
    /// More of the model's reply.
    Text(String),
    /// More of what the model thinks before it replies, from models that
    /// reason.
    Reasoning(String),
    /// Tools to run; the chat waits for their results.
    ToolCalls(Vec<ToolCall>),
    /// The model finished its turn.
    Done,
    /// The turn failed; the chat can go on.
    Failed(Problem),
    /// The conversation is near the end of the model's context, so the
    /// model is summarizing its earlier part before it answers.
    Compacting,
    /// The earlier part of the conversation was replaced by its summary.
    Compacted,
    /// The conversation did not fit the model's context, so the long tool
    /// results of its earlier part were left out.
    Shortened,
    /// The user stopped the turn.
    Stopped,
}

/// Why a model did not answer, sorted so prev can say it plainly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The conversation and the tools no longer fit the model's context.
    ContextTooSmall,
    /// The provider turned the API key down.
    Key,
    /// The provider asks to slow down, with what it said: which limit,
    /// and often how long to wait.
    RateLimited(String),
    /// The account has no credit left, or never had any: a new OpenAI or
    /// Anthropic account needs some bought before its key works.
    NoCredit,
    /// The provider has no model by that name.
    NoSuchModel,
    /// The provider's servers are busy or failing.
    Unavailable,
    /// The server could not be reached.
    Unreachable,
    /// The model declined to answer.
    Refused,
    /// Anything else, as the provider or prev put it.
    Other(String),
}

impl Problem {
    fn response(status: Option<u16>, raw: &str, refusal: bool) -> Problem {
        let body = raw.to_lowercase();
        if body.contains("context") && (body.contains("exceed") || body.contains("length"))
            || body.contains("prompt is too long")
            || body.contains("too many tokens")
        {
            return Problem::ContextTooSmall;
        }
        if refusal {
            return Problem::Refused;
        }
        // OpenAI's 429 insufficient_quota, Anthropic's 400 about the
        // credit balance, and anyone's 402.
        if body.contains("insufficient_quota")
            || body.contains("credit balance")
            || body.contains("billing")
            || status == Some(402)
        {
            return Problem::NoCredit;
        }
        match status {
            Some(401 | 403) => Problem::Key,
            Some(429) => Problem::RateLimited(provider_message(raw)),
            Some(404) => Problem::NoSuchModel,
            Some(500..=599) => Problem::Unavailable,
            _ => Problem::Other(provider_message(raw)),
        }
    }
}

/// The message in a provider's error body, which is JSON for most:
/// `{"error":{"message":…}}`, `{"error":"…"}` or `{"message":…}`. The
/// body itself when it is not.
fn provider_message(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return body.trim().to_owned();
    };
    let message = [
        &value["error"]["message"],
        &value["error"],
        &value["message"],
        &value["detail"],
    ]
    .into_iter()
    .find_map(|field| field.as_str());
    match message {
        // Some servers put a JSON body in the message again.
        Some(message) if message.trim_start().starts_with('{') => provider_message(message),
        Some(message) => message.trim().to_owned(),
        None => body.trim().to_owned(),
    }
}

enum Command {
    #[cfg(not(target_os = "macos"))]
    Say(String),
    #[cfg(target_os = "macos")]
    Say(String, Vec<std::sync::Arc<[u8]>>),
    Results(Vec<ToolResult>),
    Model(ModelChoice, Option<String>),
    Stop,
}
/// The share of the model's context the conversation may take before it
/// is summarized.
const COMPACT_AT: f64 = 0.8;

/// What the model is asked for when the conversation is summarized.
const COMPACT_PROMPT: &str = "Our conversation is getting too long for you to read at once, so \
    it will be replaced by your summary of it. Write that summary now, for yourself to go on \
    from: what I asked and what you answered, the pages, figures and short quotes you found, \
    the ids of the annotations you made and what they are, and anything left to do. Leave out \
    tool output that can be read again, and say where it came from instead. Reply with the \
    summary alone, and call no tools.";

/// The longest tool result, in bytes of text, kept when old ones are left
/// out: ids, counts and short answers stay.
const OLD_RESULT_LIMIT: usize = 600;
/// With `PREV_ASSIST_LOG` naming a file, adds a line of JSON to it for
/// each request: what went in, the tokens it took and how many came
/// from the provider's cache, how long it took and the tools it called,
/// or whether it was for a summary, to compare one change to the
/// assistant with another.
fn log_request(line: impl FnOnce() -> Value) {
    use std::io::Write;
    let Some(path) = std::env::var_os("PREV_ASSIST_LOG") else {
        return;
    };
    let line = line();
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_round_trip_through_settings() {
        let choice = ModelChoice {
            provider: Provider::Ollama,
            model: "qwen3.8".to_owned(),
            address: Some("http://localhost:11434".to_owned()),
            context: None,
            vision: None,
        };
        let text = serde_json::to_string(&choice).unwrap();
        assert!(text.contains("\"ollama\""), "{text}");
        assert_eq!(serde_json::from_str::<ModelChoice>(&text).unwrap(), choice);
    }

    #[test]
    fn only_ollama_gets_a_context_size() {
        let mut choice = ModelChoice {
            provider: Provider::Ollama,
            model: "qwen3.8".to_owned(),
            address: None,
            context: None,
            vision: None,
        };
        assert_eq!(
            choice.request_params(),
            Some(serde_json::json!({ "num_ctx": DEFAULT_CONTEXT }))
        );
        choice.context = Some(131_072);
        assert_eq!(
            choice.request_params(),
            Some(serde_json::json!({ "num_ctx": 131_072 }))
        );
        choice.provider = Provider::OpenAiCompatible;
        assert_eq!(choice.request_params(), None);
    }

    #[test]
    fn provider_errors_become_plain_problems() {
        let reply = |status, body: &str| Problem::response(Some(status), body, false);
        // Ollama's, as prev met it.
        let ollama = r#"{"error":"{\"error\":{\"code\":400,\"message\":\"request (9177 tokens) exceeds the available context size (4096 tokens), try increasing it\",\"type\":\"exceed_context_size_error\"}}"}"#;
        assert_eq!(reply(400, ollama), Problem::ContextTooSmall);
        assert_eq!(
            reply(
                400,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#
            ),
            Problem::ContextTooSmall
        );
        assert_eq!(reply(401, "{}"), Problem::Key);
        let limited = r#"{"error":{"message":"Rate limit reached for gpt-6.1-sol on requests per min (RPM): Limit 3, Used 3. Please try again in 20s.","type":"requests","code":"rate_limit_exceeded"}}"#;
        assert_eq!(
            reply(429, limited),
            Problem::RateLimited(
                "Rate limit reached for gpt-6.1-sol on requests per min (RPM): Limit 3, Used 3. \
                 Please try again in 20s."
                    .to_owned()
            )
        );
        // OpenAI's new accounts, before any credit is bought.
        let quota = r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.","type":"insufficient_quota","code":"insufficient_quota"}}"#;
        assert_eq!(reply(429, quota), Problem::NoCredit);
        let anthropic = r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API."}}"#;
        assert_eq!(reply(400, anthropic), Problem::NoCredit);
        assert_eq!(
            reply(404, r#"{"error":"model 'qwen9' not found"}"#),
            Problem::NoSuchModel
        );
        assert_eq!(reply(529, "{}"), Problem::Unavailable);
        assert_eq!(
            reply(400, r#"{"error":{"message":"Bad tool schema"}}"#),
            Problem::Other("Bad tool schema".to_owned())
        );
        assert_eq!(
            reply(400, r#"{"error":"{\"error\":{\"message\":\"Nested\"}}"}"#),
            Problem::Other("Nested".to_owned())
        );
        assert_eq!(
            reply(400, "plain words"),
            Problem::Other("plain words".to_owned())
        );
    }

    #[test]
    fn only_a_known_context_is_counted() {
        let choice = |provider, context| ModelChoice {
            provider,
            model: "m".to_owned(),
            address: None,
            context,
            vision: None,
        };
        assert_eq!(
            choice(Provider::Ollama, None).context(),
            Some(u64::from(DEFAULT_CONTEXT))
        );
        assert_eq!(choice(Provider::Anthropic, None).context(), None);
        assert_eq!(choice(Provider::OpenAi, Some(9_000)).context(), Some(9_000));
    }
}
