//! Seeded deterministic property and state-machine stress tests turning past
//! Cove bugs into permanent randomized oracles.
//!
//! Randomized cases use a zero-dependency deterministic PRNG (`SplitMix64`) and
//! print the exact seed on failure so any discovered counterexample replays
//! identically on the first try.

use std::time::Duration;

use iced::window;
use prev::pdf::layout::{Area, ViewMode, layout as build_layout};
use prev::pdf::markup::Tool;
use prev::pdf::viewer::PdfMessage;
use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
use prev::pdf::window::{self as pdf_window, laser};
use prev::saving::SaveState;
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Point, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::settings::EraserMode;

use super::save_tests::{
    Driver, blank_packet, form_in_folder, isolate_stores, note, notes_on_disk, replace_on_disk,
};
use super::{Content, Message, tabs};

#[path = "../../../test_rng.rs"]
pub(super) mod random;
use random::Rng;

mod random_hands;

impl Rng {
    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32);
        lo + unit * (hi - lo)
    }

    fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

const WAIT: Duration = Duration::from_secs(10);

fn wait_edits(driver: &mut Driver, id: window::Id, msg: &str) {
    assert!(
        driver.run_until(WAIT, |d| {
            d.pdf(id)
                .and_then(|p| p.viewer())
                .is_some_and(|v| !v.has_edits_in_flight())
        }),
        "{msg}"
    );
}

fn save_to(driver: &Driver, id: window::Id, path: &std::path::Path) {
    let out = path.to_owned();
    iced::futures::executor::block_on(driver.viewer(id).handle.save(Box::new(move |bytes| {
        std::fs::write(&out, bytes).map_err(|e| e.to_string())
    })))
    .expect("worker replied")
    .expect("save succeeded");
}

fn drag_gesture(driver: &mut Driver, doc: super::DocId, start: (f32, f32), points: &[(f32, f32)]) {
    driver.send_viewer(
        doc,
        PdfMessage::Press {
            x: start.0,
            y: start.1,
            clicks: 1,
            link: None,
        },
    );
    let mut last = start;
    for &(x, y) in points {
        driver.send_viewer(doc, PdfMessage::Drag { x, y });
        last = (x, y);
    }
    driver.send_viewer(
        doc,
        PdfMessage::Release {
            x: last.0,
            y: last.1,
        },
    );
}

/// Where a mark stands: its box, then every point of its strokes.
fn places(mark: &Annotation) -> Vec<f32> {
    let rect = mark.rect;
    let mut places = vec![rect.x0, rect.y0, rect.x1, rect.y1];
    if let Kind::Ink(strokes) = &mark.kind {
        places.extend(strokes.iter().flatten().flat_map(|at| [at.x, at.y]));
    }
    places
}

