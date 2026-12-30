use super::*;
use crate::saving::SaveState;

#[test]
fn an_edit_queued_for_a_photo_that_cannot_open_is_a_failed_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9, 9, 9, 255]);
    let (mut win, _) = ImageWindow::open(vec![(path, PNG)]);
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert_eq!(win.save_state(), SaveState::Saving);
    let load = win.items[0].load;
    let _ = win.update(Message::Loaded(0, load, Err("damaged".into())));
    assert!(win.pending_edits.is_empty());
    assert_eq!(win.save_state(), SaveState::Failed);
    win.ask_unsaved();
    let _ = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Discard));
    assert_eq!(win.save_state(), SaveState::Saved);
}

#[test]
fn one_photo_still_drawing_never_hides_another_that_waits_to_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let entries = ["1.png", "2.png"].map(|name| (write_png(&dir, name, 8, 5, [9; 4]), PNG));
    for drawing in [0, 1] {
        let mut win = open_loaded(entries.to_vec());
        for index in [0, 1] {
            let _ = win.update(Message::Select(index));
            let _ = win.update(Message::Edit(Edit::RotateRight));
            let shown = win.shown_mut(index).unwrap();
            let edits = shown.editor.as_ref().unwrap().generation;
            shown.full_wanted = false;
            shown.kept_generation = 0;
            shown.full_rendering = (index == drawing).then_some(edits);
        }
        let states: Vec<_> = win.unsaved_rendering().map(|(.., busy)| busy).collect();
        assert_eq!(states, [drawing == 0, drawing == 1]);
        assert_eq!(win.save_state(), SaveState::Owed);
        win.items[1].save_failed = true;
        let other = [SaveState::Saving, SaveState::Owed][drawing];
        assert_eq!(win.save_state(), other);
        let _ = win.update(Message::Saved(0, 1, Ok(())));
        assert_eq!(win.save_state(), SaveState::Failed);
    }
}

#[test]
fn external_replacement_keeps_an_unsaved_svg_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diagram.svg");
    let write = |file: &Path, width| {
        std::fs::write(file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="80"><rect width="90" height="60"/></svg>"#)).unwrap();
    };
    write(&path, 120);
    let mut win = open_loaded(vec![(path.clone(), Source::Svg)]);
    let replacement = dir.path().join("replacement.svg");
    write(&replacement, 240);
    std::fs::rename(replacement, &path).unwrap();
    let _ = win.update(Message::FileChangedOnDisk);
    assert!(win.live_reload_in_flight.is_some());
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert!(win.edited_picture_paths().any(|p| p == path));
    let _ = win.update(Message::LiveReloaded(
        0,
        win.live_reload_generation,
        load(&path, Source::Svg),
    ));
    assert!(win.edited_picture_paths().any(|p| p == path));
    let _ = win.update(Message::FileChangedOnDisk);
    assert!(win.live_reload_in_flight.is_none());
}

#[test]
fn adjust_size_follows_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let _ = win.update(Message::TogglePanel(Panel::AdjustSize));
    let _ = win.update(Message::Edit(Edit::RotateRight));
    let _ = win.update(Message::Edit(Edit::ApplySize));
    assert_eq!(win.items[0].size, Some((5, 8)));
    let _ = win.update(Message::Edit(Edit::Undo));
    assert!(!win.edited());
}

#[test]
fn adjust_size_rejects_an_oversized_frame_before_drawing() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 8, [9; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let _ = win.update(Message::TogglePanel(Panel::AdjustSize));
    let _ = win.update(Message::SizeWidth("12000".into()));
    let _ = win.update(Message::SizeHeight("12000".into()));
    let shown = win.shown_mut(0).unwrap();
    shown.preview_running = true;
    shown.full_rendering = Some(0);
    let _ = win.update(Message::Edit(Edit::ApplySize));
    assert_eq!(win.items[0].size, Some((8, 8)));
    assert!(!win.edited() && win.notice.is_some());
}

#[test]
fn damaged_replacement_waits_for_another_revision() {
    let dir = tempfile::tempdir().unwrap();
    let png = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let svg = dir.path().join("drawing.svg");
    std::fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"/>"#,
    )
    .unwrap();
    for (path, source) in [(svg, Source::Svg), (png, PNG)] {
        let good = std::fs::read(&path).unwrap();
        let mut win = open_loaded(vec![(path.clone(), source)]);
        std::fs::write(&path, b"damaged").unwrap();
        let _ = win.update(Message::FileChangedOnDisk);
        assert!(win.live_reload_in_flight.is_some());
        let result = load(&path, source);
        assert!(result.is_err());
        let _ = win.update(Message::LiveReloaded(0, win.live_reload_generation, result));
        let _ = win.update(Message::FileChangedOnDisk);
        assert!(win.live_reload_in_flight.is_none(), "{path:?}");
        std::fs::write(&path, good).unwrap();
        let _ = win.update(Message::FileChangedOnDisk);
        assert!(win.live_reload_in_flight.is_some());
        let _ = win.update(Message::LiveReloaded(
            0,
            win.live_reload_generation,
            load(&path, source),
        ));
        assert!(win.item_matches_clean_disk_file(0));
    }
}

