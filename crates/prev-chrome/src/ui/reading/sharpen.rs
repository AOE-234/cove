//! The Sharpen panel, one and the same for a figure in a PDF, a scanned page
//! and a photo. What a reader needs sits up front. The rest waits behind
//! More Options (progressive disclosure).
use super::{self as bar, controls::explain, document as doc, more};
use crate::ui::{self, Icon};
use iced::widget::{Column, column, container, row, space, text};
use iced::{Center, Element, Fill};
pub use prev_sharpen::Settings;
use prev_sharpen::{Choice, Mode, Strength, Upscale};

/// The command that sharpens and opens the panel, wherever it is offered.
pub const NAME: &str = "Sharpen Image";
pub const ICON: Icon = Icon::Image;
pub const HELP: &str = "Clear up a blurry, shaky, grainy or faint picture.";
pub const RESTORE: &str = "Restore Original Image";
pub const MORE_OPTIONS: &str = "More Options";
const WIDTH: f32 = 306.;

const MODES: [(Mode, &str, &str); 4] = [
    (
        Mode::Auto,
        "Auto",
        "Look at the picture and choose what suits it, part by part.",
    ),
    (
        Mode::Document,
        "Document",
        "For print, handwriting and diagrams: crisp ink on clean paper.",
    ),
    (
        Mode::Photo,
        "Photo",
        "For photos: sharper detail that keeps every texture and shade.",
    ),
    (
        Mode::Motion,
        "Motion",
        "For a picture smeared by a moving camera: look for the movement and undo it.",
    ),
];
const STRENGTHS: [(Strength, &str, &str); 4] = [
    (Strength::Subtle, "Subtle", "A light touch."),
    (Strength::Standard, "Standard", "Right for most pictures."),
    (Strength::Strong, "Strong", "Firmer lines and darker ink."),
    (
        Strength::Max,
        "Max",
        "Everything Cove can draw out of a poor picture.",
    ),
];
const UPSCALES: [(Upscale, &str, &str); 4] = [
    (
        Upscale::Auto,
        "Auto",
        "Add pixels only where the picture has too few to look crisp.",
    ),
    (Upscale::One, "1×", "Keep the picture’s own pixels."),
    (Upscale::Two, "2×", "Twice as many pixels along each side."),
    (
        Upscale::Four,
        "4×",
        "Four times as many pixels along each side. The file grows.",
    ),
];
const CLEAN: [(Choice, &str, &str); 3] = [
    (
        Choice::Auto,
        "Auto",
        "Remove compression marks, print dots and grain where Cove finds them.",
    ),
    (
        Choice::On,
        "On",
        "Clean harder, also where the marks are faint.",
    ),
    (Choice::Off, "Off", "Keep every speck as it is."),
];
const RESCUE: [(Choice, &str, &str); 3] = [
    (
        Choice::Auto,
        "Auto",
        "Redraw very faint pencil on evenly lit paper when Cove finds it.",
    ),
    (
        Choice::On,
        "On",
        "Bring out faint ink and even out shadows on the paper.",
    ),
    (
        Choice::Off,
        "Off",
        "Leave faint ink and shadows as they are.",
    ),
];

/// What the panel itself remembers while it is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    /// More Options is unfolded.
    pub more: bool,
    /// Compare shows the picture as it was.
    pub before: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Close,
    Choose(Settings),
    More(bool),
    Before(bool),
}

/// A command under More Options that only one of the readers has.
pub struct Command<M> {
    pub icon: Icon,
    pub label: &'static str,
    pub help: &'static str,
    /// `None` while it has nothing to do.
    pub message: Option<M>,
}

pub struct Panel<M> {
    /// `None` while the picture is as it was.
    pub settings: Option<Settings>,
    pub state: State,
    /// What Cove is doing right now, if it takes a moment.
    pub busy: Option<String>,
    pub commands: Vec<Command<M>>,
}

/// Choices of equal width with the pill under the chosen one.
fn choices<'a, M: Clone + 'a, T: Copy + PartialEq>(
    title: &str,
    options: &[(T, &'static str, &'static str)],
    chosen: Option<T>,
    pick: impl Fn(T) -> M,
) -> Element<'a, M> {
    let cells = row(options.iter().map(|&(value, label, help)| {
        explain(
            doc::segment(
                text(label)
                    .size(bar::MENU_OPTION_SIZE)
                    .wrapping(text::Wrapping::None),
                chosen == Some(value),
                pick(value),
            ),
            help,
        )
    }));
    column![
        doc::menu_label(title.into()),
        container(bar::pill::track(
            cells,
            options.len(),
            options.iter().position(|o| chosen == Some(o.0)),
        ))
        .padding(2)
        .style(doc::field)
    ]
    .into()
}

impl<M> Panel<M> {
    pub fn view<'a>(self, send: fn(Event) -> M) -> Element<'a, M>
    where
        M: Clone + 'a,
    {
        let now = self.settings.unwrap_or_default();
        let shown = self.settings;
        let choose = move |settings| send(Event::Choose(settings));
        let status: Element<'a, M> = match self.busy {
            Some(what) => row![
                text(what)
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .wrapping(text::Wrapping::None)
                    .style(|t| text::Style {
                        color: Some(doc::menu_hint(t)),
                    }),
                ui::spinner::spinner(12., bar::accent),
            ]
            .spacing(6)
            .align_y(Center)
            .into(),
            None => space().into(),
        };
        let compare = [
            (true, "Before", "Show the picture as it was."),
            (false, "After", "Show the sharpened picture."),
        ];
        let mut rows = Column::new().spacing(9).push(
            row![
                text("Sharpen").size(13).style(|t| text::Style {
                    color: Some(bar::title(t)),
                }),
                space::horizontal(),
                status
            ]
            .height(20)
            .padding([0, 2])
            .align_y(Center),
        );
        rows = rows
            .push(choices(
                "Mode",
                &MODES,
                shown.map(|s| s.mode),
                move |mode| choose(Settings { mode, ..now }),
            ))
            .push(choices(
                "Strength",
                &STRENGTHS,
                shown.map(|s| s.strength),
                move |strength| choose(Settings { strength, ..now }),
            ))
            .push(choices(
                "Compare",
                &compare,
                Some(self.state.before || shown.is_none()),
                move |before| send(Event::Before(before)),
            ));
        let more = self.state.more;
        let chevron = if more {
            Icon::ExpandMore
        } else {
            Icon::ChevronRight
        };
        rows = rows.push(
            column![
                doc::divider(),
                more::menu_row(ui::icon(chevron, 15.), MORE_OPTIONS.into(), space(), false)
                    .on_press(send(Event::More(!more)))
            ]
            .width(Fill),
        );
        if more {
            rows = rows
                .push(choices(
                    "Upscale Detail",
                    &UPSCALES,
                    shown.map(|s| s.upscale),
                    move |upscale| choose(Settings { upscale, ..now }),
                ))
                .push(choices(
                    "Clean Artifacts & Noise",
                    &CLEAN,
                    shown.map(|s| s.clean),
                    move |clean| choose(Settings { clean, ..now }),
                ))
                .push(choices(
                    "Rescue Faint Ink & Shadows",
                    &RESCUE,
                    shown.map(|s| s.rescue),
                    move |rescue| choose(Settings { rescue, ..now }),
                ));
            if !self.commands.is_empty() {
                let commands = self
                    .commands
                    .into_iter()
                    .map(|c| explain(doc::menu_row(c.icon, c.label, "", c.message), c.help));
                rows = rows.push(column![doc::divider(), Column::with_children(commands)]);
            }
        }
        doc::menu_width(rows, WIDTH)
    }
}
