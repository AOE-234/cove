use super::*;
use crate::ui::motion::Glide;
use prev_pdf::geometry::Rect;

#[derive(Default)]
pub(super) struct State {
    pub(super) pages: glide::Pages,
    pub(super) ink: std::cell::RefCell<Option<ink::InkCache>>,
    pub(super) last_ink: Option<(f32, f32)>,
    pub(super) pressed: bool,
    /// Where the press under way was last dragged, for a release that comes
    /// without a place once the pointer has left the window.
    pub(super) last_drag: Option<(f32, f32)>,
    /// A release and another press may still be queued together. Never
    /// move the old selection with a point belonging to the next gesture.
    pub(super) highlight_press: bool,
    /// Last known window point for Look Up and Force Click.
    pub(super) pointer: Option<iced::Point>,
    pub(super) input: Input,
    pub(super) last_click: Option<Click>,
    pub(super) reported_view: Option<Area>,
    /// Whether the pointer was over the canvas viewport while `Tool::Eraser`
    /// was active, so leaving the viewport triggers one redraw to clear the ring.
    pub(super) eraser_was_over: bool,
    /// Last document coordinate published during an active `Tool::Eraser` drag,
    /// coalescing sub-pixel 120 Hz trackpad jitter without dropping cursor redraws.
    pub(super) last_eraser_drag: Option<(f32, f32)>,
    /// Currently hovered sticky note `(page, id)` for crisp hover preview updates.
    pub(super) hovered_note: Option<(usize, String)>,
    /// Where the pointer keeps the note preview last drawn, in the drawing's
    /// own coordinates, so a move that leaves the pin but not that area
    /// keeps `hovered_note`.
    pub(super) note_keep: std::cell::RefCell<Option<((usize, String), NoteKeep)>>,
    /// True after `window::Event::Unfocused` until `Focused` returns; prevents
    /// background/occluded windows from popping up Look Up or link previews.
    pub(super) unfocused: bool,
    pub(super) outlines: Vec<Outline>,
    /// The text box the pointer is on.
    pub(super) pointed_box: Option<(usize, String)>,
}

/// The line around a text box: four corners while the pointer is on it,
/// which grow into one outline once it is chosen.
pub(super) struct Outline {
    pub(super) page: usize,
    pub(super) id: String,
    pub(super) shown: Glide,
    pub(super) joined: Glide,
}

impl Outline {
    /// The text box the pointer is on, with the canvas at `bounds`.
    pub(super) fn pointed(
        viewer: &PdfViewer,
        cursor: Cursor,
        bounds: Rectangle,
        viewport: &Rectangle,
    ) -> Option<(usize, String)> {
        if !matches!(viewer.edit.tool, Tool::Select | Tool::TextBox)
            || viewer.hand_active()
            || viewer.dragged_handle().is_some()
            || viewer.is_dragging_selection()
        {
            return None;
        }
        let at = cursor.position_over(*viewport)?;
        let (page, point) = viewer.layout.hit(at.x - bounds.x, at.y - bounds.y)?;
        let slop = markup::HIT_SLOP / super::super::layout::points_to_pixels(viewer.layout.zoom);
        let mark = viewer.markup.get(&page)?.hit(point, slop)?;
        (mark.kind == Kind::FreeText).then(|| (page, mark.id.clone()))
    }

    /// Moves the outlines on to `now`, for the box `viewer` has chosen and
    /// the one `pointed` at. Returns whether any still moves.
    pub(super) fn follow(
        outlines: &mut Vec<Self>,
        viewer: &PdfViewer,
        pointed: Option<&(usize, String)>,
        now: std::time::Instant,
    ) -> bool {
        let chosen = match viewer
            .edit
            .text
            .as_ref()
            .filter(|e| e.annotation.kind == Kind::FreeText)
        {
            Some(edit) => Some((edit.page, edit.annotation.id.clone())),
            None => viewer
                .selected_annotation()
                .filter(|(_, mark)| mark.kind == Kind::FreeText)
                .map(|(page, mark)| (page, mark.id.clone())),
        };
        for (page, id) in chosen.iter().chain(pointed) {
            if !outlines.iter().any(|o| o.page == *page && o.id == *id) {
                outlines.push(Self {
                    page: *page,
                    id: id.clone(),
                    shown: Glide::new(0.),
                    joined: Glide::new(0.),
                });
            }
        }
        let mut moving = false;
        outlines.retain_mut(|outline| {
            let is = |other: Option<&(usize, String)>| {
                other.is_some_and(|(page, id)| outline.page == *page && outline.id == *id)
            };
            let (chosen, pointed) = (is(chosen.as_ref()), is(pointed));
            let to = |on| if on { 1. } else { 0. };
            outline.shown.go_to(to(chosen || pointed), 0.16);
            outline.joined.go_to(to(chosen), 0.3);
            let arriving = outline.shown.advance(now);
            let moves = outline.joined.advance(now) || arriving;
            moving |= moves;
            moves || outline.shown.value() > 0.
        });
        moving
    }

