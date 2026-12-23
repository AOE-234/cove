use std::ops::Range;

use crate::text_input::value::Value;

/// Where typing goes in a field, and what is selected: all between the two
/// places. Either may lie past the end of the text, which can change at any
/// time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    anchor: usize,
    head: usize,
}

impl Cursor {
    pub fn at(place: usize) -> Self {
        Self::select(place, place)
    }

    /// Selects from `anchor`, which stays, to `head`, which moves.
    pub fn select(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub fn anchor(self, value: &Value) -> usize {
        self.anchor.min(value.len())
    }

    pub fn head(self, value: &Value) -> usize {
        self.head.min(value.len())
    }

    pub fn selection(self, value: &Value) -> Option<Range<usize>> {
        let (anchor, head) = (self.anchor(value), self.head(value));

        (anchor != head).then(|| anchor.min(head)..anchor.max(head))
    }
}