#[test]
fn inspector_preserves_keyword_punctuation_on_a_description_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    image::RgbImage::new(20, 20).save(&path).unwrap();
    let bytes = metadata::set_description_and_keywords(
        std::fs::read(&path).unwrap(),
        None,
        &["Smith, John".into()],
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut win = open_loaded(vec![(
        path.clone(),
        Source::Raster(prev_image::ImageFormat::Jpeg),
    )]);
    let details = metadata::read(&bytes);
    let _ = win.update(Message::InspectorLoaded(0, details, true, vec![]));
    let _ = win.update(Message::DescriptionChanged("Exam".into()));
    let task = win.flush();
    run(&mut win, task);
    let saved = metadata::read(&std::fs::read(&path).unwrap());
    assert_eq!(saved.description.as_deref(), Some("Exam"));
    assert_eq!(saved.keywords, ["Smith, John"]);
    assert!(!win.has_unsaved_metadata());
}

#[test]
fn inspector_refreshes_location_during_typing() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let details = Details {
        location: Some((1., 2.)),
        ..Details::default()
    };
    let _ = win.update(Message::InspectorLoaded(0, details, true, vec![]));
    let _ = win.update(Message::DescriptionChanged("Draft".into()));
    let _ = win.update(Message::InspectorLoaded(
        0,
        Details::default(),
        true,
        vec![],
    ));
    let inspector = win.inspector.unwrap();
    assert_eq!(inspector.description, "Draft");
    assert_eq!(inspector.details.location, None);
}

#[test]
fn padded_xmp_survives_reopening_and_editing() {
    use metadata::{read, remove_location, set_description_and_keywords};
    let packet = "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
        xmlns:exif=\"http://ns.adobe.com/exif/1.0/\" exif:GPSLatitude=\"52,30.0N\" exif:GPSLongitude=\"13,24.0W\">\
        <dc:subject><rdf:Bag><rdf:li>lab</rdf:li></rdf:Bag></dc:subject>\
        </rdf:Description></rdf:RDF>\0\0";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("padded.jpg");
    image::RgbImage::new(20, 20).save(&path).unwrap();
    let jpeg = std::fs::read(&path).unwrap();
    let xmp = [
        b"http://ns.adobe.com/xap/1.0/\0".as_slice(),
        packet.as_bytes(),
    ]
    .concat();
    let len = u16::try_from(xmp.len() + 2).unwrap().to_be_bytes();
    std::fs::write(
        &path,
        [&jpeg[..2], b"\xff\xe1", &len, &xmp, &jpeg[2..]].concat(),
    )
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let details = read(&bytes);
    assert_eq!(details.keywords, ["lab"]);
    assert!(details.location.is_some());
    let edited = set_description_and_keywords(bytes, Some("Exam"), &details.keywords).unwrap();
    std::fs::write(&path, remove_location(edited).unwrap()).unwrap();
    let saved = read(&std::fs::read(path).unwrap());
    assert_eq!(saved.keywords, ["lab"]);
    assert_eq!(saved.description.as_deref(), Some("Exam"));
    assert_eq!(saved.location, None);
}

#[test]
fn a_busy_revision_is_not_an_external_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path.clone(), PNG)]);
    let revision = win.items[0].known_revision.clone().unwrap();
    let (locked, wait) = std::sync::mpsc::channel();
    let (release, resume) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let path = &path;
        scope.spawn(move || {
            let _ = revision.write(path, false, None, |_| {
                locked.send(()).unwrap();
                let _ = resume.recv();
                Err("cancel".into())
            });
        });
        wait.recv().unwrap();
        let watched = win.watched_file();
        let _ = win.update(Message::FileChangedOnDisk);
        release.send(()).unwrap();
        assert!(win.live_reload_in_flight.is_none() && watched.is_none());
    });
    let next = write_png(&dir, "new.png", 5, 8, [10; 4]);
    std::fs::rename(next, path).unwrap();
    let _ = win.update(Message::FileChangedOnDisk);
    assert!(win.live_reload_in_flight.is_some());
}

#[test]
fn cancelling_export_stops_blocking_title_bar_split_and_shortcuts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 40, 60, 255]))
        .save(&path)
        .unwrap();
    let source = Source::Raster(prev_image::ImageFormat::Png);
    let (mut win, _) = ImageWindow::open(vec![(path.clone(), source)]);
    let _ = win.update(Message::Loaded(0, win.items[0].load, load(&path, source)));

    assert!(!win.blocks_title_bar_drag());
    assert!(!win.blocks_split_command(false));
    assert!(!win.blocks_shortcut_input());

    let _ = win.update(Message::Export);
    assert!(win.blocks_title_bar_drag());
    assert!(win.blocks_split_command(false));
    assert!(win.blocks_shortcut_input());

    let _ = win.update(Message::ExportCancel);
    assert!(!win.blocks_title_bar_drag());
    assert!(!win.blocks_split_command(false));
    assert!(!win.blocks_shortcut_input());

    let _ = win.update(Message::Export);
    let _ = win.update(Message::ExportChoose);
    assert!(win.blocks_title_bar_drag());
    assert!(win.blocks_split_command(false));
    assert!(win.blocks_shortcut_input());

    let load_id = win.items[0].load;
    let _ = win.update(Message::ExportTargetFor(0, load_id, Ok(None)));
    assert!(!win.blocks_title_bar_drag());
    assert!(!win.blocks_split_command(false));
    assert!(!win.blocks_shortcut_input());
}

