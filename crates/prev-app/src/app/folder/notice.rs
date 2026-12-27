//! Cove's own notice on a tab, clear of the Folder Bar and its open drawer.
use super::*;
use crate::app::state::on_reader;

impl Document {
    fn reading(&self) -> Option<ui::reading::controls::Reading> {
        on_reader!(self, r => r.reading)
    }

    pub(in crate::app) fn zoom_notice(&self) -> Option<&'static str> {
        self.reading()?
            .zoom_notice
            .then(|| ReadingControl::ZoomBlocked.label())
    }
}

impl Window {
    pub(in crate::app) fn notice(&self) -> Element<'_, Message> {
        let tab = self.active_tab();
        let peer = self.pair().and_then(|p| p.other(tab.id));
        let locked = std::iter::once(tab)
            .chain(self.tabs.iter().find(|t| Some(t.id) == peer))
            .find_map(|t| match &t.content {
                Content::Document(d) => Some((t.id, d, d.zoom_notice()?)),
                Content::Start(_) => None,
            });
        let Some((id, d, label)) = locked else {
            return tab.notice_card();
        };
        let control = ReadingControl::UnlockZoom;
        let unlock = if d.pdf.is_some() {
            Message::Pdf(id, pdf_window::Message::Reading(control))
        } else if d.images.is_some() {
            Message::Image(id, image_window::Message::Reading(control))
        } else {
            Message::Markdown(id, markdown::Message::Reading(control))
        };
        let text = match d.reading().and_then(|r| Some(r.pane.name(r.comparison?))) {
            Some(side) => format!("{side} pane · {label}"),
            None if on_reader!(d, r => r.split_view_active()) == Some(true) => {
                format!("{label} in both panes")
            }
            None => label.to_owned(),
        };
        let dismiss = Message::NoticeExpired(id, label.into());
        let card = container(
            row![
                ui::aligned(ui::styled(text, Type::BodyMedium)),
                button::button(ButtonKind::Tonal, control.label())
                    .size(button::Size::ExtraSmall)
                    .on_press(unlock),
                button::icon_button(Icon::Close)
                    .size(button::Size::ExtraSmall)
                    .on_press(dismiss),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding([6, 12])
        .style(style::snackbar);
        let mut pad = d.folder().map(|f| f.notice_room(false)).unwrap_or_default();
        pad.bottom = pad.bottom.max(16.);
        container(ui::bound::Bound::new(id, card))
            .align_bottom(Fill)
            .center_x(Fill)
            .padding(pad)
            .into()
    }
}

impl Tab {
    fn notice_card(&self) -> Element<'_, Message> {
        let folder = match &self.content {
            Content::Document(document) => document.folder(),
            Content::Start(_) => None,
        };
        let room = folder.map(|folder| folder.notice_room(false));
        let dismiss = Message::DismissNotice(self.id);
        component::snackbar(
            space().width(Fill).height(Fill),
            self.notice.as_deref(),
            dismiss,
            room.unwrap_or_default(),
        )
    }
}
