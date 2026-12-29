use super::*;
use prev_pdf::engine::{Bitmap, Engine};
use prev_pdf::geometry::Size;
use prev_pdf::mupdf_engine::MupdfEngine;

fn sample_pdf(color: u8) -> Vec<u8> {
    prev_pdf::image_page_document(
        &Bitmap {
            width: 1,
            height: 1,
            pixels: vec![color; 4],
        },
        Size::new(200., 300.),
    )
    .unwrap()
}

fn write_item(pb: &NSPasteboard, strings: &[(&str, &str)], datas: &[(&str, &[u8])]) {
    pb.clearContents();
    let item = NSPasteboardItem::new();
    for &(kind, value) in strings {
        assert!(item.setString_forType(&NSString::from_str(value), &NSString::from_str(kind)));
    }
    for &(kind, bytes) in datas {
        assert!(item.setData_forType(
            &objc2_foundation::NSData::with_bytes(bytes),
            &NSString::from_str(kind),
        ));
    }
    let writers = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
    assert!(pb.writeObjects(&writers));
}

#[test]
fn modifiers_drag_mask_and_green_plus_operations() {
    // 1. Screenshot shortcuts never route drops to pages.
    let (ctrl, cmd, shift) = (
        NSEventModifierFlags::Control,
        NSEventModifierFlags::Command,
        NSEventModifierFlags::Shift,
    );
    for (flags, expect) in [
        (ctrl, true),
        (ctrl | shift, true),
        (cmd, false),
        (ctrl | cmd, false),
        (ctrl | cmd | shift, false),
    ] {
        assert_eq!(sidebar_modifiers(flags), expect);
    }

    // 2. Drag mask only offers Move inside Cove when allowed and modifier is held.
    // A file its window shows more than goes nowhere else.
    for flags in [NSEventModifierFlags::empty(), cmd, shift, cmd | shift] {
        for (allow_move, only) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(
                source_mask(
                    NSDraggingContext::OutsideApplication,
                    allow_move,
                    only,
                    || move_modifiers(flags)
                ),
                if only {
                    NSDragOperation::None
                } else {
                    NSDragOperation::Copy
                }
            );
            let want = if allow_move && !flags.is_empty() {
                NSDragOperation::Move | NSDragOperation::Generic
            } else {
                NSDragOperation::Copy | NSDragOperation::Generic
            };
            assert_eq!(
                source_mask(
                    NSDraggingContext::WithinApplication,
                    allow_move,
                    only,
                    || move_modifiers(flags)
                ),
                want
            );
        }
    }

    // 3. Green plus shows only over accepting spots; off-target stays plain Generic or None.
    let finder = NSDragOperation::Copy
        | NSDragOperation::Link
        | NSDragOperation::Generic
        | NSDragOperation::Move
        | NSDragOperation::Delete;
    let copy = NSDragOperation::Copy;
    assert_eq!(shown_operation(true, true, copy, finder), copy);
    assert_eq!(
        shown_operation(true, true, NSDragOperation::Move, finder),
        NSDragOperation::Move
    );
    assert_eq!(
        shown_operation(false, true, copy, finder),
        NSDragOperation::None
    );
    let off = shown_operation(true, false, copy, finder);
    assert_eq!(off, NSDragOperation::Generic);
    assert!(!off.contains(copy) && !off.contains(NSDragOperation::Move));
    let internal = source_mask(NSDraggingContext::WithinApplication, false, false, || false);
    assert_eq!(
        shown_operation(true, false, copy, internal),
        NSDragOperation::Generic
    );
    assert_eq!(
        shown_operation(true, false, copy, copy),
        NSDragOperation::None
    );

    set_surface_takes_drop(2001, true);
    set_surface_takes_drop(2002, false);
    assert!(surface_takes_drop(2001) && !surface_takes_drop(2002));
    set_surface_takes_drop(2001, false);
    assert!(!surface_takes_drop(2001));
}

#[test]
fn native_page_drag_retina_stack_and_hotspot() {
    let dark = crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, true, true);
    let front = iced::widget::image::Handle::from_rgba(20, 30, vec![255; 20 * 30 * 4]);
    let single = crate::drag::page_icon(&[Some(&front)], 1, "1".into(), 2. / 3., &dark);
    let stack = crate::drag::page_icon(&[Some(&front), None, None], 3, "1".into(), 2. / 3., &dark);
    assert_eq!(
        (single.count, stack.count, stack.height),
        (None, Some(3), 128)
    );
    let ghost = ghost_bitmap(&stack).unwrap();
    let iced::widget::image::Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = ghost.handle
    else {
        panic!("expected packed pixels");
    };
    assert_eq!(
        (width as f32, height as f32),
        (2. * ghost.size.width, 2. * ghost.size.height)
    );
    assert!(pixels.as_chunks::<4>().0.contains(&[255; 4]));

    let (single, stack) = (
        page_picture(&single, 220).unwrap(),
        page_picture(&stack, 220).unwrap(),
    );
    assert!(
        stack.image.size().width > single.image.size().width
            && stack.image.size().height > single.image.size().height
    );
    assert!(stack.hotspot.0 == single.hotspot.0 && stack.hotspot.1 > single.hotspot.1);
    let rep = stack
        .image
        .representations()
        .firstObject()
        .unwrap()
        .downcast::<NSBitmapImageRep>()
        .unwrap();
    let (w, h) = (rep.pixelsWide() as usize, rep.pixelsHigh() as usize);
    assert_eq!(
        (w as f64, h as f64),
        (
            stack.image.size().width * 2.,
            stack.image.size().height * 2.
        )
    );
    // SAFETY: private packed 4-channel RGBA bitmap.
    let pixels = unsafe { std::slice::from_raw_parts(rep.bitmapData(), w * h * 4) };
    assert!(pixels.as_chunks::<4>().0.contains(&[220; 4]));
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] >= 150 && (55..130).contains(&p[1]) && p[2] < 90 && p[0] > p[1] + 60)
    );
}

