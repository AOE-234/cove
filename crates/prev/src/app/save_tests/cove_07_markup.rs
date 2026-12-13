mod highlight_eraser;
mod kept_appearance;

use super::*;
use iced::widget::text_editor::{self, Motion};
use mupdf::pdf::PdfDocument;
use prev::pdf::layout::Area;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::PdfMessage;
use prev::pdf::viewer::editing::ToolSetting;
use prev_pdf::annotation::Rgb;
use prev_pdf::geometry::Point;
use prev_store::settings::{CircleSize, EraserMode};

use super::fixture as common;

const CORAL: Rgb = Rgb::CREAM_CORAL;
const COBALT: Rgb = Rgb::from_rgb8(47, 95, 191);
const WAIT: Duration = Duration::from_secs(10);

fn fixture(annotations: &[&str]) -> (tempfile::TempDir, PathBuf) {
    fixture_with_content(annotations, b"")
}

fn fixture_with_content(annotations: &[&str], content: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.pdf");
    let references = (5..5 + annotations.len())
        .map(|index| format!("{index} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    // The font is its own numbered object, written after the annotations so
    // their numbers (5, 6, ...) stay as the tests expect. An inline font here
    // let MuPDF crash the test program now and then (problem 71): it frees a
    // closing document's object table before taking that document's inline
    // fonts out of its shared font cache, and a parallel test drawing the
    // same fixture compares against them in that gap. Fonts as numbered
    // objects are looked up without that comparison, as in nearly every real
    // PDF. `crates/prev-pdf/tests/store_race.rs` keeps the crash reproducible.
    let font = 5 + annotations.len();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 340 420] /Contents 4 0 R /Resources << /Font << /Helv {font} 0 R >> >> /Annots [{references}] >>").into_bytes(),
        common::stream_object("", content),
    ];
    objects.extend(
        annotations
            .iter()
            .map(|annotation| annotation.as_bytes().to_vec()),
    );
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    std::fs::write(&path, common::assemble_pdf(&objects)).unwrap();
    (dir, path)
}

const INK: &str = "<< /Type /Annot /Subtype /Ink /NM (ink) /Rect [49 279 151 281] /InkList [[50 280 150 280]] /BS << /W 2 /S /S >> /C [.12 .37 .82] /CA .8 /T (Teacher) /Subj (Work) >>";
const NOTE: &str = "<< /Type /Annot /Subtype /Text /NM (note) /Rect [87 273 101 287] /C [.7215686 .3411765 .2313725] /Contents (Original) >>";
const HIGHLIGHT: &str = "<< /Type /Annot /Subtype /Highlight /NM (highlight) /Rect [78 271 121 290] /QuadPoints [78 290 121 290 78 271 121 271] /C [1 .7 0] >>";
const TEXT: &str = "<< /Type /Annot /Subtype /FreeText /NM (text) /Rect [85 268 110 292] /DA (/Helv 12 Tf 0 g) /Contents (Grade) >>";

fn send(driver: &mut Driver, id: window::Id, message: pdf_window::Message) {
    driver.send(Message::Pdf(driver.prev.doc(id), message));
}

fn edit(driver: &mut Driver, id: window::Id, message: EditMessage) {
    send(driver, id, pdf_window::Message::Edit(message));
}

fn view(driver: &mut Driver, id: window::Id, message: PdfMessage) {
    send(driver, id, pdf_window::Message::Viewer(message));
}

fn setup(driver: &mut Driver, path: &Path, known: &str) -> window::Id {
    let id = driver.open(path);
    view(
        driver,
        id,
        PdfMessage::ViewChanged(Area {
            x: 0.,
            y: 0.,
            width: 700.,
            height: 720.,
        }),
    );
    if !known.is_empty() {
        assert!(driver.run_until(WAIT, |d| {
            d.pdf(id)
                .unwrap()
                .viewer()
                .unwrap()
                .annotation(0, known)
                .is_some()
        }));
    }
    id
}

fn point(driver: &Driver, id: window::Id, x: f32, y: f32) -> (f32, f32) {
    driver
        .pdf(id)
        .unwrap()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, Point::new(x, y))
        .unwrap()
}

