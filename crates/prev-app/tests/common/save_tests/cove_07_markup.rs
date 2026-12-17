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
    let dir = crate::app::test_folder();
    let path = dir.path().join("marked.pdf");
    let references = (5..5 + annotations.len())
        .map(|index| format!("{index} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    // Numbered indirect font avoids MuPDF's inline font cache race.
    let font = 5 + annotations.len();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 340 420] /Contents 4 0 R /Resources << /Font << /Helv {font} 0 R >> >> /Annots [{references}] >>").into_bytes(),
        common::stream_object("", content),
    ];
    objects.extend(annotations.iter().map(|a| a.as_bytes().to_vec()));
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
        assert!(driver.run_until(WAIT, |d| d.viewer(id).annotation(0, known).is_some()));
    }
    id
}

fn point(driver: &Driver, id: window::Id, x: f32, y: f32) -> (f32, f32) {
    driver
        .viewer(id)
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
    for action in [
        text_editor::Action::Move(Motion::DocumentEnd),
        text_editor::Action::Select(Motion::DocumentStart),
        text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
            text.to_owned(),
        ))),
    ] {
        edit(driver, id, EditMessage::TextAction(action));
    }
}

fn assert_color(actual: Rgb, expected: Rgb) {
    for (a, e) in [actual.red, actual.green, actual.blue].into_iter().zip([
        expected.red,
        expected.green,
        expected.blue,
    ]) {
        assert!((a - e).abs() < 0.002, "expected {e}, got {a}");
    }
}

fn note_appearance(path: &Path, id: &str, contents: &str, rgb: Rgb) {
    let pdf = PdfDocument::open(path.to_str().unwrap()).unwrap();
    let page = pdf.load_pdf_page(0).unwrap();
    let note = page
        .annotations()
        .find(|n| {
            n.object()
                .get_dict("NM")
                .unwrap()
                .and_then(|v| v.as_string().ok())
                .as_deref()
                == Some(id)
        })
        .unwrap();
    assert_eq!(note.contents().unwrap(), Some(contents));
    let object = note.object();
    let color = object.get_dict("C").unwrap().unwrap();
    let c = |i| color.get_array(i).unwrap().unwrap().as_float().unwrap();
    assert_color(Rgb::new(c(0), c(1), c(2)), rgb);
    let ap = object
        .get_dict("AP")
        .unwrap()
        .unwrap()
        .get_dict("N")
        .unwrap()
        .unwrap();
    let bbox = ap.get_dict("BBox").unwrap().unwrap();
    let values = [0, 1, 2, 3].map(|i| bbox.get_array(i).unwrap().unwrap().as_float().unwrap());
    assert_eq!(values, [0.0, 0.0, 14.0, 14.0]);
    let stream = String::from_utf8(ap.read_stream().unwrap()).unwrap();
    let fields: Vec<_> = stream.split_whitespace().collect();
    assert_eq!((&fields[..3], fields[6]), (&["q", "/Pin", "gs"][..], "rg"));
    let v = |i: usize| fields[i].parse::<f32>().unwrap();
    assert_color(Rgb::new(v(3), v(4), v(5)), rgb);
}

fn written(
    driver: &mut Driver,
    id: window::Id,
    path: &Path,
    expected: impl Fn(&[Annotation]) -> bool,
) {
    let save = driver.prev.start_saving(driver.prev.doc(id));
    driver.add(save);
    assert!(driver.run_until(WAIT, |d| {
        let pdf = d.pdf(id).unwrap();
        pdf.save_state() == SaveState::Saved
            && !pdf.viewer().unwrap().has_edits_in_flight()
            && MupdfEngine
                .open(path)
                .and_then(|doc| doc.annotations(0))
                .is_ok_and(|a| expected(&a))
    }));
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
    let mark = marks.iter().find(|a| a.id == "ink").unwrap();
    let Kind::Ink(strokes) = &mark.kind else {
        panic!("ink missing")
    };
    assert_eq!(strokes.len(), 2);
    assert!(strokes.iter().all(|s| s.len() >= 2));
    assert!(strokes[0].last().unwrap().x < 93.0 && strokes[1].first().unwrap().x > 107.0);
    assert_eq!(strokes[0][0], Point::new(50.0, 140.0));
    assert_eq!(*strokes[1].last().unwrap(), Point::new(150.0, 140.0));
    assert!(mark.rect.x0 <= 49.0 && mark.rect.x1 >= 151.0);
    marks
}

