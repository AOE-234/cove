use super::motion::Stage;
use super::*;
use prev::ui::Outside;
use prev::ui::reading::folder::{Action as Pick, Edge, Mode};
use prev::ui::shortcuts::ToolKey;
use prev_test_kit::{PdfBuilder, save::field_on_disk};

const PAPERS: [&str; 3] = ["01 Abbott.pdf", "02 Bell.pdf", "03 Castro.pdf"];
const SIZE: (usize, usize) = (1100, 700);
const LONGEST: Duration = Duration::from_millis(700);

fn paper(path: &Path, number: usize) {
    let page = |annots, content| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 400] /Resources << >> \
             /Annots [{annots}] /Contents {content} 0 R >>"
        )
    };
    let band = |y| {
        let draw = format!("0.1 g 150 {y} 300 40 re f");
        format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len())
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DA (/Helv 12 Tf 0 g) \
         /DR << /Font << /Helv 6 0 R >> >> >> >>"
            .into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        page("5 0 R", 7),
        page("", 8),
        "<< /Type /Annot /Subtype /Widget /T (grade) /FT /Tx /Rect [190 350 290 375] \
         /DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        band(280 - 60 * number),
        band(240 - 60 * number),
    ];
    std::fs::write(path, PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

fn folder() -> Stage {
    load_test_fonts();
    let app = pdf_fixture_with(SIZE.0 as f32, PAPERS[0], |path| {
        for (number, name) in PAPERS.iter().enumerate() {
            paper(&path.with_file_name(name), number);
        }
    });
    let mut stage = Stage::new(app, true);
    pick(&mut stage, Pick::Bar(Mode::Always));
    pick(&mut stage, Pick::Edge(Edge::Bottom));
    stage.settle();
    stage
}

fn pick(stage: &mut Stage, pick: Pick) {
    let message = Message::Pdf(stage.app.doc(), P::Side(Outside::new(pick)));
    stage.app.deliver(vec![message]);
}

fn command(stage: &mut Stage, action: Action) {
    let doc = stage.app.doc();
    let task = stage.app.prev.shortcut(doc, action);
    stage.app.absorb(task);
}

fn key(stage: &mut Stage, key: Key, modifiers: Modifiers) {
    let text = match &key {
        Key::Character(text) => Some(text.clone()),
        _ => None,
    };
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers,
        location: keyboard::Location::Standard,
        text,
        repeat: false,
    });
    let mut said = vec![];
    let (_, taken) = stage.app.probe(|p| p.update(&[event], &mut said));
    if taken == [iced::event::Status::Ignored] {
        said.push(Message::Key(stage.app.id, key, modifiers));
    }
    stage.app.deliver(said);
}

fn band(stage: &mut Stage) -> Option<usize> {
    let picture = stage.picture();
    let dark = |y: usize| picture[4 * (y * SIZE.0 + SIZE.0 / 2)] < 60;
    (90..640).find(|y| (0..20).all(|by| dark(y + by)))
}

fn held(stage: &Stage) -> bool {
    stage.app.prev.folder_hold(stage.app.id).is_some()
}