/// Property 1: Randomized Pen strokes, Circle/Object Eraser swipes, Sticky Notes,
/// Undo, and Redo always produce a valid MuPDF-readable PDF on Save/Reload,
/// and full Undo drains cleanly back to zero edits.
#[test]
fn property_markup_undo_redo_circle_eraser_and_save_reload() {
    isolate_stores();
    for seed in [0xC07E_0001_u64, 0xC07E_0002, 0xC07E_0003] {
        let mut rng = Rng::new(seed);
        let dir = crate::app::test_folder();
        let path = dir.path().join("stress-markup.pdf");
        blank_packet(&path, 3);

        let (mut driver, id) = Driver::new().with_file(&path);
        let doc = driver.prev.doc(id);
        driver.send_viewer(
            doc,
            PdfMessage::ViewChanged(Area {
                x: 0.0,
                y: 0.0,
                width: 900.0,
                height: 700.0,
            }),
        );
        assert!(driver.run_until(WAIT, |d| d.viewer(id).layout.page_area(0).is_some()));
        let area = driver
            .viewer(id)
            .layout
            .page_area(0)
            .expect("page 0 laid out");

        for step in 0..24 {
            match rng.usize(10) {
                0..=3 => {
                    driver.send_edit(doc, EditMessage::SetTool(Tool::Draw));
                    let x0 = area.x + rng.f32_range(40.0, area.width - 80.0);
                    let y0 = area.y + rng.f32_range(40.0, area.height - 80.0);
                    let mut pts: Vec<_> = (1..=4)
                        .map(|k| {
                            (
                                (x0 + k as f32 * rng.f32_range(-18.0, 22.0))
                                    .clamp(area.x + 12.0, area.right() - 12.0),
                                (y0 + k as f32 * rng.f32_range(-18.0, 22.0))
                                    .clamp(area.y + 12.0, area.bottom() - 12.0),
                            )
                        })
                        .collect();
                    pts.push((x0 + 20.0, y0 + 15.0));
                    drag_gesture(&mut driver, doc, (x0, y0), &pts);
                }
                op @ 4..=6 => {
                    let circle = op <= 5;
                    let mode = if circle {
                        EraserMode::Circle
                    } else {
                        EraserMode::Object
                    };
                    driver.send_edit(
                        doc,
                        EditMessage::ToolSetting(ToolSetting::EraserMode(mode), false),
                    );
                    driver.send_edit(doc, EditMessage::SetTool(Tool::Eraser));
                    let x0 = area.x + rng.f32_range(30.0, area.width - 60.0);
                    let y0 = area.y + rng.f32_range(30.0, area.height - 60.0);
                    let (dx, dy) = if circle { (45.0, 25.0) } else { (40.0, 30.0) };
                    drag_gesture(&mut driver, doc, (x0, y0), &[(x0 + dx, y0 + dy)]);
                    if circle {
                        driver.send_edit(doc, EditMessage::FinishCircleErase);
                    }
                }
                7 => driver.send_edit(
                    doc,
                    EditMessage::PasteText(format!("Grade {seed:#x} step {step}"), None),
                ),
                8 => driver.send_edit(doc, EditMessage::Undo),
                _ => driver.send_edit(doc, EditMessage::Redo),
            }
            wait_edits(&mut driver, id, "an edit did not settle");
        }

        let check_path = dir.path().join("reloaded.pdf");
        save_to(&driver, id, &check_path);
        let reopened = MupdfEngine
            .open(&check_path)
            .unwrap_or_else(|e| panic!("seed {seed:#x}: MuPDF validation failed: {e}"));
        assert_eq!(reopened.page_count().unwrap(), 3);
        let viewer = driver.viewer(id);
        assert!(
            viewer.edit.history.labels().undo.is_some(),
            "seed {seed:#x}: no edits"
        );
        let sorted = |marks: &[Annotation]| {
            let mut marks = marks.to_vec();
            marks.sort_by(|a, b| a.id.cmp(&b.id));
            marks
        };
        for page in 0..3 {
            let visible = viewer
                .markup
                .get(&page)
                .map_or(&[][..], |m| m.annotations.as_slice());
            if page == 0 {
                assert!(!visible.is_empty(), "seed {seed:#x}: blank first page");
            }
            let read = sorted(&reopened.annotations(page).unwrap());
            let shown = sorted(visible);
            assert_eq!(read.len(), shown.len(), "seed {seed:#x}: page {page}");
            for (read, shown) in read.iter().zip(&shown) {
                assert_eq!((&read.id, &read.contents), (&shown.id, &shown.contents));
                let (read, shown) = (places(read), places(shown));
                assert!(
                    read.len() == shown.len()
                        && read.iter().zip(&shown).all(|(a, b)| (a - b).abs() < 0.01),
                    "seed {seed:#x}: page {page}: {read:?}, shown {shown:?}"
                );
            }
        }

        let mut guard = 0;
        while driver.viewer(id).edit.history.labels().undo.is_some() {
            guard += 1;
            assert!(guard < 120, "seed {seed:#x}: undo history loop");
            driver.send_edit(doc, EditMessage::Undo);
            wait_edits(
                &mut driver,
                id,
                &format!("seed {seed:#x}: undo never settled"),
            );
        }
        assert!(guard > 0 && driver.viewer(id).edit.history.labels().redo.is_some());

        let clean_path = dir.path().join("after-full-undo.pdf");
        save_to(&driver, id, &clean_path);
        let reopened_clean = MupdfEngine.open(&clean_path).unwrap();
        assert_eq!(reopened_clean.page_count().unwrap(), 3);
        for page in 0..3 {
            let leftover = reopened_clean.annotations(page).unwrap();
            assert!(
                leftover.is_empty(),
                "seed {seed:#x} page {page}: {leftover:?}"
            );
        }
    }
}

