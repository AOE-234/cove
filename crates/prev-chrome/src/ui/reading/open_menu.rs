//! Shared cascading "Open File" submenu for the `…` (More) menu across PDF,
//! Markdown, Photo, and SVG windows.
//!
//! Mirrors the `Page tools` hover/pin flyout interaction:
//! `Open File` -> `Open in New Tab` / `Open in New Window` -> Recent Files + `Open from File Explorer…`.
use std::path::{Path, PathBuf};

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
    OpenExplorer(OpenTarget),
}

/// Action returned when the user picks a recent file or `Open from File Explorer…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenRequest {
    Recent(OpenTarget, PathBuf),
    Explorer(OpenTarget),
}

pub type OpenMenuState = super::cascade::Cascade<OpenTarget>;

impl OpenMenuEvent {
    pub(crate) fn opens_root(&self) -> bool {
        matches!(self, Self::PinRoot | Self::HoverRoot)
    }
}

impl OpenMenuState {
    pub fn apply(&mut self, event: OpenMenuEvent) -> Option<OpenRequest> {
        use super::cascade::Event::*;
        let change = match event {
            OpenMenuEvent::HoverRoot => Hover(None),
            OpenMenuEvent::PinRoot => Pin(None),
            OpenMenuEvent::LeaveRoot => Leave(None),
            OpenMenuEvent::HoverTarget(target) => Hover(Some(target)),
            OpenMenuEvent::PinTarget(target) => Pin(Some(target)),
            OpenMenuEvent::LeaveTarget(target) => Leave(Some(target)),
            OpenMenuEvent::OpenRecent(target, path) => {
                self.close();
                return Some(OpenRequest::Recent(target, path));
            }
            OpenMenuEvent::OpenExplorer(target) => {
                self.close();
                return Some(OpenRequest::Explorer(target));
            }
        };
        self.update(change);
        None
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

/// Keep the two existing row sizes. The tab menu has a little more space.
pub enum RecentMenu {
    Tab,
    Submenu,
}

/// The names of the folders `path` is in, nearest first, and after them its
/// drive, or the folder shared over the network and the computer sharing it.
fn folders(path: &Path) -> Vec<String> {
    use std::path::{Component, Prefix};
    let mut names = Vec::new();
    for part in path.parent().into_iter().flat_map(Path::components) {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy().into_owned()),
            Component::Prefix(drive) => match drive.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    names.push(format!("{}:", char::from(letter)));
                }
                Prefix::UNC(computer, shared) | Prefix::VerbatimUNC(computer, shared) => {
                    names
                        .extend([computer, shared].map(|name| name.to_string_lossy().into_owned()));
                }
                _ => {}
            },
            _ => {}
        }
    }
    names.reverse();
    names
}

/// Same names get just enough of the enclosing folders to tell them
/// apart. Work only with the paths already on hand, including offline ones.
pub fn distinguishing_folder<'a>(
    path: &Path,
    paths: impl IntoIterator<Item = &'a Path>,
) -> Option<String> {
    let mut parts = folders(path);
    let depth = paths
        .into_iter()
        .filter(|&other| other != path && other.file_name() == path.file_name())
        .map(|other| {
            1 + parts
                .iter()
                .zip(&folders(other))
                .take_while(|(a, b)| a == b)
                .count()
        })
        .max()?;
    parts.truncate(depth);
    Some(parts.join(" ‹ "))
}

