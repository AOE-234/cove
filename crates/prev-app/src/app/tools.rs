//! Tools for the assistant panel (and optional MCP relay).

use std::future::Future;
use std::path::Path;
use std::sync::LazyLock;

use base64::Engine;
use iced::{Task, window};
use prev::control::{Call, Error, code};
use prev::filetype::FileKind;
use prev_store::settings;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::{Content, DocId, Message, Prev};

pub mod markup;
pub use markup::Route;
pub mod read;
pub mod view;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    View,
    Markup,
    Edit,
    Sign,
    Redact,
    Export,
    Print,
}

impl Kind {
    pub(super) const ALL: [Kind; 8] = [
        Kind::Read,
        Kind::View,
        Kind::Markup,
        Kind::Edit,
        Kind::Sign,
        Kind::Redact,
        Kind::Export,
        Kind::Print,
    ];

    pub(super) fn asks(self, ask: &settings::AskBefore) -> bool {
        match self {
            Kind::Read => ask.reading,
            Kind::View => ask.viewing,
            Kind::Markup => ask.marking_up,
            Kind::Edit => ask.editing,
            Kind::Sign => ask.signing,
            Kind::Redact => ask.redacting,
            Kind::Export => ask.exporting,
            Kind::Print => ask.printing,
        }
    }

    pub(super) fn set_asks(self, ask: &mut settings::AskBefore, asks: bool) {
        *match self {
            Kind::Read => &mut ask.reading,
            Kind::View => &mut ask.viewing,
            Kind::Markup => &mut ask.marking_up,
            Kind::Edit => &mut ask.editing,
            Kind::Sign => &mut ask.signing,
            Kind::Redact => &mut ask.redacting,
            Kind::Export => &mut ask.exporting,
            Kind::Print => &mut ask.printing,
        } = asks;
    }

    #[cfg(feature = "mcp")]
    pub(super) fn is_final(self) -> bool {
        matches!(self, Kind::Sign | Kind::Redact | Kind::Export | Kind::Print)
    }
}

#[derive(Debug, Clone)]
pub enum Output {
    Json(Value),
    Text(String),
    Png(Vec<u8>, String),
}

