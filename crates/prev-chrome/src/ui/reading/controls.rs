//! Reading controls belong to the document. Only speed and linking are preferences.
//!
//! The readers share a compact top level. Each group opens to the left
//! and scrolls independently in short windows.
use super::{self as bar, document};
use crate::ui::{self, Icon};
use iced::widget::{Column, Scrollable, column, container, row, text};
use iced::{Center, Element, Fill, Task};
use prev_store::settings::{LinkedScrollMode, ScrollSpeed, SplitOrientation};

// The shortcut catalog depends only on these choices. The controls below
// can then look up shortcut labels without the catalog depending on widgets.
pub mod choices {
    use prev_store::settings::{LinkedScrollMode, ScrollSpeed};

    /// A group of options that opens beside a `…` menu. The same
    /// names head the matching Mac menu bar submenus.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Panel {
        /// PDF and Markdown: pages, width, fit and margins.
        Layout,
        /// Original, Night or Hearth paper.
        Paper,
        /// Every format: the second pane and how the two scroll.
        Split,
        /// Every format: Lock Zoom, Lock Horizontal and Vertical Scroll.
        Locks,
        Backdrop,
        /// Photo and SVG: fit, actual size and details.
        Display,
        /// Photo: crop, color, size, rotate and flip.
        Tools,
    }

    /// A Page Layout choice the Mac menu bar offers alongside `…`: how many
    /// pages show at once, and the PDF page margins (a preference).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Layout {
        OnePage,
        TwoPages,
        Margins(prev_store::settings::WidthMargins),
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum Pane {
        #[default]
        First,
        Second,
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum Rate {
        Half,
        ThreeQuarters,
        #[default]
        One,
        OneAndQuarter,
        OneAndHalf,
        Double,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Control {
        Speed(ScrollSpeed),
        PaneSpeed(Pane, Rate),
        Link(LinkedScrollMode),
        Zoom,
        Horizontal,
        Vertical,
        Unlock,
        /// A click keeps the flyout open when crossing the parent menu.
        Show(Panel),
        Hover(Panel),
        Leave(Panel),
        SplitOptions(bool),
        #[cfg(feature = "public-updates")]
        UpdateCove,
        Blocked,
    }
}
pub use choices::{Control, Layout, Pane, Panel, Rate};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewLocks {
    pub zoom: bool,
    pub horizontal: bool,
    pub vertical: bool,
}

impl ViewLocks {
    pub fn any(self) -> bool {
        self != Self::default()
    }

    pub fn filter(self, dx: f32, dy: f32) -> (f32, f32) {
        (
            if self.horizontal { 0. } else { dx },
            if self.vertical { 0. } else { dy },
        )
    }
}

impl Panel {
    pub fn label(self) -> &'static str {
        match self {
            Panel::Layout => "Page Layout",
            Panel::Paper => "Paper",
            Panel::Split => "Split View",
            Panel::Locks => "Reading Locks",
            Panel::Backdrop => "Canvas Backdrop",
            Panel::Display => "Image Display",
            Panel::Tools => "Image Tools",
        }
    }

    fn icon(self, locks: ViewLocks) -> Icon {
        match self {
            Panel::Layout => Icon::AutoStories,
            Panel::Paper | Panel::Backdrop => Icon::Draft,
            Panel::Split => Icon::TwoPager,
            Panel::Locks if !locks.any() => Icon::LockOpen,
            Panel::Locks => Icon::Lock,
            Panel::Display => Icon::FitScreen,
            Panel::Tools => Icon::Crop,
        }
    }
}

impl Pane {
    pub fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }

    /// Convert a primary/reference pair to physical left/right or top/bottom order.
    pub fn order<T>(self, primary: T, reference: T) -> (T, T) {
        match self {
            Self::First => (primary, reference),
            Self::Second => (reference, primary),
        }
    }

    pub fn share(self, first: f32) -> f32 {
        self.order(first, 1. - first).0
    }

    pub fn name(self, orientation: SplitOrientation) -> &'static str {
        match (orientation, self) {
            (SplitOrientation::Vertical, Self::First) => "Left",
            (SplitOrientation::Vertical, Self::Second) => "Right",
            (SplitOrientation::Horizontal, Self::First) => "Top",
            (SplitOrientation::Horizontal, Self::Second) => "Bottom",
        }
    }
}

