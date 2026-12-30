//! Markup and form editing in the viewer: tools turn presses and drags into
//! annotations, the select tool moves and resizes them, and every change
//! goes to the document thread and into the undo history.

mod agent_edits;
mod draft_lift;
mod forms;
mod history_updates;
mod pointer;
mod refused;
mod text_field;
mod text_marks;
mod transfer;
mod types;

pub(in crate::pdf) use text_marks::PAGES_CHANGING;
pub use types::{AgentEdit, EditMessage, StyleChange};

use std::collections::HashMap;
use std::sync::Arc;

use iced::Task;
use iced::advanced::image::Allocation;
use iced::widget::image::Handle as ImageHandle;
use iced::widget::text_editor;
use prev_pdf::annotation::{
    Align, Annotation, Field, FieldKind, Font, Kind, Rgb, StampContent, Style, TextMarkup, new_id,
};
use prev_pdf::engine::{Bitmap, PageDisplay};
use prev_pdf::geometry::{PixelRect, Point, Quad, Rect};
use prev_pdf::worker::{Edit, Edited, Ticket};

use prev_store::settings::{MarkupTools, RedactFill};

use super::{PdfMessage, PdfViewer, Request};
use crate::i18n::Describe;
use crate::pdf::history::{Change, Entry, History, Replay, Step};
use crate::pdf::markup::{self, Handle, Shape, Tool};
use crate::pdf::{layout, live_text, paper};

mod circle;
mod tool_settings;
use circle::{CirclePaint, CircleSwipe};
use tool_settings::redact_color;
pub use tool_settings::{ToolSetting, markup_style};

/// The original shape border, independent of the pen.
pub const RED: Rgb = Rgb::new(0.93, 0.16, 0.14);
/// A loupe magnifies its area this many times.
const LOUPE_ZOOM: f32 = 2.0;
/// Device pixels per point in a loupe's image.
const LOUPE_RESOLUTION: f32 = 3.0;
/// Logical pixels past the view that drafts of an annotation still cover.
const DRAFT_SLACK: f32 = 96.0;
/// A loupe's border, and its width in points.
const LOUPE_BORDER: Rgb = Rgb::new(0.35, 0.35, 0.35);
const LOUPE_BORDER_WIDTH: f32 = 2.0;
const SIGNATURE_WIDTH: f32 = 180.0;
/// A drag shorter than this, in points, counts as a click.
const CLICK_DISTANCE: f32 = 3.0;
/// How far the pointer goes on screen, in points, before a press on a mark
/// moves it: the wobble of a click (a trackpad press moves a point or two)
/// opens or selects the mark instead of nudging it. As far as a tab or a
/// toolbar item must go before it lifts.
pub(in crate::pdf) const MOVE_SLOP: f32 = 4.0;

/// A FreeText box or note whose text is being typed.
#[derive(Clone)]
pub struct TextEdit {
    pub page: usize,
    pub annotation: Annotation,
    pub content: text_editor::Content,
    /// The text's styled runs, kept in step with the editor's text; empty
    /// while the box is in its own style throughout.
    pub runs: Vec<prev_pdf::annotation::TextRun>,
    /// Created just now. Only the editor holds it until it is committed.
    pub fresh: bool,
    pub title: String,
}

/// PDF readers often use a generic subject for an untitled sticky note.
pub(in crate::pdf) fn note_title(annotation: &Annotation) -> &str {
    if annotation.kind != Kind::Note {
        return "";
    }
    let subject = annotation.subject.as_deref().unwrap_or_default().trim();
    if ["Note", "Sticky Note", "Comment", "Text", "Text Note"]
        .iter()
        .any(|label| subject.eq_ignore_ascii_case(label))
        || subject.to_lowercase() == crate::fl!("markup-kind-note").to_lowercase()
    {
        ""
    } else {
        subject
    }
}

fn clean_note_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .take(120)
        .collect()
}

/// The focused form field and its current draft.
#[derive(Debug, Clone)]
pub struct FieldEdit {
    pub page: usize,
    pub field: Field,
    pub value: String,
}

