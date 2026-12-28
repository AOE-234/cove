use super::*;

#[test]
fn rotate_keeps_the_current_match_for_photos_and_drawings() {
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let png = write_png(&dir, "scan.png", 300, 150, [255; 4]);
    let svg = dir.path().join("drawing.svg");
    std::fs::write(&svg,r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150"><text x="20" y="30">grade grade</text></svg>"#).unwrap();
    for (path, source) in [(png, PNG), (svg, Source::Svg)] {
        let mut win = open_loaded(vec![(path, source)]);
        win.view = (0., 0., 600., 600.);
        let line = |y| {
            let bounds = prev_pdf::geometry::Rect::new(0.1, y, 0.9, y + 0.05);
            TextLine {
                bounds,
                chars: "grade"
                    .chars()
                    .map(|character| TextChar {
                        character,
                        quad: bounds.into(),
                    })
                    .collect(),
            }
        };
        let words = Arc::new(TextLayout {
            lines: vec![line(0.1), line(0.8)],
        });
        let _ = win.update(Message::FocusSearch);
        let _ = win.update(Message::SearchChanged("grade".into()));
        let _ = win.update(Message::Recognized(
            0,
            win.items[0].load,
            0,
            Ok(words.clone()),
        ));
        assert_eq!(win.search_status().as_deref(), Some("1 / 2"));
        let _ = win.update(Message::StepMatch { previous: false });
        assert_eq!(win.search_status().as_deref(), Some("2 / 2"));
        let mut tasks = vec![win.update(Message::Edit(Edit::RotateRight))];
        while let Some(task) = tasks.pop() {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    _,
                    answer,
                )) = action
                {
                    let _ = answer.send(Err(iced::advanced::image::Error::Unsupported));
                } else if let iced_runtime::Action::Output(mut msg) = action {
                    if let Message::Recognized(_, _, _, result) = &mut msg {
                        *result = Ok(words.clone());
                    }
                    tasks.push(win.update(msg));
                }
            }
        }
        assert_eq!(win.items[0].size, Some((150, 300)));
        assert!(win.shown().unwrap().shown_generation > 0, "{source:?}");
        assert_eq!(win.search_status().as_deref(), Some("2 / 2"), "{source:?}");
    }
}

#[test]
fn a_covered_photo_cannot_be_trashed() {
    for cover in ["name", "export", "close", "crop"] {
        let dir = tempfile::tempdir().unwrap();
        let path = write_png(&dir, "photo.png", 8, 6, [50, 60, 70, 255]);
        let mut w = open_loaded(vec![(path.clone(), PNG)]);
        assert!(w.item_matches_clean_disk_file(0));
        match cover {
            "name" => {
                let _ = w.update(Message::Named(true));
                assert!(w.chrome.name.is_some());
            }
            "export" => {
                let _ = w.update(Message::Export);
                assert!(w.export_dialog_open());
            }
            "close" => w.close_prompt = true,
            _ => w.cropping = true,
        }
        assert!(w.blocks_shortcut_input(), "{cover}");
        let _ = w.update(Message::TrashCurrent);
        assert_eq!(w.trash_target().as_deref(), Some(path.as_path()), "{cover}");
        assert!(path.exists(), "{cover}");
    }
}
