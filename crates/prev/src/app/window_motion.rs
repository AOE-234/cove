//! Wish 186: Cove's windows and the pictures flying between a window and
//! its tab fade, glide and fly a step every frame, driven from here. macOS
//! runs no window animation of its own while a window is held by its top
//! bar (on a real window the dragged window vanished in one frame), so Cove
//! moves each one itself, at 120 frames a second, easing out the way the
//! Mac's own window animations do; at once with Reduce Motion.

use std::time::{Duration, Instant};

use iced::{Point, Rectangle};

use super::*;

/// One frame at 120 Hz.
pub(super) const FRAME: Duration = Duration::from_micros(8_333);

/// What moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mover {
    /// A Cove window: its opacity, and its top left corner.
    Window(window::Id),
    /// A picture flying between a window and its tab.
    Flight(usize),
}

/// One movement under way.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Motion {
    pub mover: Mover,
    pub alpha: (f64, f64),
    /// Where it goes on the screen, if it moves: a window by its corner, a
    /// picture by its whole rectangle.
    pub rect: Option<(Rectangle, Rectangle)>,
    pub start: Instant,
    pub seconds: f64,
    /// Animations are off (in Cove's settings or the Mac's): it lands at
    /// once.
    pub instant: bool,
}

impl Motion {
    /// How far along it is at `now`, eased out: 0 to 1.
    fn eased(&self, now: Instant) -> f64 {
        if self.seconds <= 0.0 || self.instant {
            return 1.0;
        }
        let t = (now.saturating_duration_since(self.start).as_secs_f64() / self.seconds)
            .clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    fn alpha_at(&self, now: Instant) -> f64 {
        let t = self.eased(now);
        self.alpha.0 + (self.alpha.1 - self.alpha.0) * t
    }

    fn rect_at(&self, now: Instant) -> Option<Rectangle> {
        let t = self.eased(now) as f32;
        self.rect.map(|(from, to)| Rectangle {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
            width: from.width + (to.width - from.width) * t,
            height: from.height + (to.height - from.height) * t,
        })
    }

    fn done(&self, now: Instant) -> bool {
        self.eased(now) >= 1.0
    }
}

impl Prev {
    /// Fades window `id` to `alpha` over `seconds`, from however strongly
    /// it shows now.
    pub(super) fn fade_window_to(
        &mut self,
        id: window::Id,
        alpha: f64,
        seconds: f64,
    ) -> Task<Message> {
        let from = self.window_alpha(id);
        if (from - alpha).abs() < 0.001
            && !self.motions.iter().any(|m| m.mover == Mover::Window(id))
        {
            return Task::none();
        }
        self.start_motion(Motion {
            mover: Mover::Window(id),
            alpha: (from, alpha),
            rect: None,
            start: Instant::now(),
            seconds,
            instant: self.motion_off(),
        })
    }

    /// Window `id` glides from `from` to `to` (its top left corner) and
    /// shows fully again.
    pub(super) fn glide_window_to(
        &mut self,
        id: window::Id,
        from: Point,
        to: Point,
        seconds: f64,
    ) -> Task<Message> {
        let size = iced::Size::new(1.0, 1.0);
        self.start_motion(Motion {
            mover: Mover::Window(id),
            alpha: (self.window_alpha(id), 1.0),
            rect: Some((Rectangle::new(from, size), Rectangle::new(to, size))),
            start: Instant::now(),
            seconds,
            instant: self.motion_off(),
        })
    }

    /// Whether animations are off, in Cove's settings or the Mac's.
    pub(super) fn motion_off(&self) -> bool {
        !self.settings.animations || !self.system_animations
    }

    /// How strongly window `id` shows now, as Cove last set it.
    pub(super) fn window_alpha(&self, id: window::Id) -> f64 {
        let now = Instant::now();
        self.motions
            .iter()
            .find(|motion| motion.mover == Mover::Window(id))
            .map_or_else(
                || self.window_alphas.get(&id).copied().unwrap_or(1.0),
                |motion| motion.alpha_at(now),
            )
    }

    /// Starts `motion`, in place of any other of the same window or
    /// picture, and the frames that move it.
    pub(super) fn start_motion(&mut self, motion: Motion) -> Task<Message> {
        if let Mover::Window(id) = motion.mover
            && !self.windows.contains_key(&id)
        {
            return Task::none();
        }
        self.motions.retain(|other| other.mover != motion.mover);
        self.motions.push(motion);
        let first = self.motion_frame();
        Task::batch([first, self.keep_motion_going()])
    }

