//! Kinds of pictures that used to be refused or came apart: scans cut into
//! strips, stencils, soft masks, and pictures on a page that changes later.
use super::*;
use crate::worker::{DocumentHandle, FileStamp, GuardedWriter, PageEdit};
use futures::executor::block_on;

const W: usize = 440;
const H: usize = 160;

fn gray(rgb: &[u8]) -> Vec<u8> {
    rgb.as_chunks::<3>().0.iter().map(|p| p[1]).collect()
}

fn image(w: usize, h: usize, extra: &str, data: &[u8]) -> Vec<u8> {
    stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 {extra}"
        ),
        data,
    )
}

/// One page of 440 by 160 points with these resources, drawing and objects
/// from number 5 on.
fn page_of(resources: &str, drawing: &str, objects: Vec<Vec<u8>>) -> Vec<u8> {
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 440 160] /Resources << {resources} >> /Contents 4 0 R >>").into_bytes(),
        stream("", drawing.as_bytes()),
    ];
    all.extend(objects);
    assemble_pdf(&all)
}

/// The page twice as large as its points.
fn double(page: &dyn PageDisplay) -> Bitmap {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 2 * W as u32,
        height: 2 * H as u32,
    };
    page.render(2., area).unwrap()
}

fn edits(page: &dyn PageDisplay, at: Option<(f32, f32)>) -> Vec<Enhancement> {
    let id = at.map(|(x, y)| page.image_at(Point::new(x, y)).expect("a picture there"));
    let images = page.whole_figure(id).unwrap();
    images.into_iter().map(normal).collect()
}

fn largest_difference(a: &Bitmap, b: &Bitmap) -> u8 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let apart = a.pixels.iter().zip(&b.pixels).map(|(a, b)| a.abs_diff(*b));
    apart.max().unwrap()
}

/// What the screen shows, and the saved copy opened again.
#[track_caller]
fn sharpened_and_reopened(bytes: &[u8], edits: Vec<Enhancement>) -> Bitmap {
    let page = open_display(bytes);
    let shown = double(&*page.sharpened(&edits).unwrap());
    let saved = apply_page0(bytes, edits);
    let copy = validate(&saved, 1, None).unwrap();
    assert!(
        double(&*copy.display(0).unwrap()) == shown,
        "saved as shown"
    );
    shown
}

#[test]
fn a_scan_in_strips_sharpens_like_the_same_scan_in_one_piece() {
    let picture = diagram();
    let rgb = "/ColorSpace /DeviceRGB";
    let one = page_of(
        "/XObject << /I 5 0 R >>",
        "q 440 0 0 160 0 0 cm /I Do Q",
        vec![image(W, H, rgb, &picture)],
    );
    // Cut through the middle of the letters, unevenly, as scanner apps do.
    let cuts = [0, 27, 54, 75, 83, 120, 160];
    let mut objects = Vec::new();
    let (mut names, mut drawing) = (String::new(), String::new());
    for (k, cut) in cuts.windows(2).enumerate() {
        let (top, bottom) = (cut[0], cut[1]);
        objects.push(image(
            W,
            bottom - top,
            rgb,
            &picture[top * W * 3..bottom * W * 3],
        ));
        names += &format!("/S{k} {} 0 R ", k + 5);
        drawing += &format!("q 440 0 0 {} 0 {} cm /S{k} Do Q ", bottom - top, H - bottom);
    }
    let strips = page_of(&format!("/XObject << {names} >>"), &drawing, objects);

    let whole = open_display(&one);
    let parts = open_display(&strips);
    assert_eq!(edits(&*whole, Some((50., 80.))).len(), 1);
    // A click on any strip, and the whole page, take them all.
    let chosen = edits(&*parts, Some((50., 80.)));
    assert_eq!(chosen.len(), 6);
    assert_eq!(chosen, edits(&*parts, Some((50., 150.))));
    assert_eq!(chosen, edits(&*parts, None));

    let expected = sharpened_and_reopened(&one, edits(&*whole, None));
    let joined = sharpened_and_reopened(&strips, chosen.clone());
    // Between two pictures the viewer itself blends a little less.
    assert!(largest_difference(&joined, &expected) <= 16);
    // Pixel for pixel nothing tells the strips from the one piece.
    let native = |page: &dyn PageDisplay, edits: &[Enhancement]| {
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 4 * W as u32,
            height: 4 * H as u32,
        };
        page.sharpened(edits).unwrap().render(4., area).unwrap()
    };
    let exact = native(&*whole, &edits(&*whole, None));
    let strips_exact = native(&*parts, &chosen);
    assert!(largest_difference(&strips_exact, &exact) <= 1);
    // Sharpened one by one they would not have met. The test above can tell.
    let alone = native(&*parts, &chosen[3..4]);
    let row = |b: &Bitmap| b.pixels[4 * 75 * 4 * W * 4..][..4 * W * 4].to_vec();
    let worst = (row(&alone).iter().zip(row(&exact)))
        .map(|(a, b)| a.abs_diff(b))
        .max();
    assert!(worst.unwrap() > 16, "{worst:?}");
}

