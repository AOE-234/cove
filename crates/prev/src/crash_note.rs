//! A private note on this Mac of why Cove crashed: when, which build, which
//! thread, where in the source and what Rust said. Never a path, a file name
//! or anything from a document, and never sent anywhere.
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "crash-notes.txt";
/// Notes kept from earlier runs, and the most one run may add.
const KEPT: usize = 8;

/// Adds a line to the notes in `directory` for each panic from here on.
/// What happens after a panic stays exactly as it was.
pub fn start(directory: &Path) {
    let Ok(file) = prev_store::private_log::open(&directory.join(FILE), KEPT) else {
        return;
    };
    let earlier = std::panic::take_hook();
    let written = AtomicUsize::new(0);
    std::panic::set_hook(Box::new(move |panic| {
        // A damaged picture the photo reader gives up on is no crash.
        if prev_image::guard::catches() {
            return earlier(panic);
        }
        if written.fetch_add(1, Ordering::Relaxed) < KEPT {
            // It can run inside a Mac callback or on a thread out of memory:
            // no lock, no allocation, one write, and failure is ignored.
            let mut line = [0; 512];
            let length = compose(&mut line, panic);
            let _ = (&file).write_all(&line[..length]);
        }
        earlier(panic);
    }));
}

fn compose(line: &mut [u8; 512], panic: &std::panic::PanicHookInfo<'_>) -> usize {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let thread = std::thread::current();
    let (file, row, column) = panic.location().map_or(("?", 0, 0), |at| {
        let name = at.file().rsplit('/').next().unwrap_or("?");
        (name, at.line(), at.column())
    });
    // The last byte stays free for the line's end.
    let mut text = Cursor::new(&mut line[..511]);
    let _ = write!(
        text,
        "unix {seconds} | Cove {} ({}) | thread {} | {file}:{row}:{column} | {}",
        prev_app::VERSION,
        prev_app::COMMIT,
        thread.name().unwrap_or("unnamed"),
        message(panic.payload()),
    );
    let length = text.position() as usize;
    for byte in &mut line[..length] {
        if *byte == b'\n' {
            *byte = b' ';
        }
    }
    line[length] = b'\n';
    length + 1
}

/// Words written in the source are safe. Words put together while running can
/// quote a document or a file name, so only Rust's own are kept, up to where
/// they start quoting.
fn message(payload: &dyn std::any::Any) -> &str {
    const RESULT: &str = "called `Result::unwrap()` on an `Err` value";
    const RUST: [&str; 7] = [
        "index out of bounds: the len is ",
        "range start index ",
        "range end index ",
        "slice index starts at ",
        "byte index ",
        "start byte index ",
        "end byte index ",
    ];
    if let Some(words) = payload.downcast_ref::<&'static str>() {
        return words;
    }
    let words = payload.downcast_ref::<String>().map_or("", String::as_str);
    if words.starts_with(RESULT) {
        RESULT
    } else if RUST.iter().any(|start| words.starts_with(start)) {
        let quotes = |c| matches!(c, '`' | '\'' | '"' | ';');
        words.split(quotes).next().unwrap_or_default()
    } else {
        "(message left out: it could quote a document)"
    }
}
