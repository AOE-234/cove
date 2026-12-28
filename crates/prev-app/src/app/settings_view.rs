//! The Settings dialog: a fixed header with the title, close button and
//! tabs, and below it the chosen tab's settings, which scroll.

use iced::widget::{container, mouse_area, opaque, space};
use iced::{Center, Element, Fill, Length};
use prev::ui::button::Kind;
use prev::ui::component::Backdrop;
use prev::ui::dir::row;
use prev::ui::reading::reading_scroll;
use prev::ui::reading::switch::{self, Choice, choice};
use prev::ui::{self, Icon, Type, component, style};
use prev::{column, row};
use prev_store::settings::AssistantMode;
use prev_store::settings::{Appearance, ColorChoice};

use iced::keyboard::{Key, Modifiers};
use iced::{Task, window};
use prev::shortcuts::{self, Action};

use super::{ACCENT_SWATCHES, Message, Prev, accent_swatch, chosen_accent, color_to_hex};

/// The tabs Settings is split into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    /// Opened from Updates in General.
    WhatsNew,
    Reading,
    Appearance,
    Shortcuts,
    Assistant,
    AssistantAgents,
    Storage,
}

/// How tall the dialog is at most, so it keeps one height across tabs.
const DIALOG_HEIGHT: f32 = 720.0;
/// The empty edge between the Close button's symbol and its side.
const CLOSE_EDGE: f32 = 14.0;

/// The choices of one setting, in the 40 points their row has always had.
fn choice_row<'a>(choices: impl IntoIterator<Item = Choice<Message>>) -> Element<'a, Message> {
    slot(switch::switch(choices))
}

fn slot(switch: Element<'_, Message>) -> Element<'_, Message> {
    container(switch)
        .padding([(40.0 - switch::HEIGHT) / 2.0, 0.0])
        .into()
}

/// A setting with a title, a note under it and a switch.
fn switch_row<'a>(
    title: String,
    note: String,
    on: bool,
    toggled: fn(bool) -> Message,
) -> Element<'a, Message> {
    row![
        column![
            ui::styled(title, Type::BodyLarge),
            ui::aligned(ui::styled(note, Type::BodyMedium).style(style::on_surface_variant)),
        ]
        .spacing(2)
        .width(Fill),
        crate::ui::toggle(on).on_toggle(toggled).size(28),
    ]
    .spacing(16)
    .align_y(Center)
    .into()
}

impl SettingsTab {
    const TABS: [Self; 6] = [
        Self::General,
        Self::Reading,
        Self::Appearance,
        Self::Shortcuts,
        Self::Assistant,
        Self::Storage,
    ];

    fn parent(self) -> Self {
        match self {
            Self::WhatsNew => Self::General,
            Self::AssistantAgents => Self::Assistant,
            tab => tab,
        }
    }

    fn label(self) -> String {
        match self {
            Self::General => prev::fl!("settings-tab-general"),
            Self::WhatsNew => prev::fl!("settings-whats-new"),
            Self::Reading => prev::fl!("settings-tab-reading"),
            Self::Shortcuts => "Shortcuts".into(),
            Self::Appearance => prev::fl!("settings-appearance"),
            Self::Assistant => prev::fl!("settings-tab-assistant"),
            Self::AssistantAgents => prev::fl!("settings-tab-agents"),
            Self::Storage => prev::fl!("settings-storage"),
        }
    }

    fn step(self, forward: bool) -> Self {
        let tabs = Self::TABS;
        let index = tabs.iter().position(|&tab| tab == self.parent()).unwrap();
        tabs[(index + if forward { 1 } else { tabs.len() - 1 }) % tabs.len()]
    }
}

mod appearance;
mod assistant;
mod general;
mod share_drag;
mod whats_new;

// Keep the macOS Share implementation in this scope with the other dialog methods.
include!("settings_view/share.rs");

impl Prev {
    pub(super) fn settings_key(
        &mut self,
        id: window::Id,
        key: &Key,
        modifiers: Modifiers,
    ) -> Task<Message> {
        match shortcuts::lookup(key, modifiers) {
            Some(action @ (Action::NextTab | Action::PreviousTab)) => {
                let next = self.settings_tab.step(action == Action::NextTab);
                self.update_inner(Message::SettingsTab(next))
            }
            Some(Action::Escape | Action::Settings | Action::CloseWindow) => {
                self.update_inner(Message::CloseSettings(id))
            }
            Some(Action::Quit) => self.quit_when_saved(),
            _ => Task::none(),
        }
    }

