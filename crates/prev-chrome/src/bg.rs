//! Background work shared by the readers and the application.

use iced::futures::FutureExt;
use iced::futures::channel::oneshot;

/// The workers behind every task and subscription. A panic ends only the
/// work it happened in: the plain pool would lose the worker for good, and
/// with the last one every save and open that waits for its answer.
pub struct Pool(iced::executor::Default);

impl iced::Executor for Pool {
    fn new() -> std::io::Result<Self> {
        iced::executor::Default::new().map(Self)
    }

    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let work = std::panic::AssertUnwindSafe(work).catch_unwind();
        self.0.spawn_ok(work.map(|_| ()));
    }

    fn block_on<T>(&self, work: impl Future<Output = T>) -> T {
        iced::Executor::block_on(&self.0, work)
    }
}

/// Wait without occupying a worker thread on macOS.
pub async fn delay(duration: std::time::Duration) {
    futures_timer::Delay::new(duration).await;
}

/// Runs the work on its own thread and resolves with its result.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("prev-image-edit".into())
        .stack_size(prev_pdf::worker::WORKER_STACK)
        .spawn(move || {
            let _ = sender.send(work());
        })
        .expect("spawn edit thread");
    receiver
}

#[test]
fn work_goes_on_after_more_panics_than_there_are_workers() {
    let pool = <Pool as iced::Executor>::new().unwrap();
    for _ in 0..8 * std::thread::available_parallelism().unwrap().get() {
        iced::Executor::spawn(&pool, async { std::panic::resume_unwind(Box::new(())) });
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    iced::Executor::spawn(&pool, async move { sender.send("saved").unwrap() });
    let answer = receiver.recv_timeout(std::time::Duration::from_secs(30));
    assert_eq!(answer, Ok("saved"));
}
