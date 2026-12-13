//! Settings ▸ Shortcuts. Keep the filter and recorder above the scrolling
//! list, so even a collision on its last row leaves both choices visible.
use super::*;
use iced::keyboard::key::Named;
use prev::column;
use prev::shortcuts::{Binding, Change, Proposal};
use ui::button::Size::ExtraSmall;

#[derive(Default)]
pub(super) struct Editor {
    filter: String,
    session: Option<Session>,
}

struct Session {
    window: window::Id,
    action: Action,
    conflict: Option<Proposal>,
    error: Option<String>,
    #[cfg(target_os = "macos")]
    _capture: Option<native::Capture>,
}

#[derive(Debug, Clone)]
pub enum Edit {
    Filter(String),
    Record(Action),
    Reset(Action),
    Replace,
    Cancel,
    Restore,
}

impl Editor {
    pub(super) fn active(&self) -> Option<window::Id> {
        self.session.as_ref().map(|s| s.window)
    }

    pub(super) fn cancel(&mut self) {
        self.session = None;
    }
}

impl Prev {
    pub(super) fn edit_shortcut(&mut self, id: window::Id, edit: Edit) -> Task<Message> {
        if self.settings_tab != settings_view::SettingsTab::Shortcuts
            || !self.windows.get(&id).is_some_and(|w| w.settings_open)
        {
            return Task::none();
        }
        match edit {
            Edit::Filter(query) => {
                self.shortcut_editor.cancel();
                self.shortcut_editor.filter = query;
                return iced::widget::operation::snap_to(
                    settings_view::settings_scroll_id(id),
                    iced::widget::operation::RelativeOffset::START,
                );
            }
            Edit::Record(action) | Edit::Reset(action) => {
                self.shortcut_editor.cancel();
                #[cfg(target_os = "macos")]
                let capture = native::Capture::start(id);
                #[cfg(all(target_os = "macos", not(test)))]
                if capture.is_none() {
                    self.settings_error =
                        Some("Couldn’t start recording. Click the window and try again.".into());
                    return Task::none();
                }
                self.shortcut_editor.session = Some(Session {
                    window: id,
                    action,
                    conflict: None,
                    error: None,
                    #[cfg(target_os = "macos")]
                    _capture: capture,
                });
                if matches!(edit, Edit::Reset(_)) {
                    self.propose_shortcut(Change::Reset);
                }
                return iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
            }
            Edit::Cancel => self.shortcut_editor.cancel(),
            Edit::Replace => {
                if let Some(s) = self.shortcut_editor.session.take()
                    && s.window == id
                    && let Some(proposal) = s.conflict
                {
                    self.apply_shortcuts(proposal.keys);
                }
            }
            Edit::Restore => self.apply_shortcuts(shortcuts::restore(&self.settings.keys)),
        }
        Task::none()
    }

    fn apply_shortcuts(&mut self, next: toml::Table) {
        self.shortcut_editor.cancel();
        let previous = std::mem::replace(&mut self.settings.keys, next);
        self.save_settings();
        if self.settings_error.is_some() {
            self.settings.keys = previous;
            return;
        }
        let _ = shortcuts::configure(&self.settings.keys);
        #[cfg(all(target_os = "macos", not(test)))]
        prev::menu_macos::install();
    }

    fn propose_shortcut(&mut self, change: Change) {
        let Some(s) = &mut self.shortcut_editor.session else {
            return;
        };
        match shortcuts::propose(&self.settings.keys, s.action, change) {
            Ok(proposal) if proposal.conflicts.is_empty() => self.apply_shortcuts(proposal.keys),
            Ok(proposal) => s.conflict = Some(proposal),
            Err(reason) => s.error = Some(format!("Reserved for {reason}. Try another key.")),
        }
    }

    pub(super) fn record_shortcut(&mut self, key: Key, modifiers: Modifiers) -> Task<Message> {
        let Some(s) = &mut self.shortcut_editor.session else {
            return Task::none();
        };
        match key.as_ref() {
            Key::Named(Named::Escape) => self.shortcut_editor.cancel(),
            _ if s.conflict.is_some() => {}
            Key::Named(Named::Delete | Named::Backspace) if modifiers.is_empty() => {
                self.propose_shortcut(Change::Clear)
            }
            Key::Named(Named::Control | Named::Alt | Named::Super | Named::Meta | Named::Shift) => {
            }
            _ => match Binding::record(&key, modifiers) {
                Ok(binding) => self.propose_shortcut(Change::Set(binding)),
                Err(reason) => s.error = Some(reason),
            },
        }
        Task::none()
    }