    pub(super) fn settings_dialog(&self, id: window::Id) -> Element<'_, Message> {
        // Preserve a full line for Appearance and the linked-mode choices at
        // the 420-point minimum, without shrinking controls in wider windows.
        let narrow = self.windows.get(&id).is_some_and(|w| w.size.width < 520.);
        let inset = if narrow { 10. } else { 24. };
        let tabs = component::tabs_with_type(
            SettingsTab::TABS
                .into_iter()
                .map(|which| component::Tab {
                    label: prev::i18n::lasting(which.label()),
                    icon: None,
                    selected: self.settings_tab.parent() == which,
                    on_press: Message::SettingsTab(which),
                })
                .collect(),
            if narrow {
                Type::LabelMedium
            } else {
                Type::TitleSmall
            },
        );
        // The title, close button and tabs stay put while the settings
        // scroll.
        // The Close button's symbol, not the empty edge of the button around
        // it, ends where the settings do.
        let title = container(
            row![
                ui::aligned(ui::styled(prev::fl!("settings-title"), Type::HeadlineSmall)),
                component::tip(
                    ui::icon_button(Icon::Close).on_press(Message::CloseSettings(id)),
                    prev::fl!("common-close")
                ),
            ]
            .align_y(Center),
        )
        .padding(iced::Padding::ZERO.right((inset - CLOSE_EDGE).max(0.)));
        let mut header = column![
            title,
            container(tabs).padding(iced::Padding::ZERO.right(inset))
        ]
        .spacing(12);
        if self.settings_tab == SettingsTab::Shortcuts {
            header = header.push(
                container(self.shortcut_header(id)).padding(iced::Padding::ZERO.right(inset)),
            );
        }
        if self.settings_tab == SettingsTab::Shortcuts
            && let Some(error) = &self.settings_error
        {
            let error = ui::styled(error, Type::BodyMedium).style(style::error_text);
            header = header.push(container(error).padding(iced::Padding::ZERO.right(inset)));
        }
        let mut content = match self.settings_tab {
            SettingsTab::General => self.general_settings(id),
            SettingsTab::WhatsNew => whats_new::page(),
            SettingsTab::Reading => self.reading_settings(),
            SettingsTab::Shortcuts => self.shortcut_rows(id),
            SettingsTab::Appearance => self.appearance_settings(),
            SettingsTab::Assistant | SettingsTab::AssistantAgents => {
                let agents =
                    cfg!(feature = "mcp") && self.settings_tab == SettingsTab::AssistantAgents;
                let section = if agents {
                    self.agent_settings()
                } else {
                    self.assistant_settings(id)
                };
                // Outside control is only in builds with the `mcp`
                // feature; without it the Agents switches do nothing
                //.
                if cfg!(feature = "mcp") {
                    column![
                        choice_row([
                            choice(
                                "Setup",
                                !agents,
                                Message::SettingsTab(SettingsTab::Assistant)
                            ),
                            choice(
                                SettingsTab::AssistantAgents.label(),
                                agents,
                                Message::SettingsTab(SettingsTab::AssistantAgents)
                            ),
                        ]),
                        section,
                    ]
                    .spacing(12)
                } else {
                    section
                }
            }
            SettingsTab::Storage => column![self.storage_view()].spacing(12),
        };
        let save_error = self
            .settings_error
            .as_ref()
            .filter(|_| self.settings_tab != SettingsTab::Shortcuts);
        if let Some(error) = save_error {
            content = content.push(ui::aligned(
                ui::styled(error, Type::BodyMedium).style(style::error_text),
            ));
        }
        let version = env!("COVE_VERSION");
        let build = prev::fl!(
            "settings-version",
            version = version,
            build = concat!("Build ", env!("COVE_BUILD"), " · ", env!("COVE_BUILT_DATE"))
        );
        let footer = container(ui::styled(build, Type::BodySmall).style(style::on_surface_variant))
            .padding(iced::Padding {
                top: 12.0,
                right: 24.0,
                bottom: 16.0,
                left: 24.0,
            })
            .center_x(Fill);
        // One height for every tab, as tall as the window allows, so the
        // dialog does not jump when the tab changes.
        let window_height = self
            .windows
            .get(&id)
            .map_or(DIALOG_HEIGHT, |window| window.size.height);
        let height = (window_height - 48.0).clamp(240.0, DIALOG_HEIGHT);
        let settings_scroll = reading_scroll::on_dialog(
            component::scroll(container(content).padding(iced::Padding {
                top: 16.,
                right: inset,
                bottom: 20.,
                left: inset,
            }))
            .height(Fill)
            .stretch(true)
            .id(settings_scroll_id(id)),
            reading_scroll::Kind::Sidebar,
            false,
        );
        let card = container(column![
            container(header).padding(iced::Padding {
                top: 24.0,
                right: 0.0,
                bottom: 0.0,
                left: inset,
            }),
            ui::bound::Bound::new(self.settings_tab, settings_scroll),
            // A hairline over the version footer, so text scrolled under it
            // reads as continuing rather than cut off.
            container(space().height(1))
                .width(Fill)
                .style(|theme| container::Style::default()
                    .background(ui::Scheme::of(theme).outline_variant)),
            footer,
        ])
        .id(settings_card_id(id))
        .width(Length::Fixed(520.0))
        .height(Length::Fixed(height))
        .style(style::dialog);
        // A click on the dimmed window around the dialog closes it. The
        // dialog only fades in (see where it is shown): growing in did not
        // look right for a card this large.
        mouse_area(
            container(opaque(card))
                .padding([24., inset])
                .center(Fill)
                .style(style::scrim),
        )
        .on_press(Message::CloseSettings(id))
        .into()
    }
}

