use mupdf_sys::fz_stroke_state;

/// How a line is drawn. Borrowed from MuPDF while it calls a [`NativeDevice`](crate::NativeDevice).
#[derive(Debug)]
pub struct StrokeState {
    pub(crate) inner: *mut fz_stroke_state,
}

impl StrokeState {
    pub fn line_width(&self) -> f32 {
        // SAFETY: MuPDF lends a valid one.
        unsafe { (*self.inner).linewidth }
    }
}
