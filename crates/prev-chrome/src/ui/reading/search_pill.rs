//! Shared Find layout. The two bars keep their own fields, key bindings and match messages.
use super::{self as bar, BarScale, Glyph, document as doc, popover};
use crate::shortcuts::{self, Action};
use crate::ui::{self, Icon};
use iced::widget::{button, container, row, space, text};
use iced::{Center, Element, Length};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusAttach {
    Below,
    InPanel,
}

pub const SEARCH_BASIS: f32 = 110.;

/// A scaled field with a clickable result count, or the fixed-size text reader field.
#[derive(Clone, Copy)]
pub enum SearchStyle {
    Scaled(BarScale),
    Text,
}

pub struct SearchPillSpec<'a, M> {
    pub style: SearchStyle,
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

struct SearchRoom {
    scale: BarScale,
    height: f32,
    padding: f32,
    gap: f32,
    radius: f32,
    font: f32,
    count: f32,
    clear: f32,
}

fn measure(word: &str, size: f32) -> f32 {
    doc::measure(word, size, ui::font::TEXT).ceil()
}

impl SearchStyle {
    fn room(self) -> SearchRoom {
        match self {
            Self::Scaled(scale) => SearchRoom {
                scale,
                height: scale.points(28.),
                padding: 8.,
                gap: 5.,
                radius: scale.points(8.),
                font: scale.points(11.5),
                count: 12.,
                clear: scale.points(21.),
            },
            Self::Text => SearchRoom {
                scale: doc::SCALE,
                height: 37.8,
                padding: 11.,
                gap: 7.,
                radius: 11.,
                font: 15.5,
                count: 13.5,
                clear: 20.,
            },
        }
    }

    /// Minimum width with the count and Clear, and full width with arrows and glass.
    pub fn widths(self, count: &str) -> (f32, f32) {
        let r = self.room();
        let base = r.base(r.text_room(), true);
        let status = measure(count, r.count);
        let min = base + (status + r.gap);
        let full = match self {
            Self::Scaled(_) => min + r.arrows() + Glyph::Search.width_at(r.scale),
            Self::Text => base + r.arrows() + status + r.gap,
        };
        (min, full)
    }
}

impl SearchRoom {
    fn base(&self, query: f32, clear: bool) -> f32 {
        2. * self.padding + self.gap + query + if clear { self.clear + self.gap } else { 0. }
    }

    fn text_room(&self) -> f32 {
        measure("glycogenesis", self.font) + 2.
    }

    fn arrows(&self) -> f32 {
        2. * (self.scale.points(21.) + self.gap)
    }

    /// Keep the typed word and caret first. In a dropdown the arrows get priority
    /// over the count, which can move down to the next row.
    fn fit<M>(&self, spec: &SearchPillSpec<'_, M>, idle: bool) -> SearchParts {
        if idle {
            return SearchParts {
                icon: true,
                status: false,
                arrows: false,
            };
        }
        let text = self.text_room();
        let width = (measure(spec.query, self.font) + 2.).clamp(36_f32.min(text), text);
        let mut used = self.base(width, spec.clear.is_some());
        let mut reserve = |space: Option<f32>| {
            let Some(space) = space else { return false };
            if spec.width < used + space {
                return false;
            }
            used += space;
            true
        };
        let status = spec
            .status
            .as_ref()
            .map(|s| measure(s, self.count) + self.gap);
        let arrows = spec.arrows.as_ref().map(|_| self.arrows());
        let (status, arrows) = match spec.attach {
            StatusAttach::Below => (reserve(status), reserve(arrows)),
            StatusAttach::InPanel => {
                let arrows = reserve(arrows);
                (reserve(status), arrows)
            }
        };
        SearchParts {
            status,
            arrows,
            icon: spec.width >= used + Glyph::Search.width_at(self.scale),
        }
    }
}

struct SearchParts {
    icon: bool,
    arrows: bool,
    status: bool,
}

