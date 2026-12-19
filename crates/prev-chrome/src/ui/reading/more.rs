//! The ⋯ menu frame, common rows and toolbar anchors. Readers insert their
//! own tools between Start, reading controls, file commands and the footer.
use super::{
    self as bar, Glyph,
    controls::{Commands, Control, Panel},
    document as doc, laser, open_menu,
    popover::{self, Placement},
    shell::ReaderShell,
};
use crate::{
    shortcuts::{self, Action},
    ui::{self, Icon},
};
use iced::widget::{Column, button, container, row, space, text};
use iced::{Center, Element, Fill};

const INSET: f32 = 9.;
pub const ROW_WIDTH: f32 = popover::MORE_WIDTH - 2. * INSET;

#[derive(Clone, Copy, PartialEq)]
pub enum Frame {
    Document,
    // The resizable toolbar keeps its vertical padding outside the scroller.
    Toolbar,
}

pub struct More<'a, O> {
    shell: &'a ReaderShell<O>,
    frame: Frame,
    pub commands: Commands,
}

impl<O> ReaderShell<O> {
    pub fn more_menu(&self, frame: Frame, child_open: bool) -> More<'_, O> {
        More {
            shell: self,
            frame,
            commands: self
                .reading
                .commands(self.open_menu.is_open() || child_open),
        }
    }
}

impl<'a, O> More<'a, O> {
    pub fn divider<M: 'a>(&self) -> Element<'a, M> {
        match self.frame {
            Frame::Document => doc::divider(),
            Frame::Toolbar => container(bar::rule()).padding([3, 0]).into(),
        }
    }

    pub fn start<M: Clone + 'a>(&self, start: M) -> Column<'a, M> {
        let title = crate::fl!("menu-start-screen");
        let help = "View recent documents and choose a file to open.";
        let (items, first) = match self.frame {
            Frame::Document => (
                Column::new(),
                self.commands
                    .row(Icon::GridView, title, "", Some(start), help),
            ),
            Frame::Toolbar => (
                Column::new().width(ROW_WIDTH),
                self.commands.help(
                    menu_row(ui::icon(Icon::GridView, 15), title, space(), false).on_press(start),
                    help,
                ),
            ),
        };
        items.push(first).push(self.divider())
    }

    /// The first two flyouts depend on the document. All three use the
    /// same hover, pin and dismissal rules.
    pub fn groups<M: Clone + 'a>(
        &self,
        mut items: Column<'a, M>,
        groups: [(Panel, &str); 2],
        split_active: bool,
        split_enabled: bool,
        send: fn(Control) -> M,
        panel: impl Fn(Panel) -> Element<'a, M>,
    ) -> Column<'a, M> {
        let group =
            |id, value, enabled| self.shell.reading.flyout(id, value, enabled, send, &panel);
        for (id, value) in groups {
            items = items.push(group(id, value, true));
        }
        items.push(group(
            Panel::Split,
            if split_active { "On" } else { "" },
            split_enabled,
        ))
    }

    pub fn undo_redo<M: Clone + 'a>(
        &self,
        state: crate::undo::UndoState,
        undo: (String, M),
        redo: (String, M),
    ) -> Element<'a, M> {
        self.commands.pair(
            (Icon::Undo, undo.0, Action::Undo, state.undo.map(|_| undo.1)),
            (Icon::Redo, redo.0, Action::Redo, state.redo.map(|_| redo.1)),
            state,
        )
    }

    pub fn export_print<M: Clone + 'a>(
        &self,
        export: (String, Option<M>),
        print: (String, Option<M>),
    ) -> Element<'a, M> {
        self.commands.pair(
            (Icon::FileExport, export.0, Action::Export, export.1),
            (Icon::Print, print.0, Action::Print, print.1),
            Default::default(),
        )
    }

    pub fn open_file<M: Clone + 'a>(
        &self,
        send: fn(open_menu::OpenMenuEvent) -> M,
    ) -> Element<'a, M> {
        open_menu::open_file_row(&self.shell.open_menu, &self.shell.recent_files, INSET, send)
    }

    pub fn laser_menu_row<M: Clone + 'a>(&self, toggle: Option<M>) -> Element<'a, M> {
        let enabled = toggle.is_some();
        let active = self.shell.laser.active && enabled;
        let tint = if active {
            bar::SymbolTint::Active
        } else {
            bar::SymbolTint::Ink
        };
        let icon = bar::laser_icon(15, tint);
        let title = crate::fl!("laser-pointer");
        let key = text(shortcuts::label(Action::LaserPointer).unwrap_or_default())
            .size(bar::MENU_SHORTCUT_SIZE)
            .style(move |t| text::Style {
                color: Some(doc::row_hint(t, enabled)),
            });
        let control = match self.frame {
            Frame::Toolbar => menu_row(icon, title, key, active),
            Frame::Document => {
                let label = text(title)
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .style(move |t| text::Style {
                        color: Some(if active { bar::accent(t) } else { bar::ink(t) }),
                    });
                row_button(
                    container(icon).width(15).center_x(15).center_y(15),
                    label,
                    key,
                    active,
                )
            }
        };
        self.commands.laser(control.on_press_maybe(toggle), active)
    }

    pub fn finish<M: Clone + 'a>(
        &self,
        _send: fn(Control) -> M,
        items: Column<'a, M>,
        tips: Option<M>,
        settings: M,
    ) -> Element<'a, M> {
        let footer = match tips {
            Some(tips) => self.commands.footer(tips, settings),
            None => self.commands.row(
                Icon::Settings,
                crate::fl!("menu-settings"),
                &shortcuts::label(Action::Settings).unwrap_or_default(),
                Some(settings),
                "Change how Cove looks and works.",
            ),
        };
        #[cfg(feature = "public-updates")]
        let items = match UPDATE_ROW.with_borrow(Clone::clone) {
            Some((title, trailing, help)) => {
                let hint = text(trailing).size(12).style(|theme| text::Style {
                    color: Some(bar::accent(theme)),
                });
                let button = menu_row(ui::icon(Icon::Refresh, 15), title.into(), hint, false);
                items.push(
                    self.commands
                        .help(button.on_press(_send(Control::UpdateCove)), help),
                )
            }
            None => items,
        };
        let items = items.push(self.divider()).push(footer);
        match self.frame {
            Frame::Document => doc::menu(items),
            Frame::Toolbar => container(super::modal::scroll(
                container(items).padding([0., INSET]),
                super::reading_scroll::Kind::Menu,
            ))
            .padding([INSET, 0.])
            .style(bar::menu_surface)
            .into(),
        }
    }
}