/// Property 2: Across all 4 page rotations (0/90/180/270), mixed sizes, modes, and zooms,
/// coordinate transforms roundtrip cleanly and 4 quarter-turns restore exact dimensions.
#[test]
fn property_four_rotation_geometry_roundtrip_and_bounds() {
    let seed = 0xC07E_0490_u64;
    let mut rng = Rng::new(seed);
    let base_sizes = [
        Size::new(612.0, 792.0),
        Size::new(595.0, 842.0),
        Size::new(792.0, 612.0),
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
            rotations[i] = rng.usize(4) as u8;
            if rotations[i] % 2 == 1 {
                *size = Size::new(size.height, size.width);
            }
        }
        let mode = modes[rng.usize(modes.len())];
        let current = rng.usize(sizes.len());
        let zoom = rng.f32_range(0.5, 4.0);
        let viewport = Size::new(rng.f32_range(420.0, 1728.0), rng.f32_range(360.0, 1117.0));
        let lay = build_layout(mode, &sizes, current, zoom, viewport);
        assert!(
            lay.content.width.is_finite()
                && lay.content.height.is_finite()
                && lay.content.width > 0.0
                && lay.content.height > 0.0,
            "trial {trial}: {:?}",
            lay.content
        );
        for page in 0..sizes.len() {
            let expected = mode != ViewMode::SinglePage || page == current;
            assert_eq!(lay.page_area(page).is_some(), expected);
            let Some(area) = lay.page_area(page) else {
                continue;
            };
            assert!(
                area.width.is_finite()
                    && area.height.is_finite()
                    && area.width > 0.0
                    && area.height > 0.0
            );
            for _ in 0..4 {
                let pt = Point::new(
                    rng.f32_range(0.0, sizes[page].width),
                    rng.f32_range(0.0, sizes[page].height),
                );
                let (dx, dy) = lay.to_document(page, pt).unwrap();
                assert!(dx.is_finite() && dy.is_finite());
                let back = lay.to_page(page, dx, dy).unwrap();
                assert!(
                    (back.x - pt.x).abs() < 0.02 && (back.y - pt.y).abs() < 0.02,
                    "trial {trial} rot={}: {pt:?} -> {back:?}",
                    rotations[page] * 90
                );
            }
        }
    }

    isolate_stores();
    let dir = crate::app::test_folder();
    let path = dir.path().join("rotate-roundtrip.pdf");
    blank_packet(&path, 2);
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    let orig = driver.viewer(id).info.page_sizes[0];
    for step in 0..4 {
        driver.page_action(doc, pdf_window::PageAction::RotateRight);
        assert!(driver.run_until(WAIT, |d| {
            d.pdf(id)
                .and_then(|p| p.viewer())
                .is_some_and(|v| !v.page_change_pending() && !v.has_edits_in_flight())
        }));
        let cur = driver.viewer(id).info.page_sizes[0];
        let (ew, eh) = if step % 2 == 0 {
            (orig.height, orig.width)
        } else {
            (orig.width, orig.height)
        };
        assert!((cur.width - ew).abs() < 0.5 && (cur.height - eh).abs() < 0.5);
    }
}

/// Property 3: Across randomized edit + external-replacement sequences, Cove NEVER
/// overwrites a file replaced on disk, while Export recovers the user's edits cleanly.
#[test]
fn property_external_file_replacement_never_overwritten() {
    isolate_stores();
    for seed in [0xC07E_5A7E_u64, 0xC07E_5A7F, 0xC07E_5A80] {
        let mut rng = Rng::new(seed);
        let dir = crate::app::test_folder();
        let path = dir.path().join("student-work.pdf");
        blank_packet(&path, 2);

        let (mut driver, id) = Driver::timed(600_000).with_file(&path);
        let doc = driver.prev.doc(id);
        let grade_text = format!("Verified grade seed={seed:#x}");
        for k in 0..(1 + rng.usize(3)) {
            let text = if k == 0 {
                grade_text.clone()
            } else {
                format!("Extra note {k}")
            };
            driver.send_edit(doc, EditMessage::PasteText(text, None));
        }
        wait_edits(
            &mut driver,
            id,
            &format!("seed {seed:#x}: edits never settled"),
        );

        let replacement_tmp = dir.path().join("external-new.pdf");
        blank_packet(&replacement_tmp, 4);
        let external_bytes = std::fs::read(&replacement_tmp).unwrap();
        if rng.bool() {
            std::fs::rename(&replacement_tmp, &path).unwrap();
        } else {
            std::fs::write(&path, &external_bytes).unwrap();
            let _ = std::fs::remove_file(&replacement_tmp);
        }

        driver.send(Message::CloseRequested(id));
        assert!(
            driver.run_until(WAIT, |d| d.prev.save_state(doc) == SaveState::Failed),
            "seed {seed:#x}: the save was never refused"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            external_bytes,
            "seed {seed:#x}: overwrote!"
        );

        let recovered = dir.path().join("recovered-export.pdf");
        driver.export(id, &[], &recovered);
        assert!(driver.run_until(Duration::from_secs(15), |_| recovered.is_file()));
        assert_eq!(std::fs::read(&path).unwrap(), external_bytes);
        let reopened = MupdfEngine.open(&recovered).unwrap();
        assert_eq!(reopened.page_count().unwrap(), 2);
        let notes: Vec<String> = reopened
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|a| a.contents)
            .collect();
        assert!(notes.iter().any(|c| c.contains(&grade_text)), "{notes:?}");
    }
}

