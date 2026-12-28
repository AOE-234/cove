#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Find benchmarks for both PDF (search worker + 120 Hz canvas redraw with dense matches)
//! and Markdown (no-Find baseline vs first Find pass vs steady-state Find frames on a long
//! rich study document containing paragraphs, headings, code blocks, tables, lists, quotes).

use std::path::Path;
use std::time::{Duration, Instant};

use iced::advanced::renderer::Headless;
use iced::futures::{StreamExt, executor::block_on, stream::SelectAll};
use iced::{Size, Theme, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::markdown::{MarkdownWindow, Message as MdMessage};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev::pdf::window::Message as PdfWinMessage;
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::geometry::Rect;
use prev_pdf::worker::{Edit, RenderPool, flatten};

use crate::scroll::{WINDOW, ms, open, settle};
use crate::stats;

pub fn run(dir: &Path, rounds: usize) {
    pdf_find_probe(dir, rounds);
    markdown_find_probe(dir, rounds, 20);
}

fn drive_search(viewer: &mut PdfViewer, message: PdfMessage) -> (Option<f64>, f64, f64) {
    let start = Instant::now();
    let task = viewer.update(message);
    let mut slowest = start.elapsed();
    let mut streams = SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    let mut first = viewer.search.current.map(|_| ms(start.elapsed()));
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let tick = Instant::now();
            let next = viewer.update(message);
            slowest = slowest.max(tick.elapsed());
            if first.is_none() && viewer.search.current.is_some() {
                first = Some(ms(start.elapsed()));
            }
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
            let _ = viewer.take_requests();
        }
    }
    (first, ms(start.elapsed()), ms(slowest))
}

fn pdf_find_probe(dir: &Path, rounds: usize) {
    println!("=== Find in PDF (300-page packet, query \"protein\" from page 250) ===");
    let scratch = tempfile::tempdir().expect("Find working folder");
    let path = scratch.path().join("packet-300.pdf");
    std::fs::copy(dir.join("packet-300.pdf"), &path).expect("copy PDF for marking");
    let (handle, info) = crate::open(&path);
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(RenderPool::default_threads()));
    let search = |viewer: &mut PdfViewer, query: &str| {
        drive_search(viewer, PdfMessage::SearchChanged(String::new()));
        drive_search(
            viewer,
            PdfMessage::GoTo {
                page: 249,
                point: None,
            },
        );
        drive_search(viewer, PdfMessage::SearchChanged(query.into()))
    };
    let probe = |viewer: &mut PdfViewer, label: &str, query: &str| {
        let (_, total, _) = search(viewer, query);
        let hits = viewer.search.matches.len();
        println!("  PDF {label} ({query}, {hits} hits): {total:.2} ms");
    };
    probe(&mut viewer, "cold Find", "protein");
    probe(&mut viewer, "warm repeated Find", "membrane");
    let mut note = Annotation::new("find-note", Kind::Note, Rect::new(30., 30., 50., 50.));
    note.contents = "Check this answer".into();
    flatten(block_on(viewer.handle.edit(0, Edit::Add(note, None)))).expect("add note");
    probe(&mut viewer, "Find after adding a mark", "protein");

    let mut first_ms = Vec::new();
    let mut total_ms = Vec::new();
    let mut max_tick_ms = Vec::new();
    let mut hits = 0usize;

    for round in 0..=rounds {
        let (first, total, slowest) = search(&mut viewer, "protein");
        hits = viewer.search.matches.len();
        if round > 0 {
            if let Some(f) = first {
                first_ms.push(f);
            }
            total_ms.push(total);
            max_tick_ms.push(slowest);
        }
    }
    println!(
        "  PDF search ({hits} hits) first hit:  {}",
        stats::format_ms(&first_ms)
    );
    println!(
        "  PDF search ({hits} hits) total:      {}",
        stats::format_ms(&total_ms)
    );
    println!(
        "  PDF search max update tick:          {}",
        stats::format_ms(&max_tick_ms)
    );

    // Measure headless PdfWindow redraw frames with Find closed vs Find active (dense matches)
    let cursor = mouse::Cursor::Available(iced::Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
    let mut window = open(&path, cursor);
    let sample_frames = |w: &mut crate::scroll::Window| -> (Vec<f64>, Vec<f64>) {
        let mut tot = Vec::new();
        let mut draw = Vec::new();
        for f in 0..70 {
            let (built, drew) = w.build_and_draw(cursor, true);
            if f >= 10 {
                tot.push(ms(built + drew));
                draw.push(ms(drew));
            }
        }
        (tot, draw)
    };
    let (base_tot, base_draw) = sample_frames(&mut window);
    window.apply(vec![PdfWinMessage::Viewer(PdfMessage::SearchChanged(
        "the".into(),
    ))]);
    settle(&mut window, cursor, Duration::from_millis(400));
    let (find_tot, find_draw) = sample_frames(&mut window);
    let matches_on_page = window
        .window
        .viewer()
        .map(|v| v.page_matches(0).count())
        .unwrap_or(0);
    println!(
        "  PDF canvas frame (no Find):          {} (draw {})",
        stats::format_ms(&base_tot),
        stats::format_ms(&base_draw)
    );
    println!(
        "  PDF canvas frame (Find, {matches_on_page} hits/p0): {} (draw {})",
        stats::format_ms(&find_tot),
        stats::format_ms(&find_draw)
    );
}

