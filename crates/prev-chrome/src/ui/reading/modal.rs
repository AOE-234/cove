//! Cove Tips, one sheet for every format. It opens on a few
//! everyday tips, and More Tips shows the rest in groups. Each tip shows
//! the icon of the button or menu item it describes, one short line, and
//! its live shortcut, one cap per key.
use super::{
    self as bar, Glyph, MarkGlyph, document,
    reading_scroll::{self, Kind},
};
use crate::shortcuts::Action;
use crate::ui::{self, Icon};
use iced::widget::{Row, button, column, container, mouse_area, opaque, row, space, stack, text};
use iced::{Center, Color, Element, Fill, Length, Padding, Theme};
use std::cell::Cell;

/// The picture beside a tip: the bar's own glyph where the feature has a
/// button, otherwise its menu item's icon.
#[derive(Clone, Copy)]
pub enum TipIcon {
    Glyph(Glyph),
    Mark(MarkGlyph),
    Icon(Icon),
}

pub struct Tip {
    icon: TipIcon,
    title: String,
    line: String,
    keys: Vec<Vec<String>>,
}

impl Tip {
    pub fn new(icon: TipIcon, title: String, line: String) -> Self {
        Self {
            icon,
            title,
            line,
            keys: Vec::new(),
        }
    }

    /// The Folder Bar's keys, for every reader's sheet.
    pub fn step_files() -> Self {
        Self::new(
            TipIcon::Icon(Icon::FolderOpen),
            crate::fl!("tips-step-files"),
            crate::fl!("tips-step-files-line"),
        )
        .keys(&[Action::PreviousFile, Action::NextFile])
    }

    /// The live shortcuts for `actions`; an unbound action shows none.
    pub fn keys(mut self, actions: &[Action]) -> Self {
        self.keys
            .extend(actions.iter().filter_map(|&action| key_caps(action)));
        self
    }

    /// Keys that are not a rebindable shortcut, such as ⌘⌫ or the arrows.
    pub fn caps(mut self, caps: &[&str]) -> Self {
        self.keys
            .push(caps.iter().map(|&cap| cap.to_owned()).collect());
        self
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn line(&self) -> &str {
        &self.line
    }
}

/// A shortcut split into its keys: ⇧⌘A is ⇧, ⌘ and A.
pub fn key_caps(action: Action) -> Option<Vec<String>> {
    let label = document::spoken_label(action)?;
    let key = label.trim_start_matches(['⌃', '⌥', '⇧', '⌘']);
    let mut caps: Vec<String> = label[..label.len() - key.len()]
        .chars()
        .map(String::from)
        .collect();
    caps.extend((!key.is_empty()).then(|| key.to_owned()));
    Some(caps)
}

pub struct TipSheet {
    pub everyday: Vec<Tip>,
    pub groups: Vec<(String, Vec<Tip>)>,
}

pub struct Tips<'a, M> {
    pub sheet: TipSheet,
    pub more: bool,
    /// Flips between the first view and every tip.
    pub toggle_more: M,
    /// The list's visible height, for Page Up and Page Down.
    pub body_height: Option<&'a Cell<f32>>,
}

fn surface(t: &Theme) -> container::Style {
    let surface = bar::menu_surface(t);
    container::Style {
        border: iced::border::rounded(14)
            .width(1)
            .color(surface.border.color),
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                0.48
            } else {
                0.20
            }),
            offset: iced::Vector::new(0., 12.),
            blur_radius: 32.,
        },
        ..surface
    }
}

fn heading<'a, M: 'a>() -> Element<'a, M> {
    let badge = container(ui::icon(Icon::Lightbulb, 18).style(|t| text::Style {
        color: Some(bar::accent(t)),
    }))
    .center_x(30)
    .center_y(30)
    .style(|t| {
        container::Style::default()
            .background(document::selected(t))
            .border(iced::border::rounded(15))
    });
    row![
        badge,
        column![
            text(crate::fl!("reading-tips"))
                .size(17)
                .font(bar::name_font())
                .style(|t| text::Style {
                    color: Some(bar::title(t))
                }),
            text(crate::fl!("tips-subtitle"))
                .size(12)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t))
                }),
        ]
    ]
    .spacing(12)
    .align_y(Center)
    .into()
}