impl Rate {
    pub const ALL: [Self; 6] = [
        Self::Half,
        Self::ThreeQuarters,
        Self::One,
        Self::OneAndQuarter,
        Self::OneAndHalf,
        Self::Double,
    ];

    pub const fn multiplier(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::ThreeQuarters => 0.75,
            Self::One => 1.,
            Self::OneAndQuarter => 1.25,
            Self::OneAndHalf => 1.5,
            Self::Double => 2.,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Half => "0.5×",
            Self::ThreeQuarters => "0.75×",
            Self::One => "1×",
            Self::OneAndQuarter => "1.25×",
            Self::OneAndHalf => "1.5×",
            Self::Double => "2×",
        }
    }
}

/// These rates belong to the two open documents. They never enter the
/// global settings or affect how a document scrolls after unlinking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkedScroll {
    pub enabled: bool,
    pub rates: [Rate; 2],
}

impl LinkedScroll {
    pub fn factor(self, pane: Pane) -> f32 {
        if self.enabled {
            self.rates[pane as usize].multiplier()
        } else {
            1.
        }
    }

    // The source has already applied its own rate to the physical input.
    pub fn ratio(self, source: Pane) -> f32 {
        self.factor(source.other()) / self.factor(source)
    }
}

use Control::*;
use LinkedScrollMode::*;
use ScrollSpeed::*;

pub const SPEEDS: [Control; 3] = [Speed(Slow), Speed(Normal), Speed(Fast)];
pub const MODES: [Control; 2] = [Link(EqualDistance), Link(MatchPagePosition)];
pub const LOCKS: [Control; 3] = [Zoom, Horizontal, Vertical];

/// The heading over the three speeds, here and in the Mac menu bar.
pub const SPEED_HEADING: &str = "Scroll Speed";
/// The heading over the two linked scrolling modes.
pub const LINK_HEADING: &str = "Linked Scrolling";
/// The heading over Fit Width, Zoom to Fit and Actual Size.
pub const ZOOM_HEADING: &str = "Zoom";
/// The two ways to show a second pane, in every format's Split View group.
pub const SWAP_SIDES: &str = "Swap Panes";
pub const SIDE_BY_SIDE: &str = "Side by Side";
pub const TOP_AND_BOTTOM: &str = "Top & Bottom";

impl Control {
    pub fn opens_panel(self) -> bool {
        matches!(self, Show(_) | Hover(_))
    }

    pub fn label(self) -> &'static str {
        match self {
            Speed(Slow) => "Slow",
            Speed(Normal) => "Normal",
            Speed(Fast) => "Fast",
            PaneSpeed(_, rate) => rate.label(),
            Link(EqualDistance) => "Same Distance",
            Link(MatchPagePosition) => "Keep Pages Aligned",
            Zoom => "Lock Zoom",
            Horizontal => "Lock Horizontal Scroll",
            Vertical => "Lock Vertical Scroll",
            Unlock => "Unlock All",
            Show(panel) | Hover(panel) | Leave(panel) => panel.label(),
            SplitOptions(_) => "Split View Options",
            #[cfg(feature = "public-updates")]
            UpdateCove => "Restart to Update",
            Blocked => "",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// The app owns this split, including the empty chooser.
    pub comparison: Option<SplitOrientation>,
    pub locks: ViewLocks,
    pub speed: ScrollSpeed,
    pub mode: LinkedScrollMode,
    pub linked: LinkedScroll,
    pub pane: Pane,
    pub split_options: bool,
    /// A second document is present, as opposed to the empty chooser.
    pub paired: bool,
    panel: Option<Panel>,
    pinned: bool,
}

impl Reading {
    pub fn selected(self, control: Control) -> bool {
        match control {
            Speed(s) => self.speed == s,
            PaneSpeed(pane, rate) => self.linked.rates[pane as usize] == rate,
            Link(m) => self.mode == m,
            Zoom => self.locks.zoom,
            Horizontal => self.locks.horizontal,
            Vertical => self.locks.vertical,
            _ => false,
        }
    }

