use std::{iter, slice};

use mupdf_sys::*;

use crate::{context, Error, Matrix, Point, Rect};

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

    fn items(&self) -> &[fz_text_item] {
        if self.span.items.is_null() || self.span.len <= 0 {
            &[]
        } else {
            // SAFETY: a span has `len` items.
            unsafe { slice::from_raw_parts(self.span.items, self.span.len as usize) }
        }
    }

    /// Where each letter stands.
    pub fn origins(&self) -> impl Iterator<Item = Point> + '_ {
        self.items().iter().map(|item| Point::new(item.x, item.y))
    }

    pub fn letters(&self) -> impl Iterator<Item = Letter> + '_ {
        self.items().iter().map(|item| Letter {
            glyph: item.gid,
            code: item.cid,
            character: item.ucs,
            origin: Point::new(item.x, item.y),
        })
    }

    /// What draws `glyph`, if its font is one of drawings.
    pub fn drawing(&self, glyph: i32) -> Option<&[u8]> {
        // SAFETY: the span has a font. One of drawings has room for 256 letters,
        // each null or a buffer that lives as long as the font.
        unsafe {
            let font = self.span.font.as_ref()?;
            let letters = font.t3procs.as_ref().map(|_| font.t3procs)?;
            let at = usize::from(u8::try_from(glyph).ok()?);
            let drawing = (*letters.add(at)).as_ref()?;
            (!drawing.data.is_null()).then(|| slice::from_raw_parts(drawing.data, drawing.len))
        }
    }

    /// The box in which a redaction looks for `glyph`, before it gets its size
    /// and place.
    pub fn letter_box(&self, glyph: i32) -> Result<Rect, Error> {
        unsafe { ffi_try!(mupdf_letter_box(context(), self.span, glyph)) }.map(Into::into)
    }
}

/// `glyph` is below 0 when an earlier letter's shape stands for this one too, so
/// that `code` is below 0 as well, or when its font has no letter for `code`.
pub struct Letter {
    pub glyph: i32,
    pub code: i32,
    pub character: i32,
    pub origin: Point,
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