#[derive(Debug, Clone)]
pub(super) enum Drag {
    Erase {
        last: Point,
    },
    Stroke {
        page: usize,
        ink: markup::LiveStroke,
        sketch: bool,
    },
    Create {
        page: usize,
        creation: Creation,
        start: Point,
        current: Point,
    },
    Move {
        page: usize,
        original: Box<Annotation>,
        handle: Handle,
        from: Point,
        current: Point,
        /// Whether letting go without moving opens its text: a note's, or
        /// that of a text box already chosen.
        opens: bool,
    },
    /// A press on selected text or a chosen area, which becomes a drag to
    /// other windows and apps once the pointer moves.
    Out {
        start: (f32, f32),
        out: Outgoing,
    },
    /// A handle of the chosen area, reshaping it as the pointer moves.
    Area {
        page: usize,
        original: Rect,
        handle: Handle,
        from: Point,
    },
}

/// What a drag out of the document carries.
#[derive(Debug, Clone, PartialEq)]
pub enum Outgoing {
    /// An area of a page, as an image.
    Area(usize, Rect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Creation {
    Stamp(markup::QuickStamp),
    Shape(Shape),
    TextBox,
    Note,
    Area,
    Redact,
}

/// A finished mark until MuPDF supplies its pixels.
pub(in crate::pdf) struct PendingOverlay {
    pub geometry: crate::pdf::canvas::ink::PendingGeometry,
    pub page: usize,
    pub order: u64,
    pub min_generation: Option<u32>,
    pub annotation: Annotation,
    pub image: Option<ImageHandle>,
}

/// Only the very last accepted change can be previewed by going back
/// one generation. The tiles themselves stay within the usual LRU budget.
pub(super) struct LastPaint {
    pub page: usize,
    pub generation: u32,
    pub entry: Entry,
    added: Option<String>,
    stamp: Option<ImageHandle>,
}

pub(super) struct TilePreview {
    pub page: usize,
    pub source: u32,
    order: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextMenu {
    Font,
    Size(String),
    Color,
}

/// The state of an open note or text box besides its words.
#[derive(Default)]
pub(in crate::pdf) struct OpenText {
    /// Wrapping editor buffer for a sticky note's optional title.
    pub title: text_editor::Content,
    pub menu: Option<TextMenu>,
    /// The choice under the pointer in that menu, shown but not made.
    hover: Option<Box<EditMessage>>,
    /// Distinct undo steps, before the page owns them.
    steps: Vec<Annotation>,
    // Steps past this point belong to a redo until the next change.
    active_steps: usize,
    undo: Vec<text_field::BoxSnapshot>,
    redo: Vec<text_field::BoxSnapshot>,
    /// When the last letter was typed, and whether in the title.
    typing: Option<(std::time::Instant, bool)>,
    /// Whether the box was made taller than its words, and keeps its height.
    /// Any other is as tall as they are.
    tall: bool,
    pub colors_open: bool,
    color_before: Option<Option<Rgb>>,
    /// The text as it was opened, cleared on any text or style change so
    /// opening and leaving an existing note never rewrites it.
    clean: Option<String>,
}

/// A mark as last sent to a page that does not show the edit yet.
#[derive(Clone)]
pub(super) struct SentMark {
    pub page: usize,
    pub order: u64,
    pub id: String,
    /// None once the mark was taken off the page.
    pub mark: Option<Annotation>,
}

pub struct Editing {
    pub tool: Tool,
    /// Style for new shapes and lines.
    pub style: Style,
    /// Style for new text boxes.
    pub text_style: Style,
    /// Local template for explicit placement only. Never seed an existing editor,
    /// a context-menu note, a paste or an edit in a different document.
    pub(crate) favorite_text: Option<String>,
    pub tools: MarkupTools,
    // Keep the original photo ink until a pen colour is chosen.
    pen_color_chosen: bool,
    pub(crate) image_mode: bool,
    pub selected: Option<(usize, String)>,
    answered_selection: Option<(u64, (usize, String))>,
    previewed: Option<ToolSetting>,
    pub(super) drag: Option<Drag>,
    circle: Option<CircleSwipe>,
    /// The page can still show the previous geometry until acknowledgement.
    pending_annotations: HashMap<u64, (usize, String)>,
    /// Use the latest sent mark until the page acknowledges its edit number.
    pub(super) sent_marks: Vec<SentMark>,
    /// Pages whose accepted edit deferred tile/thumbnail refresh while a
    /// subsequent edit for the same page was still in flight, so even if the
    /// later edit fails or arrives stale, the accepted edit still refreshes.
    deferred_refresh_pages: std::collections::HashSet<usize>,
    pub(super) last_paint: Option<LastPaint>,
    pub(super) preview_tiles: Option<TilePreview>,
    pub(super) pending_overlays: Vec<PendingOverlay>,
    pub history: History,
    pub text: Option<TextEdit>,
    /// What goes with `text`, and goes when it does.
    pub(in crate::pdf) open: OpenText,
    pub field: Option<FieldEdit>,
    /// Words sent and not yet answered, by the number of their edit.
    typed: HashMap<u64, refused::Typed>,
    /// Words the document would not take, back in their box.
    refused: Option<(String, String)>,
    /// Entries sent and not yet shown, by the object that holds the value.
    pending_fields: HashMap<i32, (u64, String)>,
    /// The page and field left last, where Tab carries on.
    pub(super) last_field: Option<(usize, i32)>,
    /// The page beside was pressed after this one, or this one was only
    /// brought into use, so Tab opens no field that nobody chose.
    pub(in crate::pdf) nothing_chosen: bool,
    pub(in crate::pdf) field_content: text_editor::Content,
    pub(in crate::pdf) field_size: f32,
    pub(in crate::pdf) choice_open: bool,
    pub(in crate::pdf) pending_tab: Option<iced::widget::Id>,
    /// Undo, or Redo if true, pressed while the pages change: done after that.
    /// Only one, so that nobody who presses on takes back more than they saw.
    pub(in crate::pdf) pressed_early: Option<bool>,
    /// An area chosen with the rectangular selection tool.
    pub area: Option<(usize, Rect)>,
    /// The annotation being moved, drawn from its own images so the page
    /// underneath does not keep showing it where it was.
    pub lift: Option<Lift>,
    /// The images of the annotation last clicked without moving it, kept
    /// so dragging it next starts with them ready.
    lift_kept: Option<Lift>,
    /// Magnifiers moved whose pictures are being drawn, and each as the file
    /// has it.
    loupes: HashMap<String, (Ticket, Annotation)>,
}

/// A picture and where on the page it goes.
pub type Placed<'a> = (&'a ImageHandle, Rect);

/// Images for moving one annotation: the page without it over where it
/// was, and the annotation alone, which follows the pointer.
#[derive(Debug, Clone)]
pub struct Lift {
    pub page: usize,
    pub id: String,
    /// The page's generation when the move began; the lift ends once the
    /// page has been drawn anew after the change.
    generation: u32,
    /// The area the images cover, in page points: the annotation's rect
    /// with room for its line, out to whole device pixels as rendered.
    pub area: Rect,
    /// The annotation's rect when the move began. Once the change is
    /// saved, the page's annotations already have the new one.
    original: Rect,
    /// Device pixels per point the images were rendered at.
    scale: f32,
    /// The scale and area of images on their way to take the place of these,
    /// which stay until then.
    sharper: Option<(f32, Rect)>,
    pub images: Option<(ImageHandle, Option<ImageHandle>)>,
    /// Keeps the images on the GPU while they are shown.
    uploaded: Option<(Allocation, Option<Allocation>)>,
    /// Where the annotation went, once let go.
    pub placed: Option<Rect>,
    /// The annotation as its handles reshape it, rendered anew, since its
    /// image stretched would thicken its lines and squash its text.
    draft: Option<Draft>,
    /// A render of the reshaped annotation is under way; the next waits
    /// for it, so the renders keep up with the pointer without piling up.
    drafting: bool,
    /// Whether this lift has asked for a draft yet: the first starts from
    /// the annotation as the document has it.
    drafted: bool,
    /// The annotation as it was let go after a reshape, drawn until the
    /// page shows it.
    reshaped: Option<Annotation>,
    circle: Option<CirclePaint>,
    /// The page without the annotation, which a loupe magnifies.
    source: Option<Source>,
}

/// A page to render, kept with the lift.
#[derive(Clone)]
pub struct Source(Arc<dyn PageDisplay>);

impl std::fmt::Debug for Source {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Source")
    }
}

/// A render of an annotation being reshaped.
#[derive(Debug, Clone)]
pub struct Draft {
    /// The annotation as rendered.
    shape: Annotation,
    /// The area the image covers, in page points.
    area: Rect,
    image: ImageHandle,
    /// Keeps the image on the GPU while it is shown.
    _uploaded: Allocation,
}

/// A draft, rendered and on its way to the GPU.
#[derive(Debug, Clone)]
pub struct DraftRender {
    shape: Annotation,
    area: Rect,
    image: Option<ImageHandle>,
}

/// Room around an annotation's rect for its line and antialiasing, in
/// page points.
fn lift_margin(annotation: &Annotation) -> f32 {
    annotation.style.line_width + 3.0
}

/// Where an image of an annotation with `rect`, covering `area`, goes for
/// the annotation to have `to`: each side keeps its room around the
/// annotation, scaled with it.
fn stretched(rect: Rect, area: Rect, to: Rect) -> Rect {
    let scale_x = to.width() / rect.width().max(0.01);
    let scale_y = to.height() / rect.height().max(0.01);
    Rect::new(
        to.x0 - (rect.x0 - area.x0) * scale_x,
        to.y0 - (rect.y0 - area.y0) * scale_y,
        to.x1 + (area.x1 - rect.x1) * scale_x,
        to.y1 + (area.y1 - rect.y1) * scale_y,
    )
}

fn is_loupe(annotation: &Annotation) -> bool {
    annotation.kind == Kind::Stamp && annotation.subject.as_deref() == Some("Loupe")
}

/// Whether dragging `handle` draws the annotation anew, rather than moving
/// its image: a reshape, or a loupe, which shows what is under it.
fn redrawn(annotation: &Annotation, handle: Handle) -> bool {
    handle != Handle::Body || is_loupe(annotation)
}

/// Cuts `bitmap` to the ellipse filling it, with a border `width` pixels
/// wide just inside its edge, as a round stamp with a border draws it.
fn round_with_border(bitmap: &mut Bitmap, width: f32, color: Rgb) {
    let (w, h) = (bitmap.width as f32, bitmap.height as f32);
    let (rx, ry) = (w / 2.0, h / 2.0);
    // The distance of a pixel's middle outside the ellipse with radii
    // `rx`, `ry`, in pixels, roughly: negative inside.
    let outside = |x: f32, y: f32, rx: f32, ry: f32| {
        let (dx, dy) = ((x - w / 2.0) / rx.max(0.5), (y - h / 2.0) / ry.max(0.5));
        ((dx * dx + dy * dy).sqrt() - 1.0) * rx.min(ry)
    };
    let ink = [color.red * 255.0, color.green * 255.0, color.blue * 255.0];
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let shape = (0.5 - outside(cx, cy, rx, ry)).clamp(0.0, 1.0);
            let inner = (0.5 - outside(cx, cy, rx - width, ry - width)).clamp(0.0, 1.0);
            let ring = (shape - inner).max(0.0);
            let index = ((y * bitmap.width + x) * 4) as usize;
            let pixel = &mut bitmap.pixels[index..index + 4];
            for (channel, ink) in pixel[..3].iter_mut().zip(ink) {
                let blended = if shape > 0.0 {
                    (*channel as f32 * (shape - ring) + ink * ring) / shape
                } else {
                    *channel as f32
                };
                *channel = blended.round().clamp(0.0, 255.0) as u8;
            }
            pixel[3] = (pixel[3] as f32 * shape).round() as u8;
        }
    }
}

