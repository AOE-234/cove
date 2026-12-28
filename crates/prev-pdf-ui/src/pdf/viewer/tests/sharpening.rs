use super::*;
use prev_pdf::sharpen::{Enhancement, Settings};

fn sharpened() -> (tempfile::TempDir, PdfViewer, Task<PdfMessage>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Scan.pdf");
    let stripes = Bitmap {
        width: 64,
        height: 48,
        pixels: (0..64 * 48)
            .flat_map(|i| [[250, 205, 90, 130][i % 4]; 3].into_iter().chain([255]))
            .collect(),
    };
    let mut pdf = prev_pdf::PictureDocument::new();
    pdf.add(&stripes, Size::new(600., 450.), Rect::new(0., 0., 1., 1.))
        .unwrap();
    std::fs::write(&path, pdf.finish().unwrap()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected unlocked PDF")
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(2));
    parsed(&mut viewer);
    let images = viewer.displays[&0].whole_figure(None).unwrap();
    assert_eq!(images.len(), 1);
    let edits = (images.into_iter())
        .map(|image| Enhancement {
            image,
            settings: Settings::default(),
        })
        .collect();
    let task = viewer.set_enhancements([(0, edits)].into());
    (dir, viewer, task)
}

#[test]
fn only_one_worker_waits_while_a_page_is_sharpened() {
    let (_dir, mut viewer, task) = sharpened();
    assert!(viewer.previews_requested.contains_key(&0));
    assert!(viewer.tiles_in_flight.is_empty());
    drain(&mut viewer, task, &mut None);
    assert!(viewer.page_tiles_ready(0) && viewer.previews_requested.is_empty());
}

#[test]
fn a_failed_preview_still_lets_the_tiles_be_drawn_and_asks_no_more_by_itself() {
    let (_dir, mut viewer, _task) = sharpened();
    let failed = || PdfMessage::PreviewReady(0, 1, None);
    assert_eq!(viewer.generation(0), 1);
    let _ = viewer.update(failed());
    let asked = viewer.tiles_in_flight.len();
    assert!(asked > 0);
    let again = viewer.update(failed());
    assert!(iced_runtime::task::into_stream(again).is_none());
    assert_eq!(viewer.tiles_in_flight.len(), asked);
}