#[test]
fn a_photo_changed_by_another_app_brings_its_own_details() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 40, 30, [120; 4]);
    let mut win = open_loaded(vec![(path.clone(), PNG)]);
    let _ = win.update(Message::TogglePanel(Panel::Inspector));
    captioned(&mut win, "");
    win.selection = Some((0.1, 0.1, 0.5, 0.5));
    let replacement = write_png(&dir, "new.png", 40, 30, [10; 4]);
    let bytes = std::fs::read(&replacement).unwrap();
    let bytes =
        prev_image::metadata::set_description_and_keywords(bytes, Some("From Preview"), &[])
            .unwrap();
    std::fs::write(&replacement, bytes).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    let changed = win.update(Message::FileChangedOnDisk);
    run(&mut win, changed);
    assert!(win.selection.is_none());
    assert_eq!(win.inspector.as_ref().unwrap().description, "From Preview");
}

struct Locked(PathBuf);

impl Locked {
    fn flag(&self, flag: &str) {
        let set = std::process::Command::new("chflags")
            .arg(flag)
            .arg(&self.0)
            .status();
        assert!(set.is_ok_and(|status| status.success()));
    }

    fn new(path: &Path) -> Self {
        let lock = Self(path.to_owned());
        lock.flag("uchg");
        lock
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        self.flag("nouchg");
    }
}

fn finish(win: &mut ImageWindow, task: Task<Message>) {
    // waits: the pause before an autosave, cut short.
    crate::with_autosave_delay(Duration::from_millis(5), || run(win, task));
}

fn size(path: &Path) -> (u32, u32) {
    image::image_dimensions(path).unwrap()
}

fn discard(win: &mut ImageWindow) {
    win.ask_unsaved();
    let _ = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Discard));
}

fn first_photo_locked(dir: &tempfile::TempDir) -> (ImageWindow, [PathBuf; 2], Locked) {
    let paths = ["1.png", "2.png"].map(|name| write_png(dir, name, 8, 5, [9; 4]));
    let mut win = open_loaded(paths.iter().map(|p| (p.clone(), PNG)).collect());
    let lock = Locked::new(&paths[0]);
    let turn = win.update(Message::Edit(Edit::RotateRight));
    finish(&mut win, turn);
    assert_eq!(win.save_state(), SaveState::Failed);
    (win, paths, lock)
}

#[test]
fn a_locked_photo_waits_with_its_question_until_the_others_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, paths, lock) = first_photo_locked(&dir);
    let _ = win.update(Message::Select(1));
    let drawing = win.update(Message::Edit(Edit::RotateRight));
    let closing = win.flush();
    assert_eq!(win.save_state(), SaveState::Saving);
    finish(&mut win, closing);
    assert_eq!(win.save_state(), SaveState::Saving);
    finish(&mut win, drawing);
    assert_eq!(win.save_state(), SaveState::Failed);
    discard(&mut win);
    assert_eq!(win.save_state(), SaveState::Saved);
    drop(lock);
    let closing = win.flush();
    finish(&mut win, closing);
    assert_eq!(paths.map(|path| size(&path)), [(8, 5), (5, 8)]);
}

#[test]
fn unlocking_a_photo_lets_the_next_close_save_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, paths, lock) = first_photo_locked(&dir);
    drop(lock);
    let closing = win.flush();
    finish(&mut win, closing);
    assert_eq!(win.save_state(), SaveState::Saved);
    assert_eq!(size(&paths[0]), (5, 8));
}

#[test]
fn closing_without_saving_keeps_an_edit_made_behind_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, paths, _lock) = first_photo_locked(&dir);
    win.ask_unsaved();
    let _ = win.select(1);
    let turn = win.update(Message::Edit(Edit::RotateRight));
    let _ = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Discard));
    assert_ne!(win.save_state(), SaveState::Saved);
    let closing = win.flush();
    finish(&mut win, closing);
    finish(&mut win, turn);
    assert_eq!(win.save_state(), SaveState::Saved);
    assert_eq!(paths.map(|path| size(&path)), [(8, 5), (5, 8)]);
}

#[test]
fn a_new_question_names_what_an_earlier_answer_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, ..) = first_photo_locked(&dir);
    discard(&mut win);
    win.reset_quit_discard();
    assert_eq!(win.save_state(), SaveState::Failed);
    discard(&mut win);
    win.ask_unsaved();
    assert_eq!(win.save_state(), SaveState::Failed);
}

#[test]
fn a_description_is_written_although_another_photo_is_locked() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, paths, _lock) = first_photo_locked(&dir);
    let _ = win.select(1);
    captioned(&mut win, "Resubmit by Friday");
    let closing = win.flush();
    finish(&mut win, closing);
    assert_eq!(win.save_state(), SaveState::Failed);
    discard(&mut win);
    assert_eq!(win.save_state(), SaveState::Saved);
    let saved = metadata::read(&std::fs::read(&paths[1]).unwrap());
    assert_eq!(saved.description.as_deref(), Some("Resubmit by Friday"));
}

