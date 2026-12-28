use std::{
    ffi::{c_char, c_int, CStr},
    mem::ManuallyDrop,
    slice,
};

use mupdf_sys::*;

use crate::{
    context, ColorParams, Colorspace, Device, DisplayList, Error, Function, Image, Matrix, Page,
    Path, Rect, Shade, StrokeState, Text,
};

use super::{BlendMode, DefaultColorspaces, DeviceFlags, Metatext, Structure};

#[allow(unused_variables, clippy::too_many_arguments)]
pub trait NativeDevice {
    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn fill_path(
        &mut self,
        path: &Path,
        even_odd: bool,
        ctm: Matrix,
        color_space: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) {
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn stroke_path(
        &mut self,
        path: &Path,
        stroke_state: &StrokeState,
        ctm: Matrix,
        color_space: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) {
    }

    fn clip_path(&mut self, path: &Path, even_odd: bool, ctm: Matrix, scissor: Rect) {}

    fn clip_stroke_path(
        &mut self,
        path: &Path,
        stroke_state: &StrokeState,
        ctm: Matrix,
        scissor: Rect,
    ) {
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn fill_text(
        &mut self,
        text: &Text,
        ctm: Matrix,
        color_space: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) {
    }

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn stroke_text(
        &mut self,
        text: &Text,
        stroke_state: &StrokeState,
        ctm: Matrix,
        color_space: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) {
    }

    fn clip_text(&mut self, text: &Text, ctm: Matrix, scissor: Rect) {}

    fn clip_stroke_text(
        &mut self,
        text: &Text,
        stroke_state: &StrokeState,
        ctm: Matrix,
        scissor: Rect,
    ) {
    }

    fn ignore_text(&mut self, text: &Text, ctm: Matrix) {}

    fn fill_shade(&mut self, shade: &Shade, ctm: Matrix, alpha: f32, cp: ColorParams) {}

    fn fill_image(&mut self, img: &Image, ctm: Matrix, alpha: f32, cp: ColorParams) {}

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn fill_image_mask(
        &mut self,
        img: &Image,
        ctm: Matrix,
        color_space: &Colorspace,
        color: &[f32],
        alpha: f32,
        cp: ColorParams,
    ) {
    }

    fn clip_image_mask(&mut self, img: &Image, ctm: Matrix, scissor: Rect) {}

    fn pop_clip(&mut self) {}

    /// As many numbers in `color` as the colorspace `cs` has, see
    /// [`Colorspace::n`]
    fn begin_mask(
        &mut self,
        area: Rect,
        luminosity: bool,
        color_space: &Colorspace,
        color: &[f32],
        cp: ColorParams,
    ) {
    }

    fn end_mask(&mut self, f: &Function) {}

    fn begin_group(
        &mut self,
        area: Rect,
        cs: &Colorspace,
        isolated: bool,
        knockout: bool,
        blendmode: BlendMode,
        alpha: f32,
    ) {
    }

    fn end_group(&mut self) {}

    /// `pattern` is the number of its object, or 0.
    fn begin_tile(
        &mut self,
        area: Rect,
        view: Rect,
        x_step: f32,
        y_step: f32,
        ctm: Matrix,
        pattern: i32,
    ) {
    }

    fn end_tile(&mut self) {}

    fn render_flags(&mut self, set: DeviceFlags, clear: DeviceFlags) {}

    fn set_default_colorspaces(&mut self, default_cs: &DefaultColorspaces) {}

    fn begin_layer(&mut self, name: &str) {}

    fn end_layer(&mut self) {}

    fn begin_structure(&mut self, standard: Structure, raw: &str, idx: i32) {}

    fn end_structure(&mut self) {}

    fn begin_metatext(&mut self, meta: Metatext, text: &str) {}

    fn end_metatext(&mut self) {}
}

impl DisplayList {
    /// Sends every drawing command of the list to `device`, then hands it back.
    pub fn replay<D: NativeDevice>(&self, device: D, ctm: &Matrix) -> Result<D, Error> {
        lend(device, |target| self.run(target, ctm, Rect::INF))
    }
}

impl Page {
    /// Sends what the page draws to `device`, then hands it back. Unlike a
    /// [`DisplayList`], this leaves out no text that is off the page, empty,
    /// without a letter in its font or on a layer that is switched off. Every
    /// pattern comes as a tile.
    pub fn show_contents<D: NativeDevice>(&self, device: D) -> Result<D, Error> {
        lend(device, |target| unsafe {
            ffi_try!(mupdf_show_page_contents(context(), self.inner.as_ptr(), target.dev))
        })
    }
}

fn lend<D: NativeDevice>(
    mut device: D,
    run: impl FnOnce(&Device) -> Result<(), Error>,
) -> Result<D, Error> {
    let target = create(&raw mut device)?;
    run(&target)?;
    // SAFETY: `create` made it a `CDevice<D>`.
    let missed = unsafe { (*target.dev.cast::<CDevice<D>>()).missed };
    // It points at `device`.
    drop(target);
    if missed {
        return Err(Error::InvalidArgument(
            "a drawing command was missed".into(),
        ));
    }
    Ok(device)
}

/// `device` must outlive the answer, and only the answer may use it until then.
fn create<D: NativeDevice>(device: *mut D) -> Result<Device, Error> {
    let size = size_of::<CDevice<D>>() as c_int;
    let c_device: *mut CDevice<D> =
        unsafe { ffi_try!(mupdf_new_device_of_size(context(), size)) }?.cast();
    // SAFETY: MuPDF just allocated this much zeroed memory for us.
    let c_device = unsafe { &mut *c_device };
    c_device.device = device;

    let base = &mut c_device.base;
    base.fill_path = Some(fill_path::<D>);
    base.stroke_path = Some(stroke_path::<D>);
    base.clip_path = Some(clip_path::<D>);
    base.clip_stroke_path = Some(clip_stroke_path::<D>);
    base.fill_text = Some(fill_text::<D>);
    base.stroke_text = Some(stroke_text::<D>);
    base.clip_text = Some(clip_text::<D>);
    base.clip_stroke_text = Some(clip_stroke_text::<D>);
    base.ignore_text = Some(ignore_text::<D>);
    base.fill_shade = Some(fill_shade::<D>);
    base.fill_image = Some(fill_image::<D>);
    base.fill_image_mask = Some(fill_image_mask::<D>);
    base.clip_image_mask = Some(clip_image_mask::<D>);
    base.pop_clip = Some(pop_clip::<D>);
    base.begin_mask = Some(begin_mask::<D>);
    base.end_mask = Some(end_mask::<D>);
    base.begin_group = Some(begin_group::<D>);
    base.end_group = Some(end_group::<D>);
    base.begin_tile = Some(begin_tile::<D>);
    base.end_tile = Some(end_tile::<D>);
    base.render_flags = Some(render_flags::<D>);
    base.set_default_colorspaces = Some(set_default_colorspaces::<D>);
    base.begin_layer = Some(begin_layer::<D>);
    base.end_layer = Some(end_layer::<D>);
    base.begin_structure = Some(begin_structure::<D>);
    base.end_structure = Some(end_structure::<D>);
    base.begin_metatext = Some(begin_metatext::<D>);
    base.end_metatext = Some(end_metatext::<D>);

    Ok(Device {
        dev: (&raw mut *c_device).cast(),
        list: None,
    })
}

#[repr(C)]
struct CDevice<D> {
    base: fz_device,
    device: *mut D,
    /// A command panicked, so `device` has not seen everything.
    missed: bool,
}

// MuPDF invokes these callbacks with pointers borrowed for the duration of each callback. The
// temporary Rust wrappers created here must not take ownership of those pointers, so callbacks use
// `ManuallyDrop` to prevent Drop impls from releasing borrowed MuPDF objects.
unsafe fn with_rust_device<D: NativeDevice>(dev: *mut fz_device, f: impl FnOnce(&mut D)) {
    // SAFETY: `dev` is the `base` field of a `CDevice<D>` made by `create`, and MuPDF calls these
    // callbacks one at a time, only while that device is alive.
    let c_device = unsafe { &mut *dev.cast::<CDevice<D>>() };
    let device = unsafe { &mut *c_device.device };
    // A panic cannot unwind into MuPDF's C code: it would abort the
    // whole program. Stop it here; `replay` then fails.
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(device)));
    c_device.missed |= done.is_err();
}