impl Output {
    pub fn into_result(self) -> Value {
        match self {
            Output::Json(value) => json!({
                "content": [{ "type": "text", "text": value.to_string() }],
                "structuredContent": value,
            }),
            Output::Text(text) => json!({ "content": [{ "type": "text", "text": text }] }),
            Output::Png(png, note) => json!({
                "content": [
                    {
                        "type": "image",
                        "data": base64::engine::general_purpose::STANDARD.encode(png),
                        "mimeType": "image/png",
                    },
                    { "type": "text", "text": note },
                ],
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Answer(Call);

impl Answer {
    pub(super) fn send(&self, result: Result<Output, Error>) {
        self.0.reply(result.map(Output::into_result));
    }

    pub(super) fn ok(&self, output: Output) -> Result<Task<Message>, Error> {
        self.send(Ok(output));
        Ok(Task::none())
    }

    #[cfg(feature = "mcp")]
    pub(super) fn note(&self, message: &str) {
        self.0
            .note(super::agents::WAITING, json!({ "message": message }));
    }

    pub(super) fn later_future(
        &self,
        work: impl Future<Output = Result<Output, Error>> + Send + 'static,
    ) -> Result<Task<Message>, Error> {
        let answer = self.clone();
        Ok(Task::perform(work, move |result| {
            Message::ToolAnswer(answer.clone(), result)
        }))
    }
}

type Run = Box<dyn Fn(&mut Prev, Value, Answer) -> Task<Message> + Send + Sync>;

pub struct Tool {
    pub name: &'static str,
    pub(super) title: &'static str,
    pub(super) kind: Kind,
    description: &'static str,
    pub schema: fn() -> Value,
    run: Run,
}

impl Tool {
    pub(super) fn start(&self, app: &mut Prev, arguments: Value, answer: Answer) -> Task<Message> {
        if let Some(doc) = arguments["window"].as_u64().map(DocId)
            && let Err(error) = app.check_tool_target(doc, self.kind)
        {
            answer.send(Err(error));
            return Task::none();
        }
        (self.run)(app, arguments, answer)
    }
}

/// Builds a compact JSON Schema object from `(name, type, description)` fields.
pub(super) fn obj_schema(fields: &[(&str, &str, &str)], required: &[&str]) -> Value {
    let mut props = Map::new();
    for &(name, ty, desc) in fields {
        props.insert(name.into(), json!({ "type": ty, "description": desc }));
    }
    let mut schema = json!({ "type": "object", "properties": props });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

/// Builds a tool schema accepting optional `window`/`doc` plus typed fields.
pub(super) fn window_schema(fields: &[(&str, &str, &str)], required: &[&str]) -> Value {
    let mut schema = obj_schema(fields, required);
    if let Some(props) = schema["properties"].as_object_mut() {
        props.insert(
            "window".into(),
            json!({ "type": "integer", "description": "The window's number from list_windows; the one in front if left out." }),
        );
        props.insert(
            "doc".into(),
            json!({ "type": "integer", "description": "The document ID from list_windows, as an alternative to window." }),
        );
    }
    schema
}

fn tool<I: DeserializeOwned + 'static>(
    name: &'static str,
    title: &'static str,
    kind: Kind,
    description: &'static str,
    schema: fn() -> Value,
    run: fn(&mut Prev, I, &Answer) -> Result<Task<Message>, Error>,
) -> Tool {
    Tool {
        name,
        title,
        kind,
        description,
        schema,
        run: Box::new(move |app, arguments, answer| {
            let outcome = serde_json::from_value::<I>(arguments)
                .map_err(|e| Error::new(code::INVALID_PARAMS, format!("{name}: {e}")))
                .and_then(|input| run(app, input, &answer));
            match outcome {
                Ok(task) => task,
                Err(error) => {
                    answer.send(Err(error));
                    Task::none()
                }
            }
        }),
    }
}

pub static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let mut tools = vec![tool(
        "list_windows",
        "List windows",
        Kind::Read,
        "Lists each open document with its window number, document ID, tab index, active \
         status, title, kind, file name, size in logical pixels, and window focus. Other \
         tools take the window number as `window` or the document ID as `doc`.",
        || obj_schema(&[], &[]),
        |app, _: Nothing, answer| answer.ok(Output::Json(json!({ "windows": app.window_list() }))),
    )];
    tools.extend(read::tools());
    tools.extend(view::tools());
    tools.extend(markup::tools());
    tools
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct On {
    #[serde(rename = "window")]
    pub(super) doc: Option<DocId>,
}

fn described(tool: &Tool, ask: &settings::AskBefore) -> String {
    if tool.kind.asks(ask) {
        format!(
            "{} prev asks the user to allow it first, in the window it acts on, so the \
             call waits for their answer: tell them to look at prev.",
            tool.description
        )
    } else {
        tool.description.to_owned()
    }
}

pub fn list(ask: &settings::AskBefore) -> Value {
    TOOLS
        .iter()
        .map(|tool| {
            let annotations = if tool.kind == Kind::Read {
                json!({ "readOnlyHint": true })
            } else {
                json!({ "readOnlyHint": false, "destructiveHint": false })
            };
            json!({
                "name": tool.name,
                "title": tool.title,
                "description": described(tool, ask),
                "inputSchema": (tool.schema)(),
                "annotations": annotations,
            })
        })
        .collect()
}

pub fn specs(ask: &settings::AskBefore) -> Vec<prev_assist::ToolSpec> {
    TOOLS
        .iter()
        .map(|tool| prev_assist::ToolSpec {
            name: tool.name.to_owned(),
            description: described(tool, ask),
            schema: (tool.schema)(),
        })
        .collect()
}

pub fn assistant_specs(app: &Prev, id: DocId) -> Vec<prev_assist::ToolSpec> {
    let shows = read::shows(app, id);
    let several = app.windows.len() > 1;
    specs(&settings::AskBefore::never())
        .into_iter()
        .filter(|tool| fits(&tool.name, shows, several))
        .map(|mut tool| {
            if !several && let Some(properties) = tool.schema["properties"].as_object_mut() {
                properties.remove("window");
                properties.remove("doc");
            }
            tool
        })
        .collect()
}

pub fn fits(name: &str, shows: read::Shows, several: bool) -> bool {
    use read::Shows;
    if name == "list_windows" {
        return several;
    }
    const PDF_ONLY: [&str; 7] = [
        "page_text",
        "search",
        "list_annotations",
        "form_fields",
        "render_page",
        "scroll_to",
        "highlight",
    ];
    const MARKDOWN: [&str; 4] = ["document_info", "page_text", "search", "current_view"];
    match shows {
        Shows::Start => true,
        Shows::Pdf => name != "render_image",
        Shows::Image => !PDF_ONLY.contains(&name),
        Shows::Markdown => MARKDOWN.contains(&name),
    }
}

pub(super) fn summary(app: &Prev, id: DocId) -> Option<String> {
    read::summary(app, id)
}

pub fn view_note(app: &Prev, id: DocId) -> Option<String> {
    read::view_note(app, id)
}

pub(super) fn takes_window(name: &str) -> bool {
    find(name).is_some_and(|tool| !(tool.schema)()["properties"]["window"].is_null())
}

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

pub(super) fn bring_forward(id: window::Id) -> Task<Message> {
    window::gain_focus(id)
}

pub fn number(id: window::Id) -> u64 {
    id.to_string().parse().unwrap_or_default()
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

impl Prev {
    #[cfg(feature = "mcp")]
    pub(super) fn run_tool(&mut self, call: Call, agent: String) -> Task<Message> {
        self.run_tool_asking(call, agent, true)
    }

    pub fn run_tool_for_user(&mut self, call: Call, agent: String) -> Task<Message> {
        self.run_tool_asking(call, agent, false)
    }

    fn run_tool_asking(&mut self, call: Call, _agent: String, _outside: bool) -> Task<Message> {
        let name = call.params["name"].as_str().unwrap_or_default().to_owned();
        let mut arguments = match &call.params["arguments"] {
            Value::Null => json!({}),
            arguments => arguments.clone(),
        };
        let Some(tool) = find(&name) else {
            call.reply(Err(Error::new(
                code::INVALID_PARAMS,
                format!("prev has no tool {name}"),
            )));
            return Task::none();
        };
        if takes_window(&name)
            && let Some(fields) = arguments.as_object_mut()
        {
            let doc = match self.resolve_tool_doc(fields, tool.kind) {
                Ok(doc) => doc,
                Err(error) => {
                    call.reply(Err(error));
                    return Task::none();
                }
            };
            fields.insert("window".into(), json!(doc.0));
            #[cfg(feature = "mcp")]
            if _outside && tool.kind.asks(&self.settings.ask_before) {
                return self.ask_to_run(doc, _agent, tool, arguments, Answer(call));
            }
        }
        tool.start(self, arguments, Answer(call))
    }

    fn resolve_tool_doc(
        &self,
        fields: &mut Map<String, Value>,
        kind: Kind,
    ) -> Result<DocId, Error> {
        let selected = fields.remove("doc");
        let window = fields.get("window").filter(|v| !v.is_null());
        let doc = match selected.as_ref().filter(|v| !v.is_null()) {
            Some(v) if window.is_none() => v
                .as_u64()
                .map(DocId)
                .ok_or_else(|| read::invalid("Give a document ID from list_windows.")),
            Some(_) => Err(read::invalid("Give either doc or window.")),
            None => match window {
                Some(v) if !v.is_u64() => {
                    Err(read::invalid("Give a window number from list_windows."))
                }
                _ => self
                    .tool_window(window.and_then(Value::as_u64))
                    .and_then(|id| {
                        self.active(id)
                            .ok_or_else(|| read::invalid("The window closed."))
                    }),
            },
        }?;
        self.check_tool_target(doc, kind)?;
        Ok(doc)
    }

    fn check_tool_target(&self, doc: DocId, kind: Kind) -> Result<(), Error> {
        self.tool_native_window(Some(doc))?;
        if kind != Kind::Read {
            self.require_active_doc(doc)?;
        }
        Ok(())
    }

    pub(super) fn require_active_doc(&self, doc: DocId) -> Result<(), Error> {
        let id = self.tool_native_window(Some(doc))?;
        (self.active(id) == Some(doc))
            .then_some(())
            .ok_or_else(|| read::invalid("Select this document first."))
    }

    fn tool_native_window(&self, doc: Option<DocId>) -> Result<window::Id, Error> {
        doc.and_then(|doc| self.locate(doc))
            .map(|(id, _)| id)
            .ok_or_else(|| read::invalid("The document closed."))
    }

    fn doc_window_number(&self, doc: DocId) -> u64 {
        number(self.locate(doc).expect("live tool target").0)
    }

    fn tool_doc(&self, doc: Option<DocId>) -> Result<DocId, Error> {
        doc.filter(|doc| self.tab(*doc).is_some())
            .ok_or_else(|| read::invalid("The document closed."))
    }

    pub(super) fn tool_window(&self, window: Option<u64>) -> Result<window::Id, Error> {
        let found = match window {
            Some(wanted) => self
                .windows
                .keys()
                .copied()
                .find(|id| number(*id) == wanted),
            None => self
                .focused
                .filter(|id| self.windows.contains_key(id))
                .or_else(|| self.windows.keys().next().copied()),
        };
        found.ok_or_else(|| {
            Error::new(
                code::INVALID_PARAMS,
                match window {
                    Some(wanted) => format!("prev has no window {wanted}; see list_windows"),
                    None => "prev has no window open".to_owned(),
                },
            )
        })
    }

    fn window_list(&self) -> Vec<Value> {
        self.windows
            .iter()
            .flat_map(|(id, w)| w.tabs.iter().enumerate().map(move |(i, t)| (id, w, i, t)))
            .map(|(id, window, index, tab)| {
                let (kind, file) = match &tab.content {
                    Content::Start(_) => ("start", None),
                    Content::Document(super::Document {
                        images: Some(images),
                        ..
                    }) => {
                        let svg = matches!(
                            images.shown_image().map(|img| img.pixels),
                            Some(prev::image::window::Pixels::Svg(_))
                        );
                        (
                            if svg { "svg" } else { "image" },
                            Some(file_name(images.current_path())),
                        )
                    }
                    Content::Document(doc) => {
                        let kind = match &doc.kind {
                            Ok(Some(FileKind::Pdf)) => "pdf",
                            Ok(Some(FileKind::Image(_))) => "image",
                            Ok(Some(FileKind::Svg)) => "svg",
                            Ok(Some(FileKind::Markdown)) => "markdown",
                            Ok(None) | Err(_) => "unreadable",
                        };
                        (kind, Some(file_name(&doc.path)))
                    }
                };
                json!({
                    "window": number(*id), "title": tab.content.title(), "doc": tab.id.0,
                    "index": index, "active": index == window.active, "kind": kind, "file": file,
                    "focused": self.focused == Some(*id),
                    "size": [window.size.width.round(), window.size.height.round()],
                })
            })
            .collect()
    }
}
