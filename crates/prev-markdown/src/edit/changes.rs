//! Whole steps in the editor: Undo, Redo, a format, a ticked box and a version
//! put back. Each replaces only the words that differ, so the page of source
//! stays where it was scrolled, and no line ending is ever cut in two.
use std::ops::Range;
use std::sync::Arc;

use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};

use super::{Buffer, EditState};
use crate::format;

/// The words and cursor before a step, and the step taken from there.
pub(crate) struct Snapshot {
    text: Arc<String>,
    cursor: Cursor,
    step: &'static str,
}

impl Buffer {
    pub(super) fn snapshot(&self, step: &'static str) -> Snapshot {
        Snapshot {
            text: Arc::clone(&self.text),
            cursor: self.editor.cursor(),
            step,
        }
    }

    pub(super) fn put(&mut self, text: &Arc<String>, cursor: Cursor) {
        if self.text != *text {
            let (old, new) = differing(&self.text, text);
            let from = place(&self.text, old.start);
            self.point(Cursor {
                position: place(&self.text, old.end),
                selection: (!old.is_empty()).then_some(from),
            });
            self.editor.perform(Action::Edit(if new.is_empty() {
                Edit::Delete
            } else {
                Edit::Paste(Arc::new(text[new].to_owned()))
            }));
            if self.editor.text() == **text {
                self.text = Arc::clone(text);
            } else {
                *self = Self::holding(text);
            }
        }
        self.point(cursor);
    }

    pub(super) fn point(&mut self, cursor: Cursor) {
        if self.editor.cursor().selection.is_some() {
            self.editor.perform(Action::Move(Motion::Left));
        }
        self.editor.move_to(cursor);
    }
}

pub(super) fn place(text: &str, offset: usize) -> Position {
    let (line, column) = format::position(text, offset);
    Position { line, column }
}

fn differing(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let same = |(a, b): &(char, char)| a == b;
    let length = |(c, _): (char, char)| c.len_utf8();
    let mut head: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(length)
        .sum();
    if old[..head].ends_with('\r') {
        head -= 1;
    }
    let (left, right) = (&old[head..], &new[head..]);
    let ends = left.chars().rev().zip(right.chars().rev());
    let mut tail: usize = ends.take_while(same).map(length).sum();
    if left[left.len() - tail..].starts_with('\n') {
        tail -= 1;
    }
    (head..old.len() - tail, head..new.len() - tail)
}

impl EditState {
    pub(super) fn remember(&mut self, before: Snapshot) {
        self.undo_stack.push(before);
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
    }

    pub(super) fn changed(&mut self) {
        self.redo_stack.clear();
        self.last_save_failed = false;
        self.discarded_for_close = false;
    }

    pub(crate) fn point(&mut self, at: Position) {
        self.typing = None;
        self.buffer().point(Cursor {
            position: at,
            selection: None,
        });
    }

    /// The line at the top of the editor and how much of it is above the top.
    pub(crate) fn top(&self) -> Option<(usize, f32)> {
        Some(self.content.as_ref()?.editor.top())
    }

    /// Shows the row at `at` so far below the editor's top. The cursor comes
    /// along unless it shows there too.
    pub(crate) fn show_row(&mut self, at: Position, below: f32) {
        self.editor_mut().show(at, below);
        let line = self.editor_mut().cursor().position.line;
        if self.editor_mut().line_top(line).is_none() {
            self.point(at);
            self.editor_mut().show(at, below);
        }
    }

    /// The step Undo or Redo would take, for its name in the menu.
    pub(crate) fn next_step(&self, redo: bool) -> Option<&'static str> {
        let steps = if redo {
            &self.redo_stack
        } else {
            &self.undo_stack
        };
        steps.last().map(|snapshot| snapshot.step)
    }

    pub(crate) fn replay(&mut self, redo: bool) {
        self.typing = None;
        let (from, to) = if redo {
            (&mut self.redo_stack, &mut self.undo_stack)
        } else {
            (&mut self.undo_stack, &mut self.redo_stack)
        };
        let Some(before) = from.pop() else {
            return;
        };
        let buffer = self
            .content
            .get_or_insert_with(|| Buffer::holding(&self.saved_text));
        let after = buffer.snapshot(before.step);
        let old = Arc::clone(&buffer.text);
        to.push(after);
        buffer.put(&before.text, before.cursor);
        self.passage_after(&old);
    }

    /// Makes the whole document `text`, with `selection` selected in it, in one
    /// step that Undo takes back.
    pub(crate) fn rewrite(&mut self, text: String, selection: Range<usize>, step: &'static str) {
        self.typing = None;
        let at = |offset| place(&text, text.floor_char_boundary(offset));
        let cursor = Cursor {
            position: at(selection.end),
            selection: (!selection.is_empty()).then(|| at(selection.start)),
        };
        let buffer = self.buffer();
        let before = buffer.snapshot(step);
        let old = Arc::clone(&buffer.text);
        let changed = *old != text;
        buffer.put(&Arc::new(text), cursor);
        self.passage_after(&old);
        if changed {
            self.remember(before);
            self.changed();
        }
    }

    /// The selected part of the source, or where the caret is.
    pub(crate) fn selected(&self) -> Range<usize> {
        match (&self.passage, &self.content) {
            (Some(passage), _) => passage.selected(),
            (None, Some(buffer)) => buffer.selected(),
            (None, None) => 0..0,
        }
    }
}

impl Buffer {
    /// The editor names only the place a double or triple click landed, so the
    /// words it reports as selected are found around it.
    pub(super) fn selected(&self) -> Range<usize> {
        let text = self.text.as_str();
        let cursor = self.editor.cursor();
        let caret = format::offset(text, cursor.position);
        let Some(anchor) = cursor.selection.map(|at| format::offset(text, at)) else {
            return caret..caret;
        };
        let (low, high) = (caret.min(anchor), caret.max(anchor));
        let Some(words) = self.editor.selection() else {
            return caret..caret;
        };
        // Copied line breaks take one byte, but each can span two in the file.
        let max_span = words.len() + words.bytes().filter(|&b| b == b'\n').count();
        let earliest = high
            .saturating_sub(max_span)
            .max(format::line_start(text, low));
        (earliest..=low)
            .rev()
            .filter(|&start| text.is_char_boundary(start))
            .find_map(|start| {
                let end = format::reading(text, start, &words)?;
                (end >= high).then_some(start..end)
            })
            .unwrap_or(low..high)
    }
}
