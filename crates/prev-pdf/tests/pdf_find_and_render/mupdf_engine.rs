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
fn page_geometry_labels_and_title() {
    let (_dir, document) = open_navigation();
    assert!(!document.needs_password());
    assert_eq!(document.page_count().unwrap(), 3);
    assert_eq!(document.page_size(0).unwrap(), Size::new(612.0, 792.0));
    assert_eq!(document.page_size(1).unwrap(), Size::new(842.0, 595.0));
    assert_eq!(
        document.page_size(2).unwrap(),
        Size::new(792.0, 612.0),
        "rotation applied"
    );
    let labels: Vec<_> = (0..3).map(|index| document.page_label(index)).collect();
    assert_eq!(
        labels,
        [Some("i".into()), Some("ii".into()), Some("1".into())]
    );
    assert_eq!(document.title().as_deref(), Some("Engine Fixture"));
    assert_eq!(document.page_size(3), Err(Error::PageOutOfRange(3)));
    let metadata = document.metadata();
    assert_eq!(metadata.title, "Engine Fixture");
    assert!(metadata.format.starts_with("PDF"), "{metadata:?}");
    assert!(metadata.author.is_empty());
}

#[test]
fn outline_with_targets() {
    let (_dir, document) = open_navigation();
    let outline = document.outline().unwrap();
    let titles: Vec<_> = outline.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Chapter One", "Chapter Two"]);
    assert_eq!(outline[0].children[0].title, "Section 1.1");
    match &outline[0].target {
        Some(LinkTarget::Page {
            index: 0,
            point: Some(point),
        }) => assert!(close(point.y, 0.0), "{point:?}"),
        other => panic!("unexpected target {other:?}"),
    }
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
}

#[test]
fn links_in_top_left_page_space() {
    let (_dir, document) = open_navigation();
    let links = document.links(0).unwrap();
    assert_eq!(links.len(), 2);
    let internal = links
        .iter()
        .find(|link| matches!(link.target, LinkTarget::Page { .. }))
        .unwrap();
    assert!(
        close(internal.bounds.y0, 72.0) && close(internal.bounds.y1, 102.0),
        "{:?}",
        internal.bounds
    );
    match internal.target {
        // XYZ top 400 on a 595 point tall page is 195 points from its top.
        LinkTarget::Page {
            index: 1,
            point: Some(Point { y, .. }),
        } => assert!(close(y, 195.0), "y = {y}"),
        ref other => panic!("unexpected target {other:?}"),
    }
    assert!(
        links
            .iter()
            .any(|link| link.target == LinkTarget::Uri("https://example.org/".into()))
    );
    assert!(document.links(1).unwrap().is_empty());
}

#[test]
fn tiles_match_the_full_page_render() {
    let (_dir, document) = open_navigation();
    let page = document.display(0).unwrap();
    let scale = 2.0;
    let full = page
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width: 1224,
                height: 1584,
            },
        )
        .unwrap();
    assert_eq!((full.width, full.height), (1224, 1584));
    assert_eq!(&full.pixels[..4], &[255, 255, 255, 255], "white background");
    let dark = full
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] < 100)
        .count();
    assert!(dark > 1000, "text is drawn ({dark} dark pixels)");

    let tile_area = PixelRect {
        x: 128,
        y: 160,
        width: 256,
        height: 128,
    };
    let tile = page.render(scale, tile_area).unwrap();
    for row in 0..tile.height as usize {
        let tile_row = &tile.pixels[row * 256 * 4..(row + 1) * 256 * 4];
        let full_start = ((tile_area.y as usize + row) * 1224 + tile_area.x as usize) * 4;
        assert_eq!(
            tile_row,
            &full.pixels[full_start..full_start + 256 * 4],
            "row {row}"
        );
    }
}

#[test]
fn text_layout_selection_and_search() {
    let (_dir, document) = open_navigation();
    let page = document.display(0).unwrap();
    let text = page.text().unwrap();
    assert_eq!(text.lines.len(), 2);
    let all = text.select_all().unwrap();
    assert_eq!(text.text(all), "Hello world\nSecond line here");

    let first_line = text.lines[0].bounds;
    let second_line = text.lines[1].bounds;
    let selection = text
        .select(
            Point::new(first_line.x1 - 10.0, first_line.center().y),
            Point::new(second_line.x0 + 1.0, second_line.center().y),
        )
        .unwrap();
    assert_eq!(text.text(selection), "d\n");

    let hits = page.search("WORLD").unwrap();
    assert_eq!(hits.len(), 1);
    let hit = hits[0].bounds();
    assert!(
        first_line.contains(hit.center()),
        "hit {hit:?} inside {first_line:?}"
    );
    assert!(page.search("missing").unwrap().is_empty());
    assert!(page.search("  ").unwrap().is_empty());
}

