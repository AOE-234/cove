//! Draw the real canvas before delivering any replies to a jump. Each
//! sheet has its number at both ends and a page-specific blue band.
use super::*;
use crate::pdf::canvas::PageCanvas;
use iced::advanced::{Layout, layout::Node, renderer, renderer::Headless, widget::Tree};
use iced::{Color, Rectangle, Theme, mouse::Cursor};

fn frame(v: &PdfViewer, renderer: &mut iced::Renderer) -> Vec<u8> {
    let view = v.view.drawn();
    let viewport = Rectangle::with_size(iced::Size::new(view.width, view.height));
    iced::advanced::Renderer::reset(renderer, viewport);
    // Avoid rasterizing a full 400% page shadow beyond the test viewport.
    let canvas = PageCanvas::new(v, |m| m, true).backdrop(Color::from_rgb8(232, 232, 232));
    let element = iced::Element::from(canvas);
    let node = Node::new(iced::Size::new(
        v.layout.content.width,
        v.layout.content.height,
    ))
    .move_to(iced::Point::new(-view.x, -view.y));
    element.as_widget().draw(
        &Tree::new(&element),
        renderer,
        &Theme::Light,
        &renderer::Style::default(),
        Layout::new(&node),
        Cursor::Unavailable,
        &viewport,
    );
    renderer.screenshot(iced::Size::new(1800, 1400), 2., Color::WHITE)
}

#[test]
fn distant_jumps_show_the_right_page_before_sharp_tiles_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jump.pdf");
    std::fs::write(&path, fixture::jump_packet()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected unlocked PDF")
    };
    let mut v = PdfViewer::new(handle, info, RenderPool::new(2));
    v.device_scale = 2.;
    // Other tests open viewers concurrently. Use a single window's
    // minimum share so the same frame always has the same resolution.
    v.test_share = Some(384 * 1024 * 1024);
    let zoom = v.update(PdfMessage::Zoom(Zoom::To(4.)));
    drain(&mut v, zoom, &mut None);
    assert_eq!(v.layout.zoom, 4.);
    let mut renderer = block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut failures = vec![];
    let mut pending = Task::none();
    for (index, page) in [48, 99, 147, 211, 277, 299, 12, 172, 172]
        .into_iter()
        .enumerate()
    {
        let phase = if index == 8 {
            drain(
                &mut v,
                std::mem::replace(&mut pending, Task::none()),
                &mut None,
            );
            "settled"
        } else if index % 2 == 1 {
            pending = v.update(PdfMessage::GoTo { page, point: None });
            "jump"
        } else {
            let area = v.layout.page_area(page).unwrap();
            pending = v.update(PdfMessage::UserViewChanged(Area {
                y: area.y - v.view.height / 2.,
                ..v.view
            }));
            "drag"
        };
        let pixels = frame(&v, &mut renderer);
        if let Some(out) = std::env::var_os("COVE_JUMP_FRAMES") {
            image::save_buffer(
                std::path::Path::new(&out).join(format!("{index}-{phase}.png")),
                &pixels,
                1800,
                1400,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        let pages = v.layout.visible_pages(&v.view);
        assert!(pages.contains(&page));
        assert_eq!(pages.len(), if phase == "drag" { 2 } else { 1 });
        for p in pages {
            let a = v.layout.page_area(p).unwrap();
            let start = ((a.y - v.view.y) * 2.).max(0.) as usize;
            let end = ((a.y + a.height - v.view.y) * 2.).min(1400.) as usize;
            let expected = (100 + (p + 1) * 37 % 150) as u8;
            let ink = pixels[start * 7200..end * 7200]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] < 12 && px[1].abs_diff(64) < 8 && px[2].abs_diff(expected) < 8)
                .count();
            let sharp = v.page_tiles_ready(p);
            println!(
                "frame={index} phase={phase} page={} content={} ink={ink} sharp={sharp}",
                p + 1,
                ink > 1000
            );
            if ink <= 1000 || sharp != (phase == "settled") {
                failures.push((index, p + 1));
            }
        }
    }
    assert!(failures.is_empty(), "bad frame/page pairs {failures:?}");
}

