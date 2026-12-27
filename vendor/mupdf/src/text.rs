use std::{iter, slice};

use mupdf_sys::*;

use crate::{Matrix, Point};

/// Borrowed from MuPDF while it calls a [`NativeDevice`](crate::NativeDevice).
#[derive(Debug)]
pub struct Text {
    pub(crate) inner: *mut fz_text,
}

impl Text {
    pub fn spans(&self) -> impl Iterator<Item = TextSpan<'_>> {
        // SAFETY: MuPDF lends a valid text, whose spans are a list ending in null.
        let next = |span: *const fz_text_span| unsafe { span.as_ref() };
        iter::successors(next(unsafe { (*self.inner).head }), move |span| {
            next(span.next)
        })
        .map(|span| TextSpan { span })
    }
}

/// Letters of one font and size.
pub struct TextSpan<'a> {
    span: &'a fz_text_span,
}

impl TextSpan<'_> {
    /// The size and slant of the letters.
    pub fn trm(&self) -> Matrix {
        self.span.trm.into()
    }

    /// Where each letter stands.
    pub fn origins(&self) -> impl Iterator<Item = Point> + '_ {
        let items = if self.span.items.is_null() || self.span.len <= 0 {
            &[]
        } else {
            // SAFETY: a span has `len` items.
            unsafe { slice::from_raw_parts(self.span.items, self.span.len as usize) }
        };
        items.iter().map(|item| Point::new(item.x, item.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_without_letters_has_no_origins() {
        // SAFETY: plain C data, for which all zeros is an empty span.
        let mut span: fz_text_span = unsafe { std::mem::zeroed() };
        assert_eq!(TextSpan { span: &span }.origins().count(), 0);
        span.len = -1;
        assert_eq!(TextSpan { span: &span }.origins().count(), 0);
    }
}
