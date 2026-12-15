use super::*;
use PreviewOpenPolicy::{Everyday, Strict, Strictest};
use prev::preview_helper::{Fingerprint, PreviewOpenPolicy, Snapshot};
const LEVELS: [PreviewOpenPolicy; 3] = [Everyday, Strict, Strictest];
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs,
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
};

fn check(level: PreviewOpenPolicy, path: &Path, chain: bool) -> Snapshot {
    for _ in 0..5 {
        let outside = shared_folders();
        if let Some(snapshot) = level.snapshot(Path::new(PREV), path, chain) {
            return snapshot;
        }
        assert!(
            chain && outside != shared_folders(),
            "snapshot failed without an external directory change"
        );
    }
    panic!("shared temporary ancestors changed throughout the experiment")
}
// Test processes own their fixture directories, but all of them share the
// system temporary directory and its parents. Record that independent variable.
fn shared_folders() -> Vec<Identity> {
    std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .ancestors()
        .map(|p| Identity::of(&fs::symlink_metadata(p).unwrap()))
        .collect()
}

/// The snapshot of `path` is the same after `between` as before it: the
/// same file, the same contents and the same folders, for every folder this
/// test owns. The shared temporary folder and its parents are left out,
/// because any other test making a folder there changes them.
fn unchanged_across(level: PreviewOpenPolicy, path: &Path, mut between: impl FnMut(&Snapshot)) {
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let owned = path
        .parent()
        .unwrap()
        .ancestors()
        .take_while(|p| *p != temp)
        .count();
    assert!(owned >= 1, "the fixture sits in a folder of its own");
    let before = check(level, path, true);
    between(&before);
    let after = check(level, path, true);
    assert_eq!(before.file, after.file, "the same file");
    assert_eq!(before.hash, after.hash, "the same contents");
    assert_eq!(before.folders.len(), after.folders.len(), "the same folder chain");
    assert!(before.folders.len() > owned, "the chain reaches the shared folders");
    assert_eq!(
        before.folders[..owned],
        after.folders[..owned],
        "the test's own folders are unchanged"
    );
}

fn pictured(level: PreviewOpenPolicy, path: &Path) -> (Outcome, Fingerprint) {
    level
        .picture(
            Path::new(PREV),
            path,
            Identity::at(path).unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap()
}

#[test]
fn ordinary_replacement_rewrite_link_and_directory_histories() {
    let _guard = HELPERS.read().unwrap_or_else(|e| e.into_inner());
    for level in LEVELS {
        for change in [
            "ordinary",
            "replace",
            "rewrite",
            "swap",
            "swap back",
            "atomic swap back",
            "link",
            "sibling",
        ] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let a = root.join("class");
            let b = root.join("other");
            let held = root.join("held");
            fs::create_dir(&a).unwrap();
            fs::create_dir(&b).unwrap();
            let path = a.join("student.ppm");
            let other = b.join("student.ppm");
            let red = b"P6\n1 1\n255\n\xff\0\0";
            let blue = b"P6\n1 1\n255\n\0\0\xff";
            fs::write(&path, red).unwrap();
            fs::write(&other, blue).unwrap();
            let old = SystemTime::UNIX_EPOCH + Duration::from_secs(86400);
            let set_mtime = || {
                fs::File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_modified(old)
                    .unwrap()
            };
            set_mtime();
            let (picture, hash) = pictured(level, &path);
            assert!(matches!(picture, Outcome::Picture { .. }));
            if change == "ordinary" {
                unchanged_across(level, &path, |first| {
                    assert_eq!(hash, first.hash);
                    let loaded =
                        prev_image::decode::decode_file(&path, prev_image::ImageFormat::Pnm)
                            .unwrap();
                    assert_eq!(loaded.frames[0].pixels, [255, 0, 0, 255]);
                });
                continue;
            }
            let before = check(level, &path, true);
            assert_eq!(hash, before.hash);
            let atomic = || {
                let (left, right) = (
                    CString::new(a.as_os_str().as_bytes()).unwrap(),
                    CString::new(b.as_os_str().as_bytes()).unwrap(),
                );
                // SAFETY: both are live, NUL-terminated temporary fixture paths.
                #[expect(unsafe_code, reason = "Exercise the real macOS atomic name exchange")]
                let code =
                    unsafe { libc::renamex_np(left.as_ptr(), right.as_ptr(), libc::RENAME_SWAP) };
                assert_eq!(code, 0);
            };
            match change {
                "replace" => fs::rename(&other, &path).unwrap(),
                "rewrite" => {
                    fs::write(&path, blue).unwrap();
                    set_mtime();
                }
                "swap" | "swap back" => {
                    fs::rename(&a, &held).unwrap();
                    fs::rename(&b, &a).unwrap();
                }
                "atomic swap back" => atomic(),
                "link" => {
                    fs::rename(&a, &held).unwrap();
                    std::os::unix::fs::symlink(&b, &a).unwrap();
                }
                "sibling" => fs::write(root.join("other work"), b"x").unwrap(),
                _ => {}
            }
            let loaded =
                prev_image::decode::decode_file(&path, prev_image::ImageFormat::Pnm).unwrap();
            assert_eq!(
                loaded.frames[0].pixels[0] == 255,
                matches!(change, "ordinary" | "sibling"),
                "{change}"
            );
            if change == "swap back" {
                fs::rename(&a, &b).unwrap();
                fs::rename(&held, &a).unwrap();
            }
            if change == "atomic swap back" {
                atomic();
            }
            if change == "link" {
                assert!(level.snapshot(Path::new(PREV), &path, true).is_none());
                continue;
            }
            let after = check(level, &path, true);
            match change {
                "rewrite" => {
                    assert_eq!(before.file.modified, after.file.modified);
                    assert_ne!(before.file.changed, after.file.changed);
                }
                "swap back" | "atomic swap back" | "sibling" => {
                    assert_eq!(before.file, after.file);
                    assert_eq!(before.hash, after.hash);
                    assert_eq!(before.folders[..2] != after.folders[..2], level != Everyday);
                    if level == Everyday {
                        assert_eq!(before, after);
                    }
                }
                _ => assert_ne!(before.file.inode, after.file.inode),
            }
        }
    }
}

