//! Path operations used by the start window, after the child has installed its
//! read policies and sandbox. No path operation on a recent file is needed
//! in the supervising process.
use super::*;
use sha2::{Digest, Sha256};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;

const INSPECT: &str = "--inspect";
const PICTURE: &str = "--picture";
const CHAIN: &str = "--check-path";
const FILE: &str = "--check-file";
const MAX_SNAPSHOT: usize = 256 * 1024;
/// A metadata batch and a picture can be requested by different workers.
static FILE_HELPER: std::sync::Mutex<()> = std::sync::Mutex::new(());
const BATCH: usize = 50;
const MAX_LINE: usize = 256;
const MAX_INPUT: usize = BATCH * (libc::PATH_MAX as usize + 1) + MAX_LINE;

// Keep student names out of the process list. Darwin paths are arbitrary
// non-NUL bytes, so the private request pipe uses NUL-terminated fields.
fn run_file_job(
    program: &Path,
    mode: &str,
    fields: &[&OsStr],
    cancel: &AtomicBool,
    limit: usize,
) -> Result<Captured, String> {
    // Opening checks must not queue behind a slow periodic row check.
    let _slot = matches!(mode, INSPECT | PICTURE)
        .then(|| FILE_HELPER.lock().unwrap_or_else(|e| e.into_inner()));
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let helper = Helper {
        program: program.into(),
        args: vec![ARG.into(), mode.into()],
    };
    let mut request = Vec::new();
    for field in fields {
        let bytes = field.as_bytes();
        if bytes.contains(&0) || request.len() + bytes.len() + 1 > MAX_INPUT {
            return Err("invalid preview request".into());
        }
        request.extend_from_slice(bytes);
        request.push(0);
    }
    let (input, mut output) = std::io::pipe().map_err(|e| e.to_string())?;
    let writer = std::thread::Builder::new()
        .name("prev-preview-request".into())
        .spawn(move || output.write_all(&request))
        .map_err(|e| e.to_string())?;
    let result = capture(
        &helper,
        Stdio::from(input),
        cancel,
        Instant::now() + TIMEOUT,
        limit,
    );
    // Reaping (or failure to spawn) closes the read end even on timeout.
    let written = writer.join().map_err(|_| "preview input writer stopped")?;
    let reply = result?;
    if matches!(reply.status, Ok(Some(status)) if status.success()) {
        written.map_err(|e| e.to_string())?;
    }
    Ok(reply)
}

/// Check the visible paths in one helper in the ordinary case. If one
/// call stalls, reap that helper, keep its completed records, skip the
/// stalled path and continue in a new helper.
pub fn inspect_paths(
    program: &Path,
    paths: &[PathBuf],
    cancel: &AtomicBool,
) -> Vec<Option<Identity>> {
    let mut result = vec![None; paths.len()];
    let mut offset = 0;
    while offset < paths.len() && !cancel.load(Ordering::Relaxed) {
        let end = paths.len().min(offset + BATCH);
        let fields: Vec<_> = paths[offset..end].iter().map(|p| p.as_os_str()).collect();
        let Ok(reply) = run_file_job(program, INSPECT, &fields, cancel, (end - offset) * MAX_LINE)
        else {
            break;
        };
        let timed_out = reply
            .status
            .as_ref()
            .is_err_and(|reason| reason == TIMEOUT_REASON);
        if !timed_out && !matches!(reply.status, Ok(Some(status)) if status.success()) {
            break;
        }
        let mut completed = 0;
        for record in reply.bytes.split_inclusive(|c| *c == b'\n') {
            if !record.ends_with(b"\n") || record.len() > MAX_LINE || offset + completed == end {
                break;
            }
            let Ok(identity) = serde_json::from_slice(record) else {
                break;
            };
            result[offset + completed] = identity;
            completed += 1;
        }
        offset += completed;
        // Only a timeout has a known blocked path. Policy or protocol
        // failure leaves the rest as tiles without repeatedly relaunching.
        if offset < end {
            if timed_out {
                offset += 1;
            } else {
                break;
            }
        }
    }
    result
}

pub fn picture_at(
    program: &Path,
    path: &Path,
    expected: Identity,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    certified_picture(program, path, expected, cancel).map(|(outcome, _)| outcome)
}

/// Use the build's selected policy for both the picture and its open checks.
pub fn certified_picture(
    program: &Path,
    path: &Path,
    expected: Identity,
    cancel: &AtomicBool,
) -> Result<(Outcome, Fingerprint), String> {
    PREVIEW_OPEN_POLICY.picture(program, path, expected, cancel)
}

