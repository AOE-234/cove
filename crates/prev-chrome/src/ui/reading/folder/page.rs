//! What the folder owes the page beside it: room for notices, and a way on
//! from a file that cannot be shown.
use super::{column, *};
use crate::ui::component;
use iced::Padding;
use std::path::Path;

/// A top or bottom drawer's height.
pub(super) const DRAWER: f32 = 197.6;

/// Why a file cannot be shown: in plain words, and as the reader put it.
#[derive(Debug, Clone, Default)]
pub struct Trouble {
    says: String,
    details: String,
}

impl Trouble {
    /// `damaged` is what to say of a file that can be read but not shown.
    pub fn new(path: &Path, damaged: String, details: String) -> Self {
        use std::io::ErrorKind::NotFound;
        let says = match std::fs::File::open(path).and_then(|file| file.metadata()) {
            Ok(info) if info.len() == 0 => crate::fl!("file-empty"),
            Ok(_) => damaged,
            Err(error) if error.kind() == NotFound => crate::fl!("file-gone"),
            Err(_) => crate::fl!("file-no-access"),
        };
        Self { says, details }
    }
}

impl Folder {
    /// Whether there is another file to go to.
    pub(super) fn steps(&self) -> bool {
        self.files.len() > 1 && self.current < self.files.len()
    }

    /// Whether the folder's own sidebar stands beside the page.
    pub fn sidebar_shown(&self) -> bool {
        self.prefs.sidebar && self.steps()
    }

    /// What stands around the bar, `panels` and its own, and where it docks.
    pub(super) fn around(&self, panels: u8) -> u16 {
        u16::from(panels) | u16::from(self.sidebar_shown()) << 8 | (self.prefs.edge as u16) << 9
    }

    fn bar_on(&self) -> bool {
        self.files.len() > 1 && self.prefs.mode != Mode::Off
    }

    /// The room the page keeps for a bar along the bottom.
    pub fn clearance(&self) -> f32 {
        if self.bar_on() && self.prefs.edge == Edge::Bottom {
            REACH
        } else {
            0.
        }
    }

    /// The side bar, its inset and an 8 pt gap, where its drawer starts.
    pub(super) fn beside(&self) -> f32 {
        self.side_width() + 6. + INSET + 8.
    }

    /// The room a notice leaves for the bar and its open drawer, or for a
    /// markup bar floating along the bottom.
    pub fn notice_room(&self, floating_bar: bool) -> Padding {
        let mut room = Padding::ZERO.bottom(component::floating_room(floating_bar));
        if !self.bar_on() {
            return room;
        }
        let beside = self.beside() + SIDE_DRAWER + 8.;
        match self.prefs.edge {
            Edge::Bottom => {
                let drawer = if self.panel { DRAWER + 8. } else { 0. };
                room.bottom = room.bottom.max(REACH + drawer);
            }
            Edge::Left if self.panel => room.left = beside,
            Edge::Right if self.panel => room.right = beside,
            _ => {}
        }
        room
    }

    /// `page` with its notice, if any, above that room.
    pub fn with_notice<'a, M: Clone + 'a>(
        &self,
        page: Element<'a, M>,
        notice: Option<&'a str>,
        dismiss: M,
        floating_bar: bool,
    ) -> Element<'a, M> {
        component::snackbar(page, notice, dismiss, self.notice_room(floating_bar))
    }

    /// The page for a file that cannot be shown.
    pub fn trouble<'a, M: Clone + 'a>(
        &'a self,
        path: &Path,
        trouble: &'a Trouble,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let chevron = if self.details {
            "chevron.down"
        } else {
            "chevron.right"
        };
        let details = button(
            row![
                text(crate::fl!("file-details")).size(12.5),
                symbol(chevron, SymbolTint::Hint)
            ]
            .spacing(5)
            .align_y(Center),
        )
        .padding([4, 8])
        .on_press(Action::Details)
        .style(|t, s| bar::sidebar_row_style(t, s, false));
        let details = column![details]
            .extend(self.details.then(|| {
                text(trouble.details.as_str())
                    .size(12)
                    .style(hint)
                    .center()
                    .into()
            }))
            .spacing(4)
            .align_x(Center);
        component::empty_state_with(
            Icon::BrokenImage,
            name.into_owned(),
            trouble.says.as_str(),
            [
                self.ways_on(crate::ui::button::Kind::Filled, send),
                Element::from(details).map(move |a| send(Outside::new(a))),
            ],
        )
    }

    /// Next File, until the last one, and Show in File Explorer.
    pub fn ways_on<'a, M: Clone + 'a>(
        &'a self,
        next: crate::ui::button::Kind,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let press = |kind, label, action| {
            crate::ui::button(kind, label)
                .on_press(send(Outside::new(action)))
                .into()
        };
        row(self
            .neighbor(true)
            .map(|_| press(next, crate::fl!("folder-next-file"), Action::Step(true))))
        .push(press(
            crate::ui::button::Kind::Text,
            crate::fl!("menu-reveal"),
            Action::Reveal,
        ) as Element<'a, M>)
        .spacing(8)
        .into()
    }
}

/// An arrow's hover label: where it goes, and the key that does the same.
pub(super) fn step_tip(forward: bool, path: &Path) -> String {
    use crate::shortcuts;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.into_owned();
    if forward {
        let tip = crate::fl!("folder-next-tip", name = name);
        shortcuts::hint(tip, shortcuts::Action::NextFile)
    } else {
        let tip = crate::fl!("folder-previous-tip", name = name);
        shortcuts::hint(tip, shortcuts::Action::PreviousFile)
    }
}
