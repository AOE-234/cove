//! Shared folder controls for the three readers. The app owns opening and saving.
mod floating;
mod page;
mod rows;
use super::reading_scroll::{self, Kind};
use super::{self as bar, SymbolTint, document::grouped_number};
use crate::ui::{Icon, Outside, bound::Bound, key_button};
use iced::widget::{
    button, column, container, image, opaque, pin, row, scrollable, space, stack, text,
};
use iced::{Center, Color, Element, Event, Fill, Theme, mouse};
use page::DRAWER;
pub use page::Trouble;
use rows::{ROW, Rows};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

#[derive(Debug, Clone)]
pub enum Action {
    Go(PathBuf),
    Step(bool),
    Reveal,
    Details,
    Drag(PathBuf),
    Tick(PathBuf),
    Options,
    Expand,
    Bar(Mode),
    Edge(Edge),
    Choose(Option<Choice>),
    Context(bool),
    Sidebar,
    Checkmarks,
    Skip,
    Panel,
    ClosePanel,
    List(bool),
    Scroll(f32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    Always,
    #[default]
    AutoHide,
    Off,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Always, Self::AutoHide, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Always => "Always",
            Self::AutoHide => "Auto-Hide",
            Self::Off => "Off",
        }
    }
}

/// The Folder Options setting whose pop-up menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Bar,
    Position,
}

/// The window edge the Folder Bar docks on; its drawer opens away from it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Self; 4] = [Self::Bottom, Self::Top, Self::Left, Self::Right];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Top => "Top",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub mode: Mode,
    pub edge: Edge,
    pub expanded: bool,
    pub options: bool,
    pub list: bool,
    pub sidebar: bool,
    #[serde(alias = "track")]
    pub checkmarks: bool,
    pub skip: bool,
    #[serde(alias = "graded")]
    pub checked: BTreeSet<PathBuf>,
}

#[derive(Clone, Default)]
pub struct Folder {
    pub bounds: std::cell::Cell<iced::Rectangle>,
    pub scanned: Option<PathBuf>,
    pub files: Arc<[PathBuf]>,
    pub current: usize,
    pub prefs: Arc<Preferences>,
    pub panel: bool,
    pub context: bool,
    pub details: bool,
    pub choosing: Option<Choice>,
    pub peek: Option<iced::time::Instant>,
    /// Whether the bar was showing when last drawn. A step to another file
    /// rebuilds the reader around it; the bar carries on as it was.
    pub shown: std::cell::Cell<bool>,
    pub offset: f32,
    pub previews: BTreeMap<PathBuf, Option<image::Handle>>,
    /// Keep the slot until the worker returns, even after a save or close
    /// invalidates its answer.
    pub loading: BTreeMap<PathBuf, bool>,
    /// The last tally of checked files, and the two lists it is of.
    tally: RefCell<(Arc<[PathBuf]>, Arc<Preferences>, usize)>,
}

/// Preview cards sit side by side in a top or bottom drawer, stacked in a side one.
const PITCH: f32 = 112.;
const STACK_PITCH: f32 = 130.;
/// A side drawer's width and the room its header rows take from its height.
const SIDE_DRAWER: f32 = 240.;
const SIDE_CHROME: f32 = 92.;
/// The bar's inset from its window edge, and how thick it is: the pill's
/// height on the top or bottom, the slim capsule's width on a side.
const INSET: f32 = 10.;
pub const BAR: f32 = 38.;
const SIDE: f32 = 30.;
/// How tall the pill's controls are, and how long an arrow is where there is
/// room for it.
const CELL: f32 = BAR - 6.;
const ARROW: f32 = 50.;
/// The room the folder icon and "File" take before the numbers.
const NAME: f32 = 50.;
/// The bar, its inset and an 8 pt gap: where the page and the drawer stop.
const REACH: f32 = INSET + BAR + 8.;
/// The file list in the file name menu never shrinks for Folder Options.
const LIST: f32 = 156.;
const POPUP: f32 = 118.;
type Item<'a> = Element<'a, Action>;