    pub fn update(&mut self, control: Control) -> Task<Control> {
        match control {
            Show(panel) | Hover(panel) => {
                self.panel = Some(panel);
                self.pinned = matches!(control, Show(_));
            }
            Leave(panel) if self.panel == Some(panel) => self.close_panel(),
            Leave(_) => {}
            Speed(s) => self.speed = s,
            PaneSpeed(pane, rate) => {
                if self.linked.enabled {
                    self.linked.rates[pane as usize] = rate;
                }
            }
            Link(m) => self.mode = m,
            Zoom => self.locks.zoom ^= true,
            Horizontal => self.locks.horizontal ^= true,
            Vertical => self.locks.vertical ^= true,
            Unlock => self.locks = ViewLocks::default(),
            SplitOptions(open) => self.split_options = open,
            #[cfg(feature = "public-updates")]
            UpdateCove => {}
            Blocked => {}
        }
        Task::none()
    }

    pub fn wheel_speed(self) -> f32 {
        self.speed.multiplier() * self.linked.factor(self.pane)
    }

    pub fn reference(self) -> Self {
        Self {
            pane: self.pane.other(),
            ..self
        }
    }

    pub fn configure<'a, M: 'a>(
        self,
        scroll: Scrollable<'a, M>,
        send: fn(Control) -> M,
    ) -> Scrollable<'a, M> {
        let scroll = scroll.wheel_speed(self.wheel_speed());
        if !self.locks.any() {
            return scroll;
        }
        scroll
            .lock_horizontal(self.locks.horizontal)
            .lock_vertical(self.locks.vertical)
            .lock_zoom(self.locks.zoom)
            .on_blocked(move || send(Blocked))
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
        self.pinned = false;
    }

    /// The group open in the `…` menu, if any.
    pub fn open_panel(self) -> Option<Panel> {
        self.panel
    }