#[test]
fn overviews_yield_first_and_never_cross_picture_revisions() {
    use crate::memory_budget::{Cache, Inventory, Priority, size};
    let (_dir, mut v) = picture_pdf("pressure.pdf", 48);
    v.test_share = Some(16 * 1024 * 1024);
    assert!(v.prepare_overviews().is_none());
    v.layout.zoom = 4.;
    v.current = 30;
    let task = v.prepare_overviews().unwrap();
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let Some(iced_runtime::Action::Output(first)) = block_on(stream.next()) else {
        panic!("expected an overview batch");
    };
    let rest = v.update(first);
    assert!((25..=35).all(|p| v.page_preview(p).is_some()));
    assert!(v.page_preview(0).is_none());
    drain(&mut v, rest, &mut None);
    let mut inventory = Inventory::default();
    v.inventory(&mut inventory, true);
    assert_eq!(v.overviews.pages.len(), 48);
    let bytes: usize = v.overviews.pages.values().map(|(_, h)| size(h)).sum();
    assert_eq!(bytes, inventory.cpu());
    assert!(bytes <= v.tile_share() / 8);
    let visible = v.page_preview(0).unwrap().id();
    let background = Handle::from_rgba(1, 1, vec![0; 4]);
    inventory.add(&background, Priority::Background, 0);
    let victims = inventory.victims(1);
    assert_eq!(victims.len(), 1);
    assert!(!victims.contains(&visible) && !victims.contains(&background.id()));
    Cache::release(&mut v, &victims);
    assert_eq!(v.overviews.pages.len(), 47);
    let refill = v.prepare_overviews().unwrap();
    drain(&mut v, refill, &mut None);
    assert_eq!(v.overviews.pages.len(), 48);
    assert_eq!(v.page_preview(0).unwrap().id(), visible);

    v.generations.insert(0, 1);
    assert!(v.page_preview(0).is_none());
    let _ = v.set_paper_mode(PaperMode::Night);
    assert!(v.overviews.pages.is_empty());
}

#[test]
fn rotation_draws_the_visible_tiles_before_the_new_page_arrives() {
    let (_dir, mut v) = navigation_pdf();
    v.device_scale = 2.;
    v.center_on(2., (0.5, 0.5));
    let area = v.layout.page_area(0).unwrap();
    for tile in layout::visible_tiles(&area, &v.view, v.device_scale) {
        let key = v.tile_key(0, &tile);
        let pixels = image::RgbaImage::from_fn(tile.width, tile.height, |x, _| {
            let shade = if x as i32 + key.x < (area.width * v.device_scale / 2.) as i32 {
                30
            } else {
                190
            };
            image::Rgba([shade, shade, shade, 255])
        });
        let bytes = pixels.len();
        v.tiles.insert(
            key,
            (
                Handle::from_rgba(tile.width, tile.height, pixels.into_raw()),
                bytes,
                0,
            ),
        );
        v.tile_bytes += bytes;
    }
    let mut renderer = block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    // No replacement tiles between presses. The dark half follows each
    // command, even a second quick turn and a reversal.
    for (quarters, dark, light) in [
        (1, (900, 420), (900, 980)),
        (1, (1180, 700), (620, 700)),
        (-1, (900, 420), (900, 980)),
        (-1, (620, 700), (1180, 700)),
    ] {
        let task = v.rotate_pages_at(quarters, Some(0));
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(reply) = action {
                let _ = v.update(reply);
            }
        }
        let pixels = frame(&v, &mut renderer);
        let sample = |(x, y): (usize, usize)| pixels[(y * 1800 + x) * 4];
        assert_eq!((sample(dark), sample(light)), (30, 190));
    }
}