impl Folder {
    pub fn peek(&mut self) {
        self.peek = (self.prefs.mode == Mode::AutoHide).then(iced::time::Instant::now);
    }

    pub fn neighbor(&self, forward: bool) -> Option<&PathBuf> {
        let available = |path: &&PathBuf| {
            !self.prefs.checkmarks || !self.prefs.skip || !self.prefs.checked.contains(*path)
        };
        if forward {
            self.files.iter().skip(self.current + 1).find(available)
        } else {
            self.files.iter().take(self.current).rev().find(available)
        }
    }

    fn pitch(&self) -> f32 {
        if self.prefs.edge.side() {
            STACK_PITCH
        } else {
            PITCH
        }
    }

    /// `span` is the preview strip's length: its width, or its height in a side drawer.
    pub fn center(&mut self, span: f32) {
        self.offset = (self.current as f32 + 0.5) * self.pitch() - span / 2.;
        self.scroll(0., span);
    }

    pub fn scroll(&mut self, delta: f32, span: f32) {
        self.offset = (self.offset + delta)
            .clamp(0., (self.files.len() as f32 * self.pitch() - span).max(0.));
    }

    pub fn visible(&self, span: f32) -> std::ops::Range<usize> {
        let pitch = self.pitch();
        let first = (self.offset / pitch) as usize;
        first
            ..self
                .files
                .len()
                .min(first + (span / pitch).ceil() as usize + 1)
    }

    /// The current file's place in the folder: "13 of 15".
    fn count(&self) -> String {
        let [at, total] = [self.current + 1, self.files.len()].map(grouped_number);
        format!("{at} of {total}")
    }

    /// How many of the folder's files are checked, counted again only once the
    /// files or the checkmarks change.
    fn checked(&self) -> usize {
        let mut tally = self.tally.borrow_mut();
        let (files, prefs, _) = &*tally;
        if !(Arc::ptr_eq(files, &self.files) && Arc::ptr_eq(prefs, &self.prefs)) {
            let checked = |path: &&PathBuf| self.prefs.checked.contains(*path);
            let count = self.files.iter().filter(checked).count();
            *tally = (self.files.clone(), self.prefs.clone(), count);
        }
        tally.2
    }