#[test]
fn the_question_names_what_closing_drops() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, _, _lock) = first_photo_locked(&dir);
    assert_eq!(win.unsaved_words(), crate::fl!("image-unsaved-failed"));
    let _ = win.select(1);
    let words = win.unsaved_words();
    assert!(words.contains("“1.png”") && !words.contains("other"));
    let _ = win.update(Message::Edit(Edit::RotateRight));
    let _ = win.update(Message::Saved(1, 1, Err("full".into())));
    captioned(&mut win, "Late");
    win.inspector.as_mut().unwrap().save_failed = true;
    let words = win.unsaved_words();
    assert!(words.contains("“1.png”") && words.contains("1 other image."));
    assert!(words.contains("description") && win.unsaved_exports());
}

#[test]
fn the_questions_export_goes_to_the_photo_that_cannot_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let entries = ["1.png", "2.png"].map(|name| (write_png(&dir, name, 8, 5, [9; 4]), PNG));
    let mut win = open_loaded(entries.to_vec());
    for index in [1, 0] {
        let _ = win.update(Message::Select(index));
        let _ = win.update(Message::Edit(Edit::RotateRight));
    }
    let _ = win.update(Message::Saved(1, 1, Err("locked".into())));
    win.ask_unsaved();
    let _ = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Export));
    assert_eq!(win.current, 1);
    assert!(win.export_dialog_open());
}

#[test]
fn a_file_that_holds_no_description_takes_no_typing() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let ready = |writable| Message::InspectorLoaded(0, Details::default(), writable, vec![]);
    let _ = win.update(ready(false));
    let _ = win.update(Message::DescriptionChanged("Late".into()));
    assert!(!win.has_unsaved_metadata());
    let _ = win.update(ready(true));
    let _ = win.update(Message::DescriptionChanged("Late".into()));
    let _ = win.update(ready(false));
    let _ = win.update(Message::DescriptionChanged("Late work".into()));
    assert_eq!(win.inspector.as_ref().unwrap().description, "Late work");
    assert_eq!(win.save_state(), SaveState::Failed);
}

fn mark(win: &mut ImageWindow) -> Task<Message> {
    use crate::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    let place = prev_pdf::geometry::Rect::new(10., 10., 35., 35.);
    let add = AgentEdit::Add {
        page: 0,
        annotation: Annotation::new(new_id(), Kind::Square, place),
    };
    let edit = pdf_window::Message::Edit(EditMessage::Agent(Box::new(add)));
    win.update(Message::Markup(win.current, edit))
}

fn marked(dir: &tempfile::TempDir) -> ImageWindow {
    let path = write_png(dir, "essay.png", 60, 40, [200; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let opening = win.update(Message::ToggleMarkup);
    finish(&mut win, opening);
    win
}

fn export_marks(win: &mut ImageWindow, target: &Path) -> Task<Message> {
    let _ = win.update(Message::Export);
    let _ = win.update(Message::ExportFormat("png"));
    win.update(Message::ExportTarget(Ok(Some(target.to_owned()))))
}

#[test]
fn an_export_is_waited_for_after_its_marks_are_gone_and_never_counts_for_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut win = marked(&dir);
    let task = mark(&mut win);
    finish(&mut win, task);
    let target = dir.path().join("copy.png");
    let export = export_marks(&mut win, &target);
    let undo = win.update(Message::Undo);
    finish(&mut win, undo);
    let closed = win.update(Message::ToggleMarkup);
    finish(&mut win, closed);
    assert!(!win.is_marking_up());
    assert_eq!(win.save_state(), SaveState::Saving);
    let opening = win.update(Message::ToggleMarkup);
    finish(&mut win, opening);
    let task = mark(&mut win);
    finish(&mut win, task);
    finish(&mut win, export);
    assert_eq!(size(&target), (60, 40));
    assert_eq!(win.save_state(), SaveState::Saved);
    assert!(win.has_unexported_markup());
}

#[test]
fn a_mark_that_failed_during_an_export_does_not_hide_the_next_one() {
    use crate::pdf::viewer::PdfMessage;
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let mut win = marked(&dir);
    let task = mark(&mut win);
    finish(&mut win, task);
    let failing = mark(&mut win);
    let export = export_marks(&mut win, &dir.path().join("copy.png"));
    let mut replies = iced_runtime::task::into_stream(failing).unwrap();
    let mut failed = false;
    while let Some(action) = block_on(replies.next()) {
        let iced_runtime::Action::Output(Message::Markup(
            _,
            pdf_window::Message::Viewer(PdfMessage::Edited(sent, _)),
        )) = action
        else {
            continue;
        };
        let refused = PdfMessage::Edited(sent, Err("refused".into()));
        let _ = win.update(Message::Markup(0, pdf_window::Message::Viewer(refused)));
        failed = true;
    }
    assert!(failed);
    finish(&mut win, export);
    let exported = !win.has_unexported_markup();
    let task = mark(&mut win);
    finish(&mut win, task);
    assert!(win.has_unexported_markup());
    assert!(exported);
}

fn unmarked(dir: &tempfile::TempDir) -> ImageWindow {
    let path = write_png(dir, "essay.png", 60, 40, [200; 4]);
    open_loaded(vec![(path, PNG)])
}

fn drop_words(win: &mut ImageWindow, words: &str) -> Task<Message> {
    let words = crate::drag::Dropped::Text(words.into());
    let copy = crate::drag::Action::Copy;
    win.drop_in(300., 200., words, copy, false, |_| {}).0
}

fn words(win: &ImageWindow) -> Vec<String> {
    let markup = win.items[0].markup.as_ref().unwrap();
    let page = &markup.window.viewer().unwrap().markup[&0];
    page.annotations
        .iter()
        .map(|a| a.contents.clone())
        .collect()
}

#[test]
fn drops_before_markup_opens_are_waited_for_and_all_land_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut win = unmarked(&dir);
    let making = drop_words(&mut win, "First");
    let _ = win.shortcut(Action::Tool(crate::shortcuts::ToolKey::Pen));
    let second = drop_words(&mut win, "Second");
    assert_eq!(win.save_state(), SaveState::Saving);
    assert!(!win.share_status().permits(true));
    let mut opening = second;
    for message in outputs(making) {
        opening = Task::batch([opening, win.update(message)]);
    }
    assert!(win.items[0].markup.is_some());
    assert_eq!(win.save_state(), SaveState::Saving);
    let third = drop_words(&mut win, "Third");
    finish(&mut win, Task::batch([opening, third]));
    assert_eq!(words(&win), ["First", "Second", "Third"]);
    assert_eq!(win.save_state(), SaveState::Saved);
    assert!(win.has_unexported_markup() && !win.request_close());
}

