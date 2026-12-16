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

// On-screen lists contain both page content and annotations. A color-space
// callback is not a boundary: Form XObjects also install and restore defaults.
// Mark the actual transition when recording. This layer exists ONLY in the
// in-memory display list, and is never written to the original or an export.
const ANNOTATIONS: &str = "\u{1f}Cove page annotations";

pub(crate) fn page_list(page: &mupdf::Page, bounds: Rect) -> Result<DisplayList> {
    let device = Device::recording(bounds).map_err(engine)?;
    page.run_contents(&device, &Matrix::IDENTITY)
        .map_err(engine)?;
    device.begin_layer(ANNOTATIONS).map_err(engine)?;
    page.run_annotations(&device, &Matrix::IDENTITY)
        .map_err(engine)?;
    page.run_widgets(&device, &Matrix::IDENTITY)
        .map_err(engine)?;
    device.end_layer().map_err(engine)?;
    device.finish_recording().map_err(engine)
}

struct Source {
    id: ImageId,
    image: Image,
    clip: Option<usize>,
    unpainted_mask: bool,
    bounds: Rect,
    in_mask: bool,
    stencil: bool,
}

#[derive(Default)]
struct Inventory {
    // Index the writer's ordinary draws separately from copy-only artwork.
    images: Vec<ImageId>,
    auxiliary: usize,
    collect: bool,
    sources: Vec<Source>,
    drawing: Option<super::diagram::Drawing>,
    clips: Vec<Rect>,
    image_clips: Vec<(usize, Image)>,
    clip_count: usize,
    last_mask: Option<(Image, Matrix)>,
    annotations: bool,
    masks: usize,
    tiles: usize,
}

impl Inventory {
    fn draw(&mut self, image: &Image, m: &Matrix, stencil: bool) -> Option<ImageId> {
        if self.annotations || self.tiles != 0 {
            return None;
        }
        let copy_only = self.masks > 0 || stencil;
        let mut id = ImageId::new(
            if copy_only {
                self.auxiliary
            } else {
                self.images.len()
            },
            image,
            m,
        );
        id.copy_only = copy_only;
        if copy_only {
            self.auxiliary += 1;
        } else {
            self.images.push(id);
        }
        if self.collect {
            // Only a known matching clip may be replaced by sharpening.
            // Copying replays the real clip stack even for an unpaired mask.
            let clip = self.last_mask.take().and_then(|(mask, transform)| {
                (*m == transform && image.mask()?.same_resource(&mask)).then_some(self.clip_count)
            });
            let unpainted_mask = image
                .mask()
                .is_some_and(|mask| !self.image_clips.iter().any(|(_, i)| mask.same_resource(i)));
            let bounds = Rect::new(0., 0., 1., 1.)
                .transform(m)
                .intersect(self.clips.last().unwrap_or(&Rect::INF));
            self.sources.push(Source {
                id,
                image: image.clone(),
                clip,
                unpainted_mask,
                bounds,
                in_mask: self.masks > 0,
                stencil,
            });
        }
        Some(id)
    }

    fn clip(&mut self, bounds: Rect) {
        let bounds = bounds.intersect(self.clips.last().unwrap_or(&Rect::INF));
        self.clips.push(bounds);
    }

    fn path(&mut self, path: &Path, matrix: Matrix, alpha: f32, stroke: Option<f32>) {
        if !self.annotations
            && self.tiles == 0
            && self.masks == 0
            && alpha > 0.02
            && let Some(drawing) = &mut self.drawing
        {
            drawing.path(
                path,
                matrix,
                self.clips.last().copied().unwrap_or(Rect::INF),
                stroke,
            );
        }
    }
}

