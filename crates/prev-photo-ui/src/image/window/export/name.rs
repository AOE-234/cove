//! The name Export suggests. A marked copy takes " (Marked Up)", so saving it
//! never asks to replace the original.
use super::*;

pub(super) fn marked_up(original: &Path) -> PathBuf {
    let mut name = original.file_stem().unwrap_or_default().to_owned();
    name.push(" (Marked Up)");
    if let Some(ext) = original.extension() {
        name.push(".");
        name.push(ext);
    }
    original.with_file_name(name)
}

impl ImageWindow {
    pub(super) fn suggested_name(&self) -> String {
        let mut path = self.items[self.current].path.clone();
        if self.markup().is_some_and(Markup::has_content) {
            path = marked_up(&path);
        }
        let Some(choice) = &self.export_choice else {
            return editor::export_name(&path, "png");
        };
        if !self.is_svg() {
            return editor::export_name(&path, &choice.format);
        }
        let side = |typed: &String| typed.parse::<u32>().ok();
        let custom = (choice.size == "custom")
            .then(|| side(&choice.custom_width).zip(side(&choice.custom_height)))
            .flatten();
        editor::svg_export_name(&path, &choice.format, &choice.size, custom)
    }
}

#[test]
fn a_marked_copy_is_never_offered_the_original_name() {
    let marked = |name: &str| marked_up(Path::new(name));
    assert_eq!(
        editor::export_name(&marked("/p/Bell - Lab 4.jpg"), "jpeg"),
        "Bell - Lab 4 (Marked Up).jpg"
    );
    assert_eq!(
        editor::export_name(&marked("/p/IMG_1.HEIC"), "png"),
        "IMG_1 (Marked Up).png"
    );
}
