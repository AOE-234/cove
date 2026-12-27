//! What changed in this version of Cove: `WHATS_NEW.md`, which the release
//! notes use too, shown from the program itself so it needs no internet.

use super::{column, *};

const WORDS: &str = include_str!("../../../../../WHATS_NEW.md");

pub(super) fn button() -> Element<'static, Message> {
    ui::button(Kind::Text, SettingsTab::WhatsNew.label())
        .on_press(Message::SettingsTab(SettingsTab::WhatsNew))
        .into()
}

pub(super) fn page() -> iced::widget::Column<'static, Message> {
    let title = row![
        container(ui::aligned(ui::styled(
            SettingsTab::WhatsNew.label(),
            Type::TitleLarge
        )))
        .width(Fill),
        ui::button(Kind::Text, prev::fl!("menu-back"))
            .on_press(Message::SettingsTab(SettingsTab::General)),
    ]
    .align_y(Center);
    WORDS
        .lines()
        .filter(|line| !line.is_empty())
        .fold(column![title].spacing(12), |page, line| {
            page.push(if let Some(version) = line.strip_prefix("## ") {
                component::section(version)
            } else if let Some(kind) = line.strip_prefix("### ") {
                ui::aligned(ui::styled(kind, Type::TitleSmall))
            } else {
                item(line)
            })
        })
}

/// `- **What it is.** What he can do.`
fn item(line: &'static str) -> Element<'static, Message> {
    let line = line.trim_start_matches("- **");
    let (name, rest) = line.split_once(".**").unwrap_or(("", line));
    column![
        ui::aligned(ui::styled(name, Type::BodyLarge)),
        ui::aligned(
            ui::styled(rest.trim_start(), Type::BodyMedium).style(style::on_surface_variant)
        ),
    ]
    .spacing(2)
    .into()
}
