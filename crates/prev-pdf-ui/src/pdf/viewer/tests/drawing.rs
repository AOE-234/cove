use super::*;
use std::sync::Mutex;

#[test]
fn a_tab_in_the_background_draws_nothing_ahead() {
    let (_dir, mut viewer) = parsed_pdf();
    let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
    let ahead: Vec<_> = (viewer.ahead_in_flight.iter())
        .map(|key| (*key, viewer.tiles_in_flight[key].0.clone()))
        .collect();
    let in_view = viewer.tiles_in_flight.len() - ahead.len();
    assert!(!ahead.is_empty() && in_view > 0);
    viewer.set_tab_active(false);
    for _ in 0..2 {
        assert!(ahead.iter().all(|(_, ticket)| ticket.is_cancelled()));
        assert!(viewer.ahead_in_flight.is_empty());
        assert_eq!(viewer.tiles_in_flight.len(), in_view);
        let _ = viewer.schedule();
    }
    viewer.set_tab_active(true);
    assert!(viewer.returning);
    let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
    for (key, _) in ahead {
        assert!(!viewer.tiles_in_flight[&key].0.is_cancelled());
    }
}

struct Asked(Mutex<Vec<(f32, PixelRect)>>);

impl PageDisplay for Asked {
    fn size(&self) -> Size {
        Size::new(600., 800.)
    }
    fn render(&self, scale: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        self.0.lock().unwrap().push((scale, area));
        Ok(Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        })
    }
    fn shared_text(&self) -> prev_pdf::engine::Result<Arc<TextLayout>> {
        Ok(Arc::default())
    }
}

#[test]
fn an_area_chosen_first_and_zoomed_into_afterwards_stays_a_sensible_picture() {
    let (_dir, mut viewer) = navigation_pdf();
    let page = Arc::new(Asked(Mutex::default()));
    viewer.displays.insert(0, page.clone());
    let area = Rect::new(60., 80., 460., 360.);
    let mut copied = |zoom: f32| {
        viewer.layout.zoom = zoom;
        block_on(viewer.render_area(0, area).unwrap()).unwrap();
        let (scale, pixels) = page.0.lock().unwrap().pop().unwrap();
        assert!((pixels.x as f32 - area.x0 * scale).abs() <= 1.);
        (scale, u64::from(pixels.width) * u64::from(pixels.height))
    };
    let (scale, pixels) = copied(1.);
    assert_eq!(scale, layout::points_to_pixels(1.) * 2.);
    assert_eq!(
        pixels,
        (400. * scale).round() as u64 * (280. * scale).round() as u64
    );
    let (_, pixels) = copied(16.);
    assert!((60_000_000..65_000_000).contains(&pixels), "{pixels}");
}
