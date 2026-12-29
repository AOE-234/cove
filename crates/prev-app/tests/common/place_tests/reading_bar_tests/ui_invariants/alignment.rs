//! Words and symbols sit inside their buttons, clear of the edges and level.
use super::*;
use pdf_window::RevertMessage;
use prev_store::versions::Version;

/// What is drawn inside `area` in another colour than its top left corner.
fn ink(app: &mut App, area: Rectangle) -> Rectangle {
    let (w, _, rgba) = render_app_rgba(app, cove_theme(false));
    let px = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let at = |points: f32| (points * 2.).round() as u32;
    let paper = px(at(area.x), at(area.y));
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in at(area.y)..at(area.y + area.height) {
        for x in at(area.x)..at(area.x + area.width) {
            if (0..3).any(|c| px(x, y)[c].abs_diff(paper[c]) > 20) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    assert!(x0 < x1, "nothing drawn in {area:?}");
    Rectangle {
        x: x0 as f32 / 2.,
        y: y0 as f32 / 2.,
        width: (x1 - x0) as f32 / 2.,
        height: (y1 - y0) as f32 / 2.,
    }
}

fn around(centre: iced::Point, width: f32, height: f32) -> Rectangle {
    Rectangle::new(
        iced::Point::new(centre.x - width / 2., centre.y - height / 2.),
        Size::new(width, height),
    )
}

fn right(bounds: Rectangle) -> f32 {
    bounds.x + bounds.width
}

fn bottom(bounds: Rectangle) -> f32 {
    bounds.y + bounds.height
}

fn labels(app: &mut App, name: &str) -> Vec<Rectangle> {
    laid_out_labels(app)
        .into_iter()
        .filter(|(text, _)| text == name)
        .map(|(_, bounds)| bounds)
        .collect()
}

#[track_caller]
fn level(what: &str, a: f32, b: f32) {
    assert!((a - b).abs() <= 0.6, "{what}: {a} and {b}");
}

#[test]
fn key_symbols_sit_in_the_middle_of_their_badges() {
    let mut app = fixture(1040.);
    app.send_pdf(P::Tips(true));
    app.pointer = mouse::Cursor::Unavailable;
    let letter = labels(&mut app, "A")[0];
    for symbol in ["⇧", "⌘"] {
        let cap = labels(&mut app, symbol)
            .into_iter()
            .find(|b| (b.center_y() - letter.center_y()).abs() < 6.)
            .unwrap();
        let middle = iced::Point::new(cap.center_x(), letter.center_y());
        let drawn = ink(&mut app, around(middle, 18., 18.));
        level(symbol, drawn.center_y(), middle.y);
    }
    let bar = |app: &mut App, sign| {
        let cap = labels(app, sign)[0];
        ink(app, around(cap.center(), 18., 18.)).center_y()
    };
    assert_eq!(bar(&mut app, "+"), bar(&mut app, "−"), "plus and minus");

    let mut start = start_app(1040., true);
    start.pointer = mouse::Cursor::Unavailable;
    let (_, _, around_it) = inspect_geometry(&mut start)
        .text_ancestors
        .into_iter()
        .find(|(text, _, _)| text == "↩")
        .unwrap();
    let badge = around_it.into_iter().find(|b| b.height == 22.).unwrap();
    let drawn = ink(&mut start, badge.shrink(4.));
    level("↩", drawn.center_y(), badge.center_y());
}

#[test]
fn inspector_labels_share_the_line_of_their_values() {
    let mut app = photo_app(1040.);
    app.shortcut(Action::Inspector);
    let asked = Instant::now();
    while labels(&mut app, "Format").is_empty() {
        assert!(asked.elapsed() < Duration::from_secs(60), "still loading");
        finish(&mut app);
    }
    for (label, value) in [("Format", "PNG"), ("Dimensions", "320 × 240")] {
        let label = labels(&mut app, label)[0];
        let (_, value) = laid_out_labels(&mut app)
            .into_iter()
            .find(|(text, b)| text.starts_with(value) && (b.y - label.y).abs() < 6.)
            .unwrap();
        // No tails: the first three characters of each stand on the line.
        let foot = |app: &mut App, b: Rectangle| bottom(ink(app, Rectangle { width: 20., ..b }));
        level("label", foot(&mut app, label), foot(&mut app, value));
    }
}

#[test]
fn storage_buttons_are_level_with_their_boxes() {
    let mut app = open_settings_tab(start_app(960., false), settings_view::SettingsTab::Storage);
    app.prev.reset_storage_drafts();
    app.settle(vec![]);
    app.pointer = mouse::Cursor::Unavailable;
    let buttons = labels(&mut app, "Choose…");
    assert_eq!(buttons.len(), 3);
    for button in buttons {
        let beside = iced::Point::new(button.x - 50., button.center_y());
        let field = ink(&mut app, around(beside, 16., 67.));
        assert_eq!(field.height, 56., "{field:?} {button:?}");
        level("Choose…", button.center_y(), field.center_y());
    }
}

fn versions(count: usize) -> Vec<Version> {
    let one = "file = 'a'\nsaved_at = 1\nsize = 2000";
    vec![toml::from_str(one).unwrap(); count]
}

#[test]
fn revert_lines_up_with_cancel_in_the_list_and_the_question() {
    let mut app = fixture(1040.);
    app.send_pdf(P::Revert(RevertMessage::Open));
    finish(&mut app);
    for (count, room) in [(3, 0.), (12, 12.5)] {
        app.send_pdf(P::Revert(RevertMessage::Listed(versions(count))));
        let cancel = right(labels(&mut app, "Cancel")[0]);
        for revert in labels(&mut app, "Revert") {
            level("room for the bar", cancel - right(revert), room);
        }
    }
    app.send_pdf(P::Revert(RevertMessage::Ask(versions(1).remove(0))));
    let (cancel, revert) = (labels(&mut app, "Cancel")[0], labels(&mut app, "Revert")[0]);
    level("one row", cancel.center_y(), revert.center_y());
    let gap = revert.x - right(cancel);
    assert!((20. ..60.).contains(&gap), "side by side: {gap}");
    let words = label_bounds(&mut app, &prev::fl!("reading-revert-confirm")).unwrap();
    let edge = app.size.width - words.x;
    assert!(edge - right(revert) < 30., "at the dialog's right edge");
}

fn note(text: &str) -> App {
    load_ui_fonts();
    let write = |path: &Path| std::fs::write(path, text).unwrap();
    let mut app = App::open_with("Marks.md", write, held);
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    app
}

#[test]
fn list_marks_stand_on_the_line_of_their_words() {
    for (text, mark) in [("1. 1\n2. 2\n", "1."), ("- •\n- •\n", "•")] {
        let mut app = note(text);
        let mark = labels(&mut app, mark)[0];
        let words = Rectangle {
            x: right(mark) + 6.,
            width: 24.,
            ..mark
        };
        let (mark, words) = (ink(&mut app, mark), ink(&mut app, words));
        level(text, bottom(mark), bottom(words));
    }
}

#[test]
fn long_code_and_its_scroll_bar_stay_inside_the_block() {
    let mut app = note(&format!("```rust\n{}\n```\n", "MMMM ".repeat(60)));
    let (w, h, rgba) = render_app_rgba(&mut app, cove_theme(false));
    let px = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let middle = w / 2;
    let top = TITLE_BAR as u32 * 2 + 60;
    let paper = px(4, h / 2);
    let start = (top..h).find(|&y| px(middle, y) != paper).unwrap();
    let end = (start..h).find(|&y| px(middle, y) == paper).unwrap();
    let row = (start + end) / 2;
    let left = (0..middle).rev().find(|&x| px(x, row) == paper).unwrap() + 1;
    let edge = (middle..w).find(|&x| px(x, row) == paper).unwrap();
    let fill = px(left + 6, row);
    for x in (left + 6..left + 14).chain(edge - 14..edge - 6) {
        for y in start + 24..end - 10 {
            assert_eq!(px(x, y), fill, "{x}, {y} in {left}..{edge}, {start}..{end}");
        }
    }
}

#[test]
fn shortened_contents_headings_stop_short_of_their_pill() {
    let mut app = note(&format!(
        "# {0}\n\n## {0}\n\nText.\n",
        "Shoreline ".repeat(8)
    ));
    app.shortcut(Action::Contents);
    finish(&mut app);
    let rows: Vec<_> = laid_out_labels(&mut app)
        .into_iter()
        .filter(|(text, b)| text.starts_with("Shoreline") && text.ends_with('…') && b.x < 100.)
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    for (_, row) in rows {
        // The list is 232 points wide; its pills end 27 from the right.
        assert!(
            (184. ..=195.).contains(&right(row)),
            "ends at {}",
            right(row)
        );
    }
}

#[test]
fn a_scroll_bar_keeps_clear_of_the_export_choices() {
    let mut app = svg_app(900.);
    for (size, scrolls) in [
        (Size::new(420., 320.), true),
        (Size::new(900., 700.), false),
    ] {
        app.frame(TITLE_BAR, size, false);
        app.shortcut(Action::Export);
        app.settle(vec![]);
        let centre = |app: &mut App, name| labels(app, name)[0].center_x();
        let each = centre(&mut app, "JPEG") - centre(&mut app, "PNG");
        let left = centre(&mut app, "PNG") - each / 2.;
        let end = centre(&mut app, "WebP") + each / 2.;
        // The dialog is centred, so its right inset is its left one.
        let room = size.width - left - end;
        assert_eq!(room > 14., scrolls, "{size:?}: {room}");
        app.shortcut(Action::Escape);
        app.settle(vec![]);
    }
}

#[test]
fn combine_files_keeps_its_button_on_one_line_and_its_rows_clear_of_the_bar() {
    let mut app = fixture(1040.);
    drop(app.prev.open_combine_dialog(app.id));
    let entry = prev::pdf::combine::probe_entry(app.pdf().path().to_path_buf());
    let ends = [2, 99].map(|count| {
        let dialog = app.prev.combine_dialog.as_mut().unwrap();
        dialog.pending_probe_slots.clear();
        dialog.entries = vec![entry.clone(); count];
        app.settle(vec![]);
        let save = labels(&mut app, "Save Combined PDF…")[0];
        assert!(save.height < 24., "on two lines: {save:?}");
        let row = inspect_geometry(&mut app).text_ancestors;
        let (_, _, around) = row.into_iter().find(|(text, _, _)| text == "1.").unwrap();
        right(*around.last().unwrap())
    });
    assert_eq!(
        ends[0] - ends[1],
        16.,
        "room for the bar once the list scrolls"
    );
}

#[test]
fn a_wrong_password_is_reported_under_the_field() {
    let mut app = App::open_with(
        "Locked.pdf",
        |path| numbered_packet(path, &[(612, 792)]),
        |_, _| {},
    );
    app.frame(TITLE_BAR, Size::new(1040., 700.), false);
    app.send_pdf(P::Opened(Ok(prev_pdf::worker::Opened::NeedsPassword)));
    app.send_pdf(P::Unlocked(Ok(None)));
    let unlock = labels(&mut app, &prev::fl!("pdf-unlock"))[0];
    let wrong = labels(&mut app, &prev::fl!("pdf-password-wrong"))[0];
    level("centred", wrong.center_x(), unlock.center_x());
    assert!(
        wrong.y > unlock.y - 60. && wrong.y + wrong.height < unlock.y,
        "not between the field and Unlock: {wrong:?} {unlock:?}"
    );
}
