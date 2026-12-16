use super::*;
pub(crate) use prev_app::app::session::check::*;
use std::sync::Mutex;
use std::time::Duration;

#[cfg(test)]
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
    let dir = crate::app::test_folder();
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
