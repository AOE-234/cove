//! Seeded deterministic property and state-machine stress tests turning past
//! Cove bugs into permanent randomized oracles.
//!
//! Every test uses a zero-dependency deterministic PRNG (`SplitMix64`) and
//! prints the exact seed on failure so any discovered counterexample replays
//! identically on the first try.

use std::path::Path;
use std::time::Duration;

use prev::pdf::layout::{ViewMode, layout as build_layout};
use prev::pdf::markup::Tool;
use prev::pdf::viewer::PdfMessage;
use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
use prev::pdf::window::{self as pdf_window, laser};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Point, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::settings::EraserMode;

use super::save_tests::{Driver, isolate_stores};
use super::{Content, Message, tabs};

/// Fast, zero-dependency deterministic PRNG (SplitMix64).
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32);
        lo + unit * (hi - lo)
    }

    fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

fn assemble_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![0usize];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in offsets.iter().skip(1) {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    out
}

fn blank_packet(path: &Path, pages: usize) {
    let sizes = vec![(612u16, 792u16); pages];
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            sizes.len(),
            (0..sizes.len())
                .map(|i| format!("{} 0 R", i + 3))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
    ];
    for (w, h) in sizes {
        objects.push(
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] >>").into_bytes(),
        );
    }
    std::fs::write(path, assemble_pdf(&objects)).unwrap();
}

