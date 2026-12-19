//! Read tools: document info, text, search, view state, annotations, form fields, and renders.

use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;
use iced::futures::channel::oneshot;
use prev::bg::spawn;
use prev::control::{Error, code};
use prev::image::window::{ImageWindow, Pixels};
use prev::markdown::MarkdownWindow;
use prev::pdf::viewer::PdfViewer;
use prev_pdf::annotation::{self, Annotation, FieldKind, TextMarkup};
use prev_pdf::engine::{LinkTarget, OutlineItem, PageDisplay, page_pixels};
use prev_pdf::geometry::{PixelRect, Quad, Rect, Size as PageSize};
use prev_pdf::worker::DocumentHandle;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Answer, DocId, Kind, On, Output, Tool, tool, window_schema};
use crate::app::{Content, Message, Prev};

const MAX_SIDE: u32 = 4096;
const SUMMARY_OUTLINE: usize = 12;
const SUMMARY_TEXT: usize = 500;

pub(super) fn tools() -> Vec<Tool> {
    vec![
        tool(
            "document_info",
            "Document information",
            Kind::Read,
            "Describes what a window shows. For a PDF: its pages, their sizes in points, page \
             labels, title, metadata and outline. For an image: its size, frames and the other \
             images in the window. For Markdown: its words and lines.",
            || window_schema(&[], &[]),
            document_info,
        ),
        tool(
            "page_text",
            "Read page text",
            Kind::Read,
            "Gives the text of one PDF page as lines, each with its box [x0, y0, x1, y1] in \
             points from the page's top-left corner, for placing markup. For a Markdown window, \
             gives the whole Markdown source. Images have no text: use render_image.",
            || {
                window_schema(
                    &[(
                        "page",
                        "integer",
                        "The page, from 1; the page in view if left out.",
                    )],
                    &[],
                )
            },
            page_text,
        ),
        tool(
            "search",
            "Search text",
            Kind::Read,
            "Finds text in a PDF, ignoring case: each match's page, box in points and the line \
             it is on. In a Markdown window, finds the lines that contain it.",
            || {
                window_schema(
                    &[
                        ("query", "string", "The text to find."),
                        (
                            "max_matches",
                            "integer",
                            "How many matches to give at most; 50 if left out.",
                        ),
                    ],
                    &["query"],
                )
            },
            search,
        ),
        tool(
            "current_view",
            "Current view",
            Kind::Read,
            "Says what the user sees in a window: for a PDF the page in view, the pages on \
             screen, the zoom, the view mode and any selected text; for images which image is \
             shown.",
            || window_schema(&[], &[]),
            current_view,
        ),
        tool(
            "list_annotations",
            "List annotations",
            Kind::Read,
            "Lists a PDF's annotations, or one page's: highlights, notes, text boxes, shapes, \
             ink, stamps such as signatures, and redactions not yet applied, each with its id, \
             page, box in points, color and text.",
            || {
                window_schema(
                    &[(
                        "page",
                        "integer",
                        "Only this page's, from 1; every page's if left out.",
                    )],
                    &[],
                )
            },
            list_annotations,
        ),
        tool(
            "form_fields",
            "List form fields",
            Kind::Read,
            "Lists a PDF's form fields: each one's id, name, type, value, choices and box in \
             points, and whether it is read-only.",
            || window_schema(&[], &[]),
            form_fields,
        ),
        tool(
            "render_page",
            "Picture of a page",
            Kind::Read,
            "Draws one PDF page, with its annotations, as a PNG, for looking at it.",
            || {
                window_schema(
                    &[
                        (
                            "page",
                            "integer",
                            "The page, from 1; the page in view if left out.",
                        ),
                        (
                            "width",
                            "integer",
                            "The picture's width in pixels, up to 4096; 1024 if left out.",
                        ),
                    ],
                    &[],
                )
            },
            render_page,
        ),
        tool(
            "render_image",
            "Picture of the image",
            Kind::Read,
            "Draws the image a window shows, with the edits and markup made so far, as a PNG \
             scaled down to fit, for looking at it.",
            || {
                window_schema(
                    &[(
                        "max_side",
                        "integer",
                        "The picture's longer side in pixels, up to 4096; 1024 if left out.",
                    )],
                    &[],
                )
            },
            render_image,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnPage {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    query: String,
    max_matches: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderPage {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    page: Option<usize>,
    width: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderImage {
    #[serde(rename = "window")]
    doc: Option<DocId>,
    max_side: Option<u32>,
}

pub enum Shown<'a> {
    Start,
    Pdf(&'a PdfViewer),
    Image(&'a ImageWindow),
    Markdown(&'a MarkdownWindow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    Start,
    Pdf,
    Image,
    Markdown,
}

pub(super) fn shows(app: &Prev, id: DocId) -> Shows {
    match app.shown(Some(id)) {
        Ok((_, Shown::Pdf(_))) => Shows::Pdf,
        Ok((_, Shown::Image(_))) => Shows::Image,
        Ok((_, Shown::Markdown(_))) => Shows::Markdown,
        Ok((_, Shown::Start)) | Err(_) => Shows::Start,
    }
}

pub(super) fn summary(app: &Prev, id: DocId) -> Option<String> {
    match app.shown(Some(id)).ok()?.1 {
        Shown::Start => None,
        Shown::Pdf(viewer) => {
            let mut out = format!("It has {} pages.", viewer.page_count());
            let outline: Vec<String> = viewer
                .info
                .outline
                .iter()
                .take(SUMMARY_OUTLINE)
                .filter_map(|item| {
                    let page = match item.target {
                        Some(LinkTarget::Page { index, .. }) => format!(" (page {})", index + 1),
                        _ => String::new(),
                    };
                    let title = shortened(item.title.trim(), 60);
                    (!title.is_empty()).then(|| format!("{title}{page}"))
                })
                .collect();
            if !outline.is_empty() {
                let more = if viewer.info.outline.len() > SUMMARY_OUTLINE {
                    "; more in document_info"
                } else {
                    ""
                };
                out.push_str(&format!(
                    " Its outline: {}{more}. The outline is enough to say where most topics are; \
                     search for the rest.",
                    outline.join("; ")
                ));
            }
            Some(out)
        }
        Shown::Image(images) => {
            let image = images.shown_image()?;
            let mut out = format!("It is {} by {} pixels", image.width, image.height);
            if image.count > 1 {
                out.push_str(&format!(", one of {} images in the window", image.count));
            }
            out.push('.');
            Some(out)
        }
        Shown::Markdown(md) => {
            let (words, lines) = md.counts();
            Some(format!("It has {words} words on {lines} lines."))
        }
    }
}

pub fn view_note(app: &Prev, id: DocId) -> Option<String> {
    match app.shown(Some(id)).ok()?.1 {
        Shown::Pdf(viewer) => {
            let mut note = format!(
                "Page {} of {} is in view.",
                viewer.assistant_page() + 1,
                viewer.page_count()
            );
            if let Some(text) = viewer.selected_text().filter(|t| !t.trim().is_empty()) {
                note.push_str(&format!(
                    " Selected: \"{}\".",
                    shortened(text.trim(), SUMMARY_TEXT)
                ));
            }
            Some(note)
        }
        Shown::Image(images) => {
            let img = images.shown_image()?;
            (img.count > 1).then(|| format!("Image {} of {} is shown.", img.index + 1, img.count))
        }
        Shown::Markdown(_) | Shown::Start => None,
    }
}

fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let cut: String = text.chars().take(most).collect();
    format!("{}…", cut.trim_end())
}

pub(super) fn invalid(msg: impl Into<String>) -> Error {
    Error::new(code::INVALID_PARAMS, msg)
}

pub(super) fn failed(msg: impl std::fmt::Display) -> Error {
    Error::new(code::INTERNAL_ERROR, msg.to_string())
}

pub(super) fn not_for(app: &Prev, window: DocId, shows: &str, tool: &str) -> Error {
    invalid(format!(
        "Window {} shows {shows}; {tool} does not apply to it.",
        app.doc_window_number(window)
    ))
}

impl Prev {
    pub(super) fn shown(&self, window: Option<DocId>) -> Result<(DocId, Shown<'_>), Error> {
        let id = self.tool_doc(window)?;
        let shown = match &self.tab(id).unwrap().content {
            Content::Start(_) => Shown::Start,
            Content::Document(doc) => {
                if let Some(pdf) = &doc.pdf {
                    Shown::Pdf(pdf.viewer().ok_or_else(|| {
                        invalid(format!(
                            "Window {}'s PDF is not open yet, or waits for its password.",
                            self.doc_window_number(id)
                        ))
                    })?)
                } else if let Some(images) = &doc.images {
                    Shown::Image(images)
                } else if let Some(markdown) = &doc.markdown {
                    Shown::Markdown(markdown)
                } else {
                    return Err(invalid(format!(
                        "Window {} could not open {}.",
                        self.doc_window_number(id),
                        doc.path.display()
                    )));
                }
            }
        };
        Ok((id, shown))
    }

    pub(super) fn shown_pdf(&self, window: Option<DocId>, tool: &str) -> Result<&PdfViewer, Error> {
        match self.shown(window)? {
            (_, Shown::Pdf(viewer)) => Ok(viewer),
            (id, shown) => Err(not_for(self, id, shown.what(), tool)),
        }
    }

    pub fn shown_path(&self, id: DocId) -> Option<PathBuf> {
        match &self.tab(id)?.content {
            Content::Document(doc) => Some(doc.shown_path().to_owned()),
            Content::Start(_) => None,
        }
    }
}

impl Shown<'_> {
    pub(super) fn what(&self) -> &'static str {
        match self {
            Shown::Start => "no file",
            Shown::Pdf(_) => "a PDF",
            Shown::Image(_) => "an image",
            Shown::Markdown(_) => "a Markdown file",
        }
    }
}

pub(super) fn page_num(page: usize, count: usize) -> Result<usize, Error> {
    (1..=count)
        .contains(&page)
        .then(|| page - 1)
        .ok_or_else(|| {
            invalid(format!(
                "Page {page} is not in the document, which has {count} pages."
            ))
        })
}

fn page_index(viewer: &PdfViewer, page: Option<usize>) -> Result<usize, Error> {
    match page {
        None => Ok(viewer
            .assistant_page()
            .min(viewer.page_count().saturating_sub(1))),
        Some(page) => page_num(page, viewer.page_count()),
    }
}

fn tenth(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

fn rect(r: Rect) -> Value {
    json!([tenth(r.x0), tenth(r.y0), tenth(r.x1), tenth(r.y1)])
}

fn hex(c: annotation::Rgb) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.red), b(c.green), b(c.blue))
}

pub(super) async fn answered<T>(
    rx: oneshot::Receiver<prev_pdf::engine::Result<T>>,
) -> Result<T, Error> {
    rx.await
        .map_err(|_| failed("the document closed"))?
        .map_err(failed)
}

pub(super) async fn display(
    handle: &DocumentHandle,
    page: usize,
) -> Result<Arc<dyn PageDisplay>, Error> {
    answered(handle.display(page)).await
}

pub(super) async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    spawn(work).await.map_err(|_| failed("the work stopped"))
}

fn read_markdown(
    app: &Prev,
    id: DocId,
    answer: &Answer,
    transform: impl FnOnce(String) -> Output + Send + 'static,
) -> Result<Task<Message>, Error> {
    let path = app
        .shown_path(id)
        .ok_or_else(|| failed("the window has no file"))?;
    answer.later_future(async move {
        let text = off_thread(move || std::fs::read_to_string(&path))
            .await?
            .map_err(failed)?;
        Ok(transform(text))
    })
}

fn render_pdf_png(
    handle: DocumentHandle,
    page: usize,
    size: PageSize,
    scale: f32,
    err_msg: &'static str,
    note: impl FnOnce(u32, u32) -> String + Send + 'static,
    answer: &Answer,
) -> Result<Task<Message>, Error> {
    answer.later_future(async move {
        let display = display(&handle, page).await?;
        let (width, height) = page_pixels(size, scale);
        let png = off_thread(move || {
            let bitmap = display.render(
                scale,
                PixelRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
            )?;
            Ok::<_, prev_pdf::engine::Error>(prev::drag::png(&bitmap))
        })
        .await?
        .map_err(failed)?
        .ok_or_else(|| failed(err_msg))?;
        Ok(Output::Png(png, note(width, height)))
    })
}

fn document_info(app: &mut Prev, input: On, answer: &Answer) -> Result<Task<Message>, Error> {
    let (id, shown) = app.shown(input.doc)?;
    let file = app.shown_path(id).map(|p| p.display().to_string());
    let window = app.doc_window_number(id);
    match shown {
        Shown::Start => answer.ok(Output::Json(json!({ "window": window, "kind": "start" }))),
        Shown::Markdown(md) => {
            let (words, lines) = md.counts();
            answer.ok(Output::Json(json!({
                "window": window, "kind": "markdown", "file": file, "words": words, "lines": lines,
            })))
        }
        Shown::Image(images) => {
            let image = images
                .shown_image()
                .ok_or_else(|| invalid("The image is still loading."))?;
            let files: Vec<String> = images.paths().map(|p| p.display().to_string()).collect();
            answer.ok(Output::Json(json!({
                "window": window,
                "kind": if matches!(image.pixels, Pixels::Svg(_)) { "svg" } else { "image" },
                "file": file, "width": image.width, "height": image.height, "frames": image.frames,
                "image": image.index + 1, "images": image.count, "files": files,
            })))
        }
        Shown::Pdf(viewer) => {
            let (info, handle) = (viewer.info.clone(), viewer.handle.clone());
            answer.later_future(async move {
                let metadata = handle
                    .metadata()
                    .await
                    .map_err(|_| failed("the document closed"))?;
                let outline = answered(handle.outline()).await.unwrap_or_default();
                let sizes: Vec<Value> = info
                    .page_sizes
                    .iter()
                    .map(|s| json!([tenth(s.width), tenth(s.height)]))
                    .collect();
                let mut result = json!({
                    "window": window, "kind": "pdf", "file": file, "pages": info.page_sizes.len(),
                });
                if sizes.windows(2).all(|p| p[0] == p[1]) {
                    result["page_size"] = sizes.first().cloned().unwrap_or(Value::Null);
                } else {
                    result["page_sizes"] = Value::Array(sizes);
                }
                if info.page_labels.iter().any(Option::is_some) {
                    result["page_labels"] = json!(info.page_labels);
                }
                result["metadata"] = [
                    ("title", &metadata.title),
                    ("author", &metadata.author),
                    ("subject", &metadata.subject),
                    ("keywords", &metadata.keywords),
                    ("creator", &metadata.creator),
                    ("producer", &metadata.producer),
                    ("created", &metadata.created),
                    ("modified", &metadata.modified),
                    ("format", &metadata.format),
                    ("encryption", &metadata.encryption),
                ]
                .into_iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .map(|(k, v)| (k.to_owned(), json!(v)))
                .collect::<serde_json::Map<_, _>>()
                .into();
                if !outline.is_empty() {
                    result["outline"] = outline_json(&outline);
                }
                Ok(Output::Json(result))
            })
        }
    }
}

pub fn outline_json(items: &[OutlineItem]) -> Value {
    items
        .iter()
        .map(|item| {
            let mut entry = json!({ "title": item.title });
            if let Some(LinkTarget::Page { index, .. }) = item.target {
                entry["page"] = json!(index + 1);
            }
            if !item.children.is_empty() {
                entry["children"] = outline_json(&item.children);
            }
            entry
        })
        .collect()
}

fn page_text(app: &mut Prev, input: OnPage, answer: &Answer) -> Result<Task<Message>, Error> {
    let (id, shown) = app.shown(input.doc)?;
    match shown {
        Shown::Markdown(_) => read_markdown(app, id, answer, Output::Text),
        Shown::Pdf(viewer) => {
            let page = page_index(viewer, input.page)?;
            let (handle, size) = (viewer.handle.clone(), viewer.info.page_sizes[page]);
            answer.later_future(async move {
                let display = display(&handle, page).await?;
                let layout = off_thread(move || display.text()).await?.map_err(failed)?;
                let lines: Vec<Value> = layout
                    .lines
                    .iter()
                    .map(|line| {
                        let text: String = line.chars.iter().map(|g| g.character).collect();
                        json!({ "text": text, "box": rect(line.bounds) })
                    })
                    .collect();
                Ok(Output::Json(json!({
                    "page": page + 1, "width": tenth(size.width), "height": tenth(size.height), "lines": lines,
                })))
            })
        }
        shown => Err(not_for(app, id, shown.what(), "page_text")),
    }
}

fn line_of(lines: &[prev_pdf::text::TextLine], quad: &Quad) -> Option<String> {
    let center = quad.bounds().center();
    lines
        .iter()
        .find(|line| line.bounds.contains(center))
        .map(|line| line.chars.iter().map(|g| g.character).collect())
}

fn search(app: &mut Prev, input: Search, answer: &Answer) -> Result<Task<Message>, Error> {
    let query = input.query.trim().to_owned();
    if query.is_empty() {
        return Err(invalid("The query is empty."));
    }
    let limit = input.max_matches.unwrap_or(50).max(1);
    let (id, shown) = app.shown(input.doc)?;
    match shown {
        Shown::Markdown(_) => read_markdown(app, id, answer, move |text| {
            let needle = query.to_lowercase();
            let matches: Vec<Value> = text
                .lines()
                .enumerate()
                .filter(|(_, line)| line.to_lowercase().contains(&needle))
                .take(limit)
                .map(|(i, line)| json!({ "line": i + 1, "text": line }))
                .collect();
            Output::Json(json!({ "matches": matches }))
        }),
        Shown::Pdf(viewer) => {
            let (handle, pages) = (viewer.handle.clone(), viewer.page_count());
            answer.later_future(async move {
                let (mut matches, mut more) = (Vec::new(), false);
                'pages: for page in 0..pages {
                    let display = display(&handle, page).await?;
                    let needle = query.clone();
                    let (hits, text) = off_thread(move || {
                        let hits = display.search(&needle)?;
                        let text = (!hits.is_empty()).then(|| display.text()).transpose()?;
                        Ok::<_, prev_pdf::engine::Error>((hits, text))
                    })
                    .await?
                    .map_err(failed)?;
                    for hit in &hits {
                        let Some(quad) = hit.quads.first() else {
                            continue;
                        };
                        if matches.len() == limit {
                            more = true;
                            break 'pages;
                        }
                        let line = text.as_ref().and_then(|t| line_of(&t.lines, quad));
                        matches.push(
                            json!({ "page": page + 1, "box": rect(hit.bounds()), "line": line }),
                        );
                    }
                }
                Ok(Output::Json(json!({ "matches": matches, "more": more })))
            })
        }
        shown => Err(not_for(app, id, shown.what(), "search")),
    }
}