/// Laser strokes and toolbar changes must leave both PDFs clean.
#[test]
fn property_laser_markup_autohide_tabbar_state_machine() {
    use laser::Event::*;
    use pdf_window::{Customize, Message as Pdf};
    isolate_stores();
    let _floating_guard = prev::ui::component::scoped_floating_bars(false);

    let dir = crate::app::test_folder();
    let (first, second) = (dir.path().join("tab-a.pdf"), dir.path().join("tab-b.pdf"));
    blank_packet(&first, 2);
    blank_packet(&second, 2);

    let mut driver = Driver::new();
    driver.prev.settings.open_in_tabs = true;
    let id = driver.open(&first);
    let tab_a = driver.prev.doc(id);
    let open_b = driver.prev.open_paths(vec![second.clone()]);
    driver.add(open_b);
    assert!(driver.run_until(WAIT, |d| {
        d.prev.windows[&id].tabs.len() == 2 && d.pdf(id).and_then(|p| p.viewer()).is_some()
    }));
    let tab_b = driver.prev.tab_showing(&second).unwrap();

    for tab in [tab_a, tab_b] {
        let pdf = |message| Message::Pdf(tab, message);
        for message in [
            Message::Strip(id, tabs::StripMessage::Select(tab)),
            pdf(Pdf::Laser(SetActive(true))),
            pdf(Pdf::Laser(SetTail(true))),
            pdf(Pdf::Laser(SetColor(laser::PRESETS[0].0))),
            pdf(Pdf::Laser(Press(iced::Point::new(150., 200.)))),
            pdf(Pdf::Laser(Move(iced::Point::new(174., 212.)))),
            pdf(Pdf::Laser(Release)),
            Message::AutoHideToolbarToggled(true),
            pdf(Pdf::ToggleMarkupBar),
            pdf(Pdf::Customize(Customize::Open)),
            pdf(Pdf::Customize(Customize::Done)),
            Message::AutoHideToolbarToggled(false),
            pdf(Pdf::Laser(Toggle)),
            pdf(Pdf::Laser(SetActive(false))),
        ] {
            let moving = matches!(&message, Message::Pdf(_, Pdf::Laser(Move(_))));
            driver.send(message);
            if moving {
                assert!(driver.prev.pdf_mut(tab).unwrap().laser_active());
            }
            for doc_id in [tab_a, tab_b] {
                let Content::Document(d) = &driver.prev.tab(doc_id).unwrap().content else {
                    panic!("expected PDF tab");
                };
                assert_eq!(d.pdf.as_deref().unwrap().edits(), 0);
            }
            let _ = driver.prev.view(id);
        }
    }
}

