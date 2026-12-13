//! The Settings dialog: a fixed header with the title, close button and
//! tabs, and below it the chosen tab's settings, which scroll.

#[cfg(not(target_os = "macos"))]
use iced::Theme;
use iced::widget::{container, mouse_area, opaque, space, toggler};
use iced::{Center, Element, Fill, Length};
use prev::ui::button::Kind;
use prev::ui::component::Backdrop;
use prev::ui::dir::row;
use prev::ui::{self, Icon, Type, component, style};
use prev::{column, row};
#[cfg(target_os = "macos")]
use prev_store::settings::AssistantMode;
use prev_store::settings::{Appearance, ColorChoice};

use iced::keyboard::{Key, Modifiers};
use iced::{Task, window};
use prev::shortcuts::{self, Action};

use super::{ACCENT_SWATCHES, Message, Prev, accent_swatch, chosen_accent, color_to_hex};

/// The tabs Settings is split into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Reading,
    Appearance,
    Shortcuts,
    Assistant,
    AssistantAgents,
    Storage,
}

/// How tall the dialog is at most, so it keeps one height across tabs.
const DIALOG_HEIGHT: f32 = 720.0;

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
        toggler(on).on_toggle(toggled).size(28).style(style::switch),
    ]
    .spacing(16)
    .align_y(Center)
    .into()
}

