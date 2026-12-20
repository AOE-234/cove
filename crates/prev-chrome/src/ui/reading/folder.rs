//! Shared folder controls for the three readers. The app owns opening and saving.
use super::reading_scroll::{self, Kind};
use super::{self as bar, SymbolTint};
use crate::ui::{Icon, Outside, bound::Bound};
use iced::widget::{
    button, column, container, image, opaque, pin, row, scrollable, space, stack, text,
};
use iced::{Center, Color, Element, Event, Fill, Theme, mouse};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

#[derive(Debug, Clone)]
pub enum Action {
    Go(PathBuf),
    Drag(PathBuf),
    Tick(PathBuf),
    Options,
    Bar,
    Sidebar,
    Track,
    Skip,
    Panel,
    List(bool),
    Scroll(f32),
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Preferences {
    pub hide_bar: bool,
    pub sidebar: bool,
    pub track: bool,
    pub skip: bool,
    pub graded: BTreeSet<PathBuf>,
}

#[derive(Default)]
pub struct Folder {
    pub bounds: std::cell::Cell<iced::Rectangle>,
    pub scanned: Option<PathBuf>,
    pub files: Arc<[PathBuf]>,
    pub current: usize,
    pub prefs: Arc<Preferences>,
    pub options: bool,
    pub panel: bool,
    pub list: bool,
    pub offset: f32,
    pub previews: BTreeMap<PathBuf, Option<image::Handle>>,
    pub loading: Option<PathBuf>,
}

const PITCH: f32 = 112.;
type Item<'a> = Element<'a, Action>;

impl Folder {
    pub fn neighbor(&self, forward: bool) -> Option<&PathBuf> {
        let available = |path: &&PathBuf| {
            !self.prefs.track || !self.prefs.skip || !self.prefs.graded.contains(*path)
        };
        if forward {
            self.files.iter().skip(self.current + 1).find(available)
        } else {
            self.files.iter().take(self.current).rev().find(available)
        }
    }

    pub fn center(&mut self, width: f32) {
        self.offset = (self.current as f32 + 0.5) * PITCH - width / 2.;
        self.scroll(0., width);
    }

    pub fn scroll(&mut self, delta: f32, width: f32) {
        self.offset =
            (self.offset + delta).clamp(0., (self.files.len() as f32 * PITCH - width).max(0.));
    }

    pub fn visible(&self, width: f32) -> std::ops::Range<usize> {
        let first = (self.offset / PITCH) as usize;
        first
            ..self
                .files
                .len()
                .min(first + (width / PITCH).ceil() as usize + 1)
    }

    fn header(&self) -> Item<'_> {
        let name = self.files[self.current]
            .parent()
            .and_then(|p| p.file_name())
            .unwrap_or_default();
        let count = if self.prefs.track {
            let graded = self
                .files
                .iter()
                .filter(|p| self.prefs.graded.contains(*p))
                .count();
            format!("{graded} of {} graded", self.files.len())
        } else {
            format!("{} files", self.files.len())
        };
        row![
            label(name.to_string_lossy().into_owned(), 12.5).width(Fill),
            text(count).size(12).style(hint)
        ]
        .align_y(Center)
        .spacing(6)
        .width(Fill)
        .into()
    }

