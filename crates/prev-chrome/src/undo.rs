//! The active document supplies both commands. Windows never own a second history.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Label {
    Step(&'static str),
    Add(&'static str),
    Edit(&'static str),
    Delete(&'static str),
}

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub struct UndoState {
    pub undo: Option<Label>,
    pub redo: Option<Label>,
}

impl UndoState {
    pub fn title(self, redo: bool) -> String {
        let (verb, label) = if redo {
            ("redo", self.redo)
        } else {
            ("undo", self.undo)
        };
        let key = match label {
            Some(Label::Step(step)) => format!("{verb}-{step}"),
            Some(Label::Add(mark)) => format!("{verb}-add-{mark}"),
            Some(Label::Edit(mark)) => format!("{verb}-edit-{mark}"),
            Some(Label::Delete(mark)) => format!("{verb}-delete-{mark}"),
            None => format!("menu-{verb}"),
        };
        crate::i18n::LOADER.get(&key)
    }

    pub fn available(self, redo: bool) -> bool {
        if redo {
            self.redo.is_some()
        } else {
            self.undo.is_some()
        }
    }
}
