use super::{column, *};

impl Prev {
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

    pub(super) fn reading_settings(&self) -> iced::widget::Column<'_, Message> {
        use prev::ui::reading::controls::{self, Control, LINK_HEADING, MODES, SPEEDS};
        use prev_store::settings::WidthMargins;

        let option = |control: Control| {
            let selected = match control {
                Control::Speed(speed) => speed == self.settings.scroll_speed,
                Control::Link(mode) => mode == self.settings.linked_scroll_mode,
                _ => false,
            };
            choice(control.label(), selected, Message::ReadingDefault(control)).help(control.help())
        };
        let margin = |label: String, value| {
            choice(
                label,
                self.settings.width_margins == value,
                Message::WidthMargins(value),
            )
            .help(controls::margin_help(value))
        };
        let mut content = column![
            component::section("Default Scroll Speed"),
            choice_row(SPEEDS.map(option)),
            component::section(LINK_HEADING),
            choice_row(MODES.map(option)),
            component::section("PDF Page Margins"),
            choice_row([
                margin(prev::fl!("settings-width-edge"), WidthMargins::Edge),
                margin(prev::fl!("settings-width-small"), WidthMargins::Small),
                margin(prev::fl!("settings-width-wide"), WidthMargins::Wide),
                margin(
                    prev::fl!("settings-width-extra-wide"),
                    WidthMargins::ExtraWide
                ),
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
    pub(super) fn general_settings(&self, _id: window::Id) -> iced::widget::Column<'_, Message> {
        use prev_store::settings::EdgeSplitDelay;
        let delay = |label: &str, value| {
            choice(
                label,
                self.settings.edge_split_delay == value,
                Message::EdgeSplitDelay(value),
            )
        };
        let open_in = |label: String, tabs| {
            choice(
                label,
                self.settings.open_in_tabs == tabs,
                Message::OpenInTabs(tabs),
            )
        };
        let content = column![
            component::section("Updates"),
            self.update_settings(),
            component::section(prev::fl!("settings-open-files-in")),
            choice_row([
                open_in(prev::fl!("settings-open-files-tabs"), true),
                open_in(prev::fl!("settings-open-files-windows"), false),
            ]),
            self.session_settings(),
            component::section("Edge-Drag Split"),
            choice_row([
                delay("Brief hold", EdgeSplitDelay::BriefHold),
                delay("Instant", EdgeSplitDelay::Instant),
                delay("Off", EdgeSplitDelay::Off),
            ]),
            ui::styled("Drag a file, tab or window to an edge to split the view. Choose Off to open Split View from the menu, toolbar or shortcut instead.", Type::BodySmall)
                .style(style::on_surface_variant),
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
        content.push(self.share_settings(_id))
    }
}

impl Prev {
    #[cfg(not(feature = "public-updates"))]
    fn update_settings(&self) -> Element<'_, Message> {
        ui::styled("Local build", Type::BodyMedium)
            .style(style::on_surface_variant)
            .into()
    }

    #[cfg(feature = "public-updates")]
    fn update_settings(&self) -> Element<'_, Message> {
        use crate::app::updates::Event;
        let u = &self.updates;
        let action = ui::button(Kind::Text, u.button())
            .on_press_maybe((u.enabled && !u.busy()).then_some(Message::Updates(Event::Act)));
        column![
            switch_row(
                "Automatically check for updates".into(),
                u.status(),
                u.enabled,
                |on| Message::Updates(Event::Enable(on))
            ),
            action,
        ]
        .spacing(4)
        .into()
    }
}
