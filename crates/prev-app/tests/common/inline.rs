#[cfg(test)]
#[test]
fn temporary_document_paths_match_the_open_worker_under_a_link() {
    let parent = test_folder();
    let (link, real) = (parent.path().join("linked"), parent.path().join("real"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let dir = test_folder_in(&link);
    let file = dir.path().join("example.md");
    std::fs::write(&file, "Feedback").unwrap();
    assert_eq!(file, std::fs::canonicalize(&file).unwrap());
    assert!(file.starts_with(real) && !file.starts_with(link));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::appearance::{color_to_hex, hex_to_color};
    include!("bare.rs");

    fn doc_stub(path: impl Into<PathBuf>, kind: Option<FileKind>) -> Document {
        Document {
            path: path.into(),
            kind: Ok(kind),
            pdf: None,
            images: None,
            markdown: None,
        }
    }

    #[test]
    fn document_ids_window_kinds_and_smallest_sizes() {
        let mut app = Prev::with_settings(Settings::default(), None, None);
        let (a, _) = app.open_window_with_doc(Content::Document(doc_stub("first.pdf", None)));
        let (b, _) = app.open_window_with_doc(Content::Document(doc_stub("second.pdf", None)));
        let (first, _) = app.locate(a).unwrap();
        let (second, _) = app.locate(b).unwrap();
        let bg = app.windows.remove(&second).unwrap().tabs.pop().unwrap();
        app.windows.get_mut(&first).unwrap().tabs.push(bg);
        assert_eq!(
            (app.all_docs(), app.active(first), app.locate(b)),
            (vec![a, b], Some(a), Some((first, 1)))
        );
        assert_eq!(app.tab_showing(Path::new("second.pdf")), Some(b));

        let _ = app.update(Message::WindowClosed(first));
        let (c, _) = app.open_window_with_doc(Content::Document(doc_stub("first.pdf", None)));
        assert!(c != a && c != b && app.all_docs() == [c] && app.locate(a).is_none());
        assert_eq!(app.tab_showing(Path::new("first.pdf")), Some(c));
        app.tab_mut(c).unwrap().notice = Some("new tab".into());
        let _ = app.update(Message::DismissNotice(a));
        assert_eq!(app.tab(c).unwrap().notice.as_deref(), Some("new tab"));

        let dir = crate::app::test_folder();
        let path = dir.path().join("fixture");
        let kind_of = |d| Kind::of(&Content::Document(d));
        assert_eq!(Kind::of(&Content::Start(Default::default())), Kind::Single);
        assert_eq!(kind_of(doc_stub(&path, None)), Kind::Single);
        let (pdf, _) = PdfWindow::open(path.clone());
        assert_eq!(
            kind_of(Document {
                pdf: Some(Box::new(pdf)),
                ..doc_stub(&path, None)
            }),
            Kind::Reading
        );
        let (markup, _) = PdfWindow::open_image_markup(path.clone(), None);
        assert_eq!(
            kind_of(Document {
                pdf: Some(Box::new(markup)),
                ..doc_stub(&path, None)
            }),
            Kind::Single
        );
        let (md, _) = MarkdownWindow::open(path.clone());
        assert_eq!(
            kind_of(Document {
                markdown: Some(Box::new(md)),
                ..doc_stub(&path, None)
            }),
            Kind::Viewer
        );
        let (images, _) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
        assert_eq!(
            kind_of(Document {
                images: Some(Box::new(images)),
                ..doc_stub(&path, None)
            }),
            Kind::Viewer
        );

        let (size, min) = window_sizes(
            &Content::Document(doc_stub("paper.pdf", Some(FileKind::Pdf))),
            3,
        );
        let min = min.expect("a smallest size");
        assert!(
            min.width >= 400.0 && min.width <= size.width && min.height <= size.height,
            "{min:?}"
        );
        let start = Content::Start(Default::default());
        assert_eq!(
            window_sizes(&start, 0),
            (start::WINDOW_SIZE, Some(start::min_size(0)))
        );
        assert_eq!(window_sizes(&start, 4).1, Some(start::min_size(4)));
    }

    #[test]
    fn share_uses_the_document_or_selected_image_and_skips_settings() {
        let document = |path: &Path, kind, images| {
            Content::Document(Document {
                images,
                ..doc_stub(path, kind)
            })
        };
        assert!(
            Content::Start(Default::default())
                .share_path(false)
                .is_none()
        );
        assert!(
            document(Path::new("unknown"), None, None)
                .share_path(false)
                .is_none()
        );
        for (kind, name) in [
            (FileKind::Pdf, "paper.pdf"),
            (FileKind::Markdown, "notes.md"),
        ] {
            let content = document(Path::new(name), Some(kind), None);
            assert!(content.share_path(false).is_none());
            assert!(content.share_path(true).is_none());
        }
        let (first, second) = (Path::new("first.svg"), Path::new("second.svg"));
        let (mut images, _) = ImageWindow::open(vec![
            (first.into(), Source::Svg),
            (second.into(), Source::Svg),
        ]);
        let _ = images.update(image_window::Message::Select(1));
        let content = document(first, None, Some(Box::new(images)));
        assert_eq!(content.share_path(false), Some(second));
        assert!(content.share_path(true).is_none());
    }

    fn start_window(prev: &mut Prev) -> window::Id {
        let id = window::Id::unique();
        let tab = prev.new_tab(Content::Start(start::Start {
            viewport: 704.0,
            ..Default::default()
        }));
        prev.windows
            .insert(id, Window::new(tab, Size::new(640.0, 900.0)));
        id
    }

    fn recent_samples(dir: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
        let dir = std::fs::canonicalize(dir).unwrap();
        ["a.pdf", "b.png"]
            .into_iter()
            .map(|name| {
                let path = dir.join(name);
                std::fs::write(&path, b"not read").unwrap();
                let meta = std::fs::metadata(&path).unwrap();
                (path, meta)
            })
            .collect()
    }

    fn populate_recent_files(prev: &mut Prev, dir: &Path) {
        for (path, meta) in recent_samples(dir) {
            prev.recent_files.push(start::RecentFile {
                preview: start::preview::Key::of(&path, &meta),
                ..start::RecentFile::at(path)
            });
        }
    }

    fn looks() -> usize {
        start::preview::LOOKS.with(|l| l.get())
    }

    #[test]
    fn recent_file_reads_coalesce_async_and_drop_stale_results() {
        use iced::futures::{StreamExt, executor::block_on};
        let dir = crate::app::test_folder();
        let mut prev = bare(false);
        prev.recent_reads = 2;
        let _ = prev.update(Message::RecentFilesRead(
            1,
            Some(start::RecentFile::list(recent_samples(dir.path()))),
        ));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(2, None));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some(start::RecentFile::list(recent_samples(dir.path()))),
        ));
        assert_eq!(prev.recent_files.len(), 2);
        let _ = prev.update(Message::External(External::RecentsCleared));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some(start::RecentFile::list(recent_samples(dir.path()))),
        ));
        assert!(prev.recent_files.is_empty());

        let mut prev = bare(false);
        prev.recent_slow = true;
        let reads = prev.recent_reads;
        let _ = prev.refresh_recent_files();
        assert_eq!((prev.recent_reads, prev.recent_again), (reads, true));
        let _ = prev.update(Message::RecentFilesRead(
            reads,
            Some(start::RecentFile::list(recent_samples(dir.path()))),
        ));
        assert_eq!((prev.recent_files.len(), prev.recent_again), (2, false));
        assert!(prev.recent_reads > reads);

        let mut prev = bare(false);
        let task = prev.refresh_recent_files();
        let read = prev.recent_reads;
        assert!(prev.recent_slow);
        let mut stream = iced_runtime::task::into_stream(task).expect("a message");
        let message = loop {
            match block_on(stream.next()) {
                Some(iced_runtime::Action::Output(msg)) => break msg,
                Some(_) => {}
                None => panic!("no answer"),
            }
        };
        assert!(matches!(message, Message::RecentFilesRead(r, Some(_)) if r == read));
        let _ = prev.update(message);
        assert!(!prev.recent_slow);
    }

    #[test]
    fn recent_previews_toggle_persistence_throttling_and_window_scoping() {
        let dir = crate::app::test_folder();

        // Previews off never touch preview module
        let mut prev = bare(false);
        let id = start_window(&mut prev);
        let before = looks();
        let _ = prev.set_recent_files(recent_samples(dir.path()));
        assert!(prev.recent_files.iter().all(|f| f.preview.is_none()) && !prev.rechecks_wanted());
        for msg in [
            Message::StartRecheck,
            Message::StartQuery(id, "a".into()),
            Message::StartView(id, prev_store::settings::StartView::List),
            Message::StartQuery(id, String::new()),
            Message::StartView(id, prev_store::settings::StartView::Grid),
            Message::StartRechecked(0, vec![], vec![]),
        ] {
            let _ = prev.update(msg);
        }
        assert_eq!(looks(), before);
        assert!(prev.previews.is_empty() && prev.recent_files.iter().all(|f| f.preview.is_none()));

        // Previews on reach module, turning off cancels and stops checks
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        populate_recent_files(&mut prev, dir.path());
        assert!(prev.recent_files.iter().all(|f| f.preview.is_some()) && prev.rechecks_wanted());
        for msg in [Message::Nothing, Message::StartRecheck] {
            let before = looks();
            let _ = prev.update(msg);
            assert_eq!(looks(), before + 1);
        }
        prev.settings_path = Some(dir.path().join("prev.toml"));
        let _ = prev.update(Message::RecentPreviewsToggled(false));
        assert!(!prev.settings.show_recent_previews && !prev.rechecks_wanted());
        assert!(prev.recent_files.iter().all(|f| f.preview.is_none()));
        assert!(
            prev.previews
                .running()
                .iter()
                .all(|(_, cancelled)| *cancelled)
        );
        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before);

        // One recheck at a time; stale results discarded across list/search/window changes
        let dir2 = crate::app::test_folder();
        let mut prev = bare(true);
        let id = start_window(&mut prev);
        populate_recent_files(&mut prev, dir2.path());
        let _ = prev.update(Message::Nothing);
        let pdf = prev.recent_files[0].path.clone();
        let old = prev.recent_files[0].preview.clone().unwrap();
        let before = looks();
        for _ in 0..3 {
            let _ = prev.update(Message::StartRecheck);
        }
        assert_eq!(looks(), before + 1);
        let (gen1, wins1) = (prev.start_generation, prev.start_windows());
        std::fs::write(&pdf, b"changed, and longer than before").unwrap();
        let _ = prev.set_recent_files(recent_samples(dir2.path()));
        let new = prev.recent_files[0].preview.clone().unwrap();
        assert_ne!(new, old);
        let _ = prev.update(Message::StartRechecked(
            gen1,
            wins1,
            vec![(pdf.clone(), Some(old.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before + 1);
        let (gen2, wins2) = (prev.start_generation, prev.start_windows());
        let _ = prev.update(Message::StartView(
            id,
            prev_store::settings::StartView::List,
        ));
        let _ = prev.update(Message::StartQuery(id, "a".into()));
        let _ = prev.update(Message::StartRechecked(
            gen2,
            wins2,
            vec![(pdf.clone(), Some(old.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        let _ = prev.update(Message::StartRecheck);
        let other = start_window(&mut prev);
        let _ = prev.update(Message::Nothing);
        let (gen3, wins3) = (prev.start_generation, prev.start_windows());
        prev.windows.remove(&other);
        let _ = prev.update(Message::StartRechecked(
            gen3,
            wins3,
            vec![(pdf.clone(), Some(old))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        let (gen4, wins4) = (prev.start_generation, prev.start_windows());
        let _ = prev.update(Message::StartRechecked(gen4, wins4, vec![(pdf, None)]));
        assert_eq!(prev.recent_files[0].preview, None);

        // Closing a start window cancels only previews wanted exclusively by it
        let dir3 = crate::app::test_folder();
        let mut prev = bare(true);
        let short = start_window(&mut prev);
        prev.settings.start_view = prev_store::settings::StartView::List;
        prev.start_mut(short).unwrap().viewport = 60.0;
        populate_recent_files(&mut prev, dir3.path());
        let pdf_key = prev.recent_files[0].preview.clone().unwrap();
        let searching = start_window(&mut prev);
        let _ = prev.update(Message::StartView(
            searching,
            prev_store::settings::StartView::List,
        ));
        let _ = prev.update(Message::StartQuery(searching, "b.png".into()));
        assert_eq!(prev.previews.running(), [(pdf_key.clone(), false)]);
        prev.windows.remove(&short);
        let _ = prev.update(Message::Nothing);
        assert_eq!(prev.previews.running(), [(pdf_key, true)]);

        // Previews default on and explicit off survives relaunch
        let dir4 = crate::app::test_folder();
        let settings_path = dir4.path().join("prev.toml");
        let switch = dir4.path().join("recent-previews");
        let launch = || {
            let loaded = Settings::load_or_create(&settings_path, None).unwrap();
            Prev::with_settings(loaded, Some(settings_path.clone()), None)
        };
        let mut prev = launch();
        assert!(prev.previews_on());
        let _ = prev.update(Message::RecentPreviewsToggled(false));
        prev.drain_preferences();
        assert!(!prev.previews_on() && !switch.exists());
        assert!(
            !Settings::load_from(&settings_path)
                .unwrap()
                .show_recent_previews
        );
        let mut prev = launch();
        assert!(!prev.previews_on());
        let _ = start_window(&mut prev);
        let before = looks();
        let _ = prev.set_recent_files(recent_samples(dir4.path()));
        assert_eq!(looks(), before);
        assert!(prev.previews.is_empty());
        let _ = prev.update(Message::RecentPreviewsToggled(true));
        prev.drain_preferences();
        assert!(
            prev.previews_on()
                && prev.recheck_running.is_some()
                && launch().previews_on()
                && !switch.exists()
        );
    }

    #[test]
    fn old_settings_files_with_a_previews_key_load_as_before() {
        const SEED: &str = r##"appearance = "dark"
language = "fr"
input-language = "he"
system-accent = false
accent-color = "#bb5533"
auto-hide-toolbar = true
corner-radius = 9.0
overlay-transparency = 44.0
animations = true
outside-control = false
allowed-agents = ["local"]
signatures = "/custom/signatures"
versions = "/custom/version-history"
bookmarks = "/custom/bookmarks.toml"
assistant-model = "local-model"

[keys]
export = "Ctrl+K"

[ask-before]
reading = false
viewing = true
marking-up = false
editing = false
signing = true
redacting = true
exporting = false
printing = true
"##;
        let expected = {
            let dir = crate::app::test_folder();
            let path = dir.path().join("prev.toml");
            std::fs::write(&path, SEED).unwrap();
            Settings::load_or_create(&path, None).unwrap()
        };
        assert!(
            !expected.outside_control && expected.versions == Path::new("/custom/version-history")
        );
        for value in [
            "true",
            "false",
            "\"on\"",
            "1",
            "0.5",
            "[true]",
            "{ on = true }",
            "{ \"$__toml_private_datetime\" = 1 }",
            "{ \"$__toml_private_datetime\" = \"1979-05-27T07:32:00Z\" }",
            "1979-05-27T07:32:00Z",
        ] {
            let text = format!("recent-previews = {value}\n{SEED}");
            for legacy in [false, true] {
                let dir = crate::app::test_folder();
                let (modern, old) = (
                    dir.path().join("prev.toml"),
                    dir.path().join("settings.toml"),
                );
                std::fs::write(if legacy { &old } else { &modern }, &text).unwrap();
                let loaded = Settings::load_or_create(&modern, Some(&old));
                if !legacy && value == "{ \"$__toml_private_datetime\" = 1 }" {
                    assert!(loaded.is_err(), "{value}");
                } else {
                    assert_eq!(
                        loaded.as_ref().ok(),
                        Some(&expected),
                        "{value} legacy={legacy}"
                    );
                }
                if legacy {
                    assert_eq!(std::fs::read_to_string(&old).unwrap(), text);
                }
                assert!(!dir.path().join("recent-previews").exists());
            }
        }
        let dir = crate::app::test_folder();
        let path = dir.path().join("prev.toml");
        std::fs::write(&path, format!("{SEED}\n[recent-previews]\non = true\n")).unwrap();
        assert_eq!(Settings::load_or_create(&path, None).ok(), Some(expected));
    }

    #[test]
    fn a_file_open_in_a_window_keeps_its_tile_after_it_is_replaced() {
        let dir = crate::app::test_folder();
        let dir = std::fs::canonicalize(dir.path()).unwrap();
        let path = dir.join("student.png");
        std::fs::write(&path, b"first submission").unwrap();
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        let open = window::Id::unique();
        let tab = prev.new_tab(Content::Document(doc_stub(&path, None)));
        prev.windows
            .insert(open, Window::new(tab, Size::new(900.0, 700.0)));
        let before = looks();
        let _ = prev.set_recent_files(vec![(path.clone(), std::fs::metadata(&path).unwrap())]);
        assert!(prev.recent_files[0].preview.is_some());
        assert_eq!(looks(), before, "a preview was started for an open file");
        assert!(prev.previews.is_empty());

        let incoming = dir.join("incoming.png");
        std::fs::write(&incoming, b"another student's work").unwrap();
        std::fs::rename(&incoming, &path).unwrap();
        let replaced = start::preview::Key::now(&path).unwrap();
        assert_ne!(prev.recent_files[0].preview.as_ref(), Some(&replaced));
        let before = looks();
        let _ = prev.update(Message::StartRechecked(
            prev.start_generation,
            prev.start_windows(),
            vec![(path.clone(), Some(replaced.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&replaced));
        assert_eq!(looks(), before, "a preview was started for an open file");
        assert!(prev.previews.is_empty());

        let picture = iced::widget::image::Handle::from_rgba(1, 1, vec![244, 0, 0, 255]);
        prev.previews.insert(
            replaced,
            Some(start::preview::Picture {
                handle: picture,
                pages: 0,
            }),
        );
        assert!(prev.pictures().of(&prev.recent_files[0]).is_none());

        let windows = prev.windows.len();
        let before = looks();
        let _ = prev.update(Message::External(External::OpenPaths(vec![path.clone()])));
        assert_eq!((prev.windows.len(), looks()), (windows, before));

        prev.windows.remove(&open);
        let _ = prev.update(Message::Nothing);
        assert!(prev.pictures().of(&prev.recent_files[0]).is_some());
    }

    /// Start asks which files are open for every row it draws, up to 50 of
    /// them 120 times a second. It must know without asking the disk again.
    #[test]
    fn start_knows_an_open_file_by_its_other_name_without_asking_the_disk() {
        let dir = crate::app::test_folder();
        let root = dir.path().canonicalize().unwrap();
        let (real, alias) = (root.join("Graded"), root.join("Shortcut"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let (open, listed) = (real.join("essay.md"), alias.join("essay.md"));
        std::fs::write(&open, "# Essay").unwrap();
        let mut driver = save_tests::Driver::new();
        let _ = start_window(&mut driver.prev);
        let listing = driver
            .prev
            .set_recent_files(vec![(listed.clone(), listed.metadata().unwrap())]);
        driver.add(listing);
        let pictured = |d: &save_tests::Driver| {
            let row = &d.prev.recent_files.iter().find(|f| f.path == listed);
            d.prev.pictures().of(row.unwrap()).is_some()
        };
        assert!(driver.run_until(std::time::Duration::from_secs(5), pictured));
        let (window, _) = driver.open_markdown(&open, std::time::Duration::from_secs(5));
        assert!(!pictured(&driver), "an open file keeps its tile");
        // Now the disk can no longer tell that the two names are one file.
        std::fs::remove_file(&alias).unwrap();
        assert!(!pictured(&driver), "a redraw asked the disk");
        driver.prev.windows.remove(&window);
        driver.send(Message::Nothing);
        assert!(pictured(&driver));
    }

    #[test]
    fn settings_switch_clears_and_reloads_the_visible_start_picture() {
        let dir = crate::app::test_folder();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "# Lab notes").unwrap();
        let mut driver = save_tests::Driver::new();
        driver.prev.settings_path = Some(dir.path().join("prev.toml"));
        start_window(&mut driver.prev);
        driver.send(Message::RecentPreviewsToggled(false));
        let task = driver
            .prev
            .set_recent_files(vec![(path.clone(), path.metadata().unwrap())]);
        driver.add(task);
        for _ in 0..2 {
            assert!(
                driver.prev.previews.is_empty() && driver.prev.recent_files[0].preview.is_none()
            );
            driver.send(Message::RecentPreviewsToggled(true));
            assert!(driver.run_until(std::time::Duration::from_secs(5), |d| {
                d.prev.pictures().of(&d.prev.recent_files[0]).is_some()
            }));
            driver.send(Message::RecentPreviewsToggled(false));
        }
        assert!(driver.prev.previews.is_empty() && !dir.path().join("recent-previews").exists());
    }

    #[test]
    fn pictured_start_click_opens_the_intended_document_and_refuses_a_replacement() {
        for replace in [false, true] {
            let dir = crate::app::test_folder();
            let path = dir.path().canonicalize().unwrap().join("student.md");
            std::fs::write(&path, "# Student A").unwrap();
            let mut prev = bare(true);
            let id = start_window(&mut prev);
            let key = start::preview::Key::now(&path).unwrap();
            prev.recent_files.push(start::RecentFile {
                preview: Some(key.clone()),
                ..start::RecentFile::at(path.clone())
            });
            let picture = start::preview::thumbnail(&path).unwrap();
            prev.previews.insert(key, Some(picture));
            assert!(prev.pictures().of(&prev.recent_files[0]).is_some());
            if replace {
                let other = dir.path().join("other.md");
                std::fs::write(&other, "# Student B").unwrap();
                std::fs::rename(other, &path).unwrap();
            }
            let task = prev.update(Message::StartOpen(id, path.clone()));
            let _ = tab_open::finish_probes(&mut prev, task);
            assert_eq!(prev.tab_showing(&path).is_some(), !replace);
            if replace {
                assert!(prev.windows[&id].active_tab().notice.is_some());
                assert!(prev.pictures().of(&prev.recent_files[0]).is_none());
            }
        }
    }

    #[test]
    fn a_press_never_opens_the_file_that_moved_under_the_pointer() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let dir = crate::app::test_folder();
        let root = dir.path().canonicalize().unwrap();
        let files: Vec<_> = ["A.pdf", "B.pdf", "C.pdf", "D.pdf"]
            .into_iter()
            .map(|name| {
                let path = root.join(name);
                std::fs::write(&path, b"temporary fixture").unwrap();
                let meta = std::fs::metadata(&path).unwrap();
                (path, meta)
            })
            .collect();
        let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
        let release = iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left);
        for (all, pictured) in [(true, false), (true, true), (false, false), (false, true)] {
            let case = format!("all={all}, pictured={pictured}");
            let mut app = bare(pictured);
            let id = start_window(&mut app);
            app.settings.start_view = if all {
                prev_store::settings::StartView::List
            } else {
                prev_store::settings::StartView::Grid
            };
            app.recent_reads = 2;
            let _ = app.set_recent_files(files.clone());
            let set_pics = |app: &mut Prev, shade: u8| {
                let keys: Vec<_> = app
                    .recent_files
                    .iter()
                    .map(|f| f.preview.clone().unwrap())
                    .collect();
                for k in keys {
                    app.previews.insert(
                        k,
                        Some(start::preview::Picture {
                            handle: iced::widget::image::Handle::from_rgba(
                                1,
                                1,
                                vec![shade, 11, 19, 255],
                            ),
                            pages: 0,
                        }),
                    );
                }
                assert!(
                    app.recent_files
                        .iter()
                        .all(|f| app.pictures().of(f).is_some())
                );
            };
            if pictured {
                set_pics(&mut app, 7);
            }
            let mut frame = |app: &Prev, cache: &mut Cache, events: &[iced::mouse::Event], y| {
                let Content::Start(start) = &app.windows[&id].active_tab().content else {
                    panic!("no start window")
                };
                let mut ui = UserInterface::build(
                    app.start_view(id, start),
                    Size::new(640., 800.),
                    std::mem::take(cache),
                    &mut renderer,
                );
                let cursor = iced::mouse::Cursor::Available(iced::Point::new(
                    if all { 320. } else { 450. },
                    y,
                ));
                ui.draw(&mut renderer, &Theme::Light, &Default::default(), cursor);
                let mut out = Vec::new();
                let evs: Vec<_> = events.iter().cloned().map(iced::Event::Mouse).collect();
                let _ = ui.update(
                    &evs,
                    cursor,
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut out,
                );
                *cache = ui.into_cache();
                out.into_iter()
                    .filter_map(|m| match m {
                        Message::StartOpen(origin, path) if origin == id => Some(path),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let (b, c) = (files[1].0.clone(), files[2].0.clone());
            let mut cache = Cache::default();
            let ys: Vec<f32> = (0..800)
                .step_by(8)
                .map(|y| y as f32)
                .filter(|&y| frame(&app, &mut cache, &[press, release], y) == [b.clone()])
                .collect();
            assert!(!ys.is_empty(), "{case}: no row opens B");
            let y = ys[ys.len() / 2];

            assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
            assert_eq!(
                frame(&app, &mut cache, &[release], y),
                std::slice::from_ref(&b),
                "{case}"
            );
            assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
            let changed = if all {
                files[1..].to_vec()
            } else {
                vec![
                    files[0].clone(),
                    files[2].clone(),
                    files[1].clone(),
                    files[3].clone(),
                ]
            };
            let changed = Some(start::RecentFile::list(changed));
            let _ = app.update(Message::RecentFilesRead(2, changed));
            assert!(
                frame(&app, &mut cache, &[release], y).is_empty(),
                "{case}: stale release opened file"
            );
            assert!(frame(&app, &mut cache, &[release], y).is_empty(), "{case}");
            assert_eq!(
                frame(&app, &mut cache, &[press, release], y),
                std::slice::from_ref(&c),
                "{case}"
            );
            if pictured {
                assert!(frame(&app, &mut cache, &[press], y).is_empty(), "{case}");
                set_pics(&mut app, 9);
                assert!(
                    frame(&app, &mut cache, &[release], y).is_empty(),
                    "{case}: stale picture release"
                );
                assert_eq!(frame(&app, &mut cache, &[press, release], y), [c], "{case}");
            }
        }
    }

    #[test]
    fn drop_anywhere_opens_a_second_pdf_tab_or_skips_the_document_under_settings() {
        use iced::futures::{StreamExt, executor::block_on};
        let dir = crate::app::test_folder();
        let (first, second) = (
            dir.path().join("Original.pdf"),
            dir.path().join("Dropped.pdf"),
        );
        let bitmap = prev_pdf::engine::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let bytes =
            prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(200.0, 300.0))
                .unwrap();
        std::fs::write(&first, &bytes).unwrap();
        std::fs::write(&second, &bytes).unwrap();
        for settings_open in [false, true] {
            let mut prev = bare(false);
            let (mut pdf, opening) = PdfWindow::open(first.clone());
            let mut opening = iced_runtime::task::into_stream(opening).unwrap();
            let Some(iced_runtime::Action::Output(loaded)) = block_on(opening.next()) else {
                panic!("PDF did not load")
            };
            let _ = pdf.update(loaded);
            assert!(pdf.viewer().is_some());
            let tab = prev.new_tab(Content::Document(Document {
                pdf: Some(Box::new(pdf)),
                ..doc_stub(&first, Some(FileKind::Pdf))
            }));
            let old = tab.id;
            let id = window::Id::unique();
            let mut window = Window::new(tab, Size::new(780.0, 660.0));
            window.surface = Some(60);
            window.settings_open = settings_open;
            prev.windows.insert(id, window);
            let probe = if settings_open {
                prev.control = true;
                let _ = prev.update(Message::External(External::Drag(DragEvent::Entered {
                    surface: 60,
                    x: 410.0,
                    y: 300.0,
                    accepted: true,
                })));
                prev.update(Message::External(External::Drag(DragEvent::Dropped {
                    surface: 60,
                    x: 410.0,
                    y: 300.0,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: format!("file://{}\r\n", second.to_string_lossy()).into_bytes(),
                    action: prev::drag::Action::Copy,
                })))
            } else {
                prev.update(Message::DropDecodedTargeted(
                    old,
                    410.0,
                    300.0,
                    prev::drag::Action::Copy,
                    prev::drag::Dropped::Files(vec![second.clone()]),
                    false,
                    prev::pdf::window::DropTarget::Default,
                ))
            };
            let _ = tab_open::finish_probes(&mut prev, probe);
            let target = std::fs::canonicalize(&second).unwrap();
            assert_eq!(prev.pdf_mut(old).unwrap().viewer().unwrap().page_count(), 1);
            assert_eq!(std::fs::read(&first).unwrap(), bytes);
            if settings_open {
                assert!(prev.tab_showing(&target).is_none());
                assert_eq!((prev.windows.len(), prev.windows[&id].tabs.len()), (1, 1));
                assert!(prev.windows[&id].settings_open);
            } else {
                let dropped = prev.tab_showing(&target).expect("dropped PDF opened");
                assert_eq!(prev.locate(dropped).unwrap().0, id);
                assert_eq!(prev.windows[&id].tabs.len(), 2);
                assert!(prev.pdf_mut(dropped).unwrap().tab_strip_visible());
            }
        }
    }

    #[test]
    fn theme_choice_priority_and_hex_conversion() {
        let blue = Color::from_rgb8(0x00, 0x78, 0xd4);
        let red = Color::from_rgb8(0xe5, 0x39, 0x35);
        for (appearance, colors, accent_color, sys_accent, sys_dark, expected) in [
            (
                Appearance::System,
                Some(settings::ColorChoice::System),
                None,
                None,
                true,
                (ui::scheme::DEFAULT_SEED, true),
            ),
            (
                Appearance::Light,
                Some(settings::ColorChoice::System),
                None,
                None,
                true,
                (ui::scheme::DEFAULT_SEED, false),
            ),
            (
                Appearance::System,
                Some(settings::ColorChoice::System),
                None,
                Some(blue),
                false,
                (blue, false),
            ),
            (
                Appearance::System,
                None,
                None,
                Some(blue),
                false,
                (ui::scheme::COVE_SEED, false),
            ),
            (
                Appearance::System,
                Some(settings::ColorChoice::Custom),
                Some("#E53935"),
                Some(blue),
                false,
                (red, false),
            ),
            (
                Appearance::System,
                Some(settings::ColorChoice::System),
                Some("#E53935"),
                None,
                false,
                (red, false),
            ),
            (
                Appearance::System,
                Some(settings::ColorChoice::System),
                Some("#E53935"),
                Some(blue),
                false,
                (blue, false),
            ),
        ] {
            let s = Settings {
                appearance,
                colors,
                accent_color: accent_color.map(str::to_owned),
                ..Settings::default()
            };
            assert_eq!(theme_choice(&s, sys_accent, sys_dark), expected);
        }
        assert_eq!(hex_to_color("#e53935"), Some(red));
        assert_eq!(color_to_hex(red), "#E53935");
        assert_eq!(hex_to_color("nope"), None);
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn storage_paths_must_exist_and_be_writable() {
        let dir = crate::app::test_folder();
        let folder = dir.path().join("signatures");
        assert!(check_storage(Storage::Signatures, &folder).is_err());
        std::fs::create_dir(&folder).unwrap();
        assert!(check_storage(Storage::Signatures, &folder).is_ok());
        assert!(check_storage(Storage::Signatures, Path::new("relative")).is_err());
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"").unwrap();
        assert!(check_storage(Storage::Versions, &file).is_err());
        assert!(check_storage(Storage::Bookmarks, &folder.join("bookmarks.toml")).is_ok());
        assert!(check_storage(Storage::Bookmarks, &folder).is_err());
        assert!(
            check_storage(
                Storage::Bookmarks,
                &dir.path().join("missing/bookmarks.toml")
            )
            .is_err()
        );
        assert!(check_storage(Storage::Signatures, Path::new("/proc/prev-test")).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
