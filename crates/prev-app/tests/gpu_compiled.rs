//! Windows takes a fifth of a second to compile what Cove draws with, so the
//! program carries all of it compiled: `vendor/wgpu-hal/src/dx12/compiled.rs`.
#![allow(clippy::disallowed_methods, reason = "Only a temporary file")]

use iced::advanced::Renderer as _;
use iced::advanced::graphics::mesh::{self, Indexed, Mesh, Renderer as _};
use iced::advanced::image::{FilterMethod, Handle, Image, Renderer as _};
use iced::advanced::renderer::{Headless, Quad};
use iced::advanced::text::{self, Renderer as _};
use iced::{Color, Font, Pixels, Point, Rectangle, Renderer, Size, Transformation};

/// When this fails after a change to what Cove draws with, or a newer wgpu:
/// empty `vendor/wgpu-hal/src/dx12/compiled.bin`, run this on Windows, and put
/// the file it names in that place. Until then Cove only starts more slowly.
#[test]
fn nothing_cove_draws_with_is_left_to_compile() {
    let mut renderer =
        iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("wgpu")))
            .expect("a graphics card, or Windows' stand-in for one");
    let all = Rectangle::with_size(Size::new(200., 200.));
    renderer.reset(all);
    let quad = Quad {
        bounds: all,
        ..Quad::default()
    };
    renderer.fill_quad(quad, Color::WHITE);
    let gradient = iced::gradient::Linear::new(0.).add_stop(0., Color::BLACK);
    renderer.fill_quad(quad, gradient);
    for filter in [FilterMethod::Nearest, FilterMethod::Linear] {
        let picture = Image::new(Handle::from_rgba(1, 1, vec![9; 4])).filter_method(filter);
        renderer.draw_image(picture, all.shrink(3.3), all);
    }
    let (transformation, clip_bounds) = (Transformation::IDENTITY, all);
    let corners = [[9., 9.], [90., 9.], [9., 90.]];
    let indices = vec![0, 1, 2];
    let color = iced::advanced::graphics::color::pack(Color::BLACK);
    let vertices = corners
        .map(|position| mesh::SolidVertex2D { position, color })
        .into();
    let buffers = Indexed {
        vertices,
        indices: indices.clone(),
    };
    renderer.draw_mesh(Mesh::Solid {
        buffers,
        transformation,
        clip_bounds,
    });
    let gradient = iced::advanced::graphics::gradient::pack(&gradient.into(), all);
    let vertices = corners
        .map(|position| mesh::GradientVertex2D { position, gradient })
        .into();
    let buffers = Indexed { vertices, indices };
    renderer.draw_mesh(Mesh::Gradient {
        buffers,
        transformation,
        clip_bounds,
    });
    let word = text::Text {
        content: "Cove".to_owned(),
        bounds: all.size(),
        size: Pixels(16.),
        line_height: text::LineHeight::default(),
        font: Font::DEFAULT,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Basic,
        wrapping: text::Wrapping::None,
    };
    renderer.fill_text(word, Point::ORIGIN, Color::BLACK, all);
    renderer.screenshot(Size::new(200, 200), 1., Color::WHITE);

    let missed = iced::wgpu::hal::dx12::MISSED.lock();
    if !missed.is_empty() {
        let kept = std::env::temp_dir().join("compiled.bin");
        std::fs::write(&kept, &*missed).unwrap();
        panic!("compiled {} bytes, now in {}", missed.len(), kept.display());
    }
}
