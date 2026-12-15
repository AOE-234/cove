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
#[path = "../../../test_rng.rs"]
pub(super) mod random;
use random::Rng;

impl Rng {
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
        let dir = crate::app::test_folder();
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
        iced::futures::executor::block_on(driver.pdf(id).unwrap().viewer().unwrap().handle.save(
            Box::new(move |bytes| std::fs::write(&out, bytes).map_err(|e| e.to_string())),
        ))
        .expect("worker replied")
        .expect("save succeeded");
        let reopened = MupdfEngine
            .open(&check_path)
            .unwrap_or_else(|e| panic!("seed {seed:#x}: saved PDF failed MuPDF validation: {e}"));
        assert_eq!(
            reopened.page_count().unwrap(),
            3,
            "seed {seed:#x}: page count corrupted after markup stress"
        );
        // An openable blank PDF would also pass a readability check.
        // Require real edits, including the same identities and text the
        // viewer retained, with no annotations moved to a different page.
        let viewer = driver.pdf(id).unwrap().viewer().unwrap();
        assert!(viewer.edit.history.can_undo(), "seed {seed:#x}: no edits");
        let contents = |marks: &[prev_pdf::annotation::Annotation]| {
            let mut entries = marks
                .iter()
                .map(|a| (a.id.clone(), a.contents.clone()))
                .collect::<Vec<_>>();
            entries.sort();
            entries
        };
        for page in 0..3 {
            let visible = viewer
                .markup
                .get(&page)
                .map_or(&[][..], |m| m.annotations.as_slice());
            if page == 0 {
                assert!(!visible.is_empty(), "seed {seed:#x}: blank first page");
            }
            assert_eq!(
                contents(&reopened.annotations(page).unwrap()),
                contents(visible),
                "seed {seed:#x}: annotations differ on page {page}"
            );
        }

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
            guard > 0
                && driver
                    .pdf(id)
                    .unwrap()
                    .viewer()
                    .unwrap()
                    .edit
                    .history
                    .can_redo(),
            "seed {seed:#x}: no edit was undone"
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
            let expected = mode != ViewMode::SinglePage || page == current;
            assert_eq!(
                lay.page_area(page).is_some(),
                expected,
                "seed {seed:#x} trial {trial}: wrong page set in {mode:?}"
            );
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
    let dir = crate::app::test_folder();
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
        let dir = crate::app::test_folder();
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

    let dir = crate::app::test_folder();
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

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn property_p1_same_name_edits_rename_trash_export_and_close() {
    use super::save_tests::{form_in_folder, note, notes_on_disk};
    use prev::image::window::Message as Image;
    let mut rng = Rng::new(0xc06e_0001);
    for quit in [false, true] {
        let (_a, a) = form_in_folder();
        let (_b, b) = form_in_folder();
        let (target, other) = if rng.bool() { (a, b) } else { (b, a) };
        let untouched = std::fs::read(&other).unwrap();
        let mut d = Driver::new();
        d.prev.settings.open_in_tabs = false;
        d.prev.settings.ask_before_trash = true;
        let id = d.open(&target);
        let peer = d.open(&other);
        let peer_doc = d.prev.doc(peer);
        let question = d.prev.trash_front(peer, peer_doc);
        d.add(question);
        let ticket = d.prev.trash_tickets;
        assert!(d.prev.trash_questions.contains_key(&ticket));
        let cancel = d.prev.trash_answered(ticket, false, false);
        d.add(cancel);
        assert!(d.prev.trash_questions.is_empty());
        let grade = format!("Score {}", rng.usize(101));
        d.edit(id, note(&grade));
        let renamed = target.with_file_name("graded.pdf");
        super::rename_tests::submit_rename(&mut d, id, "graded");
        assert!(
            d.run_until(WAIT, |d| {
                d.pdf(id)
                    .is_some_and(|pdf| pdf.path() == renamed && !pdf.name_popover_open())
            })
        );
        d.edit(id, note("second edit"));
        if quit {
            d.quit(id);
        } else {
            d.send(Message::CloseRequested(id));
        }
        assert!(d.run_until(WAIT, |d| if quit {
            d.exited
        } else {
            d.closed.contains(&id)
        }));
        assert!(!target.exists());
        assert_eq!(notes_on_disk(&renamed), [grade, "second edit".into()]);
        assert_eq!(std::fs::read(&other).unwrap(), untouched);
        // A stale confirmation must not move a replacement at the same path.
        let mut d = Driver::new();
        d.prev.settings.ask_before_trash = true;
        let host = d.open(&renamed);
        let ask = d.prev.ask_to_trash(host, vec![other.clone()], None);
        d.add(ask);
        let ticket = d.prev.trash_tickets;
        assert!(d.prev.trash_questions.contains_key(&ticket));
        let replacement = other.with_file_name("replacement.pdf");
        blank_packet(&replacement, 3);
        let expected = std::fs::read(&replacement).unwrap();
        std::fs::rename(replacement, &other).unwrap();
        let confirm = d.prev.trash_answered(ticket, true, false);
        d.add(confirm);
        assert!(d.run_until(WAIT, |d| !d.prev.trash_notes.is_empty()));
        assert_eq!(std::fs::read(&other).unwrap(), expected);
    }

    let dir = crate::app::test_folder();
    let photo = dir.path().join("grade.png");
    let copy = dir.path().join("export.png");
    let original = ::image::RgbImage::from_pixel(160, 120, ::image::Rgb([255, 255, 255]));
    original.save(&photo).unwrap();
    let mut d = Driver::new();
    let id = d.open(&photo);
    let doc = d.prev.doc(id);
    d.send(Message::Image(doc, Image::ToggleMarkup));
    assert!(d.run_until(WAIT, |d| {
        d.images(id)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, v, _)| v.is_some())
    }));
    d.send(Message::Image(
        doc,
        Image::Markup(
            0,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(&format!(
                "Score {}",
                rng.usize(101)
            ))))),
        ),
    ));
    d.send(Message::Image(doc, Image::Export));
    d.send(Message::Image(doc, Image::ExportFormat("png")));
    d.send(Message::Image(
        doc,
        Image::ExportTarget(Ok(Some((copy.clone(), vec![])))),
    ));
    assert!(d.run_until(WAIT, |_| copy.is_file()));
    let exported = ::image::open(copy).unwrap().to_rgb8();
    assert_eq!(exported.dimensions(), original.dimensions());
    assert!(
        exported
            .enumerate_pixels()
            .any(|(x, y, p)| x < 45 && y < 45 && p.0 != [255; 3])
    );
    assert_eq!(::image::open(photo).unwrap().to_rgb8(), original);
}

