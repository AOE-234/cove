//! Shared cascading "Open File" submenu for the `…` (More) menu across PDF,
//! Markdown, Photo, and SVG windows.
//!
//! Mirrors the `Page tools` hover/pin flyout interaction:
//! `Open File` -> `Open in New Tab` / `Open in New Window` -> Recent Files + `Open from Finder…`.
use std::path::PathBuf;

use iced::widget::{Column, Row, button, container, mouse_area, space, text};
use iced::{Center, Element, Fill, Padding};

use crate::ui::{self, Icon, icon, reading as bar};

use super::popover::{Placement, anchored_popover};

/// Whether a file chosen from the `…` Open File menu opens in a new tab or a new window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenTarget {
    NewTab,
    NewWindow,
}

/// Interactive events produced by the shared cascading `Open File` submenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenMenuEvent {
    HoverRoot,
    PinRoot,
    LeaveRoot,
    HoverTarget(OpenTarget),
    PinTarget(OpenTarget),
    LeaveTarget(OpenTarget),
    OpenRecent(OpenTarget, PathBuf),
    OpenFinder(OpenTarget),
}

/// Action returned when the user picks a recent file or `Open from Finder…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenRequest {
    Recent(OpenTarget, PathBuf),
    Finder(OpenTarget),
}

/// Hover/pin state for the cascading `Open File` submenu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenMenuState {
    pub root_open: bool,
    pub root_pinned: bool,
    pub target: Option<OpenTarget>,
    pub target_pinned: bool,
}

impl OpenMenuState {
    pub fn close(&mut self) {
        self.root_open = false;
        self.root_pinned = false;
        self.target = None;
        self.target_pinned = false;
    }

    pub fn is_open(&self) -> bool {
        self.root_open
    }

    pub fn apply(&mut self, event: OpenMenuEvent) -> Option<OpenRequest> {
        match event {
            OpenMenuEvent::HoverRoot => {
                self.root_open = true;
                None
            }
            OpenMenuEvent::PinRoot => {
                if self.root_open && self.root_pinned {
                    self.close();
                } else {
                    self.root_open = true;
                    self.root_pinned = true;
                }
                None
            }
            OpenMenuEvent::LeaveRoot => {
                if !self.root_pinned && self.target.is_none() {
                    self.close();
                }
                None
            }
            OpenMenuEvent::HoverTarget(target) => {
                self.root_open = true;
                if self.target != Some(target) {
                    self.target = Some(target);
                    self.target_pinned = false;
                }
                None
            }
            OpenMenuEvent::PinTarget(target) => {
                if self.target == Some(target) && self.target_pinned {
                    self.target = None;
                    self.target_pinned = false;
                } else {
                    self.root_open = true;
                    self.root_pinned = true;
                    self.target = Some(target);
                    self.target_pinned = true;
                }
                None
            }
            OpenMenuEvent::LeaveTarget(target) => {
                if self.target == Some(target) && !self.target_pinned {
                    self.target = None;
                }
                None
            }
            OpenMenuEvent::OpenRecent(target, path) => {
                self.close();
                Some(OpenRequest::Recent(target, path))
            }
            OpenMenuEvent::OpenFinder(target) => {
                self.close();
                Some(OpenRequest::Finder(target))
            }
        }
    }
}

fn flyout_row<'a, M: Clone + 'a>(
    leading: impl Into<Element<'a, M>>,
    label_text: String,
    trailing: impl Into<Element<'a, M>>,
    active: bool,
) -> iced::widget::Button<'a, M> {
    let icon_slot = container(leading.into()).width(15).center_x(15);
    button(
        Row::new()
            .push(icon_slot)
            .push(
                text(label_text)
                    .size(12)
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::None),
            )
            .push(space::horizontal())
            .push(trailing.into())
            .align_y(Center)
            .height(Fill)
            .spacing(7),
    )
    .width(Fill)
    .height(26.)
    .padding([0, 7])
    .style(move |t, s| bar::menu_row_style(t, s, active))
}

