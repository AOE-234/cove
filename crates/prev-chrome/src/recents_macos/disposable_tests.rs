use super::is_disposable;
use std::path::Path;

#[test]
fn a_temporary_file_is_left_out_under_either_spelling_of_its_folder() {
    let link = std::env::temp_dir();
    let real = std::fs::canonicalize(&link).unwrap();
    let plain = Path::new("/").join(real.strip_prefix("/private").unwrap_or(&real));
    for folder in [link, real, plain] {
        assert!(
            is_disposable(&folder.join("copy.pdf")),
            "{}",
            folder.display()
        );
    }
    assert!(!is_disposable(Path::new("/Documents/teacher/copy.pdf")));
}