fn build_long_markdown(sections: usize) -> String {
    let mut doc = String::with_capacity(64 * 1024);
    doc.push_str("# Comprehensive Cell Transport Handbook\n\n");
    for section in 1..=sections {
        doc.push_str(&format!(
            "## Section {section}: Membrane Transport & Enzyme Kinetics\n\n"
        ));
        doc.push_str(
            "Active transport across the lipid bilayer couples ATP hydrolysis to uphill solute movement. \
             The membrane potential and chemical gradient determine the free energy change for each ion. \
             Protein channels provide selective pores while carrier proteins undergo conformational cycles.\n\n",
        );
        doc.push_str(
            "In steady-state kinetics, enzyme saturation produces hyperbolic velocity curves. \
             Competitive inhibitors raise the apparent Km without altering Vmax, whereas uncompetitive \
             inhibitors lower both apparent parameters proportionally across substrate concentrations.\n\n",
        );
        if section % 2 == 0 {
            doc.push_str(
                "| Transporter | Location | Mechanism | Cofactor |\n\
                 | --- | --- | --- | --- |\n\
                 | Na+/K+ ATPase | Plasma membrane | Primary active | Mg2+ / ATP |\n\
                 | SGLT1 | Apical border | Secondary symport | Na+ gradient |\n\
                 | GLUT4 | Vesicle / plasma | Facilitated diffusion | Insulin signal |\n\
                 | CFTR | Epithelial apical | ATP-gated channel | PKA / ATP |\n\n",
            );
        }
        if section % 3 == 0 {
            doc.push_str(
                "```rust\n\
                 fn michaelis_menten(vmax: f64, km: f64, substrate: f64) -> f64 {\n\
                     (vmax * substrate) / (km + substrate)\n\
                 }\n\
                 ```\n\n",
            );
        }
        doc.push_str(
            "- Verify membrane orientation before assigning luminal vs cytosolic domains.\n\
             - Compare passive diffusion flux against facilitated carrier transport rates.\n\
             - Track stoichiometric coupling ratios for every antiporter and symporter.\n\n",
        );
        doc.push_str(
            "> Note: Always distinguish thermodynamic favorability from kinetic rate when \
             grading student explanations of membrane transport pathways.\n\n",
        );
    }
    doc
}

pub(super) fn markdown_find_probe(dir: &Path, rounds: usize, sections: usize) {
    println!(
        "=== Find in Markdown (long rich study guide: {sections} sections, tables/code/lists/quotes) ==="
    );
    let md_path = dir.join("study-guide-bench.md");
    std::fs::write(&md_path, build_long_markdown(sections)).expect("write markdown fixture");

    let mut renderer = block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renderer");

    let (mut window, task) = MarkdownWindow::open(md_path.clone());
    let mut streams = SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(msg) = action {
            let loaded = matches!(msg, MdMessage::FileLoaded(..));
            let next = window.update(msg);
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
            if loaded {
                break;
            }
        }
    }
    assert!(window.has_content(), "markdown fixture loaded");

    let cursor = mouse::Cursor::Available(iced::Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
    let mut cache = Some(Cache::default());
    let mut run_frame = |w: &MarkdownWindow, cache: &mut Option<Cache>| -> (f64, f64) {
        let t0 = Instant::now();
        let mut ui = UserInterface::build(
            w.view(&Theme::Light),
            Size::new(WINDOW.0, WINDOW.1),
            cache.take().unwrap_or_default(),
            &mut renderer,
        );
        let built = ms(t0.elapsed());
        let t1 = Instant::now();
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &iced::advanced::renderer::Style::default(),
            cursor,
        );
        let drew = ms(t1.elapsed());
        *cache = Some(ui.into_cache());
        (built + drew, built)
    };

    // Warm up
    for _ in 0..5 {
        let _ = run_frame(&window, &mut cache);
    }

    // 1. Steady-state frames with no Find query
    let mut no_find_tot = Vec::new();
    let mut no_find_view = Vec::new();
    for _ in 0..30 {
        let (tot, built) = run_frame(&window, &mut cache);
        no_find_tot.push(tot);
        no_find_view.push(built);
    }

    // 2. First frame after SearchChanged (cold FindBlocks pass) across rounds
    let mut first_find_tot = Vec::new();
    let mut steady_find_tot = Vec::new();
    let mut steady_find_view = Vec::new();
    let mut next_match_tot = Vec::new();

    for round in 0..=rounds.max(5) {
        let q = if round % 2 == 0 {
            "membrane"
        } else {
            "transport"
        };
        let _ = window.update(MdMessage::SearchChanged(q.into()));
        let (first_tot, _) = run_frame(&window, &mut cache);
        if round > 0 {
            first_find_tot.push(first_tot);
        }
        // Subsequent steady frames with Find open
        for _ in 0..5 {
            let (tot, built) = run_frame(&window, &mut cache);
            if round > 0 {
                steady_find_tot.push(tot);
                steady_find_view.push(built);
            }
        }
        // Stepping NextMatch
        let _ = window.update(MdMessage::NextMatch);
        let (nm_tot, _) = run_frame(&window, &mut cache);
        if round > 0 {
            next_match_tot.push(nm_tot);
        }
    }

    println!(
        "  MD frame (no Find):         {} (view+layout {})",
        stats::format_ms(&no_find_tot),
        stats::format_ms(&no_find_view)
    );
    println!(
        "  MD Find 1st frame (cold):   {}",
        stats::format_ms(&first_find_tot)
    );
    println!(
        "  MD Find steady frame:       {} (view+layout {})",
        stats::format_ms(&steady_find_tot),
        stats::format_ms(&steady_find_view)
    );
    println!(
        "  MD Find NextMatch frame:    {}",
        stats::format_ms(&next_match_tot)
    );
    let _ = std::fs::remove_file(&md_path);
}
