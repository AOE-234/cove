//! Reading positions measured from the rendered Markdown blocks.

use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::widget::Id;
use iced::{Rectangle, Vector};

#[derive(Debug, Clone, Default)]
pub struct Geometry {
    pub viewport: f32,
    pub extent: f32,
    pub y: f32,
    pub blocks: Vec<Option<(f32, f32)>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    pub block: Option<(usize, f32)>,
    fraction: f32,
}

impl Geometry {
    /// Leave the same space above headings reached by a link or the outline.
    pub fn heading_y(&self, index: usize) -> Option<f32> {
        let (top, _) = self.blocks.get(index).copied().flatten()?;
        Some((top - 24.).clamp(0., self.extent.max(0.)))
    }

    pub fn anchor(&self) -> Anchor {
        let block = self.blocks.iter().enumerate().find_map(|(i, bounds)| {
            let (top, height) = (*bounds)?;
            (top + height > self.y).then(|| (i, (self.y - top) / height.max(1.)))
        });
        Anchor {
            block,
            fraction: if self.extent > 0. {
                self.y / self.extent
            } else {
                0.
            },
        }
    }

    pub fn restore(&self, anchor: Anchor) -> f32 {
        if let Some((i, fraction)) = anchor.block
            && let Some(Some((top, height))) = self.blocks.get(i)
        {
            return (top + fraction * height.max(1.)).clamp(0., self.extent);
        }
        (anchor.fraction * self.extent).clamp(0., self.extent)
    }
}

impl Anchor {
    pub fn after_reload(
        mut self,
        old: Option<&str>,
        key: impl Fn(usize) -> Option<String>,
    ) -> Self {
        if let Some((i, fraction)) = self.block {
            // An insertion can move the same block to a different index.
            self.block = old.and_then(|old| {
                if key(i).as_deref() == Some(old) {
                    return Some((i, fraction));
                }
                let candidate = (0..)
                    .map_while(|index| key(index).map(|key| (index, key)))
                    .filter(|(_, key)| key == old)
                    .min_by_key(|(index, _)| index.abs_diff(i));
                candidate.map(|(index, _)| (index, fraction))
            });
        }
        self
    }
}

pub struct Measure {
    scroll: Id,
    ids: std::collections::HashMap<Id, usize>,
    geometry: Geometry,
    origin: f32,
    in_document: bool,
}

impl Measure {
    pub fn new(scroll: Id, blocks: &[Id]) -> Self {
        Self {
            scroll,
            ids: blocks
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect(),
            geometry: Geometry {
                blocks: vec![None; blocks.len()],
                ..Geometry::default()
            },
            origin: 0.,
            in_document: false,
        }
    }
}

impl Operation<Geometry> for Measure {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Geometry>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        if id == Some(&self.scroll) {
            self.in_document = true;
            self.origin = content.y;
            self.geometry.viewport = bounds.height;
            self.geometry.extent = (content.height - bounds.height).max(0.);
            self.geometry.y = translation.y;
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if self.in_document
            && let Some(i) = id.and_then(|id| self.ids.get(id))
        {
            self.geometry.blocks[*i] = Some((bounds.y - self.origin, bounds.height));
        }
    }

    fn finish(&self) -> Outcome<Geometry> {
        Outcome::Some(self.geometry.clone())
    }
}