/// Room around a reshaped annotation for what its rect leaves out: a
/// line's rect runs between its ends, without the arrow heads.
fn draft_margin(annotation: &Annotation) -> f32 {
    match annotation.kind {
        Kind::Line { .. } => annotation.style.line_width * 8.0 + 8.0,
        _ => lift_margin(annotation),
    }
}

impl Editing {
    /// Drops images kept for a drag, when page numbers change.
    pub(super) fn forget_kept_lift(&mut self) {
        self.lift_kept = None;
    }
}

impl Default for Editing {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            style: Style {
                color: Some(RED),
                ..Style::default()
            },
            text_style: Style {
                color: None,
                line_width: 1.0,
                ..Style::default()
            },
            favorite_text: None,
            tools: MarkupTools::default(),
            pen_color_chosen: false,
            image_mode: false,
            selected: None,
            drag: None,
            circle: None,
            pending_annotations: HashMap::new(),
            sent_marks: Vec::new(),
            answered_selection: None,
            previewed: None,
            deferred_refresh_pages: std::collections::HashSet::new(),
            last_paint: None,
            preview_tiles: None,
            pending_overlays: Vec::new(),
            history: History::default(),
            text: None,
            open: OpenText::default(),
            field: None,
            typed: HashMap::new(),
            refused: None,
            pending_fields: HashMap::new(),
            last_field: None,
            nothing_chosen: false,
            field_content: text_editor::Content::new(),
            field_size: 0.,
            choice_open: false,
            pending_tab: None,
            pressed_early: None,
            area: None,
            lift: None,
            lift_kept: None,
            loupes: HashMap::new(),
        }
    }
}