/// Where a file lives, read outer to inner as File Explorer's path bar
/// does ("Desktop › Biology › Final Exam"), without the home folder and with
/// long paths shortened in the middle.
pub fn explorer_location(path: &Path, home: Option<&Path>) -> String {
    const ROOM: usize = 54;
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let names = |p: &Path| -> Vec<String> {
        p.components()
            .filter_map(|part| match part {
                std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    };
    let mut parts = match home.and_then(|home| parent.strip_prefix(home).ok()) {
        Some(inside) if inside.as_os_str().is_empty() => vec!["Home".to_owned()],
        Some(inside) => names(inside),
        // Its drive, or the computer that shares it.
        None => {
            let drive = parent.components().next().and_then(|part| match part {
                std::path::Component::Prefix(drive) => Some(
                    drive
                        .as_os_str()
                        .to_string_lossy()
                        .trim_start_matches('\\')
                        .to_owned(),
                ),
                _ => None,
            });
            drive.into_iter().chain(names(parent)).collect()
        }
    };
    let joined = |parts: &[String]| parts.join(" › ");
    if parts.len() > 2 && joined(&parts).chars().count() > ROOM {
        // Keep the outermost folder and as many of the innermost as fit.
        let mut kept = vec![
            parts.remove(0),
            "…".to_owned(),
            parts.pop().unwrap_or_default(),
        ];
        while let Some(next) = parts.pop() {
            kept.insert(2, next);
            if joined(&kept).chars().count() > ROOM {
                kept.remove(2);
                break;
            }
        }
        return joined(&kept);
    }
    joined(&parts)
}

/// A recent file's location for its hover card, and whether it has gone.
/// No drive is asked here, so a server that is away cannot stall the menu: the
/// last look at it counts.
pub fn recent_detail(path: &Path) -> (String, bool) {
    let home = prev_store::paths::home();
    let missing = crate::recents::gone(path);
    (explorer_location(path, home.as_deref()), missing)
}

pub fn recent_row<'a, M: Clone + 'a>(
    menu: RecentMenu,
    name: &str,
    path: &Path,
    recents: &[(String, PathBuf)],
    open: M,
) -> Element<'a, M> {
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
    let (size, side, gap, height, room) = match menu {
        RecentMenu::Tab => (12.5, 16, 8., 28, 198.),
        // 248 pt wide, less 12 panel padding, two end insets, icon and gap.
        RecentMenu::Submenu => (12., 15, 7., 26, 200.),
    };
    let folder = distinguishing_folder(path, recents.iter().take(7).map(|(_, p)| p.as_path()));
    let (display, _) = bar::file_label(name, folder.as_deref(), size, room);
    let icon = container(bar::symbol(
        sf,
        Icon::Draft,
        f64::from(size) + 0.5,
        side,
        false,
        bar::SymbolTint::Ink,
    ))
    .center_x(side as f32)
    .center_y(side as f32);
    let label = text(display)
        .font(ui::font::TEXT)
        .size(size)
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None);
    let row = button(
        iced::widget::row![icon, label]
            .spacing(gap)
            .align_y(Center)
            .height(Fill),
    )
    .width(Fill)
    .height(height)
    .padding([0., gap])
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press(open);
    let placement = match menu {
        RecentMenu::Tab => bar::FilePlacement::Menu,
        RecentMenu::Submenu => bar::FilePlacement::Submenu,
    };
    let name = path
        .file_name()
        .map_or_else(|| name.to_owned(), |n| n.to_string_lossy().into_owned());
    let (location, missing) = recent_detail(path);
    bar::recent_reveal(row, name, location, missing, placement)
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
        items = items.push(recent_row(
            RecentMenu::Submenu,
            name,
            path,
            recents,
            map(OpenMenuEvent::OpenRecent(target, path.clone())),
        ));
    }

    items = items.push(
        container(space())
            .width(Fill)
            .height(1)
            .padding([3, 0])
            .style(|theme| container::Style::default().background(bar::hairline(theme))),
    );

    let explorer_label = "Open from File Explorer…".to_owned();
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
    items = items.push(bar::controls::explain(
        flyout_row(
            bar::symbol(
                "folder",
                Icon::FolderOpen,
                12.5,
                15,
                false,
                bar::SymbolTint::Ink,
            ),
            explorer_label.to_owned(),
            trailing,
            false,
        )
        .on_press(map(OpenMenuEvent::OpenExplorer(target))),
        match target {
            OpenTarget::NewTab => "Choose a file to open in a new tab.",
            OpenTarget::NewWindow => "Choose a file to open in a separate window.",
        },
    ));

    bar::document::menu_padded(items, 248., 6.)
}

fn flyout_chevron<'a, M: 'a>(pinned: bool) -> Element<'a, M> {
    icon::icon(Icon::ChevronLeft, 15)
        .style(move |theme| text::Style {
            color: Some(if pinned {
                bar::accent(theme)
            } else {
                bar::paper_hint(theme)
            }),
        })
        .into()
}

fn hover_anchor<'a, M: Clone + 'a>(
    row: impl Into<Element<'a, M>>,
    open: bool,
    on_hover: M,
) -> Element<'a, M> {
    if open {
        mouse_area(row).into()
    } else {
        mouse_area(row)
            .on_enter(on_hover.clone())
            .on_move(move |_| on_hover.clone())
            .into()
    }
}

