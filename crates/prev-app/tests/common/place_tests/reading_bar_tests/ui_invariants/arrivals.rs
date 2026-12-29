use super::motion::{Act, PDF_ACTS, Stage};
use super::*;
use prev::ui::Outside;
use prev::ui::reading::folder::{Action as Pick, Edge, Mode};
use std::time::Duration;

#[test]
fn menus_dialogs_and_notices_fade_in_and_out_with_their_shadows() {
    load_ui_fonts();
    let apart =
        |a: &[u8], b: &[u8]| -> Vec<u8> { a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).collect() };
    let notice: [Act; 2] = [
        ("notice comes", |s| {
            let doc = s.app.doc();
            s.app.prev.pdf_mut(doc).unwrap().notice = Some("The page was copied.".into());
        }),
        ("notice goes", |s| s.pdf(P::DismissNotice)),
    ];
    let menu = [PDF_ACTS[6], PDF_ACTS[7]];
    let dialog = [PDF_ACTS[12], PDF_ACTS[13]];
    for [opens, closes] in [menu, dialog, notice] {
        let mut stage = Stage::new(fixture(1100.), true);
        let bare = stage.picture();
        opens.1(&mut stage);
        let mut last = bare.clone();
        let start = std::time::Instant::now();
        while stage.frame(vec![]).1 {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "{} never settled",
                opens.0
            );
            last = stage.picture();
        }
        let shown = stage.picture();
        let jump = apart(&last, &shown).into_iter().max().unwrap();
        assert!(jump <= 4, "{}: {jump} levels at the end", opens.0);

        closes.1(&mut stage);
        stage.frame(vec![]);
        let going = apart(&stage.picture(), &bare);
        let there = apart(&shown, &bare);
        let marked = there.iter().filter(|by| **by >= 8).count();
        let left = there
            .iter()
            .zip(&going)
            .filter(|(by, now)| **by >= 8 && **now > 0)
            .count();
        assert!(left * 20 >= marked * 19, "{}: {left} of {marked}", closes.0);
        stage.rest();
        assert!(stage.picture() == bare);
    }
}

#[test]
fn split_pages_and_the_folder_bar_move_over_with_the_panels() {
    fn at_once(
        stage: &mut Stage,
        rows: std::ops::Range<usize>,
        act: impl FnOnce(&mut Stage),
    ) -> f32 {
        let apart = |a: &[u8], b: &[u8]| {
            let rows = 4 * 1100 * rows.start..4 * 1100 * rows.end;
            let by = a[rows.clone()].iter().zip(&b[rows]);
            by.map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>() as f32
        };
        let before = stage.picture();
        act(stage);
        stage.frame(vec![]);
        let first = stage.picture();
        stage.rest();
        let last = stage.picture();
        1. - apart(&first, &last) / apart(&before, &last)
    }

    let mut shares = Vec::new();
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    let split = stage
        .app
        .prev
        .shortcut(stage.app.doc(), Action::ToggleSplitView);
    stage.app.absorb(split);
    stage.settle();
    for (name, act) in &PDF_ACTS[..6] {
        let share = at_once(&mut stage, 90..700, act);
        shares.push((format!("{name} beside a second page"), share));
    }

    let folder = pdf_fixture_with(1100., "01 First.pdf", |path| {
        numbered_packet(path, &[(612, 792); 3]);
        numbered_packet(&path.with_file_name("02 Next.pdf"), &[(612, 792); 3]);
    });
    let mut stage = Stage::new(folder, true);
    let pick = |stage: &mut Stage, pick| {
        let doc = stage.app.doc();
        let side = Message::Pdf(doc, P::Side(Outside::new(pick)));
        stage.app.deliver(vec![side]);
    };
    pick(&mut stage, Pick::Bar(Mode::Always));
    pick(&mut stage, Pick::Edge(Edge::Bottom));
    stage.settle();
    for (name, act) in &PDF_ACTS[..4] {
        let share = at_once(&mut stage, 645..690, act);
        shares.push((format!("{name} with the Folder Bar"), share));
    }
    for edge in [Edge::Top, Edge::Left, Edge::Right, Edge::Bottom] {
        let share = at_once(&mut stage, 60..700, |stage| pick(stage, Pick::Edge(edge)));
        shares.push((format!("the Folder Bar goes to {edge:?}"), share));
    }
    // A jump scores 1. The long bar turning into the slim side one drops its
    // extra length at once, so its score grows with its words.
    assert!(shares.iter().all(|(_, share)| *share < 0.45), "{shares:#?}");
}

