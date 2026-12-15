//! Time pointer handling alone with the same 1,000-stroke snapshot throughout
//! a swipe. As when the document thread falls behind, pending edits count
//! immediately but replies do not replace the snapshot during the sweep.
use std::path::Path;
use std::time::{Duration, Instant};

use iced::futures::executor::block_on;
use prev::pdf::layout::Area;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::{PdfMessage, PdfViewer, Zoom};
use prev_pdf::annotation::Kind;
use prev_pdf::geometry::Point;
use prev_pdf::worker::{RenderPool, flatten};
use prev_store::settings::EraserMode;

pub fn run(dir: &Path) {
    let path = dir.join("ink-1000.pdf");
    let bytes = super::fixtures::ink_pdf();
    if !path.exists() {
        std::fs::write(&path, &bytes).unwrap();
    }
    assert!(std::fs::read(&path).unwrap() == bytes, "unexpected fixture");
    for mode in [EraserMode::Object, EraserMode::Circle] {
        let (handle, info) = super::open(&path);
        let page = flatten(block_on(handle.markup(0))).unwrap();
        assert_eq!(page.annotations.len(), 1000);
        assert!(page.annotations.iter().all(|a| matches!(&a.kind,
            Kind::Ink(strokes) if strokes.len() == 1 && strokes[0].len() == 50)));
        let mut viewer = PdfViewer::new(handle, info, RenderPool::new(2));
        let _ = viewer.update(PdfMessage::ViewChanged(Area {
            x: 0.0,
            y: 0.0,
            width: super::VIEW.0,
            height: super::VIEW.1,
        }));
        let _ = viewer.update(PdfMessage::Zoom(Zoom::FitPage));
        let _ = viewer.update(PdfMessage::MarkupReady(0, Some(page)));
        viewer.edit.tool = Tool::Eraser;
        viewer.edit.tools.eraser_mode = mode;
        let at = |v: &PdfViewer, i: usize| {
            let t = i as f32 / 360.0;
            v.layout
                .to_document(0, Point::new(12.0 + t * 580.0, 60.0 + 660.0 * t))
                .unwrap()
        };
        let (x, y) = at(&viewer, 0);
        let _ = viewer.update(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        });
        assert!(viewer.eraser_active());
        let start = Instant::now();
        let mut times = Vec::new();
        for i in 1..=360 {
            let (x, y) = at(&viewer, i);
            let frame = Instant::now();
            let _ = viewer.update(PdfMessage::Drag { x, y });
            times.push(super::ms(frame.elapsed()));
            std::thread::sleep(
                (start + Duration::from_secs_f64(i as f64 / 120.0))
                    .saturating_duration_since(Instant::now()),
            );
        }
        let (x, y) = at(&viewer, 360);
        let _ = viewer.update(PdfMessage::Release { x, y });
        assert!(viewer.edits_sent() > 0);
        let final_page = flatten(block_on(viewer.handle.markup(0))).unwrap();
        println!(
            "{mode:?}: {}, {} edits dispatched, {} remaining annotations",
            super::scroll::timings(&times),
            viewer.edits_sent(),
            final_page.annotations.len()
        );
    }
}