    /// Its box as it is now, wherever a drag or a change on its way to the
    /// page has it.
    pub(super) fn frame(&self, viewer: &PdfViewer, per_pixel: f32) -> Option<Rect> {
        let is = |mark: &prev_pdf::annotation::Annotation| mark.id == self.id;
        let here = |(page, mark): (usize, prev_pdf::annotation::Annotation)| {
            (page == self.page && is(&mark)).then(|| markup::text_frame(&mark, per_pixel))
        };
        viewer
            .shown_box()
            .and_then(here)
            .or_else(|| viewer.preview().and_then(here))
            .or_else(|| {
                let sent = viewer.pending_overlays(self.page).find(|mark| is(mark));
                sent.or_else(|| viewer.annotation(self.page, &self.id))
                    .map(|mark| markup::text_frame(mark, per_pixel))
            })
    }
}

/// How far past a sticky note's pin, on screen, the pointer keeps its hover
/// and preview once shown: 4 pt past the `markup::HIT_SLOP` that opens them,
/// so a pointer wobbling at the pin's edge does not flicker them.
pub(super) const NOTE_KEEP: f32 = 8.0;

/// Where the pointer keeps a shown note preview: the column from
/// the pin, `NOTE_KEEP` wider, across the gap to the preview, and the preview
/// itself, so a pointer heading for the preview to read it keeps it open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct NoteKeep {
    column: Rectangle,
    preview: Option<Rectangle>,
}

impl NoteKeep {
    pub(super) fn new(
        note: &prev_pdf::annotation::Annotation,
        mapping: &Mapping,
        size: Size,
        preview: bool,
    ) -> Self {
        let frame = markup::frame(note);
        let corner = mapping.point(prev_pdf::geometry::Point::new(frame.x0, frame.y0));
        let pin = Rectangle::new(
            iced::Point::new(corner.x - NOTE_KEEP, corner.y - NOTE_KEEP),
            Size::new(
                frame.width() * mapping.scale + 2.0 * NOTE_KEEP,
                frame.height() * mapping.scale + 2.0 * NOTE_KEEP,
            ),
        );
        let preview = preview
            .then(|| note_preview(note, mapping, size))
            .flatten()
            .map(|(_, rect)| rect);
        let column = preview.map_or(pin, |rect| {
            let top = pin.y.min(rect.y);
            let bottom = (pin.y + pin.height).max(rect.y + rect.height);
            Rectangle::new(
                iced::Point::new(pin.x, top),
                Size::new(pin.width, bottom - top),
            )
        });
        Self { column, preview }
    }

    pub(super) fn contains(&self, point: iced::Point) -> bool {
        self.column.contains(point) || self.preview.is_some_and(|rect| rect.contains(point))
    }
}

/// A hovered note's preview: its text, cut to 120 characters and six lines,
/// and the box it shows in, 14 pt above its pin or, without room there, below
/// it, in a drawing `size` over the pages. The box is as large as the words
/// are when drawn, never a guess. `None` for a note without text.
pub(super) fn note_preview(
    note: &prev_pdf::annotation::Annotation,
    mapping: &Mapping,
    size: Size,
) -> Option<(iced::advanced::text::Text, Rectangle)> {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};
    let raw = note.contents.trim();
    if raw.is_empty() {
        return None;
    }
    let cut = (raw.char_indices().nth(120).into_iter())
        .chain(raw.char_indices().filter(|(_, c)| *c == '\n').nth(5))
        .map(|(at, _)| at)
        .min();
    let snippet = cut.map_or(raw.to_owned(), |at| format!("{}…", raw[..at].trim_end()));
    let widest = 240.0_f32.min((size.width - 16.0).max(80.0)) - 2. * PREVIEW_PAD.x;
    let mut text = text::Text {
        content: snippet,
        bounds: Size::new(widest, f32::INFINITY),
        size: iced::Pixels(11.5),
        line_height: text::LineHeight::Absolute(iced::Pixels(15.0)),
        font: crate::ui::font::TEXT,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::WordOrGlyph,
    };
    let words = Paragraph::with_text(text.as_ref()).min_bounds();
    text.bounds = Size::new(words.width.ceil(), words.height);
    let width = text.bounds.width + 2. * PREVIEW_PAD.x;
    let height = words.height + 2. * PREVIEW_PAD.y;
    let pin = mapping.point(markup::frame(note).center());
    let x = (pin.x - width * 0.5).clamp(8.0, (size.width - width - 8.0).max(8.0));
    let y = if pin.y - height - 14.0 >= 8.0 {
        pin.y - height - 14.0
    } else {
        (pin.y + 14.0).min((size.height - height - 8.0).max(8.0))
    };
    Some((
        text,
        Rectangle::new(iced::Point::new(x, y), Size::new(width, height)),
    ))
}

/// The room around the words in a note's preview.
pub(super) const PREVIEW_PAD: iced::Vector = iced::Vector::new(8., 6.);
