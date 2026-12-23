//! Draw through the same image path as Photo, without a window or a software fallback.
use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::{Renderer as _, renderer::Headless};
use iced::{Color, Font, Pixels, Point, Radians, Rectangle, Renderer, Size, wgpu};
use image::{Rgba, RgbaImage, imageops};

#[test]
fn the_graphics_card_matches_software_at_each_quarter_turn() {
    // Headless wgpu uses the environment or PRIMARY. Require DirectX 12 as the
    // only available backend, even when the caller has set WGPU_BACKEND.
    let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY);
    assert_eq!(
        wgpu::Instance::enabled_backend_features() & backends,
        wgpu::Backends::DX12
    );
    let [mut software, mut card] = ["tiny-skia", "wgpu"].map(|backend| {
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
        let _allocation = card.load_image(&handle).unwrap();
        let bounds = Rectangle::new(
            Point::new(90. - w as f32 / 2., 80. - h as f32 / 2.),
            Size::new(w as f32, h as f32),
        );
        if w == 120 {
            // Halfway round, a corner can reach a pane that the unturned
            // bounds miss, or stick out even if those bounds fit.
            for (top, height, yellow) in [(35., 90., false), (130., 30., true)] {
                let pane = Rectangle::new(Point::new(0., top), Size::new(180., height));
                for renderer in [&mut software, &mut card] {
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
            for renderer in [&mut software, &mut card] {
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
