use super::{column, *};

impl Prev {
    /// Light or dark, colors, and how windows look and move.
    pub(super) fn appearance_settings(&self) -> iced::widget::Column<'_, Message> {
        let appearance = self.settings.appearance;
        let dark = self.theme.extended_palette().is_dark;
        let look = |glyph: Icon, label: String, value: Appearance| {
            choice(
                label,
                appearance == value,
                Message::AppearanceSelected(value),
            )
            .icon(glyph)
        };
        let colors = self.settings.color_choice();
        let color_choice = |label: String, value| {
            choice(label, colors == value, Message::ColorChoiceSelected(value))
        };
        let accent_note = match (colors, self.system_accent) {
            (ColorChoice::Cove, _) => prev::fl!("settings-colors-cove-note"),
            (ColorChoice::Custom, _) => prev::fl!("settings-accent-chosen-note"),
            (ColorChoice::System, Some(_)) => prev::fl!("settings-system-accent-note"),
            (ColorChoice::System, None) => prev::fl!("settings-system-accent-none"),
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
            choice_row(tones(tone))
        });
        let content = column![
            choice_row([
                look(
                    Icon::Settings,
                    prev::fl!("settings-appearance-system"),
                    Appearance::System
                ),
                look(
                    Icon::LightMode,
                    prev::fl!("settings-appearance-light"),
                    Appearance::Light
                ),
                look(
                    Icon::DarkMode,
                    prev::fl!("settings-appearance-dark"),
                    Appearance::Dark
                ),
            ]),
            component::section(prev::fl!("settings-colors")),
            choice_row([
                color_choice(prev::fl!("settings-colors-cove"), ColorChoice::Cove),
                color_choice(prev::fl!("settings-colors-system"), ColorChoice::System),
                color_choice(prev::fl!("settings-colors-custom"), ColorChoice::Custom),
            ]),
            column![ui::aligned(
                ui::styled(accent_note, Type::BodyMedium).style(style::on_surface_variant)
            ),]
            .extend(cove_tone_row)
            .extend(swatches.map(Element::from))
            .spacing(8),
            component::section(prev::fl!("settings-windows")),
        ]
        .spacing(12);
        let content = content.push(switch_row(
            prev::fl!("settings-animations"),
            animations_note,
            self.settings.animations,
            Message::AnimationsToggled,
        ));
        content.push(switch_row(
            prev::fl!("settings-recent-previews"),
            prev::fl!("settings-recent-previews-note"),
            self.settings.show_recent_previews,
            Message::RecentPreviewsToggled,
        ))
    }
}

fn tones(tone: prev_store::settings::CoveTone) -> [Choice<Message>; 2] {
    use prev_store::settings::CoveTone;
    [
        ("Warm Cream", CoveTone::WarmCream),
        ("Soft Stone", CoveTone::SoftStone),
    ]
    .map(|(label, value)| choice(label, tone == value, Message::CoveToneSelected(value)))
}

/// The Cove paper tone choice in dark mode, where it does not show: the
/// two choices dimmed, still changeable so the tone can be set ahead of
/// time, with a note saying where it is used.
fn light_only_tones<'a>(tone: prev_store::settings::CoveTone) -> Element<'a, Message> {
    column![
        slot(switch::quiet(tones(tone))),
        ui::aligned(
            ui::styled(prev::fl!("settings-tone-light-only"), Type::BodySmall)
                .style(style::on_surface_variant)
        ),
    ]
    .spacing(6)
    .into()
}