fn large_photo() -> App {
    let mut app = App::open_with(
        "Page.png",
        |path| {
            ImageFixture::rgba(path, 1600, 1200, [220, 140, 110, 255]);
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1040., 700.), false);
    finish(&mut app);
    app
}

#[test]
fn photo_markup_opens_and_closes_without_losing_the_photo() {
    let mut stage = Stage::new(large_photo(), true);
    let doc = stage.app.doc();
    let photo = |stage: &mut Stage| {
        let picture = stage.picture();
        let width = stage.app.size.width as usize;
        let (mut count, mut left, mut top, mut right, mut bottom) =
            (0, usize::MAX, usize::MAX, 0, 0);
        for (i, pixel) in picture.as_chunks::<4>().0.iter().enumerate() {
            if pixel
                .iter()
                .zip([220, 140, 110])
                .all(|(a, b)| a.abs_diff(b) < 8)
            {
                let (x, y) = (i % width, i / width);
                (left, top) = (left.min(x), top.min(y));
                (right, bottom) = (right.max(x), bottom.max(y));
                count += 1;
            }
        }
        assert!(count > 0, "no photo");
        let place = [left, top, right + 1 - left, bottom + 1 - top];
        assert!(
            count * 100 > place[2] * place[3] * 97,
            "{place:?} holds {count}"
        );
        place
    };
    for opens in [true, false] {
        let mut places = vec![photo(&mut stage)];
        stage
            .app
            .deliver(vec![Message::Image(doc, I::ToggleMarkup)]);
        let (start, mut calm) = (Instant::now(), 0);
        while calm < 40 {
            assert!(start.elapsed() < Duration::from_secs(30), "never settled");
            stage.receive();
            let (said, again) = stage.frame(vec![]);
            places.push(photo(&mut stage));
            let ready = stage.app.prev.images_mut(doc).unwrap().markup_ready_shown();
            calm = if ready == opens && said.is_empty() && !again {
                calm + 1
            } else {
                0
            };
            std::thread::sleep(Duration::from_millis(1));
        }
        let (from, to) = (places[0], places[places.len() - 1]);
        for place in &places {
            for ((at, from), to) in place.iter().zip(from).zip(to) {
                assert!(
                    from.min(to) <= at + 1 && *at <= from.max(to) + 1,
                    "opens {opens}: {place:?} between {:?} and {:?}",
                    places[0],
                    places[places.len() - 1]
                );
            }
        }
    }
}

#[test]
fn a_photo_stays_until_its_slow_markup_page_is_drawn_or_marked() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    for marked in [false, true] {
        let mut stage = Stage::new(large_photo(), true);
        let doc = stage.app.doc();
        let viewer = |stage: &mut Stage| {
            let images = stage.app.prev.images_mut(doc).unwrap();
            images
                .agent_markup()
                .and_then(|(_, viewer, _)| viewer.map(|v| v.pictured()))
        };
        stage
            .app
            .deliver(vec![Message::Image(doc, I::ToggleMarkup)]);
        let start = Instant::now();
        while viewer(&mut stage).is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "never opened");
            stage.receive();
        }
        // From here on nothing drawn arrives.
        stage.rest();
        assert_eq!(viewer(&mut stage), Some(false));
        let page = |message| Message::Image(doc, I::Markup(0, P::Viewer(message)));
        if marked {
            let tool = P::Edit(EditMessage::SetTool(Tool::Draw));
            let (x, y) = (300., 300.);
            stage.app.deliver(vec![
                Message::Image(doc, I::Markup(0, tool)),
                page(PdfMessage::Press {
                    x,
                    y,
                    clicks: 1,
                    link: None,
                }),
                page(PdfMessage::Drag {
                    x: x + 90.,
                    y: y + 60.,
                }),
            ]);
            std::thread::sleep(prev::ui::tab_keep::LONGEST);
        }
        stage.rest();
        let before = stage.picture();
        stage
            .app
            .deliver(vec![Message::Image(doc, I::MarkupShown(0))]);
        stage.rest();
        assert_eq!(stage.picture() == before, !marked, "marked {marked}");
    }
}