fn watch(stage: &mut Stage, mut act: impl FnMut(&mut Stage)) -> Vec<Option<usize>> {
    let (start, mut calm, mut waited) = (Instant::now(), 0, 0);
    let mut began = None;
    let mut seen = vec![];
    while calm < 40 {
        assert!(start.elapsed() < Duration::from_secs(30), "never settled");
        if !held(stage) || waited >= 6 {
            stage.receive();
        }
        if held(stage) {
            began.get_or_insert_with(Instant::now);
            waited += 1;
            act(stage);
        }
        let (said, again) = stage.frame(vec![]);
        let shown = band(stage);
        if began.is_some_and(|began| shown.is_some() || began.elapsed() < LONGEST) {
            seen.push(shown);
        }
        calm = if said.is_empty() && !again {
            calm + 1
        } else {
            0
        };
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(waited > 0, "the window never waited");
    seen
}

fn swaps_once(seen: &[Option<usize>], name: &str) {
    let (old, new) = (seen[0], seen[seen.len() - 1]);
    assert!(
        old.is_some() && new.is_some() && old != new,
        "{name}: {seen:?}"
    );
    let swap = seen.iter().position(|shown| *shown == new).unwrap();
    assert!(
        seen[..swap].iter().all(|shown| *shown == old)
            && seen[swap..].iter().all(|shown| *shown == new),
        "{name}: {seen:?}"
    );
}

fn name(stage: &Stage) -> String {
    let path = stage.app.pdf().path();
    path.file_name().unwrap().to_string_lossy().into_owned()
}

fn grade_box(stage: &mut Stage) -> iced::Point {
    let rect = stage.app.viewer().markup[&0].fields[0].rect.center();
    page_point(&mut stage.app, 0, rect.x, rect.y)
}

fn click(stage: &mut Stage, at: iced::Point) {
    stage.app.pointer = mouse::Cursor::Available(at);
    for event in [
        mouse::Event::CursorMoved { position: at },
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ] {
        stage.frame(vec![Event::Mouse(event)]);
    }
}

fn stroke(stage: &mut Stage) {
    let at = |x| iced::Point::new(x, 420.);
    let moved = |x| mouse::Event::CursorMoved { position: at(x) };
    for (x, event) in [
        (420., moved(420.)),
        (420., mouse::Event::ButtonPressed(mouse::Button::Left)),
        (500., moved(500.)),
        (560., moved(560.)),
        (560., mouse::Event::ButtonReleased(mouse::Button::Left)),
    ] {
        stage.app.pointer = mouse::Cursor::Available(at(x));
        stage.frame(vec![Event::Mouse(event)]);
    }
}

fn character(text: &str) -> Key {
    Key::Character(text.into())
}

#[test]
fn nothing_done_before_the_next_file_shows_reaches_it() {
    type Act = fn(&mut Stage, iced::Point);
    let acts: [(&str, Act); 5] = [
        ("typing", |s, _| key(s, character("7"), Modifiers::empty())),
        ("a click in the grade and typing", |s, at| {
            click(s, at);
            key(s, character("7"), Modifiers::empty());
        }),
        ("a pen stroke", |s, _| stroke(s)),
        ("a shortcut", |s, _| {
            key(s, character("r"), Modifiers::COMMAND)
        }),
        ("a menu choice", |s, _| {
            s.app.deliver(vec![Message::External(prev::External::Menu(
                Action::RotateRight,
            ))]);
        }),
    ];
    for (name_of_act, act) in acts {
        let mut stage = folder();
        let dir = stage.app._dir.path().to_path_buf();
        let untouched = std::fs::read(dir.join(PAPERS[1])).unwrap();
        let grade = grade_box(&mut stage);
        click(&mut stage, grade);
        key(&mut stage, character("9"), Modifiers::empty());
        if name_of_act == "a pen stroke" {
            command(&mut stage, Action::Escape);
            command(&mut stage, Action::Tool(ToolKey::Pen));
            stage.settle();
        }
        pick(&mut stage, Pick::Step(true));
        let seen = watch(&mut stage, |stage| act(stage, grade));
        swaps_once(&seen, name_of_act);

        assert_eq!(name(&stage), PAPERS[1], "{name_of_act}");
        let viewer = stage.app.viewer();
        assert!(viewer.edit.field.is_none(), "{name_of_act}");
        assert!(stage.app.pdf().undo_state().undo.is_none(), "{name_of_act}");
        assert_eq!(field_on_disk(&dir.join(PAPERS[0]), "grade").value, "9");
        assert_eq!(std::fs::read(dir.join(PAPERS[1])).unwrap(), untouched);

        if name_of_act != "a pen stroke" {
            command(&mut stage, Action::Escape);
        }
        if name_of_act == "typing" {
            let grade = grade_box(&mut stage);
            click(&mut stage, grade);
        }
        act(&mut stage, grade);
        stage.settle();
        let typed = stage.app.viewer().edit.field.is_some();
        assert!(
            typed || stage.app.pdf().undo_state().undo.is_some(),
            "{name_of_act} does nothing once the file shows"
        );
    }
}

#[test]
fn leaving_a_file_that_is_not_there_yet_works_at_once() {
    let wait = |stage: &mut Stage| {
        pick(stage, Pick::Step(true));
        let start = Instant::now();
        while !held(stage) {
            assert!(start.elapsed() < Duration::from_secs(30), "never stepped");
            stage.receive();
            stage.frame(vec![]);
        }
    };
    let opens = |stage: &mut Stage, number: usize| {
        let path = stage.app._dir.path().join(PAPERS[number]);
        let task = stage.app.prev.open_paths(vec![path]);
        stage.app.absorb(task);
    };

    let mut stage = folder();
    wait(&mut stage);
    key(
        &mut stage,
        Key::Named(keyboard::key::Named::ArrowRight),
        Modifiers::ALT,
    );
    let seen = watch(&mut stage, |_| ());
    swaps_once(&seen, "two steps");
    assert_eq!(name(&stage), PAPERS[2]);
    assert_eq!(stage.app.prev.all_docs().len(), 1);

    let mut stage = folder();
    let first = stage.app.doc();
    let before = band(&mut stage).unwrap();
    let below = before + tabs::HEIGHT as usize;
    opens(&mut stage, 1);
    let start = Instant::now();
    while !held(&stage) {
        assert!(start.elapsed() < Duration::from_secs(30), "never opened");
        stage.receive();
        stage.frame(vec![]);
        let shown = band(&mut stage).expect("a new tab opens blank");
        assert!([before, below].contains(&shown), "{shown} after {before}");
    }
    let doc = stage.app.doc();
    let to_front = tabs::StripMessage::Reorder { doc, to: 0 };
    let strip = Message::Strip(stage.app.id, to_front);
    stage.app.deliver(vec![strip]);
    assert!(held(&stage) && stage.app.window().tabs[0].id == doc);
    command(&mut stage, Action::NextTab);
    stage.frame(vec![]);
    assert!(stage.app.doc() == first && !held(&stage));
    assert_eq!(band(&mut stage), Some(below));

    let mut stage = folder();
    opens(&mut stage, 1);
    let mut closing = false;
    let seen = watch(&mut stage, |stage| {
        if !std::mem::replace(&mut closing, true) {
            command(stage, Action::CloseWindow);
        }
    });
    let old = [Some(before), Some(below)];
    assert!(seen.iter().all(|shown| old.contains(shown)), "{seen:?}");
    assert_eq!(stage.app.window().tabs.len(), 1);
    assert_eq!(name(&stage), PAPERS[0]);

    let mut stage = folder();
    wait(&mut stage);
    let (doc, dropped) = (stage.app.doc(), stage.app._dir.path().join(PAPERS[2]));
    let task = stage.app.prev.drop_in(
        doc,
        500.,
        300.,
        prev::drag::Action::Copy,
        prev::drag::Dropped::Files(vec![dropped]),
        false,
    );
    stage.app.absorb(task);
    stage.settle();
    assert_eq!(name(&stage), PAPERS[2]);
    assert_eq!(stage.app.window().tabs.len(), 2);

    let mut stage = folder();
    wait(&mut stage);
    command(&mut stage, Action::Quit);
    assert!(stage.app.prev.quitting);
}

/// A file still opening after the longest wait shows that it is opening. The
/// page before it does not stay in front, where nothing done would work.
#[test]
fn a_file_slow_to_open_stops_holding_the_page_before_it() {
    let slow: [fn(&mut Stage); 2] = [
        |stage| {
            let path = stage.app._dir.path().join(PAPERS[1]);
            let task = stage.app.prev.open_paths(vec![path]);
            stage.app.absorb(task);
        },
        |stage| pick(stage, Pick::Step(true)),
    ];
    for open in slow {
        let mut stage = folder();
        open(&mut stage);
        let start = Instant::now();
        while !held(&stage) {
            assert!(start.elapsed() < Duration::from_secs(30), "never opened");
            stage.receive();
            stage.frame(vec![]);
        }
        // Nothing more arrives from the document thread meanwhile.
        std::thread::sleep(LONGEST);
        for _ in 0..3 {
            stage.app.deliver(vec![Message::Nothing]);
            assert!(!held(&stage), "the page before it is held again");
        }
        stage.settle();
        assert_eq!(name(&stage), PAPERS[1]);
        assert!(band(&mut stage).is_some());
    }
}

#[test]
fn the_next_file_and_a_new_tab_show_first_where_they_were_left() {
    let mut stage = folder();
    let places = stage.app._dir.path().join("places.toml");
    stage.app.prev.places = prev_store::places::Places::new(Some(places));
    pick(&mut stage, Pick::Step(true));
    watch(&mut stage, |_| ());
    stage.app.enter_page_number(2);
    stage.settle();
    let left = band(&mut stage);
    pick(&mut stage, Pick::Step(false));
    swaps_once(&watch(&mut stage, |_| ()), "back");
    pick(&mut stage, Pick::Step(true));
    let seen = watch(&mut stage, |_| ());
    swaps_once(&seen, "forward again");
    assert_eq!(seen[seen.len() - 1], left);
    assert_eq!(stage.app.viewer().current, 1);

    let path = stage.app._dir.path().join(PAPERS[2]);
    let task = stage.app.prev.open_paths(vec![path]);
    stage.app.absorb(task);
    swaps_once(&watch(&mut stage, |_| ()), "a new tab");
    assert_eq!(stage.app.window().tabs.len(), 2);
}

#[test]
fn a_step_beside_another_page_leaves_that_page_alone() {
    let mut stage = folder();
    paired_pdfs::add_with(&mut stage.app, "Answer key.pdf", |path| paper(path, 0));
    command(&mut stage, Action::CompareTabs);
    command(&mut stage, Action::NextTab);
    stage.settle();
    assert_eq!(name(&stage), PAPERS[0]);
    let left = stage.app.window().tabs[0].id == stage.app.doc();
    let halves = |stage: &mut Stage| {
        let picture = stage.picture();
        let half = |left: bool| -> Vec<u8> {
            let across = if left { 10..540 } else { 560..1090 };
            (90..640)
                .flat_map(|y| {
                    let row = 4 * y * SIZE.0;
                    picture[row + 4 * across.start..row + 4 * across.end].to_vec()
                })
                .collect()
        };
        (half(left), half(!left))
    };
    let dark = |half: &[u8]| half.as_chunks::<4>().0.iter().filter(|p| p[0] < 60).count();
    let (before, beside) = halves(&mut stage);
    let mut frames = 0;
    let start = Instant::now();
    pick(&mut stage, Pick::Step(true));
    while name(&stage) == PAPERS[0] || held(&stage) {
        assert!(start.elapsed() < LONGEST * 40, "never stepped");
        stage.receive();
        stage.frame(vec![]);
        let (now, other) = halves(&mut stage);
        assert!(other == beside, "the other page changed at frame {frames}");
        // Past `LONGEST` the window waits no more.
        assert!(
            dark(&now) * 2 > dark(&before) || start.elapsed() >= LONGEST,
            "blank at frame {frames}"
        );
        frames += 1;
    }
    stage.settle();
    assert_eq!(name(&stage), PAPERS[1]);
    let (after, other) = halves(&mut stage);
    assert!(dark(&after) * 2 > dark(&before) && after != before && other == beside);
}
