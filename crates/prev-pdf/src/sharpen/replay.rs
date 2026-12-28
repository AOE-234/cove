//! Resolve visibility by asking MuPDF itself. For each candidate, draw one
//! pixel twice, changing just that image from black to white. A clipped,
//! masked or completely covered image can't affect the result. Replay in
//! original order also lets us replace just one draw for the screen.
use super::{Enhancement, Follow, ImageId, mismatch, restored};
use crate::engine::{Figure, Result};
use crate::geometry::Point;
pub(super) use inventory::images;
use inventory::{Inventory, sources};
use mupdf::{
    BlendMode, ColorParams, Colorspace, Device, DisplayList, Image, Matrix, NativeDevice, Path,
    Pixmap, Rect, Shade, StrokeState, Text,
    device::{DefaultColorspaces, DeviceFlags, Metatext, Structure},
    pdf::ImageUse,
};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

mod inventory;

// On-screen lists contain both page content and annotations. A color-space
// callback is not a boundary: Form XObjects also install and restore defaults.
// Mark the actual transition when recording. This layer exists ONLY in the
// in-memory display list, and is never written to the original or an export.
pub(crate) const ANNOTATIONS: &str = "\u{1f}Cove page annotations";

pub(crate) fn page_list(page: &mupdf::Page, bounds: Rect) -> Result<DisplayList> {
    let device = Device::recording(bounds)?;
    page.run_contents(&device, &Matrix::IDENTITY)?;
    device.begin_layer(ANNOTATIONS)?;
    page.run_annotations(&device, &Matrix::IDENTITY)?;
    page.run_widgets(&device, &Matrix::IDENTITY)?;
    device.end_layer()?;
    Ok(device.finish_recording()?)
}

pub(crate) fn follow(list: &DisplayList, id: ImageId, by: Follow) -> Option<ImageId> {
    let images = images(list).ok()?;
    let list = match id.kind {
        ImageUse::Picture => images.pictures,
        _ => images.others,
    };
    let place = |other: &ImageId| {
        let mut other = *other;
        other.ordinal = id.ordinal;
        other.matches(id)
    };
    match by {
        Follow::Order => list.get(id.ordinal).copied().filter(|other| {
            let mut moved = *other;
            moved.transform[4..].copy_from_slice(&id.transform[4..]);
            moved.matches(id)
        }),
        Follow::Place => {
            let mut found = list.into_iter().filter(place);
            let first = found.next()?;
            // Two pictures in one place cannot be told apart once one of
            // them may be gone. A mask drawn twice is the same mask.
            (id.kind != ImageUse::Picture || found.next().is_none()).then_some(first)
        }
    }
}

/// Everything that has to be sharpened along with one image, or every
/// picture on the page: scanners cut a page into strips, and a soft mask
/// draws the outline of the picture seen through it.
pub(crate) fn whole_figure(list: &DisplayList, id: Option<ImageId>) -> Result<Vec<ImageId>> {
    let sources = sources(list)?;
    let mut chosen: Vec<ImageId> = Vec::new();
    let plain: Vec<ImageId> = (sources.iter())
        .filter(|s| s.id.kind == ImageUse::Picture && s.image.mask().is_none())
        .map(|s| s.id)
        .collect();
    for source in &sources {
        match id {
            Some(id) if !source.id.same_draw(id) => continue,
            None if source.id.kind == ImageUse::Mask
                || source.id.size.0.min(source.id.size.1) < 16 =>
            {
                continue;
            }
            _ => {}
        }
        // The first strip of a scan brings all the others.
        let mut found = if chosen.iter().any(|c| c.matches(source.id)) {
            Vec::new()
        } else {
            restored::joined(&plain, source.id)
        };
        found.extend(&source.masks);
        for id in found {
            if !chosen.iter().any(|c| c.matches(id)) {
                chosen.push(id);
            }
        }
    }
    Ok(chosen)
}

pub(crate) struct FigureIndex {
    has_images: bool,
    diagrams: Vec<crate::geometry::Rect>,
}