/// A setting with a title, a note, its value and a slider.
#[cfg(not(target_os = "macos"))]
fn slider_row<'a>(
    title: String,
    note: String,
    value_label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    changed: fn(f32) -> Message,
) -> Element<'a, Message> {
    row![
        column![
            ui::styled(title, Type::BodyLarge),
            ui::aligned(ui::styled(note, Type::BodyMedium).style(style::on_surface_variant)),
        ]
        .spacing(2)
        .width(Fill),
        ui::styled(value_label, Type::LabelLarge).style(style::on_surface_variant),
        iced::widget::slider(range, value, changed)
            .step(step)
            .on_release(Message::SliderReleased)
            .width(160)
            .height(style::SLIDER_HEIGHT)
            .style(|theme: &Theme, status| {
                style::slider(Backdrop::ContainerHigh.color(&ui::Scheme::of(theme)))(theme, status)
            }),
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
            Self::AssistantAgents => Self::Assistant,
            tab => tab,
        }
    }

    fn label(self) -> String {
        match self {
            Self::General => prev::fl!("settings-tab-general"),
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
        let mut header = column![
            row![
                ui::aligned(ui::styled(prev::fl!("settings-title"), Type::HeadlineSmall)),
                component::tip(
                    ui::icon_button(Icon::Close).on_press(Message::CloseSettings(id)),
                    prev::fl!("common-close")
                ),
            ]
            .align_y(Center),
            tabs,
        ]
        .spacing(12);
        if self.settings_tab == SettingsTab::Shortcuts {
            header = header.push(self.shortcut_header(id));
        }
        if self.settings_tab == SettingsTab::Shortcuts && let Some(error) = &self.settings_error {
            header = header.push(ui::styled(error, Type::BodyMedium).style(style::error_text));
        }
        let mut content = match self.settings_tab {
            SettingsTab::General => self.general_settings(id),
            SettingsTab::Reading => self.reading_settings(),
            SettingsTab::Shortcuts => self.shortcut_rows(id),
            SettingsTab::Appearance => self.appearance_settings(),
            SettingsTab::Assistant | SettingsTab::AssistantAgents => {
                let agents = self.settings_tab == SettingsTab::AssistantAgents;
                let section = if agents {
                    self.agent_settings()
                } else {
                    self.assistant_settings(id)
                };
                column![
                    row![
                        ui::button(Kind::Tonal, "Setup")
                            .selected(!agents)
                            .on_press(Message::SettingsTab(SettingsTab::Assistant)),
                        ui::button(Kind::Tonal, SettingsTab::AssistantAgents.label())
                            .selected(agents)
                            .on_press(Message::SettingsTab(SettingsTab::AssistantAgents)),
                    ]
                    .spacing(8),
                    section,
                ]
                .spacing(12)
            }
            SettingsTab::Storage => self.storage_settings(),
        };
        let save_error = self.settings_error.as_ref().filter(|_| self.settings_tab != SettingsTab::Shortcuts);
        for error in [save_error, self.recent_previews_error.as_ref()]
            .into_iter()
            .flatten()
        {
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
        let settings_scroll = component::scroll(container(content).padding(iced::Padding {
            top: 16.,
            right: inset,
            bottom: 20.,
            left: inset,
        }))
        .height(Fill)
        .id(settings_scroll_id(id));
        let card = container(column![
            container(header).padding(iced::Padding {
                top: 24.0,
                right: inset,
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
        .width(Length::Fixed(520.0))
        .height(Length::Fixed(height))
        .style(style::dialog);
        // A click on the dimmed window around the dialog closes it. The
        // dialog shows at once, even with animations on: growing in did
        // not look right for a card this large.
        mouse_area(
            container(opaque(card))
                .padding([24., inset])
                .center(Fill)
                .style(style::scrim),
        )
        .on_press(Message::CloseSettings(id))
        .into()
    }

    fn session_settings(&self) -> Element<'_, Message> {
        let mut content = column![switch_row(
            prev::fl!("settings-restore-session"),
            prev::fl!("settings-restore-session-note"),
            self.session.enabled(),
            Message::RestoreSession,
        )]
        .spacing(8);
        if self.session.enabled() {
            content = content.push(
                ui::button(Kind::Tonal, prev::fl!("settings-forget-session"))
                    .on_press(Message::RestoreSession(false)),
            );
        }
        if let Some(error) = &self.session.error {
            content = content.push(ui::aligned(
                ui::styled(error, Type::BodyMedium).style(style::error_text),
            ));
        }
        content.into()
    }

    fn reading_settings(&self) -> iced::widget::Column<'_, Message> {
        use prev::ui::reading::controls::{self, Control, LINK_HEADING, MODES, SPEEDS};
        use prev_store::settings::WidthMargins;

        let option = |control: Control| {
            let selected = match control {
                Control::Speed(speed) => speed == self.settings.scroll_speed,
                Control::Link(mode) => mode == self.settings.linked_scroll_mode,
                _ => false,
            };
            (
                ui::button(Kind::Tonal, control.label())
                    .selected(selected)
                    .on_press(Message::ReadingDefault(control)),
                control.help(),
            )
        };
        let margin = |label, value| {
            (
                ui::button(Kind::Tonal, label)
                    .selected(self.settings.width_margins == value)
                    .on_press(Message::WidthMargins(value)),
                controls::margin_help(value),
            )
        };
        let mut content = column![
            component::section("Default Scroll Speed"),
            component::connected_with_help(SPEEDS.map(option).into()),
            component::section(LINK_HEADING),
            component::connected_with_help(MODES.map(option).into()),
            component::section("PDF Page Margins"),
            component::connected_with_help(vec![
                margin(prev::fl!("settings-width-edge"), WidthMargins::Edge),
                margin(prev::fl!("settings-width-small"), WidthMargins::Small),
                margin(prev::fl!("settings-width-wide"), WidthMargins::Wide),
            ]),
            ui::styled(prev::fl!("settings-width-hint"), Type::BodySmall)
                .style(style::on_surface_variant),
            controls::settings_help(
                switch_row(
                    "Laser Edge Bounce".into(),
                    "Let the laser point bounce and settle at the edge.".into(),
                    self.settings.laser_gravity,
                    Message::LaserGravityToggled,
                ),
                "Turn this off to hide the dot when the pointer leaves the window."
            ),
            ui::button(
                Kind::Text,
                if self.more_reading_options {
                    "Fewer reading options"
                } else {
                    "More reading options"
                }
            )
            .on_press(Message::MoreReadingOptions(!self.more_reading_options)),
        ]
        .spacing(12);
        if self.more_reading_options {
            content = content
                .push(
                    iced::widget::checkbox(self.settings.live_text_ocr)
                        .label("Recognize text in scanned pages")
                        .on_toggle(Message::LiveTextOcrToggled)
                        .style(style::checkbox),
                )
                .push(
                    iced::widget::checkbox(self.settings.selection_pill)
                        .label("Show quick actions over selected text")
                        .on_toggle(Message::SelectionPillToggled)
                        .style(style::checkbox),
                );
        }
        content
    }

    /// Languages and the default app.
    fn general_settings(&self, _id: window::Id) -> iced::widget::Column<'_, Message> {
        let choice = |label, tabs| {
            ui::button(Kind::Tonal, label)
                .selected(self.settings.open_in_tabs == tabs)
                .on_press(Message::OpenInTabs(tabs))
        };
        let content = column![
            component::section(prev::fl!("settings-open-files-in")),
            row![
                choice(prev::fl!("settings-open-files-tabs"), true),
                choice(prev::fl!("settings-open-files-windows"), false),
            ]
            .spacing(8),
            self.session_settings(),
            component::section("Trash"),
            iced::widget::checkbox(self.settings.ask_before_trash)
                .label("Ask before moving files to the Trash")
                .on_toggle(Message::AskBeforeTrashToggled)
                .style(style::checkbox),
            component::section(prev::fl!("settings-language")),
            self.language_field(),
            component::section(prev::fl!("settings-input-language")),
            self.input_language_field(),
            ui::aligned(
                ui::styled(prev::fl!("settings-input-language-note"), Type::BodySmall)
                    .style(style::on_surface_variant)
            ),
            component::section(prev::fl!("settings-default-app")),
            self.default_app_view(),
        ]
        .spacing(12);
        #[cfg(target_os = "macos")]
        let content = content.push(self.share_settings(_id));
        content
    }

    #[cfg(target_os = "macos")]
    fn share_settings(&self, id: window::Id) -> Element<'_, Message> {
        let row_body = row![
            column![
                iced::widget::text(prev::fl!("settings-share-menu"))
                    .size(13.5)
                    .style(|theme| iced::widget::text::Style {
                        color: Some(ui::Scheme::of(theme).on_surface),
                    }),
                iced::widget::text(prev::fl!("settings-share-note"))
                    .size(12)
                    .style(style::on_surface_variant),
            ]
            .spacing(2)
            .width(Fill),
            ui::button(Kind::Tonal, prev::fl!("settings-share-customize"))
                .on_press(Message::OpenShareCustomizer(id)),
        ]
        .spacing(12)
        .align_y(Center);
        container(row_body)
            .id(share_section_id(id))
            .width(Fill)
            .into()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn share_customizer_dialog(&self, id: window::Id) -> Element<'_, Message> {
        use iced::widget::{button, mouse_area, opaque, text, toggler};
        use prev::share_macos::{AppKind, customizer_entries};
        use prev::ui::reading as bar;

        use super::share_reorder::{ShareReorderList, ShareRow};

        let fallback;
        let entries = if !self.share_customizer_entries.is_empty() {
            self.share_customizer_entries.as_slice()
        } else {
            fallback = customizer_entries(&self.settings.share_apps, &self.settings.share_order);
            fallback.as_slice()
        };
        let count = entries.len();
        let mut rows = Vec::with_capacity(count);
        for (idx, entry) in entries.iter().enumerate() {
            let enabled = !self.settings.share_hidden.iter().any(|h| h == &entry.id);
            let icon_el: Element<'_, Message> = if let Some(path) = &entry.app_path {
                if entry.present
                    && let Some(handle) = prev::share_macos::app_icon_handle(path)
                {
                    iced::widget::image(handle).width(20).height(20).into()
                } else {
                    ui::icon::icon(Icon::BrokenImage, 20)
                        .style(style::on_surface_variant)
                        .into()
                }
            } else {
                let sf = entry.sf_symbol.unwrap_or("square.and.arrow.up");
                container(bar::sf_symbol(
                    sf,
                    Icon::OpenInNew,
                    15.0,
                    20,
                    false,
                    bar::SymbolTint::Ink,
                ))
                .center_x(20)
                .center_y(20)
                .into()
            };
            let detail = match entry.kind {
                Some(AppKind::Web) => Some(prev::fl!("settings-share-web-short")),
                Some(AppKind::Browser) => Some(prev::fl!("settings-share-browser")),
                Some(AppKind::Missing) => Some(prev::fl!("settings-share-missing")),
                _ => None,
            };
            let mut label_col = column![text(entry.label.clone()).size(14).style(|theme| {
                text::Style {
                    color: Some(ui::Scheme::of(theme).on_surface),
                }
            })]
            .width(Fill);
            if let Some(detail) = detail {
                label_col = label_col.push(text(detail).size(12).style(if entry.present {
                    style::on_surface_variant
                } else {
                    style::error_text
                }));
            }
            let body: Element<'_, Message> = row![icon_el, label_col]
                .spacing(8)
                .align_y(Center)
                .width(Fill)
                .into();

            let move_up = bar::hover(
                button(
                    container(bar::sf_symbol(
                        "chevron.up",
                        Icon::ExpandLess,
                        10.0,
                        14,
                        true,
                        if idx > 0 {
                            bar::SymbolTint::Hint
                        } else {
                            bar::SymbolTint::Disabled
                        },
                    ))
                    .center_x(20)
                    .center_y(20),
                )
                .width(20)
                .height(20)
                .padding(0)
                .style(|theme, status| bar::choice_style(theme, status, false))
                .on_press_maybe((idx > 0).then(|| Message::MoveShareEntry(entry.id.clone(), -1))),
                "Move up".to_owned(),
            );
            let move_down = bar::hover(
                button(
                    container(bar::sf_symbol(
                        "chevron.down",
                        Icon::ExpandMore,
                        10.0,
                        14,
                        true,
                        if idx + 1 < count {
                            bar::SymbolTint::Hint
                        } else {
                            bar::SymbolTint::Disabled
                        },
                    ))
                    .center_x(20)
                    .center_y(20),
                )
                .width(20)
                .height(20)
                .padding(0)
                .style(|theme, status| bar::choice_style(theme, status, false))
                .on_press_maybe(
                    (idx + 1 < count).then(|| Message::MoveShareEntry(entry.id.clone(), 1)),
                ),
                "Move down".to_owned(),
            );
            let mut ctrl_row = row![move_up, move_down].spacing(6).align_y(Center);
            if let Some(app_path) = &entry.app_path {
                let remove_btn = bar::hover(
                    button(
                        container(bar::sf_symbol(
                            "minus.circle",
                            Icon::Close,
                            15.0,
                            20,
                            false,
                            bar::SymbolTint::Hint,
                        ))
                        .center_x(24)
                        .center_y(24),
                    )
                    .width(24)
                    .height(24)
                    .padding(0)
                    .style(|theme, status| bar::choice_style(theme, status, false))
                    .on_press(Message::RemoveShareApp(app_path.clone())),
                    prev::fl!("share-remove-app"),
                );
                ctrl_row = ctrl_row.push(remove_btn);
            }
            let entry_id_for_toggle = entry.id.clone();
            let switch = toggler(enabled)
                .size(20)
                .on_toggle(move |on| Message::ToggleShareEntry(entry_id_for_toggle.clone(), on))
                .style(|theme, status| {
                    let s = ui::Scheme::of(theme);
                    let is_toggled = matches!(
                        status,
                        toggler::Status::Active { is_toggled: true }
                            | toggler::Status::Hovered { is_toggled: true }
                    );
                    toggler::Style {
                        background: if is_toggled {
                            s.filled.into()
                        } else {
                            s.tool_sel.into()
                        },
                        background_border_width: if is_toggled { 0.0 } else { 1.0 },
                        background_border_color: s.outline,
                        foreground: iced::Color::WHITE.into(),
                        foreground_border_width: 0.0,
                        foreground_border_color: iced::Color::TRANSPARENT,
                        border_radius: Some(10.0.into()),
                        padding_ratio: 0.12,
                        text_color: None,
                    }
                });
            ctrl_row = ctrl_row.push(switch);
            rows.push(ShareRow {
                id: entry.id.clone(),
                body,
                controls: ctrl_row.into(),
            });
        }

        let header = column![
            text(prev::fl!("share-customize-title"))
                .size(17)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .style(|theme| text::Style {
                    color: Some(ui::Scheme::of(theme).on_surface),
                }),
            text(prev::fl!("share-customize-hint"))
                .size(12.5)
                .style(style::on_surface_variant),
        ]
        .spacing(4);

        let add_btn = button(
            container(
                row![
                    bar::sf_symbol("plus", Icon::Add, 13.0, 16, true, bar::SymbolTint::Ink),
                    text(prev::fl!("share-add-app")).size(13),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .center_y(32),
        )
        .height(32)
        .padding([0, 12])
        .on_press(Message::PickShareApps)
        .style(|theme, status| {
            let s = ui::Scheme::of(theme);
            let bg = match status {
                button::Status::Hovered => s.hover,
                button::Status::Pressed => s.pressed,
                _ => iced::Color::TRANSPARENT,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: s.on_surface,
                border: iced::border::rounded(8).width(1).color(s.outline),
                ..button::Style::default()
            }
        });

        let restore_btn =
            button(container(text(prev::fl!("share-restore")).size(12.5)).center_y(32))
                .height(32)
                .padding([0, 10])
                .on_press(Message::RestoreShareDefaults)
                .style(|theme, status| {
                    let s = ui::Scheme::of(theme);
                    let bg = match status {
                        button::Status::Hovered => s.hover,
                        button::Status::Pressed => s.pressed,
                        _ => iced::Color::TRANSPARENT,
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: s.hint,
                        border: iced::border::rounded(8),
                        ..button::Style::default()
                    }
                });

        let done_btn = button(
            container(text(prev::fl!("toolbar-done")).size(13).font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..ui::font::TEXT
            }))
            .center_y(32),
        )
        .height(32)
        .padding([0, 16])
        .on_press(Message::CloseShareCustomizer(id))
        .style(|theme, status| {
            let s = ui::Scheme::of(theme);
            let bg = match status {
                button::Status::Hovered => s.filled_hover,
                button::Status::Pressed => s.filled_pressed,
                _ => s.filled,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: s.on_filled,
                border: iced::border::rounded(8),
                ..button::Style::default()
            }
        });

        let footer = container(
            row![add_btn, space::horizontal(), restore_btn, done_btn]
                .spacing(8)
                .align_y(Center),
        )
        .height(52)
        .align_y(Center);

        let divider = || {
            container(space()).width(Fill).height(1).style(|theme| {
                container::Style::default().background(ui::Scheme::of(theme).outline_variant)
            })
        };

        let list_body: Element<'_, Message> =
            ShareReorderList::new(rows, !self.system_animations, Message::ReorderShare).into();
        let sheet = container(
            column![
                container(header).padding([18, 20]),
                divider(),
                list_body,
                divider(),
                container(footer).padding([0, 20]),
            ]
            .width(440),
        )
        .width(440)
        .max_height(560)
        .style(|theme| {
            let s = ui::Scheme::of(theme);
            container::Style::default()
                .background(s.menu)
                .border(iced::border::rounded(14).width(1).color(s.outline_variant))
                .shadow(iced::Shadow {
                    color: iced::Color::from_rgba8(0, 0, 0, if s.dark { 0.45 } else { 0.22 }),
                    offset: iced::Vector::new(0.0, 12.0),
                    blur_radius: 32.0,
                })
        });

        mouse_area(
            container(opaque(sheet))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill)
                .style(|theme| {
                    let dark = ui::Scheme::of(theme).dark;
                    container::Style::default().background(iced::Color::from_rgba8(
                        0,
                        0,
                        0,
                        if dark { 0.45 } else { 0.25 },
                    ))
                }),
        )
        .on_press(Message::CloseShareCustomizer(id))
        .into()
    }

    /// Light or dark, colors, and how windows look and move.
    fn appearance_settings(&self) -> iced::widget::Column<'_, Message> {
        let appearance = self.settings.appearance;
        let dark = self.theme.extended_palette().is_dark;
        let choice = |glyph: Icon, label: String, value: Appearance| {
            ui::with_icon(Kind::Tonal, glyph, label)
                .selected(appearance == value)
                .on_press(Message::AppearanceSelected(value))
        };
        let colors = self.settings.color_choice();
        let color_choice = |label, choice| {
            ui::button(Kind::Tonal, label)
                .selected(colors == choice)
                .on_press(Message::ColorChoiceSelected(choice))
        };
        let accent_note = match (colors, &self.omarchy, self.system_accent) {
            (ColorChoice::Cove, _, _) => prev::fl!("settings-colors-cove-note"),
            (ColorChoice::Custom, _, _) => prev::fl!("settings-accent-chosen-note"),
            (ColorChoice::System, Some(palette), _) => {
                prev::fl!("settings-omarchy-note", theme = palette.name.as_str())
            }
            (ColorChoice::System, None, Some(_)) => prev::fl!("settings-system-accent-note"),
            (ColorChoice::System, None, None) => prev::fl!("settings-system-accent-none"),
        };
        let chosen = chosen_accent(&self.settings);
        let chosen_hex = color_to_hex(chosen);
        let replace_mode = self.accent_picker.as_ref().is_some_and(|p| p.replace_mode);
        let accent_overrides = self.settings.palette_overrides.get("accent");
        let custom_dot = self
            .settings
            .custom_swatches
            .get("accent")
            .and_then(|hex| ui::color_picker::parse_hex(hex));
        let swatches = (colors == ColorChoice::Custom).then(|| {
            let mut items: Vec<Element<'_, Message>> = ACCENT_SWATCHES
                .iter()
                .enumerate()
                .map(|(idx, &default_swatch)| {
                    let swatch = accent_overrides
                        .and_then(|map| map.get(&idx.to_string()))
                        .and_then(|hex| ui::color_picker::parse_hex(hex))
                        .map_or(default_swatch, |[r, g, b]| iced::Color::from_rgb8(r, g, b));
                    accent_swatch(
                        idx,
                        swatch,
                        color_to_hex(swatch).eq_ignore_ascii_case(&chosen_hex),
                        replace_mode,
                    )
                })
                .collect();
            let spectrum_selected = self.accent_picker.is_some()
                || custom_dot
                    .map(ui::color_picker::format_hex)
                    .is_some_and(|hex| hex.eq_ignore_ascii_case(&chosen_hex));
            items.push(ui::color_picker::spectrum_slot(
                custom_dot,
                spectrum_selected,
                32.0,
                24.0,
                Message::AccentPickerToggle,
            ));
            let mut block = column![row(items).spacing(4).wrap()].spacing(8);
            if let Some(picker) = self.accent_picker.as_ref() {
                block = block.push(ui::color_picker::popover_card(
                    picker,
                    &self.settings.recent_colors,
                    accent_overrides.is_some_and(|m| !m.is_empty()),
                    true,
                    Message::AccentPickerAction,
                ));
            }
            let derived = ui::Scheme::new(chosen, dark, false).primary;
            if ui::scheme::oklab_delta_e(chosen, derived) > 0.02 {
                block = block.push(ui::aligned(
                    ui::styled(prev::fl!("settings-accent-tuned"), Type::BodySmall)
                        .style(style::on_surface_variant),
                ));
            }
            block
        });
        let animations_note = if self.system_animations {
            prev::fl!("settings-animations-note")
        } else {
            prev::fl!("settings-animations-reduced")
        };
        let cove_tone_row = (colors == ColorChoice::Cove).then(|| {
            let tone = self.settings.cove_tone;
            if dark {
                // The paper tone only shows in light mode: dimmed here, with
                // a note, but still changeable, to set it ahead of time.
                return light_only_tones(tone);
            }
            let tone_btn = |label: &str, value: prev_store::settings::CoveTone| {
                ui::button(Kind::Tonal, label)
                    .selected(tone == value)
                    .on_press(Message::CoveToneSelected(value))
            };
            component::connected(vec![
                tone_btn("Warm Cream", prev_store::settings::CoveTone::WarmCream),
                tone_btn("Soft Stone", prev_store::settings::CoveTone::SoftStone),
            ])
        });
        let content = column![
            component::connected(vec![
                choice(
                    Icon::Settings,
                    prev::fl!("settings-appearance-system"),
                    Appearance::System
                ),
                choice(
                    Icon::LightMode,
                    prev::fl!("settings-appearance-light"),
                    Appearance::Light
                ),
                choice(
                    Icon::DarkMode,
                    prev::fl!("settings-appearance-dark"),
                    Appearance::Dark
                ),
            ]),
            component::section(prev::fl!("settings-colors")),
            component::connected(vec![
                color_choice(prev::fl!("settings-colors-cove"), ColorChoice::Cove),
                color_choice(prev::fl!("settings-colors-system"), ColorChoice::System),
                color_choice(prev::fl!("settings-colors-custom"), ColorChoice::Custom),
            ]),
            column![ui::aligned(
                ui::styled(accent_note, Type::BodyMedium).style(style::on_surface_variant)
            ),]
            .extend(cove_tone_row.map(Element::from))
            .extend(swatches.map(Element::from))
            .spacing(8),
            component::section(prev::fl!("settings-windows")),
        ]
        .spacing(12);
        #[cfg(not(target_os = "macos"))]
        let content = content.push(switch_row(
            prev::fl!("settings-auto-hide"),
            prev::fl!("settings-auto-hide-note"),
            self.settings.auto_hide_toolbar,
            Message::AutoHideToolbarToggled,
        ));
        let content = content.push(switch_row(
            prev::fl!("settings-animations"),
            animations_note,
            self.settings.animations,
            Message::AnimationsToggled,
        ));
        let content = if cfg!(target_os = "macos") {
            content.push(switch_row(
                prev::fl!("settings-recent-previews"),
                prev::fl!("settings-recent-previews-note"),
                self.recent_previews,
                Message::RecentPreviewsToggled,
            ))
        } else {
            content
        };
        #[cfg(not(target_os = "macos"))]
        let content = content.extend([
            slider_row(
                prev::fl!("settings-corner-radius"),
                prev::fl!("settings-corner-radius-note"),
                prev::fl!(
                    "settings-corner-radius-value",
                    radius = format!("{:.0}", self.settings.corner_radius)
                ),
                0.0..=32.0,
                self.settings.corner_radius,
                1.0,
                Message::CornerRadius,
            ),
            slider_row(
                prev::fl!("settings-overlay"),
                prev::fl!("settings-overlay-note"),
                prev::fl!(
                    "settings-overlay-value",
                    percent = format!("{:.0}", self.settings.overlay_transparency)
                ),
                0.0..=90.0,
                self.settings.overlay_transparency,
                5.0,
                Message::OverlayTransparency,
            ),
        ]);
        content
    }

    /// Outside control: whether agents may control prev, and what prev
    /// asks about first.
    fn agent_settings(&self) -> iced::widget::Column<'_, Message> {
        column![
            switch_row(
                prev::fl!("settings-allow-outside-control"),
                prev::fl!("settings-allow-outside-control-note"),
                self.settings.outside_control,
                Message::OutsideControlToggled,
            ),
            self.allowed_agents_view(),
            self.ask_before_view(),
        ]
        .spacing(12)
    }

    fn assistant_settings(&self, _id: window::Id) -> iced::widget::Column<'_, Message> {
        #[cfg(target_os = "macos")]
        {
            let choice = |label, detail, mode| {
                assistant_choice(label, detail, self.settings.assistant_mode == mode, mode)
            };
            let modes = column![
                ui::aligned(
                    ui::styled(prev::fl!("settings-assistant-lead"), Type::BodyMedium)
                        .style(style::on_surface_variant)
                ),
                choice(
                    prev::fl!("settings-assistant-panel"),
                    prev::fl!("settings-assistant-panel-detail"),
                    AssistantMode::SidePanel,
                ),
                choice(
                    prev::fl!("settings-assistant-external"),
                    prev::fl!("settings-assistant-external-detail"),
                    AssistantMode::ExternalApp,
                ),
            ]
            .spacing(8);
            let section = if self.settings.uses_assistant_panel() {
                self.assistant_models_settings()
            } else {
                let app = self.settings.reading_assistant_app.as_ref();
                let chosen = app
                    .and_then(|path| path.file_stem())
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| prev::fl!("reading-no-app"));
                let picker = row![
                    ui::styled(chosen, Type::BodyMedium),
                    space::horizontal(),
                    ui::button(Kind::Text, prev::fl!("settings-assistant-choose"))
                        .on_press_maybe(self.active(_id).map(Message::ChooseReadingApp)),
                ]
                .align_y(Center);
                let picker = if app.is_some() {
                    picker.push(
                        ui::button(Kind::Text, prev::fl!("settings-assistant-clear"))
                            .on_press(Message::ClearReadingApp),
                    )
                } else {
                    picker
                };
                column![picker]
            };
            column![modes, section].spacing(12)
        }
        #[cfg(not(target_os = "macos"))]
        self.assistant_models_settings()
    }

    /// The models the assistant panel can use, and adding one.
    fn assistant_models_settings(&self) -> iced::widget::Column<'_, Message> {
        use super::assistant::{
            ContextSize, Found, ModelMessage, ProviderChoice, choice_of, context_sizes,
            provider_label, shown_name,
        };
        let send = |message: ModelMessage| Message::ModelSettings(message);
        let note = |text: String| {
            ui::aligned(ui::styled(text, Type::BodyMedium).style(style::on_surface_variant))
        };
        let small = |text: String| {
            ui::aligned(ui::styled(text, Type::BodySmall).style(style::on_surface_variant))
        };
        let context_menu = |size: u32, on_pick: Box<dyn Fn(ContextSize) -> Message>| {
            ui::dropdown::pick(context_sizes(), Some(ContextSize(size)), on_pick)
                .size(ui::button::Size::ExtraSmall)
        };
        let mut models = column![note(prev::fl!("settings-assistant-note"))].spacing(8);
        if self.assistant_models.is_empty() {
            models = models.push(note(prev::fl!("settings-assistant-none")));
        }
        for model in &self.assistant_models {
            let used = self.settings.assistant_model.as_deref() == Some(model.id.as_str());
            let choice = choice_of(model);
            let provider = choice.as_ref().map_or_else(
                || model.provider.clone(),
                |choice| provider_label(choice.provider),
            );
            let detail = match &model.address {
                Some(address) => format!("{provider} · {address}"),
                None => provider,
            };
            let context: Element<'_, Message> = match &choice {
                Some(choice) if choice.provider.sets_context() => {
                    let id = model.id.clone();
                    component::tip(
                        context_menu(
                            model.context.unwrap_or(prev_assist::DEFAULT_CONTEXT),
                            Box::new(move |size| send(ModelMessage::Context(id.clone(), size))),
                        ),
                        prev::fl!("settings-assistant-context"),
                    )
                }
                _ => space().into(),
            };
            let action: Element<'_, Message> = if used {
                ui::styled(prev::fl!("settings-assistant-in-use"), Type::LabelLarge)
                    .style(style::on_surface_variant)
                    .into()
            } else {
                ui::button(Kind::Text, prev::fl!("settings-assistant-use"))
                    .on_press(send(ModelMessage::Use(model.id.clone())))
                    .into()
            };
            // One width, so the context menus line up.
            let action = container(action)
                .width(72)
                .align_x(iced::alignment::Horizontal::Center);
            models = models.push(
                row![
                    column![
                        ui::styled(shown_name(model), Type::BodyLarge),
                        ui::styled(detail, Type::BodyMedium).style(style::on_surface_variant),
                    ]
                    .spacing(2)
                    .width(Fill),
                    context,
                    action,
                    component::tip(
                        ui::icon_button(Icon::Delete)
                            .on_press(send(ModelMessage::Remove(model.id.clone()))),
                        prev::fl!("settings-assistant-remove")
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }

        let form = &self.model_form;
        let provider = form.provider;
        let label = provider_label(provider);
        let provider_menu = ui::dropdown::pick(
            prev_assist::Provider::ALL.map(ProviderChoice),
            Some(ProviderChoice(provider)),
            |choice| Message::ModelSettings(ModelMessage::Provider(choice)),
        )
        .width(Fill);
        let mut add = column![
            component::section(prev::fl!("settings-assistant-add")),
            provider_menu,
        ]
        .spacing(12);

        // How prev reaches the provider: its key, or its server.
        if provider.needs_key() {
            if form.asks_for_key() {
                add = add.push(
                    row![
                        container(component::text_field(
                            prev::fl!("settings-assistant-key"),
                            &form.key,
                            Backdrop::ContainerHigh,
                            |input| {
                                input
                                    .secure(true)
                                    .on_input(move |key| send(ModelMessage::Key(key)))
                                    .on_submit(send(ModelMessage::UseKey))
                            },
                        ))
                        .width(Fill),
                        component::beside_field(
                            ui::button(Kind::Filled, prev::fl!("settings-assistant-use-key"))
                                .on_press(send(ModelMessage::UseKey))
                        ),
                    ]
                    .spacing(8)
                    .align_y(Center),
                );
                if let Some(page) = prev_assist::key_page(provider) {
                    add = add.push(
                        row![
                            container(small(prev::fl!(
                                "settings-assistant-key-where",
                                provider = label.clone()
                            )))
                            .width(Fill),
                            ui::button(Kind::Text, prev::fl!("settings-assistant-get-key"))
                                .on_press(send(ModelMessage::OpenLink(page))),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    );
                }
            } else if form.key_kept == Some(true) {
                add = add.push(
                    row![
                        container(note(prev::fl!(
                            "settings-assistant-key-kept",
                            provider = label.clone()
                        )))
                        .width(Fill),
                        ui::button(Kind::Text, prev::fl!("settings-assistant-change-key"))
                            .on_press(send(ModelMessage::ChangeKey)),
                    ]
                    .spacing(8)
                    .align_y(Center),
                );
            }
        } else {
            // The address field shows when no server answered, or one was
            // found at the address typed; it has its own Look again.
            let found = matches!(form.found, Found::Models(..) | Found::Looking);
            let field_shown = !(found && form.address.is_empty()) || form.other_address;
            let server: Element<'_, Message> = match &form.found {
                Found::Models(Some(address), _) => {
                    let mut line = row![
                        container(small(prev::fl!(
                            "settings-assistant-found-at",
                            provider = label.clone(),
                            // Without the scheme, which would wrap alone.
                            address = address
                                .split_once("://")
                                .map_or(address.as_str(), |(_, rest)| rest)
                                .to_owned()
                        )))
                        .width(Fill),
                    ]
                    .spacing(8)
                    .align_y(Center);
                    if !field_shown {
                        line = line
                            .push(
                                ui::button(
                                    Kind::Text,
                                    prev::fl!("settings-assistant-other-address"),
                                )
                                .on_press(send(ModelMessage::OtherAddress)),
                            )
                            .push(
                                ui::button(Kind::Text, prev::fl!("settings-assistant-look-again"))
                                    .on_press(send(ModelMessage::Search)),
                            );
                    }
                    line.into()
                }
                Found::NoServer => {
                    let mut lines = column![note(prev::fl!(
                        "settings-assistant-no-server",
                        provider = label.clone()
                    ))]
                    .spacing(8);
                    if let Some(page) = prev_assist::server_page(provider) {
                        lines = lines.push(
                            ui::button(
                                Kind::Tonal,
                                prev::fl!(
                                    "settings-assistant-get-server",
                                    provider = label.clone()
                                ),
                            )
                            .on_press(send(ModelMessage::OpenLink(page))),
                        );
                    }
                    lines.into()
                }
                _ => space().into(),
            };
            add = add.push(server);
            if field_shown {
                add = add.push(
                    row![
                        container(component::text_field(
                            prev::fl!(
                                "settings-assistant-address",
                                example = provider.default_address().unwrap_or_default()
                            ),
                            &form.address,
                            Backdrop::ContainerHigh,
                            |input| {
                                input
                                    .on_input(move |address| send(ModelMessage::Address(address)))
                                    .on_submit(send(ModelMessage::Search))
                            },
                        ))
                        .width(Fill),
                        component::beside_field(
                            ui::button(Kind::Text, prev::fl!("settings-assistant-look-again"))
                                .on_press_maybe(
                                    (!matches!(form.found, Found::Looking))
                                        .then_some(send(ModelMessage::Search)),
                                )
                        ),
                    ]
                    .spacing(8)
                    .align_y(Center),
                );
            }
        }
        if provider.sets_context() && matches!(form.found, Found::Models(..)) {
            add = add.push(
                column![
                    row![
                        container(ui::aligned(ui::styled(
                            prev::fl!("settings-assistant-context"),
                            Type::BodyLarge
                        )))
                        .width(Fill),
                        context_menu(
                            form.context,
                            Box::new(move |size| send(ModelMessage::FormContext(size))),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Center),
                    small(prev::fl!("settings-assistant-context-note")),
                ]
                .spacing(4),
            );
        }

        // The models found, to add with one click.
        match &form.found {
            Found::Looking => add = add.push(note(prev::fl!("settings-assistant-looking"))),
            Found::Failed(problem) => {
                add = add.push(ui::aligned(
                    ui::styled(problem.clone(), Type::BodyMedium).style(style::error_text),
                ));
            }
            Found::Models(address, found) => {
                if found.is_empty() {
                    add = add.push(note(prev::fl!(
                        "settings-assistant-found-none",
                        provider = label.clone()
                    )));
                }
                for info in found {
                    // Ollama answers to a name with or without `:latest`.
                    let bare = info.id.strip_suffix(":latest").unwrap_or(&info.id);
                    let added = self.assistant_models.iter().any(|model| {
                        let saved = model.model.strip_suffix(":latest").unwrap_or(&model.model);
                        saved == bare
                            && choice_of(model).is_some_and(|choice| choice.provider == provider)
                            && (model.address == *address
                                || model.address.is_none()
                                    && address.as_deref() == provider.default_address())
                    });
                    let mut tags = Vec::new();
                    if info.recommended {
                        tags.push(prev::fl!("settings-assistant-recommended"));
                    }
                    match info.tools {
                        Some(false) => tags.push(prev::fl!("settings-assistant-no-tools")),
                        Some(true) if !provider.needs_key() => {
                            tags.push(prev::fl!("settings-assistant-uses-tools"));
                        }
                        _ => {}
                    }
                    if info.vision == Some(true) && !provider.needs_key() {
                        tags.push(prev::fl!("settings-assistant-sees"));
                    }
                    let mut detail = info.id.clone();
                    if !tags.is_empty() {
                        detail = format!("{detail} · {}", tags.join(" · "));
                    }
                    let usable = info.tools != Some(false);
                    let button: Element<'_, Message> = if added {
                        ui::styled(prev::fl!("settings-assistant-added-tag"), Type::LabelLarge)
                            .style(style::on_surface_variant)
                            .into()
                    } else if form.adding.as_deref() == Some(info.id.as_str()) {
                        ui::styled(prev::fl!("settings-assistant-trying"), Type::LabelLarge)
                            .style(style::on_surface_variant)
                            .into()
                    } else {
                        ui::button(Kind::Tonal, prev::fl!("settings-assistant-add-button"))
                            .on_press_maybe(
                                (usable && form.adding.is_none())
                                    .then(|| send(ModelMessage::Add(info.id.clone()))),
                            )
                            .into()
                    };
                    let name = ui::styled(info.name.clone(), Type::BodyLarge);
                    let name = if usable {
                        name
                    } else {
                        name.style(style::on_surface_variant)
                    };
                    add = add.push(
                        row![column![name, small(detail)].spacing(2).width(Fill), button,]
                            .spacing(8)
                            .align_y(Center),
                    );
                    // Why its trial failed, on the row tried.
                    if let Some((_, why, help)) =
                        form.failed.as_ref().filter(|(id, ..)| *id == info.id)
                    {
                        let mut line = row![
                            container(ui::aligned(
                                ui::styled(why.clone(), Type::BodySmall)
                                    .style(style::error_text)
                                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                            ))
                            .width(Fill)
                        ]
                        .spacing(8)
                        .align_y(Center);
                        if let Some(page) = help {
                            line = line.push(
                                ui::button(Kind::Text, prev::fl!("settings-assistant-fix-it"))
                                    .on_press(send(ModelMessage::OpenLink(page))),
                            );
                        }
                        add = add.push(line);
                    }
                }
            }
            Found::Nothing | Found::NoServer => {}
        }

        // A model the provider does not list, by its name.
        let reachable = match &form.found {
            Found::Models(..) => true,
            Found::NoServer | Found::Looking => false,
            Found::Nothing | Found::Failed(_) => {
                !provider.needs_key() || form.key_kept == Some(true)
            }
        };
        if reachable {
            add = add.push(
                row![
                    container(component::text_field(
                        prev::fl!(
                            "settings-assistant-model",
                            example = prev_assist::example_model(provider)
                        ),
                        &form.typed,
                        Backdrop::ContainerHigh,
                        |input| {
                            input
                                .on_input(move |name| send(ModelMessage::Typed(name)))
                                .on_submit(send(ModelMessage::Add(form.typed.clone())))
                        },
                    ))
                    .width(Fill),
                    component::beside_field(
                        ui::button(Kind::Text, prev::fl!("settings-assistant-add-button"))
                            .on_press_maybe(
                                (!form.typed.trim().is_empty() && form.adding.is_none())
                                    .then(|| send(ModelMessage::Add(form.typed.clone()))),
                            )
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }
        match &form.status {
            Some(Ok(done)) => add = add.push(note(done.clone())),
            Some(Err(problem)) => {
                add = add.push(ui::aligned(
                    ui::styled(problem.clone(), Type::BodyMedium).style(style::error_text),
                ));
            }
            None => {}
        }
        column![models, add].spacing(20)
    }

    /// Where prev keeps its files.
    fn storage_settings(&self) -> iced::widget::Column<'_, Message> {
        column![self.storage_view()].spacing(12)
    }
}

#[cfg(target_os = "macos")]
fn assistant_choice<'a>(
    label: String,
    detail: String,
    selected: bool,
    mode: AssistantMode,
) -> Element<'a, Message> {
    use iced::widget::button::{self, Status};
    use iced::{Color, border};
    use prev::ui::Scheme;

    let radio = container(container(space().width(6).height(6)).style(move |theme| {
        container::Style::default()
            .background(if selected {
                Scheme::of(theme).on_primary
            } else {
                Color::TRANSPARENT
            })
            .border(border::rounded(3))
    }))
    .center(18)
    .style(move |theme| {
        let scheme = Scheme::of(theme);
        container::Style::default()
            .background(if selected {
                scheme.primary
            } else {
                Color::TRANSPARENT
            })
            .border(border::rounded(9).width(1.5).color(if selected {
                scheme.primary
            } else {
                scheme.outline
            }))
    });
    let description = column![
        ui::styled(label, Type::TitleSmall),
        ui::styled(detail, Type::BodySmall).style(style::on_surface_variant),
    ]
    .width(Fill);
    iced::widget::button(row![radio, description].spacing(10).align_y(Center))
        .width(Fill)
        .padding([10, 14])
        .on_press(Message::AssistantModeSelected(mode))
        .style(move |theme, status| {
            let scheme = Scheme::of(theme);
            button::Style {
                text_color: scheme.on_surface,
                background: if selected {
                    Some(scheme.primary_container.into())
                } else if matches!(status, Status::Hovered | Status::Pressed) {
                    Some(scheme.surface_container_high.into())
                } else {
                    None
                },
                border: border::rounded(12)
                    .width(if selected { 1.5 } else { 1. })
                    .color(if selected {
                        scheme.primary
                    } else {
                        scheme.outline_variant
                    }),
                ..Default::default()
            }
        })
        .into()
}

