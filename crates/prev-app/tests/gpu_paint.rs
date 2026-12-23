//! A page's tiles and the boxes of the interface fill the window, so they
//! are drawn in the cheapest way that gives the very same picture.
#[path = "../../test_rng.rs"]
mod test_rng;

use iced::advanced::Renderer as _;
use iced::advanced::image::{FilterMethod, Handle, Image, Renderer as _};
use iced::advanced::renderer::{Headless, Quad};
use iced::{Border, Color, Font, Pixels, Point, Rectangle, Renderer, Size};
use test_rng::Rng;

const WINDOW: Size = Size::new(420., 300.);

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("wgpu")))
        .expect("a graphics card, or Windows' stand-in for one")
}

fn part(rng: &mut Rng) -> f32 {
    rng.usize(1 << 20) as f32 / (1 << 20) as f32
}

/// A picture without two like neighbours, in Rgba.
fn noise(rng: &mut Rng, side: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for _ in 0..side * side {
        pixels.extend([
            rng.usize(256) as u8,
            rng.usize(256) as u8,
            rng.usize(256) as u8,
            255,
        ]);
    }
    pixels
}

#[test]
fn a_picture_drawn_pixel_for_pixel_is_the_picture() {
    let mut renderer = renderer();
    let rng = &mut Rng::new(7);
    for (scale, side) in [(1., 64), (1.5, 96), (2., 200)] {
        let picture = noise(rng, side);
        let handle = Handle::from_rgba(side, side, picture.clone());
        // On a whole pixel of the screen, as a page's tiles are.
        let at = Point::new(30. / scale, 21. / scale);
        let place = Rectangle::new(at, Size::new(side as f32 / scale, side as f32 / scale));
        renderer.reset(Rectangle::with_size(WINDOW));
        let image = Image::new(handle).filter_method(FilterMethod::Linear);
        renderer.draw_image(image, place, Rectangle::with_size(WINDOW));
        let size = Size::new(
            (WINDOW.width * scale) as u32,
            (WINDOW.height * scale) as u32,
        );
        let shown = renderer.screenshot(size, scale, Color::WHITE);
        for row in 0..side as usize {
            let from = ((row + 21) * size.width as usize + 30) * 4;
            let row = row * side as usize * 4;
            let length = side as usize * 4;
            assert!(
                shown[from..from + length] == picture[row..row + length],
                "row {row} at {scale} differs"
            );
        }
    }
}

/// Cove copies a picture's own pixels where they fall on the screen's, and
/// filters it anywhere else. A picture after a filtered one is filtered too,
/// which shows whether the two ever differ.
#[test]
fn a_picture_looks_the_same_copied_or_filtered() {
    let mut renderer = renderer();
    let whole = Rectangle::with_size(WINDOW);
    let rng = &mut Rng::new(11);
    let speck = Handle::from_rgba(2, 2, vec![0; 16]);
    for round in 0..240 {
        let scale = [1., 1.25, 1.5, 2.][round % 4];
        let side = 16 + rng.usize(80) as u32;
        let handle = Handle::from_rgba(side, side, noise(rng, side));
        // Mostly as big as its own pixels, on a whole one of the screen's or
        // between two, and cut by what it scrolls in.
        let snapped = |to: f32| (to * scale).round() / scale;
        let mut at = Point::new(part(rng) * 300. - 20., part(rng) * 200. - 20.);
        if rng.usize(3) > 0 {
            at = Point::new(snapped(at.x), snapped(at.y));
        }
        let mut length = side as f32 / scale;
        if rng.usize(5) == 0 {
            length += part(rng);
        }
        let place = Rectangle::new(at, Size::new(length, length));
        // Half of them inside the picture, which cuts all four of its edges.
        let mut seen = Rectangle::new(
            Point::new(part(rng) * 200., part(rng) * 100.),
            Size::new(20. + part(rng) * 200., 20. + part(rng) * 180.),
        );
        if rng.usize(2) == 0 {
            seen = place.shrink(length * (0.05 + part(rng) * 0.4));
        }
        if rng.usize(2) == 0 {
            seen = Rectangle::new(
                Point::new(snapped(seen.x), snapped(seen.y)),
                Size::new(snapped(seen.width), snapped(seen.height)),
            );
        }
        let size = Size::new(
            (WINDOW.width * scale) as u32,
            (WINDOW.height * scale) as u32,
        );
        let snap = rng.usize(2) == 0;
        let mut draw = |after_a_filtered_one: bool| {
            renderer.reset(whole);
            if after_a_filtered_one {
                let place = Rectangle::new(Point::ORIGIN, Size::new(9., 9.));
                renderer.draw_image(Image::new(speck.clone()), place, whole);
            }
            let image = Image::new(handle.clone())
                .filter_method(FilterMethod::Linear)
                .snap(snap);
            renderer.draw_image(image, place, seen);
            renderer.screenshot(size, scale, Color::WHITE)
        };
        let (copied, filtered) = (draw(false), draw(true));
        let apart = copied
            .iter()
            .zip(&filtered)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(
            apart <= Some(2),
            "round {round} at {scale}: {place:?} in {seen:?} is {apart:?} apart"
        );
    }
}

/// Most of a large box is filled without working out how far its edges are,
/// so its colour must still reach its border, and its border the box's edge.
#[test]
fn a_box_is_its_colour_up_to_its_border() {
    let mut renderer = renderer();
    let rng = &mut Rng::new(5);
    for round in 0..48 {
        let scale = [1., 1.25, 1.5, 2.][round % 4];
        // Everything in the screen's own pixels.
        let [left, top] = [60, 60].map(|most| (3 + rng.usize(most)) as f32);
        let [width, height] = [300, 200].map(|most| (2 + rng.usize(most)) as f32);
        let border = [0., 1., 2., 9.][rng.usize(4)];
        let radius = [0., 12., 60.][rng.usize(3)];
        let [fill, edge] = [(); 2].map(|()| [(); 3].map(|()| rng.usize(256) as u8));
        let color = |[r, g, b]: [u8; 3]| Color::from_rgb8(r, g, b);
        renderer.reset(Rectangle::with_size(WINDOW));
        let quad = Quad {
            bounds: Rectangle::new(
                Point::new(left / scale, top / scale),
                Size::new(width / scale, height / scale),
            ),
            border: Border {
                color: color(edge),
                width: border / scale,
                radius: (radius / scale).into(),
            },
            snap: true,
            ..Quad::default()
        };
        renderer.fill_quad(quad, color(fill));
        let size = Size::new(
            (WINDOW.width * scale) as u32,
            (WINDOW.height * scale) as u32,
        );
        let shown = renderer.screenshot(size, scale, Color::WHITE);
        for (at, pixel) in shown.as_chunks::<4>().0.iter().enumerate() {
            let x = (at % size.width as usize) as f32 + 0.5;
            let y = (at / size.width as usize) as f32 + 0.5;
            // How far inside the box, from the nearer side of each two.
            let across = (x - left).min(left + width - x);
            let down = (y - top).min(top + height - y);
            let round_corner = radius.min(width / 2.).min(height / 2.);
            if across <= round_corner && down <= round_corner && across.min(down) > 0. {
                continue;
            }
            let wanted = match across.min(down) {
                depth if depth < 0. => [255; 3],
                depth if depth < border => edge,
                _ => fill,
            };
            assert!(
                pixel.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1),
                "round {round} at {scale}: {pixel:?} for {wanted:?} at {x}, {y} in {quad:?}"
            );
        }
    }
}