    /// Build only the visible group. Hovering a sibling replaces it in
    /// one update, even if the previous menu was pinned by a click.
    pub fn flyout<'a, M: Clone + 'a>(
        self,
        panel: Panel,
        value: &str,
        enabled: bool,
        send: fn(Control) -> M,
        build: impl FnOnce(Panel) -> Element<'a, M>,
    ) -> Element<'a, M> {
        use super::popover::{Placement, anchored_popover};
        use iced::widget::mouse_area;
        let open = enabled && self.panel == Some(panel);
        let pinned = open && self.pinned;
        let press = enabled.then(|| send(if pinned { Leave(panel) } else { Show(panel) }));
        let row = nav_row(panel, self.locks, value, press, open);
        let mut anchor = mouse_area(row);
        if enabled && !open {
            anchor = anchor
                .on_enter(send(Hover(panel)))
                .on_move(move |_| send(Hover(panel)));
        }
        let width = if panel == Panel::Split && !self.linked.enabled {
            208.
        } else {
            panel.width()
        };
        anchored_popover(
            anchor,
            open.then(|| build(panel)),
            Placement::Submenu {
                pinned,
                width,
                inset: 9.,
            },
            true,
            send(Leave(panel)),
        )
    }

    pub fn locks_row<'a, M: Clone + 'a>(
        self,
        send: fn(Control) -> M,
        horizontal: bool,
    ) -> Element<'a, M> {
        self.flyout(
            Panel::Locks,
            if self.locks.any() { "On" } else { "" },
            true,
            send,
            |group| panel(group, self.locks_section(send, horizontal)),
        )
    }

    /// The ordinary speed lives with page or image display options.
    /// Only the two document-specific multipliers belong in Split View.
    pub fn speed_section<'a, M: Clone + 'a>(self, send: fn(Control) -> M) -> Column<'a, M> {
        let cells = iced::widget::row(SPEEDS.map(|c| {
            explain(
                document::segment(
                    text(c.label()).size(bar::MENU_OPTION_SIZE),
                    self.selected(c),
                    send(c),
                ),
                c.help(),
            )
        }));
        column![
            document::menu_label(SPEED_HEADING.into()),
            container(bar::pill::track(
                cells,
                SPEEDS.len(),
                SPEEDS.iter().position(|&c| self.selected(c)),
            ))
            .padding(2)
            .style(document::field)
        ]
    }

    /// One choice from a group, checked while it is in effect.
    fn choice<'a, M: Clone + 'a>(
        self,
        control: Control,
        enabled: bool,
        send: fn(Control) -> M,
    ) -> Element<'a, M> {
        let selected = self.selected(control);
        let icon = if selected {
            Icon::Check
        } else {
            match control {
                Link(_) => Icon::TwoPager,
                Speed(_) => Icon::Speed,
                _ => Icon::Lock,
            }
        };
        explain(
            choice_row(
                icon,
                control.label(),
                &crate::shortcuts::label(crate::shortcuts::Action::Reading(control))
                    .unwrap_or_default(),
                selected,
                enabled.then(|| send(control)),
            ),
            control.help(),
        )
    }

    /// Markdown has no horizontal scrolling. Keep its row visible but disabled.
    pub fn locks_section<'a, M: Clone + 'a>(
        self,
        send: fn(Control) -> M,
        horizontal: bool,
    ) -> Column<'a, M> {
        Column::new().extend(LOCKS.map(|control| {
            let enabled = control != Horizontal || horizontal;
            let locked = self.selected(control);
            let (symbol, tint) = lock_appearance(locked);
            let tint = if enabled {
                tint
            } else {
                bar::SymbolTint::Disabled
            };
            let fallback = if locked { Icon::Lock } else { Icon::LockOpen };
            let icon = bar::sf_symbol(symbol, fallback, 13., 15, true, tint);
            let hint = crate::shortcuts::label(crate::shortcuts::Action::Reading(control))
                .unwrap_or_default();
            explain(
                option_row(
                    icon,
                    control.label(),
                    &hint,
                    locked,
                    enabled.then(|| send(control)),
                ),
                control.help(),
            )
        }))
    }
}

fn lock_appearance(locked: bool) -> (&'static str, bar::SymbolTint) {
    let tint = if locked {
        bar::SymbolTint::Active
    } else {
        bar::SymbolTint::Ink
    };
    (lock_symbol(locked), tint)
}

fn lock_symbol(locked: bool) -> &'static str {
    if locked { "lock.fill" } else { "lock.open" }
}

#[test]
fn reading_locks_have_distinct_open_and_closed_symbols() {
    for bits in 0..8 {
        let locks = ViewLocks {
            zoom: bits & 1 != 0,
            horizontal: bits & 2 != 0,
            vertical: bits & 4 != 0,
        };
        let appearance = lock_appearance(locks.any());
        if bits == 0 {
            assert!(matches!(appearance, ("lock.open", bar::SymbolTint::Ink)));
        } else {
            assert!(matches!(appearance, ("lock.fill", bar::SymbolTint::Active)));
        }
        assert_eq!(
            Panel::Locks.icon(locks),
            if bits == 0 {
                Icon::LockOpen
            } else {
                Icon::Lock
            }
        );
    }
    assert_eq!(lock_symbol(false), "lock.open");
    assert_eq!(lock_symbol(true), "lock.fill");
}

/// While a flyout is pinned, keep the space beside More for its options.
/// Its own explanations can still open on the far side.
#[derive(Clone, Copy)]
pub struct Commands {
    child_open: bool,
}

impl Reading {
    pub fn commands(self, another_menu_open: bool) -> Commands {
        Commands {
            child_open: self.panel.is_some() || another_menu_open,
        }
    }
}

