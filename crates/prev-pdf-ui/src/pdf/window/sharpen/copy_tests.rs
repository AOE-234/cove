//! Actual menu target → MuPDF worker → Copy Image or external Ask → both
//! representations on a unique, test-only AppKit pasteboard.
use super::super::tests::test_output;
use super::*;
use crate::{
    ask::Destination,
    pdf::{
        context_macos::{Command, MenuPick},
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
    let (mut png_data, mut raw) = (Vec::new(), &png.get_ref()[8..]);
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
    objects.resize(10 + count, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 700 100] /Resources << /XObject << /R 4 0 R /J 5 0 R /P 6 0 R /F 7 0 R /M 8 0 R /S 10 0 R >> >> /Contents 3 0 R >>".to_vec());
    assemble_pdf(&objects)
}

fn open(bytes: &[u8]) -> (tempfile::TempDir, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("figures.pdf");
    std::fs::write(&path, bytes).unwrap();
    let (mut w, loading) = PdfWindow::open(path);
    let _ = w.update(test_output(loading));
    (dir, w)
}

fn pane(w: &mut PdfWindow, split: bool) -> &mut PdfViewer {
    if split {
        w.split_viewer.as_deref_mut().unwrap()
    } else {
        w.viewer_mut().unwrap()
    }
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
        assert!(!appkit.bitmapData().is_null() && bitmap.pixels().all(|p| p[3] == 255));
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

fn copy(w: &mut PdfWindow, page: usize, id: Figure, split: bool) -> ::image::RgbaImage {
    let before = crate::paste::test_board().changeCount();
    let result = test_output(w.image_action(page, id, ImageAction::CopyImage, split));
    let _ = w.update(result);
    assert!(
        w.notice() == Some("Image copied.") && crate::paste::test_board().changeCount() > before
    );
    read_both()
}

#[test]
fn copy_ask_eviction_and_permission_restrictions_reach_appkit_cleanly() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, Permission, document::Encryption};

    // 1. Every kind of embedded figure (primary & split) copies PNG+TIFF and matches external Ask.
    let (_d1, mut w) = open(&picture_pages(1));
    let _ = w.open_split_view(Default::default());
    load(pane(&mut w, false), 0);
    load(pane(&mut w, true), 0);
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
        let (id, menu) = PdfWindow::image_menu(viewer, 0, Point::new(x, 50.)).unwrap();
        assert!(menu.picture && !menu.sharpened, "{index}");
        let capture = ask::Capture::new(
            viewer,
            0,
            Some(id),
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
        assert!(crate::paste::test_board().changeCount() > before && read_both() == expected);
        assert_eq!(
            expected.dimensions(),
            if index == 6 { (80, 160) } else { (160, 80) }
        );
        if matches!(index, 4 | 5) {
            assert!(
                expected.get_pixel(27, 38).0[..3].iter().all(|&c| c < 4)
                    && expected.get_pixel(126, 38).0 == [255; 4]
            );
        } else {
            let c = expected.get_pixel(34, 38);
            assert!(c[0] > 165 && c[1] < 65, "{index}: {c:?}");
        }
    }

    // 2. Copy and Ask refetch the exact page after true display cache eviction.
    let (_d2, mut w) = open(&picture_pages(55));
    let last = 54;
    load(w.viewer_mut().unwrap(), last);
    let (id, _) = PdfWindow::image_menu(w.viewer().unwrap(), last, Point::new(428., 50.)).unwrap();
    let ask = ask::Capture::new(
        w.viewer().unwrap(),
        last,
        Some(id),
        false,
        Destination::Panel,
    )
    .unwrap();
    for page in 0..54 {
        load(w.viewer_mut().unwrap(), page);
    }
    assert!(
        w.viewer().unwrap().image_display(last).is_none(),
        "display must be evicted"
    );
    let img = copy(&mut w, last, id, false);
    assert_eq!(img.get_pixel(120, 40).0, [255; 4]);
    let Message::AskReady(_, Ok(draft)) = test_output(ask.prepare(&w)) else {
        panic!()
    };
    assert_eq!(
        ::image::load_from_memory(&draft.image.unwrap().into_png())
            .unwrap()
            .to_rgba8(),
        img
    );

    // 3. Copy-restricted encrypted PDFs refuse cleanly and leave pasteboard untouched.
    let doc = PdfDocument::from_bytes(&picture_pages(1)).unwrap();
    let mut opts = PdfWriteOptions::default();
    opts.set_encryption(Encryption::Aes256)
        .set_user_password("practice")
        .set_owner_password("only-test-data")
        .set_permissions(Permission::PRINT);
    let mut bytes = Vec::new();
    doc.write_to_with_options(&mut bytes, opts).unwrap();
    let (mut reader, mut owner) = (
        PdfDocument::from_bytes(&bytes).unwrap(),
        PdfDocument::from_bytes(&bytes).unwrap(),
    );
    assert!(
        reader.authenticate("practice").unwrap()
            && reader.permissions().contains(Permission::PRINT)
            && !reader.permissions().contains(Permission::COPY)
    );
    assert!(
        owner.authenticate("only-test-data").unwrap()
            && owner.permissions().contains(Permission::COPY)
    );
    let (_d3, mut w) = open(&bytes);
    let _ = w.update(Message::PasswordChanged("practice".into()));
    let unlock = test_output(w.update(Message::SubmitPassword));
    let _ = w.update(unlock);
    let v = w.viewer_mut().unwrap();
    assert!(!v.handle.figure_access().0);
    load(v, 0);
    let (id, _) = PdfWindow::image_menu(v, 0, Point::new(28., 50.)).unwrap();
    assert!(ask::Capture::new(v, 0, Some(id), false, Destination::Panel).is_none());
    let before = crate::paste::test_board().changeCount();
    assert!(
        iced_runtime::task::into_stream(w.image_action(0, id, ImageAction::CopyImage, false))
            .is_none()
    );
    assert!(
        w.notice() == Some("This PDF doesn’t allow copying images.")
            && crate::paste::test_board().changeCount() == before
    );
}

