use super::*;
use iced::{Event, Point, Size, keyboard, mouse};
use prev_app::{
    External,
    image::window::Message as Img,
    shortcuts::{self, Action as Command},
};
use prev_test_kit::{ImageFixture, place::App};
use reading::{label_bounds, laid_out_labels, pump, toolbar_click, toolbar_click_label};
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

#[path = "folder_run/clear.rs"]
mod clear;
#[path = "folder_run/marked.rs"]
mod marked;
#[path = "folder_run/unseen.rs"]
mod unseen;

const NEXT: &str = "Next File";
const FINDER: &str = "Show in Finder";
const DETAILS: &str = "Details";

fn class(files: &[(&str, Vec<u8>)], denied: &[&str]) -> App {
    reading::load_toolbar_picture_fonts();
    let mut app = App::open_with(
        files[0].0,
        |path| {
            for (name, bytes) in files {
                let path = path.with_file_name(name);
                fs::write(&path, bytes).unwrap();
                if denied.contains(name) {
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o0)).unwrap();
                }
            }
        },
        reading::held,
    );
    app.frame(28., Size::new(1000., 700.), false);
    land(&mut app, files[0].0);
    side(&mut app, Action::Bar(Mode::Always));
    side(&mut app, Action::Edge(Edge::Bottom));
    app
}

fn side(app: &mut App, action: Action) {
    let message = Outside::new(action);
    let Content::Document(d) = &app.window().active_tab().content else {
        panic!()
    };
    if d.pdf.is_some() {
        app.send_pdf(Pdf::Side(message))
    } else if d.images.is_some() {
        app.send_image(Img::Side(message))
    } else {
        app.send_markdown(Md::Side(message))
    }
}

fn at(app: &App) -> String {
    let Content::Document(d) = &app.window().active_tab().content else {
        panic!()
    };
    let f = d.folder().expect("every file keeps its folder");
    let path = f.files.get(f.current).unwrap_or(&d.path);
    path.file_name().unwrap().to_string_lossy().into_owned()
}

fn settle_for(app: &mut App, time: Duration, mut done: impl FnMut(&mut App) -> bool) -> bool {
    let start = Instant::now();
    loop {
        pump(app);
        app.settle(vec![]);
        if done(app) {
            return true;
        }
        if start.elapsed() > time {
            return false;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn land(app: &mut App, name: &str) {
    let landed = settle_for(app, Duration::from_secs(20), |app| {
        at(app) == name && app.prev.open_batches.is_empty() && {
            let labels = laid_out_labels(app);
            labels.iter().any(|(t, _)| t.contains(name))
                && (app_folder(app).files.len() == 1
                    || labels.iter().any(|(t, _)| t.contains(" of ")))
                && !labels.iter().any(|(t, _)| t.starts_with("Opening"))
        }
    });
    assert!(
        landed,
        "never reached {name}; still at {}, showing {:?}",
        at(app),
        laid_out_labels(app)
    );
}

fn press(app: &mut App, key: Named, modifiers: Modifiers) -> bool {
    let key = Key::Named(key);
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers,
        location: keyboard::Location::Standard,
        text: None,
        repeat: false,
    });
    let mut messages = vec![];
    let (_, statuses) = app.probe(|probe| probe.update(&[event], &mut messages));
    app.deliver(messages);
    let free = statuses == [iced::event::Status::Ignored];
    if free {
        app.send(Message::Key(app.id, key, modifiers));
    }
    app.settle(vec![]);
    free
}

fn step(app: &mut App, forward: bool) -> bool {
    let key = if forward {
        Named::ArrowRight
    } else {
        Named::ArrowLeft
    };
    press(app, key, Modifiers::ALT)
}

fn shows(app: &mut App, text: &str) -> bool {
    laid_out_labels(app).iter().any(|(t, _)| t.contains(text))
}

fn trouble() -> (Vec<(&'static str, Vec<u8>)>, [&'static str; 5]) {
    let pdf = form_pdf();
    let files = vec![
        ("01 Good.pdf", pdf.clone()),
        ("02 Empty.pdf", vec![]),
        ("03 Damaged.pdf", b"%PDF-1.7\nnot a document".to_vec()),
        (
            "04 Word file.pdf",
            b"PK\x03\x04 a renamed document".to_vec(),
        ),
        ("05 Locked.pdf", protect_pdf(&pdf, "secret")),
        ("06 No access.pdf", pdf),
        ("07 Good.md", b"# Work\n\nFine".to_vec()),
        ("08 Empty.heic", vec![]),
        ("09 Damaged.jpg", b"\xff\xd8\xff\xe0garbage".to_vec()),
        ("10 Damaged.svg", b"<svg><rect".to_vec()),
        ("11 Empty.svg", vec![]),
        ("12 No access.jpg", b"\xff\xd8\xff\xe0".to_vec()),
        ("13 Not text.md", b"# heading\xff".to_vec()),
        ("14 No access.md", b"# hi".to_vec()),
        ("15 No access.svg", b"<svg/>".to_vec()),
    ];
    let denied = [
        "06 No access.pdf",
        "12 No access.jpg",
        "14 No access.md",
        "15 No access.svg",
        "",
    ];
    (files, denied)
}

fn reason(name: &str) -> Option<&'static str> {
    Some(match name {
        n if n.contains("Good") => return None,
        n if n.contains("Empty") => "This file is empty",
        n if n.contains("No access") => "isn't allowed to read this file",
        n if n.contains("Locked") => "password protected",
        n if n.ends_with(".md") => "isn't plain text",
        n if n.ends_with(".pdf") => "isn't a real PDF",
        _ => "isn't a real picture",
    })
}