/// A temporary writable shared mapping. The file is owned by this test;
/// no live reader or application is driven.
struct Mapping {
    ptr: *mut u8,
    len: usize,
}
#[expect(unsafe_code, reason = "Modify a test-owned file through a writable shared mapping")]
impl Mapping {
    fn new(path: &Path) -> Self {
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        let len = f.metadata().unwrap().len() as usize;
        // SAFETY: len is the nonempty fixture length; Drop releases this mapping.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                f.as_raw_fd(),
                0,
            )
        };
        assert_ne!(ptr, libc::MAP_FAILED);
        Self {
            ptr: ptr.cast(),
            len,
        }
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        assert!(at + bytes.len() <= self.len);
        // SAFETY: bounds checked above; source does not alias this mapping.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(at), bytes.len()) }
    }
}
#[expect(unsafe_code, reason = "Release the test mapping with munmap")]
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is the region returned by mmap, released exactly once.
        unsafe {
            libc::munmap(self.ptr.cast(), self.len);
        }
    }
}

#[test]
fn documented_boundary_an_image_read_during_a_change_restored_before_s2() {
    let _guard = HELPERS.read().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("grade.ppm");
    for level in LEVELS {
        let header = b"P6\n1 1\n255\n";
        let original = [header.as_slice(), &[255, 0, 0]].concat();
        fs::write(&path, &original).unwrap();
        let mut map = Mapping::new(&path);
        map.put(header.len(), &[255, 0, 0]);
        let (pic, hash) = pictured(level, &path);
        assert_eq!(red(&pic), 255);
        unchanged_across(level, &path, |s1| {
            assert_eq!(s1.hash, hash);
            map.put(header.len(), &[0, 0, 255]);
            let opened =
                prev_image::decode::decode_file(&path, prev_image::ImageFormat::Pnm).unwrap();
            map.put(header.len(), &[255, 0, 0]);
            assert_eq!(opened.frames[0].pixels, [0, 0, 255, 255]);
        });
    }
}

