//! Light grading markup tools: highlights and notes, routed through normal Undo and save paths.

use iced::Task;
use prev::control::Error;
use prev::pdf::markup;
use prev::pdf::viewer::PdfViewer;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev::pdf::window as pdf_window;
use prev_pdf::annotation::{Annotation, Kind as AnnotationKind, Rgb, TextMarkup, new_id};
use prev_pdf::geometry::{Point, Quad, Rect};
use prev_pdf::text::TextLayout;
use prev_pdf::worker::DocumentHandle;
use serde::Deserialize;
use serde_json::json;

use super::read::{Shown, display, failed, invalid, off_thread, page_num};
use super::{Answer, DocId, Kind, Output, Tool, tool, window_schema};
use crate::app::{Content, Message, Prev};

pub(super) fn tools() -> Vec<Tool> {
    vec![
        tool(
            "highlight",
            "Highlight text",
            Kind::Markup,
            "Highlights, underlines, strikes out or squiggles text on one PDF page: every \
             place the given text appears there (or one of them, or only whole words), or the \
             text inside a box. It finds the text itself, so no search is needed first. Gives \
             the new annotation's id.",
            || {
                let mut s = window_schema(
                    &[
                        ("page", "integer", "The page, from 1."),
                        (
                            "text",
                            "string",
                            "Text to mark wherever it appears on the page, ignoring case.",
                        ),
                        (
                            "occurrence",
                            "integer",
                            "Which place to mark, from 1, when the text appears more than once; all of them if left out.",
                        ),
                        (
                            "whole_words",
                            "boolean",
                            "Only where the text is whole words, so \"heat\" leaves \"Heatmaster\" alone.",
                        ),
                        (
                            "color",
                            "string",
                            "The color, such as \"#ffdb33\"; the markup bar's color if left out.",
                        ),
                    ],
                    &["page"],
                );
                let props = s["properties"].as_object_mut().unwrap();
                props.insert(
                    "box".into(),
                    json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "Mark the text inside this box [x0, y0, x1, y1] instead." }),
                );
                props.insert(
                    "style".into(),
                    json!({ "type": "string", "enum": ["highlight", "underline", "strikeout", "squiggly"], "description": "highlight if left out." }),
                );
                s
            },
            highlight,
        ),
        tool(
            "add_note",
            "Add a note",
            Kind::Markup,
            "Puts a note, shown as an icon the user opens, at a point of a PDF page.",
            || {
                window_schema(
                    &[
                        ("page", "integer", "The page, from 1."),
                        (
                            "x",
                            "number",
                            "Points from the page's left edge to the note's left edge.",
                        ),
                        (
                            "y",
                            "number",
                            "Points from the page's top edge to the note's bottom edge.",
                        ),
                        ("text", "string", "What the note says."),
                        ("color", "string", "The icon's color; yellow if left out."),
                    ],
                    &["page", "x", "y", "text"],
                )
            },
            add_note,
        ),
    ]
}

#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
enum Style {
    #[default]
    Highlight,
    Underline,
    Strikeout,
    Squiggly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Highlight {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: usize,
    text: Option<String>,
    occurrence: Option<usize>,
    whole_words: Option<bool>,
    #[serde(rename = "box")]
    area: Option<[f32; 4]>,
    style: Option<Style>,
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddNote {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: usize,
    x: f32,
    y: f32,
    text: String,
    color: Option<String>,
}

pub fn color(hex: &str) -> Result<Option<Rgb>, Error> {
    let hex = hex.trim();
    if hex.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let named = match hex.to_ascii_lowercase().as_str() {
        "red" => Some("#e01b24"),
        "orange" => Some("#ff7800"),
        "yellow" => Some("#ffdb33"),
        "green" => Some("#2ec27e"),
        "blue" => Some("#1a5fb4"),
        "purple" => Some("#9141ac"),
        "pink" => Some("#f66151"),
        "brown" => Some("#865e3c"),
        "black" => Some("#000000"),
        "white" => Some("#ffffff"),
        "gray" | "grey" => Some("#77767b"),
        _ => None,
    };
    let digits = named.unwrap_or(hex).trim_start_matches('#');
    let ch = |at: usize| u8::from_str_radix(digits.get(at..at + 2).unwrap_or(""), 16);
    match (digits.len(), ch(0), ch(2), ch(4)) {
        (6, Ok(r), Ok(g), Ok(b)) => Ok(Some(Rgb::from_rgb8(r, g, b))),
        _ => Err(invalid(format!(
            "{hex} is not a color; give one as \"#rrggbb\" or a name such as red or blue."
        ))),
    }
}

pub fn area([x0, y0, x1, y1]: [f32; 4]) -> Rect {
    Rect::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))
}

#[derive(Debug, Clone, Copy)]
pub enum Route {
    /// With the page order the mark's page number belongs to.
    Pdf(u64),
    Image(usize),
}

struct Target<'a> {
    id: DocId,
    viewer: &'a PdfViewer,
    page: usize,
    route: Route,
    unit: f32,
}

