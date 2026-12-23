//! Background work shared by the readers and the application.

use iced::futures::channel::oneshot;

/// Waits without holding a thread.
pub async fn delay(duration: std::time::Duration) {
    futures_timer::Delay::new(duration).await;
}

/// Runs the work on its own thread and resolves with its result.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("background work".into())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .expect("start a background thread");
    receiver
}

/// Runs the work on its own thread, with nothing to wait for.
pub fn start(work: impl FnOnce() + Send + 'static) {
    drop(spawn(work));
}