fn footer_button<'a, M: Clone + 'a>(label: String, press: M, primary: bool) -> Element<'a, M> {
    button(container(text(label).size(13).font(bar::name_font())).center_y(28.))
        .height(28)
        .padding([0, if primary { 18 } else { 12 }])
        .style(move |t, status| {
            if primary {
                button::Style {
                    background: Some(bar::cta_fill(t, status).into()),
                    text_color: bar::cta_ink(t),
                    border: iced::border::rounded(8),
                    ..Default::default()
                }
            } else {
                button::Style {
                    text_color: bar::accent(t),
                    ..bar::choice_style(t, status, false)
                }
            }
        })
        .on_press(press)
        .into()
}

fn picture<'a, M: 'a>(icon: TipIcon, big: bool) -> Element<'a, M> {
    let side = if big { 30. } else { 20. };
    let drawn: Element<'a, M> = match icon {
        TipIcon::Glyph(glyph) => glyph.image_at(if big {
            bar::BarScale::Windowed
        } else {
            bar::BarScale::Standard
        }),
        TipIcon::Mark(mark) => mark.image(),
        TipIcon::Icon(icon) => ui::icon(icon, if big { 20. } else { 16. }).into(),
    };
    container(drawn)
        .center_x(side)
        .center_y(side)
        .style(|t| container::Style::default().color(bar::accent(t)))
        .into()
}

fn caps<'a, M: 'a>(keys: &[Vec<String>]) -> Row<'a, M> {
    let face = bar::name_font();
    let mut shortcuts = Row::new().spacing(10).align_y(Center);
    for shortcut in keys {
        let mut caps = Row::new().spacing(3);
        for cap in shortcut {
            let cap_text = text(cap.clone())
                .size(12)
                .font(face)
                .style(|t| text::Style {
                    color: Some(bar::title(t)),
                });
            // One key is a square cap; a named key such as Space grows.
            let cap_box = if cap.chars().count() == 1 {
                container(cap_text).center_x(22)
            } else {
                container(cap_text).padding([0, 7])
            };
            caps = caps.push(cap_box.center_y(22).style(|t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::border::rounded(5))
            }));
        }
        shortcuts = shortcuts.push(caps);
    }
    shortcuts
}

/// A first-view tip: larger, with room around it.
fn everyday<'a, M: 'a>(tip: &Tip) -> Element<'a, M> {
    let face = bar::name_font();
    row![
        picture(tip.icon, true),
        column![
            text(tip.title.clone())
                .size(14)
                .font(face)
                .style(|t| text::Style {
                    color: Some(bar::title(t))
                }),
            text(tip.line.clone()).size(12.5).style(|t| text::Style {
                color: Some(bar::paper_hint(t))
            }),
        ]
        .spacing(2)
        .width(Fill),
        caps(&tip.keys),
    ]
    .spacing(14)
    .align_y(Center)
    .into()
}

/// A tip inside a More Tips group.
fn grouped<'a, M: 'a>(tip: &Tip) -> Element<'a, M> {
    let face = bar::name_font();
    container(
        row![
            picture(tip.icon, false),
            column![
                text(tip.title.clone())
                    .size(13)
                    .font(face)
                    .style(|t| text::Style {
                        color: Some(bar::title(t))
                    }),
                text(tip.line.clone()).size(12).style(|t| text::Style {
                    color: Some(bar::ink(t))
                }),
            ]
            .spacing(1)
            .width(Fill),
            caps(&tip.keys),
        ]
        .spacing(12)
        .align_y(Center),
    )
    .padding([9, 14])
    .width(Fill)
    .into()
}