pub(super) fn settings_scroll_id(id: window::Id) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-scroll-{id:?}"))
}

#[cfg(target_os = "macos")]
fn share_section_id(id: window::Id) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-share-{id:?}"))
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub(super) fn scroll_to_share_section(id: window::Id) -> iced::Task<Message> {
    use iced::Rectangle;
    use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
    use iced::widget::{Id, operation};
    struct SectionOffset {
        scroll: Id,
        section: Id,
        top: Option<f32>,
        y: Option<f32>,
    }
    impl Operation<f32> for SectionOffset {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<f32>)) {
            operate(self);
        }
        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if id == Some(&self.section) {
                self.y = Some(bounds.y);
            }
        }
        fn scrollable(
            &mut self,
            id: Option<&Id>,
            bounds: Rectangle,
            _: Rectangle,
            _: iced::Vector,
            _: &mut dyn Scrollable,
        ) {
            if id == Some(&self.scroll) {
                self.top = Some(bounds.y);
            }
        }
        fn finish(&self) -> Outcome<f32> {
            match (self.top, self.y) {
                (Some(top), Some(y)) => Outcome::Some((y - top - 10.).max(0.)),
                _ => Outcome::None,
            }
        }
    }
    iced_runtime::task::widget(SectionOffset {
        scroll: settings_scroll_id(id),
        section: share_section_id(id),
        top: None,
        y: None,
    })
    .then(move |y| {
        operation::scroll_to(
            settings_scroll_id(id),
            operation::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )
    })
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
pub(super) use prev::info::fit_path;

