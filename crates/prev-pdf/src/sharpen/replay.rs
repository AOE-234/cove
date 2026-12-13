//! Resolve visibility by asking MuPDF itself. For each candidate, draw one
//! pixel twice, changing just that image from black to white. A clipped,
//! masked or completely covered image can't affect the result. Replay in
//! original order also lets us replace just one draw for the screen.
use super::{Enhancement, ImageId, detail, engine, mismatch};
use crate::{engine::Result, geometry::Point};
use mupdf::{
    BlendMode, ColorParams, Colorspace, Device, DisplayList, Image, Matrix, NativeDevice, Path,
    Pixmap, Rect, Shade, StrokeState, Text,
    device::{DefaultColorspaces, DeviceFlag, Metatext, Structure},
};
use std::{cell::RefCell, num::NonZero, rc::Rc};

#[derive(Default)]
struct Inventory {
    images: Vec<ImageId>,
    collect: bool,
    sources: Vec<(Image, Option<usize>)>,
    clip_count: usize,
    last_mask: Option<(Image, Matrix)>,
    runs: usize,
    masks: usize,
    tiles: usize,
}

impl NativeDevice for Inventory {
    fn clip_image_mask(&mut self, image: &Image, m: Matrix, _: Rect) {
        if self.collect {
            self.clip_count += 1;
            self.last_mask = Some((image.clone(), m));
        }
    }
    fn pop_clip(&mut self) {
        self.last_mask = None;
    }
    fn set_default_colorspaces(&mut self, _: &DefaultColorspaces) {
        self.runs += 1;
    }
    fn begin_mask(&mut self, _: Rect, _: bool, _: &Colorspace, _: &[f32], _: ColorParams) {
        self.masks += 1;
    }
    fn end_mask(&mut self, _: &mupdf::Function) {
        self.masks = self.masks.saturating_sub(1);
    }
    fn begin_tile(
        &mut self,
        _: Rect,
        _: Rect,
        _: f32,
        _: f32,
        _: Matrix,
        _: Option<NonZero<i32>>,
        _: Option<NonZero<i32>>,
    ) -> Option<NonZero<i32>> {
        self.tiles += 1;
        None
    }
    fn end_tile(&mut self) {
        self.tiles = self.tiles.saturating_sub(1);
    }
    fn render_flags(&mut self, set: DeviceFlag, clear: DeviceFlag) {
        // A pattern that fits within one cell is painted directly. Like
        // repeated tiles, its images belong to the pattern, not the page
        // or a form traversed by the image writer. Patterns can nest.
        if set.contains(DeviceFlag::PATTERN_CONTENT) {
            self.tiles += 1;
        }
        if clear.contains(DeviceFlag::PATTERN_CONTENT) {
            self.end_tile();
        }
    }
    fn fill_image(&mut self, image: &Image, m: Matrix, _: f32, _: ColorParams) {
        if self.runs <= 1 && self.masks == 0 && self.tiles == 0 {
            if self.collect {
                // MuPDF issues the soft mask as a separate clip *before*
                // the color draw. Count that invocation, not just the xref.
                let clip = self.last_mask.take().and_then(|(mask, transform)| {
                    (m == transform && image.mask()?.same_resource(&mask))
                        .then_some(self.clip_count)
                });
                self.sources.push((image.clone(), clip));
            }
            self.images.push(ImageId::new(self.images.len(), image, &m));
        }
    }
}

fn run<T: NativeDevice>(list: &DisplayList, state: T, transform: &Matrix) -> Result<T> {
    let shared = Rc::new(RefCell::new(state));
    {
        let device = Device::from_native(shared.clone()).map_err(engine)?;
        list.run(&device, transform, Rect::INF).map_err(engine)?;
    }
    Ok(Rc::try_unwrap(shared).map_err(|_| mismatch())?.into_inner())
}

pub(super) fn images(list: &DisplayList) -> Result<Vec<ImageId>> {
    Ok(run(list, Inventory::default(), &Matrix::IDENTITY)?.images)
}