fn format_icon<'a, M: 'a>(path: &std::path::Path) -> Element<'a, M> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let sf = match ext.as_str() {
        "pdf" => "doc.richtext",
        "md" | "markdown" | "txt" => "doc.text",
        "svg" | "png" | "jpg" | "jpeg" | "webp" | "heic" | "gif" | "tiff" => "photo",
        _ => "doc",
    };
    container(bar::sf_symbol(
        sf,
        Icon::Draft,
        12.5,
        15,
        false,
        bar::SymbolTint::Ink,
    ))
    .center_x(15)
    .center_y(15)
    .into()
}

fn fit_recent_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= 28 {
        return name.to_owned();
    }
    if let Some(dot) = name.rfind('.')
        && dot > 0
        && dot < name.len() - 1
    {
        let ext = &name[dot..];
        let ext_len = ext.chars().count();
        if ext_len <= 8 {
            let keep = 27usize.saturating_sub(ext_len);
            let stem: String = name[..dot].chars().take(keep).collect();
            return format!("{stem}…{ext}");
        }
    }
    let head: String = chars.into_iter().take(27).collect();
    format!("{head}…")
}

fn recents_panel<'a, M: Clone + 'a>(
    target: OpenTarget,
    recents: &[(String, PathBuf)],
    map: impl Fn(OpenMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    let mut items = Column::new().spacing(2).width(Fill);
    let header_text = if recents.is_empty() {
        "No recent files"
    } else {
        "Recent Files"
    };
    items = items.push(
        container(
            text(header_text)
                .size(11.0)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                }),
        )
        .padding(Padding {
            top: 3.0,
            right: 7.0,
            bottom: 3.0,
            left: 7.0,
        }),
    );

    for (name, path) in recents.iter().take(7) {
        let display = fit_recent_name(name);
        items = items.push(
            flyout_row(format_icon(path), display, space(), false)
                .on_press(map(OpenMenuEvent::OpenRecent(target, path.clone()))),
        );
    }

    items = items.push(
        container(space())
            .width(Fill)
            .height(1)
            .padding([3, 0])
            .style(|theme| container::Style::default().background(bar::hairline(theme))),
    );

    let finder_label = if cfg!(target_os = "macos") {
        "Open from Finder…"
    } else {
        "Open File…"
    };
    let shortcut = if target == OpenTarget::NewTab {
        crate::shortcuts::label(crate::shortcuts::Action::NewTab).unwrap_or_default()
    } else {
        String::new()
    };
    let trailing: Element<'a, M> = if shortcut.is_empty() {
        space().into()
    } else {
        text(shortcut)
            .size(bar::MENU_SHORTCUT_SIZE)
            .style(|t| text::Style {
                color: Some(bar::paper_hint(t)),
            })
            .into()
    };
    items = items.push(
        flyout_row(
            bar::sf_symbol(
                "folder",
                Icon::FolderOpen,
                12.5,
                15,
                false,
                bar::SymbolTint::Ink,
            ),
            finder_label.to_owned(),
            trailing,
            false,
        )
        .on_press(map(OpenMenuEvent::OpenFinder(target))),
    );

    container(items)
        .width(Fill)
        .padding(6)
        .style(bar::menu_surface)
        .into()
}

fn target_row<'a, M: Clone + 'a>(
    state: &'a OpenMenuState,
    recents: &'a [(String, PathBuf)],
    target: OpenTarget,
    sf: &'static str,
    fallback: Icon,
    label_text: &'static str,
    left: bool,
    map: impl Fn(OpenMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    let open = state.target == Some(target);
    let pinned = open && state.target_pinned;
    let chevron = if left {
        Icon::ChevronLeft
    } else {
        Icon::ChevronRight
    };
    let row = flyout_row(
        bar::sf_symbol(sf, fallback, 12.5, 15, false, bar::SymbolTint::Ink),
        label_text.to_owned(),
        icon::icon(chevron, 15).style(move |theme| text::Style {
            color: Some(if pinned {
                bar::accent(theme)
            } else {
                bar::paper_hint(theme)
            }),
        }),
        open,
    )
    .on_press(map(OpenMenuEvent::PinTarget(target)));

    let anchor: Element<'a, M> = if open {
        mouse_area(row).into()
    } else {
        mouse_area(row)
            .on_enter(map(OpenMenuEvent::HoverTarget(target)))
            .on_move(move |_| map(OpenMenuEvent::HoverTarget(target)))
            .into()
    };

    let content = open.then(|| recents_panel(target, recents, map));
    anchored_popover(
        anchor,
        content,
        Placement::Submenu {
            left,
            pinned,
            width: 248.,
            inset: 6.,
        },
        true,
        map(OpenMenuEvent::LeaveTarget(target)),
    )
}

