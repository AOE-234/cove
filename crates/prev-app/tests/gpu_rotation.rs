//! Draw through the same image path as Photo, without a window or a software fallback.
use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::{Renderer as _, renderer::Headless};
use iced::{Color, Font, Pixels, Point, Radians, Rectangle, Renderer, Size, wgpu};
use image::{Rgba, RgbaImage, imageops};

#[test]
fn metal_matches_software_at_each_quarter_turn() {
    // Headless wgpu uses the environment or PRIMARY. Require Metal as the only
    // available backend, even when the caller has set WGPU_BACKEND.
    let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY);
    assert_eq!(
        wgpu::Instance::enabled_backend_features() & backends,
        wgpu::Backends::METAL
    );
    let [mut software, mut metal] = ["tiny-skia", "wgpu"].map(|backend| {
        let renderer = iced::futures::executor::block_on(Renderer::new(
            Font::DEFAULT,
            Pixels(16.),
            Some(backend),
        ))
        .expect(backend);
        assert_eq!(renderer.name(), backend);
        renderer
    });

    let frame = Rectangle::with_size(Size::new(180., 160.));
    for (w, h, scale) in [(120, 80, 1), (80, 120, 1), (120, 80, 18), (80, 120, 18)] {
        let mut picture = RgbaImage::from_fn(w, h, |x, y| {
            Rgba(match (x < w / 2, y < h / 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 0, 255],
            })
        });
        // A small picture fits in one square atlas, where the old shader
        // also passed. Force a tiled upload too, at the same display size.
        let source = imageops::resize(
            &picture,
            w * scale,
            h * scale,
            imageops::FilterType::Nearest,
        );
        let handle = Handle::from_rgba(source.width(), source.height(), source.into_raw());
        let _allocation = metal.load_image(&handle).unwrap();
        let bounds = Rectangle::new(
            Point::new(90. - w as f32 / 2., 80. - h as f32 / 2.),
            Size::new(w as f32, h as f32),
        );
        if w == 120 {
            // Halfway round, a corner can reach a pane that the unturned
            // bounds miss, or stick out even if those bounds fit.
            for (top, height, yellow) in [(35., 90., false), (130., 30., true)] {
                let pane = Rectangle::new(Point::new(0., top), Size::new(180., height));
                for renderer in [&mut software, &mut metal] {
                    renderer.reset(frame);
                    renderer.with_layer(pane, |renderer| {
                        let image = Image::new(handle.clone())
                            .rotation(Radians(std::f32::consts::FRAC_PI_4));
                        renderer.draw_image(image, bounds, pane);
                    });
                    let actual = renderer.screenshot(Size::new(180, 160), 1., Color::BLACK);
                    let i = 4 * (135 * 180 + 110);
                    assert_eq!(
                        &actual[i..i + 3],
                        if yellow { &[255, 255, 0] } else { &[0, 0, 0] },
                        "{} at {scale}×, pane {pane:?}",
                        renderer.name()
                    );
                }
            }
        }
        for turn in 0..4 {
            // Independently turn the pixels, including the swap of width and height.
            let mut expected = RgbaImage::from_pixel(180, 160, Rgba([0, 0, 0, 255]));
            imageops::replace(
                &mut expected,
                &picture,
                (180 - picture.width() as i64) / 2,
                (160 - picture.height() as i64) / 2,
            );
            for renderer in [&mut software, &mut metal] {
                renderer.reset(frame);
                let image = Image::new(handle.clone())
                    .rotation(Radians(turn as f32 * std::f32::consts::FRAC_PI_2));
                renderer.draw_image(image, bounds, frame);
                let actual = renderer.screenshot(Size::new(180, 160), 1., Color::BLACK);
                assert_eq!(actual.len(), expected.len());
                for ((x, y, pixel), drawn) in
                    expected.enumerate_pixels().zip(actual.as_chunks::<4>().0)
                {
                    assert!(
                        drawn.iter().zip(pixel.0).all(|(&a, b)| a.abs_diff(b) <= 1),
                        "{} {w}×{h} at {scale}× turn {turn} at ({x},{y}): {drawn:?}, expected {pixel:?}",
                        renderer.name()
                    );
                }
            }
            picture = imageops::rotate90(&picture);
        }
    }
}

