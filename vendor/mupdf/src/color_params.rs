use mupdf_sys::{fz_color_params, fz_default_color_params};

/// How MuPDF turns one kind of colour into another. Passed on as it came.
#[derive(Clone, Copy)]
pub struct ColorParams(fz_color_params);

impl From<fz_color_params> for ColorParams {
    fn from(params: fz_color_params) -> Self {
        Self(params)
    }
}

impl From<ColorParams> for fz_color_params {
    fn from(params: ColorParams) -> Self {
        params.0
    }
}

impl Default for ColorParams {
    fn default() -> Self {
        // SAFETY: a constant of MuPDF's.
        Self(unsafe { fz_default_color_params })
    }
}