#[test]
fn mapped_pdf_changes_persisting_to_each_next_check_have_a_different_digest() {
    use iced::futures::executor::block_on;
    use prev_pdf::{
        geometry::PixelRect,
        worker::{DocumentHandle, Opened},
    };
    let _guard = HELPERS.read().unwrap_or_else(|e| e.into_inner());
    for level in LEVELS {
        for when in ["before click", "before open", "before first draw"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().canonicalize().unwrap().join("student.pdf");
            // Put page content outside the PDF reader's header and trailer buffers.
            let padding = " ".repeat(80_000);
            let stream = format!("{padding}1 0 0 rg 0 0 100 100 re f\n{padding}");
            let objects=["<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 4 0 R >>".into(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream",stream.len())];
            use std::fmt::Write;
            let mut bytes = String::from("%PDF-1.4\n");
            let mut positions = Vec::new();
            for (i, o) in objects.iter().enumerate() {
                positions.push(bytes.len());
                writeln!(bytes, "{} 0 obj\n{o}\nendobj", i + 1).unwrap();
            }
            let xref = bytes.len();
            bytes.push_str("xref\n0 5\n0000000000 65535 f \n");
            for pos in positions {
                writeln!(bytes, "{pos:010} 00000 n ").unwrap();
            }
            writeln!(
                bytes,
                "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
            )
            .unwrap();
            fs::write(&path, &bytes).unwrap();
            let color = bytes.find("1 0 0 rg").unwrap();
            let mut map = Mapping::new(&path);
            map.put(color, b"1 0 0");
            let (pic, hash) = pictured(level, &path);
            assert_eq!(red(&pic), 255);
            assert_eq!(
                hash,
                (level == Strictest).then(|| Sha256::digest(bytes.as_bytes()).into())
            );
            let pictured_id = Identity::at(&path).unwrap();
            if when == "before click" {
                map.put(color, b"0 0 1")
            }
            let s1 = check(level, &path, true);
            assert_eq!(s1.file, pictured_id);
            assert_eq!(
                s1.hash != hash,
                level == Strictest && when == "before click"
            );
            if when == "before open" {
                map.put(color, b"0 0 1")
            }
            let (doc, opened) = DocumentHandle::open(
                std::sync::Arc::new(prev_pdf::mupdf_engine::MupdfEngine),
                path.clone(),
            );
            assert!(matches!(
                block_on(opened).unwrap().unwrap(),
                Opened::Ready(_)
            ));
            let s2 = check(level, &path, true);
            assert_eq!(s1.file, s2.file);
            assert_eq!(
                s1.hash != s2.hash,
                level == Strictest && when == "before open"
            );
            if when == "before first draw" {
                map.put(color, b"0 0 1")
            }
            let pixel = block_on(doc.display(0))
                .unwrap()
                .unwrap()
                .render(
                    1.,
                    PixelRect {
                        x: 50,
                        y: 50,
                        width: 1,
                        height: 1,
                    },
                )
                .unwrap();
            // The open document renders the bytes it already read. The
            // disk digest below still detects a rewrite after opening.
            let expected_pixel = if when == "before first draw" {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(pixel.pixels, expected_pixel, "{level:?}: {when}");
            let s3 = check(level, &path, false);
            assert_eq!(s3.file, s2.file);
            assert_eq!(s3.hash != hash, level == Strictest);
        }
    }
}

#[test]
fn a_large_pdf_keeps_its_picture_without_a_fingerprint_at_every_level() {
    use std::io::{Seek, SeekFrom, Write};
    let _guard = HELPERS.read().unwrap_or_else(|e| e.into_inner());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("large.pdf");
    pdf(&path, 220);
    let bytes = fs::read(&path).unwrap();
    let tail = bytes.windows(9).rposition(|s| s == b"startxref").unwrap();
    let mut file = fs::File::options().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(200_000_000)).unwrap();
    file.write_all(&bytes[tail..]).unwrap();
    drop(file);
    for level in LEVELS {
        let (picture, hash) = pictured(level, &path);
        assert!(red(&picture) > 210);
        assert_eq!(hash, None);
        for chain in [true, false] {
            let snapshot = check(level, &path, chain);
            assert_eq!(snapshot.hash, None);
            assert_eq!(snapshot.file, Identity::at(&path).unwrap());
        }
    }
}
