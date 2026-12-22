//! One main-run-loop display link for the key document view.
use super::*;
use objc2_quartz_core::CAFrameRateRange;

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {
    fn CACurrentMediaTime() -> f64;
}

thread_local! {
    // Key windows are mutually exclusive. A weak reference cannot keep a
    // document or its display link alive across close.
    static ACTIVE_VIEW: RefCell<Option<WeakId<WinitView>>> = const { RefCell::new(None) };
}

fn active_view() -> Option<Retained<WinitView>> {
    ACTIVE_VIEW.with(|view| view.borrow().as_ref().and_then(WeakId::load))
}

pub(crate) fn take_document_scroll(
) -> Option<(crate::window::WindowId, Vec<crate::event::MacScrollSample>)> {
    let view = active_view()?;
    let samples = view.ivars().pending.borrow_mut().drain();
    (!samples.is_empty()).then(|| (crate::window::WindowId(view.window().id()), samples))
}

pub(crate) fn flush_document_scroll() {
    if let Some(view) = active_view() {
        view.drain_scroll(None);
    }
}

pub(crate) fn stop_document_scroll() {
    if let Some(view) = active_view() {
        view.stop_display_link();
    }
}

impl WinitView {
    pub(super) fn on_display_tick(&self, link: &CADisplayLink) {
        if !self
            .ivars()
            .link
            .borrow()
            .as_ref()
            .is_some_and(|active| std::ptr::eq(&**active, link))
        {
            return;
        }
        let now = std::time::Instant::now();
        if !self.ivars().pending.borrow().needs_tick(now) {
            self.stop_display_link();
            return;
        }
        // A nested AppKit run loop may call while Iced is busy. Keep the
        // pending samples for the next fresh tick instead of queueing a burst.
        if !self.ivars().app_delegate.can_deliver_tick() {
            return;
        }
        // Core Animation times share the CACurrentMediaTime clock. Convert
        // both against one clock sample; target is the intended next refresh.
        let (current, stamp, target): (f64, f64, f64) = unsafe {
            (
                CACurrentMediaTime(),
                link.timestamp(),
                link.targetTimestamp(),
            )
        };
        let instant = |seconds: f64| {
            let delta = seconds - current;
            let span = std::time::Duration::try_from_secs_f64(delta.abs()).ok()?;
            if delta < 0.0 {
                now.checked_sub(span)
            } else {
                now.checked_add(span)
            }
        };
        if let (Some(tick), Some(target)) = (instant(stamp), instant(target)) {
            self.drain_scroll(Some(crate::event::MacRefresh {
                tick,
                callback: now,
                target,
            }));
        }
    }

    pub(crate) fn set_document_pacing(&self, enabled: bool) {
        if self.ivars().pacing_enabled.replace(enabled) && !enabled {
            self.stop_display_link();
        }
    }

    pub(crate) fn link_running(&self) -> bool {
        self.ivars().link.borrow().is_some()
    }

    pub(in super::super) fn update_display_rate(&self) {
        if let Some(link) = self.ivars().link.borrow().as_ref() {
            if let Some(screen) = self.window().screen() {
                unsafe {
                    let rate = screen.maximumFramesPerSecond() as f32;
                    if rate > 0.0 {
                        link.setPreferredFrameRateRange(CAFrameRateRange {
                            minimum: rate,
                            maximum: rate,
                            preferred: rate,
                        });
                    }
                }
            }
        }
    }