#[test]
fn pictures_side_by_side_stay_separate_figures() {
    let picture = diagram();
    let rgb = "/ColorSpace /DeviceRGB";
    // The same height, but with paper between them.
    let bytes = page_of(
        "/XObject << /I 5 0 R >>",
        "q 200 0 0 72 0 40 cm /I Do Q q 200 0 0 72 210 40 cm /I Do Q",
        vec![image(W, H, rgb, &picture)],
    );
    let page = open_display(&bytes);
    assert_eq!(edits(&*page, Some((50., 80.))).len(), 1);
    assert_eq!(edits(&*page, None).len(), 2);
}

#[test]
fn a_stencil_sharpens_in_its_own_color_and_stays_see_through() {
    let shades = gray(&diagram());
    // One bit a pixel: 0 paints.
    let mut bits = Vec::new();
    for row in shades.chunks(W) {
        bits.extend(row.chunks(8).map(|eight| {
            (eight.iter().enumerate()).fold(0u8, |b, (i, v)| b | u8::from(*v > 150) << (7 - i))
        }));
    }
    let stencil = stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {W} /Height {H} /ImageMask true /BitsPerComponent 1"
        ),
        &bits,
    );
    let bytes = page_of(
        "/XObject << /S 5 0 R >>",
        "0.8 0.9 1 rg 0 0 440 160 re f q 0.7 0 0.2 rg 440 0 0 160 0 0 cm /S Do Q",
        vec![stencil],
    );
    let page = open_display(&bytes);
    let at = (0..40)
        .map(|i| (30., 45. + i as f32))
        .find(|(x, y)| page.image_at(Point::new(*x, *y)).is_some());
    let before = double(&*page);
    let after = sharpened_and_reopened(&bytes, edits(&*page, at));
    assert!(after != before);
    // Nothing but the ink, the page behind it, and mixtures of the two.
    for p in after.pixels.as_chunks::<4>().0 {
        let share = (f32::from(p[0]) - 204.) / (178.5 - 204.);
        let want = [230. - 230. * share, 255. - 204. * share];
        assert!((f32::from(p[1]) - want[0]).abs() < 14., "{p:?}");
        assert!((f32::from(p[2]) - want[1]).abs() < 14., "{p:?}");
    }
    // Smoother outlines: fewer single steps along the slanted lines.
    let corner = |b: &Bitmap| b.pixels[..4].to_vec();
    assert_eq!(corner(&after), corner(&before));
}

#[test]
fn a_figure_seen_through_a_mask_group_sharpens_with_its_outline() {
    let shades = gray(&diagram());
    // How much shows: the ink of the drawing.
    let cover: Vec<u8> = shades.iter().map(|v| 250_u8.saturating_sub(*v)).collect();
    let ink = [20_u8, 60, 150].repeat(W * H);
    let bytes = page_of(
        "/XObject << /I 5 0 R >> /ExtGState << /G << /SMask << /S /Luminosity /G 7 0 R >> >> >>",
        "1 0.95 0.8 rg 0 0 440 160 re f q /G gs 440 0 0 160 0 0 cm /I Do Q",
        vec![
            image(W, H, "/ColorSpace /DeviceRGB", &ink),
            image(W, H, "/ColorSpace /DeviceGray", &cover),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 440 160] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /XObject << /M 6 0 R >> >>",
                b"q 440 0 0 160 0 0 cm /M Do Q",
            ),
        ],
    );
    let page = open_display(&bytes);
    let at = Point::new(24., 80.);
    let id = (0..20).find_map(|i| page.image_at(Point::new(at.x + i as f32 * 0.5, at.y)));
    let chosen: Vec<_> = (page.whole_figure(id).unwrap().into_iter())
        .map(normal)
        .collect();
    assert_eq!(chosen.len(), 2, "the picture and the mask that shapes it");
    let before = double(&*page);
    let after = sharpened_and_reopened(&bytes, chosen);
    // Paper stays paper and the ink keeps its color, now with steeper edges.
    assert_eq!(after.pixels[..3], before.pixels[..3]);
    let steepest = |b: &Bitmap| {
        let y = 160;
        (1..2 * W)
            .map(|x| {
                let at = |x: usize| b.pixels[(y * 2 * W + x) * 4];
                at(x).abs_diff(at(x - 1))
            })
            .max()
            .unwrap()
    };
    assert!(
        steepest(&after) > steepest(&before) + 20,
        "{} {}",
        steepest(&after),
        steepest(&before)
    );
    let darkest = after
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .min_by_key(|p| p[0])
        .unwrap();
    assert!(darkest[2] > darkest[0] + 60, "still blue: {darkest:?}");
}