impl PreviewOpenPolicy {
    fn wire_name(self) -> &'static str {
        match self {
            Self::Everyday => "everyday",
            Self::Strict => "strict",
            Self::Strictest => "strictest",
        }
    }

    fn from_wire(s: &OsStr) -> Option<Self> {
        [Self::Everyday, Self::Strict, Self::Strictest]
            .into_iter()
            .find(|level| s == OsStr::new(level.wire_name()))
    }

    pub fn picture(
        self,
        program: &Path,
        path: &Path,
        expected: Identity,
        cancel: &AtomicBool,
    ) -> Result<(Outcome, Fingerprint), String> {
        let identity = serde_json::to_string(&expected).map_err(|e| e.to_string())?;
        let reply = run_file_job(
            program,
            PICTURE,
            &[
                OsStr::new(self.wire_name()),
                OsStr::new(&identity),
                path.as_os_str(),
            ],
            cancel,
            MOST_RESULT + 33,
        )?;
        let (hash, frame) = match reply.bytes.split_first() {
            Some((0, frame)) => (None, frame),
            Some((1, rest)) if rest.len() >= 32 => {
                let (digest, frame) = rest.split_at(32);
                (Some(digest.try_into().expect("32-byte digest")), frame)
            }
            _ => (None, &[][..]),
        };
        let outcome = decode_picture(reply.status, frame, &reply.errors)?;
        if matches!(outcome, Outcome::Picture { .. })
            && hash.is_some() != self.fingerprint(expected.len)
        {
            return Err("unexpected picture fingerprint".into());
        }
        Ok((outcome, hash))
    }

    pub fn snapshot(self, program: &Path, path: &Path, chain: bool) -> Option<Snapshot> {
        let mode = if chain { CHAIN } else { FILE };
        let reply = run_file_job(
            program,
            mode,
            &[OsStr::new(self.wire_name()), path.as_os_str()],
            &AtomicBool::new(false),
            MAX_SNAPSHOT,
        )
        .ok()?;
        reply.status.ok()??.success().then_some(())?;
        serde_json::from_slice(&reply.bytes).ok()
    }
}

pub fn snapshot_at(program: &Path, path: &Path, chain: bool) -> Option<Snapshot> {
    PREVIEW_OPEN_POLICY.snapshot(program, path, chain)
}

pub(super) fn serve(args: &[OsString]) -> Option<i32> {
    let mode = args.first()?.to_str()?;
    if !matches!(mode, INSPECT | PICTURE | CHAIN | FILE) {
        return None;
    }
    let mut request = Vec::new();
    if args.len() != 1
        || std::io::stdin()
            .lock()
            .take(MAX_INPUT as u64 + 1)
            .read_to_end(&mut request)
            .is_err()
        || request.len() > MAX_INPUT
        || request.pop() != Some(0)
    {
        return Some(1);
    }
    let fields: Vec<&OsStr> = request.split(|b| *b == 0).map(OsStr::from_bytes).collect();
    match mode {
        INSPECT => {
            let mut out = std::io::stdout().lock();
            for path in fields.iter().take(BATCH).map(Path::new) {
                let id = local_apfs(path)
                    .then(|| std::fs::canonicalize(path).ok())
                    .flatten()
                    .filter(|p| p == path)
                    .and_then(|p| Identity::at(&p));
                if serde_json::to_writer(&mut out, &id).is_err()
                    || out.write_all(b"\n").is_err()
                    || out.flush().is_err()
                {
                    return Some(1);
                }
            }
            Some(0)
        }
        CHAIN | FILE => {
            let [level, path] = fields.as_slice() else {
                return Some(1);
            };
            let value = PreviewOpenPolicy::from_wire(level)
                .and_then(|policy| snapshot(Path::new(path), mode == CHAIN, policy));
            Some(i32::from(
                serde_json::to_writer(std::io::stdout().lock(), &value).is_err(),
            ))
        }
        PICTURE => {
            let result = match fields.as_slice() {
                [level, identity, path] => identity
                    .to_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .and_then(|expected| {
                        render(
                            Path::new(path),
                            expected,
                            PreviewOpenPolicy::from_wire(level)?,
                        )
                    }),
                _ => None,
            };
            let (outcome, hash) = result.unwrap_or((Outcome::Failed, None));
            let mut out = std::io::stdout().lock();
            Some(i32::from(
                out.write_all(&[u8::from(hash.is_some())])
                    .and_then(|()| {
                        out.write_all(hash.as_ref().map_or(&[][..], |digest| &digest[..]))
                    })
                    .and_then(|()| out.write_all(&outcome.encode()))
                    .is_err(),
            ))
        }
        _ => None,
    }
}

// On a remote filesystem the server can maintain its own access time. Only
// read student content on a local APFS volume, where the atime policy has
// been exercised. Check both the path and the descriptor to handle remounts.
fn supported_volume(query: impl FnOnce(*mut libc::statfs) -> c_int) -> bool {
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if query(info.as_mut_ptr()) != 0 {
        return false;
    }
    // SAFETY: a successful statfs/fstatfs initialized this complete structure.
    let info = unsafe { info.assume_init() };
    info.f_flags & libc::MNT_LOCAL as u32 != 0
        && info
            .f_fstypename
            .iter()
            .map(|c| *c as u8)
            .take(5)
            .eq(*b"apfs\0")
}

fn local_apfs(path: &Path) -> bool {
    let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: name is terminated and info points to writable statfs storage.
    supported_volume(|info| unsafe { libc::statfs(name.as_ptr(), info) })
}

