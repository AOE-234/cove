use super::*;

impl ImageWindow {
    /// Whether the keyboard is in a field of the window's own, not the picture.
    pub fn typing_in_own_field(&self) -> bool {
        self.chrome.search.focused
            || self.chrome.name.is_some()
            || self.export_dialog_open()
            || (self.panel.is_some() && self.typing_in_panel.get())
    }

    /// Adjust Color, Adjust Size or the inspector, beside the picture.
    pub(super) fn panel_view(&self, panel: Panel) -> Element<'_, Message> {
        let (title, content) = match panel {
            Panel::AdjustColor => (crate::fl!("image-adjust-color"), self.color_panel()),
            Panel::AdjustSize => (crate::fl!("image-adjust-size"), self.size_panel()),
            Panel::Inspector => (crate::fl!("image-inspector"), self.inspector_panel()),
        };
        let sheet = reader::sheet(
            title,
            content,
            self.panel_width.value,
            Message::TogglePanel(panel),
            Message::PanelResized,
        );
        ui::text_field::note_typing(sheet, &self.typing_in_panel)
    }

    pub(super) fn on_toggle_panel(&mut self, panel: Panel) -> Task<Message> {
        let edits = matches!(panel, Panel::AdjustSize | Panel::AdjustColor);
        if edits && self.panel != Some(panel) && !self.editable() {
            return Task::none();
        }
        self.panel = if self.panel == Some(panel) {
            None
        } else {
            Some(panel)
        };
        match self.panel {
            Some(Panel::AdjustColor) => {
                self.color = self
                    .shown()
                    .and_then(|shown| shown.editor.as_ref())
                    .map_or_else(ColorAdjust::default, |editor| editor.stack.current_color());
                Task::none()
            }
            Some(Panel::AdjustSize) => {
                self.refresh_size_input();
                Task::none()
            }
            Some(Panel::Inspector) => self.refresh_inspector(),
            None => Task::none(),
        }
    }

    pub(super) fn refresh_size_input(&mut self) {
        if self.panel == Some(Panel::AdjustSize) {
            let (width, height) = self.items[self.current].size.unwrap_or_default();
            self.size_input = (width.to_string(), height.to_string());
        }
    }
}