fn click(driver: &mut Driver, id: window::Id, x: f32, y: f32) {
    let (x, y) = point(driver, id, x, y);
    view(
        driver,
        id,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    view(driver, id, PdfMessage::Release { x, y });
}

fn enter(driver: &mut Driver, id: window::Id, text: &str) {
    edit(
        driver,
        id,
        EditMessage::TextAction(text_editor::Action::Move(Motion::DocumentEnd)),
    );
    edit(
        driver,
        id,
        EditMessage::TextAction(text_editor::Action::Select(Motion::DocumentStart)),
    );
    edit(
        driver,
        id,
        EditMessage::TextAction(text_editor::Action::Edit(text_editor::Edit::Paste(
            std::sync::Arc::new(text.to_owned()),
        ))),
    );
}

fn assert_color(actual: Rgb, expected: Rgb) {
    let channels = |rgb: Rgb| [rgb.red, rgb.green, rgb.blue];
    for (actual, expected) in channels(actual).into_iter().zip(channels(expected)) {
        assert!(
            (actual - expected).abs() < 0.002,
            "expected {expected}, got {actual}"
        );
    }
}

fn note_appearance(path: &Path, id: &str, contents: &str, rgb: Rgb) {
    let pdf = PdfDocument::open(path.to_str().unwrap()).unwrap();
    let page = pdf.load_pdf_page(0).unwrap();
    let note = page
        .annotations()
        .find(|note| {
            note.object()
                .get_dict("NM")
                .unwrap()
                .and_then(|value| value.as_string().ok())
                .as_deref()
                == Some(id)
        })
        .unwrap();
    assert_eq!(note.contents().unwrap(), Some(contents));
    let object = note.object();
    let color = object.get_dict("C").unwrap().unwrap();
    let component = |i| color.get_array(i).unwrap().unwrap().as_float().unwrap();
    assert_color(Rgb::new(component(0), component(1), component(2)), rgb);
    let appearance = object
        .get_dict("AP")
        .unwrap()
        .unwrap()
        .get_dict("N")
        .unwrap()
        .unwrap();
    let box_ = appearance.get_dict("BBox").unwrap().unwrap();
    let values = [0, 1, 2, 3].map(|i| box_.get_array(i).unwrap().unwrap().as_float().unwrap());
    assert_eq!(values, [0.0, 0.0, 14.0, 14.0]);
    let stream = String::from_utf8(appearance.read_stream().unwrap()).unwrap();
    let fields: Vec<_> = stream.split_whitespace().collect();
    assert_eq!(&fields[..3], ["q", "/Pin", "gs"]);
    assert_eq!(fields[6], "rg");
    let value = |index: usize| fields[index].parse::<f32>().unwrap();
    assert_color(Rgb::new(value(3), value(4), value(5)), rgb);
}

fn evidence(path: &Path, name: &str) {
    if let Some(dir) = std::env::var_os("COVE_MARKUP_PDF_EVIDENCE") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(path, dir.join(name)).unwrap();
    }
}

fn written(
    driver: &mut Driver,
    id: window::Id,
    path: &Path,
    expected: impl Fn(&[Annotation]) -> bool,
) {
    let save = driver.prev.start_saving(driver.prev.doc(id));
    driver.add(save);
    // `Saved` means the file holds every edit; it can come before the
    // window has heard back about the last one, so the window's own copy
    // of the page (what the next check or pointer press reads) may still
    // be the one before. Wait for both before checking the window.
    assert!(driver.run_until(WAIT, |driver| {
        let pdf = driver.pdf(id).unwrap();
        pdf.save_state() == SaveState::Saved
            && !pdf.viewer().unwrap().has_edits_in_flight()
            && MupdfEngine
                .open(path)
                .and_then(|doc| doc.annotations(0))
                .is_ok_and(|annotations| expected(&annotations))
    }));
}

