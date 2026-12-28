//! The strip between two pages, measured across it and along it, and what of
//! it the pointer is on.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Axis {
    pub(super) strip: Rectangle,
    pub(super) vertical: bool,
}
impl Axis {
    pub(super) fn across(self, p: Point) -> f32 {
        if self.vertical {
            p.x - self.strip.x
        } else {
            p.y - self.strip.y
        }
    }
    pub(super) fn along(self, p: Point) -> f32 {
        if self.vertical {
            p.y - self.strip.y
        } else {
            p.x - self.strip.x
        }
    }
    pub(super) fn length(self) -> f32 {
        if self.vertical {
            self.strip.height
        } else {
            self.strip.width
        }
    }
    pub(super) fn rect(self, x: f32, y: f32, w: f32, h: f32) -> Rectangle {
        let (x, y, width, height) = if self.vertical {
            (x, y, w, h)
        } else {
            (y, x, h, w)
        };
        Rectangle {
            x: self.strip.x + x,
            y: self.strip.y + y,
            width,
            height,
        }
    }
    pub(super) fn hit(self, p: Point) -> Option<Hit> {
        let x = self.across(p);
        if !(0. ..self.length()).contains(&self.along(p))
            || !(-LANE..resize::HANDLE_WIDTH + LANE).contains(&x)
        {
            None
        } else if x < 0. {
            Some(Hit::Rail(0))
        } else if x >= resize::HANDLE_WIDTH {
            Some(Hit::Rail(1))
        } else {
            Some(Hit::Resize)
        }
    }
    pub(super) fn thumb(self, page: SplitPage) -> Option<Thumb> {
        let length = self.length() - 2. * PAD;
        if page.locked || page.extent <= 0. || length < 33. {
            return None;
        }
        let size = (length * page.height / (page.height + page.extent)).clamp(32., length - 1.);
        let travel = length - size;
        Some(Thumb {
            start: PAD + travel * (page.y / page.extent).clamp(0., 1.),
            size,
            travel,
        })
    }
}

pub(super) struct Thumb {
    pub(super) start: f32,
    pub(super) size: f32,
    pub(super) travel: f32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Resize,
    Rail(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_too_short_for_a_thumb_has_none() {
        let page = SplitPage {
            height: 300.,
            y: 0.,
            extent: 9000.,
            locked: false,
            request: None,
        };
        for (length, size) in [
            (44., None),
            (44.5, None),
            (45., Some(32.)),
            (400., Some(32.)),
        ] {
            let strip = Rectangle::new(Point::ORIGIN, Size::new(length, 8.));
            let axis = Axis {
                strip,
                vertical: false,
            };
            assert_eq!(axis.thumb(page).map(|thumb| thumb.size), size, "{length}");
        }
    }
}
