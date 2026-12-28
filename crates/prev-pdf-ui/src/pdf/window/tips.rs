use super::*;
use crate::ui::reading as bar;
use bar::modal::{Tip, TipIcon, TipSheet};
pub(super) use bar::rule;

impl PdfWindow {
    pub(super) fn show_tips(&mut self, open: bool) -> Task<Message> {
        if open && (self.image_mode || self.rename_in_progress() || self.customizing.is_some()) {
            return Task::none();
        }
        self.tips = open;
        self.tips_more = false;
        if open {
            self.close_overflow();
            self.close_tool_menu();
            self.cancel_name_popover_if_not_renaming();
            Task::batch([
                self.search_dropdown(false),
                operation::snap_to("cove-tips-list", operation::RelativeOffset::START),
            ])
        } else {
            Task::none()
        }
    }

    pub(super) fn tips_key(&mut self, key: &Key) -> Option<Task<Message>> {
        let action = match key.as_ref() {
            Key::Named(Named::Enter) => self.show_tips(false),
            Key::Named(Named::Home) => {
                operation::snap_to("cove-tips-list", operation::RelativeOffset::START)
            }
            Key::Named(Named::End) => operation::snap_to_end("cove-tips-list"),
            Key::Named(Named::ArrowUp) => scroll_by(-LINE_SCROLL),
            Key::Named(Named::ArrowDown) => scroll_by(LINE_SCROLL),
            Key::Named(Named::PageUp) => scroll_by(-self.tips_body_height.get()),
            Key::Named(Named::PageDown) => scroll_by(self.tips_body_height.get()),
            Key::Named(Named::Escape) => return None,
            _ => Task::none(),
        };
        Some(action)
    }

    pub(super) fn tips_view<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        bar::modal::tips(
            base,
            bar::modal::Tips {
                sheet: sheet(),
                more: self.tips_more,
                toggle_more: Message::MoreTips(!self.tips_more),
                body_height: Some(&self.tips_body_height),
            },
            Message::Tips(false),
        )
    }
}

fn scroll_by(y: f32) -> Task<Message> {
    operation::scroll_by("cove-tips-list", operation::AbsoluteOffset { x: 0., y })
}

/// The PDF's tips: four everyday ones first, the rest behind More Tips.
pub fn sheet() -> TipSheet {
    use bar::{Glyph, MarkGlyph};
    macro_rules! tip {
        ($icon:expr, $title:literal, $line:literal) => {
            Tip::new($icon, crate::fl!($title), crate::fl!($line))
        };
    }
    let (glyph, mark, icon) = (TipIcon::Glyph, TipIcon::Mark, TipIcon::Icon);
    TipSheet {
        everyday: vec![
            tip!(glyph(Glyph::ZoomIn), "tips-zoom", "tips-zoom-pinch")
                .keys(&[Action::ZoomIn, Action::ZoomOut]),
            tip!(glyph(Glyph::Pen), "tips-markup", "tips-markup-line").keys(&[Action::ShowMarkup]),
            tip!(glyph(Glyph::Assistant), "tips-ask", "tips-ask-line"),
            tip!(glyph(Glyph::Laser), "tips-laser", "tips-laser-line")
                .keys(&[Action::LaserPointer]),
        ],
        groups: vec![
            (
                crate::fl!("tips-group-reading"),
                vec![
                    tip!(icon(Icon::AutoStories), "tips-look-up", "tips-look-up-line")
                        .caps(&["⌃", "⌘", "D"]),
                    tip!(icon(Icon::Link), "tips-peek", "tips-peek-line"),
                    tip!(
                        icon(crate::ui::reading::sharpen::ICON),
                        "tips-sharpen",
                        "tips-sharpen-line"
                    ),
                    tip!(icon(Icon::Draft), "tips-paper", "tips-paper-line"),
                    tip!(icon(Icon::LockOpen), "tips-locks", "tips-locks-line"),
                    tip!(glyph(Glyph::Hand), "tips-pan", "tips-pan-line")
                        .keys(&[Action::Pointer(true)]),
                ],
            ),
            (
                crate::fl!("tips-group-moving"),
                vec![
                    tip!(glyph(Glyph::Back), "tips-back", "tips-back-line")
                        .keys(&[Action::Back, Action::Forward]),
                    tip!(icon(Icon::Toc), "tips-go-to-page", "tips-go-to-page-line")
                        .keys(&[Action::GoToPage]),
                    tip!(glyph(Glyph::Search), "tips-search", "tips-search-line")
                        .keys(&[Action::ShowAllResults]),
                    tip!(
                        glyph(Glyph::Bookmark),
                        "tips-bookmark",
                        "tips-bookmark-line"
                    )
                    .keys(&[Action::ToggleBookmark]),
                    tip!(glyph(Glyph::Sidebar), "tips-sidebar", "tips-sidebar-line"),
                    tip!(glyph(Glyph::Split), "tips-split", "tips-split-line")
                        .keys(&[Action::ToggleSplitView]),
                ],
            ),
            (
                crate::fl!("tips-group-grading"),
                vec![
                    tip!(
                        mark(MarkGlyph::Highlight),
                        "tips-tool-letters",
                        "tips-tool-letters-line"
                    ),
                    tip!(icon(Icon::TextFields), "tips-forms", "tips-forms-line"),
                    tip!(mark(MarkGlyph::Sign), "tips-sign", "tips-sign-line"),
                    tip!(icon(Icon::ContentPaste), "tips-stamp", "tips-stamp-line")
                        .keys(&[Action::Paste]),
                    tip!(mark(MarkGlyph::Note), "tips-notes", "tips-notes-line")
                        .keys(&[Action::NotesSidebar]),
                ],
            ),
            (
                crate::fl!("tips-group-pages"),
                vec![
                    tip!(
                        icon(Icon::Delete),
                        "tips-delete-pages",
                        "tips-delete-pages-line"
                    )
                    .caps(&["⌘", "⌫"]),
                    tip!(
                        icon(Icon::FileExport),
                        "tips-drag-pages",
                        "tips-drag-pages-line"
                    ),
                    Tip::step_files(),
                    tip!(icon(Icon::FileOpen), "tips-combine", "tips-combine-line"),
                    tip!(icon(Icon::Tune), "tips-toolbar", "tips-toolbar-line"),
                    tip!(
                        icon(Icon::Settings),
                        "tips-shortcuts",
                        "tips-shortcuts-line"
                    ),
                    tip!(
                        icon(Icon::Warning),
                        "tips-replaced-file",
                        "tips-replaced-file-line"
                    ),
                ],
            ),
        ],
    }
}