fn current_view(app: &mut Prev, input: On, answer: &Answer) -> Result<Task<Message>, Error> {
    let (id, shown) = app.shown(input.doc)?;
    let mut view = json!({
        "window": app.doc_window_number(id),
        "file": app.shown_path(id).map(|p| p.display().to_string()),
        "focused": app.focused == app.locate(id).map(|(w, _)| w),
    });
    match shown {
        Shown::Pdf(viewer) => {
            let mut visible: Vec<usize> = viewer
                .layout
                .visible_pages(&viewer.view)
                .into_iter()
                .map(|p| p + 1)
                .collect();
            visible.sort_unstable();
            view["page"] = json!(viewer.assistant_page() + 1);
            view["pages"] = json!(viewer.page_count());
            view["visible_pages"] = json!(visible);
            view["zoom_percent"] = json!((viewer.layout.zoom * 100.0).round());
            view["view_mode"] = json!(match viewer.mode {
                prev::pdf::layout::ViewMode::Continuous => "continuous",
                prev::pdf::layout::ViewMode::SinglePage => "single_page",
                prev::pdf::layout::ViewMode::TwoPages => "two_pages",
            });
            if let Some(text) = viewer.selected_text().filter(|t| !t.is_empty()) {
                view["selected_text"] = json!(text);
            }
        }
        Shown::Image(images) => {
            if let Some(image) = images.shown_image() {
                view["image"] = json!(image.index + 1);
                view["images"] = json!(image.count);
            }
        }
        Shown::Markdown(_) | Shown::Start => {}
    }
    answer.ok(Output::Json(view))
}

