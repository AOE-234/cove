//! Measure Find in an already open viewer. Use only generated fixtures.
//! cargo run --release -p prev-speed --example find -- packet-300.pdf 250 protein 3
//! Times include message delivery and selection, excluding drawing and the OS event loop.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    hint::black_box,
    sync::Arc,
    time::Instant,
};

use iced::futures::{StreamExt, executor::block_on, stream::SelectAll};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev_pdf::{
    mupdf_engine::MupdfEngine,
    worker::{DocumentHandle, Opened, RenderPool, flatten},
};

fn drive(viewer: &mut PdfViewer, message: PdfMessage) -> (Option<u128>, u128, u128, usize) {
    let start = Instant::now();
    let task = viewer.update(message);
    let mut slowest = start.elapsed();
    let mut streams = SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    let mut first = viewer.search.current.map(|_| start.elapsed().as_micros());
    let mut pages_before = 0;
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let tick = Instant::now();
            let next = viewer.update(message);
            slowest = slowest.max(tick.elapsed());
            if first.is_none() && viewer.search.current.is_some() {
                first = Some(start.elapsed().as_micros());
                pages_before = viewer.search.searched;
            }
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
            let _ = viewer.take_requests();
        }
    }
    (
        first,
        start.elapsed().as_micros(),
        slowest.as_micros(),
        pages_before,
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("generated PDF path");
    let page = args
        .next()
        .expect("first page is 1")
        .parse::<usize>()
        .unwrap()
        - 1;
    let query = args.next().expect("query");
    let rounds = args.next().expect("rounds").parse::<usize>().unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.into());
    let Opened::Ready(info) = flatten(block_on(opened)).expect("open PDF") else {
        panic!("locked PDF")
    };
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(RenderPool::default_threads()));
    assert!(page < viewer.page_count());
    drive(&mut viewer, PdfMessage::GoTo { page, point: None });
    println!(
        "round,origin,query,first_us,total_us,max_update_us,progress_at_first,hits,selected,rank,marks_ns,digest"
    );
    for round in 1..=rounds {
        if viewer.current != page {
            drive(&mut viewer, PdfMessage::GoTo { page, point: None });
        }
        assert_eq!(viewer.current, page);
        let (first, total, slowest, progress) =
            drive(&mut viewer, PdfMessage::SearchChanged(query.clone()));
        let state = &viewer.search;
        assert!(state.finished && state.ocr_scanning.is_none());
        assert!(state.matches.iter().is_sorted_by_key(|m| m.0));
        let rank = state.current.map_or(0, |i| i + 1);
        let selected = state.current.map_or(0, |i| state.matches[i].0 + 1);
        let mut digest = DefaultHasher::new();
        for (p, hit) in &state.matches {
            p.hash(&mut digest);
            hit.quads.len().hash(&mut digest);
            for q in &hit.quads {
                for point in [q.ul, q.ur, q.ll, q.lr] {
                    [point.x.to_bits(), point.y.to_bits()].hash(&mut digest);
                }
            }
        }
        // Consume the exact rectangles and focus flags used by the canvas.
        let start = Instant::now();
        for _ in 0..500 {
            for mark in viewer.page_matches(black_box(page)) {
                black_box(mark);
            }
        }
        let marks = start.elapsed().as_nanos() / 500;
        println!(
            "{round},{},{query},{},{total},{slowest},{progress},{},{selected},{rank},{marks},{:016x}",
            page + 1,
            first.map_or(String::new(), |us| us.to_string()),
            state.matches.len(),
            digest.finish()
        );
    }
}