#[test]
fn a_paste_with_nothing_to_paste_or_no_markup_lets_the_photo_close() {
    let dir = tempfile::tempdir().unwrap();
    for made in [true, false] {
        let mut win = unmarked(&dir);
        let making = win.shortcut(Action::Paste).unwrap();
        assert_eq!(win.save_state(), SaveState::Saving);
        if made {
            finish(&mut win, making);
        } else {
            let load = win.items[0].load;
            let _ = win.update(Message::MarkupMade(0, load, 1., Err("no room".into())));
            assert!(win.notice.is_some());
        }
        assert_eq!(win.save_state(), SaveState::Saved);
        assert!(win.request_close());
    }
}

#[test]
fn a_photo_waits_for_a_drop_still_being_read() {
    let dir = tempfile::tempdir().unwrap();
    let win = unmarked(&dir);
    let place = win.drop_photo();
    assert_eq!(win.save_state(), SaveState::Saving);
    assert!(!win.share_status().permits(true));
    drop(place);
    assert_eq!(win.save_state(), SaveState::Saved);
}

#[test]
fn a_photo_is_not_dragged_out_without_what_is_on_its_way_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let win = unmarked(&dir);
    assert_eq!(win.file_gap(), None);
    let place = win.drop_photo();
    assert_eq!(win.file_gap(), Some(Gap::Loading));
    drop(place);
    assert_eq!(win.file_gap(), None);
}

#[test]
fn a_photo_in_markup_follows_the_setting_for_reading_scans() {
    use iced::futures::{StreamExt, executor::block_on};
    fn viewer(win: &ImageWindow) -> Option<&crate::pdf::viewer::PdfViewer> {
        win.items[0].markup.as_ref()?.window.viewer()
    }
    let dir = tempfile::tempdir().unwrap();
    for on in [true, false] {
        let mut win = unmarked(&dir);
        let _ = win.set_live_text_enabled(on);
        let mut tasks = vec![win.update(Message::ToggleMarkup)];
        // Only until it is open: no test starts Apple's reader.
        while viewer(&win).is_none() {
            let task = tasks.pop().expect("Markup opens");
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while viewer(&win).is_none()
                && let Some(action) = block_on(stream.next())
            {
                if let iced_runtime::Action::Output(message) = action {
                    tasks.push(win.update(message));
                }
            }
        }
        assert_eq!(viewer(&win).unwrap().live_text_enabled, on);
    }
}

#[test]
fn a_photo_with_something_on_its_way_to_it_is_not_moved_to_the_trash() {
    let dir = tempfile::tempdir().unwrap();
    let mut win = unmarked(&dir);
    let place = win.drop_photo();
    assert!(win.explain_trash_refusal());
    let arriving = crate::fl!("image-mark-arriving");
    assert_eq!(win.notice.take(), Some(arriving));
    drop(place);
    assert!(!win.explain_trash_refusal() && win.notice.is_none());
}

#[test]
fn giving_up_the_marks_of_one_photo_still_asks_about_a_drop_on_another() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["a.png", "b.png"].map(|name| write_png(&dir, name, 60, 40, [200; 4]));
    let mut win = open_loaded(paths.map(|path| (path, PNG)).to_vec());
    let drop_on_a = drop_words(&mut win, "Grade A");
    finish(&mut win, drop_on_a);
    let _ = win.select(1);
    let place = win.drop_photo();
    assert!(!win.request_close() && !win.names_late());
    let give_up = || Message::Close(CloseChoice::Discard);
    let _ = win.update(give_up());
    assert!(!win.take_closing() && win.close_prompt && win.names_late());
    let _ = win.update(give_up());
    assert!(!win.take_closing(), "nobody has read it yet");
    win.late_asked = Instant::now().checked_sub(crate::ui::component::STANDS);
    let _ = win.update(give_up());
    assert!(win.take_closing());
    win.confirm_quit_discard();
    assert_eq!(win.save_state(), SaveState::Saved);

    assert!(!win.request_close());
    let _ = win.update(give_up());
    drop(place);
    assert!(win.close_prompt && !win.names_late());
    let _ = win.update(Message::Close(CloseChoice::Cancel));
    assert!(!win.take_closing() && !win.close_prompt);
}