/// Renders the `"Open File"` row inside any format's `…` (More) menu, matching
/// the `Page tools` hover/pin flyout behavior and cascading into
/// `Open in New Tab` / `Open in New Window` -> Recents + `Open from Finder…`.
pub fn open_file_row<'a, M: Clone + 'a>(
    state: &'a OpenMenuState,
    recents: &'a [(String, PathBuf)],
    left: bool,
    parent_inset: f32,
    map: impl Fn(OpenMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    let open = state.root_open;
    let pinned = state.root_pinned;
    let chevron = if left {
        Icon::ChevronLeft
    } else {
        Icon::ChevronRight
    };
    let row = flyout_row(
        icon::icon(Icon::FolderOpen, 15),
        "Open File".to_owned(),
        icon::icon(chevron, 15).style(move |theme| text::Style {
            color: Some(if pinned {
                bar::accent(theme)
            } else {
                bar::paper_hint(theme)
            }),
        }),
        open,
    )
    .on_press(map(OpenMenuEvent::PinRoot));

    let anchor: Element<'a, M> = if open {
        mouse_area(row).into()
    } else {
        mouse_area(row)
            .on_enter(map(OpenMenuEvent::HoverRoot))
            .on_move(move |_| map(OpenMenuEvent::HoverRoot))
            .into()
    };

    let content = open.then(|| {
        let rows = Column::new()
            .push(target_row(
                state,
                recents,
                OpenTarget::NewTab,
                "plus.square.on.square",
                Icon::Add,
                "Open in New Tab",
                left,
                map,
            ))
            .push(target_row(
                state,
                recents,
                OpenTarget::NewWindow,
                "macwindow.badge.plus",
                Icon::OpenInNew,
                "Open in New Window",
                left,
                map,
            ));
        container(rows)
            .width(Fill)
            .padding(6)
            .style(bar::menu_surface)
            .into()
    });

    anchored_popover(
        anchor,
        content,
        Placement::Submenu {
            left,
            pinned: pinned || state.target.is_some(),
            width: 204.,
            inset: parent_inset,
        },
        true,
        map(OpenMenuEvent::LeaveRoot),
    )
}

/// Hover/pin state for the compact `Split View` submenu (`Side by Side` / `Top & Bottom`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SplitMenuState {
    pub open: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitMenuEvent {
    Hover,
    Pin,
    Leave,
    Choose(prev_store::settings::SplitOrientation),
}

impl SplitMenuState {
    pub fn close(&mut self) {
        self.open = false;
        self.pinned = false;
    }

    pub fn apply(&mut self, event: SplitMenuEvent) -> Option<prev_store::settings::SplitOrientation> {
        match event {
            SplitMenuEvent::Hover => {
                self.open = true;
                None
            }
            SplitMenuEvent::Pin => {
                if self.open && self.pinned {
                    self.close();
                } else {
                    self.open = true;
                    self.pinned = true;
                }
                None
            }
            SplitMenuEvent::Leave => {
                if !self.pinned {
                    self.close();
                }
                None
            }
            SplitMenuEvent::Choose(orientation) => {
                self.close();
                Some(orientation)
            }
        }
    }
}