#[test]
fn pasteboard_file_url_priority_legacy_filenames_and_surface_isolation() {
    let _turn = crate::paste::pasteboard_turn();
    crate::dnd::set_accepted_mimes(crate::drag::accepted_types());
    let dir = tempfile::tempdir().unwrap();
    let pb = NSPasteboard::pasteboardWithUniqueName();

    // 1. Dragged PDF exposes file URL plus PDF & Cove page payloads.
    let bytes = MupdfEngine
        .open_bytes(&sample_pdf(255))
        .unwrap()
        .extract_pages(&[0])
        .unwrap();
    let file = dir.path().join("Grade #1 pâge.pdf");
    std::fs::write(&file, &bytes).unwrap();
    let data = [
        (URI_LIST_MIME.to_owned(), crate::drag::uri_list(&file)),
        (PAGES_MIME.to_owned(), bytes.clone()),
        ("application/pdf".to_owned(), bytes.clone()),
    ];
    let writers = items(&data);
    assert_eq!(writers.len(), 1);
    assert!(
        pb.writeObjects(&NSArray::from_slice(&[ProtocolObject::from_ref(
            &*writers[0]
        )]))
    );
    assert!(
        pb.stringForType(&NSString::from_str(FILE_URL))
            .unwrap()
            .to_string()
            .starts_with("file://")
    );
    // SAFETY: NSURL conforms to NSPasteboardReading; no options.
    let urls =
        unsafe { pb.readObjectsForClasses_options(&NSArray::from_slice(&[NSURL::class()]), None) }
            .unwrap();
    let url = urls.firstObject().unwrap().downcast::<NSURL>().unwrap();
    let path = url.path().unwrap().to_string();
    assert!(urls.count() == 1 && url.isFileURL() && std::path::Path::new(&path) == file);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    for kind in ["com.adobe.pdf", "run.prev.pages"] {
        assert_eq!(
            pb.dataForType(&NSString::from_str(kind)).unwrap().to_vec(),
            bytes
        );
    }

    // 2. Priority: pages > file URL > PNG bytes (web URL + PNG keeps PNG).
    let photo = dir.path().join("lab.png");
    let mut png = Vec::new();
    ::image::RgbaImage::from_pixel(4, 4, ::image::Rgba([20, 40, 80, 255]))
        .write_to(
            &mut std::io::Cursor::new(&mut png),
            ::image::ImageFormat::Png,
        )
        .unwrap();
    std::fs::write(&photo, &png).unwrap();
    let uri = String::from_utf8(crate::drag::uri_list(&photo)).unwrap();
    let uri = uri.trim_end();
    for (strings, datas, expect) in [
        (
            vec![(FILE_URL, uri)],
            vec![("public.png", png.as_slice())],
            URI_LIST_MIME,
        ),
        (
            vec![(WEB_URL, "https://example.com/lab.png")],
            vec![("public.png", png.as_slice())],
            "image/png",
        ),
        (
            vec![(FILE_URL, uri)],
            vec![("run.prev.pages", b"%PDF-1.7\n".as_slice())],
            PAGES_MIME,
        ),
    ] {
        write_item(&pb, &strings, &datas);
        assert_eq!(choose_pasteboard_mime(&pb).as_deref(), Some(expect));
    }

    // 3. Legacy NSFilenamesPboardType & raw com.adobe.pdf payloads + per-surface isolation.
    let pdf = dir.path().join("Essay #2.pdf");
    let pdf_bytes = sample_pdf(200);
    std::fs::write(&pdf, &pdf_bytes).unwrap();
    pb.clearContents();
    let list = NSArray::from_retained_slice(&[NSString::from_str(&pdf.to_string_lossy())]);
    // SAFETY: NSArray<NSString> is a valid property list for NSFilenamesPboardType.
    unsafe {
        assert!(pb.setPropertyList_forType(&list, &NSString::from_str(FILENAMES_TYPE)));
    }
    assert_eq!(choose_pasteboard_mime(&pb).as_deref(), Some(URI_LIST_MIME));
    let info = payload_info(&pb, Some(URI_LIST_MIME));
    assert!(info.file_count == 1 && !info.is_single_image);
    let uris = crate::dnd::parse_uri_list(&String::from_utf8_lossy(&read(&pb, URI_LIST_MIME)));
    assert_eq!(uris.len(), 1);
    assert_eq!(
        prev_store::paths::canonical(&crate::dialog::file_uri_to_path(&uris[0]).unwrap()),
        prev_store::paths::canonical(&pdf)
    );
    write_item(&pb, &[], &[(PDF_TYPE, &pdf_bytes)]);
    assert_eq!(
        (choose_pasteboard_mime(&pb).as_deref(), read(&pb, PDF_MIME)),
        (Some(PDF_MIME), pdf_bytes)
    );
    pb.clearContents();

    set_surface_drag(
        1001,
        DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    set_surface_drag(
        1002,
        DragPayloadInfo {
            file_count: 2,
            is_single_image: false,
        },
    );
    clear_surface_drag(1001);
    assert_eq!(dragging_info_for(1002).file_count, 2);
    clear_surface_drag(1002);
}

#[test]
fn finder_entry_and_updates_use_visible_cards_before_queued_events() {
    let surface = 27501;
    let card = iced::Rectangle::new(iced::Point::new(334., 297.), iced::Size::new(232., 128.));
    let blank = iced::Point::new(210., 180.);
    let target = iced::Point::new(450., 330.);
    set_file_badge(surface, move |at, _| card.contains(at));
    set_surface_takes_drop(surface, false);
    set_surface_drag(
        surface,
        DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    let copy = NSDragOperation::Copy;
    let plain = NSDragOperation::Generic;
    let feedback = |at| shown_operation(true, surface_badge_at(surface, at), copy, copy | plain);
    assert_eq!(feedback(blank), plain);
    assert_eq!(feedback(target), copy);
    set_surface_takes_drop(surface, true); // Now the app handles the move onto the card.
    assert_eq!(feedback(blank), plain);
    set_surface_takes_drop(surface, false);
    clear_surface_drag(surface);
    assert!(!surface_badge_at(surface, target));
    clear_file_badge(surface);
}

#[test]
fn a_dragged_photo_is_known_by_every_ending_cove_opens() {
    for ext in crate::dialog::photos().into_iter().chain(["JPG", "TIF"]) {
        assert!(is_raster_image_uri(&format!("file:///a.{ext}")), "{ext}");
    }
    // only: files that are no photo; the photos are above.
    for name in ["a.jxl", "a.pdf", "a.svg", "a.md", "a"] {
        assert!(!is_raster_image_uri(&format!("file:///{name}")), "{name}");
    }
}

#[test]
fn a_drop_of_several_things_lists_each_as_it_is_taken_alone() {
    let _turn = crate::paste::pasteboard_turn();
    crate::dnd::set_accepted_mimes(crate::drag::accepted_types());
    let pb = NSPasteboard::pasteboardWithUniqueName();
    let dropped = |things: &[&[(&str, &str)]]| {
        pb.clearContents();
        let items: Vec<_> = (things.iter())
            .map(|types| {
                let item = NSPasteboardItem::new();
                for (kind, value) in *types {
                    let value = NSString::from_str(value);
                    assert!(item.setString_forType(&value, &NSString::from_str(kind)));
                }
                item
            })
            .collect();
        let writers: Vec<_> = (items.iter())
            .map(|item| ProtocolObject::from_ref(&**item))
            .collect();
        assert!(pb.writeObjects(&NSArray::from_slice(&writers)));
        let mime = choose_pasteboard_mime(&pb).unwrap();
        let (mime, data) = read_all(&pb, mime);
        (mime, String::from_utf8(data).unwrap())
    };
    let (a, b) = ("https://a.example/a.png", "https://b.example/b");
    let file = (FILE_URL, "file:///tmp/a.pdf");
    let list = URI_LIST_MIME.to_owned();
    // "cGl4ZWxz" is "pixels". Its address is not in the list, so that nothing
    // fetches what came with the drop.
    for (things, expected) in [
        (vec![vec![(WEB_URL, a)], vec![(WEB_URL, b)]], vec![a, b]),
        (
            vec![
                vec![(WEB_URL, a), ("public.png", "pixels")],
                vec![(WEB_URL, b)],
                vec![file],
            ],
            vec!["data:image/png;base64,cGl4ZWxz", b, file.1],
        ),
        (
            vec![vec![file, (WEB_URL, a)], vec![file]],
            vec![file.1, file.1],
        ),
        // More lines in one address are not more addresses.
        (
            vec![vec![(
                WEB_URL,
                "https://b.example/b\r\nhttps://a.example/a.png",
            )]],
            vec![b],
        ),
        (
            vec![
                vec![(WEB_URL, "https://b.example/b\nhttps://a.example/a.png")],
                vec![file],
            ],
            vec![b, file.1],
        ),
    ] {
        let things: Vec<&[_]> = things.iter().map(Vec::as_slice).collect();
        let expected: String = expected.iter().map(|uri| format!("{uri}\r\n")).collect();
        assert_eq!(dropped(&things), (list.clone(), expected));
    }
    let alone = dropped(&[&[(WEB_URL, a), ("public.png", "pixels")]]);
    assert_eq!(alone, ("image/png".to_owned(), "pixels".to_owned()));
    pb.clearContents();
}
