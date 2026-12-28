//! Use the real window and document workers, then read the files independently.
use super::*;
use iced::widget::text_editor::{Action as Input, Edit as Text};
use image_window::Edit;
use markdown::Message as Md;
use prev_image::edit::{ColorAdjust, CropRect, Operation};

mod fields;

fn command(d: &mut Driver, w: window::Id, action: Action) {
    let (key, modifiers) = match action {
        Action::Undo => ("z", Modifiers::LOGO),
        Action::Redo => ("z", Modifiers::LOGO | Modifiers::SHIFT),
        Action::Save => ("s", Modifiers::LOGO),
        _ => unreachable!(),
    };
    d.send(Message::Key(w, Key::Character(key.into()), modifiers));
}

fn crop() -> Edit {
    Edit::Apply(Operation::Crop(CropRect {
        x: 2,
        y: 3,
        width: 12,
        height: 24,
    }))
}

#[test]
fn svg_undo_keeps_the_original_and_removes_only_its_own_mark() {
    let dir = test_folder();
    let mut d = Driver::new();
    let mut windows = Vec::new();
    for grade in ["A", "B"] {
        let folder = dir.path().join(grade);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("report.svg");
        std::fs::write(&path, DRAWING).unwrap();
        let w = d.open(&path);
        d.open_photo_markup(w, Some(grade), LIMIT);
        windows.push((w, path));
    }
    let w = windows[0].0;
    d.send(Message::WindowFocused(w));
    command(&mut d, w, Action::Undo);
    assert!(d.run_until(LIMIT, |d| {
        d.images(w)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .is_some_and(|v| !v.has_edits_in_flight() && v.selected_annotation().is_none())
    }));
    for (index, (w, path)) in windows.into_iter().enumerate() {
        let viewer = d.images(w).unwrap().agent_markup().unwrap().1.unwrap();
        let marks =
            prev_pdf::worker::flatten(iced::futures::executor::block_on(viewer.handle.markup(0)))
                .unwrap()
                .annotations;
        assert_eq!(marks.len(), index);
        if index == 1 {
            assert_eq!(marks[0].contents, "B");
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), DRAWING);
    }
}

#[test]
fn undo_pin_photo_edit_script() {
    use sha2::{Digest, Sha256};
    let (_dir, path) = png_in_folder(40, 20);
    ::image::RgbaImage::from_fn(40, 20, |x, y| {
        ::image::Rgba([(x * 5) as u8, (y * 9) as u8, 110, 255])
    })
    .save(&path)
    .unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    let doc = d.prev.doc(w);
    let slider = |exposure| {
        Edit::Color(ColorAdjust {
            exposure,
            ..Default::default()
        })
    };
    for (edit, title) in [
        Edit::RotateRight,
        crop(),
        slider(0.1),
        slider(0.3),
        Edit::ColorCommitted,
        Edit::Sharpen(Some(Default::default())),
    ]
    .into_iter()
    .zip([
        "Rotate",
        "Crop",
        "Adjust Color",
        "Adjust Color",
        "Adjust Color",
        "Sharpen",
    ]) {
        d.edit_image(doc, edit);
        assert_eq!(
            d.prev.menu_state().edits.title(false),
            format!("Undo {title}")
        );
    }
    for action in [Action::Undo, Action::Undo, Action::Redo] {
        command(&mut d, w, action);
    }
    assert_eq!(d.prev.menu_state().edits.title(false), "Undo Adjust Color");
    assert_eq!(d.prev.menu_state().edits.title(true), "Redo Sharpen");
    d.close_and_wait(w, LIMIT);
    let pixels = ::image::open(&path).unwrap().to_rgba8();
    assert_eq!(pixels.dimensions(), (12, 24));
    let hash: String = Sha256::digest(&*pixels)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hash,
        "aa11afbbd7f4b7d27879e0b79bb31e8089c516d91f01ec4ce765117a80068823"
    );
}

#[derive(Clone, Copy)]
enum Format {
    Pdf,
    Photo,
    Markdown,
}