    /// Frames come while anything moves: from the window drag's own tick
    /// while there is one (one tick, so each frame draws once), else from
    /// a tick of their own.
    pub(super) fn keep_motion_going(&mut self) -> Task<Message> {
        if self.motion_ticking || self.window_drop.is_some() || self.motions.is_empty() {
            return Task::none();
        }
        self.motion_ticking = true;
        motion_tick()
    }

    /// A frame: every movement under way steps on; finished pictures go.
    pub(super) fn motion_tick(&mut self) -> Task<Message> {
        // Its steps are the Mac's own (window strength, place, flying
        // pictures): no Cove window needs redrawing for them (wish 191).
        prev_frame_timing::scope_redraw([]);
        self.motion_ticking = false;
        // A window drag's tick drives them now.
        if self.window_drop.is_some() {
            return Task::none();
        }
        let task = self.motion_frame();
        Task::batch([task, self.keep_motion_going()])
    }

    pub(super) fn motion_frame(&mut self) -> Task<Message> {
        let now = Instant::now();
        let mut tasks = Vec::new();
        let windows = &self.windows;
        self.motions.retain(|motion| match motion.mover {
            Mover::Window(id) => windows.contains_key(&id),
            Mover::Flight(_) => true,
        });
        for motion in &self.motions {
            let alpha = motion.alpha_at(now);
            let rect = motion.rect_at(now);
            trace(format_args!("motion {:?} alpha {alpha:.3}", motion.mover));
            match motion.mover {
                Mover::Window(id) => {
                    self.window_alphas.insert(id, alpha);
                    tasks.push(set_window_alpha(id, alpha));
                    if let Some(rect) = rect {
                        tasks.push(window::move_to(id, rect.position()));
                    }
                }
                Mover::Flight(flight) => {
                    #[cfg(target_os = "macos")]
                    if let Some(rect) = rect {
                        prev::drag_preview_macos::place_flight(
                            flight,
                            (
                                f64::from(rect.x),
                                f64::from(rect.y),
                                f64::from(rect.width),
                                f64::from(rect.height),
                            ),
                            alpha,
                        );
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = (flight, rect);
                }
            }
        }
        let (done, going): (Vec<_>, Vec<_>) =
            self.motions.drain(..).partition(|motion| motion.done(now));
        self.motions = going;
        for motion in done {
            match motion.mover {
                Mover::Window(id) => {
                    // Fully shown again: nothing more to remember.
                    if motion.alpha.1 >= 1.0 {
                        self.window_alphas.remove(&id);
                    }
                }
                Mover::Flight(flight) => {
                    #[cfg(target_os = "macos")]
                    prev::drag_preview_macos::land_flight(flight);
                    #[cfg(not(target_os = "macos"))]
                    let _ = flight;
                }
            }
        }
        Task::batch(tasks)
    }
}

/// Sets how strongly window `id` shows.
fn set_window_alpha(id: window::Id, alpha: f64) -> Task<Message> {
    #[cfg(target_os = "macos")]
    {
        window::run(id, move |window| {
            if let Ok(handle) = window.window_handle() {
                prev::title_bar_macos::set_alpha(handle, alpha);
            }
        })
        .discard()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (id, alpha);
        Task::none()
    }
}

fn motion_tick() -> Task<Message> {
    thread_local! {
        static DUE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let wait = DUE.with(|due| until_next(due, FRAME));
    Task::perform(futures_timer::Delay::new(wait), |()| Message::MotionTick)
}

/// How long until the next frame, `period` after the last one was due
/// rather than after it was done, so the frames keep a steady pace
/// (wish 186: 120 a second, not 95); after a pause, one `period` from now.
pub(super) fn until_next(due: &std::cell::Cell<Option<Instant>>, period: Duration) -> Duration {
    let now = Instant::now();
    let next = due
        .get()
        .map(|last| last + period)
        .filter(|next| *next + period > now)
        .unwrap_or(now + period);
    due.set(Some(next));
    next.saturating_duration_since(now)
        .max(Duration::from_millis(1))
}

/// With `PREV_TRACE_DRAG` set, notes `what` and when on the error output, to
/// check on a real window that each step lands on its frame (wish 186).
pub(super) fn trace(what: std::fmt::Arguments<'_>) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("PREV_TRACE_DRAG").is_some()) {
        // The wall clock, so these lines and the drawing trace's (wish
        // 191) read on one time line.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        eprintln!(
            "[drag {:>10.1} ms] {what}",
            (now.as_micros() % 100_000_000) as f64 / 1000.0
        );
    }
}