/// A pop-up button's 1-point edge on a Settings card: the hint colour
/// blended 80% over the card, at least 3:1 against it in light and dark.
/// (The pop-up's own fill matched the card, 1.00:1, so it did not show.)
pub(super) fn field_edge(theme: &iced::Theme) -> iced::Color {
    let scheme = ui::Scheme::of(theme);
    let (hint, card) = (scheme.hint, scheme.chrome);
    let mix = |a: f32, b: f32| a * 0.8 + b * 0.2;
    iced::Color::from_rgb(
        mix(hint.r, card.r),
        mix(hint.g, card.g),
        mix(hint.b, card.b),
    )
}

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

#[cfg(test)]
mod premium_c_tests {
    use super::*;

    #[test]
    fn storage_paths_shorten_in_the_middle_never_at_the_end() {
        let path = "~/Library/Application Support/prev-dev/signatures";
        let by = |most: usize| move |s: &str| s.chars().count() <= most;
        assert_eq!(fit_path(path, by(80)), path);
        assert_eq!(fit_path(path, by(42)), "~/Library/…/prev-dev/signatures");
        assert_eq!(fit_path(path, by(30)), "~/Library/…/signatures");
        assert_eq!(fit_path(path, by(15)), "~/…/signatures");
        let tiny = fit_path(path, by(10));
        assert!(tiny.contains('…') && tiny.chars().count() <= 10, "{tiny:?}");
        for most in 4..60 {
            let shown = fit_path(path, by(most));
            // The end of the path is always there: never cut mid-letter.
            assert!(shown == path || shown.contains('…'), "{most}: {shown:?}");
            assert!(!shown.ends_with('…'), "{most}: {shown:?}");
        }
    }

