//! Replay identical physical wheel samples through immediate and paced dispatch.
//! The driver supplies time and the cursor. No NSWindow or layer is created.
use super::*;
use iced_winit::winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, MacScrollSample, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::ModifiersState,
    platform::macos::pacing::{ScrollQueue, ordered_groups},
};

pub(super) struct Replay {
    queue: ScrollQueue,
    paced: bool,
}

impl Replay {
    pub(super) fn from_env() -> Option<Self> {
        std::env::var_os("PREV_SPEED_REPLAY_NATIVE_INPUT").map(|_| Self {
            queue: ScrollQueue::default(),
            paced: std::env::var_os("PREV_DISABLE_FRAME_PACING").is_none(),
        })
    }

    pub(super) fn events(&mut self, dy: f32, cursor: mouse::Cursor) -> Vec<Event> {
        let point = cursor.position().expect("replay cursor");
        let device_id = DeviceId::dummy();
        let mut immediate = Vec::new();
        for _ in 0..2 {
            let delta =
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -f64::from(dy) / 2.0));
            let events = vec![
                WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
                },
                WindowEvent::MouseWheel {
                    device_id,
                    delta,
                    phase: TouchPhase::Moved,
                },
            ];
            let now = Instant::now();
            if self.paced {
                self.queue.arm(now);
                self.queue.push(MacScrollSample {
                    received: now,
                    delta,
                    magnification: None,
                    touch_phase: 4,
                    momentum_phase: 0,
                    allows_command_zoom: true,
                    events,
                });
            } else {
                immediate.extend(events);
            }
        }
        if self.paced {
            for event in ordered_groups(self.queue.drain()).into_iter().flatten() {
                immediate.push(event.event);
            }
        }
        immediate
            .into_iter()
            .filter_map(|event| {
                iced_winit::conversion::window_event(event, 1.0, ModifiersState::empty())
            })
            .collect()
    }
}
