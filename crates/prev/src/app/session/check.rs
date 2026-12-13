//! A disconnected drive must not block the event loop. Use a small, bounded
//! number of workers and stop collecting results at the common deadline.
//! A worker still in a filesystem call cannot publish after that deadline.
use super::*;
use iced::futures::{
    StreamExt,
    channel::mpsc,
    future::{Either, select},
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WAIT: Duration = Duration::from_millis(1500);
const WORKERS: usize = 8;

fn probe(file: &Reference) -> Option<FileKind> {
    let metadata = std::fs::symlink_metadata(&file.path).ok()?;
    if !metadata.is_file() || FileIdentity::from_metadata(&metadata) != file.identity {
        return None;
    }
    let kind = filetype::detect_path(&file.path).ok()??;
    file.identity.require_at(&file.path).ok()?;
    Some(kind)
}

pub(super) async fn files(files: Vec<Reference>, launch: bool) -> Vec<Option<FileKind>> {
    // Finder supplies launch files asynchronously on macOS. Give those
    // messages priority over showing any previously open file.
    if cfg!(target_os = "macos") && launch {
        futures_timer::Delay::new(Duration::from_millis(120)).await;
    }
    collect(files, probe, WAIT).await
}

async fn collect(
    files: Vec<Reference>,
    probe: fn(&Reference) -> Option<FileKind>,
    wait: Duration,
) -> Vec<Option<FileKind>> {
    let mut result = vec![None; files.len()];
    let jobs = files.into_iter().enumerate();
    // A whole class folder can live on one unavailable disk. Give each
    // volume a first turn before assigning more workers to that folder.
    #[cfg(unix)]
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

#[cfg(all(test, unix))]
#[test]
fn a_stalled_volume_does_not_hide_a_local_file_or_publish_late_results() {
    use std::sync::Condvar;
    static RELEASE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    fn one_drive_paused(file: &Reference) -> Option<FileKind> {
        if file.path.ends_with("offline.pdf") {
            let _guard = RELEASE
                .1
                .wait_timeout_while(
                    RELEASE.0.lock().unwrap(),
                    Duration::from_secs(4),
                    |released| !*released,
                )
                .unwrap();
        }
        Some(FileKind::Pdf)
    }
    let dir = tempfile::tempdir().unwrap();
    let identity = FileIdentity::from_metadata(&dir.path().metadata().unwrap());
    let mut paths = vec![
        Reference {
            path: dir.path().join("offline.pdf"),
            identity: identity.clone(),
        };
        WORKERS
    ];
    paths.push(Reference {
        path: dir.path().join("local.pdf"),
        identity: FileIdentity {
            dev: identity.dev ^ 1,
            ..identity
        },
    });
    let received = iced::futures::executor::block_on(collect(
        paths,
        one_drive_paused,
        Duration::from_millis(300),
    ));
    *RELEASE.0.lock().unwrap() = true;
    RELEASE.1.notify_all();
    assert_eq!(&received[..WORKERS], &[None; WORKERS]);
    assert_eq!(received[WORKERS], Some(FileKind::Pdf));
}