impl Commands {
    pub fn help<'a, M: 'a>(
        self,
        control: impl Into<Element<'a, M>>,
        description: &str,
    ) -> Element<'a, M> {
        if self.child_open || description.is_empty() {
            control.into()
        } else {
            super::popover::explanation(control, description, bar::FilePlacement::Menu)
        }
    }

    pub fn row<'a, M: Clone + 'a>(
        self,
        icon: Icon,
        label: impl Into<String>,
        shortcut: &str,
        message: Option<M>,
        description: &'static str,
    ) -> Element<'a, M> {
        self.help(
            document::menu_row(icon, label, shortcut, message),
            description,
        )
    }

    pub fn laser<'a, M: 'a>(
        self,
        control: impl Into<Element<'a, M>>,
        active: bool,
    ) -> Element<'a, M> {
        self.help(
            control,
            if active {
                "Put away the laser pointer."
            } else {
                "Point things out without leaving marks on the document."
            },
        )
    }

    /// Long translations and custom shortcuts get two full rows.
    pub fn pair<'a, M: Clone + 'a>(
        self,
        first: (Icon, String, crate::shortcuts::Action, Option<M>),
        second: (Icon, String, crate::shortcuts::Action, Option<M>),
        edits: crate::undo::UndoState,
    ) -> Element<'a, M> {
        let command =
            |(icon, name, action, message): (Icon, String, crate::shortcuts::Action, Option<M>)| {
                let key = crate::shortcuts::label(action).unwrap_or_default();
                let width = 50.
                    + document::measure(&name, 12., ui::font::TEXT)
                    + document::measure(&key, bar::MENU_SHORTCUT_SIZE, ui::font::TEXT);
                use crate::shortcuts::Action;
                let help = match action {
                    Action::Undo | Action::Redo => &edits.title(action == Action::Redo),
                    Action::Export => "Choose where to save a separate copy.",
                    Action::Print => "Choose a printer and review the print settings.",
                    Action::Tips => "See how to use Cove’s reading and editing tools.",
                    Action::Settings => "Change how Cove looks and works.",
                    _ => "",
                };
                (
                    width,
                    self.help(
                        ui::bound::Bound::new(
                            action,
                            document::menu_row(icon, name, &key, message),
                        ),
                        help,
                    ),
                )
            };
        let (left, first) = command(first);
        let (right, second) = command(second);
        if left + right > 234. {
            column![first, second].into()
        } else {
            row![
                container(first).width(113_f32.max(left).min(234. - right)),
                second
            ]
            .spacing(2)
            .into()
        }
    }

    pub fn footer<'a, M: Clone + 'a>(self, tips: M, settings: M) -> Element<'a, M> {
        use crate::shortcuts::Action;
        self.pair(
            (
                Icon::Lightbulb,
                crate::fl!("reading-cove-tips"),
                Action::Tips,
                Some(tips),
            ),
            (
                Icon::Settings,
                crate::fl!("menu-settings"),
                Action::Settings,
                Some(settings),
            ),
            Default::default(),
        )
    }
}

/// Split commands are shared across PDF, Markdown, Photo and SVG.
pub struct SplitActions<M> {
    pub active: Option<SplitOrientation>,
    pub orient: fn(SplitOrientation) -> M,
    pub swap: Option<M>,
    pub link: Option<M>,
}

