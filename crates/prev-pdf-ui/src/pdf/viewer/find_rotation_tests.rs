//! Fresh independent match-continuity test, shared unchanged with baseline.
use super::*;
use iced::futures::StreamExt;

fn drive_find(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return;
    };
    let mut messages = Vec::new();
    while let Some(action) = iced::futures::executor::block_on(stream.next()) {
        if let iced_runtime::Action::Output(
            message @ (PdfMessage::SearchEvent(..)
            | PdfMessage::CachedHits(..)
            | PdfMessage::SearchOcrPage { .. }
            | PdfMessage::SearchOcrFinished(..)
            | PdfMessage::Fresh(..)),
        ) = action
        {
            messages.push(message);
        }
    }
    for message in messages {
        let task = viewer.update(message);
        drive_find(viewer, task);
    }
}

#[test]
fn rotation_keeps_the_third_match_then_next_wraps_to_first() {
    use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream_object("", b"BT /F 20 Tf 80 690 Td (insulin first) Tj ET\nBT /F 20 Tf 160 450 Td (insulin second) Tj ET\nBT /F 20 Tf 240 210 Td (insulin third) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("continuity.pdf");
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (handle, opened) =
        DocumentHandle::open(Arc::new(prev_pdf::mupdf_engine::MupdfEngine), path);
    let prev_pdf::worker::Opened::Ready(info) =
        prev_pdf::worker::flatten(iced::futures::executor::block_on(opened)).unwrap()
    else {
        panic!("locked");
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    let task = viewer.update(PdfMessage::SearchChanged("insulin".into()));
    drive_find(&mut viewer, task);
    for _ in 0..2 {
        let _ = viewer.update(PdfMessage::NextMatch);
    }
    assert_eq!(viewer.search.current, Some(2));
    for _ in 0..4 {
        let task = viewer.rotate_pages_at(1, Some(0));
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        let reply = loop {
            match iced::futures::executor::block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => break message,
                Some(_) => {}
                None => panic!("no rotation reply"),
            }
        };
        let task = viewer.update(reply);
        drive_find(&mut viewer, task);
        assert_eq!(viewer.search.matches.len(), 3);
        assert_eq!(
            viewer.search.current,
            Some(2),
            "rotation must preserve third match"
        );
    }
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(
        viewer.search.current,
        Some(0),
        "next from the third wraps to first"
    );
    let _ = viewer.update(PdfMessage::PreviousMatch);
    assert_eq!(
        viewer.search.current,
        Some(2),
        "previous wraps back to third"
    );
}
