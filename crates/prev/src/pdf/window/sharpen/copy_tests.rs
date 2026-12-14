//! Actual menu target → MuPDF worker → Copy Image or external Ask → both
//! representations on a unique, test-only AppKit pasteboard.
use super::super::tests::test_output;
use super::*;
use crate::{
    ask::Destination,
    pdf::{
        test_fixtures::{assemble_pdf, stream_object as stream},
        viewer::SharedDisplay,
    },
};
use iced::futures::executor::block_on;
use objc2_app_kit::NSBitmapImageRep;
use objc2_foundation::NSString;

fn picture_pages(count: usize) -> Vec<u8> {
    let data = [215_u8, 35, 18].repeat(16 * 8);
    let mut jpeg = Vec::new();
    ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 97)
        .encode(&data, 16, 8, ::image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    ::image::RgbImage::from_raw(16, 8, data.clone())
        .unwrap()
        .write_to(&mut png, ::image::ImageFormat::Png)
        .unwrap();
    // PDF's FlateDecode predictor 15 accepts the PNG IDAT payload.
    let mut png_data = Vec::new();
    let mut raw = &png.get_ref()[8..];
    while raw.len() >= 12 {
        let len = u32::from_be_bytes(raw[..4].try_into().unwrap()) as usize;
        if &raw[4..8] == b"IDAT" {
            png_data.extend_from_slice(&raw[8..8 + len]);
        }
        raw = &raw[len + 12..];
    }
    let rgb = "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8";
    let gray = "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8";
    let kids: String = (0..count).map(|i| format!("{} 0 R ", i + 11)).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").into_bytes(),
        stream(
            "",
            b"q 80 0 0 40 10 30 cm /R Do Q q 80 0 0 40 110 30 cm /J Do Q
        q 80 0 0 40 210 30 cm /P Do Q q 80 0 0 40 310 30 cm /F Do Q
        q 80 0 0 40 410 30 cm /M Do Q q 0 g 80 0 0 40 510 30 cm /S Do Q
        q 0 80 -40 0 670 10 cm /R Do Q",
        ),
        stream(rgb, &data),
        stream(&format!("{rgb} /Filter /DCTDecode"), &jpeg),
        stream(
            &format!(
                "{rgb} /Filter /FlateDecode /DecodeParms << /Predictor 15 /Columns 16 /Colors 3 /BitsPerComponent 8 >>"
            ),
            &png_data,
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /ColorSpace << /DefaultRGB [/CalRGB << /WhitePoint [0.9505 1 1.089] >>] >> /XObject << /A 4 0 R >> >>",
            b"/A Do",
        ),
        stream(&format!("{gray} /SMask 9 0 R"), &[0; 128]),
        stream(
            gray,
            &(0..128)
                .map(|i| if i % 16 < 8 { 255 } else { 0 })
                .collect::<Vec<_>>(),
        ),
        stream(
            "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ImageMask true /BitsPerComponent 1",
            &[0_u8, 255].repeat(8),
        ),
    ];
    objects.resize(10+count,b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 700 100] /Resources << /XObject << /R 4 0 R /J 5 0 R /P 6 0 R /F 7 0 R /M 8 0 R /S 10 0 R >> >> /Contents 3 0 R >>".to_vec());
    assemble_pdf(&objects)
}

fn open(bytes: &[u8]) -> (tempfile::TempDir, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("figures.pdf");
    std::fs::write(&path, bytes).unwrap();
    let (mut window, loading) = PdfWindow::open(path);
    let _ = window.update(test_output(loading));
    (dir, window)
}

fn load(viewer: &mut PdfViewer, page: usize) {
    let display = flatten(block_on(viewer.handle.display(page))).unwrap();
    let _ = viewer.update(PdfMessage::DisplayReady(page, Some(SharedDisplay(display))));
}

fn read_both() -> ::image::RgbaImage {
    let board = crate::paste::test_board();
    let read = |name| {
        let bytes = board.dataForType(&NSString::from_str(name)).unwrap();
        let appkit = NSBitmapImageRep::imageRepWithData(&bytes).unwrap();
        let bitmap = ::image::load_from_memory(&bytes.to_vec())
            .unwrap()
            .to_rgba8();
        assert_eq!(
            bitmap.dimensions(),
            (appkit.pixelsWide() as u32, appkit.pixelsHigh() as u32)
        );
        assert!(!appkit.bitmapData().is_null());
        assert!(bitmap.pixels().all(|p| p[3] == 255));
        bitmap
    };
    let png = read("public.png");
    assert_eq!(png, read("public.tiff"));
    assert!(
        board
            .dataForType(&NSString::from_str("public.utf8-plain-text"))
            .is_none()
    );
    png
}