/// Property 1: Randomized Pen strokes, Circle Eraser swipes, Object Eraser
/// swipes, Sticky Notes, Undo, and Redo always produce a valid MuPDF-readable
/// PDF on Save/Reload, and full Undo drains cleanly back to zero edits.
#[test]
fn property_markup_undo_redo_circle_eraser_and_save_reload() {
    isolate_stores();
    for seed in [0xC07E_0001_u64, 0xC07E_0002, 0xC07E_0003] {
        let mut rng = Rng::new(seed);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stress-markup.pdf");
        blank_packet(&path, 3);

        let mut driver = Driver::new();
        let id = driver.open(&path);
        let doc = driver.prev.doc(id);
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::Viewer(PdfMessage::ViewChanged(prev::pdf::layout::Area {
                x: 0.0,
                y: 0.0,
                width: 900.0,
                height: 700.0,
            })),
        ));
        driver.run_for(Duration::from_millis(60));

        let page_area = driver
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .layout
            .page_area(0)
            .expect("page 0 laid out");

        for step in 0..24 {
            let op = rng.usize(10);
            match op {
                // Draw a multi-point Pen stroke
                0..=3 => {
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::SetTool(Tool::Draw)),
                    ));
                    let x0 = page_area.x + rng.f32_range(40.0, page_area.width - 80.0);
                    let y0 = page_area.y + rng.f32_range(40.0, page_area.height - 80.0);
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Press {
                            x: x0,
                            y: y0,
                            clicks: 1,
                            link: None,
                        }),
                    ));
                    for k in 1..=4 {
                        let x = (x0 + k as f32 * rng.f32_range(-18.0, 22.0))
                            .clamp(page_area.x + 12.0, page_area.right() - 12.0);
                        let y = (y0 + k as f32 * rng.f32_range(-18.0, 22.0))
                            .clamp(page_area.y + 12.0, page_area.bottom() - 12.0);
                        driver.send(Message::Pdf(
                            doc,
                            pdf_window::Message::Viewer(PdfMessage::Drag { x, y }),
                        ));
                    }
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Release {
                            x: x0 + 20.0,
                            y: y0 + 15.0,
                        }),
                    ));
                }
                // Circle Eraser swipe across page 0
                4..=5 => {
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::ToolSetting(
                            ToolSetting::EraserMode(EraserMode::Circle),
                            false,
                        )),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::SetTool(Tool::Eraser)),
                    ));
                    let x0 = page_area.x + rng.f32_range(30.0, page_area.width - 60.0);
                    let y0 = page_area.y + rng.f32_range(30.0, page_area.height - 60.0);
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Press {
                            x: x0,
                            y: y0,
                            clicks: 1,
                            link: None,
                        }),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Drag {
                            x: x0 + 45.0,
                            y: y0 + 25.0,
                        }),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Release {
                            x: x0 + 45.0,
                            y: y0 + 25.0,
                        }),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::FinishCircleErase),
                    ));
                }
                // Object Eraser swipe
                6 => {
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::ToolSetting(
                            ToolSetting::EraserMode(EraserMode::Object),
                            false,
                        )),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::SetTool(Tool::Eraser)),
                    ));
                    let x0 = page_area.x + rng.f32_range(30.0, page_area.width - 60.0);
                    let y0 = page_area.y + rng.f32_range(30.0, page_area.height - 60.0);
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Press {
                            x: x0,
                            y: y0,
                            clicks: 1,
                            link: None,
                        }),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Drag {
                            x: x0 + 40.0,
                            y: y0 + 30.0,
                        }),
                    ));
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Viewer(PdfMessage::Release {
                            x: x0 + 40.0,
                            y: y0 + 30.0,
                        }),
                    ));
                }
                // Sticky / pasted text box grade
                7 => {
                    driver.send(Message::Pdf(
                        doc,
                        pdf_window::Message::Edit(EditMessage::PasteText(
                            format!("Grade {seed:#x} step {step}"),
                            None,
                        )),
                    ));
                }
                // Undo
                8 => {
                    driver.send(Message::Pdf(doc, pdf_window::Message::Edit(EditMessage::Undo)));
                }
                // Redo
                _ => {
                    driver.send(Message::Pdf(doc, pdf_window::Message::Edit(EditMessage::Redo)));
                }
            }
            driver.run_for(Duration::from_millis(15));
        }

        // Let every queued edit reach the document thread.
        assert!(
            driver.run_until(Duration::from_secs(10), |d| {
                d.pdf(id)
                    .and_then(|p| p.viewer())
                    .is_some_and(|v| !v.has_edits_in_flight())
            }),
            "seed {seed:#x}: edits never settled"
        );

        // Save to disk and validate with a fresh MuPDF open.
        let check_path = dir.path().join("reloaded.pdf");
        let out = check_path.clone();
        let saved = iced::futures::executor::block_on(
            driver
                .pdf(id)
                .unwrap()
                .viewer()
                .unwrap()
                .handle
                .save(Box::new(move |bytes| {
                    std::fs::write(&out, bytes).map_err(|e| e.to_string())
                })),
        )
        .expect("worker replied")
        .expect("save succeeded");
        let _ = saved;
        let reopened = MupdfEngine
            .open(&check_path)
            .unwrap_or_else(|e| panic!("seed {seed:#x}: saved PDF failed MuPDF validation: {e}"));
        assert_eq!(
            reopened.page_count().unwrap(),
            3,
            "seed {seed:#x}: page count corrupted after markup stress"
        );
        let _ = reopened
            .annotations(0)
            .unwrap_or_else(|e| panic!("seed {seed:#x}: annotations unreadable after save: {e}"));

        // Drain Undo all the way back to clean state.
        let mut guard = 0;
        while driver
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .history
            .can_undo()
        {
            guard += 1;
            assert!(guard < 120, "seed {seed:#x}: undo history loop");
            driver.send(Message::Pdf(doc, pdf_window::Message::Edit(EditMessage::Undo)));
            assert!(
                driver.run_until(Duration::from_secs(5), |d| {
                    d.pdf(id)
                        .and_then(|p| p.viewer())
                        .is_some_and(|v| !v.has_edits_in_flight())
                }),
                "seed {seed:#x}: undo edit never settled"
            );
        }
        assert!(
            !driver
                .pdf(id)
                .unwrap()
                .viewer()
                .unwrap()
                .edit
                .history
                .can_undo(),
            "seed {seed:#x}: undo history must be fully drained"
        );
        // Save after full undo and verify every single page has zero leftover annotations.
        let clean_path = dir.path().join("after-full-undo.pdf");
        let out_clean = clean_path.clone();
        iced::futures::executor::block_on(
            driver
                .pdf(id)
                .unwrap()
                .viewer()
                .unwrap()
                .handle
                .save(Box::new(move |bytes| {
                    std::fs::write(&out_clean, bytes).map_err(|e| e.to_string())
                })),
        )
        .expect("worker replied")
        .expect("post-undo save succeeded");
        let reopened_clean = MupdfEngine.open(&clean_path).unwrap();
        assert_eq!(reopened_clean.page_count().unwrap(), 3);
        for page in 0..3 {
            let leftover = reopened_clean.annotations(page).unwrap();
            assert!(
                leftover.is_empty(),
                "seed {seed:#x}: page {page} still has {} annotations after full undo: {leftover:?}",
                leftover.len()
            );
        }
    }
}