    fn contrast(a: iced::Color, b: iced::Color) -> f32 {
        let l = |c: iced::Color| {
            let f = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (x, y) = (l(a) + 0.05, l(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn settings_popups_and_dark_segments_have_a_visible_edge() {
        use prev::ui::scheme::{COVE_SEED, DEFAULT_SEED, theme};
        for (cove, seed) in [(true, COVE_SEED), (false, DEFAULT_SEED)] {
            for dark in [false, true] {
                let t = theme("Check".into(), seed, dark, cove);
                let scheme = ui::Scheme::of(&t);
                let edge = contrast(field_edge(&t), scheme.chrome);
                assert!(edge >= 3.0, "pop-up edge cove={cove} dark={dark}: {edge:.2}");
                if dark {
                    let well = scheme.surface_container_highest;
                    let chosen = prev::ui::reading::chosen_segment_edge(&t);
                    let segment = contrast(chosen, well);
                    assert!(segment >= 3.0, "segment edge cove={cove}: {segment:.2}");
                }
            }
        }
    }
}

/// The Cove paper tone choice in dark mode, where it does not show: the
/// two choices dimmed, still changeable so the tone can be set ahead of
/// time, with a note saying where it is used.
fn light_only_tones<'a>(tone: prev_store::settings::CoveTone) -> Element<'a, Message> {
    use iced::widget::button;
    use prev_store::settings::CoveTone;
    // Same shape as the light-mode connected pair (40 points tall, 16-point
    // sides, 20-point outer and 8-point inner corners, fully round when
    // chosen), in quieter colours.
    let choice = |label: &'static str, value: CoveTone, first: bool| {
        let chosen = tone == value;
        let (outer, inner) = (20., if chosen { 20. } else { 8. });
        let radius = if first {
            iced::border::Radius::default()
                .top_left(outer)
                .bottom_left(outer)
                .top_right(inner)
                .bottom_right(inner)
        } else {
            iced::border::Radius::default()
                .top_left(inner)
                .bottom_left(inner)
                .top_right(outer)
                .bottom_right(outer)
        };
        button(
            container(ui::styled(label, Type::LabelLarge))
                .center_y(40)
                .padding([0, 16]),
        )
        .height(40)
        .padding(0)
        .on_press(Message::CoveToneSelected(value))
        .style(move |theme, status| {
            let scheme = ui::Scheme::of(theme);
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            // Only the fill and edge are dimmed. The label keeps the
            // secondary text colour at full strength, so it stays at least
            // 4.5:1 on every fill below, chosen or not.
            let (fill, edge) = if chosen {
                (scheme.primary.scale_alpha(0.2), scheme.primary.scale_alpha(0.5))
            } else if hovered {
                (scheme.hover, iced::Color::TRANSPARENT)
            } else {
                (scheme.secondary_container.scale_alpha(0.45), iced::Color::TRANSPARENT)
            };
            button::Style {
                background: Some(fill.into()),
                text_color: scheme.on_surface_variant,
                border: iced::Border {
                    radius,
                    width: if chosen { 1. } else { 0. },
                    color: edge,
                },
                ..Default::default()
            }
        })
    };
    column![
        row![
            choice("Warm Cream", CoveTone::WarmCream, true),
            choice("Soft Stone", CoveTone::SoftStone, false),
        ]
        .spacing(2),
        ui::aligned(
            ui::styled(prev::fl!("settings-tone-light-only"), Type::BodySmall)
                .style(style::on_surface_variant)
        ),
    ]
    .spacing(6)
    .into()
}