/// The numbers of a color. None when MuPDF gave no color, as for a mask that
/// says nothing about what is behind it.
unsafe fn color_slice<'a>(color: *const f32, cs: &Colorspace) -> &'a [f32] {
    if color.is_null() {
        return &[];
    }
    // SAFETY: MuPDF passes as many numbers as the colorspace has, for the callback's duration.
    unsafe { slice::from_raw_parts(color, cs.n() as usize) }
}

/// A C string from MuPDF as text, with any bytes that are not UTF-8
/// replaced. These strings come from the document (layer names, structure
/// tags, alternate text), so they cannot be trusted to be UTF-8.
unsafe fn lossy(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: MuPDF passes a NUL-terminated string that outlives the call.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

unsafe extern "C" fn fill_path<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    path: *const fz_path,
    even_odd: c_int,
    ctm: fz_matrix,
    color_space: *mut fz_colorspace,
    color: *const f32,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            let path = ManuallyDrop::new(Path::from_raw(path.cast_mut()));

            dev.fill_path(
                &path,
                even_odd != 0,
                ctm.into(),
                &cs,
                color_slice(color, &cs),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn stroke_path<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    path: *const fz_path,
    stroke_state: *const fz_stroke_state,
    ctm: fz_matrix,
    color_space: *mut fz_colorspace,
    color: *const f32,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            let path = ManuallyDrop::new(Path::from_raw(path.cast_mut()));
            let stroke_state = StrokeState {
                inner: stroke_state.cast_mut(),
            };

            dev.stroke_path(
                &path,
                &stroke_state,
                ctm.into(),
                &cs,
                color_slice(color, &cs),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn clip_path<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    path: *const fz_path,
    even_odd: c_int,
    ctm: fz_matrix,
    scissor: fz_rect,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let path = ManuallyDrop::new(Path::from_raw(path.cast_mut()));

            dev.clip_path(&path, even_odd != 0, ctm.into(), scissor.into());
        });
    }
}