fn copy(window: &mut PdfWindow, page: usize, id: ImageId, split: bool) -> ::image::RgbaImage {
    let before = crate::paste::test_board().changeCount();
    let result = test_output(window.image_action(page, id, ImageAction::CopyImage, split));
    let _ = window.update(result);
    assert_eq!(window.notice(), Some("Image copied."));
    assert!(crate::paste::test_board().changeCount() > before);
    read_both()
}

#[test]
fn copy_and_external_ask_from_each_kind_of_figure_reach_appkit_as_png_and_tiff() {
    let (_dir, mut w) = open(&picture_pages(1));
    let _ = w.open_split_view(Default::default());
    load(w.viewer_mut().unwrap(), 0);
    load(w.split_viewer.as_deref_mut().unwrap(), 0);
    for (index, x) in [28., 128., 228., 328., 428., 528., 648.]
        .into_iter()
        .enumerate()
    {
        let split = index % 2 == 1;
        let viewer = if split {
            w.split_viewer.as_deref().unwrap()
        } else {
            w.viewer().unwrap()
        };
        let point = Point::new(x, 50.);
        let (id, menu) = PdfWindow::image_menu(viewer, 0, point).unwrap();
        assert_eq!(menu.copy_only, index == 5);
        let capture = ask::Capture::new(
            viewer,
            0,
            point,
            split,
            Destination::App(Some("Practice.app".into())),
        )
        .unwrap()
        .bind_primary(&w);
        let expected = copy(&mut w, 0, id, split);
        let Message::AskReady(sent, result) = test_output(capture.prepare(&w)) else {
            panic!()
        };
        assert!(sent.current(&w));
        let before = crate::paste::test_board().changeCount();
        crate::paste::copy_ask(&result.unwrap()).unwrap();
        assert!(crate::paste::test_board().changeCount() > before);
        assert_eq!(read_both(), expected);
        assert_eq!(
            expected.dimensions(),
            if index == 6 { (80, 160) } else { (160, 80) }
        );
        if matches!(index, 4 | 5) {
            assert!(expected.get_pixel(27, 38).0[..3].iter().all(|&c| c < 4));
            assert_eq!(expected.get_pixel(126, 38).0, [255; 4]);
        } else {
            let center = expected.get_pixel(34, 38);
            assert!(center[0] > 165 && center[1] < 65, "{index}: {center:?}");
        }
    }
}

#[test]
fn copy_and_ask_refetch_the_exact_page_after_true_display_cache_eviction() {
    let (_dir, mut w) = open(&picture_pages(55));
    let viewer = w.viewer_mut().unwrap();
    let last = 54;
    load(viewer, last);
    let point = Point::new(428., 50.);
    let (id, _) = PdfWindow::image_menu(viewer, last, point).unwrap();
    let ask = ask::Capture::new(viewer, last, point, false, Destination::Panel).unwrap();
    for page in 0..54 {
        load(viewer, page);
    }
    assert!(
        viewer.image_display(last).is_none(),
        "the original display must actually be evicted"
    );
    let image = copy(&mut w, last, id, false);
    assert_eq!(image.get_pixel(120, 40).0, [255; 4]);
    let Message::AskReady(_, Ok(draft)) = test_output(ask.prepare(&w)) else {
        panic!()
    };
    assert_eq!(
        ::image::load_from_memory(&draft.image.unwrap().into_png())
            .unwrap()
            .to_rgba8(),
        image
    );
}