pub(crate) fn hit(list: &DisplayList, bounds: Rect, point: Point) -> Option<ImageId> {
    if !(0.0..bounds.width()).contains(&point.x) || !(0.0..bounds.height()).contains(&point.y) {
        return None;
    }
    let (x, y) = (point.x + bounds.x0, point.y + bounds.y0);
    let matrix = Matrix::new(4., 0., 0., 4., 0.5 - 4. * x, 0.5 - 4. * y);
    let inventory = run(
        list,
        Inventory {
            collect: true,
            ..Default::default()
        },
        &Matrix::IDENTITY,
    )
    .ok()?;
    let mut gap = None;
    for (id, (source, clip)) in inventory.images.into_iter().zip(inventory.sources).rev() {
        let [a, b, c, d, e, f] = id.transform;
        let Some(inv) = Matrix::new(a, b, c, d, e, f).invert() else {
            continue;
        };
        let (u, v) = inv.transform_xy(x, y);
        if !(0.0..1.).contains(&u) || !(0.0..1.).contains(&v) {
            continue;
        }
        let probe = |level, solid: bool| -> Option<[u8; 3]> {
            let mut pix = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, false).ok()?;
            pix.clear_with(255).ok()?;
            let device = Device::from_pixmap(&pix).ok()?;
            let mut color = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, false).ok()?;
            color.clear_with(level).ok()?;
            let mut replay = Replay::new(device, Vec::new());
            replay.probe = Some(Probe {
                ordinal: id.ordinal,
                color: Image::from_pixmap(&color).ok()?,
                solid,
                clip: if solid { clip } else { None },
            });
            drop(run(list, replay, &matrix).ok()?.finish().ok()?);
            pix.samples().try_into().ok()
        };
        if probe(0, false)? != probe(255, false)? {
            return Some(id);
        }
        // Ignore only this occurrence's own transparency for the fallback.
        // The page clip, affine transform and anything painted over it still
        // apply. Continue looking through the gap for ink underneath.
        if gap.is_none()
            && (clip.is_some() || source.may_have_alpha())
            && probe(0, true)? != probe(255, true)?
        {
            gap = Some(id);
        }
    }
    gap
}

pub(crate) fn enhanced(
    list: &DisplayList,
    bounds: Rect,
    edits: &[Enhancement],
) -> Result<DisplayList> {
    // Locate the matching clip before recording. Replacing a neighbouring
    // stencil or another use of a shared mask changes unrelated artwork.
    let inventory = run(
        list,
        Inventory {
            collect: true,
            ..Default::default()
        },
        &Matrix::IDENTITY,
    )?;
    let mut replacements = Vec::with_capacity(edits.len());
    for edit in edits {
        let index = edit.image.ordinal;
        let id = *inventory
            .images
            .get(index)
            .filter(|id| edit.image.matches(**id))
            .ok_or_else(mismatch)?;
        let (image, clip) = inventory.sources.get(index).ok_or_else(mismatch)?;
        if image.mask().is_some() != clip.is_some() {
            return Err(mismatch());
        }
        let image = detail::restore(image, id, edit.strength).map_err(engine)?;
        replacements.push(Replacement {
            id,
            image,
            clip: *clip,
        });
    }
    let replay = Replay::new(Device::recording(bounds).map_err(engine)?, replacements);
    let device = run(list, replay, &Matrix::IDENTITY)?.finish()?;
    device.finish_recording().map_err(engine)
}

struct Replacement {
    id: ImageId,
    image: Image,
    clip: Option<usize>,
}

struct Probe {
    ordinal: usize,
    color: Image,
    solid: bool,
    clip: Option<usize>,
}

struct Replay {
    target: Device,
    inventory: Inventory,
    probe: Option<Probe>,
    edits: Vec<Replacement>,
    clip_count: usize,
    changed: usize,
    error: Option<mupdf::Error>,
}