    fn header(&self, disclosure: bool) -> Item<'_> {
        let name = self
            .files
            .get(self.current)
            .and_then(|path| path.parent())
            .and_then(|p| p.file_name())
            .unwrap_or_default();
        // One "of" count per line: the checked tally follows the position.
        let mut count = if disclosure {
            format!("File {}", self.count())
        } else {
            format!("{} files", grouped_number(self.files.len()))
        };
        if self.prefs.checkmarks {
            count += &format!(" · {} checked", self.checked());
        }
        row![
            container(label(name.to_string_lossy().into_owned(), 12.5))
                .width(Fill)
                .clip(true),
            text(count).size(12).style(hint)
        ]
        .align_y(Center)
        .spacing(6)
        .width(Fill)
        .into()
    }

    fn file(&self, i: usize, preview: bool, side: bool) -> Item<'_> {
        let Some(path) = self.files.get(i) else {
            return space().into();
        };
        let selected = i == self.current;
        let checked = self.prefs.checkmarks && self.prefs.checked.contains(path);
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
            (if side { 150. } else { 201. }) - if self.prefs.checkmarks { 26. } else { 0. }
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
            if checked {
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
            line.width(Fill).height(ROW).into()
        };
        let tile = button(content)
            .clip(true)
            .padding(if preview { [5, 4] } else { [0, 8] })
            .height(if preview { 122. } else { ROW })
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
        let target: Item<'_> = if !preview && self.prefs.checkmarks {
            let row = |t: &Theme, s| bar::sidebar_row_style(t, s, false);
            row![target, self.tick(i, ROW, row, false)]
                .align_y(Center)
                .into()
        } else {
            target
        };
        Bound::new(path.clone(), target).into()
    }

    fn rows(&self, side: bool) -> Item<'_> {
        let start = self.current.saturating_sub(2) as f32 * ROW;
        iced::widget::responsive(move |size| {
            // The scroll bar's lane stays clear of the checkmarks.
            let rows = container(Rows::new(self, side, size.height, start))
                .padding(iced::Padding::default().right(11));
            let scroll = reading_scroll::scroll(rows, Kind::Sidebar)
                .initial_offset(scrollable::AbsoluteOffset { x: 0., y: start })
                .width(Fill)
                .height(Fill);
            reading_scroll::decorate(scroll, Kind::Sidebar)
        })
        .into()
    }

    /// The file name menu: the one-line rename, then the folder's files and,
    /// tucked under Folder Options, every folder setting.
    pub fn menu<'a, M: Clone + 'a>(
        &'a self,
        rename: Element<'a, M>,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let mut card = column![rename].height(iced::Shrink);
        if self.files.len() > 1 && self.current < self.files.len() {
            card = card.push(self.options().map(move |a| send(Outside::new(a))));
        }
        container(card)
            .height(iced::Shrink)
            .style(bar::menu_surface)
            .into()
    }

    fn options(&self) -> Item<'_> {
        let p = &self.prefs;
        let files = row![symbol("folder", SymbolTint::Active), self.header(true)]
            .spacing(7)
            .align_y(Center);
        // Every row's box shares the rename field's 9 pt inset, so their
        // text shares its left edge; the rule sits as far below the field
        // as the field sits below the top.
        let mut body = column![
            bar::rule(),
            disclosure(files.into(), p.expanded, Action::Expand)
        ]
        .spacing(2)
        .padding(iced::Padding::from(bar::NAME_POPOVER_PADDING).top(0))
        .height(iced::Shrink);
        if !p.expanded {
            return body.into();
        }
        // A short window takes room from the list rather than cutting off the settings.
        let height = (self.files.len() as f32 * ROW).min(LIST);
        body = body
            .push(container(self.rows(false)).height(Fill).max_height(height))
            .push(bar::rule())
            .push(disclosure(
                text("Folder Options").size(12.5).width(Fill).into(),
                p.options,
                Action::Options,
            ));
        if p.options {
            let setting = |title: &'static str, control: Item<'static>| {
                row![text(title).size(12.5).style(ink).width(Fill), control]
                    .align_y(Center)
                    .height(28)
                    .padding(iced::Padding::new(0.).left(8.))
            };
            body = body
                .push(setting(
                    "Folder Bar",
                    self.popup(
                        Choice::Bar,
                        p.mode.label(),
                        Mode::ALL.map(|m| (m.label(), m == p.mode, Action::Bar(m))),
                    ),
                ))
                .push(setting(
                    "Position",
                    self.popup(
                        Choice::Position,
                        p.edge.label(),
                        Edge::ALL.map(|e| (e.label(), e == p.edge, Action::Edge(e))),
                    ),
                ))
                .push(switch(
                    "Show Folder Sidebar",
                    p.sidebar,
                    Action::Sidebar,
                    false,
                ))
                .push(switch(
                    "Show Checkmarks",
                    p.checkmarks,
                    Action::Checkmarks,
                    false,
                ));
            if p.checkmarks {
                body = body.push(switch("Skip Checked Files", p.skip, Action::Skip, true));
            }
        }
        body.into()
    }

    /// A pop-up button showing `value`; its menu opens beneath it.
    fn popup<const N: usize>(
        &self,
        which: Choice,
        value: &'static str,
        choices: [(&'static str, bool, Action); N],
    ) -> Item<'static> {
        let open = self.choosing == Some(which);
        let face = row![
            text(value).size(12).width(Fill),
            bar::sf_symbol(
                "chevron.up.chevron.down",
                Icon::FolderOpen,
                9.,
                12,
                true,
                SymbolTint::Hint
            )
        ]
        .align_y(Center);
        let face = button(container(face).center_y(Fill))
            .width(POPUP)
            .height(22)
            .padding(iced::Padding::from([0, 6]).left(9))
            .on_press(Action::Choose((!open).then_some(which)))
            .style(move |t, s| button::Style {
                background: Some(
                    if open || matches!(s, button::Status::Hovered | button::Status::Pressed) {
                        bar::tool_sel_fill(t)
                    } else {
                        bar::field(t)
                    }
                    .into(),
                ),
                text_color: bar::title(t),
                border: iced::border::rounded(6),
                ..Default::default()
            });
        let menu = open.then(|| {
            let rows = choices.map(|(title, on, action)| choice(on, title, action));
            container(iced::widget::Column::with_children(rows))
                .padding(4)
                .style(bar::menu_surface)
                .into()
        });
        bar::popover::anchored_popover(
            face,
            menu,
            bar::popover::Placement::BelowEnd { width: POPUP + 8. },
            true,
            Action::Choose(None),
        )
    }

    fn sidebar(&self) -> Item<'_> {
        let list = column![self.header(false), self.rows(true)]
            .spacing(10)
            .padding([12, 8])
            .width(Fill)
            .height(Fill);
        bar::frame::sidebar(list, 196.)
    }

    /// File `i`'s checkmark. The list looks after its own checkmarks' `keys`,
    /// as most of them are out of sight.
    fn tick(
        &self,
        i: usize,
        side: f32,
        style: fn(&Theme, button::Status) -> button::Style,
        keys: bool,
    ) -> Item<'_> {
        let Some(path) = self.files.get(i) else {
            return space().into();
        };
        let done = self.prefs.checked.contains(path);
        let tick = button(container(check(done)).center(Fill))
            .width(side)
            .height(side)
            .padding(0)
            .on_press(Action::Tick(path.clone()))
            .style(style);
        let tick = if keys {
            key_button::button(tick, Action::Tick(path.clone()))
        } else {
            tick.into()
        };
        crate::ui::component::tip_above(
            tick,
            if done {
                "Uncheck file"
            } else {
                "Check off file"
            },
        )
    }

    /// The slim capsule's controls are 24 pt wide, more for a total past 999.
    fn side_width(&self) -> f32 {
        SIDE - 6. + self.files.len().ilog10().saturating_sub(2) as f32 * 7.
    }

    /// A thin rounded track, filled in coral as far through the folder as
    /// the current file.
    fn progress(&self, width: f32) -> Item<'_> {
        let done = (self.current + 1) as f32 / self.files.len().max(1) as f32;
        let round = iced::border::rounded(1);
        let fill = container(space())
            .width(width * done.clamp(0., 1.))
            .height(2)
            .style(move |t| container::Style {
                border: round,
                ..container::Style::default().background(coral(t))
            });
        container(fill)
            .width(width)
            .height(2)
            .style(move |t| container::Style {
                border: round,
                ..container::Style::default().background(bar::ink(t).scale_alpha(0.22))
            })
            .into()
    }

    /// The preview strip's length in a window of `window` size.
    pub fn span(&self, window: iced::Size) -> f32 {
        let actual = self.bounds.get();
        if self.prefs.edge.side() {
            let height = if actual.height > 0. {
                actual.height
            } else {
                window.height
            };
            (height - SIDE_CHROME).max(1.)
        } else {
            let width = if actual.width > 0. {
                actual.width
            } else if self.prefs.sidebar {
                window.width - 196.
            } else {
                window.width
            };
            (width - 36.).max(1.)
        }
    }

    fn bar(&self, canvas: iced::Size, around: u16) -> Item<'_> {
        let edge = self.prefs.edge;
        let side = edge.side();
        // The number's room fits its widest value, so stepping never moves an arrow.
        let digits = self.files.len().ilog10() as f32;
        let number = 34. + digits * 16. + if digits < 3. { 0. } else { 8. };
        let tick = if self.prefs.checkmarks { CELL + 1. } else { 0. };
        // What each arrow could have beside a count this long.
        let share = |count: f32| (canvas.width - 2. * (INSET + 4.) - count - tick) / 2.;
        // In a narrow pane the space around the words goes first, then the
        // folder icon and "File"; the numbers always stay.
        let (named, spare) = [(true, 16.), (true, 6.)]
            .into_iter()
            .find(|(_, spare)| share(number + NAME + spare) >= 22.)
            .unwrap_or((false, 2.));
        let group = number + if named { NAME } else { 0. };
        let count = group + spare;
        let tight = spare < 16.;
        let length = if side {
            36.
        } else {
            share(count).clamp(22., ARROW)
        };
        let arrow = |forward| {
            let target = self.neighbor(forward);
            let face = container(symbol(
                match (side, forward) {
                    (false, false) => "chevron.left",
                    (false, true) => "chevron.right",
                    (true, false) => "chevron.up",
                    (true, true) => "chevron.down",
                },
                if target.is_some() {
                    SymbolTint::Ink
                } else {
                    SymbolTint::Disabled
                },
            ));
            let face = if side {
                face.center_x(Fill).center_y(length)
            } else {
                face.center_x(length).center_y(CELL)
            };
            let arrow = button(face)
                .padding(0)
                .on_press_maybe(target.map(|_| Action::Step(forward)))
                .style(cell);
            match target {
                Some(path) => crate::ui::component::tip_above(
                    key_button::button(arrow, Action::Step(forward)),
                    page::step_tip(forward, path),
                ),
                None => arrow.into(),
            }
        };
        let face: Item<'_> = if side {
            // The slim capsule stacks the count small: 43 over its progress over 57.
            let stacked = column![
                label((self.current + 1).to_string(), 11.5).font(bar::name_font()),
                self.progress(18.),
                text(self.files.len().to_string()).size(10).style(hint)
            ]
            .spacing(3)
            .align_x(Center);
            container(stacked).center_x(Fill).padding([6, 0]).into()
        } else {
            let line = row![]
                .extend(named.then(|| {
                    row![
                        symbol("folder", SymbolTint::Active),
                        space().width(6),
                        label("File".to_owned(), 13.5),
                        space().width(4)
                    ]
                    .align_y(Center)
                    .into()
                }))
                .push(label(self.count(), 13.5))
                .align_y(Center);
            // As much room above as the line takes below, so the icon and count
            // stay on the arrows' centre line.
            let stacked = column![space().height(2), line, self.progress(group)]
                .spacing(2)
                .align_x(Center);
            container(stacked).center_x(count).center_y(CELL).into()
        };
        let toggle = button(face)
            .padding(0)
            .on_press(Action::Panel)
            .style(move |t, s| button::Style {
                // Squarer where the coral line runs the fill's whole width.
                border: iced::border::rounded(if side || tight { 8. } else { CELL / 2. }),
                ..bar::choice_style(t, s, self.panel)
            });
        let toggle = key_button::button(toggle, Action::Panel);
        let tick = self
            .prefs
            .checkmarks
            .then(|| self.tick(self.current, if side { 24. } else { CELL }, cell, true));
        let controls: Item<'_> = if side {
            column![arrow(false), toggle]
                .extend(tick)
                .push(arrow(true))
                .align_x(Center)
                .spacing(1)
                .width(self.side_width())
                .into()
        } else {
            row![arrow(false), toggle]
                .extend(tick)
                .push(arrow(true))
                .align_y(Center)
                .spacing(1)
                .into()
        };
        let radius = if side { SIDE } else { BAR } / 2.;
        let pill = container(controls)
            .padding(3)
            .style(move |t| container::Style {
                border: iced::border::rounded(radius)
                    .width(1)
                    .color(bar::hairline(t)),
                background: bar::paper(t).background,
                ..bar::menu_surface(t)
            });
        let context = self.context.then(|| {
            let modes = Mode::ALL.map(|m| choice(m == self.prefs.mode, m.label(), Action::Bar(m)));
            let edges = Edge::ALL.map(|e| choice(e == edge, e.label(), Action::Edge(e)));
            // Folder Options' switches, by the same names.
            let p = &self.prefs;
            let switches = [
                choice(p.sidebar, "Show Folder Sidebar", Action::Sidebar),
                choice(p.checkmarks, "Show Checkmarks", Action::Checkmarks),
            ]
            .into_iter()
            .chain(
                p.checkmarks
                    .then(|| choice(p.skip, "Skip Checked Files", Action::Skip)),
            );
            let rule = || container(bar::rule()).padding([4, 8]);
            container(
                iced::widget::Column::with_children(modes)
                    .push(rule())
                    .extend(edges)
                    .push(rule())
                    .extend(switches),
            )
            .padding(5)
            .style(bar::menu_surface)
            .into()
        });
        let anchor = container(bar::popover::anchored_popover(
            floating::pill(self, canvas, around, pill.into()),
            context,
            bar::popover::Placement::AnchoredCenter { width: 180. },
            true,
            Action::Context(false),
        ));
        match edge {
            Edge::Bottom => anchor
                .center_x(Fill)
                .align_bottom(Fill)
                .padding(iced::padding::bottom(INSET)),
            Edge::Top => anchor
                .center_x(Fill)
                .align_top(Fill)
                .padding(iced::padding::top(INSET)),
            Edge::Left => anchor
                .center_y(Fill)
                .align_left(Fill)
                .padding(iced::padding::left(INSET)),
            Edge::Right => anchor
                .center_y(Fill)
                .align_right(Fill)
                .padding(iced::padding::right(INSET)),
        }
        .into()
    }

    fn panel(&self) -> Item<'_> {
        let edge = self.prefs.edge;
        let side = edge.side();
        let segment = |title: &'static str, list| {
            button(text(title).size(12))
                .padding([3, 10])
                .on_press(Action::List(list))
                .style(move |t, s| bar::segment_style(t, s, self.prefs.list == list))
        };
        let picker = container(row![segment("Previews", false), segment("List", true)])
            .padding(2)
            .style(|t| {
                container::Style::default()
                    .background(bar::field(t))
                    .border(iced::border::rounded(8))
            });
        let body = if self.prefs.list {
            self.rows(false)
        } else {
            iced::widget::responsive(move |size| {
                let mut cards = stack![space().width(Fill).height(Fill)];
                let pitch = self.pitch();
                let length = if side { size.height } else { size.width };
                let start = ((length - self.files.len() as f32 * pitch) / 2.).max(0.) - self.offset;
                for i in self.visible(length) {
                    let along = start + i as f32 * pitch;
                    let card = pin(self.file(i, true, false));
                    cards = cards.push(if side {
                        card.x((size.width - 108.) / 2.).y(along + 4.)
                    } else {
                        card.x(along).y(12)
                    });
                }
                container(cards).width(Fill).height(Fill).clip(true).into()
            })
            .into()
        };
        let header: Item<'_> = if side {
            column![self.header(false), picker].spacing(6).into()
        } else {
            row![self.header(false), picker]
                .spacing(12)
                .align_y(Center)
                .into()
        };
        let panel = container(column![header, container(body).height(Fill)].spacing(6))
            .padding(8)
            .height(if side {
                Fill
            } else {
                iced::Length::Fixed(DRAWER)
            })
            .width(if side {
                iced::Length::Fixed(SIDE_DRAWER)
            } else {
                Fill
            })
            .style(bar::menu_surface);
        // A click anywhere else in the window closes it; the pill takes its
        // own clicks first.
        let panel = Bound::new(self.prefs.list, panel).observe(move |event, cursor, bounds| {
            if let Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left | mouse::Button::Right,
            )) = event
                && cursor.position().is_some_and(|p| !bounds.contains(p))
            {
                return Some((Action::ClosePanel, false));
            }
            if !self.prefs.list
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
        let beside = self.beside();
        let drawer = container(opaque(panel));
        match edge {
            Edge::Bottom => drawer
                .padding(iced::Padding::from([6, 10]).bottom(REACH))
                .align_bottom(Fill)
                .width(Fill),
            Edge::Top => drawer
                .padding(iced::Padding::from([6, 10]).top(REACH))
                .align_top(Fill)
                .width(Fill),
            Edge::Left => drawer
                .padding(iced::Padding::from([10, 6]).left(beside))
                .align_left(Fill)
                .height(Fill),
            Edge::Right => drawer
                .padding(iced::Padding::from([10, 6]).right(beside))
                .align_right(Fill)
                .height(Fill),
        }
        .into()
    }

    /// Keep the reading surface in the same widget slot when the controls change,
    /// and move the bar with it when `panels` do.
    pub fn frame<'a, M: Clone + 'a>(
        &'a self,
        body: Element<'a, M>,
        panels: u8,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let shown = self.steps();
        let map = move |a| send(Outside::new(a));
        let side = self.sidebar_shown().then(|| self.sidebar().map(map));
        let around = self.around(panels);
        let mut main = stack![body].width(Fill).height(Fill);
        if shown && self.prefs.mode != Mode::Off {
            main = main.push(if self.panel {
                self.panel().map(map)
            } else {
                space().into()
            });
            main = main.push(iced::widget::responsive(move |size| {
                self.bar(size, around).map(map)
            }));
        }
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
/// A control on the bar: its hover fill follows the bar's round ends.
fn cell(t: &Theme, status: button::Status) -> button::Style {
    button::Style {
        border: iced::border::rounded(CELL / 2.),
        ..bar::sidebar_row_style(t, status, false)
    }
}
/// A row that opens or closes the rows beneath it.
fn disclosure(content: Item<'_>, open: bool, action: Action) -> Item<'_> {
    let chevron = symbol(
        if open {
            "chevron.down"
        } else {
            "chevron.right"
        },
        SymbolTint::Hint,
    );
    button(row![content, chevron].spacing(7).align_y(Center))
        .width(Fill)
        .padding([6, 8])
        .on_press(action)
        .style(|t, s| bar::sidebar_row_style(t, s, false))
        .into()
}
/// A menu row with the shared checkmark when `on`.
fn choice(on: bool, title: &'static str, action: Action) -> Item<'static> {
    let mark: Item<'static> = if on {
        crate::ui::icon(Icon::Check, 14.).into()
    } else {
        space().into()
    };
    button(row![container(mark).width(22), text(title).size(13)].align_y(Center))
        .width(Fill)
        .padding([5, 8])
        .on_press(action)
        .style(|t, s| bar::sidebar_row_style(t, s, false))
        .into()
}
/// A setting row ending in Settings' switch, on the same right edge as the
/// pop-ups. The whole row toggles it.
fn switch(title: &'static str, on: bool, action: Action, indent: bool) -> Item<'static> {
    let toggle = iced::widget::toggler(on)
        .size(18)
        .style(crate::ui::style::switch)
        .on_toggle({
            let action = action.clone();
            move |_| action.clone()
        });
    let line = row![text(title).size(12.5).width(Fill), toggle].align_y(Center);
    button(container(line).center_y(Fill))
        .padding(iced::Padding::new(0.).left(if indent { 22. } else { 8. }))
        .height(28)
        .width(Fill)
        .on_press(action)
        .style(|t, s| bar::sidebar_row_style(t, s, false))
        .into()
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
/// The ink of the menu's button rows, for its rows that are not buttons.
fn ink(t: &Theme) -> text::Style {
    text::Style {
        color: Some(crate::ui::Scheme::of(t).on_surface),
    }
}
fn hint(t: &Theme) -> text::Style {
    text::Style {
        color: Some(bar::paper_hint(t)),
    }
}
fn label(value: String, size: f32) -> text::Text<'static> {
    text(value).size(size).wrapping(text::Wrapping::None)
}
