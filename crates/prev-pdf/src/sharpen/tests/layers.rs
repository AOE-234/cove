use super::*;
use crate::annotation::{Annotation, Kind};
use crate::geometry::Rect;
use crate::worker::{DocumentHandle, Edit, FileStamp, flatten};
use futures::executor::block_on;

fn layered(settings: &str) -> Vec<u8> {
    let picture = format!(
        "/Type /XObject /Subtype /Image /Width 440 /Height 160 /ColorSpace /DeviceRGB {}",
        "/BitsPerComponent 8"
    );
    assemble_pdf(&[
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] /D << {settings} >> >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 400] /Contents 4 0 R \
/Resources << /XObject << /Im 5 0 R >> /Properties << /Key 6 0 R >> >> >>"
            .to_vec(),
        stream(
            "",
            b"/OC /Key BDC q 440 0 0 160 20 192 cm /Im Do Q EMC q 440 0 0 160 20 12 cm /Im Do Q",
        ),
        stream(&picture, &diagram()),
        b"<< /Type /OCG /Name (Answer key) >>".to_vec(),
    ])
}

fn opened(bytes: &[u8]) -> (tempfile::TempDir, DocumentHandle, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layers.pdf");
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    flatten(block_on(opened)).unwrap();
    (dir, handle, path)
}

fn save(handle: &DocumentHandle, path: &std::path::Path) -> crate::engine::Result<()> {
    let file = path.to_owned();
    flatten(block_on(handle.save_guarded(Box::new(move |bytes, _| {
        std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
        Ok(FileStamp::of_path(&file).ok())
    }))))
}

#[test]
fn a_picture_that_cannot_be_told_apart_is_refused_and_stops_no_grade() {
    let sharpened = |settings: &str| {
        let page = MupdfEngine
            .open_bytes(&layered(settings))
            .unwrap()
            .display(0)
            .unwrap();
        let image = page.image_at(Point::new(100., 300.)).unwrap();
        (page.sharpened(&[normal(image)]).map(drop), image)
    };
    assert!(sharpened("").0.is_ok());
    let (refused, image) = sharpened("/OFF [6 0 R]");
    let (_dir, handle, path) = opened(&layered("/OFF [6 0 R]"));
    handle.set_figures(BTreeMap::from([(0, vec![normal(image)])]));
    let mut grades = Vec::new();
    for grade in ["91", "92"] {
        let mut note = Annotation::new(grade, Kind::Note, Rect::new(10., 10., 34., 34.));
        note.contents = grade.into();
        flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
        assert!(matches!(save(&handle, &path), Err(Error::Engine(_))));
        grades.push(grade.to_owned());
        let saved = MupdfEngine.open(&path).unwrap();
        let notes = saved.annotations(0).unwrap();
        let words: Vec<String> = notes.into_iter().map(|note| note.contents).collect();
        assert_eq!(words, grades);
    }
    handle.set_figures(BTreeMap::new());
    save(&handle, &path).unwrap();
    assert!(refused.is_err());
}

#[test]
fn a_mark_without_a_name_does_not_stop_a_sharpened_printout() {
    let bytes = sample("", CONTENT, false);
    let name = b"/NM (a1)";
    let at = bytes
        .windows(name.len())
        .position(|word| word == name)
        .unwrap();
    let mut unnamed = bytes;
    unnamed[at..at + name.len()].fill(b' ');
    let (_dir, handle, _) = opened(&unnamed);
    let page = flatten(block_on(handle.display(0))).unwrap();
    let image = page.image_at(Point::new(100., 128.)).unwrap();
    handle.set_figures(BTreeMap::from([(0, vec![normal(image)])]));
    let printed = flatten(block_on(handle.print_copy())).unwrap();
    let printed = MupdfEngine.open_bytes(&printed).unwrap();
    assert_eq!(printed.annotations(0).unwrap()[0].contents, "Grade A");
}