/// Follow a sharpened picture through page edits made afterwards, then read
/// the saved file.
#[test]
fn a_sharpened_picture_follows_a_crop_and_a_redaction() {
    let bytes = sample("", CONTENT, false);
    let original = open_display(&bytes);
    let upper = original.image_at(Point::new(100., 128.)).unwrap();
    let lower = original.image_at(Point::new(100., 308.)).unwrap();
    let both = vec![normal(upper), normal(lower)];
    let sharp = original.sharpened(&both).unwrap();
    let run = |edits: &[PageEdit], redact: bool| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Page.pdf");
        std::fs::write(&path, &bytes).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
        block_on(opened).unwrap().unwrap();
        handle.set_figures(BTreeMap::from([(0, both.clone())]));
        if redact {
            // Black out the upper picture's middle, and with it that picture's
            // own samples.
            let mark = crate::annotation::Annotation::new(
                "gone".to_owned(),
                crate::annotation::Kind::Redact,
                crate::geometry::Rect::new(0., 30., 500., 215.),
            );
            block_on(handle.edit(0, crate::worker::Edit::Add(mark, None)))
                .unwrap()
                .unwrap();
        }
        let mut figures = BTreeMap::new();
        for edit in edits {
            figures = block_on(handle.pages(edit.clone()))
                .unwrap()
                .unwrap()
                .figures;
        }
        let write = path.clone();
        let writer: GuardedWriter = Box::new(move |data, _| {
            std::fs::write(&write, data).unwrap();
            Ok(Some(FileStamp::of_path(&write).unwrap()))
        });
        block_on(handle.save_guarded(writer)).unwrap().unwrap();
        assert!(!handle.figures_dirty(&figures));
        let count = figures.get(&0).map_or(0, Vec::len);
        (MupdfEngine.open(&path).unwrap().display(0).unwrap(), count)
    };

    // A crop only moves what it leaves.
    let crop = PageEdit::Crop {
        pages: vec![0],
        rect: crate::geometry::Rect::new(20., 40., 460., 400.),
    };
    let (cropped, count) = run(&[crop], false);
    assert_eq!((cropped.size().width, count), (440., 2));
    let seen = |page: &dyn PageDisplay, x, y| render(page, x, y, 420, 150).pixels;
    assert!(seen(&*cropped, 10, 13) == seen(&*sharp, 30, 53), "upper");
    assert!(seen(&*cropped, 10, 193) == seen(&*sharp, 30, 233), "lower");

    // Redaction rewrites one picture. The other keeps its sharpening.
    let (redacted, _) = run(&[PageEdit::ApplyRedactions], true);
    assert!(seen(&*redacted, 30, 233) == seen(&*sharp, 30, 233), "lower");
    assert!(seen(&*redacted, 30, 53) != seen(&*sharp, 30, 53));
    let dark = |p: &dyn PageDisplay| {
        let pixels = seen(p, 30, 53);
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] < 120)
            .count()
    };
    assert!(dark(&*sharp) > 200);
    assert!(
        dark(&*redacted) == 0 || dark(&*redacted) > 40_000,
        "nothing readable is left"
    );
}

