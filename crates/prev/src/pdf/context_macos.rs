//! The native menu for a secondary click on a PDF page.

#![allow(unsafe_code)]

use std::cell::Cell;

use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSApplication;

use super::layout::{MAX_ZOOM, MIN_ZOOM};
use super::viewer::PdfViewer;

/// The top layer over a PDF's page editors receives secondary presses before
/// the text input interprets Control-click as a primary caret movement.
pub(super) struct EditorMenu<'a> {
    pub viewer: &'a PdfViewer,
    pub modifiers: iced::keyboard::Modifiers,
}

impl iced::widget::canvas::Program<super::window::Message> for EditorMenu<'_> {
    type State = Option<iced::keyboard::Modifiers>;

    fn update(
        &self,
        modifiers: &mut Self::State,
        event: &iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<super::window::Message>> {
        use iced::widget::canvas::Action;
        use iced::{Event, keyboard, mouse};
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(new)) = event {
            *modifiers = Some(*new);
        }
        let Event::Mouse(mouse::Event::ButtonPressed(button)) = event else {
            return None;
        };
        if !secondary(*button, modifiers.unwrap_or(self.modifiers)) {
            return None;
        }
        let at = cursor.position_in(bounds)?;
        let x = at.x + self.viewer.view.x;
        let y = at.y + self.viewer.view.y;
        Some(if self.viewer.layout.hit(x, y).is_some() {
            Action::publish(super::window::Message::ContextMenu { x, y }).and_capture()
        } else {
            Action::capture()
        })
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &iced::Renderer,
        _: &iced::Theme,
        _: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        Vec::new()
    }
}

pub(super) fn secondary(button: iced::mouse::Button, modifiers: iced::keyboard::Modifiers) -> bool {
    button == iced::mouse::Button::Right
        || (button == iced::mouse::Button::Left && modifiers.control())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Copy,
    LookUp,
    Highlight,
    OpenLink,
    ZoomIn,
    ZoomOut,
    Back,
    Forward,
}

impl Command {
    fn label(self, text: &str) -> String {
        match self {
            Self::Copy => crate::fl!("menu-copy"),
            Self::LookUp => crate::fl!("pdf-look-up", text = excerpt(text)),
            Self::Highlight => crate::fl!("markup-tool-highlight"),
            Self::OpenLink => crate::fl!("pdf-open-link"),
            Self::ZoomIn => crate::fl!("menu-zoom-in"),
            Self::ZoomOut => crate::fl!("menu-zoom-out"),
            Self::Back => crate::fl!("menu-back"),
            Self::Forward => crate::fl!("menu-forward"),
        }
    }
}

fn excerpt(text: &str) -> String {
    let mut chars = text
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']));
    let mut preview: String = chars.by_ref().take(40).collect();
    preview.truncate(preview.trim_end().len());
    if chars.any(|c| c != ' ') {
        preview.push('…');
    }
    preview
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Item(Command, bool),
    Divider,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectedText {
    Empty,
    UnloadedPages,
    Ready,
}

fn entries(text: SelectedText, link: bool, zoom: f32, back: bool, forward: bool) -> Vec<Entry> {
    use Command::*;
    use Entry::*;
    let mut entries = Vec::new();
    if text != SelectedText::Empty {
        entries.push(Item(Copy, true));
    }
    if text == SelectedText::Ready {
        entries.extend([Item(LookUp, true), Item(Highlight, true)]);
    }
    if link {
        entries.push(Item(OpenLink, true));
    }
    if !entries.is_empty() {
        entries.push(Divider);
    }
    entries.extend([
        Item(ZoomIn, zoom < MAX_ZOOM),
        Item(ZoomOut, zoom > MIN_ZOOM),
        Item(Back, back),
        Item(Forward, forward),
    ]);
    entries
}

const PREFIX: &str = "prev-pdf-context-";

thread_local! {
    /// muda delivers the selected item while the native popup is tracking.
    static PICKED: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(crate) fn handle_event(id: &str) -> bool {
    let Some(index) = id.strip_prefix(PREFIX).and_then(|n| n.parse().ok()) else {
        return false;
    };
    PICKED.set(Some(index));
    true
}

fn page_entries(viewer: &PdfViewer, link: bool) -> (String, Vec<Entry>) {
    // Over a note or form field being edited, the menu leaves out what
    // acts on the page's selection, which is not the editor's.
    let editing = viewer.edit.text.is_some() || viewer.edit.field.is_some();
    // Copy fetches missing pages. Look Up and Highlight need the complete selection.
    let missing = !editing
        && viewer.selection.is_some_and(|s| {
            let (a, b) = (s.anchor.0, s.focus.0);
            (a.min(b)..=a.max(b)).any(|page| !viewer.texts.contains_key(&page))
        });
    let text = if missing || editing {
        None
    } else {
        viewer.selected_text()
    }
    .unwrap_or_default();
    let selection = if missing {
        SelectedText::UnloadedPages
    } else if text.trim().is_empty() {
        SelectedText::Empty
    } else {
        SelectedText::Ready
    };
    let entries = entries(
        selection,
        link,
        viewer.layout.zoom,
        viewer.can_go_back(),
        viewer.can_go_forward(),
    );
    (text, entries)
}

/// Tracks the menu on the originating window and returns the selected page action.
pub(super) fn choose(surface: usize, viewer: &PdfViewer, link: bool) -> Option<Command> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let window = app.keyWindow()?;
    let view = window.contentView()?;
    if Retained::as_ptr(&view) as usize != surface {
        return None;
    }
    let at = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let (text, entries) = page_entries(viewer, link);
    let menu = Menu::new();
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            Entry::Divider => menu.append(&PredefinedMenuItem::separator()).ok()?,
            Entry::Item(command, enabled) => {
                let label = command.label(&text).replace('&', "&&");
                menu.append(&MenuItem::with_id(
                    format!("{PREFIX}{index}"),
                    label,
                    *enabled,
                    None,
                ))
                .ok()?;
            }
        }
    }
    PICKED.set(None);
    // SAFETY: the retained content view belongs to this window on the main thread.
    unsafe { menu.show_context_menu_for_nsview(Retained::as_ptr(&view).cast(), None) };
    let Entry::Item(command, true) = entries.get(PICKED.take()?)? else {
        return None;
    };
    if *command == Command::LookUp {
        crate::lookup_macos::show(&text, (at.x, at.y), 14.0);
    }
    Some(*command)
}