#[test]
fn property_p3_split_pair_reload_keeps_reading_place() {
    use super::Action;
    use prev::ui::reading::controls::{Pane, Rate};
    let mut rng = Rng::new(0xc06e_0003);
    let dir = crate::app::test_folder();
    let paths = ["left.pdf", "right.pdf"].map(|name| dir.path().join(name));
    for path in &paths {
        blank_packet(path, 5);
    }
    let mut d = Driver::new();
    d.prev.settings.open_in_tabs = true;
    let id = d.open(&paths[0]);
    let first = d.prev.doc(id);
    let page = 1 + rng.usize(3);
    d.send(Message::Pdf(
        first,
        pdf_window::Message::Viewer(PdfMessage::GoTo { page, point: None }),
    ));
    let show = d.prev.shortcut(first, Action::Thumbnails);
    d.add(show);
    d.send(Message::Pdf(first, pdf_window::Message::ThumbnailPressed(page)));
    assert!(d.pdf(id).unwrap().viewer().unwrap().selected_pages.contains(&page));
    let hide = d.prev.shortcut(first, Action::HideSidebar);
    d.add(hide);
    assert!(d.pdf(id).unwrap().sidebar().is_none());
    let viewer = d.pdf(id).unwrap().viewer().unwrap();
    assert!(viewer.selected_pages.is_empty());
    assert_eq!(viewer.target_pages(), [page]);
    // Exercise the same-document split separately from the tab chooser.
    for split in [true, false] {
        let task = d.prev.pdf_mut(first).unwrap().shortcut(Action::ToggleSplitView).unwrap();
        d.add(task.map(move |msg| Message::Pdf(first, msg)));
        let pdf = d.pdf(id).unwrap();
        assert_eq!(pdf.split_view_active(), split);
        assert_eq!(pdf.viewer().unwrap().current, page);
    }
    let open = d.prev.open_paths(vec![paths[1].clone()]);
    d.add(open);
    assert!(d.run_until(WAIT, |d| d.prev.windows[&id].tabs.len() == 2
        && d.pdf(id).and_then(|p| p.viewer()).is_some()));
    let second = d.prev.tab_showing(&paths[1]).unwrap();
    d.send(Message::Perform(id, Action::CompareTabs));
    let active = d.prev.doc(id);
    d.prev
        .windows
        .get_mut(&id)
        .unwrap()
        .toggle_pair_link(active);
    for round in 0..4 {
        let active = d.prev.doc(id);
        let peer = if active == first { second } else { first };
        let index = usize::from(active == second);
        let rate = Rate::ALL[rng.usize(Rate::ALL.len())];
        d.prev
            .windows
            .get_mut(&id)
            .unwrap()
            .set_pane_speed(active, Pane::Second, rate);
        let wanted = 1 + rng.usize(3);
        d.send(Message::Pdf(
            active,
            pdf_window::Message::Viewer(PdfMessage::GoTo {
                page: wanted,
                point: None,
            }),
        ));
        let replacement = dir.path().join("new.pdf");
        let pages = 6 + round;
        blank_packet(&replacement, pages);
        std::fs::rename(replacement, &paths[index]).unwrap();
        d.send(Message::Pdf(active, pdf_window::Message::FileChangedOnDisk));
        assert!(d.run_until(WAIT, |d| {
            d.pdf(id)
                .and_then(|p| p.viewer())
                .is_some_and(|v| v.page_count() == pages)
        }));
        let pdf = d.pdf(id).unwrap();
        assert_eq!(pdf.viewer().unwrap().current, wanted);
        assert!(pdf.reading.linked.enabled);
        assert_eq!(pdf.reading.linked.rates[1], rate);
        assert!(!pdf.split_view_active());
        assert_eq!(
            d.prev.windows[&id].pair().unwrap().other(active),
            Some(peer)
        );
        d.send(Message::Pair(
            id,
            active,
            peer,
            pdf_window::PaneAction::Activate,
        ));
        assert_eq!(d.prev.doc(id), peer);
    }
}