#[test]
fn rotated_page_text_is_in_rotated_space() {
    let (_dir, document) = open_navigation();
    let page = document.display(2).unwrap();
    assert_eq!(page.size(), Size::new(792.0, 612.0));
    let text = page.text().unwrap();
    let bounds = text.lines[0].bounds;
    assert!(
        bounds.x0 >= 0.0 && bounds.x1 <= 792.0 && bounds.y0 >= 0.0 && bounds.y1 <= 612.0,
        "{bounds:?}"
    );
}

#[test]
fn encrypted_documents_need_a_password() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut bytes = Vec::new();
    source.write_to_with_options(&mut bytes, options).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "locked.pdf", &bytes);
    let mut document = MupdfEngine.open(&path).unwrap();
    assert!(document.needs_password());
    assert!(!document.authenticate("wrong"));
    assert!(document.authenticate("secret"));
    assert_eq!(document.page_count().unwrap(), 3);
}

#[test]
fn unreadable_files_fail_to_open() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        MupdfEngine.open(&dir.path().join("missing.pdf")),
        Err(Error::Open(_))
    ));
    let garbage = write_fixture(&dir, "garbage.pdf", b"this is not a pdf");
    assert!(MupdfEngine.open(&garbage).is_err());
}

#[test]
fn fast_page_sizes_match_loaded_pages() {
    let (_dir, document) = open_navigation();
    let slow: Vec<Size> = (0..3)
        .map(|index| document.page_size(index).unwrap())
        .collect();
    assert_eq!(document.page_sizes().unwrap(), slow);

    // With the render corpus present, check every page of every file too.
    let Some(corpus) = std::env::var_os("PREV_CORPUS").map(PathBuf::from) else {
        return;
    };
    for entry in std::fs::read_dir(corpus).unwrap() {
        let path = entry.unwrap().path();
        let document = MupdfEngine.open(&path).unwrap();
        let fast = document.page_sizes().unwrap();
        for (index, size) in fast.iter().enumerate() {
            let loaded = document.page_size(index).unwrap();
            assert!(
                (size.width - loaded.width).abs() < 0.5
                    && (size.height - loaded.height).abs() < 0.5,
                "{} page {index}: {size:?} vs {loaded:?}",
                path.display()
            );
        }
    }
}

fn contents_fixture(cue: bool, link_count: usize, embedded: bool) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut catalog = String::from("<< /Type /Catalog /Pages 2 0 R");
    if embedded {
        catalog.push_str(" /Outlines 14 0 R /Dests << /chapter [6 0 R /FitV 70] >>");
    }
    catalog.push_str(" >>");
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
        catalog.into_bytes(),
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
fn linked_contents_uses_labels_beside_number_only_links() {
    let dir = tempfile::tempdir().unwrap();
    for (cue, links, expected) in [(true, 3, 3), (false, 3, 0), (false, 4, 4)] {
        let path = write_fixture(&dir, "contents.pdf", &contents_fixture(cue, links, false));
        let document = MupdfEngine.open(&path).unwrap();
        assert_eq!(document.links(0).unwrap().len(), links);
        let outline = document.outline().unwrap();
        assert_eq!(outline.len(), expected);
        let titles = [
            "1. Islands",
            "2. Estuaries",
            "3. Tide pools",
            "4. Open coast",
        ];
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
}

#[test]
fn an_embedded_named_fit_destination_beats_linked_contents() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "named.pdf", &contents_fixture(true, 4, true));
    let document = MupdfEngine.open(&path).unwrap();
    let outline = document.outline().unwrap();
    assert_eq!(outline.len(), 1);
    assert_eq!(outline[0].title, "Embedded chapter");
    assert_eq!(
        outline[0].target,
        Some(LinkTarget::Page {
            index: 3,
            point: None
        })
    );
}