#[test]
fn restricted_figures_explain_the_refusal_and_leave_the_clipboard_untouched() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, Permission, document::Encryption};
    let doc = PdfDocument::from_bytes(&picture_pages(1)).unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_user_password("practice")
        .set_owner_password("only-test-data")
        .set_permissions(Permission::PRINT);
    let mut bytes = Vec::new();
    doc.write_to_with_options(&mut bytes, options).unwrap();
    let mut reader = PdfDocument::from_bytes(&bytes).unwrap();
    assert!(reader.authenticate("practice").unwrap());
    assert!(reader.permissions().contains(Permission::PRINT));
    assert!(!reader.permissions().contains(Permission::COPY));
    let mut owner = PdfDocument::from_bytes(&bytes).unwrap();
    assert!(owner.authenticate("only-test-data").unwrap());
    assert!(owner.permissions().contains(Permission::COPY));
    let (_dir, mut w) = open(&bytes);
    let _ = w.update(Message::PasswordChanged("practice".into()));
    let unlock = test_output(w.update(Message::SubmitPassword));
    let _ = w.update(unlock);
    let viewer = w.viewer_mut().unwrap();
    assert!(!viewer.handle.figure_access().0);
    load(viewer, 0);
    let point = Point::new(28., 50.);
    assert!(ask::Capture::new(viewer, 0, point, false, Destination::Panel).is_none());
    let (id, _) = PdfWindow::image_menu(viewer, 0, point).unwrap();
    let before = crate::paste::test_board().changeCount();
    assert!(
        iced_runtime::task::into_stream(w.image_action(0, id, ImageAction::CopyImage, false))
            .is_none()
    );
    assert_eq!(w.notice(), Some("This PDF doesn’t allow copying images."));
    assert_eq!(crate::paste::test_board().changeCount(), before);
}

#[test]
fn right_click_before_the_menu_loads_the_missing_page_and_rejects_stale_clicks() {
    for split in [false, true] {
        let (_dir, mut w) = open(&picture_pages(1));
        if split {
            let _ = w.open_split_view(Default::default());
        }
        fn pane(w: &mut PdfWindow, split: bool) -> &mut PdfViewer {
            if split {
                w.split_viewer.as_deref_mut().unwrap()
            } else {
                w.viewer_mut().unwrap()
            }
        }
        let viewer = pane(&mut w, split);
        assert!(viewer.image_display(0).is_none());
        let point = Point::new(428., 50.);
        let (x, y) = viewer.layout.to_document(0, point).unwrap();
        viewer.view = Area {
            x: x - 8.,
            y: y - 8.,
            width: 16.,
            height: 16.,
        };
        let click = |w: &mut PdfWindow| {
            let task = if split {
                w.split_image_context(0, x, y, Destination::Panel)
            } else {
                w.context_menu(0, x, y, Destination::Panel)
            };
            let Message::ContextPageReady(ready) = test_output(task) else {
                panic!()
            };
            *ready
        };
        let resume = |w: &mut PdfWindow, ready| w.resume_context(0, ready, Destination::Panel);
        let first = click(&mut w);
        let second = click(&mut w);
        assert!(iced_runtime::task::into_stream(resume(&mut w, first)).is_none());
        pane(&mut w, split).view.x += 1.;
        assert!(iced_runtime::task::into_stream(resume(&mut w, second)).is_none());
        assert!(pane(&mut w, split).image_display(0).is_none());
        let current = click(&mut w);
        let _ = resume(&mut w, current);
        let viewer = pane(&mut w, split);
        assert!(viewer.texts.contains_key(&0));
        // Simulate a text decoder failure independent of the visible
        // figure. A single request must finish, clear any stale selection
        // and leave the figure available, without reopening another menu.
        viewer.texts.remove(&0);
        viewer.selection = Some(crate::pdf::viewer::TextSelection {
            anchor: (0, Point::new(12., 12.)),
            focus: (0, Point::new(36., 12.)),
            granularity: crate::pdf::viewer::Granularity::Character,
        });
        let mut damaged = click(&mut w);
        damaged.text = None;
        if let Some(mut events) = iced_runtime::task::into_stream(resume(&mut w, damaged)) {
            use iced::futures::StreamExt;
            assert!(block_on(events.next()).is_none(), "unexpected follow-up");
        }
        let viewer = pane(&mut w, split);
        assert!(viewer.selection.is_none());
        let (id, _) = PdfWindow::image_menu(viewer, 0, point).unwrap();
        assert_eq!(
            ask::Capture::new(viewer, 0, point, split, Destination::Panel)
                .and_then(|capture| capture.figure()),
            Some(id)
        );
        let ink = copy(&mut w, 0, id, split);
        assert_eq!(ink.get_pixel(120, 40).0, [255; 4]);
        assert!(ink.get_pixel(40, 40).0[0] < 4);
    }
}