pub fn menu_row<'a, M: Clone + 'a>(
    icon: impl Into<Element<'a, M>>,
    name: String,
    trailing: impl Into<Element<'a, M>>,
    open: bool,
) -> iced::widget::Button<'a, M> {
    row_button(
        container(icon.into()).width(15).center_x(15),
        text(name).size(12).wrapping(text::Wrapping::None),
        trailing,
        open,
    )
}

fn row_button<'a, M: Clone + 'a>(
    icon: impl Into<Element<'a, M>>,
    label: impl Into<Element<'a, M>>,
    trailing: impl Into<Element<'a, M>>,
    open: bool,
) -> iced::widget::Button<'a, M> {
    button(
        row![
            icon.into(),
            label.into(),
            space::horizontal(),
            trailing.into()
        ]
        .align_y(Center)
        .height(Fill)
        .spacing(7),
    )
    .width(Fill)
    .height(26)
    .padding([0, 7])
    .style(move |t, s| bar::menu_row_style(t, s, open))
}

fn anchored<'a, M: Clone + 'a>(
    button: Element<'a, M>,
    menu: Option<Element<'a, M>>,
    placement: Placement,
    close: M,
    escape: Option<fn(M) -> M>,
) -> Element<'a, M> {
    match escape {
        Some(wrap) => popover::anchored_popover_escape(
            button,
            menu,
            placement,
            true,
            close.clone(),
            wrap(close),
        ),
        None => popover::anchored_popover(button, menu, placement, true, close),
    }
}

impl ReaderShell {
    pub fn more_button<'a, M: Clone + 'a>(
        &self,
        toggle: M,
        close: M,
        escape: Option<fn(M) -> M>,
        menu: impl FnOnce() -> Element<'a, M>,
    ) -> Element<'a, M> {
        let anchor = doc::tool(
            Glyph::More,
            crate::fl!("reading-more"),
            Some(toggle),
            self.overflow,
            doc::PITCH,
        );
        anchored(
            anchor,
            self.overflow.then(menu),
            Placement::DocumentMore,
            close,
            escape,
        )
    }

    pub fn split_button<'a, M: Clone + 'a>(
        &self,
        send: fn(Control) -> M,
        panel: impl FnOnce() -> Element<'a, M>,
    ) -> Element<'a, M> {
        let anchor = doc::tool(
            Glyph::Split,
            bar::split::tip(true),
            Some(send(Control::SplitOptions(true))),
            true,
            doc::PITCH,
        );
        self.reading.split_options_card(anchor, send, panel)
    }

    pub fn laser_toolbar_button<'a, M: Clone + 'a>(
        &'a self,
        hidden: bool,
        send: fn(laser::Event) -> M,
        escape: Option<fn(M) -> M>,
    ) -> Element<'a, M> {
        let tip = if self.laser.active {
            crate::fl!("laser-options")
        } else {
            shortcuts::hint(crate::fl!("laser-pointer"), Action::LaserPointer)
        };
        if hidden {
            return bar::boxed_glyph(
                Glyph::Laser,
                tip,
                Some(send(laser::Event::Toggle)),
                self.laser.active,
                doc::PITCH,
                bar::BarScale::Standard,
            );
        }
        let anchor = doc::tool(
            Glyph::Laser,
            tip,
            Some(send(laser::Event::Button)),
            self.laser.active,
            doc::PITCH,
        );
        anchored(
            anchor,
            self.laser
                .options_open
                .then(|| laser::options_card(&self.laser).map(send)),
            Placement::AnchoredCenter { width: ROW_WIDTH },
            send(laser::Event::CloseOptions),
            escape,
        )
    }
}

#[cfg(feature = "public-updates")]
pub type UpdateRow = (&'static str, String, &'static str);
#[cfg(feature = "public-updates")]
thread_local! {
    pub static UPDATE_ROW: std::cell::RefCell<Option<UpdateRow>> = const { std::cell::RefCell::new(None) };
}
