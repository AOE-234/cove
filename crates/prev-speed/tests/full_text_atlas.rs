use iced::advanced::Renderer as _;
use iced::advanced::text::{self, Renderer as _};
use iced::futures::executor::block_on;
use iced::{Color, Font, Pixels, Point, Rectangle, Size};
use iced_wgpu::{
    Engine, Renderer,
    graphics::{
        Shell, Viewport,
        geometry::{self, Renderer as _},
    },
    wgpu,
};

fn renderer() -> Renderer {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        ..Default::default()
    });
    let adapter = block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 2048,
            ..Default::default()
        },
        ..Default::default()
    }))
    .unwrap();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let engine = Engine::new(&adapter, device, queue, format, None, Shell::headless());
    Renderer::new(engine, Font::DEFAULT, Pixels(16.))
}

#[test]
fn text_too_large_for_the_glyph_atlas_leaves_other_text_in_place() {
    let mut renderer = renderer();
    let page = Rectangle::with_size(Size::new(200., 100.));
    let mut draw = |huge: bool| {
        renderer.reset(page);
        for (content, size) in [("W", 6000.), ("Grade 95", 24.)] {
            if size > 2048. && !huge {
                continue;
            }
            renderer.start_layer(page);
            renderer.fill_text(
                text::Text {
                    content: content.into(),
                    bounds: Size::INFINITE,
                    size: Pixels(size),
                    line_height: Default::default(),
                    font: Font::DEFAULT,
                    align_x: text::Alignment::Left,
                    align_y: iced::alignment::Vertical::Top,
                    shaping: Default::default(),
                    wrapping: Default::default(),
                },
                Point::new(10., 10.),
                Color::BLACK,
                page,
            );
            renderer.end_layer();
        }
        let viewport = Viewport::with_physical_size(Size::new(200, 100), 1.);
        renderer.screenshot(&viewport, Color::WHITE)
    };
    let expected = draw(false);
    assert!(expected.iter().any(|&channel| channel < 100));
    for _ in 0..2 {
        assert!(draw(true) == expected);
        assert!(draw(false) == expected);
    }
}

#[test]
fn canvas_text_too_large_for_the_glyph_atlas_does_not_leave_the_words_before_it() {
    let mut renderer = renderer();
    let page = Rectangle::with_size(Size::new(200., 100.));
    let cache = geometry::Cache::<Renderer>::new();
    let mut draw = |content: &str, size: f32| {
        cache.clear();
        renderer.reset(page);
        let words = cache.draw(&renderer, page.size(), |frame| {
            frame.fill_text(geometry::Text {
                content: content.into(),
                size: Pixels(size),
                ..Default::default()
            });
        });
        renderer.draw_geometry(words);
        let viewport = Viewport::with_physical_size(Size::new(200, 100), 1.);
        renderer.screenshot(&viewport, Color::WHITE)
    };
    let words = draw("Grade 95", 24.);
    assert!(words.iter().any(|&channel| channel < 100));
    assert!(draw("W", 6000.).iter().all(|&channel| channel == 255));
    assert!(draw("Grade 95", 24.) == words);
}
