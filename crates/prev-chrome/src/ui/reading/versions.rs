//! Revert To: one list of the versions Cove kept, for PDFs, photos and Markdown.
use super::frame;
use super::reading_scroll::{self, Kind};
use crate::ui::{self, Icon, Type, component, icon, style};
use iced::widget::{column, container, responsive, row, scrollable::Direction};
use iced::{Center, Element, Fill, Shrink};
use prev_store::versions::{Version, describe_age};

/// Each version's age and size, with its Revert button.
pub fn rows<'a, M: Clone + 'a>(versions: &[Version], ask: fn(Version) -> M) -> Element<'a, M> {
    if versions.is_empty() {
        return quiet(crate::fl!("image-no-versions"));
    }
    iced::widget::Column::with_children(versions.iter().map(|version| {
        row![
            icon::icon(Icon::History, 20).style(style::on_surface_variant),
            column![
                ui::styled(describe_age(version.saved_at), Type::BodyMedium),
                ui::styled(size(version.size), Type::BodySmall).style(style::on_surface_variant),
            ]
            .width(Fill),
            ui::button(ui::button::Kind::Text, crate::fl!("image-revert"))
                .on_press(ask(version.clone())),
        ]
        .spacing(12)
        .align_y(Center)
        .into()
    }))
    .spacing(12)
    .into()
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => crate::info::human_size(bytes),
        1_000..1_000_000 => crate::fl!(
            "image-size-kb",
            size = format!("{:.0}", bytes as f64 / 1000.0)
        ),
        _ => crate::fl!(
            "image-size-mb",
            size = format!("{:.1}", bytes as f64 / 1_000_000.0)
        ),
    }
}

fn quiet<'a, M: 'a>(words: String) -> Element<'a, M> {
    ui::styled(words, Type::BodyMedium)
        .style(style::on_surface_variant)
        .into()
}

/// What the sheet over the document shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sheet {
    /// Edits are still on their way into the file.
    Saving,
    Listing,
    Choosing(Vec<Version>),
    Reverting,
}

impl Sheet {
    pub fn versions(&self) -> Option<&[Version]> {
        match self {
            Self::Choosing(versions) => Some(versions),
            _ => None,
        }
    }
}

/// File ▸ Revert To's sheet over `base`.
pub fn sheet<'a, M: Clone + 'a>(
    base: Element<'a, M>,
    sheet: &'a Sheet,
    ask: fn(Version) -> M,
    cancel: M,
) -> Element<'a, M> {
    let over = responsive(move |room| {
        let list = match sheet {
            Sheet::Saving => quiet(crate::fl!("revert-saving")),
            Sheet::Listing => quiet(String::new()),
            Sheet::Choosing(versions) => rows(versions, ask),
            Sheet::Reverting => quiet(crate::fl!("revert-running")),
        };
        // With spacing, the bar takes room only when the list scrolls.
        let list = reading_scroll::scroll(list, Kind::Sidebar)
            .direction(Direction::Vertical(Kind::Sidebar.native().spacing(0)));
        // The title and Cancel stay in view in Cove's smallest window.
        let list = container(reading_scroll::on_dialog(
            list.height(Shrink),
            Kind::Sidebar,
            true,
        ))
        .max_height((room.height - 236.0).clamp(72.0, 280.0));
        let cancel = (*sheet != Sheet::Reverting).then(|| cancel.clone());
        component::dialog_with(
            frame::full_layer(),
            Some(Icon::History),
            crate::fl!("image-revert-to"),
            list.into(),
            vec![
                ui::button(ui::button::Kind::Text, crate::fl!("reading-cancel"))
                    .on_press_maybe(cancel)
                    .into(),
            ],
        )
    });
    iced::widget::stack![base, over].into()
}

/// Asks before going back to a version; `revert` is None while it cannot.
pub fn confirm<'a, M: Clone + 'a>(
    base: Element<'a, M>,
    cancel: M,
    revert: Option<M>,
) -> Element<'a, M> {
    component::dialog(
        base,
        Some(Icon::History),
        crate::fl!("reading-revert-version"),
        crate::fl!("reading-revert-confirm"),
        vec![
            ui::button(ui::button::Kind::Text, crate::fl!("reading-cancel"))
                .on_press(cancel)
                .into(),
            ui::button(ui::button::Kind::Filled, crate::fl!("reading-revert"))
                .on_press_maybe(revert)
                .into(),
        ],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_short_note_shows_its_real_size() {
        assert_eq!(super::size(280), "280 bytes");
        assert_eq!(super::size(1_600), "2 KB");
        assert_eq!(super::size(2_500_000), "2.5 MB");
    }
}