fn target_row<'a, M: Clone + 'a>(
    state: &'a OpenMenuState,
    recents: &'a [(String, PathBuf)],
    target: OpenTarget,
    sf: &'static str,
    fallback: Icon,
    label_text: &'static str,
    map: impl Fn(OpenMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    let open = state.target == Some(target);
    let pinned = open && state.target_pinned;
    // Preserve the full action and its arrow at the minimum window
    // width. The decorative file icon can give up its slot first.
    let row = iced::widget::responsive(move |size| {
        let arrow = flyout_chevron(pinned);
        let row = if size.width >= 179. {
            flyout_row(
                bar::symbol(sf, fallback, 12.5, 15, false, bar::SymbolTint::Ink),
                label_text.to_owned(),
                arrow,
                open,
            )
        } else {
            button(
                iced::widget::row![
                    text(label_text).size(12).wrapping(text::Wrapping::None),
                    space::horizontal(),
                    arrow
                ]
                .height(Fill)
                .align_y(Center),
            )
            .width(Fill)
            .height(26)
            .padding([0, 4])
            .style(move |t, status| bar::menu_row_style(t, status, open))
        };
        row.on_press(map(OpenMenuEvent::PinTarget(target))).into()
    })
    .width(Fill)
    .height(26);

    let anchor = hover_anchor(row, open, map(OpenMenuEvent::HoverTarget(target)));
    let content = open.then(|| recents_panel(target, recents, map));
    anchored_popover(
        anchor,
        content,
        Placement::Submenu {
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
/// `Open in New Tab` / `Open in New Window` -> Recents + `Open from File Explorer…`.
pub fn open_file_row<'a, M: Clone + 'a>(
    state: &'a OpenMenuState,
    recents: &'a [(String, PathBuf)],
    parent_inset: f32,
    map: impl Fn(OpenMenuEvent) -> M + Copy + 'a,
) -> Element<'a, M> {
    let open = state.root_open;
    let pinned = state.root_pinned;
    let row = flyout_row(
        icon::icon(Icon::FolderOpen, 15),
        "Open File".to_owned(),
        flyout_chevron(pinned),
        open,
    )
    .on_press(map(OpenMenuEvent::PinRoot));

    let anchor = hover_anchor(row, open, map(OpenMenuEvent::HoverRoot));

    let content = open.then(|| {
        let rows = Column::new()
            .push(target_row(
                state,
                recents,
                OpenTarget::NewTab,
                "plus.square.on.square",
                Icon::Add,
                "Open in New Tab",
                map,
            ))
            .push(target_row(
                state,
                recents,
                OpenTarget::NewWindow,
                "macwindow.badge.plus",
                Icon::OpenInNew,
                "Open in New Window",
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
            pinned,
            width: 204.,
            inset: parent_inset,
        },
        true,
        map(OpenMenuEvent::LeaveRoot),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_file_locations_read_like_explorer() {
        let home = Some(Path::new(r"C:\Users\Sam"));
        let at = |p: &str| explorer_location(Path::new(p), home);
        assert_eq!(
            at(r"C:\Users\Sam\Desktop\Biology\Final Exam\Key.pdf"),
            "Desktop › Biology › Final Exam"
        );
        assert_eq!(at(r"C:\Users\Sam\Notes.md"), "Home");
        assert_eq!(
            at(r"C:\Users\Sam\OneDrive\Grading\a.pdf"),
            "OneDrive › Grading"
        );
        assert_eq!(at(r"E:\Exams\a.pdf"), "E: › Exams");
        assert_eq!(at(r"\\Server\Share\Exams\a.pdf"), r"Server\Share › Exams");
        let long = at(
            r"C:\Users\Sam\Documents\Courses 2026\Introductory Biology\Exam Four\Submitted Papers\Second Round\a.pdf",
        );
        assert!(
            long.starts_with("Documents › … › ") && long.ends_with("Second Round"),
            "{long}"
        );
        assert!(long.chars().count() <= 54, "{long}");
    }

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
        let p = PathBuf::from(r"C:\work\Notes.md");
        assert_eq!(
            state.apply(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, p.clone())),
            Some(OpenRequest::Recent(OpenTarget::NewTab, p))
        );
        assert!(!state.is_open());
        assert_eq!(state.target, None);

        // Picking Open from File Explorer in New Window works identically
        assert_eq!(
            state.apply(OpenMenuEvent::OpenExplorer(OpenTarget::NewWindow)),
            Some(OpenRequest::Explorer(OpenTarget::NewWindow))
        );
        assert!(!state.is_open());
    }
}