unsafe extern "C" fn clip_stroke_path<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    path: *const fz_path,
    stroke_state: *const fz_stroke_state,
    ctm: fz_matrix,
    scissor: fz_rect,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let path = ManuallyDrop::new(Path::from_raw(path.cast_mut()));
            let stroke_state = StrokeState {
                inner: stroke_state.cast_mut(),
            };

            dev.clip_stroke_path(&path, &stroke_state, ctm.into(), scissor.into());
        });
    }
}

unsafe extern "C" fn fill_text<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    text: *const fz_text,
    ctm: fz_matrix,
    color_space: *mut fz_colorspace,
    color: *const f32,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            let text = Text {
                inner: text.cast_mut(),
            };

            dev.fill_text(
                &text,
                ctm.into(),
                &cs,
                color_slice(color, &cs),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn stroke_text<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    text: *const fz_text,
    stroke_state: *const fz_stroke_state,
    ctm: fz_matrix,
    color_space: *mut fz_colorspace,
    color: *const f32,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            let text = Text {
                inner: text.cast_mut(),
            };
            let stroke_state = StrokeState {
                inner: stroke_state.cast_mut(),
            };

            dev.stroke_text(
                &text,
                &stroke_state,
                ctm.into(),
                &cs,
                color_slice(color, &cs),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn clip_text<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    text: *const fz_text,
    ctm: fz_matrix,
    scissor: fz_rect,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let text = Text {
                inner: text.cast_mut(),
            };

            dev.clip_text(&text, ctm.into(), scissor.into());
        });
    }
}

unsafe extern "C" fn clip_stroke_text<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    text: *const fz_text,
    stroke_state: *const fz_stroke_state,
    ctm: fz_matrix,
    scissor: fz_rect,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let text = Text {
                inner: text.cast_mut(),
            };
            let stroke_state = StrokeState {
                inner: stroke_state.cast_mut(),
            };

            dev.clip_stroke_text(&text, &stroke_state, ctm.into(), scissor.into());
        });
    }
}

unsafe extern "C" fn ignore_text<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    text: *const fz_text,
    ctm: fz_matrix,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let text = Text {
                inner: text.cast_mut(),
            };

            dev.ignore_text(&text, ctm.into());
        });
    }
}

