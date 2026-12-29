//! The MuPDF engine through the engine-neutral interface.

use crate::common;

use std::path::PathBuf;

use prev_pdf::engine::{Document, Engine, Error, LinkTarget};
use prev_pdf::geometry::{PixelRect, Point, Size};
use prev_pdf::mupdf_engine::MupdfEngine;

fn write_fixture(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open_navigation() -> (tempfile::TempDir, Box<dyn Document>) {
    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "navigation.pdf", &common::navigation_fixture());
    let document = MupdfEngine.open(&path).unwrap();
    (dir, document)
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.5
}

#[test]
fn geometry_outline_links_and_fast_page_sizes() {
    let (_dir, doc) = open_navigation();
    assert!(!doc.needs_password() && doc.page_count().unwrap() == 3);
    let expected_sizes = vec![
        Size::new(612.0, 792.0),
        Size::new(842.0, 595.0),
        Size::new(792.0, 612.0),
    ];
    let slow: Vec<Size> = (0..3).map(|i| doc.page_size(i).unwrap()).collect();
    assert_eq!(
        (&slow, doc.page_sizes().unwrap()),
        (&expected_sizes, expected_sizes.clone())
    );
    assert_eq!(doc.page_size(3), Err(Error::PageOutOfRange(3)));
    let labels: Vec<_> = (0..3).map(|i| doc.page_label(i)).collect();
    assert_eq!(
        labels,
        [Some("i".into()), Some("ii".into()), Some("1".into())]
    );
    assert_eq!(doc.title().as_deref(), Some("Engine Fixture"));
    let meta = doc.metadata();
    assert!(
        meta.title == "Engine Fixture" && meta.format.starts_with("PDF") && meta.author.is_empty()
    );

    let outline = doc.outline().unwrap();
    let titles: Vec<_> = outline.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        (titles, outline[0].children[0].title.as_str()),
        (vec!["Chapter One", "Chapter Two"], "Section 1.1")
    );
    assert!(
        matches!(&outline[0].target, Some(LinkTarget::Page { index: 0, point: Some(p) }) if close(p.y, 0.0))
    );
    assert!(matches!(
        outline[1].target,
        Some(LinkTarget::Page {
            index: 1,
            point: None
        })
    ));
    assert!(matches!(
        outline[0].children[0].target,
        Some(LinkTarget::Page { index: 2, .. })
    ));

    let links = doc.links(0).unwrap();
    assert_eq!(links.len(), 2);
    let internal = links
        .iter()
        .find(|l| matches!(l.target, LinkTarget::Page { .. }))
        .unwrap();
    assert!(close(internal.bounds.y0, 72.0) && close(internal.bounds.y1, 102.0));
    assert!(
        matches!(internal.target, LinkTarget::Page { index: 1, point: Some(Point { y, .. }) } if close(y, 195.0))
    );
    assert!(
        links
            .iter()
            .any(|l| l.target == LinkTarget::Uri("https://example.org/".into()))
    );
    assert!(doc.links(1).unwrap().is_empty());

    if let Some(corpus) = std::env::var_os("PREV_CORPUS").map(PathBuf::from) {
        for entry in std::fs::read_dir(corpus).unwrap() {
            let path = entry.unwrap().path();
            let doc = MupdfEngine.open(&path).unwrap();
            for (index, size) in doc.page_sizes().unwrap().iter().enumerate() {
                let loaded = doc.page_size(index).unwrap();
                assert!(
                    (size.width - loaded.width).abs() < 0.5
                        && (size.height - loaded.height).abs() < 0.5
                );
            }
        }
    }
}

#[test]
fn tiles_text_rotation_encryption_and_open_errors() {
    let (_dir, doc) = open_navigation();
    let page = doc.display(0).unwrap();
    let full = page
        .render(
            2.0,
            PixelRect {
                x: 0,
                y: 0,
                width: 1224,
                height: 1584,
            },
        )
        .unwrap();
    assert_eq!((full.width, full.height), (1224, 1584));
    assert_eq!(&full.pixels[..4], &[255, 255, 255, 255]);
    assert!(
        full.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] < 100)
            .count()
            > 1000
    );
    let tile_area = PixelRect {
        x: 128,
        y: 160,
        width: 256,
        height: 128,
    };
    let tile = page.render(2.0, tile_area).unwrap();
    for row in 0..tile.height as usize {
        let start = ((tile_area.y as usize + row) * 1224 + tile_area.x as usize) * 4;
        assert_eq!(
            &tile.pixels[row * 256 * 4..(row + 1) * 256 * 4],
            &full.pixels[start..start + 256 * 4]
        );
    }

    let text = page.text().unwrap();
    assert_eq!(text.lines.len(), 2);
    assert_eq!(
        text.text(text.select_all().unwrap()),
        "Hello world\nSecond line here"
    );
    let (l0, l1) = (text.lines[0].bounds, text.lines[1].bounds);
    let sel = text
        .select(
            Point::new(l0.x1 - 10.0, l0.center().y),
            Point::new(l1.x0 + 1.0, l1.center().y),
        )
        .unwrap();
    assert_eq!(text.text(sel), "d\n");
    let hits = page.search("WORLD").unwrap();
    assert!(hits.len() == 1 && l0.contains(hits[0].bounds().center()));
    assert!(page.search("missing").unwrap().is_empty() && page.search("  ").unwrap().is_empty());

    let rot = doc.display(2).unwrap();
    assert_eq!(rot.size(), Size::new(792.0, 612.0));
    let b = rot.text().unwrap().lines[0].bounds;
    assert!(b.x0 >= 0.0 && b.x1 <= 792.0 && b.y0 >= 0.0 && b.y1 <= 612.0);

    // Encrypted & unreadable documents.
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut opts = PdfWriteOptions::default();
    opts.set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut enc_bytes = Vec::new();
    source.write_to_with_options(&mut enc_bytes, opts).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut locked = MupdfEngine
        .open(&write_fixture(&dir, "locked.pdf", &enc_bytes))
        .unwrap();
    assert!(
        locked.needs_password() && !locked.authenticate("wrong") && locked.authenticate("secret")
    );
    assert_eq!(locked.page_count().unwrap(), 3);
    assert!(matches!(
        MupdfEngine.open(&dir.path().join("missing.pdf")),
        Err(Error::Open(_))
    ));
    assert!(
        MupdfEngine
            .open(&write_fixture(&dir, "garbage.pdf", b"this is not a pdf"))
            .is_err()
    );
}