#[test]
fn stepping_lands_on_and_leaves_every_bad_file_both_ways() {
    let _guard = options();
    let (files, denied) = trouble();
    let names: Vec<_> = files.iter().map(|f| f.0).collect();
    let mut app = class(&files, &denied);
    let check = |app: &mut App, name: &str| {
        land(app, name);
        let Some(reason) = reason(name) else { return };
        assert!(
            settle_for(app, Duration::from_secs(10), |app| shows(app, reason)),
            "{name} says {:?}",
            laid_out_labels(app)
        );
        assert_eq!(shows(app, NEXT), name != *names.last().unwrap(), "{name}");
        assert!(shows(app, FINDER), "{name}");
        assert_eq!(app.window().tabs.len(), 1);
        assert!(app.window().active_tab().notice.is_none(), "{name}");
    };
    for name in &names[1..] {
        assert!(step(&mut app, true));
        check(&mut app, name);
    }
    for name in names.iter().rev().skip(1) {
        assert!(step(&mut app, false));
        check(&mut app, name);
    }
    for name in &names[1..] {
        let arrow = next_arrow(&mut app, Edge::Bottom, names.len());
        toolbar_click(&mut app, arrow);
        check(&mut app, name);
    }
    let second = app_folder(&app).files[1].clone();
    side(&mut app, Action::Go(second));
    for pair in names[1..6].windows(2) {
        check(&mut app, pair[0]);
        toolbar_click_label(&mut app, NEXT);
        land(&mut app, pair[1]);
    }
    for (name, bytes) in &files {
        let path = app._dir.path().join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(&fs::read(path).unwrap(), bytes, "{name} was changed");
    }
}

#[test]
fn a_bad_file_keeps_the_technical_text_under_details() {
    let _guard = options();
    let mut app = class(
        &[
            ("1.pdf", form_pdf()),
            ("2.pdf", b"%PDF-1.7\nnot a document".to_vec()),
            ("3.jpg", b"\xff\xd8\xff\xe0garbage".to_vec()),
            ("4.md", b"# heading\xff".to_vec()),
        ],
        &[],
    );
    for name in ["2.pdf", "3.jpg", "4.md"] {
        step(&mut app, true);
        land(&mut app, name);
        assert!(settle_for(&mut app, Duration::from_secs(10), |app| shows(
            app, DETAILS
        )));
        let before: Vec<_> = laid_out_labels(&mut app).into_iter().map(|l| l.0).collect();
        toolbar_click_label(&mut app, DETAILS);
        let more: Vec<_> = laid_out_labels(&mut app)
            .into_iter()
            .map(|l| l.0)
            .filter(|t| !before.contains(t))
            .collect();
        assert_eq!(more.len(), 1, "{name}: Details added {more:?}");
        toolbar_click_label(&mut app, DETAILS);
        assert!(!shows(&mut app, &more[0]));
    }
}

