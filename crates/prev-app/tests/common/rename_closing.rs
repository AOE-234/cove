use super::*;

/// The window hears of a rename when the kept versions have gone along: it
/// does not wait for them itself, and Revert To never sees a gap.
#[test]
fn a_rename_is_told_after_the_versions_went_along() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;
    let store = prev_store::versions::VersionStore::default_location().unwrap();
    // only: a PDF still moves its versions in the window itself, and a drawing goes the way of a photo.
    for name in ["Notes.md", "Scan.png"] {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let (old, new) = (folder.join(name), folder.join(format!("Read {name}")));
        let typed = format!("Read {name}");
        let mut d = Driver::new();
        let (doc, rename) = if name.ends_with("md") {
            std::fs::write(&old, "# Notes").unwrap();
            let (_, doc) = d.open_markdown(&old, AMPLE);
            d.send_markdown(doc, M::Name(true));
            d.send_markdown(doc, M::RenameInput(typed));
            (doc, Message::Markdown(doc, M::Rename))
        } else {
            ::image::RgbImage::new(20, 20).save(&old).unwrap();
            let w = d.open(&old);
            let doc = d.prev.doc(w);
            d.send_image(doc, I::Named(true));
            d.send_image(doc, I::ImageNamed(typed));
            (doc, Message::Image(doc, I::ImageRename))
        };
        store.keep(&old).unwrap();
        let task = d.prev.update(rename);
        let mut replies = iced_runtime::task::into_stream(task).unwrap();
        let told = loop {
            let action = block_on(replies.next()).expect("the rename is answered");
            if let iced_runtime::Action::Output(
                reply @ (Message::Markdown(_, M::Renamed(..))
                | Message::Image(_, I::ImageRenamed(..))),
            ) = action
            {
                break reply;
            }
        };
        assert_eq!(store.list(&new).len(), 1, "{name}");
        assert!(store.list(&old).is_empty(), "{name}");
        d.send(told);
        assert_eq!(d.prev.tab_showing(&new), Some(doc), "{name}");
    }
}

#[test]
fn close_while_renaming_reopens_each_reader_at_its_new_name() {
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;
    for ext in prev_test_kit::EVERY_READER
        .into_iter()
        .filter(|ext| *ext != "pdf")
    {
        let name = format!("essay.{ext}");
        let dir = crate::app::test_folder();
        let old = dir.path().join(&name);
        let reviewed = format!("Reviewed {name}");
        let new = dir.path().join(&reviewed);
        match ext {
            "md" => std::fs::write(&old, "Grade A").unwrap(),
            "svg" => std::fs::write(&old, prev_test_kit::save::DRAWING).unwrap(),
            _ => ::image::RgbaImage::new(32, 24).save(&old).unwrap(),
        }
        let before = std::fs::read(&old).unwrap();
        let mut d = Driver::new();
        let open = |d: &mut Driver, path: &Path| {
            if ext == "md" {
                d.open_markdown(path, AMPLE).0
            } else {
                d.open(path)
            }
        };
        let w = open(&mut d, &old);
        let doc = d.prev.doc(w);
        if ext == "md" {
            for m in [M::Name(true), M::RenameInput(reviewed), M::Rename] {
                d.send_markdown(doc, m);
            }
        } else {
            for m in [I::Named(true), I::ImageNamed(reviewed), I::ImageRename] {
                d.send_image(doc, m);
            }
        }
        assert_eq!(d.prev.tab_showing(&old), Some(doc));
        assert_eq!(
            d.prev.save_state(doc),
            prev::saving::SaveState::Saving,
            "{name}"
        );
        d.close_and_wait(w, AMPLE);
        assert!(!old.exists());
        assert_eq!(std::fs::read(&new).unwrap(), before);
        let w = open(&mut d, &new);
        assert_eq!(d.prev.tab_showing(&new), Some(d.prev.doc(w)));
    }
}

#[test]
fn a_renamed_file_keeps_its_reading_place_in_every_format() {
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;
    use prev_store::places::{Layout, Place, Places};
    // only: a drawing goes the way of a photo.
    for name in ["Essay.pdf", "Notes.md", "Scan.png"] {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let (old, new) = (folder.join(name), folder.join(format!("Read {name}")));
        let mut d = Driver::new();
        let store = folder.join("places.toml");
        d.prev.places = Places::new(Some(store.clone()));
        let place = Place {
            page: 0,
            x: 0.,
            y: 40.,
            zoom: 1.5,
            fit: None,
            layout: Layout::Continuous,
            sidebar: None,
            filmstrip: false,
            sidebar_only: false,
        };
        d.prev.places.remember(&old, place).unwrap();
        let typed = format!("Read {name}");
        if name.ends_with("md") {
            std::fs::write(&old, "# Notes").unwrap();
            let (_, doc) = d.open_markdown(&old, AMPLE);
            for m in [M::Name(true), M::RenameInput(typed), M::Rename] {
                d.send_markdown(doc, m);
            }
        } else if name.ends_with("png") {
            ::image::RgbImage::new(20, 20).save(&old).unwrap();
            let w = d.open(&old);
            for m in [I::Named(true), I::ImageNamed(typed), I::ImageRename] {
                d.send_image(d.prev.doc(w), m);
            }
        } else {
            std::fs::write(&old, prev_test_kit::save::form_pdf()).unwrap();
            let w = d.open(&old);
            prev_test_kit::save::submit_rename(&mut d, w, &typed);
        }
        // The new name counts as shown while the move is still on its way.
        assert!(d.run_until(AMPLE, |d| d.prev.tab_showing(&old).is_none()));
        assert!(d.prev.tab_showing(&new).is_some());
        d.prev.places.drain().unwrap();
        let kept = Places::new(Some(store)).get(&new);
        let kept = kept.unwrap_or_else(|| panic!("{name} lost its place"));
        assert_eq!((kept.y, kept.zoom), (place.y, place.zoom), "{name}");
    }
}
