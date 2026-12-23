use mupdf_sys::fz_shade;

/// A gradient, borrowed from MuPDF while it calls a [`NativeDevice`](crate::NativeDevice).
#[derive(Debug)]
pub struct Shade {
    pub(crate) inner: *mut fz_shade,
}