#[test]
fn property_p5_markdown_history_stale_images_and_mid_save_edits() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced::widget::text_editor::{Action, Edit};
    use prev::markdown::{LeaveChoice, MarkdownWindow, Message as M};
    fn reply(task: iced::Task<M>, accept: impl Fn(&M) -> bool) -> M {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg) = action
                && accept(&msg)
            {
                return msg;
            }
        }
        panic!("missing Markdown response")
    }
    let mut rng = Rng::new(0xc06e_0005);
    let dir = crate::app::test_folder();
    let paths = ["one", "two"].map(|folder| {
        let base = dir.path().join(folder);
        std::fs::create_dir(&base).unwrap();
        let path = base.join("notes.md");
        let color = if folder == "one" {
            [255u8, 0, 0]
        } else {
            [0, 0, 255]
        };
        ::image::RgbImage::from_pixel(48, 48, ::image::Rgb(color))
            .save(base.join("diagram.png"))
            .unwrap();
        std::fs::write(
            &path,
            format!(
                "# Heading\n\n{}\n\n![chart](diagram.png)",
                "word ".repeat(if folder == "one" { 2 } else { 6 })
            ),
        )
        .unwrap();
        path
    });
    let (mut md, open) = MarkdownWindow::open(paths[0].clone());
    let file = |task| reply(task, |m| matches!(m, M::FileLoaded(..)));
    let image = |task| reply(task, |m| matches!(m, M::ImageLoaded(..)));
    let save = |task| reply(task, |m| matches!(m, M::SaveFinished(..)));
    let first = file(open);
    let stale = image(md.update(first.clone()));
    let link = M::LinkClicked("../two/notes.md#heading".into());
    let mut load = file(md.update(link.clone()));
    for _ in 0..3 + rng.usize(4) {
        let _ = md.update(M::Back);
        let next = file(md.update(M::Forward));
        let _ = md.update(load);
        assert!(!md.has_content());
        load = next;
    }
    let fresh = image(md.update(load));
    let _ = md.update(fresh);
    let _ = md.update(stale);
    let _ = md.update(first);
    assert_eq!(
        md.path().canonicalize().unwrap(),
        paths[1].canonicalize().unwrap()
    );
    assert_eq!(md.counts().0, 9);
    let old = md.reading_preferences().0;
    let _ = md.update(M::ZoomIn);
    assert!(md.reading_preferences().0 > old);
    drop(md.view(&iced::Theme::Light));
    let _ = md.update(M::Export);
    let copy = dir.path().join("preview.png");
    let exported = reply(md.update(M::ExportTarget(Ok(Some(copy.clone())))), |m| {
        matches!(m, M::Exported(_))
    });
    assert!(matches!(exported, M::Exported(Ok(_))), "{exported:?}");
    let pixels = ::image::open(copy).unwrap().to_rgb8();
    assert!(pixels.pixels().any(|p| p.0 == [0, 0, 255]));
    assert!(!pixels.pixels().any(|p| p.0 == [255, 0, 0]));
    let _ = md.update(M::ToggleEdit);
    let insert = |c| M::EditAction(Action::Edit(Edit::Insert(c)));
    let _ = md.update(insert('X'));
    let saving = md.update(M::SaveEdit);
    let _ = md.update(insert('Y'));
    let _ = md.update(M::Back);
    let _ = md.update(M::LeaveDecision(LeaveChoice::Save));
    let again = md.update(save(saving));
    let returning = md.update(save(again));
    let _ = md.update(file(returning));
    assert_eq!(md.path(), paths[0]);
    assert!(std::fs::read_to_string(&paths[1]).unwrap().contains("XY"));
    let _ = md.update(M::ToggleEdit);
    let _ = md.update(insert('Z'));
    std::fs::write(&paths[0], "external replacement").unwrap();
    let result = save(md.update(M::SaveEdit));
    let _ = md.update(result);
    assert!(md.has_unsaved_edits() && md.save_failed());
    assert_eq!(
        std::fs::read_to_string(&paths[0]).unwrap(),
        "external replacement"
    );
}
