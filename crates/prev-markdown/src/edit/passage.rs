//! The part of the text that is open on the page to write in. Every letter
//! goes on into the whole text, so Save, Undo and the questions about unsaved
//! changes know only that one.
use std::ops::Range;
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::text_editor::{Action, Content, Cursor};

use super::changes::place;
use super::{Buffer, EditState, ended_alike};
use crate::format;

pub(crate) struct Passage {
    buffer: Buffer,
    /// Where it stands in the whole text.
    pub(crate) range: Range<usize>,
    /// Where it stood in the text the page still shows.
    pub(crate) was: Range<usize>,
    /// The blocks of the page it takes the place of.
    pub(crate) blocks: Range<usize>,
    /// Its editor, and what holds that on the page.
    pub(crate) id: Id,
    pub(crate) frame: Id,
    /// Whether its cursor is where someone put it.
    pub(crate) placed: bool,
    /// How far down the page it was last laid out.
    pub(crate) top: f32,
}

impl Passage {
    pub(crate) fn editor(&self) -> &Content {
        &self.buffer.editor
    }

    /// Where `at` of the text the page still shows is in `text`, the whole of
    /// what is written.
    pub(crate) fn now(&self, text: &str, at: usize) -> usize {
        if at >= self.was.end {
            return at - self.was.end + self.range.end;
        }
        text.floor_char_boundary(at.min(self.range.end))
    }

    pub(super) fn selected(&self) -> Range<usize> {
        let selected = self.buffer.selected();
        self.range.start + selected.start..self.range.start + selected.end
    }

    /// The same cursor in the whole text, `text`.
    fn cursor_in(&self, text: &str) -> Cursor {
        let cursor = self.buffer.editor.cursor();
        let outside = |at| {
            place(
                text,
                self.range.start + format::offset(&self.buffer.text, at),
            )
        };
        Cursor {
            position: outside(cursor.position),
            selection: cursor.selection.map(outside),
        }
    }

    /// Takes the cursor of the whole text, `text`, as far as it is in here.
    fn cursor_from(&self, text: &str, cursor: Cursor) -> Cursor {
        let inside = |at| {
            let at = format::offset(text, at).clamp(self.range.start, self.range.end);
            place(&text[self.range.clone()], at - self.range.start)
        };
        Cursor {
            position: inside(cursor.position),
            selection: cursor.selection.map(inside),
        }
    }
}

impl EditState {
    /// The editor that is typed in.
    pub(super) fn typed_in(&self) -> Option<&Buffer> {
        let passage = self.passage.as_ref().map(|passage| &passage.buffer);
        passage.or(self.content.as_ref())
    }

    /// Whether there is an open passage with a cursor to write at.
    pub(crate) fn places(&self) -> bool {
        self.passage.as_ref().is_some_and(|passage| passage.placed)
    }

    /// Opens `range` of the text, which the page shows as `blocks`, with the
    /// cursor at `caret`, or with none yet.
    pub(crate) fn open_passage(
        &mut self,
        range: Range<usize>,
        blocks: Range<usize>,
        caret: Option<usize>,
    ) {
        let placed = caret.is_some();
        let caret = caret.unwrap_or(range.start);
        let text = Arc::clone(self.text());
        let words = Arc::new(text[range.clone()].to_owned());
        let mut buffer = Buffer::holding(&words);
        // An editor that cannot hold these words as they are never gets them.
        if buffer.text != words {
            return;
        }
        buffer.point(Cursor {
            position: place(&words, caret.clamp(range.start, range.end) - range.start),
            selection: None,
        });
        self.typing = None;
        let passage = Passage {
            buffer,
            was: range.clone(),
            range,
            blocks,
            id: Id::unique(),
            frame: Id::unique(),
            placed,
            top: 0.,
        };
        self.buffer().point(passage.cursor_in(&text));
        self.passage = Some(passage);
    }

    /// Types in the open passage. Returns whether the text changed.
    pub(crate) fn perform_in_passage(&mut self, action: Action) -> bool {
        let Some(mut passage) = self.passage.take() else {
            return false;
        };
        passage.placed |= !matches!(action, Action::Scroll { .. });
        let edit = action.is_edit();
        let begins = self.begins_step(&action);
        let text = Arc::clone(self.text());
        let whole = self.buffer();
        whole.point(passage.cursor_in(&text));
        let before = whole.snapshot("typing");
        let action = ended_alike(&whole.editor, action);
        passage.buffer.editor.perform(action);
        let words = if edit {
            passage.buffer.editor.text()
        } else {
            String::new()
        };
        let changed = edit && words != *passage.buffer.text;
        if changed {
            let (head, tail) = (&text[..passage.range.start], &text[passage.range.end..]);
            let new = Arc::new([head, &words, tail].concat());
            passage.range.end = head.len() + words.len();
            passage.buffer.text = Arc::new(words);
            whole.put(&new, passage.cursor_in(&new));
            if begins {
                self.remember(before);
            }
            self.changed();
        } else {
            whole.point(passage.cursor_in(&text));
        }
        self.passage = Some(passage);
        changed
    }

    /// The whole text was `old` before a step changed it. A passage around all
    /// that changed takes it over, and any other is closed.
    pub(super) fn passage_after(&mut self, old: &str) {
        let Some(mut passage) = self.passage.take() else {
            return;
        };
        let new = Arc::clone(self.text());
        let (head, tail) = (&old[..passage.range.start], &old[passage.range.end..]);
        let kept = new.len() >= head.len() + tail.len();
        if !kept || !new.starts_with(head) || !new.ends_with(tail) {
            return;
        }
        passage.range.end = new.len() - tail.len();
        let words = Arc::new(new[passage.range.clone()].to_owned());
        let cursor = passage.cursor_from(&new, self.buffer().editor.cursor());
        passage.buffer.put(&words, cursor);
        if passage.buffer.text == words {
            self.passage = Some(passage);
        }
    }
}
