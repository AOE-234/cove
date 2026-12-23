//! Single instance: the first Cove listens on a named pipe; later launches
//! send their file paths to it and exit. An empty request asks for a new
//! window.

use std::io;
use std::path::{Path, PathBuf};

use prev_windows::pipe;

pub enum Role {
    /// This process listens and should serve requests.
    Primary(Listener),
    /// Another process took the request.
    Forwarded,
}

pub struct Listener(pipe::Listener);

/// The pipe's name: one for each reader and folder of settings, so a trial
/// copy with a folder of its own stands apart.
pub fn name(settings: &Path) -> String {
    let folder = settings.to_string_lossy().to_lowercase();
    // The same short number in every build (FNV-1a).
    let number = folder
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |number, byte| {
            (number ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("Cove-{number:016x}")
}

/// Becomes the primary instance, or hands `paths` to the running one.
pub fn claim_or_forward(name: &str, paths: &[PathBuf]) -> io::Result<Role> {
    for _ in 0..3 {
        match pipe::listen(name) {
            Ok(listener) => return Ok(Role::Primary(Listener(listener))),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                match pipe::send(name, &encode(paths)?) {
                    Ok(()) => return Ok(Role::Forwarded),
                    // The owner has just quit; try to take over.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("instance pipe keeps changing hands"))
}

/// Paths as the letters Windows keeps them in, each with a zero after it,
/// so a name with half a character in it still arrives whole.
fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    let mut request = Vec::new();
    for path in paths {
        let absolute = std::path::absolute(path)?;
        let letters = absolute.as_os_str().encode_wide().chain([0]);
        request.extend(letters.flat_map(u16::to_le_bytes));
    }
    Ok(request)
}

fn decode(request: &[u8]) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let letters: Vec<u16> = request
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    letters
        .split(|letter| *letter == 0)
        .filter(|part| !part.is_empty())
        .map(|part| std::ffi::OsString::from_wide(part).into())
        .collect()
}

impl Listener {
    /// Serves requests on a background thread, calling `on_request` for each.
    pub fn spawn(self, on_request: impl Fn(Vec<PathBuf>) + Send + 'static) {
        std::thread::Builder::new()
            .name("prev-instance".into())
            .spawn(move || self.0.serve(|request| on_request(decode(request))))
            .expect("spawn instance listener thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn second_launch_forwards_paths() {
        let folder = tempfile::tempdir().unwrap();
        let name = name(folder.path());
        let Role::Primary(listener) = claim_or_forward(&name, &[]).unwrap() else {
            panic!("first launch must be primary");
        };
        let (sender, receiver) = mpsc::channel();
        listener.spawn(move |paths| sender.send(paths).unwrap());

        let files = [
            PathBuf::from(r"C:\Tëst\a b.pdf"),
            PathBuf::from("relative.png"),
        ];
        assert!(matches!(
            claim_or_forward(&name, &files).unwrap(),
            Role::Forwarded
        ));
        let received = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(received[0], files[0]);
        assert!(received[1].is_absolute() && received[1].ends_with("relative.png"));

        assert!(matches!(
            claim_or_forward(&name, &[]).unwrap(),
            Role::Forwarded
        ));
        assert!(
            receiver
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn each_settings_folder_has_a_pipe_of_its_own() {
        assert_eq!(
            name(Path::new(r"C:\Users\A")),
            name(Path::new(r"c:\users\a"))
        );
        assert_ne!(
            name(Path::new(r"C:\Users\A")),
            name(Path::new(r"C:\Users\B"))
        );
    }
}