impl Prev {
    fn markup_target(
        &self,
        window: Option<DocId>,
        page: usize,
        tool: &str,
    ) -> Result<Target<'_>, Error> {
        let id = self.tool_doc(window)?;
        if let (_, Shown::Image(images)) = self.shown(window)? {
            let (index, viewer, scale) = images.agent_markup().ok_or_else(|| {
                invalid("Open the image's markup bar first, then give positions in image pixels, with page 1.")
            })?;
            let viewer = viewer.ok_or_else(|| invalid("The image's markup is still opening."))?;
            return Ok(Target {
                id,
                viewer,
                page: 0,
                route: Route::Image(index),
                unit: 1.0 / scale,
            });
        }
        let viewer = self.shown_pdf(window, tool)?;
        let route = Route::Pdf(viewer.page_map());
        self.pages_settled(id, route)?;
        let page = page_num(page, viewer.page_count())?;
        Ok(Target {
            id,
            viewer,
            page,
            route,
            unit: 1.0,
        })
    }

    /// Refuses a mark whose page number may now belong to another page. The
    /// viewer would drop it during a page change, so never answer that it was made.
    fn pages_settled(&self, id: DocId, route: Route) -> Result<(), Error> {
        if let Route::Pdf(order) = route {
            let viewer = self.shown_pdf(Some(id), "markup")?;
            if viewer.page_change_pending() || viewer.page_map() != order {
                return Err(invalid(
                    "The pages are changing. Wait for the page change to finish, check the page number, then add this again.",
                ));
            }
            if let Some(Content::Document(document)) = self.tab(id).map(|tab| &tab.content)
                && document.pdf.as_ref().is_some_and(|pdf| pdf.refuses_edits())
            {
                return Err(invalid(prev::fl!("pages-redact-wait")));
            }
        }
        Ok(())
    }

    pub(in crate::app) fn agent_markup(
        &mut self,
        id: DocId,
        route: Route,
        answer: &Answer,
        edits: Vec<AgentEdit>,
        output: Output,
    ) -> Task<Message> {
        if let Err(error) = self
            .require_active_doc(id)
            .and_then(|()| self.pages_settled(id, route))
        {
            answer.send(Err(error));
            return Task::none();
        }
        let tasks: Vec<_> = edits
            .into_iter()
            .map(|edit| {
                let edit = pdf_window::Message::Edit(EditMessage::Agent(Box::new(edit)));
                self.update(match route {
                    Route::Pdf(_) => Message::Pdf(id, edit),
                    Route::Image(index) => {
                        Message::Image(id, prev::image::window::Message::Markup(index, edit))
                    }
                })
            })
            .collect();
        answer.send(Ok(output));
        Task::batch(tasks)
    }
}

async fn page_text(handle: &DocumentHandle, page: usize) -> Result<TextLayout, Error> {
    let display = display(handle, page).await?;
    off_thread(move || display.text()).await?.map_err(failed)
}

/// Every place `text` appears, each with a box for every line it spans.
pub async fn find(
    handle: &DocumentHandle,
    page: usize,
    text: String,
    whole_words: bool,
) -> Result<Vec<Vec<Quad>>, Error> {
    if whole_words {
        let words = find_words(&page_text(handle, page).await?, &text);
        return Ok(words.into_iter().map(|word| vec![word]).collect());
    }
    let display = display(handle, page).await?;
    let hits = off_thread(move || display.search(&text))
        .await?
        .map_err(failed)?;
    Ok(hits.into_iter().map(|hit| hit.quads).collect())
}

/// Compared in lower case, where one letter can be several: İ is an i and a dot.
pub fn find_words(layout: &TextLayout, text: &str) -> Vec<Quad> {
    let wanted: Vec<char> = text.trim().chars().flat_map(char::to_lowercase).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for line in &layout.lines {
        let letters: Vec<(char, usize)> = line
            .chars
            .iter()
            .enumerate()
            .flat_map(|(at, g)| g.character.to_lowercase().map(move |c| (c, at)))
            .collect();
        let ends = |inside: usize, beside: Option<&(char, usize)>| {
            beside
                .is_none_or(|&(_, at)| at != inside && !line.chars[at].character.is_alphanumeric())
        };
        let mut start = 0;
        while start + wanted.len() <= letters.len() {
            let end = start + wanted.len();
            if letters[start..end].iter().map(|(c, _)| c).eq(&wanted)
                && ends(letters[start].1, letters[..start].last())
                && ends(letters[end - 1].1, letters.get(end))
            {
                if let Some(bounds) = line.chars[letters[start].1..=letters[end - 1].1]
                    .iter()
                    .map(|g| g.quad.bounds())
                    .reduce(|a, b| a.union(&b))
                {
                    found.push(Quad::from(bounds));
                }
                start = end;
            } else {
                start += 1;
            }
        }
    }
    found
}

