//! Waiting for the graphics chip without missing a frame that failed.
use std::time::Duration;

/// Waits until the chip has finished `submission`, or everything sent so far.
///
/// A single wait without a time limit never ends if the chip reports an error
/// for the very work being waited on: `wgpu-hal` only looks for "completed".
/// The failed work is still recorded as done, and a new question sees that at
/// once. So ask again and again; a slow chip gets all the time it needs.
pub(crate) fn for_chip(
    device: &wgpu::Device,
    submission: Option<wgpu::SubmissionIndex>,
) {
    until_done(|timeout| {
        device.poll(wgpu::PollType::Wait {
            submission_index: submission.clone(),
            timeout: Some(timeout),
        })
    });
}

/// Repeats the question as long as its time runs out.
pub fn until_done(
    mut ask: impl FnMut(Duration) -> Result<wgpu::PollStatus, wgpu::PollError>,
) {
    while matches!(
        ask(Duration::from_millis(250)),
        Err(wgpu::PollError::Timeout)
    ) {}
}