fn contents_fixture(cue: bool, link_count: usize, embedded: bool) -> Vec<u8> {
    use std::fmt::Write as _;
    let extra = if embedded {
        " /Outlines 14 0 R /Dests << /chapter [6 0 R /FitV 70] >>"
    } else {
        ""
    };
    let annotations = (10..10 + link_count)
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut contents = if cue {
        "BT /F1 22 Tf 50 740 Td (Table of Contents) Tj ET\n".to_owned()
    } else {
        String::new()
    };
    let headings = [
        "1. Islands",
        "2. Estuaries",
        "3. Tide pools",
        "4. Open coast",
    ];
    let mut links = Vec::new();
    for (row, heading) in headings.iter().enumerate() {
        let y = 700 - row * 28;
        writeln!(
            contents,
            "BT /F1 13 Tf 60 {y} Td ({heading} ........) Tj 360 0 Td ({}) Tj ET",
            row + 2
        )
        .unwrap();
        links.push(
            format!(
                "<< /Type /Annot /Subtype /Link /Rect [414 {} 437 {}] /Dest [{} 0 R /Fit] >>",
                y - 3,
                y + 13,
                row + 4
            )
            .into_bytes(),
        );
    }
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{extra} >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] /Count 5 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 8 0 R /Resources << /Font << /F1 9 0 R >> >> /Annots [{annotations}] >>").into_bytes(),
    ];
    objects.extend(
        (0..4).map(|_| b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec()),
    );
    objects.push(common::stream_object("", contents.as_bytes()));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.extend(links);
    objects.push(b"<< /Type /Outlines /First 15 0 R /Last 15 0 R /Count 1 >>".to_vec());
    objects.push(b"<< /Title (Embedded chapter) /Parent 14 0 R /Dest /chapter >>".to_vec());
    common::assemble_pdf(&objects)
}

#[test]
fn linked_contents_labels_and_embedded_named_destination_precedence() {
    let dir = tempfile::tempdir().unwrap();
    let titles = [
        "1. Islands",
        "2. Estuaries",
        "3. Tide pools",
        "4. Open coast",
    ];
    for (cue, links, expected) in [(true, 3, 3), (false, 3, 0), (false, 4, 4)] {
        let doc = MupdfEngine
            .open(&write_fixture(
                &dir,
                "contents.pdf",
                &contents_fixture(cue, links, false),
            ))
            .unwrap();
        assert_eq!(doc.links(0).unwrap().len(), links);
        let outline = doc.outline().unwrap();
        assert_eq!(outline.len(), expected);
        for (row, item) in outline.iter().enumerate() {
            assert_eq!(item.title, titles[row]);
            assert_eq!(
                item.target,
                Some(LinkTarget::Page {
                    index: row + 1,
                    point: None
                })
            );
        }
    }
    let named = MupdfEngine
        .open(&write_fixture(
            &dir,
            "named.pdf",
            &contents_fixture(true, 4, true),
        ))
        .unwrap()
        .outline()
        .unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].title, "Embedded chapter");
    assert_eq!(
        named[0].target,
        Some(LinkTarget::Page {
            index: 3,
            point: None
        })
    );
}