#[cfg(test)]
mod tests {
    use super::Command::*;
    use super::Entry::*;
    use super::*;

    #[test]
    fn page_menu_follows_selection_link_zoom_and_history() {
        use SelectedText::*;
        let navigation = [
            Item(ZoomIn, true),
            Item(ZoomOut, true),
            Item(Back, false),
            Item(Forward, false),
        ];
        for (text, link, mut expected) in [
            (Empty, false, vec![]),
            (UnloadedPages, false, vec![Item(Copy, true), Divider]),
            (
                Ready,
                false,
                vec![
                    Item(Copy, true),
                    Item(LookUp, true),
                    Item(Highlight, true),
                    Divider,
                ],
            ),
            (Empty, true, vec![Item(OpenLink, true), Divider]),
            (
                Ready,
                true,
                vec![
                    Item(Copy, true),
                    Item(LookUp, true),
                    Item(Highlight, true),
                    Item(OpenLink, true),
                    Divider,
                ],
            ),
        ] {
            expected.extend(navigation);
            assert_eq!(entries(text, link, 1.0, false, false), expected);
        }
        assert_eq!(
            entries(Empty, false, MIN_ZOOM, true, false),
            [
                Item(ZoomIn, true),
                Item(ZoomOut, false),
                Item(Back, true),
                Item(Forward, false)
            ]
        );
        assert_eq!(
            entries(Empty, false, MAX_ZOOM, false, true),
            [
                Item(ZoomIn, false),
                Item(ZoomOut, true),
                Item(Back, false),
                Item(Forward, true)
            ]
        );
    }

    #[test]
    fn native_page_entries_examine_the_selected_pages_in_the_viewer() {
        let (_dir, pdf) = super::super::window::tests::open_test_pdf();
        let mut viewer = super::super::window::tests::test_viewer(pdf);
        viewer.select_all();
        viewer.texts.clear();
        let (text, entries) = page_entries(&viewer, false);
        assert!(text.is_empty());
        assert!(entries.contains(&Item(Copy, true)));
        assert!(!entries.contains(&Item(LookUp, true)));
        assert!(!entries.contains(&Item(Highlight, true)));
    }

    #[test]
    fn over_an_editor_the_menu_leaves_out_the_page_selection() {
        use crate::pdf::viewer::editing::{FieldEdit, TextEdit};
        use prev_pdf::annotation::{Annotation, Field, FieldKind, Kind};
        use prev_pdf::geometry::Rect;
        let (_dir, pdf) = super::super::window::tests::open_test_pdf();
        let mut viewer = super::super::window::tests::test_viewer(pdf);
        viewer.select_all();
        let (_, selecting) = page_entries(&viewer, false);
        assert!(selecting.contains(&Item(Copy, true)));
        let field = FieldEdit {
            page: 0,
            value: "B+".into(),
            field: Field {
                id: 1,
                name: "Grade".into(),
                kind: FieldKind::Text {
                    multiline: false,
                    password: false,
                },
                rect: Rect::new(40., 40., 150., 80.),
                value: "B+".into(),
                on_value: None,
                read_only: false,
                font_size: 12.0,
            },
        };
        let note = || {
            let mut annotation = Annotation::new("note", Kind::Note, Rect::new(10., 10., 25., 25.));
            annotation.contents = "Grade".into();
            TextEdit {
                page: 0,
                annotation,
                content: iced::widget::text_editor::Content::with_text("Grade"),
                runs: vec![],
                fresh: false,
            }
        };
        for editor in ["field", "note"] {
            if editor == "field" {
                viewer.edit.field = Some(field.clone());
            } else {
                viewer.edit.field = None;
                viewer.edit.text = Some(note());
            }
            for link in [false, true] {
                let (text, entries) = page_entries(&viewer, link);
                assert!(text.is_empty(), "{editor}");
                for command in [Copy, LookUp, Highlight] {
                    assert!(
                        !entries
                            .iter()
                            .any(|entry| matches!(entry, Item(c, _) if *c == command)),
                        "{editor}: {command:?}"
                    );
                }
                assert_eq!(entries.contains(&Item(OpenLink, true)), link, "{editor}");
                assert!(entries.contains(&Item(ZoomIn, true)), "{editor}");
                assert!(entries.contains(&Item(Back, false)), "{editor}");
            }
        }
    }

    #[test]
    fn lookup_preview_keeps_one_line_and_bounds_long_words() {
        assert_eq!(excerpt("  selected\n\t words "), "selected words");
        assert_eq!(excerpt(&"界".repeat(42)), format!("{}…", "界".repeat(40)));
    }
}