impl Format {
    fn files(self) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = crate::app::test_folder();
        let name = match self {
            Self::Pdf => "report.pdf",
            Self::Photo => "report.png",
            Self::Markdown => "report.md",
        };
        let [a, b] = ["A", "B"].map(|folder| {
            let root = dir.path().join(folder);
            std::fs::create_dir(&root).unwrap();
            root.join(name)
        });
        match self {
            Self::Pdf => std::fs::write(&a, form_pdf()).unwrap(),
            Self::Photo => ::image::RgbaImage::from_fn(40, 20, |x, y| {
                ::image::Rgba([x as u8, y as u8, 70, 255])
            })
            .save(&a)
            .unwrap(),
            Self::Markdown => std::fs::write(&a, "feedback").unwrap(),
        }
        std::fs::copy(&a, &b).unwrap();
        (dir, a, b)
    }

    fn open(self, path: &Path) -> (Driver, window::Id) {
        let mut d = Driver::new();
        let w = match self {
            Self::Markdown => d.open_markdown(path, LIMIT).0,
            _ => d.open(path),
        };
        d.send(Message::WindowFocused(w));
        (d, w)
    }

    fn edit(self, d: &mut Driver, w: window::Id, letter: char) {
        let doc = d.prev.doc(w);
        match self {
            Self::Pdf => d.edit(w, note(&letter.to_string())),
            Self::Photo => d.edit_image(
                doc,
                if letter == 'A' {
                    Edit::RotateLeft
                } else {
                    Edit::RotateRight
                },
            ),
            Self::Markdown => {
                if !d.prev.markdown_mut(doc).unwrap().is_editing() {
                    d.send_markdown(doc, Md::ToggleEdit);
                }
                d.send_markdown(doc, Md::EditAction(Input::Edit(Text::Insert(letter))));
            }
        }
    }

    fn check(self, path: &Path, original: &Path, letter: Option<char>) {
        match self {
            Self::Pdf => assert_eq!(
                notes_on_disk(path),
                letter
                    .into_iter()
                    .map(|c| c.to_string())
                    .collect::<Vec<_>>()
            ),
            Self::Photo => {
                let pixels = ::image::open(original).unwrap();
                let expected = match letter {
                    Some('A') => pixels.rotate270(),
                    Some(_) => pixels.rotate90(),
                    None => pixels,
                };
                assert_eq!(::image::open(path).unwrap().to_rgba8(), expected.to_rgba8());
            }
            Self::Markdown => assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                format!("{}feedback", letter.into_iter().collect::<String>())
            ),
        }
    }

    fn same_names(self) {
        let (dir, a, b) = self.files();
        let original = dir.path().join(a.file_name().unwrap());
        std::fs::copy(&a, &original).unwrap();
        let (mut d, w) = self.open(&a);
        let first = d.prev.doc(w);
        let title = match self {
            Self::Pdf => "Undo Add Note",
            Self::Photo => "Undo Rotate",
            Self::Markdown => "Undo Typing",
        };
        self.edit(&mut d, w, 'A');
        assert!(d.prev.menu_state().enabled_for("undo"));
        assert_eq!(d.prev.menu_state().edits.title(false), title);
        let opening = d.prev.open_from(vec![b.clone()], OpenFrom::Strip(w));
        d.add(opening);
        assert!(d.run_until(LIMIT, |d| {
            let doc = d.prev.doc(w);
            d.prev.tab_showing(&b)==Some(doc) && match self {
                Self::Pdf => d.pdf(w).is_some_and(|p| p.viewer().is_some()),
                Self::Photo => d.images(w).is_some_and(|p| p.shown_image().is_some()),
                Self::Markdown => matches!(&d.prev.tab(doc).unwrap().content, Content::Document(t) if t.markdown.as_ref().is_some_and(|m|m.has_content())),
            }
        }));
        let second = d.prev.doc(w);
        assert_ne!(first, second);
        assert_eq!(d.tabs(w).len(), 2);
        assert_eq!(d.prev.menu_state().edits.title(false), "Undo");
        assert_eq!(d.prev.menu_state().edits.title(true), "Redo");
        assert!(!d.prev.menu_state().enabled_for("undo"));
        command(&mut d, w, Action::Undo);
        d.send(Message::External(External::Menu(Action::Undo)));
        assert_eq!(d.prev.save_state(second), SaveState::Saved);
        self.edit(&mut d, w, 'B');
        d.send(Message::Strip(w, tabs::StripMessage::Select(first)));
        assert!(d.prev.menu_state().enabled_for("undo"));
        assert_eq!(d.prev.menu_state().edits.title(false), title);
        command(&mut d, w, Action::Undo);
        d.send(Message::CloseRequested(w));
        if matches!(self, Self::Markdown) {
            d.send_markdown(second, Md::LeaveDecision(markdown::LeaveChoice::Save));
        }
        assert!(d.run_until(LIMIT, |d| d.closed.contains(&w)));
        self.check(&a, &original, None);
        self.check(&b, &original, Some('B'));
    }

    fn after_save(self) {
        let (_dir, a, original) = self.files();
        let (mut d, w) = self.open(&a);
        let doc = d.prev.doc(w);
        self.edit(&mut d, w, 'A');
        command(&mut d, w, Action::Save);
        assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
        self.check(&a, &original, Some('A'));
        command(&mut d, w, Action::Undo);
        assert_ne!(d.prev.save_state(doc), SaveState::Saved);
        command(&mut d, w, Action::Save);
        d.close_and_wait(w, LIMIT);
        self.check(&a, &original, None);
        let before = std::fs::read(&a).unwrap();
        let (mut d, w) = self.open(&a);
        assert!(!d.prev.menu_state().enabled_for("undo"));
        command(&mut d, w, Action::Undo);
        d.close_and_wait(w, LIMIT);
        assert_eq!(std::fs::read(&a).unwrap(), before);
    }
}