/// The window asks for the contents before its first page.
#[test]
fn the_first_page_and_other_requests_go_before_the_search_for_contents() {
    use futures::executor::block_on;
    use prev_pdf::worker::{DocumentHandle, PageEdit, RenameMove, flatten};
    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "contents.pdf", &contents_fixture(true, 4, false));
    let expected = MupdfEngine.open(&path).unwrap().outline().unwrap();
    assert_eq!(expected.len(), 4);
    let (handle, opened) = DocumentHandle::open(std::sync::Arc::new(MupdfEngine), path);
    flatten(block_on(opened)).unwrap();

    let mut contents = handle.outline();
    let page = handle.display(0);
    // Holds the document's thread right behind the page.
    let (held, holding) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let hold = handle.rename(Box::new(move |_, _| {
        held.send(()).unwrap();
        let _ = wait.recv();
        RenameMove::Refused(String::new())
    }));
    assert!(flatten(block_on(page)).is_ok());
    holding.recv().unwrap();
    assert!(
        matches!(contents.try_recv(), Ok(None)),
        "the contents came first"
    );
    release.send(()).unwrap();
    let _ = block_on(hold);
    assert_eq!(flatten(block_on(contents)).unwrap(), expected);

    // Asked for before a page goes: what comes is true of the pages left.
    let contents = handle.outline();
    let gone = handle.pages(PageEdit::Remove(vec![0]));
    assert!(flatten(block_on(gone)).is_ok());
    assert!(flatten(block_on(contents)).unwrap().is_empty());
}

/// Older papers write Greek and maths in Symbol without putting the font in
/// the file. A box in place of each missing letter would always look the same.
#[test]
fn symbols_from_a_font_the_file_leaves_out_are_drawn() {
    let drawn = |font: &str, code: u8| {
        let text = format!("BT /F1 60 Tf 20 25 Td <{code:02x}> Tj ET");
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
            common::stream_object("", text.as_bytes()),
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} >>").into_bytes(),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = write_fixture(&dir, "symbol.pdf", &common::assemble_pdf(&objects));
        let doc = MupdfEngine.open(&path).unwrap();
        let page = PixelRect {
            x: 0,
            y: 0,
            width: 90,
            height: 90,
        };
        doc.display(0).unwrap().render(1., page).unwrap().pixels
    };
    // Alpha, beta, infinity and the root sign.
    let symbols = [b'a', b'b', 0xa5, 0xd6].map(|code| drawn("Symbol", code));
    for (at, symbol) in symbols.iter().enumerate() {
        assert!(symbol.iter().any(|&part| part < 64), "{at} is blank");
        assert!(!symbols[..at].contains(symbol), "{at} is a box");
    }
    assert_ne!(symbols[0], drawn("Helvetica", b'a'));
}

/// MuPDF ends the whole program when something fails where nothing catches
/// it, as closing a drawing left between a clip and its end once did.
#[test]
fn a_drawing_that_stops_halfway_does_not_end_the_program() {
    let area = mupdf::Rect::new(0., 0., 20., 20.);
    let paper =
        mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), 20, 20, false).unwrap();
    let mut path = mupdf::Path::new().unwrap();
    path.rect(5., 5., 15., 15.).unwrap();
    for finish in [false, true] {
        for device in [
            mupdf::Device::from_pixmap(&paper).unwrap(),
            mupdf::Device::recording(area).unwrap(),
        ] {
            device
                .clip_path(&path, false, &mupdf::Matrix::IDENTITY)
                .unwrap();
            if finish {
                device.pop_clip().unwrap();
            }
            drop(device);
        }
    }
}

/// One bookmark or link with a mistake in it takes nothing else with it.
#[test]
fn bookmarks_and_links_that_lead_nowhere_leave_the_others_working() {
    let item = |next: &str, rest: &str| format!("<< /Parent 4 0 R {next} {rest} >>").into_bytes();
    let link = |rest: &str| format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] {rest} >>");
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 9 0 R] /Count 2 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] /Annots [{} {} {} {}] >>",
            link("/Dest [77 0 R /Fit]"),
            link("/Dest (nowhere)"),
            link("/A << /S /GoTo /D [(what) 7] >>"),
            link("/Dest [9 0 R /Fit]"),
        )
        .into_bytes(),
        b"<< /Type /Outlines /First 5 0 R /Last 10 0 R /Count 5 >>".to_vec(),
        item("/Next 6 0 R", "/Dest [9 0 R /Fit]"),
        item("/Next 7 0 R", "/Title (Gone) /Dest [77 0 R /Fit]"),
        item("/Next 8 0 R", "/Title (Odd) /Dest (nowhere)"),
        item("/Next 10 0 R", "/Title (Last) /Dest [9 0 R /Fit]"),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] >>".to_vec(),
        item("", "/Title (Past) /Dest [9999 /Fit]"),
    ]);
    let doc = MupdfEngine.open_bytes(&bytes).unwrap();
    let second = |target: &LinkTarget| matches!(target, LinkTarget::Page { index: 1, .. });
    let outline = doc.outline().unwrap();
    let titles: Vec<_> = outline.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["", "Gone", "Odd", "Last", "Past"]);
    assert!(outline[0].target.as_ref().is_some_and(second));
    assert!(outline[3].target.as_ref().is_some_and(second));
    assert!(!outline[1].target.as_ref().is_some_and(second));
    assert!(outline[4].target.as_ref().is_some_and(second));
    let links = doc.links(0).unwrap();
    assert!(second(&links.last().unwrap().target));
    assert_eq!(links.iter().filter(|link| second(&link.target)).count(), 1);
}
