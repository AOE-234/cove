// Widget and Retina checks through the application view with disposable files.

use super::place::{App, TITLE_BAR};
pub use super::reading::press_at;
use super::reading::{finish, held};
use super::*;
use iced::keyboard::{self, Key, Modifiers};
use iced::{Event, Size, mouse};
use image_window::Message as I;
use markdown::Message as M;
use prev::image::window::ImageWindow;
use prev::markdown;

pub const NOTES: &str = r#" # Unit 3 Essay — Grading Notes

These notes keep marking consistent across the section. Read each essay once for argument, then once for evidence and style.

## Rubric at a glance

| Criterion | Weight | Look for |
| --- | ---: | --- |
| Thesis | 30% | A clear, arguable claim |
| Evidence | 40% | Cited sources, [explained](https://example.com/rubric) |
| Style | 30% | Clear sentences, few errors |

> Strong thesis, but the evidence in paragraph two needs a citation.

### Checklist

- [x] Read every submission once
- [x] Flag late work in the sheet
- [ ] Return marked essays by Friday

## Score helper

```python
# weights from the rubric above
total = thesis * 0.3 + evidence * 0.4 + style * 0.3
return round(total, 1)
```

Round to one decimal place before entering the grade.

## Common feedback

Name the strength first, then one concrete next step. Keep each comment under three sentences so it is read.

### Evidence

Evidence is strongest when a source and an explanation serve the same claim. Put evidence beside the point it supports. A good citation makes the source easy to check.

### Style and mechanics

Read the introduction for its claim, then check how each paragraph uses evidence. Keep the order of explanations consistent.

## Late work

Use the same evidence standards when grading the late submission. If an extension was granted, record how the evidence was checked. Direct students toward evidence they can use, and give an example of evidence that answers the prompt.
"#;

pub const NARROW: &str = "# Themes this week\n\nMost posts tied the reading to their own practice. The strongest replies quoted the text and asked a follow-up question.\n\n> Ask one question per reply — it keeps the thread moving.\n";

pub fn photo_fixture(heic: bool) -> App {
    use prev_image::ImageFormat::{Heif, Jpeg, Png};
    let mut app = App::open_with("IMG_4820.jpg", ImageFixture::lake, held);
    let folder = app._dir.path();
    let featured = if heic {
        ("IMG_4821 – lab bench setup.HEIC", Source::Raster(Heif))
    } else {
        ("IMG_4821 – lab bench setup.png", Source::Raster(Png))
    };
    let sources = [
        ("IMG_4820.jpg", Source::Raster(Jpeg)),
        featured,
        ("IMG_4822.jpg", Source::Raster(Jpeg)),
        ("Screenshot 3.png", Source::Raster(Png)),
        ("cove-mark.svg", Source::Svg),
    ];
    let files = sources
        .into_iter()
        .enumerate()
        .map(|(i, (name, source))| {
            let file = folder.join(name);
            match i {
                1 if heic => {
                    let raster = folder.join("preview-source.png");
                    ImageFixture::lake(&raster);
                    let out = std::process::Command::new("/usr/bin/sips")
                        .args(["-s", "format", "heic"])
                        .arg(raster)
                        .arg("--out")
                        .arg(&file)
                        .output()
                        .unwrap();
                    assert!(
                        out.status.success(),
                        "{}",
                        String::from_utf8_lossy(&out.stderr)
                    );
                }
                1 => ImageFixture::lake(&file),
                4 => std::fs::write(&file, ImageFixture::svg(false)).unwrap(),
                _ => {
                    let (a, b): ([u8; 3], [u8; 3]) = match i {
                        0 => ([177, 203, 123], [45, 82, 49]),
                        2 => ([72, 52, 92], [241, 158, 104]),
                        _ => ([251, 250, 247], [210, 213, 222]),
                    };
                    ::image::RgbImage::from_fn(480, 360, |x, y| {
                        let t = match i {
                            0 => ((x as f32 - 220.).hypot(y as f32 - 175.) / 250.).min(1.),
                            3 => f32::from(
                                (40..370).contains(&x) && (60..190).contains(&y) && y % 35 < 12,
                            ),
                            _ => y as f32 / 359.,
                        };
                        ::image::Rgb(std::array::from_fn(|c| {
                            (f32::from(a[c]) * (1. - t) + f32::from(b[c]) * t) as u8
                        }))
                    })
                    .save(&file)
                    .unwrap();
                }
            }
            (file, source)
        })
        .collect();
    let (images, opening) = ImageWindow::open(files);
    let id = app.doc();
    let Content::Document(doc) = &mut app.prev.tab_mut(id).unwrap().content else {
        panic!("image window");
    };
    doc.images = Some(Box::new(images));
    app.absorb(opening.map(move |message| Message::Image(id, message)));
    app.frame(TITLE_BAR, Size::new(1040., 780.), false);
    finish(&mut app);
    send_image(&mut app, I::Select(1));
    finish(&mut app);
    app
}

pub fn send_md(app: &mut App, message: M) {
    app.send_markdown(message);
}

pub fn send_image(app: &mut App, message: I) {
    app.send_image(message);
}

pub fn drag(app: &mut App, from: iced::Point, to: iced::Point) {
    app.pointer = mouse::Cursor::Available(from);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    app.pointer = mouse::Cursor::Available(to);
    app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
        position: to,
    })]);
    app.settle(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
}

pub fn type_character(app: &mut App, ch: &str) {
    let key = Key::Character(ch.into());
    app.settle(vec![Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: Some(ch.into()),
        repeat: false,
    })]);
}

pub fn open(prev: &mut Prev, path: &Path) -> Task<Message> {
    let source = match filetype::detect_path(path).unwrap() {
        Some(FileKind::Image(format)) => Some(Source::Raster(format)),
        Some(FileKind::Svg) => Some(Source::Svg),
        Some(_) => None,
        None => image_window::image_source_by_extension(path),
    };
    let path = path.to_path_buf();
    match source {
        Some(source) => prev.open_images(vec![(path, source)]),
        None => prev.open_document(path),
    }
}

/// A small photo that says where it was taken.
pub fn photo_with_place(path: &Path) {
    ImageFixture::rgb(path, 64, 48, [50, 90, 120]);
    let jpeg = std::fs::read(path).unwrap();
    let little_endian_exif = [
        73u8, 73, 42, 0, 8, 0, 0, 0, 1, 0, 37, 136, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0, 2,
        0, 2, 0, 5, 0, 3, 0, 0, 0, 56, 0, 0, 0, 4, 0, 5, 0, 3, 0, 0, 0, 80, 0, 0, 0, 0, 0, 0, 0,
    ];
    let rationals = [52u32, 1, 30, 1, 0, 1, 13, 1, 24, 1, 0, 1];
    let length = (little_endian_exif.len() + rationals.len() * 4 + 8) as u16;
    let bytes: Vec<_> = jpeg[..2]
        .iter()
        .copied()
        .chain([0xff, 0xe1])
        .chain(length.to_be_bytes())
        .chain(*b"Exif\0\0")
        .chain(little_endian_exif)
        .chain(rationals.into_iter().flat_map(u32::to_le_bytes))
        .chain(jpeg[2..].iter().copied())
        .collect();
    assert!(prev_image::metadata::read(&bytes).location.is_some());
    std::fs::write(path, bytes).unwrap();
}