    fn file(&self, i: usize, preview: bool, side: bool) -> Item<'_> {
        let path = &self.files[i];
        let selected = i == self.current;
        let graded = self.prefs.track && self.prefs.graded.contains(path);
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        let name = if preview {
            path.file_stem()
        } else {
            path.file_name()
        }
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
        let room = if preview {
            99.
        } else {
            (if side { 150. } else { 212. }) - if self.prefs.track { 26. } else { 0. }
        };
        let (name, shortened) =
            bar::file_label(&name, None, if preview { 11.5 } else { 12.5 }, room);
        let content: Item<'_> = if preview {
            let picture: Item<'_> = match self.previews.get(path) {
                Some(Some(handle)) => image(handle.clone()).width(Fill).height(Fill).into(),
                _ => bar::sf_symbol("doc", Icon::Draft, 26., 32, false, SymbolTint::Hint),
            };
            let mut face = stack![
                container(picture)
                    .center_x(100)
                    .center_y(78)
                    .style(bar::paper)
            ];
            if graded {
                face = face.push(container(check(true)).align_right(Fill).padding(4));
            }
            column![
                face,
                label(name, 11.5).center().width(Fill),
                text(ext).size(10).style(hint)
            ]
            .align_x(Center)
            .spacing(3)
            .width(100)
            .into()
        } else {
            let mut line = row![label(name, 12.5).width(Fill)]
                .align_y(Center)
                .spacing(6);
            if !side {
                line = line.push(text(ext).size(11).style(hint));
            }
            line.width(Fill).height(26).into()
        };
        let tile = button(content)
            .clip(true)
            .padding(if preview { [5, 4] } else { [0, 8] })
            .height(if preview { 122 } else { 26 })
            .width(if preview {
                iced::Length::Fixed(108.)
            } else {
                Fill
            })
            .style(move |t, s| {
                let mut style = bar::sidebar_row_style(t, s, selected);
                if selected && preview {
                    style.border = iced::border::rounded(9).width(1.5).color(coral(t));
                    style.background = Some(coral(t).scale_alpha(0.1).into());
                }
                style
            })
            .on_press(Action::Go(path.clone()));
        let target = bar::title_drag(tile.into(), Some(Action::Drag(path.clone())));
        let target = if shortened {
            bar::file_reveal(
                target,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                None,
                bar::FilePlacement::Beside,
            )
        } else {
            target
        };
        let target: Item<'_> = if !preview && self.prefs.track {
            row![
                target,
                button(check(graded))
                    .width(26)
                    .height(26)
                    .padding(5)
                    .on_press(Action::Tick(path.clone()))
                    .style(|t, s| bar::sidebar_row_style(t, s, false))
            ]
            .align_y(Center)
            .into()
        } else {
            target
        };
        Bound::new(path.clone(), target).into()
    }

    fn rows(&self, side: bool) -> Item<'_> {
        let rows = iced::widget::Column::with_children(
            (0..self.files.len()).map(|i| self.file(i, false, side)),
        )
        .width(Fill);
        let rows = container(rows).padding(iced::Padding::default().right(11));
        let scroll = reading_scroll::scroll(rows, Kind::Sidebar)
            .initial_offset(scrollable::AbsoluteOffset {
                x: 0.,
                y: self.current.saturating_sub(2) as f32 * 26.,
            })
            .width(Fill)
            .height(Fill);
        reading_scroll::decorate(scroll, Kind::Sidebar)
    }

    pub fn menu<'a, M: Clone + 'a>(
        &'a self,
        rename: Element<'a, M>,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        if self.files.len() < 2 {
            return rename;
        }
        let p = &self.prefs;
        let mut body = column![
            bar::rule(),
            self.header(),
            container(self.rows(false)).height((self.files.len().min(6) * 26) as f32)
        ]
        .spacing(5)
        .padding([6, 8]);
        if p.track {
            body = body.push(
                button(
                    row![check(p.skip), text("Skip graded files").size(12.5)]
                        .spacing(8)
                        .align_y(Center),
                )
                .padding([4, 8])
                .width(Fill)
                .on_press(Action::Skip)
                .style(|t, s| bar::sidebar_row_style(t, s, false)),
            );
        }
        let arrow = if self.options {
            "chevron.down"
        } else {
            "chevron.right"
        };
        body = body.push(bar::rule()).push(
            button(
                row![
                    symbol(arrow, SymbolTint::Hint),
                    text("Folder options").size(12.5)
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([4, 6])
            .width(Fill)
            .on_press(Action::Options)
            .style(|t, s| bar::sidebar_row_style(t, s, false)),
        );
        if self.options {
            for (title, on, action) in [
                ("Show Bottom Bar", !p.hide_bar, Action::Bar),
                ("Show Folder Sidebar", p.sidebar, Action::Sidebar),
                ("Track Graded", p.track, Action::Track),
            ] {
                let knob = container(space()).width(13).height(13).style(|_| {
                    container::Style::default()
                        .background(Color::WHITE)
                        .border(iced::border::rounded(7))
                });
                let switch = container(knob)
                    .width(28)
                    .padding(2)
                    .align_x(if on {
                        iced::alignment::Horizontal::Right
                    } else {
                        iced::alignment::Horizontal::Left
                    })
                    .style(move |t| {
                        container::Style::default()
                            .background(if on {
                                bar::active_ink(t)
                            } else {
                                bar::hairline(t)
                            })
                            .border(iced::border::rounded(9))
                    });
                body = body.push(
                    button(row![text(title).size(12.5).width(Fill), switch].align_y(Center))
                        .padding([3, 8])
                        .width(Fill)
                        .on_press(action)
                        .style(|t, s| bar::sidebar_row_style(t, s, false)),
                );
            }
        }
        let options: Item<'_> = body.into();
        container(scrollable(column![
            rename,
            options.map(move |a| send(Outside::new(a)))
        ]))
        .max_height(460)
        .style(bar::menu_surface)
        .into()
    }

    fn sidebar(&self) -> Item<'_> {
        let list = column![self.header(), self.rows(true)]
            .spacing(10)
            .padding([12, 8])
            .width(Fill)
            .height(Fill);
        bar::frame::sidebar(list, 196.)
    }

    fn bar(&self) -> Item<'_> {
        let arrow = |forward| {
            let target = self.neighbor(forward);
            button(
                container(symbol(
                    if forward {
                        "chevron.right"
                    } else {
                        "chevron.left"
                    },
                    if target.is_some() {
                        SymbolTint::Ink
                    } else {
                        SymbolTint::Disabled
                    },
                ))
                .center_x(30)
                .center_y(28),
            )
            .padding(0)
            .on_press_maybe(target.cloned().map(Action::Go))
            .style(|t, s| bar::sidebar_row_style(t, s, false))
        };
        let mut count = row![
            symbol("folder", SymbolTint::Active),
            text(format!("File {} of {}", self.current + 1, self.files.len())).size(12.5)
        ]
        .spacing(7)
        .align_y(Center);
        if self.prefs.track && self.prefs.graded.contains(&self.files[self.current]) {
            count = count.push(check(true));
        }
        let count = count.push(symbol(
            if self.panel {
                "chevron.down"
            } else {
                "chevron.up"
            },
            SymbolTint::Ink,
        ));
        let toggle = button(container(count).center_y(28))
            .padding([0, 9])
            .on_press(Action::Panel)
            .style(|t, s| bar::choice_style(t, s, self.panel));
        column![
            bar::rule(),
            container(
                row![arrow(false), toggle, arrow(true)]
                    .spacing(2)
                    .align_y(Center)
            )
            .center_x(Fill)
            .center_y(39)
            .style(bar::paper)
        ]
        .into()
    }

    fn panel(&self) -> Item<'_> {
        let segment = |title: &'static str, list| {
            button(text(title).size(12))
                .padding([3, 10])
                .on_press(Action::List(list))
                .style(move |t, s| bar::segment_style(t, s, self.list == list))
        };
        let picker = container(row![segment("Previews", false), segment("List", true)])
            .padding(2)
            .style(|t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::border::rounded(8))
            });
        let body = if self.list {
            self.rows(false)
        } else {
            iced::widget::responsive(move |size| {
                let mut cards = stack![space().width(Fill).height(Fill)];
                let left =
                    ((size.width - self.files.len() as f32 * PITCH) / 2.).max(0.) - self.offset;
                for i in self.visible(size.width) {
                    cards = cards.push(
                        pin(self.file(i, true, false))
                            .x(left + i as f32 * PITCH)
                            .y(12),
                    );
                }
                container(cards).width(Fill).height(Fill).clip(true).into()
            })
            .into()
        };
        let panel = container(
            column![
                row![self.header(), picker].spacing(12).align_y(Center),
                container(body).height(150)
            ]
            .spacing(6),
        )
        .padding(8)
        .width(Fill)
        .style(bar::menu_surface);
        let panel = Bound::new(self.list, panel).observe(move |event, cursor, bounds| {
            if !self.list
                && cursor.is_over(bounds)
                && let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
            {
                let (x, y) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 42., y * 42.),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                return Some((
                    Action::Scroll(if x.abs() > y.abs() { -x } else { -y }),
                    true,
                ));
            }
            None
        });
        container(opaque(panel))
            .padding([6, 10])
            .align_bottom(Fill)
            .width(Fill)
            .into()
    }

    /// Keep the reading surface in the same widget slot when the controls change.
    pub fn frame<'a, M: Clone + 'a>(
        &'a self,
        body: Element<'a, M>,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let shown = self.files.len() > 1;
        let map = move |a| send(Outside::new(a));
        let side = (shown && self.prefs.sidebar).then(|| self.sidebar().map(map));
        let mut content = stack![body].width(Fill).height(Fill);
        let bar = shown && !self.prefs.hide_bar;
        if bar && self.panel {
            content = content.push(self.panel().map(map));
        }
        let main = column![content]
            .extend(bar.then(|| self.bar().map(map)))
            .width(Fill)
            .height(Fill);
        row![
            bar::frame::left_panel(side),
            crate::ui::probe::probe(main, &self.bounds)
        ]
        .height(Fill)
        .width(Fill)
        .into()
    }
}

fn symbol(name: &'static str, tint: SymbolTint) -> Item<'static> {
    bar::sf_symbol(name, Icon::FolderOpen, 12., 16, true, tint)
}
fn coral(t: &Theme) -> Color {
    bar::tone(t, 0xee6a4d, 0xff9278)
}
fn check(done: bool) -> Item<'static> {
    bar::sf_symbol_tinted(
        if done {
            "checkmark.circle.fill"
        } else {
            "circle"
        },
        14.,
        16,
        16.,
        true,
        move |t| if done { coral(t) } else { bar::muted(t) },
        || 1.,
    )
}
fn hint(t: &Theme) -> text::Style {
    text::Style {
        color: Some(bar::paper_hint(t)),
    }
}
fn label(value: String, size: f32) -> text::Text<'static> {
    text(value).size(size).wrapping(text::Wrapping::None)
}