#[test]
fn markup_note_card_colors_undo_and_legacy_preservation() {
    // 1. New note with cobalt pin color keeps default tool color unchanged.
    let (_dir, path) = fixture(&[]);
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "");
    edit(&mut driver, id, EditMessage::SetTool(Tool::Note));
    click(&mut driver, id, 90., 140.);
    assert!(driver.pdf(id).unwrap().editing_note());
    let note = driver
        .viewer(id)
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
    written(&mut driver, id, &path, |a| a.len() == 1);
    note_appearance(&path, &note, "Cobalt note", COBALT);
    assert_eq!(
        (
            driver.viewer(id).edit.note_color(),
            driver.viewer(id).edit.tool
        ),
        (
            Rgb::from_channels(prev_store::settings::CREAM_CORAL),
            Tool::Note
        )
    );

    // 2. Editing text + color shares one Undo/Redo step.
    let (_dir, path) = fixture(&[NOTE]);
    let mut driver = Driver::timed(15);
    let id = setup(&mut driver, &path, "note");
    click(&mut driver, id, 92., 138.);
    assert!(driver.pdf(id).unwrap().editing_note());
    enter(&mut driver, id, "Revised");
    edit(&mut driver, id, EditMessage::NoteColor(COBALT));
    edit(&mut driver, id, EditMessage::CommitText);
    written(&mut driver, id, &path, |m| m[0].contents == "Revised");
    note_appearance(&path, "note", "Revised", COBALT);
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |m| m[0].contents == "Original");
    note_appearance(&path, "note", "Original", CORAL);
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |m| m[0].contents == "Revised");
    note_appearance(&path, "note", "Revised", COBALT);

    // 3. Inspecting legacy notes without editing preserves bytes and mtime.
    let (_dir, path) = fixture(&[
        "<< /Type /Annot /Subtype /Text /NM (uncolored) /Rect [87 273 101 287] /Contents (No color) >>",
        "<< /Type /Annot /Subtype /Text /NM (red) /Rect [117 273 131 287] /C [.9 .1 .1] /Contents (Red) >>",
    ]);
    let (original, time) = (
        std::fs::read(&path).unwrap(),
        std::fs::metadata(&path).unwrap().modified().unwrap(),
    );
    let mut driver = Driver::new();
    let id = setup(&mut driver, &path, "uncolored");
    for x in [92., 122.] {
        click(&mut driver, id, x, 138.);
        assert!(driver.pdf(id).unwrap().editing_note());
        edit(&mut driver, id, EditMessage::ToggleNoteColors);
        for open in [true, false] {
            let dismiss = driver.prev.shortcut(driver.prev.doc(id), Action::Escape);
            driver.add(dismiss);
            assert_eq!(driver.pdf(id).unwrap().editing_note(), open);
        }
    }
    driver.close_and_wait(id, WAIT);
    assert_eq!(
        (
            std::fs::read(&path).unwrap(),
            std::fs::metadata(&path).unwrap().modified().unwrap()
        ),
        (original, time)
    );
}