    pub(super) fn shortcut_header(&self, id: window::Id) -> Element<'_, Message> {
        let send = move |e| Message::ShortcutEdit(id, e);
        let editor = &self.shortcut_editor;
        let hint = |s: String| ui::styled(s, Type::BodyMedium).style(style::on_surface_variant);
        if let Some(s) = editor.session.as_ref().filter(|s| s.window == id) {
            let title = shortcuts::title(s.action);
            let cancel = ui::button(ButtonKind::Text, "Cancel")
                .size(ExtraSmall)
                .on_press(send(Edit::Cancel));
            if let Some(proposal) = &s.conflict {
                let names = proposal
                    .conflicts
                    .iter()
                    .map(|(key, other)| format!("{} ({})", shortcuts::title(*other), key.label()))
                    .collect::<Vec<_>>()
                    .join(", ");
                return column![
                    hint(format!(
                        "Already assigned to {names}. Use for {title} instead?"
                    )),
                    row![
                        space::horizontal(),
                        cancel,
                        ui::button(ButtonKind::Filled, "Replace")
                            .size(ExtraSmall)
                            .on_press(send(Edit::Replace))
                    ]
                    .spacing(4),
                ]
                .spacing(4)
                .into();
            }
            return row![
                column![
                    ui::styled(format!("Recording for {title}"), Type::TitleSmall),
                    hint(s.error.clone().unwrap_or_else(|| {
                        "Press a shortcut. Esc cancels. Delete clears.".into()
                    })),
                ]
                .width(Fill)
                .spacing(3),
                cancel
            ]
            .spacing(4)
            .align_y(Center)
            .into();
        }
        row![
            container(component::text_field(
                "Filter shortcuts",
                &editor.filter,
                Backdrop::ContainerHigh,
                move |input| input.on_input(move |q| send(Edit::Filter(q)))
            ))
            .width(Fill),
            component::beside_field(
                ui::button(ButtonKind::Text, "Restore All Defaults")
                    .size(ExtraSmall)
                    .on_press_maybe(
                        shortcuts::NAMES
                            .iter()
                            .any(|&(a, _)| shortcuts::customized(&self.settings.keys, a))
                            .then_some(send(Edit::Restore))
                    )
            ),
        ]
        .spacing(6)
        .align_y(Center)
        .into()
    }

    pub(super) fn shortcut_rows(&self, id: window::Id) -> iced::widget::Column<'_, Message> {
        let send = move |e| Message::ShortcutEdit(id, e);
        let editor = &self.shortcut_editor;
        let query = editor.filter.trim().to_lowercase();
        let mut list = column![].spacing(6);
        let mut found = false;
        for group in shortcuts::GROUPS {
            let mut heading = true;
            for &(action, category, title) in shortcuts::CATALOG {
                if category != group {
                    continue;
                }
                let key = shortcuts::label(action).unwrap_or_default();
                if !query.is_empty()
                    && ![title, group, &key]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&query))
                {
                    continue;
                }
                if heading {
                    if found {
                        list = list.push(space().height(8));
                    }
                    list = list.push(component::section(group));
                    heading = false;
                    found = true;
                }
                let active = editor
                    .session
                    .as_ref()
                    .is_some_and(|s| s.window == id && s.action == action);
                let caption = if active {
                    editor
                        .session
                        .as_ref()
                        .and_then(|s| s.conflict.as_ref())
                        .and_then(|p| p.conflicts.first())
                        .map_or_else(|| "Press shortcut…".into(), |(b, _)| b.label())
                } else if key.is_empty() {
                    "Add".to_owned()
                } else {
                    key
                };
                let mut line = row![container(ui::styled(title, Type::BodyMedium)).width(Fill)]
                    .align_y(Center)
                    .spacing(4);
                if !active && shortcuts::customized(&self.settings.keys, action) {
                    line = line.push(
                        ui::button(ButtonKind::Text, "Reset")
                            .size(ExtraSmall)
                            .on_press(send(Edit::Reset(action))),
                    );
                }
                list = list.push(
                    line.push(
                        ui::button(
                            if active {
                                ButtonKind::Filled
                            } else {
                                ButtonKind::Outlined
                            },
                            caption,
                        )
                        .size(ExtraSmall)
                        .width(if active { 154. } else { 100. })
                        .on_press(send(Edit::Record(action))),
                    ),
                );
            }
        }
        if !found {
            list = list.push(ui::styled("No matching shortcuts", Type::BodyMedium));
        }
        list
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod native {
    use super::*;
    use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags as Flags};
    use std::ptr::NonNull;

    /// An app-local monitor runs before NSMenu performs its equivalents.
    /// It lives only for this key window's recording or conflict prompt.
    pub(super) struct Capture(Retained<AnyObject>);

    impl Capture {
        pub(super) fn start(id: window::Id) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let window = NSApplication::sharedApplication(mtm).keyWindow()?;
            let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit supplies a live event on the main thread.
                let e = unsafe { event.as_ref() };
                if !window.isKeyWindow() || e.window(mtm).is_some_and(|w| w != window) {
                    return event.as_ptr();
                }
                if !e.isARepeat() {
                    let mut modifiers = Modifiers::empty();
                    for (flag, bit) in [
                        (Flags::Command, Modifiers::LOGO),
                        (Flags::Control, Modifiers::CTRL),
                        (Flags::Option, Modifiers::ALT),
                        (Flags::Shift, Modifiers::SHIFT),
                    ] {
                        modifiers.set(bit, e.modifierFlags().contains(flag));
                    }
                    let key = match e.keyCode() {
                        53 => Key::Named(Named::Escape),
                        51 => Key::Named(Named::Backspace),
                        117 => Key::Named(Named::Delete),
                        36 | 76 => Key::Named(Named::Enter),
                        48 => Key::Named(Named::Tab),
                        49 => Key::Named(Named::Space),
                        123 => Key::Named(Named::ArrowLeft),
                        124 => Key::Named(Named::ArrowRight),
                        125 => Key::Named(Named::ArrowDown),
                        126 => Key::Named(Named::ArrowUp),
                        _ => e
                            .charactersByApplyingModifiers(Flags::empty())
                            .or_else(|| e.charactersIgnoringModifiers())
                            .map_or(Key::Unidentified, |chars| {
                                Key::Character(chars.to_string().into())
                            }),
                    };
                    crate::post(External::RecordedKey(id, key, modifiers));
                }
                std::ptr::null_mut()
            });
            // SAFETY: a local monitor returns the supplied event or nil.
            unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
            }
            .map(Self)
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            // SAFETY: this is the monitor returned for this recording.
            unsafe { NSEvent::removeMonitor(&self.0) };
        }
    }
}
