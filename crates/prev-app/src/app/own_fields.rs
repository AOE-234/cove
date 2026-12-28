use super::state::on_reader;
use super::*;

impl Tab {
    /// ⌘Z in Find, the Inspector, the assistant's question or another field
    /// of Cove's own is about its words, never about the document behind it.
    pub(super) fn typing_in_own_field(&self) -> bool {
        self.assistant.as_ref().is_some_and(|panel| panel.typing())
            || matches!(&self.content, Content::Document(document)
                if on_reader!(document, r => r.typing_in_own_field()).unwrap_or(false))
    }
}

impl Prev {
    pub(super) fn field_takes(&self, id: DocId, action: Action) -> bool {
        matches!(action, Action::Undo | Action::Redo)
            && self.tab(id).is_some_and(Tab::typing_in_own_field)
    }
}
