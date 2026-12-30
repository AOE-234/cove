//! A disconnected drive must not block the event loop. Use a small, bounded
//! number of workers and stop collecting results at the common deadline.
//! A worker still in a filesystem call cannot publish after that deadline.
use super::*;
use crate::app::tab_open::named;
use iced::futures::{
    StreamExt,
    channel::{mpsc, oneshot},
    future::{Either, select},
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_millis(1500);
pub const WORKERS: usize = 8;

fn probe(file: &Reference) -> Option<FileKind> {
    let metadata = std::fs::symlink_metadata(&file.path).ok()?;
    let found = FileIdentity::from_metadata(&metadata);
    if !metadata.is_file() || !file.identity.is_but_for_the_drive(&found) {
        return None;
    }
    let kind = if named::in_the_cloud(&metadata) {
        named::or_by_name(Ok(None), &file.path).ok()??
    } else {
        filetype::detect_path(&file.path).ok()??
    };
    found.require_at(&file.path).ok()?;
    Some(kind)
}

pub(super) async fn files(
    files: Vec<Reference>,
    launch: Option<oneshot::Receiver<()>>,
) -> Vec<Option<FileKind>> {
    // Finder supplies launch files asynchronously on macOS. Give those
    // messages priority over showing any previously open file, until macOS
    // says that it started Cove without files.
    if let Some(alone) = launch {
        let mut longest = futures_timer::Delay::new(Duration::from_millis(120));
        if let Either::Left((Err(_), _)) = select(alone, &mut longest).await {
            longest.await;
        }
    }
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
    let until = Instant::now() + wait;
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
                    let kind = probe(&file);
                    if Instant::now() >= until || tx.unbounded_send((index, kind)).is_err() {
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