/// Open the entire path without following links, and verify the descriptor
/// before reading. All callers are in the sandbox with both read policies set.
fn input(path: &Path) -> Option<(File, Identity)> {
    const O_NOFOLLOW_ANY: i32 = 0x20000000;
    if !path.is_absolute() {
        return None;
    }
    let listed = std::fs::symlink_metadata(path).ok()?;
    if !listed.is_file() || !is_local(&listed) {
        return None;
    }
    let file = File::options()
        .read(true)
        .custom_flags(O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    // SAFETY: file remains open for the duration of fstatfs.
    if !supported_volume(|info| unsafe { libc::fstatfs(file.as_raw_fd(), info) }) {
        return None;
    }
    let m = file.metadata().ok()?;
    (m.is_file() && is_local(&m)).then(|| (file, Identity::of(&m)))
}

fn folders(path: &Path, policy: PreviewOpenPolicy) -> Option<Vec<Identity>> {
    let mut ids = Vec::new();
    for folder in path.parent()?.ancestors() {
        let m = std::fs::symlink_metadata(folder).ok()?;
        if !m.is_dir() {
            return None;
        }
        ids.push(policy.folder(Identity::of(&m)));
    }
    Some(ids)
}

fn snapshot(path: &Path, chain: bool, policy: PreviewOpenPolicy) -> Option<Snapshot> {
    if !local_apfs(path) {
        return None;
    }
    let before = if chain {
        folders(path, policy)?
    } else {
        Vec::new()
    };
    let (file, id) = input(path)?;
    let hash = if policy.fingerprint(id.len) {
        let mut digest = Sha256::new();
        if std::io::copy(&mut (&file).take(id.len + 1), &mut digest).ok()? != id.len {
            return None;
        }
        Some(digest.finalize().into())
    } else {
        None
    };
    if Identity::of(&file.metadata().ok()?) != id
        || Identity::at(path) != Some(id)
        || (chain && folders(path, policy)? != before)
    {
        return None;
    }
    Some(Snapshot {
        file: id,
        hash,
        folders: before,
    })
}

fn render(
    path: &Path,
    expected: Identity,
    policy: PreviewOpenPolicy,
) -> Option<(Outcome, Fingerprint)> {
    if !local_apfs(path) {
        return Some((Outcome::Unsupported, None));
    }
    let (file, id) = input(path)?;
    if id != expected {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let (outcome, hash) = if policy.fingerprint(id.len) {
        render_fingerprinted(&file, id.len, &extension)?
    } else {
        // The PDF engine reads the open descriptor lazily, including for large scans.
        let fd_path = PathBuf::from(format!("/dev/fd/{}", file.as_raw_fd()));
        (render_from(&fd_path, &mut &file, &extension), None)
    };
    (Identity::of(&file.metadata().ok()?) == id && Identity::at(path) == Some(id))
        .then_some((outcome, hash))
}

fn render_fingerprinted(file: &File, len: u64, extension: &str) -> Option<(Outcome, Fingerprint)> {
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != len {
        return None;
    }
    let outcome = match filetype::detect(
        &bytes[..bytes.len().min(filetype::SNIFF_LEN)],
        Some(extension),
    ) {
        Some(FileKind::Pdf) => pdf_bytes(&bytes).unwrap_or(Outcome::Failed),
        Some(FileKind::Image(format)) => image(&bytes, format),
        Some(FileKind::Svg) => svg(&bytes),
        _ if bytes.is_empty() => Outcome::Empty,
        _ => Outcome::Unsupported,
    };
    // Both the decoder and SHA-256 consume the very same private byte buffer.
    Some((outcome, Some(Sha256::digest(&bytes).into())))
}

fn pdf_bytes(bytes: &[u8]) -> Option<Outcome> {
    let doc = mupdf::pdf::PdfDocument::from_bytes(bytes).ok()?;
    if doc.needs_password().ok()? {
        return Some(Outcome::Password);
    }
    let pages = u32::try_from(doc.page_count().ok()?).ok()?;
    if pages == 0 {
        return Some(Outcome::Empty);
    }
    let page = doc.load_page(0).ok()?;
    let bounds = page.bounds().ok()?;
    let (width, height, scale) = fitted(bounds.width(), bounds.height())?;
    // The same fitted crop, white backing and annotations as the reader's
    // PageDisplay::render. Only the helper opens the immutable buffer.
    let mut matrix = mupdf::Matrix::new_translate(-bounds.x0, -bounds.y0);
    matrix.concat(mupdf::Matrix::new_scale(scale, scale));
    let rect = mupdf::IRect {
        x0: 0,
        y0: 0,
        x1: width as i32,
        y1: height as i32,
    };
    let mut pix =
        mupdf::Pixmap::new_with_rect(&mupdf::Colorspace::device_rgb(), rect, false).ok()?;
    pix.clear_with(0xff).ok()?;
    let list = page.to_display_list(true).ok()?;
    {
        let dev = mupdf::Device::from_pixmap(&pix).ok()?;
        list.run(
            &dev,
            &matrix,
            mupdf::Rect::new(0., 0., width as f32, height as f32),
        )
        .ok()?;
    }
    let pixels = pix
        .samples()
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
        .collect();
    Some(picture(width, height, pixels, pages))
}