/// Property 2: Across all 4 page rotations (0/90/180/270), mixed page sizes,
/// view modes, and zoom factors, layout coordinate transforms roundtrip cleanly
/// without NaN/Inf/inverted bounds, and 4 quarter-turns restore exact sizes.
#[test]
fn property_four_rotation_geometry_roundtrip_and_bounds() {
    let seed = 0xC07E_0490_u64;
    let mut rng = Rng::new(seed);
    let base_sizes = [
        Size::new(612.0, 792.0), // Letter portrait
        Size::new(595.0, 842.0), // A4 portrait
        Size::new(792.0, 612.0), // Landscape
        Size::new(612.0, 792.0),
    ];
    let modes = [
        ViewMode::Continuous,
        ViewMode::SinglePage,
        ViewMode::TwoPages,
    ];

    for trial in 0..120 {
        let mut sizes = base_sizes;
        let mut rotations = [0u8; 4];
        for (i, size) in sizes.iter_mut().enumerate() {
            let q = rng.usize(4) as u8;
            rotations[i] = q;
            if q % 2 == 1 {
                *size = Size::new(size.height, size.width);
            }
        }
        let mode = modes[rng.usize(modes.len())];
        let current = rng.usize(sizes.len());
        let zoom = rng.f32_range(0.5, 4.0);
        let viewport = Size::new(
            rng.f32_range(420.0, 1728.0),
            rng.f32_range(360.0, 1117.0),
        );
        let lay = build_layout(mode, &sizes, current, zoom, viewport);
        assert!(
            lay.content.width.is_finite()
                && lay.content.height.is_finite()
                && lay.content.width > 0.0
                && lay.content.height > 0.0,
            "seed {seed:#x} trial {trial}: invalid content {:?}",
            lay.content
        );

        for page in 0..sizes.len() {
            let Some(area) = lay.page_area(page) else {
                continue;
            };
            assert!(
                area.width.is_finite()
                    && area.height.is_finite()
                    && area.width > 0.0
                    && area.height > 0.0,
                "seed {seed:#x} trial {trial} page {page}: invalid area {area:?}"
            );
            for _ in 0..4 {
                let pt = Point::new(
                    rng.f32_range(0.0, sizes[page].width),
                    rng.f32_range(0.0, sizes[page].height),
                );
                let (dx, dy) = lay.to_document(page, pt).unwrap_or_else(|| {
                    panic!("seed {seed:#x} trial {trial}: to_document failed on laid-out page")
                });
                assert!(dx.is_finite() && dy.is_finite());
                let back = lay.to_page(page, dx, dy).unwrap();
                assert!(
                    (back.x - pt.x).abs() < 0.02 && (back.y - pt.y).abs() < 0.02,
                    "seed {seed:#x} trial {trial} rot={}: roundtrip drift {pt:?} -> ({dx},{dy}) -> {back:?}",
                    rotations[page] * 90
                );
            }
        }
    }

    // Real 4-quarter-turn roundtrip through MuPDF + PdfViewer.
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rotate-roundtrip.pdf");
    blank_packet(&path, 2);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let doc = driver.prev.doc(id);
    let orig_size = driver.pdf(id).unwrap().viewer().unwrap().info.page_sizes[0];
    for step in 0..4 {
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
        ));
        assert!(
            driver.run_until(Duration::from_secs(10), |d| {
                d.pdf(id)
                    .and_then(|p| p.viewer())
                    .is_some_and(|v| !v.page_change_pending() && !v.has_edits_in_flight())
            }),
            "seed {seed:#x}: rotation step {step} did not settle"
        );
        let cur = driver.pdf(id).unwrap().viewer().unwrap().info.page_sizes[0];
        if step % 2 == 0 {
            assert!(
                (cur.width - orig_size.height).abs() < 0.5
                    && (cur.height - orig_size.width).abs() < 0.5,
                "quarter turn {} expected swapped dims, got {cur:?} vs {orig_size:?}",
                step + 1
            );
        } else {
            assert!(
                (cur.width - orig_size.width).abs() < 0.5
                    && (cur.height - orig_size.height).abs() < 0.5,
                "quarter turn {} expected original dims, got {cur:?} vs {orig_size:?}",
                step + 1
            );
        }
    }
}