#[test]
fn same_named_files_in_two_folders_keep_separate_undo_pdf() {
    Format::Pdf.same_names();
}
#[test]
fn same_named_files_in_two_folders_keep_separate_undo_photo() {
    Format::Photo.same_names();
}
#[test]
fn same_named_files_in_two_folders_keep_separate_undo_markdown() {
    Format::Markdown.same_names();
}
#[test]
fn undo_after_save_and_reopen_pdf() {
    Format::Pdf.after_save();
}
#[test]
fn undo_after_save_and_reopen_photo() {
    Format::Photo.after_save();
}
#[test]
fn undo_after_save_and_reopen_markdown() {
    Format::Markdown.after_save();
}

#[test]
fn property_undo_state_matches_what_command_z_does() {
    use super::super::property_tests::random::Rng;
    for format in [Format::Pdf, Format::Photo, Format::Markdown] {
        let mut rng = Rng::new(0x322);
        let (_dir, path, original) = format.files();
        let (mut d, w) = format.open(&path);
        let doc = d.prev.doc(w);
        if matches!(format, Format::Markdown) {
            d.send_markdown(doc, Md::ToggleEdit);
        }
        // Independently count identical, discrete edits. Paste stays one step
        // even when the text editor groups adjacent typed characters.
        let (mut applied, mut total) = (0_usize, 0);
        for step in 0..32 {
            let menu = d.prev.menu_state();
            assert_eq!(
                menu.enabled_for("undo"),
                applied > 0,
                "seed 0x322 step {step}"
            );
            assert_eq!(
                menu.enabled_for("redo"),
                applied < total,
                "seed 0x322 step {step}"
            );
            match if step == 31 { 4 } else { rng.usize(5) } {
                0 | 1 => {
                    if matches!(format, Format::Markdown) {
                        d.send_markdown(
                            doc,
                            Md::EditAction(Input::Edit(Text::Paste(std::sync::Arc::new(
                                "B".into(),
                            )))),
                        );
                    } else {
                        format.edit(&mut d, w, 'B');
                    }
                    applied += 1;
                    total = applied;
                }
                2 => {
                    command(&mut d, w, Action::Undo);
                    applied = applied.saturating_sub(1);
                }
                3 => {
                    command(&mut d, w, Action::Redo);
                    applied = (applied + 1).min(total);
                }
                _ => {
                    command(&mut d, w, Action::Save);
                    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
                    match format {
                        Format::Pdf => assert_eq!(notes_on_disk(&path), vec!["B"; applied]),
                        Format::Photo => {
                            let mut image = ::image::open(&original).unwrap();
                            for _ in 0..applied % 4 {
                                image = image.rotate90();
                            }
                            assert_eq!(::image::open(&path).unwrap().to_rgba8(), image.to_rgba8());
                        }
                        Format::Markdown => assert_eq!(
                            std::fs::read_to_string(&path).unwrap(),
                            format!("{}feedback", "B".repeat(applied))
                        ),
                    }
                }
            }
            match format {
                Format::Pdf => {
                    assert!(d.run_until(LIMIT, |d| !d.viewer(w).has_edits_in_flight()));
                    let page = iced::futures::executor::block_on(d.viewer(w).handle.markup(0))
                        .unwrap()
                        .unwrap();
                    assert_eq!(page.annotations.len(), applied);
                }
                Format::Photo => assert_eq!(
                    d.images(w).unwrap().edited_size(),
                    Some(if applied % 2 == 0 { (40, 20) } else { (20, 40) })
                ),
                Format::Markdown => {
                    let shown = d.prev.markdown_mut(doc).unwrap().shared_text();
                    assert_eq!(shown.trim_end(), format!("{}feedback", "B".repeat(applied)));
                }
            }
        }
        d.close_and_wait(w, LIMIT);
    }
}