#[test]
fn no_picture_leaves_a_photo_without_what_is_on_its_way_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut win = unmarked(&dir);
    let place = win.drop_photo();
    let target = dir.path().join("copy.png");
    let arriving = crate::fl!("image-mark-arriving");
    type Way = fn(&mut ImageWindow, &Path) -> Task<Message>;
    let ways: [Way; 4] = [
        |win, target| export_marks(win, target),
        |win, _| win.print(),
        |win, _| win.update(Message::CopyImage),
        |win, _| win.prepare_share().unwrap(),
    ];
    for way in ways {
        win.notice = None;
        let task = way(&mut win, &target);
        assert!(outputs(task).is_empty());
        assert_eq!(win.notice.as_deref(), Some(arriving.as_str()));
    }
    assert_eq!(win.edited_picture_paths().count(), 1);
    drop(place);
    assert_eq!(win.edited_picture_paths().count(), 0);
    let task = export_marks(&mut win, &target);
    finish(&mut win, task);
    assert_eq!(size(&target), (60, 40));
}

#[test]
fn a_copied_photo_is_packed_beside_the_window_and_closing_waits_for_it() {
    use crate::paste::{Clip, read};
    let dir = tempfile::tempdir().unwrap();
    let mut win = unmarked(&dir);
    win.notice = Some("Could not save".into());
    for copied_since in [false, true] {
        crate::paste::mark_pages().unwrap();
        let task = win.update(Message::CopyImage);
        assert_eq!(win.save_state(), SaveState::Saving);
        let mut answers = outputs(task);
        let copied = answers.pop().unwrap();
        assert!(answers.is_empty());
        let Message::Copied(_, Ok(png)) = &copied else {
            panic!("the answer holds the finished picture");
        };
        let picture = image::load_from_memory(png).unwrap().to_rgba8();
        assert!(picture.dimensions() == (60, 40) && picture.pixels().all(|p| p.0 == [200; 4]));
        if copied_since {
            crate::paste::mark_pages().unwrap();
        }
        let _ = win.update(copied);
        assert_eq!(win.save_state(), SaveState::Saved);
        match read().unwrap() {
            Clip::Image(image) => {
                assert!(!copied_since && image.pixels == picture.into_raw());
            }
            Clip::Pages => assert!(copied_since),
            other => panic!("{other:?}"),
        }
        assert_eq!(win.notice.as_deref(), Some("Could not save"));
    }
}

fn jpeg_with_block(path: &Path, block: &[u8]) {
    image::RgbImage::new(20, 10).save(path).unwrap();
    let jpeg = std::fs::read(path).unwrap();
    let contents = [b"Exif\0\0", block].concat();
    let length = u16::try_from(contents.len() + 2).unwrap().to_be_bytes();
    let parts = [&jpeg[..2], b"\xff\xe1", &length, &contents, &jpeg[2..]];
    std::fs::write(path, parts.concat()).unwrap();
}

const JPEG: Source = Source::Raster(prev_image::ImageFormat::Jpeg);

#[test]
fn a_photo_whose_notes_cannot_be_kept_is_not_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    jpeg_with_block(&path, b"no notes at all");
    let before = std::fs::read(&path).unwrap();
    let (mut win, first) = ImageWindow::open(vec![(path.clone(), JPEG)]);
    run(&mut win, first);
    assert!(win.save_format().is_none());
    let turn = win.update(Message::Edit(Edit::RotateRight));
    drop(turn);
    let flush = win.flush();
    run(&mut win, flush);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(win.save_state(), SaveState::Failed);
    assert_eq!(win.unsaved_words(), crate::fl!("image-notes-copy"));
}

#[test]
fn the_inspector_waits_for_the_photo_and_then_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    jpeg_with_block(&path, b"no notes at all");
    let (mut win, first) = ImageWindow::open(vec![(path, JPEG)]);
    let asked = win.update(Message::TogglePanel(Panel::Inspector));
    run(&mut win, asked);
    assert!(win.inspector.is_none(), "nothing is known yet");
    run(&mut win, first);
    let details = &win.inspector.as_ref().unwrap().details;
    assert_eq!(details.unsure, Some(metadata::Unsure::Unread));
}

#[test]
fn a_photo_edited_in_another_tab_is_not_moved_to_the_trash() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut owner = open_loaded(vec![(path.clone(), PNG)]);
    let mut peer = open_loaded(vec![(path.clone(), PNG)]);
    assert!(peer.share_edits_with(&mut owner, &path));
    assert!(!peer.explain_trash_refusal());
    let turned = owner.update(Message::Edit(Edit::RotateRight));
    assert!(peer.explain_trash_refusal());
    peer.notice = None;
    let _ = peer.update(Message::TrashCurrent);
    assert!(path.exists() && peer.notice.is_some());
    run(&mut owner, turned);
    let flush = owner.flush();
    run(&mut owner, flush);
    assert_eq!(size(&path), (5, 8));
    let _ = owner.sync_saved_photos();
    let read = peer.sync_saved_photos().unwrap();
    run(&mut peer, read);
    assert!(!peer.explain_trash_refusal());
    assert!(peer.item_matches_clean_disk_file(0));
}

