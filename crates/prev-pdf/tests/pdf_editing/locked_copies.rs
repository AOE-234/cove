use std::collections::HashSet;
use std::process::Command;

use prev_pdf::engine::{Engine, ExportOptions};
use prev_pdf::mupdf_engine::MupdfEngine;

use crate::common::navigation_fixture;
use crate::harness::{export_handle, open_handle, page_text};

#[test]
fn only_the_password_opens_a_locked_copy_and_no_two_share_a_lock() {
    let dir = tempfile::tempdir().unwrap();
    let password = "open sesame";
    let mut seen = HashSet::new();
    for name in ["one", "two"] {
        let (handle, _, _) = open_handle(&dir, &format!("{name}.pdf"), &navigation_fixture());
        for turn in 1..=2 {
            let copy = dir.path().join(format!("{name} locked {turn}.pdf"));
            let options = ExportOptions {
                password: Some(password.into()),
                ..Default::default()
            };
            export_handle(&handle, options, &copy);

            let mut locked = MupdfEngine.open(&copy).unwrap();
            assert!(locked.needs_password());
            assert!(!locked.authenticate("") && !locked.authenticate("open sesamf"));
            assert!(locked.authenticate(password));
            assert!(page_text(&*locked.display(0).unwrap()).contains("Hello"));
            let key_with = |password: &str| {
                let shown = Command::new("qpdf")
                    .arg(format!("--password={password}"))
                    .args(["--show-encryption", "--show-encryption-key"])
                    .arg(&copy)
                    .output()
                    .expect("run qpdf");
                let shown = String::from_utf8(shown.stdout).unwrap();
                let key = |line: &str| line.strip_prefix("Encryption key = ").map(str::to_owned);
                shown.lines().find_map(key).unwrap()
            };
            assert_eq!((key_with(""), key_with("open sesamf")), Default::default());
            let key = key_with(password);
            assert_eq!(key.len(), 64);

            let bytes = std::fs::read(&copy).unwrap();
            let file = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
            let trailer = file.trailer().unwrap();
            let lock = trailer.get_dict("Encrypt").unwrap().unwrap();
            let id = trailer.get_dict("ID").unwrap().unwrap();
            let mut parts = vec![
                key.into_bytes(),
                id.get_array(1).unwrap().unwrap().as_bytes().unwrap(),
            ];
            for name in ["U", "O"] {
                let value = lock.get_dict(name).unwrap().unwrap().as_bytes().unwrap();
                assert_eq!(value.len(), 48);
                parts.extend(value[32..].chunks(8).map(<[u8]>::to_vec));
            }
            let start = b"\nstream\n";
            parts.extend(
                bytes
                    .windows(start.len() + 16)
                    .filter(|part| part.starts_with(start))
                    .map(|part| part[start.len()..].to_vec()),
            );
            assert!(parts.len() > 6, "the pages have streams");
            for (at, part) in parts.into_iter().enumerate() {
                assert!(
                    seen.insert(part),
                    "{name} {turn}: part {at} was used before"
                );
            }
        }
    }
}
