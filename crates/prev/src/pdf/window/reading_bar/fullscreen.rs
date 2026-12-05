//! Expanded controls for a full-screen PDF, using the actual reading column width.
use super::*;
use crate::pdf::viewer::ReadingPointer;

/// Inset matching the segmented pill's 1-point outline so selected and
/// hovered halves fill the pill completely edge to edge.
const BOX_INSET: f32 = 1.;
const CHOICE_PADDING: f32 = 12.;
const LAYOUT: [Glyph; 2] = [Glyph::OneColumn, Glyph::TwoPages];
const POINTER: [Glyph; 2] = [Glyph::Select, Glyph::Hand];
const RIGHT_BEFORE_MORE: [Glyph; 8] = [
    Glyph::Assistant,
    Glyph::Width,
    Glyph::Page,
    Glyph::RotateLeft,
    Glyph::Rotate,
    Glyph::Pen,
    Glyph::Info,
    Glyph::Share,
];

/// The narrowest and widest even gap, ink to ink.
const GAPS: std::ops::RangeInclusive<u8> = 28..=34;
/// Search's clear space on each side, ink to ink, at the least.
const SEARCH_CLEAR: f32 = 65.;
/// Full-screen Search expands up to this width before adding extra side margin.
pub(super) const FULLSCREEN_SEARCH_MAX: f32 = 320.;

fn choice_width(icons: [Glyph; 2], scale: BarScale) -> f32 {
    let [first, second] = icons;
    // Keep the page layout pill's hit area and Search allocation when the
    // narrower live Two Pages symbol replaces the original pair of outlines.
    let minimum = match (icons == LAYOUT, scale) {
        (true, BarScale::Standard) => 26.,
        (true, BarScale::Windowed) => 35.,
        (false, _) => 0.,
    };
    first
        .width_at(scale)
        .max(second.width_at(scale))
        .max(minimum)
        + scale.points(CHOICE_PADDING)
}

pub(super) struct Spacing {
    pub title_width: f32,
    pub gap: f32,
    pub side: f32,
    pub search_width: f32,
}

pub(super) fn spacing(width: f32, natural: f32, scale: BarScale) -> Option<Spacing> {
    let middle = [
        Glyph::ZoomOut,
        Glyph::ZoomIn,
        Glyph::Bookmark,
        Glyph::Notes,
        Glyph::Undo,
        Glyph::Redo,
    ];
    debug_assert_eq!(
        Glyph::Bookmark.width_at(scale),
        Glyph::Bookmarked.width_at(scale)
    );
    let boxes = 4. * BOX_INSET + 2. * (choice_width(LAYOUT, scale) + choice_width(POINTER, scale));
    let icons = LEFT
        .iter()
        .chain(&middle)
        .chain(&RIGHT_BEFORE_MORE)
        .chain([&Glyph::More]);
    let ink: f32 = icons.map(|g| g.width_at(scale)).sum();
    // Four points at each outer edge. Every free button contributes one
    // gap across its two hit-area margins. Complete the two margins at
    // the heading and boxes, and put one full gap between the boxes.
    let fixed = 8. + ink + boxes + SEARCH_CAP + 2. * SEARCH_CLEAR;
    let gap_count = (LEFT.len() + middle.len() + RIGHT_BEFORE_MORE.len() + 1) as f32 + 3.;
    // Redo and Assistant contribute one gap between them to the clear space.
    let room = |g: u8| width - fixed - (gap_count - 1.) * f32::from(g);
    let title_width = natural.min(200.).min(room(*GAPS.start()));
    if title_width < natural.min(NAME_FIRST) {
        return None;
    }
    let widest = GAPS.rev().find(|&g| room(g) >= title_width)?;
    let gap = f32::from(widest);
    let extra = (room(widest) - title_width).max(0.);
    let grow = extra.min((FULLSCREEN_SEARCH_MAX - SEARCH_CAP).max(0.));
    let search_width = SEARCH_CAP + grow;
    let side = SEARCH_CLEAR - gap / 2. + (extra - grow) / 2.;
    Some(Spacing {
        title_width,
        gap,
        side,
        search_width,
    })
}

impl PdfWindow {
    pub(super) fn expanded_bar<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        name: &str,
        page: &str,
        natural: f32,
    ) -> Option<Element<'a, Message>> {
        let bookmark = if self.bookmarks.iter().any(|b| b.page == viewer.current) {
            Glyph::Bookmarked
        } else {
            Glyph::Bookmark
        };
        let middle = [
            Glyph::ZoomOut,
            Glyph::ZoomIn,
            bookmark,
            Glyph::Notes,
            Glyph::Undo,
            Glyph::Redo,
        ];
        let scale = self.bar_scale();
        let Spacing {
            title_width,
            gap,
            side,
            search_width,
        } = spacing(width, natural, scale)?;
        if viewer.reading_pointer.get() == ReadingPointer::Hidden {
            viewer.reading_pointer.set(ReadingPointer::Select);
        }
        let buttons = |icons: &[Glyph]| {
            iced::widget::Row::with_children(
                icons.iter().map(|&g| self.reading_button(viewer, g, gap)),
            )
            .align_y(Center)
        };
        let choices = |icons: [Glyph; 2]| {
            let width = choice_width(icons, scale);
            let row = iced::widget::Row::with_children(icons.into_iter().map(|g| {
                bar::boxed_glyph(
                    g,
                    tip(g),
                    self.bar_message(viewer, g),
                    Self::reading_active(viewer, g),
                    width,
                    scale,
                )
            }))
            .align_y(Center);
            container(row)
                .padding(BOX_INSET)
                .height(scale.points(28.))
                .align_y(Center)
                .style(move |theme| {
                    container::Style::default()
                        .background(bar::field(theme))
                        .border(
                            iced::border::rounded(scale.points(8.))
                                .width(1)
                                .color(Color::from_rgba8(90, 60, 40, 0.07)),
                        )
                })
        };
        let row = iced::widget::row![
            buttons(&LEFT),
            space().width(gap / 2.),
            self.reading_heading(viewer, name, page, title_width, true, false),
            space().width(gap),
            choices(LAYOUT),
            space().width(gap),
            choices(POINTER),
            space().width(gap / 2.),
            buttons(&middle),
            space().width(side),
            iced::widget::opaque(self.reading_search(viewer, search_width, false, false)),
            space().width(side),
            buttons(&RIGHT_BEFORE_MORE),
            self.more_button(viewer, Vec::new(), gap, 0., true)
        ]
        .align_y(Center);
        Some(
            container(row)
                .padding([0., 4.])
                .height(Fill)
                .align_y(Center)
                .into(),
        )
    }
}
