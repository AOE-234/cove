use super::*;

#[derive(Default)]
pub(super) struct State {
    pub(super) pages: glide::Pages,
    pub(super) ink: std::cell::RefCell<Option<ink::InkCache>>,
    pub(super) last_ink: Option<(f32, f32)>,
    pub(super) pressed: bool,
    /// A release and another press may still be queued together. Never
    /// move the old selection with a point belonging to the next gesture.
    pub(super) highlight_press: bool,
    /// Where a pan last had the pointer, in window coordinates.
    pub(super) pan_from: Option<iced::Point>,
    /// Where the pointer last moved to, in window coordinates, which a pan
    /// starts from, so the content follows the pointer from the press on.
    /// The cursor a press comes with is offset by the scroll position.
    /// `None` until a move since this state was made, when the pan starts
    /// at its first move instead.
    pub(super) pointer: Option<iced::Point>,
    /// Whether a pan is under way, as this canvas last saw; `None` once its
    /// state is made anew, when the viewer's copy says.
    pub(super) panning: Option<bool>,
    /// Whether Command and Shift are held, as this canvas last saw and told
    /// the viewer; `None` once its state is made anew, when the viewer's
    /// copy, a message behind, says.
    pub(super) command: Option<bool>,
    pub(super) shift: Option<bool>,
    pub(super) last_click: Option<Click>,
    pub(super) modifiers: Modifiers,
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
    /// Timestamp of the last plain (non-Command) or momentum-blocked wheel
    /// scroll event, acting as a widget-level cooldown guard against accidental
    /// Command+scroll zoom right after scrolling.
    pub(super) last_plain_wheel: Option<std::time::Instant>,
    /// True after `window::Event::Unfocused` until `Focused` returns; prevents
    /// background/occluded windows from popping up Look Up or link previews.
    pub(super) unfocused: bool,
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

/// A hovered note's preview: its text, cut to 120 characters, and the box it
/// shows in, 14 pt above its pin or, without room there, below it, in a
/// drawing `size` over the pages. `None` for a note without text.
pub(super) fn note_preview(
    note: &prev_pdf::annotation::Annotation,
    mapping: &Mapping,
    size: Size,
) -> Option<(String, Rectangle)> {
    let raw = note.contents.trim();
    if raw.is_empty() {
        return None;
    }
    let snippet: String = if raw.chars().count() > 120 {
        format!("{}…", raw.chars().take(120).collect::<String>())
    } else {
        raw.to_owned()
    };
    let pin_center = mapping.point(markup::frame(note).center());
    let max_w = 240.0_f32.min((size.width - 16.0).max(80.0));
    let char_w = 6.3_f32;
    let est_w = (snippet.chars().count() as f32 * char_w + 16.0).min(max_w);
    let lines = ((snippet.chars().count() as f32 * char_w) / (est_w - 16.0).max(40.0))
        .ceil()
        .clamp(1.0, 4.0);
    let pill_h = lines * 15.0 + 12.0;
    let pill_x = (pin_center.x - est_w * 0.5).clamp(8.0, (size.width - est_w - 8.0).max(8.0));
    let pill_y = if pin_center.y - pill_h - 14.0 >= 8.0 {
        pin_center.y - pill_h - 14.0
    } else {
        (pin_center.y + 14.0).min((size.height - pill_h - 8.0).max(8.0))
    };
    Some((
        snippet,
        Rectangle::new(iced::Point::new(pill_x, pill_y), Size::new(est_w, pill_h)),
    ))
}
