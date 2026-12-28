use super::*;
use crate::front::tests::open;
use iced::futures::{StreamExt, executor::block_on};

fn red(path: PathBuf) {
    ::image::RgbImage::from_pixel(90, 90, ::image::Rgb([255, 0, 0]))
        .save(path)
        .unwrap();
}

fn is_red(p: &[u8]) -> bool {
    p[0] > 245 && p[1] < 10 && p[2] < 10
}

/// Runs what `task` starts, but for the system's print window. Returns how
/// often that would have opened.
fn run(window: &mut MarkdownWindow, task: Task<Message>) -> usize {
    let (mut tasks, mut printed) = (vec![task], 0);
    while let Some(task) = tasks.pop() {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let prints = matches!(message, Message::OutputReady { print: true, .. });
                let next = window.update(message);
                if prints {
                    printed += usize::from(next.units() > 0);
                } else {
                    tasks.push(next);
                }
            }
        }
    }
    printed
}

/// The pages of the printed PDF as Poppler draws them.
fn paper(window: &MarkdownWindow) -> Vec<::image::RgbImage> {
    let (printout, _) = window.printout().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("printed.pdf");
    std::fs::write(&pdf, block_on(printout.pdf()).unwrap()).unwrap();
    let drawn = std::process::Command::new("pdftoppm")
        .args(["-r", "96", "-png"])
        .arg(&pdf)
        .arg(dir.path().join("page"))
        .status();
    assert!(drawn.unwrap().success());
    let mut pages: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "png"))
        .collect();
    pages.sort();
    let read = |path: &PathBuf| ::image::open(path).unwrap().into_rgb8();
    pages.iter().map(read).collect()
}

fn has_red(pages: &[::image::RgbImage]) -> bool {
    pages
        .iter()
        .flat_map(|page| page.pixels())
        .any(|p| is_red(&p.0))
}

/// `source` on paper and as an exported picture.
fn drawn(source: &str) -> (Vec<::image::RgbImage>, Vec<u8>) {
    let (_dir, window) = open(source);
    let picture = window.draw_picture(1.).unwrap().pixels.to_vec();
    (paper(&window), picture)
}

#[test]
fn a_picture_just_typed_is_on_the_paper() {
    let typing = |text: &str| Some(edit::Buffer::holding(&Arc::new(text.to_owned())));
    let (dir, mut window) = open("Notes");
    red(dir.path().join("red.png"));
    let _ = window.update(Message::ToggleEdit);
    window.edit.content = typing("![block](red.png)");
    let task = window.update(Message::Print);
    assert!(
        window.pending_print.is_some(),
        "printed without the picture"
    );
    let again = window.update(Message::Print);
    assert_eq!(again.units(), 0);
    assert_eq!(
        window.notice.take(),
        Some(crate::fl!("markdown-print-waiting"))
    );
    assert_eq!(run(&mut window, task), 1);
    assert!(has_red(&paper(&window)) && window.notice.is_none());

    window.edit.content = typing("![block](red.png) ![gone](gone.png)");
    let task = window.update(Message::Print);
    assert_eq!(run(&mut window, task), 1);
    let said = crate::fl!("markdown-output-pictures", count = 1);
    assert_eq!(window.notice.take(), Some(said));
    assert!(has_red(&paper(&window)));

    let task = window.update(Message::Print);
    window.edit.content = typing("Something else");
    assert_eq!(run(&mut window, task), 0);
    assert_eq!(
        window.notice.take(),
        Some(crate::fl!("markdown-print-changed"))
    );
    assert!(window.pending_print.is_none());
}