#[test]
fn metal_keeps_ink_at_the_pointer_through_clip_and_resize() {
    use iced::advanced::graphics::geometry::Renderer as _;
    use iced::widget::canvas::{Frame, Path, Stroke};
    let mut renderer =
        iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("wgpu")))
            .unwrap();
    assert_eq!(renderer.name(), "wgpu");
    let size = Size::new(640., 420.);
    for (area, start, end, y) in [
        ("small", 45., 90., 40.),
        ("grown", 10., 620., 215.),
        ("small and far from the first", 490., 570., 365.),
    ] {
        renderer.reset(Rectangle::with_size(size));
        let mut frame = Frame::new(&renderer, size);
        frame.stroke(
            &Path::line(Point::new(start - 8., y), Point::new(end + 8., y)),
            Stroke::default().with_width(4.).with_color(Color::BLACK),
        );
        let clip = Rectangle::new(Point::new(start, y - 8.), Size::new(end - start, 16.));
        renderer.with_layer(clip, |renderer| {
            renderer.draw_geometry(frame.into_geometry())
        });
        let actual = renderer.screenshot(Size::new(1280, 840), 2., Color::WHITE);
        assert_eq!(actual.len(), 1280 * 840 * 4);
        for (i, pixel) in actual.as_chunks::<4>().0.iter().enumerate() {
            let x = (i % 1280) as f32 * 0.5;
            let row = (i / 1280) as f32 * 0.5;
            let marked = (start..end).contains(&x) && (y - 2.0..y + 2.0).contains(&row);
            let expected = if marked { 0 } else { 255 };
            assert!(
                pixel[..3].iter().all(|&c| c.abs_diff(expected) <= 1),
                "{area} area at ({x},{row}): {pixel:?}"
            );
        }
    }
}

/// A shape out of sight is skipped. The one after it must still be drawn from
/// its own corners, not from the skipped shape's.
#[test]
fn metal_draws_the_shape_after_one_that_is_out_of_sight() {
    use iced::advanced::graphics::{
        color,
        mesh::{Indexed, Mesh, Renderer as _, SolidVertex2D},
    };
    let mut renderer =
        iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("wgpu")))
            .unwrap();
    let size = Size::new(300., 200.);
    let shape = |corners: [[f32; 2]; 4], indices: &[u32], clip_bounds| Mesh::Solid {
        buffers: Indexed {
            vertices: corners
                .map(|position| SolidVertex2D {
                    position,
                    color: color::pack(Color::BLACK),
                })
                .to_vec(),
            indices: indices.to_vec(),
        },
        transformation: iced::Transformation::IDENTITY,
        clip_bounds,
    };
    let view = Rectangle::new(Point::ORIGIN, Size::new(300., 100.));
    let below = Rectangle::new(Point::new(0., 120.), Size::new(300., 60.));
    let square = |top: f32| [[20., top], [80., top], [80., top + 60.], [20., top + 60.]];
    let [alone, after] = [false, true].map(|hidden| {
        renderer.reset(Rectangle::with_size(size));
        renderer.with_layer(view, |renderer| {
            if hidden {
                renderer.draw_mesh(shape(square(120.), &[0, 1, 2], below));
            }
            renderer.draw_mesh(shape(square(20.), &[0, 1, 2, 0, 2, 3], view));
        });
        renderer.screenshot(Size::new(300, 200), 1., Color::WHITE)
    });
    // The corner only the square's second half reaches.
    let at = 4 * (70 * 300 + 30);
    assert_eq!((alone[at], after[at]), (0, 0));
    assert!(alone == after);
}