impl<'a, M: Clone + 'a> SearchPillSpec<'a, M> {
    pub fn view(self) -> Element<'a, M> {
        let r = self.style.room();
        let scaled = matches!(self.style, SearchStyle::Scaled(_));
        let idle = if scaled {
            self.query.is_empty()
        } else {
            self.query.trim().is_empty()
        };
        let parts = r.fit(&self, idle);
        let Self {
            input,
            width,
            focused,
            inert,
            attach,
            status,
            results,
            arrows,
            clear,
            ..
        } = self;
        let scale = r.scale;
        // Keep a slot for the magnifier so hiding it never remounts a focused input.
        let glass = if parts.icon {
            Glyph::Search.image_at(scale)
        } else {
            space().width(0.).into()
        };
        let mut row = row![glass, input].align_y(Center).spacing(r.gap);
        let mut below = None;
        let reach = |control| ui::reach::reach(control, r.gap / 2., r.height);
        let has_clear = clear.is_some();
        if idle {
            if scaled
                && width >= SEARCH_BASIS
                && let Some(keys) = shortcuts::label(Action::Find)
            {
                row = row.push(text(keys).size(scale.points(10.5)));
            } else if !scaled && width >= 216. {
                row = row.push(text(shortcuts::label(Action::Find).unwrap_or_default()).size(14));
            }
        } else {
            if let Some(line) = status {
                let mut label = text(line).size(r.count).wrapping(text::Wrapping::None);
                if scaled || !parts.status {
                    label = label.style(|t| text::Style {
                        color: Some(bar::ink(t)),
                    });
                }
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
                for (icon, action, message) in [
                    (Icon::KeyboardArrowUp, Action::FindPrevious, prev),
                    (Icon::KeyboardArrowDown, Action::FindNext, next),
                ] {
                    let size = if scaled { scale.points(14.) } else { 18. };
                    let mut arrow = bar::find_arrow(
                        ui::icon(icon, size).into(),
                        (!inert).then_some(message),
                        scale,
                    );
                    if scaled && !inert {
                        let name = if action == Action::FindNext {
                            crate::fl!("menu-find-next")
                        } else {
                            crate::fl!("menu-find-previous")
                        };
                        arrow = bar::hover(arrow, shortcuts::hint(name, action));
                    }
                    row = row.push(reach(arrow));
                }
            }
            if let Some(clear) = clear {
                let glyph = Glyph::ClearSearch;
                if scaled {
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
                } else {
                    row = row.push(doc::tool(
                        glyph,
                        crate::fl!("reading-clear-search"),
                        Some(clear),
                        false,
                        r.clear,
                    ));
                }
            }
        }

        let radius = r.radius;
        let field = container(row)
            .width(width)
            .height(r.height)
            .align_y(Center)
            .padding([0., r.padding])
            .clip(true)
            .style(move |t| {
                let (weight, color) = if focused {
                    (if scaled { 1.5 } else { 2. }, bar::search_focus_ring(t))
                } else {
                    (1., bar::search_outline(t))
                };
                container::Style::default()
                    .background(bar::field(t))
                    .color(bar::field_hint(t))
                    .border(iced::border::rounded(radius).width(weight).color(color))
            });
        let pill: Element<'a, M> = ui::drag_region::no_drag(if !scaled {
            iced::widget::opaque(field)
        } else if inert || has_clear {
            field.into()
        } else {
            bar::hover(
                field,
                shortcuts::hint(crate::fl!("pdf-search"), Action::Find),
            )
        });
        let Some(count) = below else { return pill };
        let status = container(count)
            .width(if scaled {
                Length::Shrink
            } else {
                Length::Fixed(width)
            })
            .height(if scaled { 28. } else { 30. })
            .align_y(Center)
            .padding([0., r.padding])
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
        if attach == StatusAttach::Below && !inert {
            popover::attached_below(pill, Some(status), 1.)
        } else {
            iced::widget::column![pill, status].width(width).into()
        }
    }
}