#[test]
fn a_neighbor_saved_in_another_tab_does_not_count_as_opened() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["1.png", "2.png"].map(|name| write_png(&dir, name, 8, 5, [9; 4]));
    let [seen, neighbor] = &paths;
    let mut owner = open_loaded(vec![(neighbor.clone(), PNG)]);
    let mut peer = open_loaded(paths.clone().map(|path| (path, PNG)).to_vec());
    peer.items[1].visited = false;
    assert!(peer.share_edits_with(&mut owner, neighbor));
    let turned = owner.update(Message::Edit(Edit::RotateRight));
    run(&mut owner, turned);
    let flush = owner.flush();
    run(&mut owner, flush);
    let _ = owner.sync_saved_photos();
    let read = peer.sync_saved_photos().unwrap();
    run(&mut peer, read);
    assert_eq!(peer.opened_paths().collect::<Vec<_>>(), [seen.as_path()]);
}

#[test]
fn a_place_chosen_for_a_photo_that_changed_meanwhile_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let target = dir.path().join("copy.png");
    for chosen in [Some(target.clone()), None] {
        let mut owner = open_loaded(vec![(path.clone(), PNG)]);
        let mut peer = open_loaded(vec![(path.clone(), PNG)]);
        assert!(peer.share_edits_with(&mut owner, &path));
        let _ = peer.update(Message::Export);
        let _ = peer.update(Message::ExportChoose);
        let load = peer.items[0].load;
        let _ = owner.update(Message::Edit(Edit::RotateRight));
        let _ = owner.update(Message::Exported(0, Some(1), Ok(path.clone())));
        let _ = owner.sync_saved_photos();
        let read = peer.sync_saved_photos().unwrap();
        run(&mut peer, read);
        peer.notice = None;
        let picked = chosen.is_some();
        let _ = peer.update(Message::ExportTargetFor(0, load, Ok(chosen)));
        assert_eq!(peer.notice.is_some(), picked);
        assert!(peer.exports_running == 0 && !target.exists());
    }
}

#[test]
fn an_arrow_pressed_while_a_version_goes_back_does_not_act_later() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["1.png", "2.png"].map(|name| (write_png(&dir, name, 8, 5, [9; 4]), PNG));
    let mut win = open_loaded(paths.to_vec());
    captioned(&mut win, "Resubmit");
    let load = win.items[0].load;
    win.restoring = Some((0, load));
    win.metadata_running = 1;
    let step = win.step_photo(1);
    assert_eq!(win.current, 0);
    let back = win.update(Message::VersionRestored(0, load, Ok(())));
    run(&mut win, Task::batch([step, back]));
    captioned(&mut win, "Resubmit by Friday");
    let save = win.update(Message::SaveMetadata);
    run(&mut win, save);
    let saved = prev_image::metadata::read(&std::fs::read(&paths[0].0).unwrap());
    assert_eq!(saved.description.as_deref(), Some("Resubmit by Friday"));
    assert_eq!(win.current, 0);
}

/// What `act` finds while a save of the first photo holds its file.
fn during_a_save<T>(win: &mut ImageWindow, act: impl FnOnce(&mut ImageWindow) -> T) -> T {
    let path = win.items[0].path.clone();
    let revision = win.items[0].known_revision.clone().unwrap();
    let (locked, wait) = std::sync::mpsc::channel();
    let (release, resume) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = revision.write(&path, false, None, |_| {
                locked.send(()).unwrap();
                let _ = resume.recv();
                Err("cancel".into())
            });
        });
        wait.recv().unwrap();
        let found = act(win);
        release.send(()).unwrap();
        found
    })
}

#[test]
fn a_photo_being_saved_is_not_called_changed_by_another_app() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path.clone(), PNG)]);
    let answers = |win: &mut ImageWindow| {
        let mut said = |message| {
            win.notice = None;
            let _ = win.update(message);
            win.notice.take()
        };
        let trash = said(Message::TrashCurrent);
        let _ = said(Message::Named(true));
        let _ = said(Message::ImageNamed("other.png".into()));
        let rename = said(Message::ImageRename);
        let _ = said(Message::Named(false));
        let _ = said(Message::Export);
        let warned = win.export_choice.as_ref().unwrap().replaced;
        let _ = win.update(Message::ExportCancel);
        (trash, rename, warned)
    };
    let (trash, rename, warned) = during_a_save(&mut win, answers);
    assert!(trash.unwrap().starts_with("Finish saving"));
    assert_eq!(rename, Some(crate::fl!("rename-still-saving")));
    assert!(!warned);

    let other = write_png(&dir, "new.png", 5, 8, [10; 4]);
    std::fs::rename(other, &path).unwrap();
    let (trash, rename, warned) = answers(&mut win);
    assert!(trash.unwrap().contains("changed on disk"));
    assert_eq!(rename, Some(crate::fl!("rename-changed")));
    assert!(warned && path.exists());
}