fn annotation_type(annotation: &Annotation) -> String {
    match &annotation.kind {
        annotation::Kind::Markup { style, .. } => match style {
            TextMarkup::Highlight => "highlight",
            TextMarkup::Underline => "underline",
            TextMarkup::StrikeOut => "strikeout",
            TextMarkup::Squiggly => "squiggly",
        }
        .to_owned(),
        annotation::Kind::Ink(_) => "ink".to_owned(),
        annotation::Kind::Square => "rectangle".to_owned(),
        annotation::Kind::Circle => "ellipse".to_owned(),
        annotation::Kind::Line { .. } => "line".to_owned(),
        annotation::Kind::Polygon(_) => "polygon".to_owned(),
        annotation::Kind::PolyLine(_) => "polyline".to_owned(),
        annotation::Kind::FreeText => "text_box".to_owned(),
        annotation::Kind::Note => "note".to_owned(),
        annotation::Kind::Stamp => "stamp".to_owned(),
        annotation::Kind::Redact => "redaction".to_owned(),
        annotation::Kind::Other(name) => name.to_lowercase(),
    }
}

pub fn annotation_json(page: usize, annotation: &Annotation) -> Value {
    let mut entry = json!({
        "id": annotation.id, "page": page + 1, "type": annotation_type(annotation), "box": rect(annotation.rect),
    });
    if let Some(c) = annotation.style.color {
        entry["color"] = json!(hex(c));
    }
    if let Some(f) = annotation.style.fill {
        entry["fill"] = json!(hex(f));
    }
    if annotation.kind == annotation::Kind::FreeText {
        entry["text_color"] = json!(hex(annotation.style.text_color));
        entry["font_size"] = json!(tenth(annotation.style.font_size));
    }
    if !annotation.contents.is_empty() {
        entry["text"] = json!(annotation.contents);
    }
    if let Some(s) = &annotation.subject {
        entry["subject"] = json!(s);
    }
    if let Some(a) = &annotation.author {
        entry["author"] = json!(a);
    }
    entry
}