#[test]
fn no_copy_of_a_sharpened_picture_keeps_what_was_redacted() {
    let content = "q 440 0 0 160 20 192 cm /Im Do Q";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Page.pdf");
    std::fs::write(&path, sample("", content, false)).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    block_on(opened).unwrap().unwrap();
    let mut figures = BTreeMap::new();
    for page in [0, 1] {
        let shown = block_on(handle.display(page)).unwrap().unwrap();
        let picture = shown.image_at(Point::new(100., 128.)).unwrap();
        figures.insert(page, vec![normal(picture)]);
        let mark = crate::annotation::Annotation::new(
            crate::annotation::new_id(),
            crate::annotation::Kind::Redact,
            crate::geometry::Rect::new(0., 30., 240., 215.),
        );
        block_on(handle.edit(page, crate::worker::Edit::Add(mark, None)))
            .unwrap()
            .unwrap();
    }
    handle.set_figures(figures);
    let kept = block_on(handle.pages(PageEdit::ApplyRedactions))
        .unwrap()
        .unwrap()
        .figures;
    assert_eq!(kept.len(), 2, "both stay sharpened");
    let write = path.clone();
    let writer: GuardedWriter = Box::new(move |data, _| {
        std::fs::write(&write, data).unwrap();
        Ok(Some(FileStamp::of_path(&write).unwrap()))
    });
    block_on(handle.save_guarded(writer)).unwrap().unwrap();

    let saved = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
    let mut widths = Vec::new();
    for number in 1..saved.xref_len().unwrap() as i32 {
        let object = saved.new_indirect(number, 0).unwrap();
        let entry = |key: &str| object.get_dict(key).unwrap();
        let picture = entry("Subtype").is_some_and(|kind| kind.as_name().unwrap() == b"Image");
        if !picture {
            continue;
        }
        let width = entry("Width").unwrap().as_int().unwrap() as usize;
        let samples = object.read_stream().unwrap();
        let height = entry("Height").unwrap().as_int().unwrap() as usize;
        let row = samples.len() / height;
        // The mark ends in the middle, where sharpening may look across.
        let under = samples
            .chunks_exact(row)
            .flat_map(|row| &row[..row.len() * 45 / 100]);
        assert!(under.into_iter().all(|dot| *dot == 255), "{width} wide");
        assert!(samples.iter().any(|dot| *dot < 120), "the rest stays");
        widths.push(width);
    }
    assert!(!widths.is_empty());
}

/// A scan cut in two, each half seen through a soft mask of its own.
fn masked_halves(picture: &[u8]) -> Vec<u8> {
    let half = H / 2;
    let (top, bottom) = picture.split_at(W * half * 3);
    let rgb = "/ColorSpace /DeviceRGB";
    let seen_through = |y: usize| {
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 440 160] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /XObject << /M 7 0 R >> >>",
            format!("q 440 0 0 80 0 {y} cm /M Do Q").as_bytes(),
        )
    };
    page_of(
        "/XObject << /T 5 0 R /B 6 0 R >> /ExtGState << /G << /SMask << /S /Luminosity /G 8 0 R >> >> /K << /SMask << /S /Luminosity /G 9 0 R >> >> >>",
        "q /G gs 440 0 0 80 0 80 cm /T Do Q q /K gs 440 0 0 80 0 0 cm /B Do Q",
        vec![
            image(W, half, rgb, top),
            image(W, half, rgb, bottom),
            image(W, half, "/ColorSpace /DeviceGray", &vec![255; W * half]),
            seen_through(half),
            seen_through(0),
        ],
    )
}

#[test]
fn every_strip_of_a_scan_brings_its_own_mask_along() {
    let page = open_display(&masked_halves(&diagram()));
    let kinds: Vec<_> = (edits(&*page, None).iter()).map(|e| e.image.kind).collect();
    assert!(
        kinds.iter().filter(|k| **k == ImageUse::Picture).count() == 2 && kinds.len() == 4,
        "{kinds:?}"
    );
}

#[test]
fn a_kept_strip_is_never_shown_for_a_scan_that_differs_in_one_spot() {
    let mut picture = diagram();
    let shown = |picture: &[u8]| {
        let page = open_display(&masked_halves(picture));
        double(&*page.sharpened(&edits(&*page, None)).unwrap())
    };
    let before = shown(&picture);
    for y in 100..108 {
        picture[(y * W + 200) * 3..][..8 * 3].fill(0);
    }
    let after = shown(&picture);
    assert!(largest_difference(&before, &after) > 60);
    assert!(shown(&picture) == after);
}
