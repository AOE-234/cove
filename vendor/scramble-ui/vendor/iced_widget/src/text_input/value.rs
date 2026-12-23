use std::mem;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// The text of a field. Places in it count characters as they are seen: a
/// letter with its accents is one.
#[derive(Debug)]
pub struct Value {
    text: String,
    /// The byte each character starts at, then the length of the text.
    starts: Vec<usize>,
}

impl Value {
    pub fn new(text: String) -> Self {
        let starts = text
            .grapheme_indices(true)
            .map(|(start, _)| start)
            .chain([text.len()])
            .collect();

        Self { text, starts }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// How many characters there are.
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn select(&self, range: Range<usize>) -> &str {
        &self.text[self.starts[range.start]..self.starts[range.end]]
    }

    /// The place at a byte of the text, or after the character it is within.
    pub fn place(&self, byte: usize) -> usize {
        self.starts.partition_point(|&start| start < byte)
    }

    /// Puts `text` in place of a range, and returns the place after it: it
    /// may have joined what is around it into one character.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> usize {
        let start = self.starts[range.start];
        let mut whole = mem::take(&mut self.text);
        whole.replace_range(start..self.starts[range.end], text);

        *self = Self::new(whole);
        self.place(start + text.len())
    }

    /// Where the word starts that ends at `place` or is the last before it.
    pub fn word_before(&self, place: usize) -> usize {
        self.text[..self.starts[place]]
            .split_word_bound_indices()
            .rfind(|(_, word)| !word.trim().is_empty())
            .map_or(0, |(start, _)| self.place(start))
    }

    /// Where the word ends that starts at `place` or is the first after it.
    pub fn word_after(&self, place: usize) -> usize {
        let from = self.starts[place];

        self.text[from..]
            .split_word_bound_indices()
            .find(|(_, word)| !word.trim().is_empty())
            .map_or(self.len(), |(start, word)| {
                self.place(from + start + word.len())
            })
    }

    /// The word a press at `place` is on. Between two, that is the one of
    /// letters rather than a mark or a space.
    pub fn word_at(&self, place: usize) -> Range<usize> {
        let byte = self.starts[place];
        let rank = |word: &str| {
            if word.contains(char::is_alphanumeric) {
                2
            } else {
                usize::from(!word.trim().is_empty())
            }
        };

        self.text
            .split_word_bound_indices()
            .filter(|(start, word)| {
                *start <= byte && byte <= start + word.len()
            })
            .max_by_key(|(_, word)| rank(word))
            .map_or(place..place, |(start, word)| {
                self.place(start)..self.place(start + word.len())
            })
    }

    /// Whether it reads right to left, by its first letter.
    pub fn is_right_to_left(&self) -> bool {
        self.text
            .chars()
            .find(|c| c.is_alphabetic())
            .is_some_and(|c| {
                matches!(
                    c as u32,
                    0x0590..=0x08FF
                        | 0xFB1D..=0xFDFF
                        | 0xFE70..=0xFEFF
                        | 0x10800..=0x10FFF
                        | 0x1E800..=0x1EFFF
                )
            })
    }
}
