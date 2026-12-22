//! The keys that step through a folder. An open Assistant that is not being
//! typed in leaves them alone.
use super::*;

impl Document {
    fn blocks_folder_keys(&self) -> bool {
        self.pdf.as_deref().map_or_else(
            || self.blocks_shortcut_input(),
            PdfWindow::blocks_folder_keys,
        )
    }
}

impl Prev {
    pub(in crate::app) fn folder_key(
        &mut self,
        id: window::Id,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<Task<Message>> {
        use keyboard::key::Named;
        let window = self.windows.get(&id)?;
        let tab = window.active_tab();
        let Content::Document(d) = &tab.content else {
            return None;
        };
        let folder = d.folder()?;
        let blocked = self.keyboard_layer(id, window) != KeyboardLayer::Held
            && self.document_blocks(id, Document::blocks_folder_keys);
        if folder.files.len() < 2 || blocked {
            return None;
        }
        let step = match shortcuts::lookup(key, modifiers) {
            Some(shortcuts::Action::NextFile) => Some(true),
            Some(shortcuts::Action::PreviousFile) => Some(false),
            _ => None,
        };
        let action = match key {
            Key::Named(Named::Escape) if folder.context => Pick::Context(false),
            Key::Named(Named::Escape) if folder.panel => Pick::Panel,
            Key::Named(direction @ (Named::ArrowLeft | Named::ArrowRight))
                if folder.panel && modifiers.is_empty() =>
            {
                Pick::Step(*direction == Named::ArrowRight)
            }
            _ => Pick::Step(step?),
        };
        Some(self.folder_action(tab.id, action))
    }
}