pub fn text_in(layout: &TextLayout, area: Rect) -> (Vec<Quad>, String) {
    let inside = |b: Rect| {
        let mid = (b.x0 + b.x1) / 2.0;
        let covered = b.y1.min(area.y1) - b.y0.max(area.y0);
        (area.x0..=area.x1).contains(&mid) && covered >= b.height() / 3.0
    };
    let (mut quads, mut lines) = (Vec::new(), Vec::new());
    for line in &layout.lines {
        let hit: Vec<_> = line
            .chars
            .iter()
            .filter(|g| inside(g.quad.bounds()))
            .collect();
        let Some(bounds) = hit
            .iter()
            .map(|g| g.quad.bounds())
            .reduce(|a, b| a.union(&b))
        else {
            continue;
        };
        quads.push(Quad::from(bounds));
        lines.push(hit.iter().map(|g| g.character).collect::<String>());
    }
    (quads, lines.join("\n"))
}

fn highlight(app: &mut Prev, input: Highlight, answer: &Answer) -> Result<Task<Message>, Error> {
    let target = app.markup_target(input.doc, input.page, "highlight")?;
    let (style, subject) = match input.style.unwrap_or_default() {
        Style::Highlight => (TextMarkup::Highlight, "Highlight"),
        Style::Underline => (TextMarkup::Underline, "Underline"),
        Style::Strikeout => (TextMarkup::StrikeOut, "Strikethrough"),
        Style::Squiggly => (TextMarkup::Squiggly, "Squiggly"),
    };
    let color = input
        .color
        .as_deref()
        .map(color)
        .transpose()?
        .flatten()
        .unwrap_or_else(|| target.viewer.edit.highlight_color(style));
    if matches!(target.route, Route::Image(_)) {
        return Err(invalid("An image has no text to highlight."));
    }
    if input.text.is_some() == input.area.is_some() {
        return Err(invalid("Give either text or box."));
    }
    let (id, page, route) = (target.id, target.page, target.route);
    let handle = target.viewer.handle.clone();
    let (text, given, occurrence, whole_words) = (
        input.text,
        input.area,
        input.occurrence,
        input.whole_words == Some(true),
    );
    let answer = answer.clone();
    Ok(Task::perform(
        async move {
            let (found, contents) = match (text, given) {
                (Some(text), _) => {
                    let found = find(&handle, page, text.clone(), whole_words).await?;
                    let found = match occurrence {
                        Some(nth) => {
                            let times = found.len();
                            let place = found.into_iter().nth(nth.wrapping_sub(1));
                            vec![place.ok_or_else(|| {
                                invalid(format!(
                                    "\"{text}\" appears {times} times on page {}.",
                                    page + 1
                                ))
                            })?]
                        }
                        None => found,
                    };
                    (found, text)
                }
                (None, Some(box_rect)) => {
                    let (lines, text) = text_in(&page_text(&handle, page).await?, area(box_rect));
                    (lines.into_iter().map(|line| vec![line]).collect(), text)
                }
                (None, None) => unreachable!("checked above"),
            };
            let places = found.len();
            let quads: Vec<Quad> = found.into_iter().flatten().collect();
            if quads.is_empty() {
                return Err(invalid(format!("No text to mark on page {}.", page + 1)));
            }
            let rect = quads
                .iter()
                .map(Quad::bounds)
                .reduce(|a, b| a.union(&b))
                .unwrap_or_default();
            let mut annotation =
                Annotation::new(new_id(), AnnotationKind::Markup { style, quads }, rect);
            annotation.style.color = Some(color);
            annotation.contents = contents;
            annotation.subject = Some(subject.into());
            let output = Output::Json(
                json!({ "ids": [annotation.id.clone()], "page": page + 1, "places": places }),
            );
            Ok((vec![AgentEdit::Add { page, annotation }], output))
        },
        move |result| match result {
            Ok((edits, output)) => Message::ToolMarkup(id, route, answer.clone(), edits, output),
            Err(error) => Message::ToolAnswer(answer.clone(), Err(error)),
        },
    ))
}

fn add_note(app: &mut Prev, input: AddNote, answer: &Answer) -> Result<Task<Message>, Error> {
    let target = app.markup_target(input.doc, input.page, "add_note")?;
    let chosen = input.color.as_deref().map(color).transpose()?.flatten();
    let size = markup::NOTE_SIZE;
    let at = Point::new(input.x * target.unit, input.y * target.unit);
    let sheet = target.viewer.info.page_sizes[target.page];
    if !Rect::new(0.0, 0.0, sheet.width, sheet.height).contains(at) {
        return Err(invalid(format!(
            "Page {} is {} wide and {} high, and x {}, y {} is not on it. The note was not added.",
            target.page + 1,
            (sheet.width / target.unit).round(),
            (sheet.height / target.unit).round(),
            input.x,
            input.y,
        )));
    }
    let rect = Rect::new(at.x, at.y - size, at.x + size, at.y);
    let mut annotation = Annotation::new(new_id(), AnnotationKind::Note, rect);
    annotation.style.color = Some(chosen.unwrap_or_else(|| target.viewer.edit.note_color()));
    annotation.subject = Some("Note".into());
    annotation.contents = input.text;
    let (id, page, route) = (target.id, target.page, target.route);
    let output = Output::Json(json!({ "ids": [annotation.id], "page": page + 1 }));
    Ok(app.agent_markup(
        id,
        route,
        answer,
        vec![AgentEdit::Add { page, annotation }],
        output,
    ))
}
