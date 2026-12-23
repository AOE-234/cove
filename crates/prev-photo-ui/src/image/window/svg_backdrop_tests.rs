use super::*;

fn opened(dir: &Path, name: &str, svg: &[u8]) -> ImageWindow {
    let path = dir.join(name);
    std::fs::write(&path, svg).unwrap();
    let (mut win, _) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
    let loaded = load(&path, Source::Svg);
    let _ = win.update(Message::Loaded(0, win.items[0].load, loaded));
    win
}

/// Premium C8 decides only the viewer backdrop: a drawing with its own
/// opaque page (even a light one) sits on the window's background, light
/// marks on a clear canvas sit on dark. The ink brightness that export
/// reads to pick a JPEG background stays whole either way.
#[test]
fn own_page_rule_sets_the_viewer_backdrop_and_keeps_brightness_for_export() {
    let dir = tempfile::tempdir().unwrap();
    let cream = opened(
        dir.path(),
        "cream.svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="100" height="100" fill="#faf3e3"/><path d="M10 50 H90" stroke="#3a3a3a" stroke-width="2"/></svg>"##,
    );
    assert_eq!(cream.backdrop(), chrome::Backdrop::Warm);
    let marks = opened(
        dir.path(),
        "marks.svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><circle cx="50" cy="50" r="20" fill="#ffffff"/></svg>"##,
    );
    assert_eq!(marks.backdrop(), chrome::Backdrop::Dark);
    let cutout = opened(
        dir.path(),
        "cutout.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path fill="white" fill-rule="evenodd" d="M0 0h100v100H0z M26 46h48v8H26z"/></svg>"#,
    );
    assert_eq!(cutout.backdrop(), chrome::Backdrop::Warm);
    let image = &cutout.shown().unwrap().image;
    assert!(image.svg_paints_background);
    assert!(image.svg_ink_luminance.is_some_and(|lum| lum > 0.80));
}
