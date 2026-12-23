//! Shared Find layout. The two bars keep their own fields, key bindings and match messages.
use super::{self as bar, BarScale, Glyph, document as doc, popover};
use crate::shortcuts::{self, Action};
use crate::ui::{self, Icon};
use iced::widget::{button, container, row, space, text};
use iced::{Center, Element, Length};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusAttach {
    Below,
    BelowTabs,
    InPanel,
}

impl StatusAttach {
    pub fn inline(tabs: bool) -> Self {
        if tabs { Self::BelowTabs } else { Self::Below }
    }
}

/// An idle field at least this wide shows the Find shortcut after the word Search.
pub const SEARCH_BASIS: f32 = 110.;

pub struct SearchPillSpec<'a, M> {
    pub scale: BarScale,
    pub input: Element<'a, M>,
    pub query: &'a str,
    pub width: f32,
    pub focused: bool,
    pub inert: bool,
    pub attach: StatusAttach,
    pub status: Option<String>,
    pub results: Option<M>,
    pub arrows: Option<[M; 2]>,
    pub clear: Option<M>,
}

const PADDING: f32 = 8.;
const GAP: f32 = 5.;
const COUNT: f32 = 12.;

fn measure(word: &str, size: f32) -> f32 {
    doc::measure(word, size, ui::font::TEXT).ceil()
}

/// Minimum width with the count and Clear, and full width with arrows and glass.
pub fn widths(scale: BarScale, count: &str) -> (f32, f32) {
    let min = base(scale, text_room(scale), true) + measure(count, COUNT) + GAP;
    (min, min + arrows(scale) + Glyph::Search.width_at(scale))
}

fn base(scale: BarScale, query: f32, clear: bool) -> f32 {
    2. * PADDING + GAP + query + if clear { scale.points(21.) + GAP } else { 0. }
}

fn text_room(scale: BarScale) -> f32 {
    measure("glycogenesis", scale.points(11.5)) + 2.
}

fn arrows(scale: BarScale) -> f32 {
    2. * (scale.points(21.) + GAP)
}

struct SearchParts {
    icon: bool,
    arrows: bool,
    status: bool,
}

