//! A named pipe between copies of Cove: the first one started listens, and
//! later ones hand it what they were asked to open.

use crate::{Wide, io_error};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

const MOST: u32 = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(5);
/// What Windows says while every end of the pipe is taken.
const ERROR_PIPE_BUSY: i32 = 231;

/// The listening end.
pub struct Listener(OwnedHandle);

fn path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// Becomes the one listener called `name`. Fails with "access is denied"
/// while another program is that.
pub fn listen(name: &str) -> io::Result<Listener> {
    let name = Wide::new(path(name));
    // SAFETY: the name lives through the call, and the handle is ours. With
    // no list of who may use it, only this reader and administrators can
    // write to the pipe.
    unsafe {
        let pipe = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            None,
        );
        if pipe.is_invalid() {
            let error = io_error(windows::core::Error::from_thread());
            // Windows says either, as the other's pipe takes one end only.
            return Err(if error.raw_os_error() == Some(ERROR_PIPE_BUSY) {
                io::ErrorKind::PermissionDenied.into()
            } else {
                error
            });
        }
        Ok(Listener(OwnedHandle::from_raw_handle(pipe.0)))
    }
}

impl Listener {
    /// Waits for messages for ever, one at a time.
    pub fn serve(self, heard: impl Fn(&[u8])) {
        let pipe = HANDLE(self.0.as_raw_handle());
        let Ok(copy) = self.0.try_clone() else {
            return;
        };
        let mut stream = File::from(copy);
        loop {
            // SAFETY: the pipe is open as long as `self` lives.
            let joined = match unsafe { ConnectNamedPipe(pipe, None) } {
                Ok(()) => true,
                // It came between two calls, which is as good.
                Err(error) => error.code() == ERROR_PIPE_CONNECTED.to_hresult(),
            };
            if joined {
                if let Ok(message) = receive(&mut stream) {
                    heard(&message);
                    let _ = stream.write_all(b"ok");
                    // Returns once the other end has read it.
                    let _ = stream.sync_all();
                }
            } else {
                std::thread::sleep(Duration::from_millis(50));
            }
            // SAFETY: as above.
            let _ = unsafe { DisconnectNamedPipe(pipe) };
        }
    }
}

fn receive(stream: &mut File) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MOST {
        return Err(io::Error::other("the message is too long"));
    }
    let mut message = vec![0; length as usize];
    stream.read_exact(&mut message)?;
    Ok(message)
}

/// Hands `message` to the listener called `name`, which may then bring its
/// windows to the front.
pub fn send(name: &str, message: &[u8]) -> io::Result<()> {
    let path = path(name);
    let began = Instant::now();
    let mut options = File::options();
    // Whoever listens may know who this is, but not act in their name.
    options
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0);
    let mut stream = loop {
        match options.open(&path) {
            Ok(stream) => break stream,
            // Another copy is being heard; wait its turn.
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && began.elapsed() < PATIENCE =>
            {
                let name = Wide::new(&path);
                // SAFETY: the name lives through the call.
                let _ = unsafe { WaitNamedPipeW(name.as_ptr(), 500) };
            }
            Err(error) => return Err(error),
        }
    };
    let mut listener = 0;
    // SAFETY: an open pipe. Only the program in front, which this one just
    // was, may pass on that right.
    unsafe {
        if GetNamedPipeServerProcessId(HANDLE(stream.as_raw_handle()), &mut listener).is_ok() {
            let _ = AllowSetForegroundWindow(listener);
        }
    }
    let length = u32::try_from(message.len()).map_err(io::Error::other)?;
    stream.write_all(&[&length.to_le_bytes(), message].concat())?;
    let mut reply = [0; 2];
    stream.read_exact(&mut reply)?;
    if &reply == b"ok" {
        Ok(())
    } else {
        Err(io::Error::other("not understood"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn one_program_listens_and_hears_the_others() {
        let name = format!("cove-test-{}", std::process::id());
        assert_eq!(
            send(&name, b"early").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let listener = listen(&name).unwrap();
        assert_eq!(
            listen(&name).err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || listener.serve(move |m| sender.send(m.to_vec()).unwrap()));
        let long = vec![7; 200_000];
        for message in [&b"C:\\a b.pdf"[..], b"", &long] {
            send(&name, message).unwrap();
            assert_eq!(receiver.recv_timeout(PATIENCE).unwrap(), message);
        }
        // Several at once wait for one another.
        let threads: Vec<_> = (0..4u8)
            .map(|n| {
                let name = name.clone();
                std::thread::spawn(move || send(&name, &[n]).unwrap())
            })
            .collect();
        threads
            .into_iter()
            .for_each(|thread| thread.join().unwrap());
        let mut heard: Vec<_> = (0..4)
            .map(|_| receiver.recv_timeout(PATIENCE).unwrap()[0])
            .collect();
        heard.sort();
        assert_eq!(heard, [0, 1, 2, 3]);
    }
}