pub(super) fn settings_card_id(id: window::Id) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-card-{id:?}"))
}

pub(super) fn settings_scroll_id(id: window::Id) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-scroll-{id:?}"))
}

/// The text field a storage row types into, to focus when its shown path
/// is clicked.
pub(super) fn storage_input_id(storage: super::Storage) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-storage-{storage:?}"))
}

/// A storage row's path, not being typed: in a box like the text field's,
/// shortened in the middle to fit, with the full path on hover. A click
/// types into it.
pub(super) fn shown_storage_path<'a>(
    label: String,
    path: String,
    storage: super::Storage,
) -> Element<'a, Message> {
    use iced::widget::{button, responsive, text};
    let full = path.clone();
    let body = responsive(move |size| {
        // The box's 16-point padding on each side and its border.
        let room = (size.width - 34.0).max(0.0);
        let shown = fit_path(&path, |s| ui::font::measure(s, Type::BodyLarge) <= room);
        column![
            ui::styled(label.clone(), Type::BodySmall).style(style::on_surface_variant),
            ui::styled(shown, Type::BodyLarge).wrapping(text::Wrapping::None),
        ]
        .spacing(1)
        .padding([7, 16])
        .into()
    });
    let field = button(container(body).height(56))
        .width(Fill)
        .padding(0)
        .on_press(Message::StorageEdit(storage))
        .style(|theme, status| {
            let scheme = ui::Scheme::of(theme);
            button::Style {
                background: None,
                text_color: scheme.on_surface,
                border: iced::border::rounded(4).width(1).color(
                    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        scheme.on_surface
                    } else {
                        scheme.outline
                    },
                ),
                ..Default::default()
            }
        });
    prev::ui::reading::title_hover(field, full, 0.)
}

/// `path` as it fits by `fits`, shortened in the middle, never at its end
/// (shared with the PDF Inspector).
pub use prev::info::fit_path;

/// A pop-up button's 1-point edge on a Settings card: the hint colour
/// blended 80% over the card, at least 3:1 against it in light and dark.
/// (The pop-up's own fill matched the card, 1.00:1, so it did not show.)
pub fn field_edge(theme: &iced::Theme) -> iced::Color {
    let scheme = ui::Scheme::of(theme);
    let (hint, card) = (scheme.hint, scheme.chrome);
    let mix = |a: f32, b: f32| a * 0.8 + b * 0.2;
    iced::Color::from_rgb(
        mix(hint.r, card.r),
        mix(hint.g, card.g),
        mix(hint.b, card.b),
    )
}

/// The top of the window a menu leaves free, for the window's own buttons.
pub(super) const MENU_ROOM: f32 = prev::title_bar_macos::PDF_BAR_HEIGHT;

/// A Settings pop-up button with a visible 1-point edge.
pub(super) fn edged_popup<'a>(popup: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(popup)
        .width(Fill)
        .style(|theme| {
            container::Style::default()
                .border(iced::border::rounded(20).width(1).color(field_edge(theme)))
        })
        .into()
}