#[test]
fn markup_note_card_creates_a_cobalt_pin() {
    let (_dir, path) = fixture(&[]);
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "");
    edit(&mut driver, id, EditMessage::SetTool(Tool::Note));
    click(&mut driver, id, 90., 140.);
    assert!(driver.pdf(id).unwrap().editing_note());
    let note = driver
        .pdf(id)
        .unwrap()
        .viewer()
        .unwrap()
        .edit
        .text
        .as_ref()
        .unwrap()
        .annotation
        .id
        .clone();
    enter(&mut driver, id, "Cobalt note");
    edit(&mut driver, id, EditMessage::NoteColor(COBALT));
    edit(&mut driver, id, EditMessage::CommitText);
    written(&mut driver, id, &path, |annotations| annotations.len() == 1);
    note_appearance(&path, &note, "Cobalt note", COBALT);
    assert_eq!(
        driver.pdf(id).unwrap().viewer().unwrap().edit.note_color(),
        Rgb::from_channels(prev_store::settings::CREAM_CORAL)
    );
    assert_eq!(
        driver.pdf(id).unwrap().viewer().unwrap().edit.tool,
        Tool::Note
    );
    evidence(&path, "T1-cobalt-note.pdf");
}

#[test]
fn markup_note_text_and_color_share_one_undo() {
    let (_dir, path) = fixture(&[NOTE]);
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "note");
    click(&mut driver, id, 92., 138.);
    assert!(driver.pdf(id).unwrap().editing_note());
    enter(&mut driver, id, "Revised");
    edit(&mut driver, id, EditMessage::NoteColor(COBALT));
    edit(&mut driver, id, EditMessage::CommitText);
    written(&mut driver, id, &path, |marks| {
        marks[0].contents == "Revised"
    });
    note_appearance(&path, "note", "Revised", COBALT);
    evidence(&path, "T2-edited-note.pdf");

    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |marks| {
        marks[0].contents == "Original"
    });
    note_appearance(&path, "note", "Original", CORAL);
    evidence(&path, "T2-undone-note.pdf");

    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |marks| {
        marks[0].contents == "Revised"
    });
    note_appearance(&path, "note", "Revised", COBALT);
    evidence(&path, "T2-redone-note.pdf");
}

#[test]
fn markup_leaving_legacy_notes_unedited_preserves_file_and_mtime() {
    let (_dir, path) = fixture(&[
        "<< /Type /Annot /Subtype /Text /NM (uncolored) /Rect [87 273 101 287] /Contents (No color) >>",
        "<< /Type /Annot /Subtype /Text /NM (red) /Rect [117 273 131 287] /C [.9 .1 .1] /Contents (Red) >>",
    ]);
    let original = std::fs::read(&path).unwrap();
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "uncolored");
    for x in [92., 122.] {
        click(&mut driver, id, x, 138.);
        assert!(driver.pdf(id).unwrap().editing_note());
        edit(&mut driver, id, EditMessage::ToggleNoteColors);
        let dismiss = driver.prev.shortcut(driver.prev.doc(id), Action::Escape);
        driver.add(dismiss);
        assert!(driver.pdf(id).unwrap().editing_note());
        let dismiss = driver.prev.shortcut(driver.prev.doc(id), Action::Escape);
        driver.add(dismiss);
        assert!(!driver.pdf(id).unwrap().editing_note());
    }
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(WAIT, |driver| driver.closed.contains(&id)));
    assert_eq!(original, std::fs::read(&path).unwrap());
    assert_eq!(time, std::fs::metadata(&path).unwrap().modified().unwrap());
    evidence(&path, "T3-legacy-notes.pdf");
}

fn eraser(driver: &mut Driver, id: window::Id, size: CircleSize) {
    edit(driver, id, EditMessage::SetTool(Tool::Eraser));
    edit(
        driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraserMode(EraserMode::Circle), false),
    );
    edit(
        driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraserSize(size), false),
    );
}

