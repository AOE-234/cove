use super::save_tests::Driver;
use super::*;
use std::time::Duration;

#[test]
fn svg_cutout_survives_jpeg_and_switching_back_to_png() {
    use image_window::Message as Image;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("minus-sign.svg");
    // A white square with a transparent minus sign cut out of its center.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path fill="white" fill-rule="evenodd" d="M0 0h100v100H0z M26 46h48v8H26z"/></svg>"#;
    std::fs::write(&path, svg).unwrap();
    let mut d = Driver::new();
    let opening = d.prev.open_images(vec![(path.clone(), Source::Svg)]);
    d.add(opening);
    let id = *d.prev.windows.keys().next().unwrap();
    assert!(d.run_until(Duration::from_secs(30), |d| {
        d.images(id).is_some_and(|i| i.shown_image().is_some())
    }));
    let doc = d.prev.doc(id);
    let mut center = Vec::new();
    for format in ["jpeg", "png"] {
        let copy = dir.path().join(format!("export.{format}"));
        d.send(Message::Image(doc, Image::Export));
        d.send(Message::Image(doc, Image::ExportFormat(format)));
        d.send(Message::Image(
            doc,
            Image::ExportTarget(Ok(Some((copy.clone(), Vec::new())))),
        ));
        assert!(d.run_until(Duration::from_secs(30), |_| copy.is_file()));
        let image = ::image::open(&copy).unwrap().to_rgba8();
        let pixel = image.get_pixel(image.width() / 2, image.height() / 2).0;
        center.push(pixel);
    }
    assert_eq!(std::fs::read(path).unwrap(), svg);
    assert!(
        center[0][0] < 40 && center[1][3] == 0,
        "minus sign must remain visible in JPEG and transparent in PNG"
    );
}