    pub(crate) fn arm_display_link(&self) -> bool {
        if !self.ivars().pacing_enabled.get() {
            return false;
        }
        self.ivars()
            .pending
            .borrow_mut()
            .arm(std::time::Instant::now());
        if self.link_running() {
            return true;
        }
        let window = self.window();
        // Older systems and offscreen windows take the original event path.
        if !self.respondsToSelector(sel!(displayLinkWithTarget:selector:))
            || !window.isKeyWindow()
            || window.isMiniaturized()
            || !window
                .occlusionState()
                .contains(objc2_app_kit::NSWindowOcclusionState::Visible)
            || !unsafe { NSApplication::sharedApplication(MainThreadMarker::from(self)).isActive() }
        {
            return false;
        }
        unsafe {
            let link: Option<Retained<CADisplayLink>> =
                msg_send_id![self, displayLinkWithTarget:self selector:sel!(prevDisplayTick:)];
            let Some(link) = link else { return false };
            stop_document_scroll();
            let run_loop = objc2_foundation::NSRunLoop::mainRunLoop();
            link.addToRunLoop_forMode(&run_loop, objc2_foundation::NSRunLoopCommonModes);
            self.ivars().link.replace(Some(link));
        }
        ACTIVE_VIEW.with(|slot| slot.replace(Some(WeakId::new(&self.retain()))));
        self.update_display_rate();
        self.arm_expiry(std::time::Duration::from_secs(1));
        true
    }

    // A view that goes off-screen can stop receiving callbacks altogether.
    // Maintain one one-shot expiry. Fresh input moves only the cheap Rust
    // deadline; the timer reschedules itself if that deadline has moved.
    fn arm_expiry(&self, remaining: std::time::Duration) {
        unsafe {
            let timer =
                objc2_foundation::NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                    remaining.as_secs_f64(),
                    self,
                    sel!(prevScrollExpiry:),
                    None,
                    false,
                );
            objc2_foundation::NSRunLoop::mainRunLoop()
                .addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
            self.ivars().expiry.replace(Some(timer));
        }
    }

    pub(super) fn check_expiry(&self, timer: &objc2_foundation::NSTimer) {
        if !self
            .ivars()
            .expiry
            .borrow()
            .as_ref()
            .is_some_and(|active| std::ptr::eq(&**active, timer))
        {
            return;
        }
        self.ivars().expiry.take();
        let remaining = self
            .ivars()
            .pending
            .borrow()
            .remaining(std::time::Instant::now());
        if remaining.is_zero() {
            self.stop_display_link();
        } else {
            self.arm_expiry(remaining);
        }
    }

    pub(in super::super) fn stop_display_link(&self) {
        if let Some(timer) = self.ivars().expiry.take() {
            unsafe {
                timer.invalidate();
            }
        }

        self.ivars().pending.borrow_mut().stop();
        let link = self.ivars().link.take();
        if let Some(link) = link {
            // Unhook before dispatch: a command may close or replace the view.
            unsafe {
                link.invalidate();
            }
            ACTIVE_VIEW.with(|slot| {
                if slot
                    .borrow()
                    .as_ref()
                    .and_then(WeakId::load)
                    .is_some_and(|v| std::ptr::eq(&*v, self))
                {
                    slot.take();
                }
            });
            if self.drain_scroll(None) {
                // The last callback may never have arrived after a display change.
                self.ivars().app_delegate.queue_redraw(self.window().id());
            }
        }
    }

    pub(super) fn begin_scroll(
        &self,
        event: &NSEvent,
        delta: MouseScrollDelta,
        magnification: Option<f64>,
        allows_command_zoom: bool,
    ) {
        let sample = crate::event::MacScrollSample {
            received: std::time::Instant::now(),
            delta,
            magnification,
            touch_phase: unsafe { event.phase().0 },
            momentum_phase: unsafe { event.momentumPhase().0 },
            allows_command_zoom,
            events: Vec::new(),
        };
        let timed = self.arm_display_link();
        if timed {
            // A physical modifier change is independent input. Flush the old
            // samples before tagging this receipt with the new modifier state.
            self.update_modifiers(event, false);
        }
        self.queue_event(WindowEvent::MacScrollReceived {
            sample: sample.clone(),
        });
        if timed {
            self.ivars().captured.replace(Some(sample));
        }
    }

    pub(super) fn finish_scroll(&self) {
        if let Some(sample) = self.ivars().captured.take() {
            self.ivars().pending.borrow_mut().push(sample);
        }
    }

    fn drain_scroll(&self, refresh: Option<crate::event::MacRefresh>) -> bool {
        let samples = self.ivars().pending.borrow_mut().drain();
        if !samples.is_empty() || refresh.is_some() {
            self.queue_event(WindowEvent::MacScrollBatch { samples, refresh });
            return true;
        }
        false
    }
}