/// Gather paths on the same pass as the image search. For a vector-only
/// page, subsequent clicks need no display-list traversal.
pub(crate) fn figure_at(
    list: &DisplayList,
    bounds: Rect,
    point: Point,
    cache: &OnceLock<FigureIndex>,
    text: Option<&crate::text::TextLayout>,
) -> Option<Figure> {
    if cache.get().is_none_or(|i| i.has_images)
        && let Some(id) = find_image(list, bounds, point, cache, text)
    {
        return Some(Figure::Image(id));
    }
    let diagrams = &cache.get()?.diagrams;
    let found = diagrams.iter().find(|area| area.contains(point))?;
    Some(Figure::Diagram(*found))
}

fn find_image(
    list: &DisplayList,
    bounds: Rect,
    point: Point,
    cache: &OnceLock<FigureIndex>,
    text: Option<&crate::text::TextLayout>,
) -> Option<ImageId> {
    if !(0.0..bounds.width()).contains(&point.x) || !(0.0..bounds.height()).contains(&point.y) {
        return None;
    }
    let (x, y) = (point.x + bounds.x0, point.y + bounds.y0);
    let matrix = Matrix::new(4., 0., 0., 4., 0.5 - 4. * x, 0.5 - 4. * y);
    let gather = Inventory {
        collect: true,
        drawing: cache.get().is_none().then(Default::default),
        ..Default::default()
    };
    let inventory = list.replay(gather, &Matrix::IDENTITY).ok()?;
    if let Some(drawing) = inventory.drawing {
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
                in_mask: source.id.kind == ImageUse::Mask,
                unpainted_mask: source.unpainted_mask,
                clip: if solid { source.clip } else { None },
            });
            drop(list.replay(replay, &matrix).ok()?.finish().ok()?);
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
    let replacements = replacements(list, edits, &AtomicBool::new(false))?;
    let bytes = replacements.iter().map(|r| r.bytes).sum();
    let replay = Replay::new(Device::recording(bounds)?, replacements);
    let device = list.replay(replay, &Matrix::IDENTITY)?.finish()?;
    Ok((device.finish_recording()?, bytes))
}

pub(super) struct Replacement {
    pub id: ImageId,
    pub image: Image,
    clip: Option<usize>,
    bytes: usize,
}