unsafe extern "C" fn fill_shade<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    shd: *mut fz_shade,
    ctm: fz_matrix,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.fill_shade(
                &Shade { inner: shd },
                ctm.into(),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn fill_image<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    img: *mut fz_image,
    ctm: fz_matrix,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let img = ManuallyDrop::new(Image::from_raw(img));

            dev.fill_image(&img, ctm.into(), alpha, color_params.into());
        });
    }
}

unsafe extern "C" fn fill_image_mask<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    img: *mut fz_image,
    ctm: fz_matrix,
    color_space: *mut fz_colorspace,
    color: *const f32,
    alpha: f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            let img = ManuallyDrop::new(Image::from_raw(img));

            dev.fill_image_mask(
                &img,
                ctm.into(),
                &cs,
                color_slice(color, &cs),
                alpha,
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn clip_image_mask<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    img: *mut fz_image,
    ctm: fz_matrix,
    scissor: fz_rect,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let img = ManuallyDrop::new(Image::from_raw(img));

            dev.clip_image_mask(&img, ctm.into(), scissor.into());
        });
    }
}

unsafe extern "C" fn pop_clip<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.pop_clip();
        });
    }
}

unsafe extern "C" fn begin_mask<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    area: fz_rect,
    luminosity: c_int,
    color_space: *mut fz_colorspace,
    color: *const f32,
    color_params: fz_color_params,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            dev.begin_mask(
                area.into(),
                luminosity != 0,
                &cs,
                color_slice(color, &cs),
                color_params.into(),
            );
        });
    }
}

unsafe extern "C" fn end_mask<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    f: *mut fz_function,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_mask(&Function { inner: f });
        });
    }
}

unsafe extern "C" fn begin_group<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    area: fz_rect,
    color_space: *mut fz_colorspace,
    isolated: c_int,
    knockout: c_int,
    blendmode: c_int,
    alpha: f32,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            let cs = Colorspace::from_raw(color_space);

            dev.begin_group(
                area.into(),
                &cs,
                isolated != 0,
                knockout != 0,
                BlendMode(blendmode),
                alpha,
            );
        });
    }
}

unsafe extern "C" fn end_group<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_group();
        });
    }
}

unsafe extern "C" fn begin_tile<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    area: fz_rect,
    view: fz_rect,
    xstep: f32,
    ystep: f32,
    ctm: fz_matrix,
    id: c_int,
    _doc_id: c_int,
) -> c_int {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.begin_tile(area.into(), view.into(), xstep, ystep, ctm.into(), id);
        });
    }
    // No copy of the tile is kept: MuPDF sends its contents every time.
    0
}

unsafe extern "C" fn end_tile<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_tile();
        });
    }
}

unsafe extern "C" fn render_flags<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    set: c_int,
    clear: c_int,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.render_flags(DeviceFlags(set), DeviceFlags(clear));
        });
    }
}

unsafe extern "C" fn set_default_colorspaces<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    dcs: *mut fz_default_colorspaces,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.set_default_colorspaces(&DefaultColorspaces { inner: dcs });
        });
    }
}

unsafe extern "C" fn begin_layer<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    layer_name: *const c_char,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.begin_layer(&lossy(layer_name));
        });
    }
}

unsafe extern "C" fn end_layer<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_layer();
        });
    }
}

unsafe extern "C" fn begin_structure<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    standard: fz_structure,
    raw: *const c_char,
    idx: c_int,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.begin_structure(Structure(standard), &lossy(raw), idx);
        });
    }
}

unsafe extern "C" fn end_structure<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_structure();
        });
    }
}

unsafe extern "C" fn begin_metatext<D: NativeDevice>(
    _ctx: *mut fz_context,
    dev: *mut fz_device,
    meta: fz_metatext,
    text: *const c_char,
) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.begin_metatext(Metatext(meta), &lossy(text));
        });
    }
}

unsafe extern "C" fn end_metatext<D: NativeDevice>(_ctx: *mut fz_context, dev: *mut fz_device) {
    unsafe {
        with_rust_device::<D>(dev, |dev| {
            dev.end_metatext();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_is_an_empty_slice() {
        let rgb = Colorspace::device_rgb();
        let color = [0.25, 0.5, 0.75, 9.0];
        // SAFETY: the second pointer has the three numbers of its colorspace.
        unsafe {
            assert!(color_slice(std::ptr::null(), &rgb).is_empty());
            assert_eq!(color_slice(color.as_ptr(), &rgb), &color[..3]);
        }
    }
}