fn list_annotations(
    app: &mut Prev,
    input: OnPage,
    answer: &Answer,
) -> Result<Task<Message>, Error> {
    let viewer = app.shown_pdf(input.doc, "list_annotations")?;
    let only = input
        .page
        .map(|p| page_index(viewer, Some(p)))
        .transpose()?;
    let handle = viewer.handle.clone();
    answer.later_future(async move {
        let pages = answered(handle.all_annotations()).await?;
        let annotations: Vec<Value> = pages
            .iter()
            .filter(|(page, _)| only.is_none_or(|o| o == *page))
            .flat_map(|(page, list)| list.iter().map(move |a| annotation_json(*page, a)))
            .collect();
        Ok(Output::Json(json!({ "annotations": annotations })))
    })
}

fn form_fields(app: &mut Prev, input: On, answer: &Answer) -> Result<Task<Message>, Error> {
    let viewer = app.shown_pdf(input.doc, "form_fields")?;
    let (handle, pages) = (viewer.handle.clone(), viewer.page_count());
    answer.later_future(async move {
        let mut fields = Vec::new();
        for page in 0..pages {
            for field in answered(handle.markup(page)).await?.fields {
                let kind = match &field.kind {
                    FieldKind::Text {
                        multiline: true, ..
                    } => "text_multiline",
                    FieldKind::Text { .. } => "text",
                    FieldKind::Checkbox => "checkbox",
                    FieldKind::Radio => "radio",
                    FieldKind::Choice { combo: true, .. } => "dropdown",
                    FieldKind::Choice { .. } => "list",
                    FieldKind::Signature => "signature",
                    FieldKind::Button => "button",
                };
                let mut entry = json!({
                    "id": field.id, "page": page + 1, "name": field.name,
                    "box": rect(field.rect), "value": field.value, "type": kind,
                });
                match &field.kind {
                    FieldKind::Checkbox | FieldKind::Radio => {
                        entry["checked"] = json!(field.is_on())
                    }
                    FieldKind::Choice { options, .. } => {
                        entry["choices"] =
                            json!(options.iter().map(|o| &o.value).collect::<Vec<_>>())
                    }
                    _ => {}
                }
                if field.read_only {
                    entry["read_only"] = json!(true);
                }
                fields.push(entry);
            }
        }
        Ok(Output::Json(json!({ "fields": fields })))
    })
}