fn sweep(driver: &mut Driver, id: window::Id, from: (f32, f32), to: (f32, f32), release: bool) {
    let (x, y) = point(driver, id, from.0, from.1);
    view(
        driver,
        id,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    let (x, y) = point(driver, id, to.0, to.1);
    view(driver, id, PdfMessage::Drag { x, y });
    if release {
        view(driver, id, PdfMessage::Release { x, y });
    }
}

fn split(path: &Path) -> Vec<Annotation> {
    let marks = MupdfEngine.open(path).unwrap().annotations(0).unwrap();
    let mark = marks
        .iter()
        .find(|annotation| annotation.id == "ink")
        .unwrap();
    let Kind::Ink(strokes) = &mark.kind else {
        panic!("ink missing")
    };
    assert_eq!(strokes.len(), 2);
    assert!(strokes.iter().all(|stroke| stroke.len() >= 2));
    assert!(strokes[0].last().unwrap().x < 93.0);
    assert!(strokes[1].first().unwrap().x > 107.0);
    assert_eq!(strokes[0][0], Point::new(50.0, 140.0));
    assert_eq!(*strokes[1].last().unwrap(), Point::new(150.0, 140.0));
    assert!(mark.rect.x0 <= 49.0 && mark.rect.x1 >= 151.0);
    marks
}

#[test]
fn markup_circle_splits_ink_and_keeps_other_marks() {
    let (_dir, path) = fixture(&[HIGHLIGHT, INK, NOTE, TEXT]);
    evidence(&path, "T4-T6-original-marks.pdf");
    let original = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "ink");
    eraser(&mut driver, id, CircleSize::Medium);
    sweep(&mut driver, id, (100., 110.), (100., 175.), true);
    written(&mut driver, id, &path, |marks| {
        marks
            .iter()
            .any(|a| matches!(&a.kind, Kind::Ink(paths) if paths.len() == 2))
    });
    let marked = split(&path);
    for index in [0, 2, 3] {
        assert_eq!(original[index], marked[index]);
    }
    assert_eq!(original[1].style, marked[1].style);
    assert_eq!(original[1].author, marked[1].author);
    evidence(&path, "T4-T6-split-marks.pdf");
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |marks| {
        marks[1].kind == original[1].kind
    });
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |marks| {
        marks[1].kind == marked[1].kind
    });
}

#[test]
fn markup_circle_full_erase_undo_restores_the_original_annotation_slot() {
    let (_dir, path) = fixture(&[HIGHLIGHT, INK, NOTE, TEXT]);
    let original = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "ink");
    eraser(&mut driver, id, CircleSize::Large);
    sweep(&mut driver, id, (47., 140.), (154., 140.), true);
    written(&mut driver, id, &path, |marks| {
        marks.len() == 3 && marks.iter().all(|a| a.id != "ink")
    });
    evidence(&path, "T5-removed-ink.pdf");
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |marks| marks == original);
    evidence(&path, "T5-restored-ink.pdf");
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |marks| {
        marks.len() == 3 && marks.iter().all(|a| a.id != "ink")
    });
    evidence(&path, "T5-redone-erase.pdf");
}

#[test]
fn markup_close_mid_circle_swipe_and_quit_right_after_release_both_save() {
    for quit in [false, true] {
        let (_dir, path) = fixture(&[INK]);
        let mut driver = Driver::new();
        let id = setup(&mut driver, &path, "ink");
        eraser(&mut driver, id, CircleSize::Medium);
        sweep(&mut driver, id, (100., 110.), (100., 175.), quit);
        if quit {
            driver.quit(id);
        } else {
            driver.send(Message::CloseRequested(id));
        }
        assert!(driver.run_until(WAIT, |driver| if quit {
            driver.exited
        } else {
            driver.closed.contains(&id)
        }));
        split(&path);
        evidence(
            &path,
            if quit {
                "T7-quit-after-release.pdf"
            } else {
                "T7-close-mid-swipe.pdf"
            },
        );
    }
}