#[test]
fn markup_circle_eraser_split_full_erase_close_quit_and_focus_loss() {
    // 1. Circle split keeps sibling marks and round-trips Undo/Redo.
    let (_dir, path) = fixture(&[HIGHLIGHT, INK, NOTE, TEXT]);
    let original = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    let mut driver = Driver::timed(15);
    let id = setup(&mut driver, &path, "ink");
    eraser(&mut driver, id, CircleSize::Medium);
    sweep(&mut driver, id, (100., 110.), (100., 175.), true);
    written(&mut driver, id, &path, |m| {
        m.iter()
            .any(|a| matches!(&a.kind, Kind::Ink(p) if p.len() == 2))
    });
    let marked = split(&path);
    for i in [0, 2, 3] {
        assert_eq!(original[i], marked[i]);
    }
    assert_eq!(
        (original[1].style, &original[1].author),
        (marked[1].style, &marked[1].author)
    );
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |m| m[1].kind == original[1].kind);
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |m| m[1].kind == marked[1].kind);

    // 2. Full erase undo restores original annotation slot.
    let (_dir, path) = fixture(&[HIGHLIGHT, INK, NOTE, TEXT]);
    let original = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    let mut driver = Driver::timed(15);
    let id = setup(&mut driver, &path, "ink");
    eraser(&mut driver, id, CircleSize::Large);
    sweep(&mut driver, id, (47., 140.), (154., 140.), true);
    written(&mut driver, id, &path, |m| {
        m.len() == 3 && m.iter().all(|a| a.id != "ink")
    });
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, &path, |m| m == original);
    edit(&mut driver, id, EditMessage::Redo);
    written(&mut driver, id, &path, |m| {
        m.len() == 3 && m.iter().all(|a| a.id != "ink")
    });

    // 3. Close mid-swipe and Quit right after release both save the split.
    for quit in [false, true] {
        let (_dir, path) = fixture(&[INK]);
        let mut driver = Driver::new();
        let id = setup(&mut driver, &path, "ink");
        eraser(&mut driver, id, CircleSize::Medium);
        sweep(&mut driver, id, (100., 110.), (100., 175.), quit);
        if quit {
            driver.quit_and_wait(id, WAIT);
        } else {
            driver.close_and_wait(id, WAIT);
        }
        split(&path);
    }

    // 4. Release and focus loss return both Pixel and Object eraser to Idle.
    let (_dir, path) = fixture(&[INK, NOTE]);
    let mut driver = Driver::timed(15);
    let id = setup(&mut driver, &path, "ink");
    eraser(&mut driver, id, CircleSize::Medium);
    sweep(&mut driver, id, (100., 110.), (100., 175.), true);
    assert!(!driver.viewer(id).eraser_active());
    written(&mut driver, id, &path, |m| {
        m.iter()
            .any(|a| matches!(&a.kind, Kind::Ink(p) if p.len() == 2))
    });
    let two_strokes = |d: &Driver| {
        d.viewer(id)
            .annotation(0, "ink")
            .is_some_and(|a| matches!(&a.kind, Kind::Ink(p) if p.len() == 2))
    };
    assert!(driver.run_until(WAIT, two_strokes));
    let (hx, hy) = point(&driver, id, 65., 140.);
    view(&mut driver, id, PdfMessage::Drag { x: hx, y: hy });
    assert!(two_strokes(&driver), "hover after release must not erase");

    let unfocus = |d: &mut Driver| {
        d.send(Message::WindowUnfocused(id));
        #[cfg(not(target_os = "macos"))]
        view(d, id, PdfMessage::CancelPress);
    };
    sweep(&mut driver, id, (60., 110.), (60., 175.), false);
    assert!(driver.viewer(id).eraser_active());
    unfocus(&mut driver);
    assert!(!driver.viewer(id).eraser_active());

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
    assert!(driver.viewer(id).object_erasing());
    unfocus(&mut driver);
    assert!(!driver.viewer(id).eraser_active());
    let (nx, ny) = point(&driver, id, 94., 140.);
    view(&mut driver, id, PdfMessage::Drag { x: nx, y: ny });
    assert!(driver.viewer(id).annotation(0, "note").is_some());
}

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
        driver.prev.windows[&id].share_customizer_open && !driver.prev.windows[&id].settings_open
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
    assert!(
        driver.prev.settings.share_hidden.is_empty() && driver.prev.settings.share_order.is_empty()
    );
    driver.send(Message::CloseShareCustomizer(id));
    assert!(!driver.prev.windows[&id].share_customizer_open);
}

mod favorite_safety;

mod pen_sweep;
