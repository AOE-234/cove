//! Cove's own notice on a tab, clear of the Folder Bar and its open drawer.
use super::*;

impl Tab {
    pub(in crate::app) fn notice_card(&self) -> Element<'_, Message> {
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
