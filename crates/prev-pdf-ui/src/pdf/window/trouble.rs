//! A file that cannot be shown, or waits for its password. Neither has a page
//! to type on, so the folder's step keys leave it.
use super::{column, *};

impl PdfWindow {
    pub fn blocks_folder_keys(&self) -> bool {
        self.is_typing_pdf_edit() || self.menu_or_sheet_open()
    }

    pub(super) fn fail(&mut self, error: String) {
        self.state = State::Failed(ui::reading::folder::Trouble::new(
            &self.path,
            crate::fl!("pdf-open-failed"),
            error,
        ));
    }

    pub(super) fn password_view<'a>(
        &'a self,
        name: String,
        password: &'a str,
        wrong: bool,
    ) -> Element<'a, Message> {
        let mut content = column![
            icon::icon(Icon::Lock, 48).style(style::on_surface_variant),
            ui::styled(
                crate::fl!("pdf-password-protected", name = name),
                Type::TitleLarge
            )
            .center(),
            container(component::text_field(
                crate::i18n::lasting(crate::fl!("pdf-password")),
                password,
                Backdrop::Surface,
                |input| input
                    .secure(true)
                    .on_input(Message::PasswordChanged)
                    .on_submit(Message::SubmitPassword),
            ))
            .width(320),
        ]
        .spacing(16)
        .align_x(Center);
        if wrong {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("pdf-password-wrong"), Type::BodyMedium)
                    .style(style::error_text),
            ));
        }
        content = content.push(
            ui::button(Kind::Filled, crate::fl!("pdf-unlock")).on_press(Message::SubmitPassword),
        );
        content = content.push(self.folder.ways_on(Kind::Outlined, Message::Side));
        container(content).center(Fill).padding(16).into()
    }
}
