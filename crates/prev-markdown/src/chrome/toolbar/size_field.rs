use super::*;

impl MarkdownWindow {
    /// The draft stays when the note is clicked, so the field also tells
    /// whether it still has the keyboard.
    pub(super) fn size_field<'a>(
        &'a self,
        draft: &'a str,
        size: f32,
        font: iced::Font,
    ) -> Element<'a, Message> {
        let field = text_input("", draft)
            .id(self.chrome.font_id.clone())
            .width(22)
            .align_x(Center)
            .size(size)
            .font(font)
            .padding(0)
            .on_input(Message::TextSizeInput)
            .on_submit(Message::TextSizeCommit)
            .style(|t, status| text_input::Style {
                selection: bar::selection_fill(t),
                ..bar::search_input_style(t, status)
            });
        ui::text_field::note_typing(field, &self.typing_in_panel)
    }
}
