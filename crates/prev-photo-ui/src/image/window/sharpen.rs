//! The Sharpen panel over a photo, in the place of the ⋯ menu. Each choice is
//! an edit like any other: undone, saved and exported with the rest.
use super::*;
use crate::ui::reading::sharpen::{self as panel, Event, Settings};

#[derive(Default)]
pub(super) struct Open {
    pub state: panel::State,
    /// The photo without its sharpening, for Compare: which photo and edit
    /// it was drawn for, and the picture.
    original: Option<((usize, u64, u64), u32, Allocation)>,
    drawing: Option<((usize, u64, u64), u32)>,
}

impl ImageWindow {
    /// The photo shown and its latest edit.
    fn sharpen_target(&self) -> Option<(usize, u64, u64)> {
        let editor = self.shown()?.editor.as_ref()?;
        Some((
            self.current,
            self.items[self.current].load,
            editor.generation,
        ))
    }

    fn sharpening(&self) -> Option<Settings> {
        self.shown()?.editor.as_ref()?.stack.sharpening()
    }

    pub(super) fn is_sharpened(&self) -> bool {
        self.sharpening().is_some()
    }

    fn open_panel(&self) -> Option<&Open> {
        self.chrome.sharpen.as_ref().filter(|_| self.overflow)
    }

    /// Sharpen at once, the way that suits the photo, and offer the rest.
    pub(super) fn open_sharpen(&mut self) -> Task<Message> {
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        let first = Edit::Sharpen(Some(Settings::default()));
        if !self.can_edit_without_markup() {
            // Refuses, and says why.
            return self.edit(first);
        }
        self.reading.close_panel();
        self.chrome.name = None;
        self.open_menu.close();
        self.overflow = true;
        self.chrome.sharpen = Some(Open::default());
        if self.is_sharpened() {
            Task::none()
        } else {
            self.edit(first)
        }
    }

    pub(super) fn sharpen_event(&mut self, event: Event) -> Task<Message> {
        let Some(open) = &mut self.chrome.sharpen else {
            return Task::none();
        };
        match event {
            Event::Close => self.update(Message::CloseOverflow),
            Event::Choose(settings) => {
                open.state.before = false;
                self.edit(Edit::Sharpen(Some(settings)))
            }
            Event::More(more) => {
                open.state.more = more;
                Task::none()
            }
            Event::Before(before) => {
                open.state.before = before;
                if before {
                    self.draw_original()
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Draw what the photo would be without sharpening, as large as it is
    /// shown. Only the screen ever gets it.
    pub(super) fn draw_original(&mut self) -> Task<Message> {
        let Some(target) = self.sharpen_target() else {
            return Task::none();
        };
        let side = self
            .placement()
            .map_or(0., |p| p.image.width.max(p.image.height));
        let side = (side * self.device_scale).ceil() as u32;
        let shown = self.shown().expect("just found");
        let editor = shown.editor.as_ref().expect("just found");
        let (w, h) = editor
            .stack
            .operations()
            .iter()
            .fold(editor.source_size(), |size, op| op.output_size(size));
        let side = if side == 0 {
            w.max(h)
        } else {
            side.min(w.max(h))
        };
        let Some(open) = self.open_panel().filter(|o| o.state.before) else {
            return Task::none();
        };
        if open
            .original
            .as_ref()
            .is_some_and(|(id, cached, _)| *id == target && *cached >= side)
            || open.drawing.is_some_and(|(id, _)| id == target)
        {
            return Task::none();
        }
        let job = editor.render_original(side);
        let profile = shown.image.profile.clone();
        self.chrome.sharpen.as_mut().unwrap().drawing = Some((target, side));
        Task::perform(
            spawn(move || {
                let frame = job();
                into_frame_handle(profile.and_then(|p| p.convert(&frame)).unwrap_or(frame))
            }),
            std::convert::identity,
        )
        .then(move |handle| match handle {
            Ok(handle) => allocate(handle, move |picture| {
                Message::OriginalDrawn(target, side, picture)
            }),
            Err(_) => Task::done(Message::OriginalDrawn(target, side, None)),
        })
    }

    pub(super) fn original_drawn(
        &mut self,
        target: (usize, u64, u64),
        side: u32,
        picture: Option<Allocation>,
    ) -> Task<Message> {
        if let Some(open) = &mut self.chrome.sharpen
            && open.drawing == Some((target, side))
        {
            open.drawing = None;
            if let Some(picture) = picture {
                open.original = Some((target, side, picture));
                return self.draw_original();
            }
        }
        Task::none()
    }

    pub(super) fn original_shown(&self) -> Option<&Handle> {
        let open = self.open_panel().filter(|open| open.state.before)?;
        let (target, _, picture) = open.original.as_ref()?;
        (Some(*target) == self.sharpen_target()).then(|| picture.handle())
    }

    pub(super) fn sharpen_view(&self) -> Option<Element<'_, Message>> {
        let open = self.open_panel()?;
        let settings = self.sharpening();
        let drawing = self
            .shown()
            .is_some_and(|shown| shown.full_rendering.is_some());
        let view = panel::Panel {
            settings,
            state: open.state,
            busy: (settings.is_some() && drawing).then(|| "Sharpening…".into()),
            commands: vec![panel::Command {
                icon: Icon::History,
                label: panel::RESTORE,
                help: "Go back to the picture as it was.",
                message: settings.map(|_| Message::Edit(Edit::Sharpen(None))),
            }],
        };
        Some(view.view(Message::Sharpen))
    }
}
