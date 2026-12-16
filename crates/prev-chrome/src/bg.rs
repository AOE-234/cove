//! Background work shared by the readers and the application.

use iced::futures::channel::oneshot;

/// Wait without occupying a worker thread on macOS.
pub async fn delay(duration: std::time::Duration) {
    futures_timer::Delay::new(duration).await;
}

/// Runs the work on its own thread and resolves with its result.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("prev-image-edit".into())
        .spawn(move || {
            let _ = sender.send(work());
        })
        .expect("spawn edit thread");
    receiver
}