/// A loupe's magnified image, ready to add or replace.
#[derive(Debug, Clone)]
pub struct LoupeRender {
    ticket: Ticket,
    _arrival: crate::pdf::arrivals::Arrival,
    page: usize,
    annotation: Annotation,
    before: Option<Annotation>,
    image: Option<Arc<Bitmap>>,
}

/// What to do once an edit is back from the document thread.
#[derive(Debug, Clone)]
pub struct Sent {
    viewer: Ticket,
    epoch: u64,
    /// Where the change went, even if other changes have since been made.
    entry: Option<Entry>,
    /// Earlier states of a text box in the same document write.
    box_entries: Vec<Entry>,
    /// An undo or redo acts on a change that already happened.
    replay: Option<Replay>,
    select: Option<String>,
    selected: Option<(usize, String)>,
    /// The page as seen when sending a single local edit. A later reply
    /// might include other changes (even a stamp with unchanged geometry).
    from_generation: Option<u32>,
    moved: Option<Rect>,
    /// The owner of the form field it fills in.
    field: Option<i32>,
    /// The edit's number, in the order edits were sent; 0 for none.
    order: u64,
}

impl Sent {
    pub(super) fn plain(viewer: &PdfViewer) -> Self {
        Self {
            viewer: viewer.alive.clone(),
            epoch: viewer.epoch,
            entry: None,
            box_entries: Vec::new(),
            replay: None,
            select: None,
            selected: viewer.edit.selected.clone(),
            from_generation: None,
            moved: None,
            field: None,
            order: 0,
        }
    }

    /// As sent, numbered `order`, for tests.
    #[cfg(test)]
    pub(super) fn numbered(viewer: &PdfViewer, order: u64) -> Self {
        Self {
            order,
            ..Self::plain(viewer)
        }
    }
}

fn centered(point: Point, width: f32, height: f32) -> Rect {
    Rect::new(
        point.x - width / 2.,
        point.y - height / 2.,
        point.x + width / 2.,
        point.y + height / 2.,
    )
}

/// A mark retains its fill choice until it is applied.
pub fn redaction(rect: Rect, fill: RedactFill) -> Annotation {
    let mut annotation = Annotation::new(new_id(), Kind::Redact, rect);
    annotation.style.color = Some(Rgb::new(0.85, 0.1, 0.1));
    annotation.style.line_width = 1.0;
    annotation.subject = Some("Redact".into());
    annotation.style.fill = redact_color(fill);
    annotation
}

fn copy_png(bitmap: &Bitmap) -> Result<(), String> {
    crate::paste::copy_image(bitmap)
}