fn group<'a, M: 'a>(name: &str, tips: &[Tip]) -> Element<'a, M> {
    let mut rows = iced::widget::Column::new();
    for (index, tip) in tips.iter().enumerate() {
        if index != 0 {
            rows = rows.push(container(bar::rule()).padding(Padding::default().left(46)));
        }
        rows = rows.push(grouped(tip));
    }
    column![
        text(name.to_owned())
            .size(11)
            .font(bar::name_font())
            .style(|t| text::Style {
                color: Some(bar::paper_hint(t))
            }),
        container(rows).padding([2, 0]).style(|t| {
            container::Style::default()
                .background(ui::Scheme::of(t).chrome)
                .border(iced::border::rounded(12))
        }),
    ]
    .spacing(6)
    .into()
}

fn list<'a, M: 'a>(sheet: &TipSheet, more: bool) -> Element<'a, M> {
    let mut list = iced::widget::Column::new().spacing(18).width(Fill);
    for tip in &sheet.everyday {
        list = list.push(everyday(tip));
    }
    if more {
        let mut groups = iced::widget::Column::new()
            .spacing(16)
            .padding(Padding::default().top(10));
        for (name, tips) in &sheet.groups {
            groups = groups.push(group(name, tips));
        }
        list = list.push(groups);
    }
    list.into()
}

pub(super) fn scroll<'a, M: Clone + 'a>(
    body: impl Into<Element<'a, M>>,
    kind: Kind,
) -> Element<'a, M> {
    let mut scroll = reading_scroll::scroll(body, kind).height(Length::Shrink);
    if kind == Kind::Page {
        scroll = scroll.id("cove-tips-list");
    }
    reading_scroll::decorate(scroll, kind)
}

pub fn tips<'a, M: Clone + 'static>(
    base: Element<'a, M>,
    content: Tips<'a, M>,
    close: M,
) -> Element<'a, M> {
    let scrim = mouse_area(
        container(space())
            .width(Fill)
            .height(Fill)
            .style(|t: &Theme| {
                let alpha = if t.extended_palette().is_dark {
                    0.48
                } else {
                    0.28
                };
                container::Style::default().background(Color::BLACK.scale_alpha(alpha))
            }),
    )
    .on_press(close.clone());
    let Tips {
        sheet,
        more,
        toggle_more,
        body_height,
    } = content;
    let card = iced::widget::responsive(move |size| {
        const HEADER: f32 = 66.;
        const FOOTER: f32 = 52.;
        let bar_height = crate::title_bar_macos::PDF_BAR_HEIGHT;
        let top = if size.height >= 480. {
            bar_height + 8.
        } else {
            24.
        };
        let height = ((size.height - top - 24.).clamp(260., 590.) - HEADER - FOOTER - 2.).max(140.);
        if let Some(body_height) = body_height {
            body_height.set(height);
        }
        let toggle = if more {
            crate::fl!("tips-fewer")
        } else {
            crate::fl!("tips-more")
        };
        let card = container(column![
            container(heading())
                .padding(Padding {
                    top: 20.,
                    right: 22.,
                    bottom: 14.,
                    left: 22.
                })
                .height(HEADER)
                .align_y(Center),
            bar::rule(),
            container(scroll(
                container(list(&sheet, more)).padding([22, 26]),
                Kind::Page
            ))
            .max_height(height),
            bar::rule(),
            container(row![
                footer_button(toggle, toggle_more.clone(), false),
                space::horizontal(),
                footer_button(crate::fl!("tips-done"), close.clone(), true),
            ])
            .padding([12, 16])
            .height(FOOTER)
            .align_y(Center),
        ])
        .width((size.width - 48.).clamp(300., 560.))
        .style(surface);
        container(opaque(card))
            .padding(Padding {
                top,
                ..Padding::new(24.)
            })
            .center(Fill)
            .into()
    });
    stack![base, opaque(stack![scrim, card])].into()
}