#[test]
fn an_edit_that_cannot_be_written_now_asks_instead_of_waiting_for_ever() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    for another_tab in [false, true] {
        let mut win = open_loaded(vec![(path.clone(), PNG)]);
        let mut owner = open_loaded(vec![(path.clone(), PNG)]);
        let turn = win.update(Message::Edit(Edit::RotateRight));
        if another_tab {
            let _ = owner.update(Message::Edit(Edit::RotateLeft));
            assert!(win.share_edits_with(&mut owner, &path));
        } else {
            win.shown_mut(0).unwrap().image.revision = None;
        }
        finish(&mut win, turn);
        assert_eq!(win.save_state(), SaveState::Failed, "{another_tab}");
        assert!(win.notice.is_some() && win.edited());
        assert_eq!(size(&path), (8, 5));
        win.ask_unsaved();
        assert!(win.unsaved_exports());
    }
}

#[test]
fn a_drawing_that_failed_for_an_earlier_load_says_nothing_of_this_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let load = win.items[0].load;
    let failed = |load| Message::FullFailed(0, load, 1, "stopped".into());
    let _ = win.update(failed(load + 1_000_000));
    assert!(!win.items[0].save_failed && win.notice.is_none());
    let _ = win.update(failed(load));
    assert!(win.items[0].save_failed && win.notice.is_some());
}

#[test]
fn details_read_before_a_reload_never_replace_the_later_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9; 4]);
    let mut win = open_loaded(vec![(path.clone(), PNG)]);
    let early = win.update(Message::TogglePanel(Panel::Inspector));
    image::RgbaImage::new(5, 8).save(&path).unwrap();
    let _ = win.update(Message::FileChangedOnDisk);
    let generation = win.live_reload_generation;
    let later = win.update(Message::LiveReloaded(0, generation, load(&path, PNG)));
    run(&mut win, later);
    assert!(win.inspector.as_ref().unwrap().writable_xmp);
    run(&mut win, early);
    let inspector = win.inspector.as_ref().unwrap();
    assert!(inspector.writable_xmp);
    assert_eq!(inspector.details.unsure, None);
}

#[test]
fn the_questions_export_opens_once_a_typed_description_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (mut win, paths, _lock) = first_photo_locked(&dir);
    let _ = win.select(1);
    captioned(&mut win, "Resubmit by Friday");
    win.ask_unsaved();
    let saving = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Export));
    assert_eq!(win.current, 1);
    run(&mut win, saving);
    assert_eq!(win.current, 0);
    assert!(win.export_dialog_open());
    let saved = metadata::read(&std::fs::read(&paths[1]).unwrap());
    assert_eq!(saved.description.as_deref(), Some("Resubmit by Friday"));

    // Choosing a photo in the strip opens no export.
    let _ = win.update(Message::ExportCancel);
    let _ = win.select(1);
    captioned(&mut win, "Thanks");
    let stepping = win.update(Message::Select(0));
    run(&mut win, stepping);
    assert_eq!(win.current, 0);
    assert!(!win.export_dialog_open());
}

/// More typed while the description is being saved puts the switch off again.
/// Until the asked photo shows, no export opens for the one that still does.
#[test]
fn the_questions_export_never_opens_for_another_photo() {
    for saves in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (mut win, paths, _lock) = first_photo_locked(&dir);
        let _ = win.select(1);
        captioned(&mut win, "Score 88");
        win.ask_unsaved();
        let first = win.update(Message::Unsaved(pdf_window::UnsavedChoice::Export));
        captioned(&mut win, "Score 89");
        let mut answers = outputs(first);
        let Some(saved @ Message::MetadataSaved(_, Ok(()))) = answers.pop() else {
            panic!("the first description is saved");
        };
        let away = dir.path().join("away.png");
        if !saves {
            std::fs::rename(&paths[1], &away).unwrap();
        }
        let second = win.update(saved);
        assert!(!win.export_dialog_open());
        assert_eq!(win.current, 1);
        run(&mut win, second);
        assert_eq!(win.export_dialog_open(), saves);
        assert_eq!(win.current, usize::from(!saves));
    }
}

#[test]
fn a_color_refused_by_a_marked_up_photo_leaves_its_sliders() {
    let dir = tempfile::tempdir().unwrap();
    let mut win = unmarked(&dir);
    let _ = win.update(Message::ToggleMarkup);
    assert!(win.item_is_marked(0));
    let adjust = ColorAdjust {
        exposure: 0.5,
        ..ColorAdjust::default()
    };
    let _ = win.update(Message::Edit(Edit::Color(adjust)));
    assert!(win.notice.is_some());
    assert_eq!(win.color, ColorAdjust::default());
}

#[test]
fn a_photo_gone_from_the_window_no_longer_speaks_for_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["1.png", "2.png"].map(|name| write_png(&dir, name, 8, 5, [9; 4]));
    let mut win = open_loaded(paths.iter().map(|p| (p.clone(), PNG)).collect());
    assert!(win.file_identity(&paths[0]).is_some());
    win.order.retain(|&index| index != 0);
    assert_eq!(win.file_identity(&paths[0]), None);
    assert!(win.file_identity(&paths[1]).is_some());
}
