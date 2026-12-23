//! A disconnected drive must not block the event loop. Use a small, bounded
//! number of workers and stop collecting results at the common deadline.
//! A worker still in a filesystem call cannot publish after that deadline.
use super::*;
use iced::futures::{
    StreamExt,
    channel::mpsc,
    future::{Either, select},
};
use prev_windows::files::cloud_only;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WAIT: Duration = Duration::from_millis(1500);
pub const WORKERS: usize = 8;

fn probe(file: &Reference) -> Option<FileKind> {
    if prev_store::trash::identity(&file.path)? != file.identity {
        return None;
    }
    // Reading any of a file that OneDrive keeps only online downloads it.
    // Its name will do until its tab is shown.
    let kind = if cloud_only(&file.path.metadata().ok()?) {
        tab_open::named::by_name(&file.path)?
    } else {
        filetype::detect_path(&file.path).ok()??
    };
    file.identity.seems_at(&file.path).then_some(kind)
}

pub(super) async fn files(files: Vec<Reference>) -> Vec<Option<FileKind>> {
    collect(files, probe, WAIT).await
}

pub async fn collect(
    files: Vec<Reference>,
    probe: fn(&Reference) -> Option<FileKind>,
    wait: Duration,
) -> Vec<Option<FileKind>> {
    let mut result = vec![None; files.len()];
    let jobs = files.into_iter().enumerate();
    // A whole class folder can live on one unavailable disk. Give each
    // volume a first turn before assigning more workers to that folder.
    let jobs = {
        let mut volumes = BTreeSet::new();
        let (first, rest): (Vec<_>, Vec<_>) =
            jobs.partition(|(_, file)| volumes.insert(file.identity.dev));
        first.into_iter().chain(rest)
    };
    let work = Arc::new(Mutex::new(jobs));
    let (tx, mut rx) = mpsc::unbounded();
    for _ in 0..WORKERS.min(result.len()) {
        let work = work.clone();
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name("cove-session-check".to_owned())
            .spawn(move || {
                while !tx.is_closed() {
                    let Some((index, file)) = work.lock().ok().and_then(|mut jobs| jobs.next())
                    else {
                        break;
                    };
                    if tx.unbounded_send((index, probe(&file))).is_err() {
                        break;
                    }
                }
            });
    }
    drop(tx);
    let mut deadline = futures_timer::Delay::new(wait);
    while let Either::Left((Some((index, kind)), _)) = select(rx.next(), &mut deadline).await {
        result[index] = kind;
    }
    result
}
