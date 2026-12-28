//! Everything the page draws that is or holds an image, in drawing order.
use super::{ANNOTATIONS, ImageId};
use crate::engine::Result;
use mupdf::{
    ColorParams, Colorspace, DisplayList, Image, Matrix, NativeDevice, Path, Rect, StrokeState,
    Text, device::DeviceFlags, pdf::ImageUse,
};

pub(super) struct Source {
    pub id: ImageId,
    pub image: Image,
    pub clip: Option<usize>,
    pub unpainted_mask: bool,
    pub bounds: Rect,
    pub stencil: bool,
    /// Images inside the soft masks this one is seen through.
    pub masks: Vec<ImageId>,
}

/// Every image the page draws.
#[derive(Default)]
pub(in crate::sharpen) struct Images {
    pub pictures: Vec<ImageId>,
    /// Stencils, and images inside soft masks.
    pub others: Vec<ImageId>,
}

impl Images {
    pub fn resized(&mut self, id: ImageId, size: (u32, u32)) {
        for other in self.pictures.iter_mut().chain(&mut self.others) {
            if other.matches(id) {
                other.size = size;
            }
        }
    }

    pub fn matches(&self, other: &Self) -> bool {
        let same = |a: &[ImageId], b: &[ImageId]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.matches(*b))
        };
        same(&self.pictures, &other.pictures) && same(&self.others, &other.others)
    }
}

#[derive(Default)]
pub(super) struct Inventory {
    pub images: Images,
    pub collect: bool,
    pub sources: Vec<Source>,
    pub drawing: Option<crate::sharpen::diagram::Drawing>,
    pub clips: Vec<Rect>,
    pub image_clips: Vec<(usize, Image)>,
    pub clip_count: usize,
    pub last_mask: Option<(Image, Matrix)>,
    pub layers: Vec<bool>,
    pub masks: usize,
    /// Images of each soft mask being recorded, and of those in force, with
    /// the clip that ends them.
    pub open_masks: Vec<Vec<ImageId>>,
    pub seen_through: Vec<(usize, Vec<ImageId>)>,
    pub tiles: usize,
}

impl Inventory {
    pub fn draw(&mut self, image: &Image, m: &Matrix, stencil: bool) -> Option<ImageId> {
        if self.layers.contains(&true) || self.tiles != 0 {
            return None;
        }
        let (kind, list) = if self.masks > 0 {
            (ImageUse::Mask, &mut self.images.others)
        } else if stencil {
            (ImageUse::Stencil, &mut self.images.others)
        } else {
            (ImageUse::Picture, &mut self.images.pictures)
        };
        let id = ImageId::new(kind, list.len(), image, m);
        list.push(id);
        if let Some(mask) = self.open_masks.last_mut() {
            mask.push(id);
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
                stencil,
                masks: (self.seen_through.iter())
                    .flat_map(|(_, images)| images.iter().copied())
                    .collect(),
            });
        }
        Some(id)
    }

    fn clip(&mut self, bounds: Rect) {
        let bounds = bounds.intersect(self.clips.last().unwrap_or(&Rect::INF));
        self.clips.push(bounds);
    }

    fn path(&mut self, path: &Path, matrix: Matrix, alpha: f32, stroke: Option<f32>) {
        if !self.layers.contains(&true)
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
        self.layers.push(name == ANNOTATIONS);
    }
    fn end_layer(&mut self) {
        self.layers.pop();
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
        while self
            .image_clips
            .last()
            .is_some_and(|(depth, _)| *depth == self.clips.len())
        {
            self.image_clips.pop();
        }
        while self
            .seen_through
            .last()
            .is_some_and(|(depth, _)| *depth == self.clips.len())
        {
            self.seen_through.pop();
        }
        self.clips.pop();
        self.last_mask = None;
    }
    fn begin_mask(&mut self, bounds: Rect, _: bool, _: &Colorspace, _: &[f32], _: ColorParams) {
        self.masks += 1;
        // End-mask leaves a clip, removed by the later pop-clip.
        self.clip(bounds);
        self.open_masks.push(Vec::new());
    }
    fn end_mask(&mut self, _: &mupdf::Function) {
        self.masks = self.masks.saturating_sub(1);
        let images = self.open_masks.pop().unwrap_or_default();
        self.seen_through.push((self.clips.len(), images));
    }
    fn begin_tile(&mut self, _: Rect, _: Rect, _: f32, _: f32, _: Matrix, _: i32) {
        self.tiles += 1;
    }
    fn end_tile(&mut self) {
        self.tiles = self.tiles.saturating_sub(1);
    }
    fn render_flags(&mut self, set: DeviceFlags, clear: DeviceFlags) {
        // A pattern that fits within one cell is painted directly. Like
        // repeated tiles, its images belong to the pattern, not the page
        // or a form traversed by the image writer. Patterns can nest.
        if set.pattern_content() {
            self.tiles += 1;
        }
        if clear.pattern_content() {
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

pub(in crate::sharpen) fn images(list: &DisplayList) -> Result<Images> {
    Ok(list.replay(Inventory::default(), &Matrix::IDENTITY)?.images)
}

pub(super) fn sources(list: &DisplayList) -> Result<Vec<Source>> {
    let inventory = Inventory {
        collect: true,
        ..Default::default()
    };
    Ok(list.replay(inventory, &Matrix::IDENTITY)?.sources)
}

#[test]
fn one_clip_releases_all_its_masks() {
    let mut inventory = Inventory::default();
    inventory.clip(Rect::INF);
    inventory
        .seen_through
        .extend([(1, Vec::new()), (1, Vec::new())]);
    inventory.pop_clip();
    assert!(inventory.seen_through.is_empty());
}

#[test]
fn image_after_nested_annotation_layers_is_page_content() {
    let bytes = Image::deflate(&[0, 42]).unwrap();
    let image = Image::packed(1, 1, 1, &bytes, None).unwrap();
    let mut inventory = Inventory::default();
    inventory.begin_layer(ANNOTATIONS);
    inventory.begin_layer("stamp");
    inventory.end_layer();
    assert!(inventory.draw(&image, &Matrix::IDENTITY, false).is_none());
    inventory.end_layer();
    assert!(inventory.draw(&image, &Matrix::IDENTITY, false).is_some());
}
