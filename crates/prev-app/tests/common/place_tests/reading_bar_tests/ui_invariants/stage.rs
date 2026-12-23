use super::*;
use std::time::Duration;

pub(super) const FRAME: Duration = Duration::from_nanos(8_333_333);
pub(super) const LONGEST: usize = 30;

pub(super) struct Stage {
    pub(super) app: App,
    pub(super) clock: Instant,
}

impl Stage {
    pub(super) fn new(mut app: App, animations: bool) -> Self {
        app.prev.settings.animations = animations;
        app.prev.system_animations = true;
        app.prev.apply_motion();
        app.pointer = mouse::Cursor::Unavailable;
        let mut stage = Self {
            app,
            clock: Instant::now() + Duration::from_secs(120),
        };
        stage.rest();
        stage
    }

    pub(super) fn frame(&mut self, events: Vec<Event>) -> (Vec<Message>, bool) {
        self.clock += FRAME;
        let mut said = Vec::new();
        if !events.is_empty() || !self.app.pending.is_empty() {
            let messages = self.app.pass(&events);
            said.extend(messages.clone());
            self.app.deliver(messages);
        }
        let (messages, again, _) = self.redraw(&cove_theme(false));
        said.extend(messages);
        (said, again)
    }

    pub(super) fn redraw(&mut self, theme: &Theme) -> (Vec<Message>, bool, bool) {
        let event = [Event::Window(window::Event::RedrawRequested(self.clock))];
        let (mut said, mut changed, mut passes) = (Vec::new(), false, 0);
        loop {
            passes += 1;
            let mut messages = Vec::new();
            let (done, again) = self.app.probe(|p| {
                let (state, _) = p.update(&event, &mut messages);
                changed |= state.has_layout_changed();
                let done = passes == 3 || (messages.is_empty() && !state.has_layout_changed());
                if done {
                    p.draw(theme, theme.palette().text);
                }
                let again = matches!(
                    state,
                    iced_runtime::user_interface::State::Updated {
                        redraw_request: window::RedrawRequest::NextFrame,
                        ..
                    }
                );
                (done, again)
            });
            said.extend(messages.clone());
            self.app.deliver(messages);
            if done {
                return (said, again, changed);
            }
            if !self.app.pending.is_empty() {
                let messages = self.app.pass(&[]);
                said.extend(messages.clone());
                self.app.deliver(messages);
            }
        }
    }

    pub(super) fn receive(&mut self) {
        use iced::advanced::Renderer as _;
        let app = &mut self.app;
        let Some(held) = app.held.as_mut() else {
            return;
        };
        held.pool.run_until_stalled();
        while let Ok(action) = held.receiver.try_recv() {
            match action {
                iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    handle,
                    sender,
                )) => app.renderer.allocate_image(&handle, move |allocated| {
                    let _ = sender.send(allocated);
                }),
                iced_runtime::Action::Widget(op) => app.pending.push(op),
                iced_runtime::Action::Output(msg) => app.ready.push(msg),
                _ => {}
            }
        }
        app.drain();
    }

    pub(super) fn settle(&mut self) {
        let (start, mut calm) = (Instant::now(), 0);
        while calm < 40 {
            assert!(start.elapsed() < Duration::from_secs(30), "never settled");
            self.receive();
            let (said, again) = self.frame(vec![]);
            calm = if said.is_empty() && !again {
                calm + 1
            } else {
                0
            };
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn rest(&mut self) {
        for _ in 0..120 {
            if !self.frame(vec![]).1 {
                return;
            }
        }
        panic!("window never came to rest");
    }

    pub(super) fn frames_to_rest(&mut self) -> usize {
        let mut frames = 0;
        while self.frame(vec![]).1 {
            frames += 1;
            assert!(frames < 200, "window never came to rest");
        }
        frames
    }

    pub(super) fn picture(&mut self) -> Vec<u8> {
        self.app.renderer.screenshot(
            Size::new(self.app.size.width as u32, self.app.size.height as u32),
            1.,
            Color::WHITE,
        )
    }

    /// The window at 200%, drawn at the stage's own clock, so that taking a
    /// picture moves nothing.
    pub(super) fn image(&mut self) -> ::image::RgbaImage {
        let (clock, theme, height) = (self.clock, cove_theme(false), self.app.size.height);
        let (w, h, rgba) = self.app.probe(|p| {
            p.redraw(clock, &theme, theme.palette().text);
            p.render_rgba(&theme, height)
        });
        ::image::RgbaImage::from_raw(w, h, rgba).unwrap()
    }

    pub(super) fn pdf(&mut self, message: P) {
        let d = self.app.doc();
        self.app.deliver(vec![Message::Pdf(d, message)]);
    }

    pub(super) fn press(&mut self, at: iced::Point) -> Vec<String> {
        self.app.pointer = mouse::Cursor::Available(at);
        let (said, _) = self.frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ]);
        let (more, _) = self.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        said.iter().chain(&more).map(|m| format!("{m:?}")).collect()
    }
}
