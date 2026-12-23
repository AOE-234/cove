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
        if let Some(error) = &self.session.error {
            content = content.push(ui::aligned(
                ui::styled(error, Type::BodyMedium).style(style::error_text),
            ));
        }
        content.into()
    }

    pub(super) fn reading_settings(&self) -> iced::widget::Column<'_, Message> {
        use prev::pdf::PaperMode;
        use prev::ui::reading::controls::{self, Control, LINK_HEADING, MODES, SPEEDS};
        use prev_store::settings::{DefaultPaper, PdfLayout, WidthMargins};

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
        let paper = |mode, value| {
            choice(
                controls::paper_name(mode),
                self.settings.default_paper == value,
                Message::DefaultPaper(value),
            )
        };
        let layout = |label: String, value| {
            choice(
                label,
                self.settings.pdf_layout == value,
                Message::PdfLayoutDefault(value),
            )
        };
        let mut content = column![
            component::section("Scroll Speed"),
            choice_row(SPEEDS.map(option)),
            component::section(LINK_HEADING),
            choice_row(MODES.map(option)),
            ui::styled(
                "When Link Scrolling is on in Split View, choose whether the panes move the same distance or stay lined up page by page.",
                Type::BodySmall
            )
            .style(style::on_surface_variant),
            component::section(prev::fl!("settings-default-paper")),
            choice_row([
                paper(PaperMode::Original, DefaultPaper::Original),
                paper(PaperMode::Night, DefaultPaper::Night),
                paper(PaperMode::Hearth, DefaultPaper::Hearth),
            ]),
            ui::styled(prev::fl!("settings-default-paper-hint"), Type::BodySmall)
                .style(style::on_surface_variant),
            component::section(prev::fl!("settings-width-margins")),
            choice_row([
                margin(prev::fl!("settings-width-edge"), WidthMargins::Edge),
                margin(prev::fl!("settings-width-small"), WidthMargins::Small),
                margin(prev::fl!("settings-width-medium"), WidthMargins::Medium),
                margin(prev::fl!("settings-width-wide"), WidthMargins::Wide),
                margin(
                    prev::fl!("settings-width-extra-wide"),
                    WidthMargins::ExtraWide
                ),
            ]),
            ui::styled(prev::fl!("settings-width-hint"), Type::BodySmall)
                .style(style::on_surface_variant),
            switch_row(
                "Recognize text in scanned pages".into(),
                "Automatically make text in scanned PDFs selectable and searchable on this PC.".to_owned(),
                self.settings.live_text_ocr,
                Message::LiveTextOcrToggled,
            ),
            switch_row(
                "Show quick actions over selected text".into(),
                "Show a small Copy, Highlight and Note bar next to text you select.".into(),
                self.settings.selection_pill,
                Message::SelectionPillToggled,
            ),
            // Rarely needed: tucked behind More….
            ui::button(
                Kind::Text,
                if self.more_reading_options {
                    "Fewer Options"
                } else {
                    "More…"
                },
            )
            .on_press(Message::MoreReadingOptions(!self.more_reading_options)),
        ]
        .spacing(12);
        if self.more_reading_options {
            content = content.extend([
                component::section(prev::fl!("settings-pdf-layout")),
                choice_row([
                    layout(prev::fl!("reading-one-page"), PdfLayout::OnePage),
                    layout(prev::fl!("pdf-view-two-pages"), PdfLayout::TwoPages),
                ]),
                ui::styled(prev::fl!("settings-pdf-layout-hint"), Type::BodySmall)
                    .style(style::on_surface_variant)
                    .into(),
            ]);
        }
        content
    }

    /// Languages and the default app.
    pub(super) fn general_settings(&self, id: window::Id) -> iced::widget::Column<'_, Message> {
        use prev_store::settings::{EdgeSplitDelay, OpenSeveral};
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
        let several = |label: String, how| {
            choice(
                label,
                self.settings.open_several == how,
                Message::OpenSeveralDefault(how),
            )
        };
        let mut content = column![
            component::section(prev::fl!("settings-open-files-in")),
            choice_row([
                open_in(prev::fl!("settings-open-files-tabs"), true),
                open_in(prev::fl!("settings-open-files-windows"), false),
            ]),
            component::section(prev::fl!("settings-open-several-in")),
            choice_row([
                several(prev::fl!("app-start-open-in-tabs"), OpenSeveral::Tabs),
                several(prev::fl!("app-start-open-in-split"), OpenSeveral::SplitView),
                several(
                    prev::fl!("app-start-open-in-windows"),
                    OpenSeveral::SeparateWindows
                ),
            ]),
            ui::styled(prev::fl!("settings-open-several-hint"), Type::BodySmall)
                .style(style::on_surface_variant),
            self.session_settings(),
            component::section("Edge-Drag Split"),
            choice_row([
                delay("Brief Hold", EdgeSplitDelay::BriefHold),
                delay("Instant", EdgeSplitDelay::Instant),
                delay("Off", EdgeSplitDelay::Off),
            ]),
            ui::styled("Drag a file, tab or window to any edge to open Split View. Choose Off to open Split View from ⋯ → Split View instead.", Type::BodySmall)
                .style(style::on_surface_variant),
            component::section("Recycle Bin"),
            switch_row(
                "Ask before moving files to the Recycle Bin".to_owned(),
                "Cove asks first when you move a file to the Recycle Bin from Cove.".to_owned(),
                self.settings.ask_before_trash,
                Message::AskBeforeTrashToggled,
            ),
        ]
        .spacing(12);
        // A local build carries English alone, so a Language menu would
        // offer one choice twice.
        if prev::i18n::languages().len() > 1 {
            content = content.extend([
                component::section(prev::fl!("settings-language")),
                self.language_field(),
            ]);
        }
        content = content.extend([
            component::section(prev::fl!("settings-default-app")),
            self.default_app_view(),
        ]);
        content = content.push(self.share_settings(id));
        // Updates rarely need attention, so they sit last, above More….
        content = content.extend([component::section("Updates"), self.update_settings()]);
        // Rarely needed: tucked behind More….
        content = content.push(
            ui::button(
                Kind::Text,
                if self.more_general_options {
                    "Fewer Options"
                } else {
                    "More…"
                },
            )
            .on_press(Message::MoreGeneralOptions(!self.more_general_options)),
        );
        if self.more_general_options {
            content = content.extend([
                component::section(prev::fl!("settings-input-language")),
                self.input_language_field(),
                ui::aligned(
                    ui::styled(prev::fl!("settings-input-language-note"), Type::BodySmall)
                        .style(style::on_surface_variant),
                ),
            ]);
        }
        content
    }
}

impl Prev {
    #[cfg(not(feature = "public-updates"))]
    fn update_settings(&self) -> Element<'_, Message> {
        row![
            container(
                ui::styled(
                    "This test version does not update itself. New ones are at \
                     github.com/AOE-234/cove/releases.",
                    Type::BodyMedium
                )
                .style(style::on_surface_variant)
            )
            .width(Fill),
            whats_new::button(),
        ]
        .align_y(Center)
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
            row![action, space::horizontal(), whats_new::button()].align_y(Center),
        ]
        .spacing(4)
        .into()
    }
}