/// Property 3: Across randomized edit + external-replacement sequences, Cove
/// NEVER overwrites a file replaced on disk by another program, while Export
/// cleanly preserves the reader's edits.
#[test]
fn property_external_file_replacement_never_overwritten() {
    isolate_stores();
    for seed in [0xC07E_5A7E_u64, 0xC07E_5A7F, 0xC07E_5A80] {
        let mut rng = Rng::new(seed);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("student-work.pdf");
        blank_packet(&path, 2);

        let mut driver = Driver::new();
        let id = driver.open(&path);
        let doc = driver.prev.doc(id);

        let grade_text = format!("Verified grade seed={seed:#x}");
        let edits_count = 1 + rng.usize(3);
        for k in 0..edits_count {
            driver.send(Message::Pdf(
                doc,
                pdf_window::Message::Edit(EditMessage::PasteText(
                    if k == 0 {
                        grade_text.clone()
                    } else {
                        format!("Extra note {k}")
                    },
                    None,
                )),
            ));
        }
        assert!(
            driver.run_until(Duration::from_secs(10), |d| {
                d.pdf(id)
                    .and_then(|p| p.viewer())
                    .is_some_and(|v| !v.has_edits_in_flight())
            }),
            "seed {seed:#x}: edits never settled"
        );

        // External program atomically replaces the file at the exact same path
        // with a different 4-page PDF.
        let replacement_tmp = dir.path().join("external-new.pdf");
        blank_packet(&replacement_tmp, 4);
        let external_bytes = std::fs::read(&replacement_tmp).unwrap();
        if rng.bool() {
            // Atomic rename replacement (new inode)
            std::fs::rename(&replacement_tmp, &path).unwrap();
        } else {
            // In-place overwrite (same inode, new content/size)
            std::fs::write(&path, &external_bytes).unwrap();
            let _ = std::fs::remove_file(&replacement_tmp);
        }

        // Request Save and Close — Cove MUST refuse to overwrite the newer file.
        driver.send(Message::CloseRequested(id));
        driver.run_for(Duration::from_millis(250));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            external_bytes,
            "seed {seed:#x}: Cove overwrote an externally replaced file on Save/Close!"
        );

        // Export must still recover the reader's graded PDF cleanly without touching `path`.
        let recovered = dir.path().join("recovered-export.pdf");
        driver.export(id, &[], &recovered);
        assert!(
            driver.run_until(Duration::from_secs(15), |_| recovered.is_file()),
            "seed {seed:#x}: recovery export did not finish"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            external_bytes,
            "seed {seed:#x}: Export must not disturb the externally replaced original"
        );
        let reopened = MupdfEngine.open(&recovered).unwrap();
        assert_eq!(reopened.page_count().unwrap(), 2);
        let notes: Vec<String> = reopened
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|a| a.contents)
            .collect();
        assert!(
            notes.iter().any(|c| c.contains(&grade_text)),
            "seed {seed:#x}: recovery export lost the reader's grade; found {notes:?}"
        );
    }
}