impl<'a, M: Clone + 'a> SearchPillSpec<'a, M> {
    /// Keep the typed word and caret first. In a dropdown the arrows get priority
    /// over the count, which can move down to the next row.
    fn fit(&self) -> SearchParts {
        let scale = self.scale;
        if self.query.is_empty() {
            return SearchParts {
                icon: true,
                status: false,
                arrows: false,
            };
        }
        let room = text_room(scale);
        let width = (measure(self.query, scale.points(11.5)) + 2.).clamp(36_f32.min(room), room);
        let mut used = base(scale, width, self.clear.is_some());
        let mut reserve = |space: Option<f32>| {
            let Some(space) = space else { return false };
            if self.width < used + space {
                return false;
            }
            used += space;
            true
        };
        let status = self.status.as_ref().map(|s| measure(s, COUNT) + GAP);
        let arrows = self.arrows.as_ref().map(|_| arrows(scale));
        let (status, arrows) = match self.attach {
            StatusAttach::Below | StatusAttach::BelowTabs => (reserve(status), reserve(arrows)),
            StatusAttach::InPanel => {
                let arrows = reserve(arrows);
                (reserve(status), arrows)
            }
        };
        SearchParts {
            status,
            arrows,
            icon: self.width >= used + Glyph::Search.width_at(scale),
        }
    }

    pub fn view(self) -> Element<'a, M> {
        let parts = self.fit();
        let Self {
            scale,
            input,
            query,
            width,
            focused,
            inert,
            attach,
            status,
            results,
            arrows,
            clear,
        } = self;
        let height = scale.points(28.);
        let radius = scale.points(8.);
        // Keep a slot for the magnifier so hiding it never remounts a focused input.
        let glass = if parts.icon {
            Glyph::Search.image_at(scale)
        } else {
            space().width(0.).into()
        };
        let mut row = row![glass, input].align_y(Center).spacing(GAP);
        let mut below = None;
        let reach = |control| ui::reach::reach(control, GAP / 2., height);
        let has_clear = clear.is_some();
        if query.is_empty() {
            // "Ctrl+F" beside the word would cut it short in a narrower one.
            if width >= SEARCH_BASIS + 20.
                && let Some(keys) = shortcuts::label(Action::Find)
            {
                row = row.push(text(keys).size(scale.points(10.5)));
            }
        } else {
            if let Some(line) = status {
                let label = text(line)
                    .size(COUNT)
                    .wrapping(text::Wrapping::None)
                    .style(|t| text::Style {
                        color: Some(bar::ink(t)),
                    });
                let count = match results {
                    Some(message) => bar::hover(
                        button(label)
                            .padding(0)
                            .style(|_, _| button::Style::default())
                            .on_press(message),
                        shortcuts::hint("Show All Results".into(), Action::ShowAllResults),
                    ),
                    None => label.into(),
                };
                if parts.status {
                    row = row.push(count);
                } else {
                    below = Some(count);
                }
            }
            if parts.arrows
                && let Some([prev, next]) = arrows
            {
                for (icon, action, name, message) in [
                    (
                        Icon::KeyboardArrowUp,
                        Action::FindPrevious,
                        crate::fl!("menu-find-previous"),
                        prev,
                    ),
                    (
                        Icon::KeyboardArrowDown,
                        Action::FindNext,
                        crate::fl!("menu-find-next"),
                        next,
                    ),
                ] {
                    let mut arrow = bar::find_arrow(
                        ui::icon(icon, scale.points(14.)).into(),
                        (!inert).then_some(message),
                        scale,
                    );
                    if !inert {
                        arrow = bar::hover(arrow, shortcuts::hint(name, action));
                    }
                    row = row.push(reach(arrow));
                }
            }
            if let Some(clear) = clear {
                let glyph = Glyph::ClearSearch;
                let mut control = bar::find_arrow(
                    glyph.image_at_opacity(scale, 0.55),
                    (!inert).then_some(clear),
                    scale,
                );
                if !inert {
                    control = bar::hover(
                        ui::bound::Bound::new(glyph, control),
                        crate::fl!("reading-search-clear"),
                    );
                }
                row = row.push(reach(control));
            }
        }

        let field = container(row)
            .width(width)
            .height(height)
            .align_y(Center)
            .padding([0., PADDING])
            .clip(true)
            .style(move |t| {
                let (weight, color) = if focused {
                    (1.5, bar::search_focus_ring(t))
                } else {
                    (1., bar::search_outline(t))
                };
                container::Style::default()
                    .background(bar::field(t))
                    .color(bar::field_hint(t))
                    .border(iced::border::rounded(radius).width(weight).color(color))
            });
        let pill: Element<'a, M> = ui::drag_region::no_drag(if inert || has_clear {
            field.into()
        } else {
            bar::hover(
                field,
                shortcuts::hint(crate::fl!("pdf-search"), Action::Find),
            )
        });
        let Some(count) = below else { return pill };
        let status = container(count)
            .width(Length::Shrink)
            .height(28.)
            .align_y(Center)
            .padding([0., PADDING])
            .style(move |t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::Border {
                        color: bar::search_outline(t),
                        width: 1.,
                        radius: iced::border::Radius {
                            top_left: 0.,
                            top_right: 0.,
                            bottom_right: radius,
                            bottom_left: radius,
                        },
                    })
            })
            .into();
        if attach != StatusAttach::InPanel && !inert {
            let overlap = if attach == StatusAttach::BelowTabs {
                -(bar::TAB_ROW_HEIGHT + scale.points(12.))
            } else {
                1.
            };
            popover::attached_below(pill, Some(status), overlap)
        } else {
            iced::widget::column![pill, status].width(width).into()
        }
    }
}