fn render_page(app: &mut Prev, input: RenderPage, answer: &Answer) -> Result<Task<Message>, Error> {
    let viewer = app.shown_pdf(input.doc, "render_page")?;
    let page = page_index(viewer, input.page)?;
    let width = input.width.unwrap_or(1024).clamp(16, MAX_SIDE);
    let size = viewer.info.page_sizes[page];
    let scale = (width as f32 / size.width).min(MAX_SIDE as f32 / size.height);
    render_pdf_png(
        viewer.handle.clone(),
        page,
        size,
        scale,
        "the page could not be made into a PNG",
        move |wide, high| {
            format!(
                "Page {}, {} by {} points, drawn {wide} by {high} pixels: {scale:.3} pixels a point.",
                page + 1,
                tenth(size.width),
                tenth(size.height),
            )
        },
        answer,
    )
}

fn render_image(
    app: &mut Prev,
    input: RenderImage,
    answer: &Answer,
) -> Result<Task<Message>, Error> {
    let side = input.max_side.unwrap_or(1024).clamp(16, MAX_SIDE);
    let image = match app.shown(input.doc)? {
        (_, Shown::Image(images)) => {
            if let Some((_, Some(viewer), _)) = images.agent_markup() {
                let size = viewer.info.page_sizes[0];
                let scale = side as f32 / size.width.max(size.height);
                return render_pdf_png(
                    viewer.handle.clone(),
                    0,
                    size,
                    scale,
                    "the markup could not be made into a PNG",
                    |wide, high| format!("The image with its markup, drawn {wide} by {high}."),
                    answer,
                );
            }
            images.shown_image()
        }
        (id, shown) => return Err(not_for(app, id, shown.what(), "render_image")),
    }
    .ok_or_else(|| invalid("The image is still loading."))?;
    let (width, height, pixels) = (image.width, image.height, image.pixels);
    answer.later_future(async move {
        let frame = off_thread(move || pixels.draw(Some(side)))
            .await?
            .map_err(failed)?;
        let (drawn_width, drawn_height) = (frame.width, frame.height);
        let png = off_thread(move || {
            prev_image::encode::encode(&frame, prev_image::encode::SaveFormat::Png)
        })
        .await?
        .map_err(|error| failed(format!("{error:?}")))?;
        Ok(Output::Png(
            png,
            format!(
                "The image, {width} by {height} pixels, drawn {drawn_width} by {drawn_height}."
            ),
        ))
    })
}