#[test]
fn right_click_missing_page_and_drawn_diagram_copy_and_ask() {
    use crate::saving::SaveState;

    // 1. Right-click before page load fetches missing page, rejects stale clicks, and tolerates text decode failure.
    for split in [false, true] {
        let (_dir, mut w) = open(&picture_pages(1));
        if split {
            let _ = w.open_split_view(Default::default());
        }
        let v = pane(&mut w, split);
        assert!(v.image_display(0).is_none());
        let point = Point::new(428., 50.);
        let (x, y) = v.layout.to_document(0, point).unwrap();
        v.view = Area {
            x: x - 8.,
            y: y - 8.,
            width: 16.,
            height: 16.,
        };
        let click = |w: &mut PdfWindow| {
            let task = if split {
                w.split_image_context(x, y, Destination::Panel)
            } else {
                w.context_menu(x, y, Destination::Panel)
            };
            let Message::ContextPageReady(ready) = test_output(task) else {
                panic!()
            };
            *ready
        };
        let (first, second) = (click(&mut w), click(&mut w));
        assert!(
            iced_runtime::task::into_stream(w.resume_context(first, Destination::Panel)).is_none()
        );
        pane(&mut w, split).view.x += 1.;
        assert!(
            iced_runtime::task::into_stream(w.resume_context(second, Destination::Panel)).is_none()
        );
        assert!(pane(&mut w, split).image_display(0).is_none());
        let current = click(&mut w);
        let _ = w.resume_context(current, Destination::Panel);
        let v = pane(&mut w, split);
        assert!(v.texts.contains_key(&0));
        v.texts.remove(&0);
        v.replace_selection(Some(crate::pdf::viewer::TextSelection {
            anchor: (0, Point::new(12., 12.)),
            focus: (0, Point::new(36., 12.)),
            granularity: crate::pdf::viewer::Granularity::Character,
        }));
        let mut damaged = click(&mut w);
        damaged.text = None;
        if let Some(mut events) =
            iced_runtime::task::into_stream(w.resume_context(damaged, Destination::Panel))
        {
            use iced::futures::StreamExt;
            assert!(block_on(events.next()).is_none(), "unexpected follow-up");
        }
        let v = pane(&mut w, split);
        assert!(v.selection().is_none());
        let (id, _) = PdfWindow::image_menu(v, 0, point).unwrap();
        let Message::AskReady(_, Ok(draft)) =
            test_output(w.context_pick(MenuPick::Page(Command::Ask)))
        else {
            panic!("menu should still offer figure when text decoding fails")
        };
        let ink = copy(&mut w, 0, id, split);
        assert_eq!(
            ::image::load_from_memory(&draft.image.unwrap().into_png())
                .unwrap()
                .to_rgba8(),
            ink
        );
        assert!(ink.get_pixel(120, 40).0 == [255; 4] && ink.get_pixel(40, 40).0[0] < 4);
    }

    // 2. Drawn vector diagram copy and Ask from label & gap produce the same board picture without dirtying the file.
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 250] /Resources << /Font << /F 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream("", br#"
            1 0 0 rg BT /F 12 Tf 20 220 Td (Surrounding paragraph) Tj ET
            0 0 1 rg 30 145 100 30 re f 30 75 100 30 re f
            0 1 0 rg 160 145 100 30 re f 160 75 100 30 re f
            80 145 m 80 110 l 210 145 m 210 110 l S
            0 g 75 112 m 80 105 l 85 112 l h f 205 112 m 210 105 l 215 112 l h f
            BT /F 12 Tf 58 185 Td (Normal) Tj 130 0 Td (Disease) Tj ET
            BT /F 12 Tf 60 155 Td (First) Tj 130 0 Td (Second) Tj ET
            BT /F 12 Tf 60 85 Td (Third) Tj 130 0 Td (Fourth) Tj ET
            1 0 0 rg BT /F 12 Tf 20 40 Td (Outside the picture) Tj ET
        "#),
    ]);
    let (dir, mut w) = open(&bytes);
    let path = dir.path().join("figures.pdf");
    let stamp = prev_pdf::worker::FileStamp::of_path(&path).unwrap();
    let _ = w.open_split_view(Default::default());
    let mut reference = None;
    for split in [false, true] {
        let v = pane(&mut w, split);
        load(v, 0);
        let text = v.image_display(0).unwrap().text().unwrap();
        let label = Point::new(67., 91.);
        assert_eq!(text.word_at(label).unwrap().0, "First");
        let top = text
            .lines
            .iter()
            .filter(|l| (50.0..70.0).contains(&l.bounds.center().y))
            .map(|l| l.bounds.y0)
            .reduce(f32::min)
            .unwrap();
        let expected_height = ((175.25 - top + 6.) * 3.).ceil() as u32;
        v.texts.insert(0, Arc::new(text));
        if split {
            let _ = v.update(PdfMessage::DisplayReady(0, None));
            load(v, 0);
        }
        let before = v.edits_sent();
        let open_menu = |w: &mut PdfWindow, point| {
            let v = pane(w, split);
            let (x, y) = v.layout.to_document(0, point).unwrap();
            v.view = Area {
                x: x - 5.,
                y: y - 5.,
                width: 10.,
                height: 10.,
            };
            let _ = if split {
                w.split_image_context(x, y, Destination::App(None))
            } else {
                w.context_menu(x, y, Destination::App(None))
            };
            let cmds: Vec<_> = w
                .context
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .flat_map(|r| r.picks())
                .collect();
            assert!(
                cmds.contains(&MenuPick::Page(Command::Ask))
                    && cmds.contains(&MenuPick::Page(Command::Image(ImageAction::CopyImage)))
            );
            assert!(!cmds.contains(&MenuPick::Page(Command::Image(ImageAction::Sharpen))));
        };
        open_menu(&mut w, Point::new(146., 122.));
        let res =
            test_output(w.context_pick(MenuPick::Page(Command::Image(ImageAction::CopyImage))));
        let _ = w.update(res);
        assert_eq!(w.notice(), Some("Image copied."));
        let copied = read_both();
        assert_eq!(
            (
                copied.dimensions(),
                copied.get_pixel(50, 100).0,
                copied.get_pixel(650, 100).0
            ),
            ((710, expected_height), [0, 0, 255, 255], [0, 255, 0, 255])
        );
        assert!(
            !copied
                .pixels()
                .any(|p| p[0] > 150 && p[1] < 50 && p[2] < 50)
        );
        for half in [0..330, 390..690] {
            assert!((5..60).any(|y| {
                half.clone()
                    .any(|x| copied.get_pixel(x, y).0 == [0, 0, 0, 255])
            }));
        }
        open_menu(&mut w, label);
        let Message::AskReady(sent, Ok(draft)) =
            test_output(w.context_pick(MenuPick::Page(Command::Ask)))
        else {
            panic!("expected Ask")
        };
        assert!(sent.current(&w) && draft.text == "[Figure · page 1]");
        crate::paste::copy_ask(&draft).unwrap();
        assert_eq!(read_both(), copied);
        assert_eq!(reference.get_or_insert_with(|| copied.clone()), &copied);
        let v = if split {
            w.split_viewer.as_deref().unwrap()
        } else {
            w.viewer().unwrap()
        };
        assert!(
            v.edits_sent() == before
                && v.image_edits(0).is_empty()
                && w.save_state() == SaveState::Saved
        );
    }
    assert!(
        prev_pdf::worker::FileStamp::of_path(&path).unwrap() == stamp
            && std::fs::read(&path).unwrap() == bytes
    );
}