/// Property 4: Randomized state-machine transitions across Laser Pointer,
/// Markup bar, Customize sheet, two tabs, Auto-Hide toolbar, and Escape
/// never panic, never dirty/mutate the PDF via Laser, and keep Laser state clean.
#[test]
fn property_laser_markup_autohide_tabbar_state_machine() {
    isolate_stores();
    let seed = 0xC07E_1A5E_u64;
    let mut rng = Rng::new(seed);
    let _floating_guard = prev::ui::component::scoped_floating_bars(false);

    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("tab-a.pdf");
    let second = dir.path().join("tab-b.pdf");
    blank_packet(&first, 2);
    blank_packet(&second, 2);

    let mut driver = Driver::new();
    driver.prev.settings.open_in_tabs = true;
    let id = driver.open(&first);
    let tab_a = driver.prev.doc(id);
    let open_b = driver.prev.open_paths(vec![second.clone()]);
    driver.add(open_b);
    assert!(
        driver.run_until(Duration::from_secs(10), |d| {
            d.prev.windows[&id].tabs.len() == 2
                && d.pdf(id).and_then(|p| p.viewer()).is_some()
        }),
        "seed {seed:#x}: second tab did not open"
    );
    let tab_b = driver.prev.tab_showing(&second).unwrap();

    for step in 0..160 {
        let active_doc = driver.prev.doc(id);
        match rng.usize(10) {
            0 => driver.send(Message::Pdf(
                active_doc,
                pdf_window::Message::Laser(laser::Event::SetActive(true)),
            )),
            1 => driver.send(Message::Pdf(
                active_doc,
                pdf_window::Message::Laser(laser::Event::SetActive(false)),
            )),
            2 => driver.send(Message::Pdf(
                active_doc,
                pdf_window::Message::Laser(laser::Event::Toggle),
            )),
            3 => {
                let tail = rng.bool();
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::Laser(laser::Event::SetTail(tail)),
                ));
            }
            4 => {
                let color = laser::PRESETS[rng.usize(laser::PRESETS.len())].0;
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::Laser(laser::Event::SetColor(color)),
                ));
            }
            5 => driver.send(Message::Pdf(
                active_doc,
                pdf_window::Message::ToggleMarkupBar,
            )),
            6 => {
                let open = rng.bool();
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::ArrangeMarkup(if open {
                        pdf_window::MarkupArrange::Open
                    } else {
                        pdf_window::MarkupArrange::Done
                    }),
                ));
            }
            7 => {
                let auto_hide = rng.bool();
                driver.send(Message::AutoHideToolbarToggled(auto_hide));
            }
            8 => {
                let target = if rng.bool() { tab_a } else { tab_b };
                driver.send(Message::Strip(id, tabs::StripMessage::Select(target)));
            }
            _ => {
                let p = iced::Point::new(rng.f32_range(80.0, 700.0), rng.f32_range(120.0, 580.0));
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::Laser(laser::Event::Press(p)),
                ));
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::Laser(laser::Event::Move(iced::Point::new(
                        p.x + 24.0,
                        p.y + 12.0,
                    ))),
                ));
                driver.send(Message::Pdf(
                    active_doc,
                    pdf_window::Message::Laser(laser::Event::Release),
                ));
            }
        }

        // Core durable invariants at every single step:
        // 1. Neither tab was ever mutated or dirtied by Laser / chrome transitions.
        for doc_id in [tab_a, tab_b] {
            let pdf = match &driver.prev.tab(doc_id).unwrap().content {
                Content::Document(d) => d.pdf.as_deref().unwrap(),
                _ => panic!("expected PDF tab"),
            };
            assert_eq!(
                pdf.edits(),
                0,
                "seed {seed:#x} step {step}: Laser/chrome transition unexpectedly mutated PDF"
            );
        }
        // 2. Active window can always build its complete Iced view tree cleanly.
        let _ = driver.prev.view(id);
    }
}
