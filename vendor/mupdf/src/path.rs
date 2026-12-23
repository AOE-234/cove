use std::ffi::c_void;
use std::ptr;

use mupdf_sys::*;

use crate::{context, Error, Matrix, Rect, StrokeState};

pub trait PathWalker {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
    fn curve_to(&mut self, cx1: f32, cy1: f32, cx2: f32, cy2: f32, ex: f32, ey: f32);
    fn close(&mut self);

    fn curve_to_y(&mut self, cx: f32, cy: f32, ex: f32, ey: f32) {
        self.curve_to(cx, cy, ex, ey, ex, ey);
    }
    fn rect(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.move_to(x1, y1);
        self.line_to(x2, y1);
        self.line_to(x2, y2);
        self.line_to(x1, y2);
        self.close();
    }
}

unsafe extern "C" fn path_walk_move_to<W: PathWalker>(
    _ctx: *mut fz_context,
    arg: *mut c_void,
    x: f32,
    y: f32,
) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.move_to(x, y);
}

unsafe extern "C" fn path_walk_line_to<W: PathWalker>(
    _ctx: *mut fz_context,
    arg: *mut c_void,
    x: f32,
    y: f32,
) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.line_to(x, y);
}

unsafe extern "C" fn path_walk_curve_to<W: PathWalker>(
    _ctx: *mut fz_context,
    arg: *mut c_void,
    cx1: f32,
    cy1: f32,
    cx2: f32,
    cy2: f32,
    ex: f32,
    ey: f32,
) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.curve_to(cx1, cy1, cx2, cy2, ex, ey);
}

unsafe extern "C" fn path_walk_close<W: PathWalker>(_ctx: *mut fz_context, arg: *mut c_void) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.close();
}

unsafe extern "C" fn path_walk_curve_to_y<W: PathWalker>(
    _ctx: *mut fz_context,
    arg: *mut c_void,
    cx: f32,
    cy: f32,
    ex: f32,
    ey: f32,
) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.curve_to_y(cx, cy, ex, ey);
}

unsafe extern "C" fn path_walk_rect<W: PathWalker>(
    _ctx: *mut fz_context,
    arg: *mut c_void,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
) {
    // SAFETY: `arg` is the walker [`Path::walk`] holds.
    unsafe { &mut *arg.cast::<W>() }.rect(x1, y1, x2, y2);
}

#[derive(Debug)]
pub struct Path {
    pub(crate) inner: *mut fz_path,
}

impl Path {
    pub(crate) unsafe fn from_raw(ptr: *mut fz_path) -> Self {
        Self { inner: ptr }
    }

    pub fn new() -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_path(context())) }.map(|inner| Self { inner })
    }

    pub fn walk<W: PathWalker>(&self, walker: &mut W) -> Result<(), Error> {
        unsafe {
            let c_walker = fz_path_walker {
                moveto: Some(path_walk_move_to::<W>),
                lineto: Some(path_walk_line_to::<W>),
                curveto: Some(path_walk_curve_to::<W>),
                closepath: Some(path_walk_close::<W>),
                quadto: None,
                curvetov: None,
                curvetoy: Some(path_walk_curve_to_y::<W>),
                rectto: Some(path_walk_rect::<W>),
            };
            ffi_try!(mupdf_walk_path(
                context(),
                self.inner,
                &c_walker,
                (&raw mut *walker).cast()
            ))?;
        }
        Ok(())
    }

    pub fn rect(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_rectto(context(), self.inner, x1, y1, x2, y2)) }
    }

    /// The bounds of the outline itself, or of a line of `stroke` along it.
    pub fn bounds(&self, stroke: Option<&StrokeState>, ctm: &Matrix) -> Result<Rect, Error> {
        let stroke = stroke.map_or(ptr::null_mut(), |stroke| stroke.inner);
        unsafe {
            ffi_try!(mupdf_bound_path(
                context(),
                self.inner,
                stroke,
                ctm.into()
            ))
        }
        .map(Into::into)
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe { fz_drop_path(context(), self.inner) };
    }
}