#[test]
fn a_password_can_be_typed_without_leaving_the_locked_file() {
    let _guard = options();
    let mut app = class(
        &[
            ("1.pdf", form_pdf()),
            ("2.pdf", protect_pdf(&form_pdf(), "secret")),
            ("3.md", b"# Last".to_vec()),
        ],
        &[],
    );
    step(&mut app, true);
    land(&mut app, "2.pdf");
    assert!(app.pdf().is_locked());
    let field = reading::text_inputs(&mut app)[0].center();
    toolbar_click(&mut app, field);
    reading::type_text_in_app(&mut app, "sec");
    assert!(!step(&mut app, true), "the password field keeps its keys");
    reading::type_text_in_app(&mut app, "ret");
    assert_eq!(at(&app), "2.pdf");
    press(&mut app, Named::Enter, Modifiers::empty());
    assert!(settle_for(&mut app, Duration::from_secs(10), |app| app
        .pdf()
        .viewer()
        .is_some()));
    step(&mut app, true);
    land(&mut app, "3.md");
}

#[test]
fn an_open_assistant_leaves_the_step_keys_alone_until_it_is_typed_in() {
    let _guard = options();
    let mut app = class(&[("1.pdf", form_pdf()), ("2.md", b"# Two".to_vec())], &[]);
    let doc = app.doc();
    app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    app.send(Message::ToggleAssistant(doc));
    app.settle(vec![]);
    let panel = app.window().active_tab().assistant.as_ref();
    assert!(panel.is_some_and(|panel| panel.open));
    let boxes = reading::text_inputs(&mut app);
    let prompt = boxes.last().expect("the Assistant's box").center();
    toolbar_click(&mut app, prompt);
    assert!(!step(&mut app, true), "typing keeps ⌥→ for the words");
    toolbar_click(&mut app, Point::new(300., 420.));
    assert!(step(&mut app, true));
    land(&mut app, "2.md");
}

#[test]
fn next_and_previous_file_can_be_found_and_used() {
    let _guard = options();
    let mut app = class(
        &[
            ("Abbott - Lab 4.pdf", form_pdf()),
            ("Bell - Lab 4.md", b"# Bell".to_vec()),
            ("Castro - Lab 4.md", b"# Castro".to_vec()),
        ],
        &[],
    );
    let command = |name: &str| {
        shortcuts::NAMES
            .iter()
            .find(|(_, id)| *id == name)
            .unwrap_or_else(|| panic!("Settings ▸ Shortcuts lacks {name}"))
            .0
    };
    let (next, previous) = (command("next-file"), command("previous-file"));
    assert_eq!(shortcuts::title(next), "Next File");
    assert_eq!(shortcuts::title(previous), "Previous File");
    assert_eq!(shortcuts::label(next).unwrap(), "⌥→");
    assert_eq!(shortcuts::label(previous).unwrap(), "⌥←");
    let menu = |app: &mut App, action: Command| app.send(Message::External(External::Menu(action)));
    menu(&mut app, next);
    land(&mut app, "Bell - Lab 4.md");
    menu(&mut app, previous);
    land(&mut app, "Abbott - Lab 4.pdf");

    for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
        side(&mut app, Action::Edge(edge));
        app.settle(vec![]);
        let arrow = next_arrow(&mut app, edge, 3);
        reading::hover_until_tip(&mut app, arrow);
        let tip = label_bounds(&mut app, "Next File: Bell - Lab 4.md  ⌥→")
            .unwrap_or_else(|| panic!("{edge:?}: {:?}", laid_out_labels(&mut app)));
        assert!(
            tip.x >= 0. && tip.x + tip.width <= app.size.width,
            "{tip:?}"
        );
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![]);
    }
    side(&mut app, Action::Edge(Edge::Bottom));
}

#[test]
fn failed_grade_save_keeps_the_editor_and_both_disk_files() {
    let _guard = options();
    let (dir, path) = form_in_folder();
    let next = dir.path().join("next.md");
    fs::write(&next, "Leave alone").unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    wait_at(&mut d, w, &path);
    let doc = d.prev.doc(w);
    click_field(&mut d, w, "name");
    d.send_edit(doc, EditMessage::FieldInput("Keep me".into()));
    let other = form_pdf();
    replace_on_disk(&path, &other);
    choose(&mut d, w, Action::Go(next.clone()));
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && d.pdf(w).is_some_and(|p| p.save_failed())));
    assert_eq!(d.prev.doc(w), doc);
    assert_eq!(fs::read(&path).unwrap(), other);
    assert_eq!(fs::read(&next).unwrap(), b"Leave alone");
    let copy = dir.path().join("recovered.pdf");
    d.export(w, &[], &copy);
    assert!(d.run_until(LIMIT, |_| copy.is_file()));
    assert_eq!(field_on_disk(&copy, "name").value, "Keep me");
    assert_eq!(fs::read(path).unwrap(), other);
    assert_eq!(fs::read(next).unwrap(), b"Leave alone");
}