impl Reading {
    pub fn split_options_card<'a, M: Clone + 'a>(
        self,
        button: Element<'a, M>,
        send: fn(Control) -> M,
        content: impl FnOnce() -> Element<'a, M>,
    ) -> Element<'a, M> {
        use super::popover::{Placement, anchored_popover};
        anchored_popover(
            button,
            self.split_options.then(content),
            Placement::AnchoredCenter {
                width: Panel::Split.width(),
            },
            true,
            send(SplitOptions(false)),
        )
    }

    pub fn split_rows<'a, M: Clone + 'a>(
        self,
        actions: SplitActions<M>,
        send: fn(Control) -> M,
    ) -> Column<'a, M> {
        use crate::shortcuts::{Action, label};
        let key = |a| label(a).unwrap_or_default();
        let side = |name, value| {
            let symbol = match value {
                SplitOrientation::Vertical => "rectangle.split.2x1",
                SplitOrientation::Horizontal => "rectangle.split.1x2",
            };
            explain(
                choice_with_icon(
                    bar::sf_symbol(symbol, Icon::TwoPager, 12., 15, false, bar::SymbolTint::Ink),
                    name,
                    &key(Action::SplitOrientation(value)),
                    actions.active == Some(value),
                    Some((actions.orient)(value)),
                ),
                split_layout_help(value, actions.active),
            )
        };
        let mut rows = column![
            side(SIDE_BY_SIDE, SplitOrientation::Vertical),
            side(TOP_AND_BOTTOM, SplitOrientation::Horizontal),
        ];
        let Some(orientation) = actions.active else {
            return rows;
        };
        if let Some(swap) = actions.swap {
            let symbol = match orientation {
                SplitOrientation::Vertical => "arrow.left.arrow.right",
                SplitOrientation::Horizontal => "arrow.up.arrow.down",
            };
            rows = rows.push(explain(
                choice_with_icon(
                    bar::sf_symbol(symbol, Icon::TwoPager, 12., 15, false, bar::SymbolTint::Ink),
                    SWAP_SIDES,
                    &key(Action::SwapSides),
                    false,
                    Some(swap),
                ),
                "Switch the two panes and keep your place in each.",
            ));
        }
        if let Some(link) = actions.link {
            rows = rows.push(document::divider()).push(explain(
                choice_row(
                    Icon::Link,
                    crate::fl!("menu-link-scrolling"),
                    &key(Action::LinkScrolling),
                    self.linked.enabled,
                    Some(link),
                ),
                "Scroll either pane to move both from their current positions.",
            ));
            if self.linked.enabled {
                rows = rows
                    .extend(MODES.map(|mode| self.choice(mode, true, send)))
                    .push(document::divider());
                for pane in [Pane::First, Pane::Second] {
                    let side = pane.name(orientation);
                    let group = |rates: &[Rate]| {
                        let cells = rates.iter().copied().map(|r| {
                            let c = PaneSpeed(pane, r);
                            let help = format!(
                                "Move the {} pane at {} the usual speed while linked.",
                                side.to_lowercase(),
                                r.label()
                            );
                            explain(
                                document::segment(
                                    text(r.label()).size(11).wrapping(text::Wrapping::None),
                                    self.selected(c),
                                    send(c),
                                ),
                                help,
                            )
                        });
                        container(iced::widget::row(cells)).width(111)
                    };
                    // Two intact runs of three fit on one line at normal
                    // width and wrap together on the smallest window.
                    let rates = row![group(&Rate::ALL[..3]), group(&Rate::ALL[3..])]
                        .spacing(1)
                        .wrap();
                    rows = rows
                        .push(document::menu_label(format!("{side} speed")))
                        .push(
                            container(bar::pill::track(
                                rates,
                                Rate::ALL.len(),
                                Rate::ALL
                                    .iter()
                                    .position(|&r| self.selected(PaneSpeed(pane, r))),
                            ))
                            .center_x(Fill)
                            .padding(2)
                            .style(document::field),
                        );
                }
            }
        }
        rows
    }
}

pub fn paper_name(mode: super::PaperMode) -> String {
    use super::PaperMode;
    match mode {
        PaperMode::Original => crate::fl!("menu-paper-original"),
        PaperMode::Night => crate::fl!("menu-paper-night"),
        PaperMode::Hearth => crate::fl!("menu-paper-hearth"),
    }
}

