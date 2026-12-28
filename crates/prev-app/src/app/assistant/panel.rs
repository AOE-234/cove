//! The assistant panel: a window's chat with the model in use, on the right.

use std::collections::VecDeque;

use base64::Engine;
use iced::widget::{
    Id, column, container, image, markdown, operation, row, space, text, text_input,
};
use iced::{Center, Element, Fill, Length, Padding, Task};
use prev::control::{Call, Error};
use prev::ui::button::Kind;
use prev::ui::reading as bar;
use prev::ui::resize::{self, Drag, Width};
use prev::ui::{self, Icon, Type, component, style};
use prev_assist::{Chat, Content, Event, ToolCall, ToolResult};
use serde_json::{Value, json};

use super::super::{DocId, Message, Prev, tools};
use super::{AssistantModel, choice_of, key_of, shown_name};
use crate::External;

const WIDTH: Width = Width::new(380.0, 320.0, 640.0);
const PICTURE_WIDTH: f32 = 300.0;
const COMPACTING: &str = "compacting";

/// What the model is told about prev and the panel.
pub const INSTRUCTIONS: &str = "You are the assistant in prev, a PDF, image and Markdown viewer, \
chatting with the user in a panel beside their file. Use the tools to look at the file, navigate, \
and add notes or highlights; they act on the user's window unless you give another window's number, \
so you need list_windows only when the user speaks of other windows. You get only what you ask for, \
so read the file with page_text, search or render_page before you answer about it. Positions on PDF \
pages are in points from the page's top-left corner, with y growing down; on an image's markup, in \
image pixels. Every note or highlight saves by itself and is one step of Undo. Answer briefly, in \
the user's language; you may use Markdown.";

#[derive(Debug, Clone)]
pub enum Heard {
    Chat(u64, Event),
    Tool(u64, u64, String, Result<Value, Error>),
}

#[derive(Debug, Clone)]
pub enum PanelMessage {
    Input(String),
    DraftEdit(iced::widget::text_editor::Action),
    Send,
    Stop,
    NewChat,
    Model(String),
    Menu(bool),
    Keyed(u64, String, Result<Option<String>, String>),
    Switched(u64, String, Result<Option<String>, String>),
    Link(markdown::Uri),
    ToggleReasoning(usize),
    OpenSettings,
    Resized(Drag),
}

pub enum Entry {
    User(String),
    Reasoning {
        text: String,
        done: bool,
        open: bool,
    },
    Reply(Box<markdown::Content>),
    Tool {
        id: String,
        title: String,
        state: ToolState,
        picture: Option<image::Handle>,
    },
    Note(String),
    Problem(String),
}

pub enum ToolState {
    Waiting,
    Running,
    Done,
    Failed(String),
}

pub struct Panel {
    pub open: bool,
    menu_open: bool,
    input_id: Id,
    pub entries: Vec<Entry>,
    pub input: String,
    pub captured: bool,
    pub editor: Option<iced::widget::text_editor::Content>,
    pub attachments: Vec<(String, std::sync::Arc<[u8]>)>,
    unsent_images: Vec<std::sync::Arc<[u8]>>,
    pub chat: Option<Chat>,
    model: Option<String>,
    /// The model chosen for this chat while its key is being read. Until
    /// then the chat, its name and its questions stay with `model`.
    switching: Option<String>,
    chat_number: u64,
    turn: u64,
    pending_stops: usize,
    pub busy: bool,
    pub unsent: Option<String>,
    calls: VecDeque<ToolCall>,
    results: Vec<ToolResult>,
    pub running: bool,
    width: Width,
    typing: std::cell::Cell<bool>,
}

impl prev::memory_budget::Cache for Panel {
    fn inventory(&self, pictures: &mut prev::memory_budget::Inventory, _: bool) {
        for entry in &self.entries {
            if let Entry::Tool {
                picture: Some(handle),
                ..
            } = entry
            {
                pictures.keep(handle);
            }
        }
    }

    fn release(&mut self, _: &std::collections::HashSet<iced::advanced::image::Id>) {}
}

