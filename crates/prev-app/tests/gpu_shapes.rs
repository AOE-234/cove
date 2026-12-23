//! Shapes (a pen stroke, a tab's cross) are drawn smooth on a picture just
//! large enough for them, then laid over the window. How large it had to be
//! must not change a single pixel.
#[path = "../../test_rng.rs"]
mod test_rng;

use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{Indexed, Mesh, Renderer as _, SolidVertex2D};
use iced::advanced::{Renderer as _, renderer::Headless};
use iced::{Color, Font, Pixels, Point, Rectangle, Renderer, Size, Transformation, Vector};
use test_rng::Rng;

const WINDOW: Size = Size::new(420., 300.);

fn part(rng: &mut Rng) -> f32 {
    rng.usize(1 << 20) as f32 / (1 << 20) as f32
}

fn spot(rng: &mut Rng) -> Point {
    Point::new(part(rng) * WINDOW.width, part(rng) * WINDOW.height)
}

/// A star with thin points, drawn only where `clip` is.
fn star(rng: &mut Rng, at: Point, radius: f32, clip: Rectangle, color: Color) -> Mesh {
    let point = |x, y| SolidVertex2D {
        position: [x, y],
        color: color::pack(color),
    };
    let corners = 9 + rng.usize(8) as u32;
    let rim = (0..corners).map(|corner| {
        let angle = corner as f32 / corners as f32 * std::f32::consts::TAU;
        let reach = radius * (0.25 + 0.75 * part(rng));
        point(at.x + reach * angle.cos(), at.y + reach * angle.sin())
    });
    Mesh::Solid {
        buffers: Indexed {
            vertices: std::iter::once(point(at.x, at.y)).chain(rim).collect(),
            indices: (0..corners)
                .flat_map(|corner| [0, corner + 1, (corner + 1) % corners + 1])
                .collect(),
        },
        transformation: Transformation::IDENTITY,
        clip_bounds: clip,
    }
}

fn some_star(rng: &mut Rng) -> Mesh {
    let (at, radius) = (spot(rng), 3. + part(rng) * 90.);
    let clip = Rectangle::new(
        at - Vector::new(radius, radius * part(rng)),
        Size::new(2. * radius, 2. * radius),
    );
    let color = Color::from_rgba(part(rng), part(rng), part(rng), 0.2 + 0.8 * part(rng));
    star(rng, at, radius, clip, color)
}

#[test]
fn a_shape_looks_the_same_whatever_is_drawn_with_it() {
    let mut renderer =
        iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("wgpu")))
            .expect("a graphics card, or Windows' stand-in for one");
    let whole = Rectangle::with_size(WINDOW);
    let mut seen = 0;
    for round in 0..32 {
        let rng = &mut Rng::new(round);
        let scale = [1., 1.25, 1.5, 2.][round as usize % 4];
        let layers: Vec<_> = (0..1 + rng.usize(3))
            .map(|_| {
                let size = Size::new(60. + part(rng) * 260., 50. + part(rng) * 200.);
                let pane = Rectangle::new(Point::new(part(rng) * 200., part(rng) * 140.), size);
                let stars: Vec<_> = (0..1 + rng.usize(4)).map(|_| some_star(rng)).collect();
                (pane, stars)
            })
            .collect();
        // Nothing to see, all over the window.
        let clear = star(rng, whole.center(), 500., whole, Color::TRANSPARENT);
        let mut draw = |with: Option<&Mesh>| {
            renderer.reset(whole);
            for (pane, stars) in &layers {
                renderer.with_layer(*pane, |renderer| {
                    for shape in stars.iter().chain(with) {
                        renderer.draw_mesh(shape.clone());
                    }
                });
            }
            let size = WINDOW * scale;
            let size = Size::new(size.width as u32, size.height as u32);
            renderer.screenshot(size, scale, Color::WHITE)
        };
        let alone = draw(None);
        let joined = draw(Some(&clear));
        assert_eq!(alone.len(), joined.len());
        let apart = alone.iter().zip(&joined).map(|(a, b)| a.abs_diff(*b));
        let most = apart.clone().max().unwrap_or(0);
        let count = apart.filter(|by| *by > 0).count();
        // Windows' software drawing rounds an edge by where its picture starts,
        // which now and then moves one of a pixel's four samples across it.
        assert!(
            most <= 2 || most < 64 && count < 24,
            "round {round}: {count} values differ, by {most} at most",
        );
        seen += usize::from(alone.iter().any(|part| *part != 255));
    }
    assert!(seen > 24, "only {seen} rounds drew anything");
}