pub fn paper_rows<'a, M: Clone + 'a>(
    current: super::PaperMode,
    send: impl Fn(super::PaperMode) -> M,
) -> Column<'a, M> {
    use super::PaperMode::*;
    Column::new().extend([Original, Night, Hearth].map(|mode| {
        explain(
            choice_row(
                Icon::Draft,
                paper_name(mode),
                &crate::shortcuts::label(crate::shortcuts::Action::Paper(mode)).unwrap_or_default(),
                current == mode,
                Some(send(mode)),
            ),
            match mode {
                Original => "Show the page with its original colors.",
                Night => "Read on dark paper in dim light.",
                Hearth => "Warm the page for reading in softer light.",
            },
        )
    }))
}

fn nav_row<'a, M: Clone + 'a>(
    panel: Panel,
    locks: ViewLocks,
    value: &str,
    message: Option<M>,
    open: bool,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let icon = panel.icon(locks);
    let leading = if panel == Panel::Locks {
        let (symbol, tint) = lock_appearance(locks.any());
        bar::sf_symbol(symbol, icon, 13., 15, true, tint)
    } else {
        ui::icon(icon, 15.).into()
    };
    let trailing = row![
        text(value.to_owned())
            .size(bar::MENU_SHORTCUT_SIZE)
            .wrapping(text::Wrapping::None)
            .style(move |t| text::Style {
                color: Some(document::row_hint(t, enabled)),
            }),
        ui::icon(Icon::ChevronLeft, 13.).style(move |t| text::Style {
            color: Some(if open {
                bar::active_ink(t)
            } else {
                document::row_hint(t, enabled)
            }),
        }),
    ]
    .spacing(7)
    .align_y(Center);
    bar::more::menu_row(leading, panel.label().to_owned(), trailing, open)
        .on_press_maybe(message)
        .into()
}

/// A choice inside a group: a check while it is in effect, then its name
/// and an optional shortcut.
pub fn choice_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    choice_with_icon(ui::icon(icon, 15.).into(), label, hint, selected, message)
}

fn choice_with_icon<'a, M: Clone + 'a>(
    leading: Element<'a, M>,
    label: impl Into<String>,
    hint: &str,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let icon = if selected {
        ui::icon(Icon::Check, 15.).into()
    } else {
        leading
    };
    option_row(icon, label, hint, false, message)
}

fn option_row<'a, M: Clone + 'a>(
    icon: Element<'a, M>,
    label: impl Into<String>,
    hint: &str,
    active: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let hint = text(hint.to_owned())
        .size(bar::MENU_SHORTCUT_SIZE)
        .style(move |t| text::Style {
            color: Some(document::row_hint(t, enabled)),
        });
    bar::more::menu_row(icon, label.into(), hint, active)
        .on_press_maybe(message)
        .into()
}

/// One scroll surface per group keeps offsets and pressed rows local.
pub fn panel<'a, M: Clone + 'a>(panel: Panel, rows: Column<'a, M>) -> Element<'a, M> {
    ui::bound::Bound::new(panel, document::menu_width(rows, panel.width())).into()
}

impl Panel {
    fn width(self) -> f32 {
        match self {
            Self::Split => 252.,
            Self::Paper => 202.,
            Self::Layout | Self::Tools | Self::Locks | Self::Display | Self::Backdrop => 238.,
        }
    }
}

/// A passive card on the free side of the flyout. No help appears until
/// the pointer rests, even if the rest of the toolbar suppresses its tips.
pub fn explain<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    help: impl Into<String>,
) -> Element<'a, M> {
    super::popover::explanation(control, help, bar::FilePlacement::Submenu)
}

pub fn settings_help<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    help: impl Into<String>,
) -> Element<'a, M> {
    super::popover::explanation(control, help, bar::FilePlacement::Menu)
}

impl Control {
    pub fn help(self) -> &'static str {
        match self {
            Link(EqualDistance) => "At equal speeds, both panes move the same distance on screen.",
            Link(MatchPagePosition) => {
                "At equal speeds, both panes advance by the same fraction of a page."
            }
            Zoom => "Keep the current zoom when you pinch or use zoom controls.",
            Horizontal => "Keep the page from sliding left or right.",
            Vertical => "Keep the page from scrolling up or down.",
            Unlock => "Allow zooming and scrolling in every direction again.",
            Speed(Slow) => "Move a shorter distance with each scroll in any document.",
            Speed(Normal) => "Use your usual scrolling speed in every document.",
            Speed(Fast) => "Move farther with each scroll in any document.",
            _ => "",
        }
    }
}