#[test]
fn a_picture_that_was_missing_comes_back_when_the_note_is_looked_at_again() {
    let text = "![block](red.png)";
    let (dir, mut window) = open(text);
    let again = |window: &mut MarkdownWindow| {
        window.images_requested.clear();
        let task = window.request_images(vec!["red.png".into()]);
        run(window, task);
    };
    again(&mut window);
    assert!(window.images.is_empty());
    red(dir.path().join("red.png"));

    for typed in [format!("{text} b"), text.to_owned()] {
        window.edit.content = Some(edit::Buffer::holding(&Arc::new(typed)));
        let task = window.sync_preview_from_buffer();
        run(&mut window, task);
        assert!(window.images.is_empty(), "looked for again while typing");
    }
    window.edit.content = None;
    let read = (text.to_owned(), file_signature(&window.path).unwrap());
    let task = window.update(Message::Loaded(Ok(read)));
    run(&mut window, task);
    assert!(window.images.contains_key("red.png"));
}

#[test]
fn what_the_exported_picture_lacks_is_said_before() {
    let (_dir, mut window) = open("# Tea");
    window.export_height = 1_000.;
    assert_eq!(window.export_warning(2.), None);
    window.export_height = 40_000.;
    assert_eq!(
        window.export_warning(1.),
        Some(crate::fl!("markdown-export-small"))
    );
    let (_dir, mut window) = open("![a](https://a.example/b.png)\n\n- ![c](gone.png)");
    window.export_height = 1_000.;
    assert_eq!(
        window.export_warning(1.),
        Some(crate::fl!("markdown-output-pictures", count = 2))
    );
}

#[test]
fn nothing_wide_is_cut_off_on_paper_or_in_a_picture() {
    let table = |last: &str| {
        let cells = |cell: &str| format!("|{}", format!(" {cell} |").repeat(13));
        format!(
            "{} a |\n{}---:|\n{} {last} |\n",
            cells("a"),
            cells("---"),
            cells("12")
        )
    };
    let code = |last: &str| format!("```\n{}{last}\n```\n", "word ".repeat(60));
    let word = |last: &str| format!("```\n{}{last}\n```\n", "x".repeat(300));
    let link = |last: &str| format!("See {}{last}\n", "x".repeat(300));
    for (whole, part) in [
        (table("99"), table("&nbsp;")),
        (code("END"), code("")),
        (word("END"), word("")),
        (link("END"), link("")),
    ] {
        let (whole, part) = (drawn(&whole), drawn(&part));
        assert!(whole.0 != part.0 && whole.1 != part.1);
    }
}

#[test]
fn everything_on_the_page_stands_on_the_paper() {
    for (whole, part) in [
        ("a <del>b</del>", "a b"),
        ("<input type=checkbox checked> a", "<input type=checkbox> a"),
        ("- [x] a", "- [ ] a"),
        ("H<sub>2</sub>O", "H2O"),
        ("a $x^2$", "a"),
        ("a\n\n$$\nx^2\n$$", "a"),
        ("a\n\n```mermaid\nflowchart LR\nA --> B\n```", "a"),
        ("a\n\n![](https://a.example/b.png)", "a"),
    ] {
        assert!(drawn(whole).0 != drawn(part).0, "{whole:?}");
    }
    // The titled diagram: also the note to draw when its look is judged.
    let titled = |title: &str| {
        format!(
            "# Lab 3\n\n```mermaid\n---\ntitle: {title}\n---\nflowchart LR\nFood --> Stomach --> Blood\n```"
        )
    };
    let (whole, other) = (drawn(&titled("Iron uptake")), drawn(&titled("Iron")));
    assert!(whole.0 != other.0 && whole.1 != other.1);
    assert!(drawn("a <del>b</del>").0 == drawn("a ~~b~~").0);
    let (_dir, mut window) = open("---\ntitle: Beans\n---\n# Tea");
    let closed = paper(&window);
    let _ = window.update(Message::ToggleFront);
    assert!(paper(&window) != closed);
}

#[test]
fn quick_print_pressed_twice_opens_one_panel() {
    let (_dir, mut window) = open("Notes");
    let first = window.update(Message::Print);
    assert!(first.units() > 0);
    assert_eq!(window.update(Message::Print).units(), 0);
    drop(first);
    assert!(window.update(Message::Print).units() > 0);
}