impl Replay {
    fn new(target: Device, edits: Vec<Replacement>) -> Self {
        Self {
            target,
            inventory: Inventory::default(),
            probe: None,
            edits,
            clip_count: 0,
            changed: 0,
            error: None,
        }
    }
    fn check(&mut self, result: std::result::Result<(), mupdf::Error>) {
        if let Err(error) = result {
            self.error = Some(error);
        }
    }
    fn finish(self) -> Result<Device> {
        if let Some(error) = self.error {
            return Err(engine(error));
        }
        if self.changed != self.edits.len() {
            return Err(mismatch());
        }
        Ok(self.target)
    }
}

// Forward every graphics-state and drawing command, including the clips
// MuPDF emits around soft-masked images. Never flatten the page into RGB.
impl NativeDevice for Replay {
    fn fill_image(&mut self, image: &Image, m: Matrix, alpha: f32, cp: ColorParams) {
        let index = self.inventory.images.len();
        self.inventory.fill_image(image, m.clone(), alpha, cp);
        if let Some(id) = self.inventory.images.get(index) {
            if let Some(probe) = &self.probe
                && probe.ordinal == index
            {
                let result = (|| {
                    let mut coverage = alpha;
                    if !probe.solid && image.may_have_alpha() {
                        let mut sample =
                            Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, true)?;
                        sample.clear()?;
                        Device::from_pixmap(&sample)?.fill_image(image, &m, 1., cp)?;
                        coverage *= f32::from(sample.samples()[3]) / 255.;
                    }
                    self.target.fill_image(&probe.color, &m, coverage, cp)
                })();
                self.check(result);
                return;
            }
            if let Some(edit) = self.edits.iter().find(|e| e.id.matches(*id)) {
                // A color key or JPX alpha is now a separate soft mask,
                // so there was no clip in the original list for that case.
                let result = (|| {
                    if edit.clip.is_none()
                        && let Some(mask) = edit.image.mask()
                    {
                        self.target.clip_image_mask(&mask, &m)?;
                        self.target.fill_image(&edit.image, &m, alpha, cp)?;
                        self.target.pop_clip()
                    } else {
                        self.target.fill_image(&edit.image, &m, alpha, cp)
                    }
                })();
                self.check(result);
                self.changed += 1;
                return;
            }
        }
        self.check(self.target.fill_image(image, &m, alpha, cp));
    }
    fn fill_image_mask(
        &mut self,
        i: &Image,
        m: Matrix,
        cs: &Colorspace,
        c: &[f32],
        a: f32,
        p: ColorParams,
    ) {
        self.check(self.target.fill_image_mask(i, &m, cs, c, a, p));
    }
    fn fill_path(
        &mut self,
        path: &Path,
        eo: bool,
        m: Matrix,
        cs: &Colorspace,
        c: &[f32],
        a: f32,
        p: ColorParams,
    ) {
        self.check(self.target.fill_path(path, eo, &m, cs, c, a, p));
    }
    fn stroke_path(
        &mut self,
        path: &Path,
        s: &StrokeState,
        m: Matrix,
        cs: &Colorspace,
        c: &[f32],
        a: f32,
        p: ColorParams,
    ) {
        self.check(self.target.stroke_path(path, s, &m, cs, c, a, p));
    }
    fn fill_text(
        &mut self,
        t: &Text,
        m: Matrix,
        cs: &Colorspace,
        c: &[f32],
        a: f32,
        p: ColorParams,
    ) {
        self.check(self.target.fill_text(t, &m, cs, c, a, p));
    }
    fn stroke_text(
        &mut self,
        t: &Text,
        s: &StrokeState,
        m: Matrix,
        cs: &Colorspace,
        c: &[f32],
        a: f32,
        p: ColorParams,
    ) {
        self.check(self.target.stroke_text(t, s, &m, cs, c, a, p));
    }
    fn ignore_text(&mut self, t: &Text, m: Matrix) {
        self.check(self.target.ignore_text(t, &m));
    }
    fn fill_shade(&mut self, s: &Shade, m: Matrix, a: f32, p: ColorParams) {
        self.check(self.target.fill_shade(s, &m, a, p));
    }
    fn clip_path(&mut self, p: &Path, eo: bool, m: Matrix, _: Rect) {
        self.check(self.target.clip_path(p, eo, &m));
    }
    fn clip_stroke_path(&mut self, p: &Path, s: &StrokeState, m: Matrix, _: Rect) {
        self.check(self.target.clip_stroke_path(p, s, &m));
    }
    fn clip_image_mask(&mut self, i: &Image, m: Matrix, _: Rect) {
        self.clip_count += 1;
        if self.probe.as_ref().and_then(|p| p.clip) == Some(self.clip_count) {
            let result = (|| {
                let mut opaque = Pixmap::new_alpha(1, 1)?;
                opaque.samples_mut().fill(255);
                self.target
                    .clip_image_mask(&Image::from_pixmap(&opaque)?, &m)
            })();
            self.check(result);
            return;
        }
        let restored = self
            .edits
            .iter()
            .find(|e| e.clip == Some(self.clip_count))
            .and_then(|e| e.image.mask());
        self.check(
            self.target
                .clip_image_mask(restored.as_ref().unwrap_or(i), &m),
        );
    }
    fn clip_text(&mut self, t: &Text, m: Matrix, _: Rect) {
        self.check(self.target.clip_text(t, &m));
    }
    fn clip_stroke_text(&mut self, t: &Text, s: &StrokeState, m: Matrix, _: Rect) {
        self.check(self.target.clip_stroke_text(t, s, &m));
    }
    fn pop_clip(&mut self) {
        self.check(self.target.pop_clip());
    }
    fn begin_mask(&mut self, r: Rect, l: bool, cs: &Colorspace, c: &[f32], p: ColorParams) {
        self.inventory.masks += 1;
        self.check(self.target.begin_mask(r, l, cs, c, p));
    }
    fn end_mask(&mut self, f: &mupdf::Function) {
        self.inventory.end_mask(f);
        self.check(self.target.end_mask(Some(f)));
    }
    fn begin_group(&mut self, r: Rect, cs: &Colorspace, i: bool, k: bool, b: BlendMode, a: f32) {
        self.check(self.target.begin_group(r, cs, i, k, b, a));
    }
    fn end_group(&mut self) {
        self.check(self.target.end_group());
    }
    fn begin_tile(
        &mut self,
        r: Rect,
        v: Rect,
        x: f32,
        y: f32,
        m: Matrix,
        _: Option<NonZero<i32>>,
        _: Option<NonZero<i32>>,
    ) -> Option<NonZero<i32>> {
        self.inventory.tiles += 1;
        self.check(
            self.target
                .begin_tile(r, v, x, y, &m, None, None)
                .map(|_| ()),
        );
        None
    }
    fn end_tile(&mut self) {
        self.inventory.end_tile();
        self.check(self.target.end_tile());
    }
    fn set_default_colorspaces(&mut self, c: &DefaultColorspaces) {
        self.inventory.set_default_colorspaces(c);
        self.check(self.target.set_default_colorspaces(c));
    }
    fn render_flags(&mut self, s: DeviceFlag, c: DeviceFlag) {
        self.inventory.render_flags(s, c);
        self.check(self.target.render_flags(s, c));
    }
    fn begin_layer(&mut self, name: &str) {
        self.check(self.target.begin_layer(name));
    }
    fn end_layer(&mut self) {
        self.check(self.target.end_layer());
    }
    fn begin_structure(&mut self, s: Structure, raw: &str, i: i32) {
        self.check(self.target.begin_structure(s, raw, i));
    }
    fn end_structure(&mut self) {
        self.check(self.target.end_structure());
    }
    fn begin_metatext(&mut self, m: Metatext, t: &str) {
        self.check(self.target.begin_metatext(m, t));
    }
    fn end_metatext(&mut self) {
        self.check(self.target.end_metatext());
    }
}