impl Panel {
    #[cfg(headless)]
    pub fn draft_for_test(&self) -> (&str, bool) {
        (
            &self.input,
            self.chat.is_none() && self.unsent.is_none() && self.entries.is_empty(),
        )
    }

    pub fn insert_draft(&mut self, mut draft: prev::ask::Draft) {
        if !self.input.is_empty() {
            self.input.push_str("\n\n");
        }
        if let Some(image) = draft.image {
            let (mut n, original) = (1, draft.text.clone());
            while self.input.contains(&draft.text) {
                n += 1;
                draft.text = format!("{original} ({n})");
            }
            self.attachments
                .push((draft.text.clone(), image.into_png()));
        }
        self.captured = true;
        self.input.push_str(&draft.text);
        self.editor = if self.input.contains('\n') || self.input.chars().count() > 48 {
            use iced::widget::text_editor::{Action, Content, Motion};
            let mut content = Content::with_text(&self.input);
            content.perform(Action::Move(Motion::DocumentEnd));
            Some(content)
        } else {
            None
        };
    }

    pub fn new(model: Option<String>) -> Self {
        Self {
            open: true,
            menu_open: false,
            input_id: Id::unique(),
            entries: Vec::new(),
            input: String::new(),
            captured: false,
            editor: None,
            attachments: Vec::new(),
            unsent_images: Vec::new(),
            chat: None,
            model,
            switching: None,
            chat_number: 0,
            turn: 0,
            pending_stops: 0,
            busy: false,
            unsent: None,
            calls: VecDeque::new(),
            results: Vec::new(),
            running: false,
            width: WIDTH,
            typing: Default::default(),
        }
    }

    pub fn typing(&self) -> bool {
        self.open && self.typing.get()
    }

    fn send_to(&mut self, chat: &Chat, said: String) {
        chat.say_with_images(said, std::mem::take(&mut self.unsent_images));
    }

    fn tool_entry_mut(
        &mut self,
        call: &str,
    ) -> Option<(&mut ToolState, &mut Option<image::Handle>)> {
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Tool {
                id, state, picture, ..
            } if id == call => Some((state, picture)),
            _ => None,
        })
    }
}

mod conversation;
#[cfg(test)]
mod tests;
mod view;

pub fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or(inner),
        None => authority.split(':').next().unwrap_or(authority),
    }
}

pub fn is_local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0") || host.ends_with(".localhost")
}

fn tail(text: &str, chars: usize) -> &str {
    let count = text.chars().count();
    if count <= chars {
        return text;
    }
    let start = text
        .char_indices()
        .nth(count - chars)
        .map_or(0, |(index, _)| index);
    let rest = &text[start..];
    rest.find(char::is_whitespace)
        .map_or(rest, |space| &rest[space..])
}

pub fn picture(png: &[u8]) -> Option<image::Handle> {
    let decoded = ::image::load_from_memory_with_format(png, ::image::ImageFormat::Png).ok()?;
    let decoded = if decoded.width() as f32 > PICTURE_WIDTH {
        decoded.resize(
            PICTURE_WIDTH as u32,
            u32::MAX,
            ::image::imageops::FilterType::Triangle,
        )
    } else {
        decoded
    };
    let rgba = decoded.into_rgba8();
    Some(image::Handle::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}

pub fn tool_result(id: String, outcome: Result<Value, Error>) -> ToolResult {
    match outcome {
        Ok(result) => {
            let content = result["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|part| match part["type"].as_str()? {
                    "text" => Some(Content::Text(part["text"].as_str()?.to_owned())),
                    "image" => base64::engine::general_purpose::STANDARD
                        .decode(part["data"].as_str()?)
                        .ok()
                        .map(Content::Png),
                    _ => None,
                })
                .collect();
            ToolResult {
                id,
                content,
                failed: result["isError"].as_bool().unwrap_or(false),
            }
        }
        Err(error) => ToolResult {
            id,
            content: vec![Content::Text(error.message)],
            failed: true,
        },
    }
}