pub fn split_layout_help(
    value: SplitOrientation,
    active: Option<SplitOrientation>,
) -> &'static str {
    if active == Some(value) {
        return "Close Split View and return to one pane.";
    }
    match value {
        SplitOrientation::Vertical => "Read in two panes, one on the left and one on the right.",
        SplitOrientation::Horizontal => "Read in two panes, one above the other.",
    }
}

/// Cursor and Hand side by side under "Pointer", in every reader's ⋯ beside
/// its zoom choices, with what each does in that reader.
pub fn pointer_section<'a, M: Clone + 'a>(
    hand: bool,
    choose: impl Fn(bool) -> M,
    [cursor_help, hand_help]: [&'static str; 2],
) -> Column<'a, M> {
    let option = |pan: bool, symbol, icon, name: String, help| {
        let tint = if hand == pan {
            bar::SymbolTint::Active
        } else {
            bar::SymbolTint::Ink
        };
        let label = row![
            bar::sf_symbol(symbol, icon, 12., 14, false, tint),
            text(name).size(bar::MENU_OPTION_SIZE)
        ]
        .spacing(5)
        .align_y(Center);
        explain(document::segment(label, hand == pan, choose(pan)), help)
    };
    let options = row![
        option(
            false,
            "cursorarrow",
            Icon::ArrowSelector,
            crate::fl!("reading-pointer-cursor"),
            cursor_help
        ),
        option(
            true,
            "hand.raised",
            Icon::Resize,
            crate::fl!("reading-pointer-hand"),
            hand_help
        ),
    ];
    column![
        document::menu_label(crate::fl!("reading-pointer")),
        container(bar::pill::track(options, 2, Some(usize::from(hand))))
            .padding(2)
            .style(document::field),
    ]
}

/// Each choice says the share of the width the page fills.
pub fn margin_help(value: prev_store::settings::WidthMargins) -> &'static str {
    use prev_store::settings::WidthMargins;
    match value {
        WidthMargins::Edge => "In Fit Width, the PDF page fills the whole width, edge to edge.",
        WidthMargins::Small => {
            "In Fit Width, the PDF page fills 97.5% of the width, with a slim gap on each side."
        }
        WidthMargins::Medium => {
            "In Fit Width, the PDF page fills 95% of the width, with an even gap on each side."
        }
        WidthMargins::Wide => {
            "In Fit Width, the PDF page fills 92.5% of the width, with a wider gap on each side."
        }
        WidthMargins::ExtraWide => {
            "In Fit Width, the PDF page fills 90% of the width, with the widest gap on each side."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::Action;

    #[test]
    fn active_split_layout_help_explains_that_clicking_closes_split_view() {
        assert_eq!(
            split_layout_help(SplitOrientation::Vertical, None),
            "Read in two panes, one on the left and one on the right."
        );
        assert_eq!(
            split_layout_help(SplitOrientation::Vertical, Some(SplitOrientation::Vertical)),
            "Close Split View and return to one pane."
        );
        assert_eq!(
            split_layout_help(
                SplitOrientation::Horizontal,
                Some(SplitOrientation::Vertical)
            ),
            "Read in two panes, one above the other."
        );
        assert_eq!(
            split_layout_help(
                SplitOrientation::Horizontal,
                Some(SplitOrientation::Horizontal)
            ),
            "Close Split View and return to one pane."
        );
    }

    #[test]
    fn swap_panes_label_is_consistent_everywhere() {
        assert_eq!(SWAP_SIDES, "Swap Panes");
        assert_eq!(crate::shortcuts::title(Action::SwapSides), "Swap Panes");
    }
}
