//! What keys do to the text of a field.
use crate::text_input::cursor::Cursor;
use crate::text_input::value::Value;

pub struct Editor<'a> {
    pub value: &'a mut Value,
    pub cursor: &'a mut Cursor,
}

/// Where a key goes from the cursor, in the order the text is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Back,
    Forward,
    WordBack,
    WordForward,
    Start,
    End,
}

impl Editor<'_> {
    /// Puts `text` in place of what is selected, or where the cursor is.
    pub fn insert(&mut self, text: &str) {
        let head = self.cursor.head(self.value);
        let range = self.cursor.selection(self.value).unwrap_or(head..head);

        *self.cursor = Cursor::at(self.value.replace(range, text));
    }

    /// Deletes what is selected, or what `motion` goes over.
    pub fn delete(&mut self, motion: Motion) {
        if self.cursor.selection(self.value).is_none() {
            self.go(motion, true);
        }

        self.insert("");
    }

    pub fn go(&mut self, motion: Motion, select: bool) {
        let head = self.cursor.head(self.value);
        let selection = self.cursor.selection(self.value).filter(|_| !select);

        // Without selecting on, a selection is left at the side that the
        // motion goes to.
        let to = match (motion, selection) {
            (Motion::Start, _) => 0,
            (Motion::End, _) => self.value.len(),
            (Motion::Back, Some(selection)) => selection.start,
            (Motion::Back, None) => head.saturating_sub(1),
            (Motion::Forward, Some(selection)) => selection.end,
            (Motion::Forward, None) => (head + 1).min(self.value.len()),
            (Motion::WordBack, selection) => self
                .value
                .word_before(selection.map_or(head, |range| range.start)),
            (Motion::WordForward, selection) => self
                .value
                .word_after(selection.map_or(head, |range| range.end)),
        };

        *self.cursor = if select {
            Cursor::select(self.cursor.anchor(self.value), to)
        } else {
            Cursor::at(to)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with `|` at the cursor, or `[` and `|` around a selection.
    fn after(text: &str, edit: impl FnOnce(&mut Editor<'_>)) -> String {
        let place = |mark| {
            let before = text.split(mark).next().unwrap();
            Value::new(before.replace(['[', '|'], "")).len()
        };
        let head = place('|');
        let anchor = if text.contains('[') { place('[') } else { head };

        let mut value = Value::new(text.replace(['[', '|'], ""));
        let mut cursor = Cursor::select(anchor, head);
        edit(&mut Editor {
            value: &mut value,
            cursor: &mut cursor,
        });

        let (anchor, head) = (cursor.anchor(&value), cursor.head(&value));
        let mut shown = String::new();
        for place in 0..=value.len() {
            if place == anchor && anchor != head {
                shown.push('[');
            }
            if place == head {
                shown.push('|');
            }
            if place < value.len() {
                shown.push_str(value.select(place..place + 1));
            }
        }
        shown
    }

    #[test]
    fn what_is_typed_goes_where_the_cursor_is() {
        let typed = |text, typed: &str| after(text, |e| e.insert(typed));

        assert_eq!(typed("ab|cd", "x"), "abx|cd");
        assert_eq!(typed("a[bc|d", "x"), "ax|d");
        assert_eq!(typed("a|bc[d", "x"), "ax|d");
        // An accent that does not go with the letter after it.
        assert_eq!(typed("|", "\u{b4}x"), "\u{b4}x|");
        // One that joins the letter before the cursor.
        assert_eq!(typed("e|x", "\u{301}"), "e\u{301}|x");
        // One that joins the letters on both sides into one.
        assert_eq!(
            typed("\u{1f469}|\u{1f467}!", "\u{200d}"),
            "\u{1f469}\u{200d}\u{1f467}|!"
        );
    }

    #[test]
    fn keys_go_by_characters_and_words() {
        let go = |text, motion, select| {
            after(text, |editor| editor.go(motion, select))
        };

        assert_eq!(go("e\u{301}|x", Motion::Back, false), "|e\u{301}x");
        assert_eq!(go("|", Motion::Back, false), "|");
        assert_eq!(go("a|", Motion::Forward, true), "a|");
        assert_eq!(go("a[bc|d", Motion::Back, false), "a|bcd");
        assert_eq!(go("a[bc|d", Motion::Forward, false), "abc|d");
        assert_eq!(go("a[bc|d", Motion::Forward, true), "a[bcd|");
        assert_eq!(go("one two|", Motion::WordBack, false), "one |two");
        assert_eq!(go("one | two", Motion::WordForward, false), "one  two|");
        assert_eq!(go("one [two| 3", Motion::WordBack, false), "|one two 3");
        assert_eq!(go("one |two", Motion::Start, true), "|one [two");
        assert_eq!(go("one |two", Motion::End, false), "one two|");
    }

    #[test]
    fn deleting_takes_the_selection_or_what_the_key_goes_over() {
        let delete = |text, motion| after(text, |e| e.delete(motion));

        assert_eq!(delete("ae\u{301}|x", Motion::Back), "a|x");
        assert_eq!(delete("|ab", Motion::Back), "|ab");
        assert_eq!(delete("a|bc", Motion::Forward), "a|c");
        assert_eq!(delete("ab|", Motion::Forward), "ab|");
        assert_eq!(delete("a[bc|d", Motion::WordBack), "a|d");
        assert_eq!(delete("one two|", Motion::WordBack), "one |");
        assert_eq!(delete("|one two", Motion::WordForward), "| two");
    }

    #[test]
    fn a_press_finds_the_word_it_is_on() {
        let word = |text: &str, place| {
            let value = Value::new(text.to_owned());
            value.select(value.word_at(place)).to_owned()
        };

        // At either end of a word too.
        for place in 0..=5 {
            assert_eq!(word("hello world.", place), "hello");
        }
        for place in 6..=11 {
            assert_eq!(word("hello world.", place), "world");
        }
        assert_eq!(word("hello world.", 12), ".");
        assert_eq!(word("a   b", 2), "   ");
        assert_eq!(word("", 0), "");
    }
}