#[test]
fn eraser_release_and_window_unfocus_both_return_to_idle_and_stop_erasing() {
    let (_dir, path) = fixture(&[INK, NOTE]);
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "ink");
    // 1. Pixel eraser: press-drag-release, then stray Drag/hover after release must NOT erase more.
    eraser(&mut driver, id, CircleSize::Medium);
    sweep(&mut driver, id, (100., 110.), (100., 175.), true);
    assert!(
        !driver.pdf(id).unwrap().viewer().unwrap().eraser_active(),
        "Pixel eraser must be Idle after release"
    );
    written(&mut driver, id, &path, |marks| {
        marks
            .iter()
            .any(|a| matches!(&a.kind, Kind::Ink(paths) if paths.len() == 2))
    });
    assert!(driver.run_until(WAIT, |d| {
        d.pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .annotation(0, "ink")
            .is_some_and(|a| matches!(&a.kind, Kind::Ink(paths) if paths.len() == 2))
    }));
    // Send a Drag over the remaining left half of ink without pressing again — must do nothing!
    let (hx, hy) = point(&driver, id, 65., 140.);
    view(&mut driver, id, PdfMessage::Drag { x: hx, y: hy });
    let still_two = driver
        .pdf(id)
        .unwrap()
        .viewer()
        .unwrap()
        .annotation(0, "ink")
        .is_some_and(|a| matches!(&a.kind, Kind::Ink(paths) if paths.len() == 2));
    assert!(
        still_two,
        "Hover move after release must erase nothing more"
    );

    // 2. Focus loss mid-erase returns BOTH Pixel and Object eraser to Idle cleanly.
    sweep(&mut driver, id, (60., 110.), (60., 175.), false);
    assert!(driver.pdf(id).unwrap().viewer().unwrap().eraser_active());
    #[cfg(target_os = "macos")]
    driver.send(Message::WindowUnfocused(id));
    #[cfg(not(target_os = "macos"))]
    view(&mut driver, id, PdfMessage::CancelPress);
    assert!(
        !driver.pdf(id).unwrap().viewer().unwrap().eraser_active(),
        "Window focus loss while erasing must return Pixel eraser to Idle"
    );

    // 3. Object eraser focus loss mid-drag returns to Idle and ignores subsequent hover Drag.
    edit(
        &mut driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraserMode(EraserMode::Object), false),
    );
    let (px, py) = point(&driver, id, 10., 10.);
    view(
        &mut driver,
        id,
        PdfMessage::Press {
            x: px,
            y: py,
            clicks: 1,
            link: None,
        },
    );
    assert!(driver.pdf(id).unwrap().viewer().unwrap().object_erasing());
    #[cfg(target_os = "macos")]
    driver.send(Message::WindowUnfocused(id));
    #[cfg(not(target_os = "macos"))]
    view(&mut driver, id, PdfMessage::CancelPress);
    assert!(!driver.pdf(id).unwrap().viewer().unwrap().eraser_active());
    let (nx, ny) = point(&driver, id, 94., 140.);
    view(&mut driver, id, PdfMessage::Drag { x: nx, y: ny });
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .annotation(0, "note")
            .is_some(),
        "Hover move after focus loss must not erase Note with Object eraser"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn share_customizer_opens_inline_and_persists_order_and_hidden() {
    let (_dir, path) = fixture(&[NOTE]);
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "note");
    driver.prev.focused = Some(id);
    driver.send(Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    )));
    assert!(
        driver.prev.windows[&id].share_customizer_open,
        "Share Customize must open the inline sheet inside the owning window"
    );
    assert!(
        !driver.prev.windows[&id].settings_open,
        "Share Customize must not jump to Settings"
    );
    driver.send(Message::ToggleShareEntry("messages".into(), false));
    assert!(
        driver
            .prev
            .settings
            .share_hidden
            .iter()
            .any(|s| s == "messages")
    );
    driver.send(Message::MoveShareEntry("mail".into(), -1));
    assert_eq!(
        driver.prev.settings.share_order.first().map(String::as_str),
        Some("mail")
    );
    driver.send(Message::RestoreShareDefaults);
    assert!(driver.prev.settings.share_hidden.is_empty());
    assert!(driver.prev.settings.share_order.is_empty());
    driver.send(Message::CloseShareCustomizer(id));
    assert!(!driver.prev.windows[&id].share_customizer_open);
}

mod favorite_safety;
