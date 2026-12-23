//! Placement of an image in its view: zoom, fit and centring, in logical
//! pixels. Zoom is displayed pixels per image pixel.

pub use prev_chrome::page_area::{
    ZOOM_STEP,
    photo::{MAX_ZOOM, MIN_ZOOM},
};
use prev_chrome::page_area::{center, margin_scale, photo::FIT_INSET};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// Fit in the view, never enlarging past actual size.
    Fit,
    /// Fill the view's width, enlarging if need be, as an agent asks.
    Width,
    Zoom(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

/// Where the image goes inside the scrollable content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub zoom: f32,
    /// Size of the scrollable content: the image, or the view if larger.
    pub content: (f32, f32),
    pub image: Rect,
}

pub fn resolve_zoom(fit: Fit, image: (f32, f32), view: (f32, f32)) -> f32 {
    let zoom = match fit {
        Fit::Fit => {
            let fit = (view.0 / image.0.max(1.0)).min(view.1 / image.1.max(1.0));
            fit.min(1.0)
        }
        Fit::Width => view.0 / image.0.max(1.0),
        Fit::Zoom(zoom) => zoom,
    };
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// `bottom` is the room kept clear under the photo for a Folder Bar there,
/// in place of the usual inset when it is larger.
fn below(bottom: f32) -> f32 {
    (bottom - FIT_INSET).max(0.)
}

pub(super) fn zoom_view(fit: Fit, view: (f32, f32), bottom: f32) -> (f32, f32) {
    if !matches!(fit, Fit::Zoom(_)) {
        (
            (view.0 - 2. * FIT_INSET).max(1.),
            (view.1 - 2. * FIT_INSET - below(bottom)).max(1.),
        )
    } else {
        view
    }
}

pub(super) fn placement(
    image: (f32, f32),
    viewport: (f32, f32),
    fit: Fit,
    svg: bool,
    bottom: f32,
) -> Placement {
    let zoom_view = zoom_view(fit, viewport, bottom);
    let zoom = if svg && fit == Fit::Fit {
        let window_fit = (zoom_view.0 / image.0.max(1.0)).min(zoom_view.1 / image.1.max(1.0));
        let long_side = image.0.max(image.1);
        let target = if long_side <= 128.0 {
            let integer_fit = window_fit.floor().max(1.0);
            (256.0 / long_side).floor().min(integer_fit).max(1.0)
        } else {
            window_fit
        };
        target.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        resolve_zoom(fit, image, zoom_view)
    };
    place_in_pane(image, zoom, viewport, fit, bottom)
}

// While an axis fits, sample the point at the scale where it first fills
// the pane. Past that edge a single large step agrees with many small ones.
pub(super) fn zoom_fraction(
    before: &Placement,
    (x, y, w, h): (f32, f32, f32, f32),
    anchor: (f32, f32),
    locked: Option<(f32, f32)>,
) -> (f32, f32) {
    let mut point =
        locked.unwrap_or_else(|| image_fraction_unclamped(before, x + anchor.0, y + anchor.1));
    let edge = 2. * FIT_INSET;
    let width = (w - edge).max(1.);
    if before.content.0 <= w + 0.01 {
        point.0 = (anchor.0 - FIT_INSET) / width;
    }
    if before.content.1 <= h + 0.01 {
        // Once wider than Fit Width, vertical margins scale with width too.
        let ratio = before.image.width / before.image.height.max(0.001);
        let height = (h - edge).min(h / (1. + edge * ratio / width)).max(1.);
        point.1 = 0.5 + (anchor.1 - h / 2.) / height;
    }
    point
}

pub(super) fn place_in_pane(
    image: (f32, f32),
    zoom: f32,
    mut view: (f32, f32),
    fit: Fit,
    bottom: f32,
) -> Placement {
    let available = view.0 - 2. * FIT_INSET;
    let scale = if matches!(fit, Fit::Zoom(_)) && available >= 1. {
        margin_scale(image.0 * zoom / available)
    } else {
        1.
    };
    view.0 *= scale;
    let bottom = below(bottom);
    view.1 = (view.1 - bottom).max(image.1 * zoom + 2. * FIT_INSET * scale);
    let mut placement = place(image, zoom, view);
    placement.content.1 += bottom;
    placement
}

pub fn place(image: (f32, f32), zoom: f32, view: (f32, f32)) -> Placement {
    let (width, height) = (image.0 * zoom, image.1 * zoom);
    let content = (width.max(view.0), height.max(view.1));
    Placement {
        zoom,
        content,
        image: Rect {
            x: center(content.0, width),
            y: center(content.1, height),
            width,
            height,
        },
    }
}

/// The point of the image under `(x, y)` in content space, as fractions of
/// the image size, for keeping it in place while zooming.
pub fn image_fraction(placement: &Placement, x: f32, y: f32) -> (f32, f32) {
    let image = placement.image;
    (
        ((x - image.x) / image.width.max(1.0)).clamp(0.0, 1.0),
        ((y - image.y) / image.height.max(1.0)).clamp(0.0, 1.0),
    )
}

/// Like `image_fraction`, without clamping to `0.0..=1.0`, so zooming with
/// the pointer outside the image edge scales smoothly around the cursor
/// rather than pulling the image edge onto it.
pub fn image_fraction_unclamped(placement: &Placement, x: f32, y: f32) -> (f32, f32) {
    let image = placement.image;
    (
        (x - image.x) / image.width.max(1.0),
        (y - image.y) / image.height.max(1.0),
    )
}

pub fn fraction_to_content(placement: &Placement, fraction: (f32, f32)) -> (f32, f32) {
    let image = placement.image;
    (
        image.x + fraction.0 * image.width,
        image.y + fraction.1 * image.height,
    )
}

/// The power of two to divide the image by for display: the largest that
/// still has at least as many pixels as the screen shows, so downscaling
/// happens once with a good filter instead of per frame on the GPU.
pub fn downscale_level(image_width: u32, displayed_device_width: f32) -> u32 {
    let mut level = 1;
    while level < 64 && (image_width / (level * 2)) as f32 >= displayed_device_width {
        level *= 2;
    }
    level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_enlarges() {
        assert_eq!(resolve_zoom(Fit::Fit, (100.0, 50.0), (800.0, 600.0)), 1.0);
        assert_eq!(resolve_zoom(Fit::Fit, (1600.0, 600.0), (800.0, 600.0)), 0.5);
        assert_eq!(resolve_zoom(Fit::Fit, (800.0, 1200.0), (800.0, 600.0)), 0.5);
        assert_eq!(
            resolve_zoom(Fit::Width, (400.0, 1200.0), (800.0, 600.0)),
            2.0
        );
        assert_eq!(
            resolve_zoom(Fit::Zoom(1000.0), (10.0, 10.0), (800.0, 600.0)),
            MAX_ZOOM
        );
    }

    #[test]
    fn small_images_are_centred_large_ones_scroll() {
        let small = place((100.0, 50.0), 1.0, (800.0, 600.0));
        assert_eq!(small.content, (800.0, 600.0));
        assert_eq!(
            small.image,
            Rect {
                x: 350.0,
                y: 275.0,
                width: 100.0,
                height: 50.0
            }
        );
        let large = place((1000.0, 500.0), 2.0, (800.0, 600.0));
        assert_eq!(large.content, (2000.0, 1000.0));
        assert_eq!((large.image.x, large.image.y), (0.0, 0.0));
    }

    #[test]
    fn tall_photo_has_space_at_both_scroll_limits() {
        for (fit, bottom) in [Fit::Fit, Fit::Width, Fit::Zoom(2.)]
            .into_iter()
            .flat_map(|fit| [(fit, 0.), (fit, 48.)])
        {
            let size = (400., 1200.);
            let pane = (800., 600.);
            let zoom = resolve_zoom(fit, size, zoom_view(fit, pane, bottom));
            let p = place_in_pane(size, zoom, pane, fit, bottom);
            assert!(p.image.y >= 24.);
            let under = p.content.1 - p.image.height - p.image.y;
            assert!(
                (under - p.image.y - below(bottom)).abs() < 0.001,
                "{fit:?} {bottom}"
            );
            if fit == Fit::Fit {
                assert!(p.image.y + p.image.height <= pane.1 - bottom.max(24.) + 0.001);
            }
        }
    }

    #[test]
    fn fractions_round_trip() {
        let placement = place((400.0, 200.0), 2.0, (500.0, 500.0));
        let fraction = image_fraction(&placement, 200.0, 250.0);
        assert_eq!(fraction, (0.25, 0.5));
        let (x, y) = fraction_to_content(&placement, fraction);
        assert!((x - 200.0).abs() < 0.01 && (y - 250.0).abs() < 0.01);
    }

    #[test]
    fn downscale_levels() {
        assert_eq!(downscale_level(6000, 6000.0), 1);
        assert_eq!(downscale_level(6000, 2000.0), 2);
        assert_eq!(downscale_level(6000, 1400.0), 4);
        assert_eq!(downscale_level(6000, 1.0), 64);
    }
}
