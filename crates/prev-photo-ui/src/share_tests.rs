use crate::pdf::{viewer::editing::EditMessage, window::Message};

fn test_output<T>(task: iced::Task<T>) -> T {
    use iced::futures::{StreamExt, executor::block_on};
    let mut stream = iced_runtime::task::into_stream(task).expect("expected a task");
    match block_on(stream.next()) {
        Some(iced_runtime::Action::Output(message)) => message,
        _ => panic!("expected a window message"),
    }
}
#[test]
fn share_uses_image_save_acknowledgements() {
    use crate::image::window::{Edit, ImageWindow, Message as ImageMessage, Source};
    let dir = tempfile::tempdir().unwrap();

    let path = dir.path().join("image.png");
    ::image::RgbaImage::new(2, 3).save(&path).unwrap();
    let (mut image, load) =
        ImageWindow::open(vec![(path, Source::Raster(prev_image::ImageFormat::Png))]);
    let _ = image.update(test_output(load));
    assert!(image.share_status().permits(true));
    assert!(!image.share_status().permits(false));
    let _ = image.update(ImageMessage::Edit(Edit::RotateRight));
    assert!(!image.share_status().permits(true));
    let _ = image.update(ImageMessage::Saved(0, 1, Err("write failed".into())));
    assert!(!image.share_status().permits(true));
    let _ = image.update(ImageMessage::Saved(0, 1, Ok(())));
    assert!(image.share_status().permits(true));
}

#[test]
fn share_checks_a_replaced_photo_even_before_the_watcher_runs() {
    use crate::image::window::{ImageWindow, Source};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.png");
    ::image::RgbaImage::new(2, 3).save(&path).unwrap();
    let (mut image, load) = ImageWindow::open(vec![(
        path.clone(),
        Source::Raster(prev_image::ImageFormat::Png),
    )]);
    let _ = image.update(test_output(load));
    assert!(image.share_status().permits(true));
    let other = dir.path().join("another.png");
    ::image::RgbaImage::new(3, 2).save(&other).unwrap();
    std::fs::rename(other, path).unwrap();
    assert!(image.held_share_status().permits(true));
    assert!(!image.share_status().permits(true));
}

/// Every message `task` gives, each task run to its end.
fn all_outputs<T: 'static>(task: iced::Task<T>) -> Vec<T> {
    use iced::futures::{StreamExt, executor::block_on};
    let Some(stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    block_on(stream.collect::<Vec<_>>())
        .into_iter()
        .filter_map(|action| match action {
            iced_runtime::Action::Output(message) => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn share_stays_off_while_an_image_shows_markup() {
    use crate::image::window::{ImageWindow, Message as ImageMessage, Source};
    use crate::pdf::viewer::editing::AgentEdit;
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.png");
    ::image::RgbaImage::from_pixel(100, 150, ::image::Rgba([255; 4]))
        .save(&path)
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let (mut image, load) = ImageWindow::open(vec![(
        path.clone(),
        Source::Raster(prev_image::ImageFormat::Png),
    )]);
    for message in all_outputs(load) {
        let _ = image.update(message);
    }
    for message in all_outputs(image.update(ImageMessage::ToggleMarkup)) {
        for message in all_outputs(image.update(message)) {
            let _ = image.update(message);
        }
    }
    // Open markup with nothing on it holds nothing the file lacks.
    assert!(image.markup_shown());
    assert!(image.share_status().permits(true));
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    note.contents = "Grade B".into();
    let add = Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
        page: 0,
        annotation: note,
    })));
    for message in all_outputs(image.update(ImageMessage::Markup(0, add))) {
        let _ = image.update(message);
    }
    assert!(!image.share_status().permits(true));
    // The image's file is as it was, and closing asks about the markup.
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!image.request_close());
}

#[test]
fn rotation_399_svg_shares_a_turned_copy_and_rejects_it_after_another_turn() {
    use crate::image::window::{Edit, ImageWindow, Message as ImageMessage, Source};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diagram.svg");
    let art = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="20" height="20" fill="red"/></svg>"#;
    std::fs::write(&path, art).unwrap();
    let (mut image, load) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
    for message in all_outputs(load) {
        let _ = image.update(message);
    }
    let _ = image.update(ImageMessage::Edit(Edit::RotateLeft));
    assert!(!image.share_status().permits(true));
    let ImageMessage::SharePrepared(origin, Ok(copy)) = test_output(image.prepare_share().unwrap())
    else {
        panic!("expected a rendered attachment")
    };
    assert!(image.still_showing_share(origin));
    let pixels = ::image::open(copy.path).unwrap().into_rgba8();
    assert_eq!(pixels.dimensions(), (40, 80));
    assert_eq!(pixels.get_pixel(20, 60).0, [255, 0, 0, 255]);
    let _ = image.update(ImageMessage::Edit(Edit::RotateRight));
    assert!(!image.still_showing_share(origin));
    assert!(image.share_status().permits(true));
    assert_eq!(std::fs::read(path).unwrap(), art);
}