impl NativeDevice for Inventory {
    fn fill_path(
        &mut self,
        path: &Path,
        _: bool,
        m: Matrix,
        _: &Colorspace,
        _: &[f32],
        a: f32,
        _: ColorParams,
    ) {
        self.path(path, m, a, None);
    }
    fn stroke_path(
        &mut self,
        path: &Path,
        stroke: &StrokeState,
        m: Matrix,
        _: &Colorspace,
        _: &[f32],
        a: f32,
        _: ColorParams,
    ) {
        self.path(path, m, a, Some(stroke.line_width()));
    }
    fn begin_layer(&mut self, name: &str) {
        if name == ANNOTATIONS {
            self.annotations = true;
        }
    }
    fn clip_path(&mut self, _: &Path, _: bool, _: Matrix, bounds: Rect) {
        self.clip(bounds);
    }
    fn clip_stroke_path(&mut self, _: &Path, _: &StrokeState, _: Matrix, bounds: Rect) {
        self.clip(bounds);
    }
    fn clip_text(&mut self, _: &Text, _: Matrix, bounds: Rect) {
        self.clip(bounds);
    }
    fn clip_stroke_text(&mut self, _: &Text, _: &StrokeState, _: Matrix, bounds: Rect) {
        self.clip(bounds);
    }
    fn clip_image_mask(&mut self, image: &Image, m: Matrix, bounds: Rect) {
        self.clip(bounds);
        if self.collect {
            self.clip_count += 1;
            self.last_mask = Some((image.clone(), m));
            self.image_clips.push((self.clips.len(), image.clone()));
        }
    }
    fn pop_clip(&mut self) {
        if self
            .image_clips
            .last()
            .is_some_and(|(depth, _)| *depth == self.clips.len())
        {
            self.image_clips.pop();
        }
        self.clips.pop();
        self.last_mask = None;
    }
    fn begin_mask(&mut self, bounds: Rect, _: bool, _: &Colorspace, _: &[f32], _: ColorParams) {
        self.masks += 1;
        // End-mask leaves a clip, removed by the later pop-clip.
        self.clip(bounds);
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
        self.draw(image, &m, false);
    }
    fn fill_image_mask(
        &mut self,
        i: &Image,
        m: Matrix,
        _: &Colorspace,
        _: &[f32],
        _: f32,
        _: ColorParams,
    ) {
        self.draw(i, &m, true);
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

pub(crate) struct FigureIndex {
    has_images: bool,
    diagrams: Vec<crate::geometry::Rect>,
}

/// Gather paths on the same pass as the existing image search. For a
/// vector-only page, subsequent clicks need no display-list traversal.
pub(crate) fn figure_at(
    list: &DisplayList,
    bounds: Rect,
    point: Point,
    cache: &std::sync::OnceLock<FigureIndex>,
    text: Option<&crate::text::TextLayout>,
) -> Option<crate::engine::Figure> {
    use crate::engine::Figure;
    if cache.get().is_none_or(|i| i.has_images)
        && let Some(id) = find_image(list, bounds, point, Some(cache), text)
    {
        return Some(Figure::Image(id));
    }
    cache
        .get()?
        .diagrams
        .iter()
        .find(|r| r.contains(point))
        .copied()
        .map(Figure::Diagram)
}

pub(crate) fn hit(list: &DisplayList, bounds: Rect, point: Point) -> Option<ImageId> {
    find_image(list, bounds, point, None, None)
}

fn find_image(
    list: &DisplayList,
    bounds: Rect,
    point: Point,
    figures: Option<&std::sync::OnceLock<FigureIndex>>,
    text: Option<&crate::text::TextLayout>,
) -> Option<ImageId> {
    if !(0.0..bounds.width()).contains(&point.x) || !(0.0..bounds.height()).contains(&point.y) {
        return None;
    }
    let (x, y) = (point.x + bounds.x0, point.y + bounds.y0);
    let matrix = Matrix::new(4., 0., 0., 4., 0.5 - 4. * x, 0.5 - 4. * y);
    let inventory = run(
        list,
        Inventory {
            collect: true,
            drawing: figures
                .filter(|cache| cache.get().is_none())
                .map(|_| Default::default()),
            ..Default::default()
        },
        &Matrix::IDENTITY,
    )
    .ok()?;
    if let (Some(cache), Some(drawing)) = (figures, inventory.drawing) {
        let _ = cache.set(FigureIndex {
            has_images: !inventory.sources.is_empty(),
            diagrams: drawing.regions(bounds, text),
        });
    }
    let mut gap = None;
    for source in inventory.sources.into_iter().rev() {
        let id = source.id;
        if !source.bounds.contains(x, y) {
            continue;
        }
        let [a, b, c, d, e, f] = id.transform;
        let Some(inv) = Matrix::new(a, b, c, d, e, f).invert() else {
            continue;
        };
        let (u, v) = inv.transform_xy(x, y);
        if !(0.0..1.).contains(&u) || !(0.0..1.).contains(&v) {
            continue;
        }
        let probe = |level: u8, solid: bool| -> Option<[u8; 3]> {
            let mut pix = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, false).ok()?;
            pix.clear_with(255).ok()?;
            let device = Device::from_pixmap(&pix).ok()?;
            let mut color = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, false).ok()?;
            color.clear_with(i32::from(level)).ok()?;
            let mut replay = Replay::new(device, Vec::new());
            replay.probe = Some(Probe {
                id,
                color: Image::from_pixmap(&color).ok()?,
                level,
                solid,
                in_mask: source.in_mask,
                unpainted_mask: source.unpainted_mask,
                clip: if solid { source.clip } else { None },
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
            && (source.stencil || source.image.mask().is_some() || source.image.may_have_alpha())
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
) -> Result<(DisplayList, usize)> {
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
    let mut bytes = 0;
    for edit in edits {
        let index = edit.image.ordinal;
        let id = *inventory
            .images
            .get(index)
            .filter(|id| edit.image.matches(**id))
            .ok_or_else(mismatch)?;
        let source = inventory
            .sources
            .iter()
            .find(|s| s.id.matches(id))
            .ok_or_else(mismatch)?;
        let (image, clip) = (&source.image, &source.clip);
        if image.mask().is_some() != clip.is_some() {
            return Err(mismatch());
        }
        let image = detail::restore(image, id, edit.strength).map_err(engine)?;
        // Image::from_samples copies packed RGB and optional 8-bit coverage.
        bytes += image.width() as usize * image.height() as usize * 3;
        if let Some(mask) = image.mask() {
            bytes += mask.width() as usize * mask.height() as usize;
        }
        replacements.push(Replacement {
            id,
            image,
            clip: *clip,
        });
    }
    let replay = Replay::new(Device::recording(bounds).map_err(engine)?, replacements);
    let device = run(list, replay, &Matrix::IDENTITY)?.finish()?;
    Ok((device.finish_recording().map_err(engine)?, bytes))
}

struct Replacement {
    id: ImageId,
    image: Image,
    clip: Option<usize>,
}

struct Probe {
    id: ImageId,
    level: u8,
    in_mask: bool,
    unpainted_mask: bool,
    color: Image,
    solid: bool,
    clip: Option<usize>,
}

struct Replay {
    target: Device,
    inventory: Inventory,
    probe: Option<Probe>,
    /// When copying, preserve all graphics state, but paint only this draw
    /// (and the fill using its soft mask, when the draw defines a mask).
    isolate: Option<ImageId>,
    contents_only: bool,
    selected_mask: bool,
    mask_clip_depth: Option<usize>,
    clip_depth: usize,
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
            isolate: None,
            contents_only: false,
            selected_mask: false,
            mask_clip_depth: None,
            clip_depth: 0,
            edits,
            clip_count: 0,
            changed: 0,
            error: None,
        }
    }
    fn paints(&self) -> bool {
        if self.contents_only && self.inventory.annotations {
            return false;
        }
        self.isolate.is_none() || self.inventory.masks > 0 || self.mask_clip_depth.is_some()
    }

    fn paints_draw(&mut self, id: Option<ImageId>) -> bool {
        if id
            .zip(self.isolate)
            .is_some_and(|(id, target)| id.same_draw(target))
        {
            self.selected_mask = self.inventory.masks > 0;
            true
        } else {
            self.paints()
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
        let id = self.inventory.draw(image, &m, false);
        if !self.paints_draw(id) {
            return;
        }
        if let Some(id) = id {
            if let Some(probe) = &self.probe
                && probe.id.same_draw(id)
            {
                let result = (|| {
                    // Changing just the color does not change an alpha mask.
                    let mut coverage = if probe.in_mask && probe.level == 0 {
                        0.
                    } else {
                        alpha
                    };
                    if !probe.solid && image.may_have_alpha() {
                        let mut sample =
                            Pixmap::new_with_w_h(&Colorspace::device_rgb(), 1, 1, true)?;
                        sample.clear()?;
                        Device::from_pixmap(&sample)?.fill_image(image, &m, 1., cp)?;
                        coverage *= f32::from(sample.samples()[3]) / 255.;
                    }
                    if !probe.solid
                        && probe.unpainted_mask
                        && let Some(mask) = image.mask()
                    {
                        self.target.clip_image_mask(&mask, &m)?;
                        self.target.fill_image(&probe.color, &m, coverage, cp)?;
                        self.target.pop_clip()
                    } else {
                        self.target.fill_image(&probe.color, &m, coverage, cp)
                    }
                })();
                self.check(result);
                return;
            }
            if let Some(edit) = self.edits.iter().find(|e| {
                if self.isolate.is_some() {
                    // The original transform was verified before applying the
                    // crop and resolution transform for this isolated draw.
                    e.id.same_draw(id)
                } else {
                    e.id.matches(id)
                }
            }) {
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
        let id = self.inventory.draw(i, &m, true);
        if !self.paints_draw(id) {
            return;
        }
        if let Some(probe) = &self.probe
            && id.is_some_and(|id| probe.id.same_draw(id))
        {
            let alpha = if probe.in_mask && probe.level == 0 {
                0.
            } else {
                a
            };
            let result = if probe.solid {
                self.target.fill_image(&probe.color, &m, alpha, p)
            } else {
                let gray = f32::from(probe.level) / 255.;
                self.target
                    .fill_image_mask(i, &m, &Colorspace::device_rgb(), &[gray; 3], alpha, p)
            };
            self.check(result);
            return;
        }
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
        if !self.paints() {
            return;
        }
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
        if !self.paints() {
            return;
        }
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
        if !self.paints() {
            return;
        }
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
        if !self.paints() {
            return;
        }
        self.check(self.target.stroke_text(t, s, &m, cs, c, a, p));
    }
    fn ignore_text(&mut self, t: &Text, m: Matrix) {
        self.check(self.target.ignore_text(t, &m));
    }
    fn fill_shade(&mut self, s: &Shade, m: Matrix, a: f32, p: ColorParams) {
        if !self.paints() {
            return;
        }
        self.check(self.target.fill_shade(s, &m, a, p));
    }
    fn clip_path(&mut self, p: &Path, eo: bool, m: Matrix, _: Rect) {
        self.clip_depth += 1;
        self.check(self.target.clip_path(p, eo, &m));
    }
    fn clip_stroke_path(&mut self, p: &Path, s: &StrokeState, m: Matrix, _: Rect) {
        self.clip_depth += 1;
        self.check(self.target.clip_stroke_path(p, s, &m));
    }
    fn clip_image_mask(&mut self, i: &Image, m: Matrix, _: Rect) {
        self.clip_depth += 1;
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
        self.clip_depth += 1;
        self.check(self.target.clip_text(t, &m));
    }
    fn clip_stroke_text(&mut self, t: &Text, s: &StrokeState, m: Matrix, _: Rect) {
        self.clip_depth += 1;
        self.check(self.target.clip_stroke_text(t, s, &m));
    }
    fn pop_clip(&mut self) {
        if self.mask_clip_depth == Some(self.clip_depth) {
            self.mask_clip_depth = None;
        }
        self.clip_depth = self.clip_depth.saturating_sub(1);
        self.check(self.target.pop_clip());
    }
    fn begin_mask(&mut self, r: Rect, l: bool, cs: &Colorspace, c: &[f32], p: ColorParams) {
        self.inventory.masks += 1;
        self.check(self.target.begin_mask(r, l, cs, c, p));
    }
    fn end_mask(&mut self, f: &mupdf::Function) {
        self.inventory.end_mask(f);
        self.clip_depth += 1;
        if self.selected_mask && self.inventory.masks == 0 {
            self.selected_mask = false;
            self.mask_clip_depth = Some(self.clip_depth);
        }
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
        self.check(self.target.set_default_colorspaces(c));
    }
    fn render_flags(&mut self, s: DeviceFlag, c: DeviceFlag) {
        self.inventory.render_flags(s, c);
        self.check(self.target.render_flags(s, c));
    }
    fn begin_layer(&mut self, name: &str) {
        self.inventory.begin_layer(name);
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

/// Render the original page ink on white paper, without annotations,
/// form fields, viewer tints or a full-page intermediate bitmap.
pub(crate) fn diagram_pixels(
    list: &DisplayList,
    page: Rect,
    area: crate::geometry::Rect,
) -> Result<crate::engine::Bitmap> {
    let (w, h) = (area.width(), area.height());
    if !(area.x0 >= 0.
        && area.y0 >= 0.
        && area.x1 <= page.width()
        && area.y1 <= page.height()
        && w > 0.
        && h > 0.
        && w.is_finite()
        && h.is_finite())
    {
        return Err(mismatch());
    }
    let scale = (4096. / w.max(h)).min(3.);
    let width = (w * scale).ceil() as u32;
    let height = (h * scale).ceil() as u32;
    let transform = Matrix::new(
        scale,
        0.,
        0.,
        scale,
        -(page.x0 + area.x0) * scale,
        -(page.y0 + area.y0) * scale,
    );
    let mut dst = Pixmap::new_with_w_h(
        &Colorspace::device_rgb(),
        width as i32,
        height as i32,
        false,
    )
    .map_err(engine)?;
    dst.clear_with(255).map_err(engine)?;
    let mut replay = Replay::new(Device::from_pixmap(&dst).map_err(engine)?, Vec::new());
    replay.contents_only = true;
    drop(run(list, replay, &transform)?.finish()?);
    Ok(crate::mupdf_engine::rgb_to_rgba(&dst, width, height))
}

/// Replay only the selected draw, retaining its true clipping paths,
/// stencils, masks and group opacity. No other page text or grades are
/// rasterized into the result. The clipboard adds white paper at encoding.
pub(crate) fn pixels(
    list: &DisplayList,
    page: Rect,
    id: ImageId,
    strength: Option<super::Strength>,
) -> Result<crate::engine::Bitmap> {
    let inventory = run(
        list,
        Inventory {
            collect: true,
            ..Default::default()
        },
        &Matrix::IDENTITY,
    )?;
    let source = inventory
        .sources
        .into_iter()
        .find(|s| s.id.matches(id))
        .ok_or_else(mismatch)?;
    let mut edits = Vec::new();
    let mut native = id.size;
    if let Some(level) = strength {
        if !id.can_sharpen() || source.image.mask().is_some() != source.clip.is_some() {
            return Err(mismatch());
        }
        let image = detail::restore(&source.image, id, level).map_err(engine)?;
        native = (image.width(), image.height());
        edits.push(Replacement {
            id,
            image,
            clip: source.clip,
        });
    } else if source.unpainted_mask {
        // Some lists store the separate mask plane on the image without
        // ever issuing its clip. Supply it at draw time, once only.
        edits.push(Replacement {
            id,
            image: source.image,
            clip: None,
        });
    }
    let [a, b, c, d, e, f] = id.transform;
    let placed = Matrix::new(a, b, c, d, e, f);
    let inverse = placed.invert().ok_or_else(mismatch)?;
    let (across, down) = (a.hypot(b), c.hypot(d));
    // Preserve native rotated pixels when available. Small, scaled artwork
    // needs a higher-resolution replay, with the on-page aspect ratio.
    let (sx, sy) = if native.0 as f32 >= across && native.1 as f32 >= down {
        (native.0 as f32 / across, native.1 as f32 / down)
    } else {
        let scale = 2_f32
            .max(native.0 as f32 / across)
            .max(native.1 as f32 / down);
        (scale, scale)
    };
    let (a, b, c, d) = (a * sx, b * sx, c * sy, d * sy);
    let native = Matrix::new(a, b, c, d, -a.min(0.) - c.min(0.), -b.min(0.) - d.min(0.));
    let mut transform = inverse * native;
    let visible = source
        .bounds
        .intersect(&page)
        .transform(&transform)
        .intersect(&Rect::new(0., 0., a.abs() + c.abs(), b.abs() + d.abs()));
    if visible.is_empty() || !visible.width().is_finite() || !visible.height().is_finite() {
        return Err(mismatch());
    }
    transform.e -= visible.x0;
    transform.f -= visible.y0;
    // Keep the existing allocation budget for hostile or huge dimensions.
    let reduction = (48_000_000_f64 / (f64::from(visible.width()) * f64::from(visible.height())))
        .sqrt()
        .min(1.)
        .min(65536. / f64::from(visible.width().max(visible.height()))) as f32;
    transform.concat(Matrix::new_scale(reduction, reduction));
    let extent = |n: f32| {
        if reduction < 1. {
            (n * reduction).floor()
        } else {
            n.round()
        }
        .max(1.) as u32
    };
    let (width, height) = (extent(visible.width()), extent(visible.height()));
    if width.max(height) > 65536 || u64::from(width) * u64::from(height) > 48_000_000 {
        return Err(mismatch());
    }
    let mut dst =
        Pixmap::new_with_w_h(&Colorspace::device_rgb(), width as i32, height as i32, true)
            .map_err(engine)?;
    dst.clear().map_err(engine)?;
    let mut replay = Replay::new(Device::from_pixmap(&dst).map_err(engine)?, edits);
    replay.isolate = Some(id);
    drop(run(list, replay, &transform)?.finish()?);
    let mut pixels = dst.samples().to_vec();
    for rgba in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(rgba[3]).max(1);
        for c in &mut rgba[..3] {
            *c = ((u16::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    Ok(crate::engine::Bitmap {
        width,
        height,
        pixels,
    })
}
