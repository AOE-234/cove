use super::*;

#[test]
fn pictures_are_still_drawable_after_outside_changes() {
    let dir = tempfile::tempdir().unwrap();
    for source in [Source::Svg, Source::Raster(ImageFormat::Png)] {
        for change in ["replace", "shorten", "delete"] {
            let path = dir.path().join("test.png");
            if matches!(source, Source::Svg) {
                std::fs::write(&path, br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="red"/></svg>"#).unwrap();
            } else {
                image::RgbaImage::from_pixel(16, 8, image::Rgba([255, 0, 0, 255]))
                    .save(&path)
                    .unwrap();
            }
            let loaded = load(&path, source).unwrap();
            match change {
                "replace" => prev_store::atomic::write(&path, b"other file").unwrap(),
                "shorten" => std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(0)
                    .unwrap(),
                _ => std::fs::remove_file(&path).unwrap(),
            }
            assert!(
                loaded
                    .session_identity()
                    .unwrap()
                    .require_at(&path)
                    .is_err()
            );
            let pixels = match loaded.svg {
                Some(svg) => svg.render(2.).unwrap().pixels,
                None => loaded.full.unwrap().to_vec(),
            };
            let count = if matches!(source, Source::Svg) {
                32 * 16
            } else {
                16 * 8
            };
            assert_eq!(pixels.len(), count * 4);
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&rgba| rgba == [255, 0, 0, 255])
            );
            assert!(load(&path, source).is_err());
        }
    }
}