/// Restore everything `edits` name on one page.
pub(super) fn replacements(
    list: &DisplayList,
    edits: &[Enhancement],
    stop: &AtomicBool,
) -> Result<Vec<Replacement>> {
    // Locate the matching clip before recording. Replacing a neighbouring
    // stencil or another use of a shared mask changes unrelated artwork.
    let sources = sources(list)?;
    let mut found = Vec::with_capacity(edits.len());
    for edit in edits {
        let source = (sources.iter())
            .find(|s| s.id.matches(edit.image))
            .ok_or_else(mismatch)?;
        // Two different images can share a place inside one soft mask.
        if source.image.mask().is_some() != source.clip.is_some()
            || (sources.iter()).any(|s| {
                s.id.matches(source.id) && !restored::same_picture(&s.image, &source.image)
            })
        {
            return Err(mismatch());
        }
        found.push(source);
    }
    let parts: Vec<_> = (found.iter().zip(edits))
        .map(|(s, e)| restored::Part {
            id: s.id,
            image: &s.image,
            stencil: s.stencil,
            settings: e.settings,
        })
        .collect();
    let images = restored::restore(&parts, stop)?;
    Ok((found.iter().zip(images))
        .map(|(source, (image, bytes))| Replacement {
            id: source.id,
            image,
            clip: source.clip,
            bytes,
        })
        .collect())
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
    /// Which of `edits` have been drawn.
    changed: Vec<bool>,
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
            changed: vec![false; edits.len()],
            edits,
            clip_count: 0,
            error: None,
        }
    }
    /// The replacement for this draw.
    fn edit(&self, id: ImageId) -> Option<usize> {
        self.edits.iter().position(|e| {
            if self.isolate.is_some() {
                // The original transform was verified before applying the
                // crop and resolution transform for this isolated draw.
                e.id.same_draw(id)
            } else {
                e.id.matches(id)
            }
        })
    }
    fn paints(&self) -> bool {
        if self.contents_only && self.inventory.layers.contains(&true) {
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
            return Err(error.into());
        }
        if self.changed.contains(&false) {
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
            if let Some(n) = self.edit(id) {
                let edit = &self.edits[n];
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
                self.changed[n] = true;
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
        if let Some(n) = id.and_then(|id| self.edit(id)) {
            let image = self.edits[n].image.clone();
            self.changed[n] = true;
            self.check(self.target.fill_image_mask(&image, &m, cs, c, a, p));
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
        self.check(self.target.end_mask(f));
    }
    fn begin_group(&mut self, r: Rect, cs: &Colorspace, i: bool, k: bool, b: BlendMode, a: f32) {
        self.check(self.target.begin_group(r, cs, i, k, b, a));
    }
    fn end_group(&mut self) {
        self.check(self.target.end_group());
    }
    fn begin_tile(&mut self, r: Rect, v: Rect, x: f32, y: f32, m: Matrix, _: i32) {
        self.inventory.tiles += 1;
        self.check(self.target.begin_tile(r, v, x, y, &m));
    }
    fn end_tile(&mut self) {
        self.inventory.end_tile();
        self.check(self.target.end_tile());
    }
    fn set_default_colorspaces(&mut self, c: &DefaultColorspaces) {
        self.check(self.target.set_default_colorspaces(c));
    }
    fn render_flags(&mut self, s: DeviceFlags, c: DeviceFlags) {
        self.inventory.render_flags(s, c);
        self.check(self.target.render_flags(s, c));
    }
    fn begin_layer(&mut self, name: &str) {
        self.inventory.begin_layer(name);
        self.check(self.target.begin_layer(name));
    }
    fn end_layer(&mut self) {
        self.inventory.end_layer();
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
    )?;
    dst.clear_with(255)?;
    let mut replay = Replay::new(Device::from_pixmap(&dst)?, Vec::new());
    replay.contents_only = true;
    drop(list.replay(replay, &transform)?.finish()?);
    Ok(crate::mupdf_engine::rgb_to_rgba(&dst, width, height))
}

/// Replay only the selected draw, retaining its true clipping paths,
/// stencils, masks and group opacity. No other page text or grades are
/// rasterized into the result. The clipboard adds white paper at encoding.
pub(crate) fn pixels(
    list: &DisplayList,
    page: Rect,
    id: ImageId,
    changes: &[Enhancement],
) -> Result<crate::engine::Bitmap> {
    let source = (sources(list)?.into_iter())
        .find(|s| s.id.matches(id))
        .ok_or_else(mismatch)?;
    let mut edits = Vec::new();
    let mut native = id.size;
    if changes.iter().any(|e| e.image.matches(id)) {
        // Restore the whole figure as on the page, then keep what this
        // image and the masks over it need.
        let figure = whole_figure(list, Some(id))?;
        let changes: Vec<_> = (changes.iter().copied())
            .filter(|e| figure.iter().any(|f| f.matches(e.image)))
            .collect();
        for mut part in replacements(list, &changes, &AtomicBool::new(false))? {
            if part.id.matches(id) {
                native = (part.image.width(), part.image.height());
            } else if let Some(mask) = source.masks.iter().find(|m| m.matches(part.id)) {
                part.id = *mask;
            } else {
                continue;
            }
            edits.push(part);
        }
    } else if source.unpainted_mask {
        // Some lists store the separate mask plane on the image without
        // ever issuing its clip. Supply it at draw time, once only.
        edits.push(Replacement {
            id,
            image: source.image,
            clip: None,
            bytes: 0,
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
        Pixmap::new_with_w_h(&Colorspace::device_rgb(), width as i32, height as i32, true)?;
    dst.clear()?;
    let mut replay = Replay::new(Device::from_pixmap(&dst)?, edits);
    replay.isolate = Some(id);
    drop(list.replay(replay, &transform)?.finish()?);
    Ok(crate::mupdf_engine::premultiplied_to_rgba(
        &dst, width, height,
    ))
}