#[test]
fn property_p1_same_name_edits_rename_trash_export_and_close() {
    let mut rng = Rng::new(0xc06e_0001);
    for quit in [false, true] {
        let (_a, a) = form_in_folder();
        let (_b, b) = form_in_folder();
        let (target, other) = if rng.bool() { (a, b) } else { (b, a) };
        let untouched = std::fs::read(&other).unwrap();
        let mut d = Driver::new();
        d.prev.settings.open_in_tabs = false;
        d.prev.settings.ask_before_trash = true;
        let (id, peer) = (d.open(&target), d.open(&other));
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
        assert!(d.run_until(WAIT, |d| {
            d.pdf(id)
                .is_some_and(|pdf| pdf.path() == renamed && !pdf.name_popover_open())
        }));
        d.edit(id, note("second edit"));
        if quit {
            d.quit_and_wait(id, WAIT);
        } else {
            d.close_and_wait(id, WAIT);
        }
        assert!(!target.exists());
        assert_eq!(notes_on_disk(&renamed), [grade, "second edit".into()]);
        assert_eq!(std::fs::read(&other).unwrap(), untouched);

        // A stale trash confirmation must never move a replacement at the same path.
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
    let (photo, copy) = (dir.path().join("grade.png"), dir.path().join("export.png"));
    let original = ::image::RgbImage::from_pixel(160, 120, ::image::Rgb([255, 255, 255]));
    original.save(&photo).unwrap();
    let (mut d, id) = Driver::new().with_file(&photo);
    d.open_photo_markup(id, Some(&format!("Score {}", rng.usize(101))), WAIT);
    d.export_photo_png(id, &copy);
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
    d.send_viewer(first, PdfMessage::GoTo { page, point: None });
    let show = d.prev.shortcut(first, Action::Thumbnails);
    d.add(show);
    d.send(Message::Pdf(
        first,
        pdf_window::Message::ThumbnailPressed(page),
    ));
    assert!(d.viewer(id).selected_pages.contains(&page));
    let hide = d.prev.shortcut(first, Action::HideSidebar);
    d.add(hide);
    assert!(d.pdf(id).unwrap().sidebar().is_none());
    assert!(d.viewer(id).selected_pages.is_empty() && d.viewer(id).target_pages() == [page]);

    for split in [true, false] {
        let task = d
            .prev
            .pdf_mut(first)
            .unwrap()
            .shortcut(Action::ToggleSplitView)
            .unwrap();
        d.add(task.map(move |msg| Message::Pdf(first, msg)));
        let pdf = d.pdf(id).unwrap();
        assert_eq!(
            (pdf.split_view_active(), pdf.viewer().unwrap().current),
            (split, page)
        );
    }
    let open = d.prev.open_paths(vec![paths[1].clone()]);
    d.add(open);
    assert!(d.run_until(WAIT, |d| {
        d.prev.windows[&id].tabs.len() == 2 && d.pdf(id).and_then(|p| p.viewer()).is_some()
    }));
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
        d.send_viewer(
            active,
            PdfMessage::GoTo {
                page: wanted,
                point: None,
            },
        );
        let pages = 6 + round;
        let replacement = dir.path().join("new.pdf");
        blank_packet(&replacement, pages);
        replace_on_disk(&paths[index], &std::fs::read(&replacement).unwrap());
        d.send(Message::Pdf(active, pdf_window::Message::FileChangedOnDisk));
        assert!(d.run_until(WAIT, |d| {
            d.pdf(id)
                .and_then(|p| p.viewer())
                .is_some_and(|v| v.page_count() == pages)
        }));
        let pdf = d.pdf(id).unwrap();
        assert_eq!(pdf.viewer().unwrap().current, wanted);
        assert!(
            pdf.reading.linked.enabled
                && pdf.reading.linked.rates[1] == rate
                && !pdf.split_view_active()
        );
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
    let paths = [("one", [255u8, 0, 0], 2), ("two", [0, 0, 255], 6)].map(|(folder, color, n)| {
        let base = dir.path().join(folder);
        std::fs::create_dir(&base).unwrap();
        let path = base.join("notes.md");
        ::image::RgbImage::from_pixel(48, 48, ::image::Rgb(color))
            .save(base.join("diagram.png"))
            .unwrap();
        std::fs::write(
            &path,
            format!(
                "# Heading\n\n{}\n\n![chart](diagram.png)",
                "word ".repeat(n)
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
    let mut load = file(md.update(M::LinkClicked("../two/notes.md#heading".into())));
    for _ in 0..3 + rng.usize(4) {
        let _ = md.update(M::Back);
        let next = file(md.update(M::Forward));
        let _ = md.update(load);
        assert!(!md.has_content());
        load = next;
    }
    let fresh = image(md.update(load));
    for m in [fresh, stale, first] {
        let _ = md.update(m);
    }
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
    assert!(
        pixels.pixels().any(|p| p.0 == [0, 0, 255]) && !pixels.pixels().any(|p| p.0 == [255, 0, 0])
    );
    let insert = |c| M::EditAction(Action::Edit(Edit::Insert(c)));
    let _ = md.update(M::ToggleEdit);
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