/// Renders the combined `"Split View"` flyout row inside any format's `…` (More)
/// menu (matching `Page tools`), expanding into `"Side by Side"` (`⌘\`) and
/// `"Top & Bottom"`.
#[allow(clippy::too_many_arguments)]
pub fn split_view_row<'a, M: Clone + 'a>(
    state: &'a SplitMenuState,
    split_active: bool,
    split_orientation: prev_store::settings::SplitOrientation,
    shortcut: &str,
    left: bool,
    parent_inset: f32,
    map: impl Fn(SplitMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    use prev_store::settings::SplitOrientation;

    let open = state.open;
    let pinned = state.pinned;
    let chevron = if left {
        Icon::ChevronLeft
    } else {
        Icon::ChevronRight
    };
    let lead_sf = match split_orientation {
        SplitOrientation::Vertical => "rectangle.split.2x1",
        SplitOrientation::Horizontal => "rectangle.split.1x2",
    };
    let row = flyout_row(
        bar::sf_symbol(
            lead_sf,
            Icon::TwoPager,
            12.5,
            15,
            false,
            if split_active {
                bar::SymbolTint::Active
            } else {
                bar::SymbolTint::Ink
            },
        ),
        "Split View".to_owned(),
        icon::icon(chevron, 15).style(move |theme| text::Style {
            color: Some(if pinned || split_active {
                bar::accent(theme)
            } else {
                bar::paper_hint(theme)
            }),
        }),
        open || split_active,
    )
    .on_press(map(SplitMenuEvent::Pin));

    let anchor: Element<'a, M> = if open {
        mouse_area(row).into()
    } else {
        mouse_area(row)
            .on_enter(map(SplitMenuEvent::Hover))
            .on_move(move |_| map(SplitMenuEvent::Hover))
            .into()
    };

    let vert_active = split_active && split_orientation == SplitOrientation::Vertical;
    let horiz_active = split_active && split_orientation == SplitOrientation::Horizontal;
    let shortcut_owned = shortcut.to_owned();

    let content = open.then(|| {
        let side_trailing: Element<'a, M> = if shortcut_owned.is_empty() {
            space().into()
        } else {
            text(shortcut_owned)
                .size(bar::MENU_SHORTCUT_SIZE)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
                .into()
        };
        let rows = Column::new()
            .push(
                flyout_row(
                    bar::sf_symbol(
                        "rectangle.split.2x1",
                        Icon::TwoPager,
                        12.5,
                        15,
                        false,
                        if vert_active {
                            bar::SymbolTint::Active
                        } else {
                            bar::SymbolTint::Ink
                        },
                    ),
                    "Side by Side".to_owned(),
                    side_trailing,
                    vert_active,
                )
                .on_press(map(SplitMenuEvent::Choose(SplitOrientation::Vertical))),
            )
            .push(
                flyout_row(
                    bar::sf_symbol(
                        "rectangle.split.1x2",
                        Icon::TwoPager,
                        12.5,
                        15,
                        false,
                        if horiz_active {
                            bar::SymbolTint::Active
                        } else {
                            bar::SymbolTint::Ink
                        },
                    ),
                    "Top & Bottom".to_owned(),
                    space(),
                    horiz_active,
                )
                .on_press(map(SplitMenuEvent::Choose(SplitOrientation::Horizontal))),
            );
        container(rows)
            .width(Fill)
            .padding(6)
            .style(bar::menu_surface)
            .into()
    });

    anchored_popover(
        anchor,
        content,
        Placement::Submenu {
            left,
            pinned,
            width: 196.,
            inset: parent_inset,
        },
        true,
        map(SplitMenuEvent::Leave),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_menu_hover_pin_and_selection_state_machine() {
        let mut state = OpenMenuState::default();
        assert!(!state.is_open());

        assert_eq!(state.apply(OpenMenuEvent::HoverRoot), None);
        assert!(state.root_open);
        assert!(!state.root_pinned);

        assert_eq!(
            state.apply(OpenMenuEvent::HoverTarget(OpenTarget::NewWindow)),
            None
        );
        assert_eq!(state.target, Some(OpenTarget::NewWindow));

        // Leaving root while a child target is open keeps root alive
        assert_eq!(state.apply(OpenMenuEvent::LeaveRoot), None);
        assert!(state.root_open);

        // Pinning a target pins both root and target
        assert_eq!(
            state.apply(OpenMenuEvent::PinTarget(OpenTarget::NewTab)),
            None
        );
        assert!(state.root_pinned);
        assert_eq!(state.target, Some(OpenTarget::NewTab));
        assert!(state.target_pinned);

        // Picking a recent file closes the whole menu and returns the request
        let p = PathBuf::from("/tmp/Notes.md");
        assert_eq!(
            state.apply(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, p.clone())),
            Some(OpenRequest::Recent(OpenTarget::NewTab, p))
        );
        assert!(!state.is_open());
        assert_eq!(state.target, None);

        // Picking Open from Finder in New Window works identically
        assert_eq!(
            state.apply(OpenMenuEvent::OpenFinder(OpenTarget::NewWindow)),
            Some(OpenRequest::Finder(OpenTarget::NewWindow))
        );
        assert!(!state.is_open());
    }
}
