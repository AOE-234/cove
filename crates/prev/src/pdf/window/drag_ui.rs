//! Drag and drop in a document window: drops of pages, images, text and
//! files where they land, and drags of pages, selected text and areas out
//! to other windows and apps.

use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;
use prev_pdf::engine::Bitmap;

use super::{Message, PdfWindow, State};
use crate::drag::{self, Action, Dropped};
use crate::image::editor::spawn;
use crate::pdf::viewer::editing::{EditMessage, Outgoing};
use crate::pdf::viewer::{PdfMessage, PdfViewer};

/// Which card of the Two-Card Drop Overlay is currently targeted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasDropCard {
    OpenInNewTab,
    AddToThisPdf,
}

/// Drop target resolved synchronously when a drag is released, so async file
/// decoding never loses track of which card or thumbnail gap the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    Default,
    OpenInNewTab,
    AddToThisPdf,
    PagesGap(usize),
}

/// Active file drag hovering over the PDF canvas, driving Opus's Two-Card Drop Overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasDropHover {
    pub card: CanvasDropCard,
    pub file_count: usize,
}

/// Width of the left window edge that auto-opens the Pages thumbnail sidebar
/// during a file/page drag so users can drop directly between specific pages.
const LEFT_EDGE_SIDEBAR_TRIGGER: f32 = 56.0;
/// Top/bottom edge band inside the thumbnails viewport that auto-scrolls the
/// page list smoothly while dragging a file over it.
const THUMB_DRAG_SCROLL_ZONE: f32 = 56.0;
const THUMB_DRAG_SCROLL_MIN_STEP: f32 = 2.5;
const THUMB_DRAG_SCROLL_MAX_STEP: f32 = 14.0;
const THUMB_DRAG_SCROLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(14);

const DROP_FOOTER_GAP: f32 = 14.0;
const DROP_FOOTER_HEIGHT: f32 = 30.0;

/// Exact rectangles `(left_open_card, right_add_card)` in window coordinates
/// for the two centered `232 × 128 pt` drop cards (`16 pt` gap) above the
/// fixed-height footer hint.
pub fn drop_card_bounds(canvas: iced::Rectangle) -> (iced::Rectangle, iced::Rectangle) {
    let gap = 16.0_f32;
    let card_w = ((canvas.width - 48.0 - gap) * 0.5).clamp(156.0, 232.0);
    let card_h = (canvas.height - 80.0).clamp(96.0, 128.0);
    let total_w = card_w * 2.0 + gap;
    let total_h = card_h + DROP_FOOTER_GAP + DROP_FOOTER_HEIGHT;
    let left_x = canvas.x + (canvas.width - total_w) * 0.5;
    let top_y = canvas.y + (canvas.height - total_h) * 0.5;
    let left = iced::Rectangle::new(
        iced::Point::new(left_x, top_y),
        iced::Size::new(card_w, card_h),
    );
    let right = iced::Rectangle::new(
        iced::Point::new(left_x + card_w + gap, top_y),
        iced::Size::new(card_w, card_h),
    );
    (left, right)
}

/// Pages this window is dragging out, until the drag ends.
#[derive(Debug, Clone)]
pub struct OutgoingPages {
    pages: Vec<usize>,
    /// Dropped back on this window, which moved or copied them itself.
    handled: bool,
}

/// A checked PDF written to a file that a file manager can copy.
#[derive(Debug, Clone)]
pub struct PagesDragFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl PdfWindow {
    /// `x`, `y` in the window as a point in document space, when over the
    /// page canvas.
    fn document_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let bounds = self.canvas_bounds.get();
        bounds
            .contains(iced::Point::new(x, y))
            .then_some((viewer.view.x + x - bounds.x, viewer.view.y + y - bounds.y))
    }

    /// Where among the pages a drop at window height `y` on the thumbnails
    /// goes.
    pub(super) fn thumbnail_gap_for(&self, y: f32) -> Option<usize> {
        let bounds = self.effective_thumbnails_bounds();
        self.drop_gap((y - bounds.y + self.thumbnails_view.0).max(0.0))
    }

    fn thumbnail_gap(&self, y: f32) -> Option<usize> {
        self.thumbnail_gap_for(y)
    }

    /// The thumbnails viewport bounds, or an immediate estimate on the first
    /// frame after auto-opening the Pages sidebar during a drag.
    pub(super) fn effective_thumbnails_bounds(&self) -> iced::Rectangle {
        let probed = self.thumbnails_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let canvas = self.canvas_bounds.get();
        let top = if canvas.y > 0.0 {
            canvas.y + 38.0
        } else {
            92.0
        };
        let height = (canvas.height - 38.0).max(200.0);
        iced::Rectangle::new(
            iced::Point::new(0.0, top),
            iced::Size::new(self.sidebar_width.value.max(180.0), height),
        )
    }

    /// Whether `x`, `y` in the window is over the page canvas.
    pub fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.document_point(x, y).is_some()
    }

    /// Something is dragged over the window at `x`, `y`, or has left it
    /// (`None`): over the thumbnails, a line shows where it would go; over
    /// the PDF canvas with files, the Two-Card Drop Overlay appears.
    pub fn drag_over(&mut self, at: Option<(f32, f32)>) {
        let _ = self.drag_over_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count: crate::dnd::dragging_file_count(),
                is_single_image: false,
            },
        );
    }

    /// Drag-hover update carrying per-surface payload info (file count and
    /// whether the drag is a single raster image). Returns an optional scroll
    /// task when hovering near the top/bottom edge of the Pages thumbnails.
    pub fn drag_over_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
    ) -> Task<Message> {
        let Some((x, y)) = at else {
            self.drop_hover = None;
            self.thumb_drag_y = None;
            self.thumb_scroll_target = None;
            self.last_thumb_scroll_at = None;
            self.canvas_drop_hover = None;
            self.right_drop_card_bounds.set(iced::Rectangle::default());
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return Task::none();
        };
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            self.drop_hover = None;
            self.thumb_drag_y = None;
            self.thumb_scroll_target = None;
            self.last_thumb_scroll_at = None;
            self.canvas_drop_hover = None;
            return Task::none();
        }
        // Auto-reveal the Pages thumbnail sidebar when dragging near the left
        // edge so the reader can drop a PDF directly between specific pages even if
        // the sidebar was closed or showing another tab.
        let left_edge_min_y = self.canvas_bounds.get().y.max(54.0);
        if self.sidebar != Some(super::Sidebar::Thumbnails)
            && x >= 0.0
            && x <= LEFT_EDGE_SIDEBAR_TRIGGER
            && y >= left_edge_min_y
            && !(self.markup_bar && info.is_single_image)
        {
            self.drag_prev_sidebar.get_or_insert(self.sidebar);
            self.sidebar = Some(super::Sidebar::Thumbnails);
        }
        let on_thumbs = self
            .drops_on_pages(x, y)
            .then(|| self.thumbnail_gap(y))
            .flatten();
        self.drop_hover = on_thumbs;
        if on_thumbs.is_some() {
            self.thumb_drag_y = Some(y);
            self.canvas_drop_hover = None;
            // Rate-limit mouse-move triggered scroll steps so 120 Hz trackpad
            // wiggles never stack multiple jumps; continuous 60 Hz subscription
            // ticks keep scrolling smoothly even while holding the cursor still.
            if self
                .last_thumb_scroll_at
                .is_none_or(|at| at.elapsed() >= THUMB_DRAG_SCROLL_INTERVAL)
            {
                return self.auto_scroll_thumbnails_for_drag(y);
            }
            return Task::none();
        }
        self.thumb_drag_y = None;
        self.thumb_scroll_target = None;
        self.last_thumb_scroll_at = None;
        self.update_canvas_drop_hover_with_info(Some((x, y)), info);
        Task::none()
    }

    /// Velocity-proportional scroll step (in logical pt per 16 ms tick) when
    /// hovering inside the top or bottom edge band of the thumbnails list.
    fn thumb_drag_scroll_delta(&self, y: f32) -> f32 {
        let bounds = self.effective_thumbnails_bounds();
        let top_edge = bounds.y + THUMB_DRAG_SCROLL_ZONE;
        let bottom_edge = bounds.y + bounds.height - THUMB_DRAG_SCROLL_ZONE;
        let step = |depth: f32| {
            let t = depth.clamp(0.0, 1.0).powf(1.4);
            THUMB_DRAG_SCROLL_MIN_STEP
                + (THUMB_DRAG_SCROLL_MAX_STEP - THUMB_DRAG_SCROLL_MIN_STEP) * t
        };
        if y < top_edge {
            -step((top_edge - y) / THUMB_DRAG_SCROLL_ZONE)
        } else if y > bottom_edge {
            step((y - bottom_edge) / THUMB_DRAG_SCROLL_ZONE)
        } else {
            0.0
        }
    }

    /// Whether the app should drive smooth 60 Hz auto-scroll ticks while a
    /// dragged file hovers in the top or bottom edge zone of the sidebar.
    pub fn wants_thumb_drag_scroll(&self) -> bool {
        self.drop_hover.is_some()
            && self
                .thumb_drag_y
                .is_some_and(|y| self.thumb_drag_scroll_delta(y).abs() > 0.0)
    }

    /// Advances smooth edge auto-scroll by one 60 Hz tick while dragging a file
    /// near the top or bottom edge of the Pages thumbnail sidebar.
    pub fn tick_thumb_drag_scroll(&mut self) -> Task<Message> {
        let Some(y) = self.thumb_drag_y else {
            return Task::none();
        };
        if self.drop_hover.is_none() {
            return Task::none();
        }
        self.auto_scroll_thumbnails_for_drag(y)
    }

    /// Nudges the Pages thumbnail list up or down while a drag hovers near the
    /// top or bottom edge so users can reach any page gap in a long PDF.
    ///
    /// Crucially, this sends `scroll_to` without mutating `thumbnails_view.0`
    /// ahead of the rendered scrollable: `Message::ThumbnailsScrolled` updates
    /// both `thumbnails_view.0` and `drop_hover` once the viewport actually
    /// moves, so the insertion marker and release gap always agree.
    fn auto_scroll_thumbnails_for_drag(&mut self, y: f32) -> Task<Message> {
        let bounds = self.effective_thumbnails_bounds();
        let delta = self.thumb_drag_scroll_delta(y);
        if delta.abs() < 0.01 {
            self.thumb_scroll_target = None;
            self.last_thumb_scroll_at = None;
            return Task::none();
        }
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let width = self.thumbnail_width();
        let total_height: f32 = viewer
            .info
            .page_sizes
            .iter()
            .map(|size| super::thumbnail_height(size, width) + super::THUMBNAIL_SPACING)
            .sum();
        let max_offset = (total_height - bounds.height).max(0.0);
        let base = self.thumb_scroll_target.unwrap_or(self.thumbnails_view.0);
        let next = (base + delta).clamp(0.0, max_offset);
        if (next - base).abs() < 0.5 {
            return Task::none();
        }
        self.thumb_scroll_target = Some(next);
        self.last_thumb_scroll_at = Some(std::time::Instant::now());
        iced::widget::operation::scroll_to(
            self.thumbnails_id.clone(),
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(next),
            },
        )
    }

    /// Snapshots the active drop target synchronously when a drop is released,
    /// before async file decoding runs, and clears transient hover visuals.
    pub fn take_drop_target(&mut self, x: f32, y: f32, to_panel: bool) -> DropTarget {
        let hovered_gap = self.drop_hover.take();
        let last_thumb_y = self.thumb_drag_y.take();
        self.thumb_scroll_target = None;
        self.last_thumb_scroll_at = None;
        let overlay_hover = self.canvas_drop_hover.take();
        let right_card = self.right_card_rect();
        self.right_drop_card_bounds.set(iced::Rectangle::default());
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return DropTarget::Default;
        }
        if self.drops_on_pages(x, y) {
            let same_spot = last_thumb_y.is_some_and(|ly| (ly - y).abs() <= 4.0);
            let gap = if same_spot && let Some(gap) = hovered_gap {
                gap
            } else {
                self.thumbnail_gap(y)
                    .or(hovered_gap)
                    .unwrap_or_else(|| self.viewer().map_or(0, |v| v.page_count()))
            };
            // Keep the auto-opened Pages sidebar visible so the user immediately
            // sees the newly inserted pages in place.
            self.drag_prev_sidebar = None;
            return DropTarget::PagesGap(gap);
        }
        if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        if to_panel {
            return DropTarget::AddToThisPdf;
        }
        if let Some(hover) = overlay_hover {
            let over_right = Self::point_in_right_card(right_card, x, y)
                || hover.card == CanvasDropCard::AddToThisPdf && self.modifiers.control();
            return if over_right {
                DropTarget::AddToThisPdf
            } else {
                DropTarget::OpenInNewTab
            };
        }
        DropTarget::Default
    }

    /// Whether the Two-Card Drop Overlay is currently showing over the canvas.
    pub fn has_canvas_drop_overlay(&self) -> bool {
        self.canvas_drop_hover.is_some()
    }

    /// Drives the Two-Card Drop Overlay hover state (used both by live OS drags
    /// and deterministic tests / visual previews).
    pub fn set_canvas_drop_preview(&mut self, at: Option<(f32, f32)>, file_count: usize) {
        self.drop_hover = None;
        self.update_canvas_drop_hover_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count,
                is_single_image: false,
            },
        );
    }

    fn right_card_rect(&self) -> iced::Rectangle {
        let probed = self.right_drop_card_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            probed
        } else {
            drop_card_bounds(self.canvas_bounds.get()).1
        }
    }

    /// Generous hit test for the Right ("Add to This PDF") drop card so slight
    /// misses past its outer/top/bottom edges still combine cleanly without
    /// intruding onto the Left ("Open in New Tab") card.
    fn point_in_right_card(right_card: iced::Rectangle, x: f32, y: f32) -> bool {
        right_card.width > 0.0
            && right_card.height > 0.0
            && x >= right_card.x - 4.0
            && x <= right_card.x + right_card.width + 20.0
            && y >= right_card.y - 16.0
            && y <= right_card.y + right_card.height + 16.0
    }

    fn update_canvas_drop_hover_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
    ) {
        let Some((x, y)) = at else {
            self.canvas_drop_hover = None;
            self.right_drop_card_bounds.set(iced::Rectangle::default());
            return;
        };
        if info.file_count == 0
            || self.image_mode
            || (self.markup_bar && info.is_single_image)
            || self.rename_in_progress()
            || !matches!(self.state, State::Ready(_))
        {
            self.canvas_drop_hover = None;
            self.right_drop_card_bounds.set(iced::Rectangle::default());
            return;
        }
        let canvas = self.canvas_bounds.get();
        if !canvas.contains(iced::Point::new(x, y)) {
            self.canvas_drop_hover = None;
            return;
        }
        let right_card = self.right_card_rect();
        let over_right = Self::point_in_right_card(right_card, x, y)
            || self.modifiers.control()
            || crate::dnd::control_held();
        self.canvas_drop_hover = Some(CanvasDropHover {
            card: if over_right {
                CanvasDropCard::AddToThisPdf
            } else {
                CanvasDropCard::OpenInNewTab
            },
            file_count: info.file_count,
        });
    }

    /// Renders Opus's translucent Two-Card Drop Overlay over the PDF canvas
    /// while PDFs or images are dragged over it.
    pub(super) fn canvas_drop_overlay<'a>(
        &'a self,
        hover: CanvasDropHover,
    ) -> iced::Element<'a, Message> {
        use crate::ui::{self, Icon, reading as bar};
        use iced::widget::{column, container, row, text};
        use iced::{Center, Fill};

        let canvas = self.canvas_bounds.get();
        let (left_rect, _) = drop_card_bounds(if canvas.width > 100.0 && canvas.height > 100.0 {
            canvas
        } else {
            iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(900.0, 640.0))
        });
        let card_w = left_rect.width;
        let card_h = left_rect.height;

        let card_view =
            |icon: Icon, _sf: &'static str, title: String, subtitle: String, active: bool| {
                #[cfg(target_os = "macos")]
                let badge: iced::Element<'a, Message> = iced::Element::new(DropCardSymbol {
                    sf_name: _sf,
                    active,
                });
                #[cfg(not(target_os = "macos"))]
                let badge: iced::Element<'a, Message> = ui::icon(icon, 26).into();
                let _ = icon;
                container(
                    column![
                        badge,
                        text(title).size(15).font(bar::name_font()),
                        text(subtitle).size(12.5).style(|theme| text::Style {
                            color: Some(bar::field_hint(theme)),
                        }),
                    ]
                    .spacing(6)
                    .align_x(Center),
                )
                .width(card_w)
                .height(card_h)
                .center_x(card_w)
                .center_y(card_h)
                .padding(16)
                .style(move |theme| {
                    let dark = ui::Scheme::of(theme).dark;
                    let accent = bar::accent(theme);
                    let bg = if active {
                        if dark {
                            iced::Color::from_rgb8(0x35, 0x29, 0x27)
                        } else {
                            iced::Color::from_rgb8(0xFD, 0xF3, 0xF0)
                        }
                    } else if dark {
                        iced::Color::from_rgb8(0x2B, 0x2D, 0x31)
                    } else {
                        iced::Color::WHITE
                    };
                    let border_color = if active {
                        accent
                    } else if dark {
                        iced::Color::from_rgb8(0x45, 0x48, 0x52)
                    } else {
                        iced::Color::from_rgb8(0xD8, 0xDC, 0xE2)
                    };
                    container::Style {
                        background: Some(bg.into()),
                        text_color: Some(if active { accent } else { bar::title(theme) }),
                        border: iced::border::rounded(14)
                            .width(if active { 2.0 } else { 1.0 })
                            .color(border_color),
                        shadow: iced::Shadow {
                            color: iced::Color::from_rgba(
                                0.0,
                                0.0,
                                0.0,
                                if dark { 0.35 } else { 0.12 },
                            ),
                            offset: iced::Vector::new(0.0, 4.0),
                            blur_radius: 16.0,
                        },
                        snap: true,
                    }
                })
            };

        let files_label = if hover.file_count == 1 {
            "1 file at the end · ⌘Z to undo".to_owned()
        } else {
            format!("{} files at the end · ⌘Z to undo", hover.file_count)
        };
        let left_card = card_view(
            Icon::Add,
            "plus.rectangle.on.rectangle",
            "Open in New Tab".to_owned(),
            "Leaves this PDF unchanged".to_owned(),
            hover.card == CanvasDropCard::OpenInNewTab,
        );
        let right_card = ui::probe::probe(
            card_view(
                Icon::NoteAdd,
                "doc.badge.plus",
                "Add to This PDF".to_owned(),
                files_label,
                hover.card == CanvasDropCard::AddToThisPdf,
            ),
            &self.right_drop_card_bounds,
        );
        let hint_pill = container(
            text("Drag to the left edge or Pages sidebar to insert between pages · Esc to cancel")
                .size(12.5)
                .style(|theme| text::Style {
                    color: Some(crate::ui::reading::title(theme)),
                }),
        )
        .height(DROP_FOOTER_HEIGHT)
        .padding([0, 14])
        .align_y(Center)
        .style(|theme| {
            let dark = ui::Scheme::of(theme).dark;
            container::Style {
                background: Some(crate::ui::reading::menu_fill(theme).into()),
                border: iced::border::rounded(999.0)
                    .width(1.0)
                    .color(crate::ui::reading::hairline(theme)),
                shadow: iced::Shadow {
                    color: iced::Color::BLACK.scale_alpha(if dark { 0.38 } else { 0.12 }),
                    offset: iced::Vector::new(0.0, 2.0),
                    blur_radius: 10.0,
                },
                ..Default::default()
            }
        });
        let cards = column![
            row![left_card, right_card].spacing(16).align_y(Center),
            hint_pill,
        ]
        .spacing(DROP_FOOTER_GAP)
        .align_x(Center);

        container(cards)
            .width(Fill)
            .height(Fill)
            .center(Fill)
            .style(|theme| {
                let dark = ui::Scheme::of(theme).dark;
                let veil = if dark {
                    iced::Color::from_rgba8(0x14, 0x15, 0x18, 0.86)
                } else {
                    iced::Color::from_rgba8(0xF2, 0xF3, 0xF5, 0.78)
                };
                container::Style::default().background(veil)
            })
            .into()
    }

    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// a drop over the page goes among the pages, at the end, as a drop on
    /// the thumbnails would. Returns files it does not take, for the app
    /// to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>) {
        let (task, files, _) = self.drop_in_checked(x, y, dropped, action, to_panel);
        (task, files)
    }

    /// Takes a drop at `x`, `y` and reports whether the window accepted the
    /// payload (`false` when the drop was refused, such as while a rename is
    /// in flight, so a cross-window page Move never deletes the source page).
    pub fn drop_in_checked(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        self.drop_in_with_target(x, y, dropped, action, to_panel, DropTarget::Default)
    }

    /// Takes a drop at `x`, `y` using an optional pre-resolved [`DropTarget`]
    /// captured synchronously at drop time (before async payload decoding).
    pub fn drop_in_with_target(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
        target: DropTarget,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        self.drop_hover = None;
        let overlay_was_open = self.canvas_drop_hover.take().is_some();
        let right_card = self.right_card_rect();
        self.right_drop_card_bounds.set(iced::Rectangle::default());
        if self.rename_in_progress() {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), Vec::new(), false);
        }
        if !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), dropped_files(dropped), false);
        }
        let add_card_targeted = target == DropTarget::AddToThisPdf
            || (target == DropTarget::Default
                && overlay_was_open
                && Self::point_in_right_card(right_card, x, y));
        let explicit_open_tab = target == DropTarget::OpenInNewTab;
        let on_pages_gap = match target {
            DropTarget::PagesGap(gap) if !self.image_mode => Some(gap),
            DropTarget::Default if self.drops_on_pages(x, y) && !self.image_mode => {
                self.thumbnail_gap(y)
            }
            _ => None,
        };
        let on_pages = on_pages_gap.is_some();
        if on_pages {
            self.drag_prev_sidebar = None;
        } else if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        let to_pages = !explicit_open_tab
            && (on_pages
                || (to_panel && !self.image_mode)
                || (add_card_targeted && !self.image_mode));
        // Where among the pages it goes: the line on the thumbnails, else
        // the end.
        let gap = if let Some(gap) = on_pages_gap {
            Some(gap)
        } else {
            self.viewer().map(|viewer| viewer.page_count())
        };
        let at = self.document_point(x, y);
        match dropped {
            Dropped::Pages(_) if !self.image_mode && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Pages(bytes) if !self.image_mode => {
                let commit = self.commit_typing();
                let State::Ready(viewer) = &mut self.state else {
                    return (commit, Vec::new(), false);
                };
                let gap =
                    if to_pages { gap } else { None }.unwrap_or_else(|| viewer.insertion_point());
                // Pages of this window, dragged out and back: moved or
                // copied here.
                if let Some(outgoing) = self.outgoing_pages.as_mut() {
                    outgoing.handled = true;
                    if action == Action::Move {
                        let pages = outgoing.pages.clone();
                        let task = viewer.move_pages(&pages, gap);
                        return (
                            Task::batch([commit, self.viewer_task(task)]),
                            Vec::new(),
                            true,
                        );
                    }
                }
                let task = viewer.insert_document(gap, bytes);
                (
                    Task::batch([commit, self.viewer_task(task)]),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("drag-pages-need-document"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(_) if to_pages && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(image) if to_pages => {
                let commit = self.commit_typing();
                let insert = self.insert_images_at(vec![image], gap);
                (Task::batch([commit, insert]), Vec::new(), true)
            }
            Dropped::Image(image) if self.markup_bar => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                    Arc::new(image),
                    at,
                ))),
                Vec::new(),
                true,
            ),
            Dropped::Image(_) => (Task::none(), Vec::new(), false),
            Dropped::Text(text) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, at))),
                Vec::new(),
                true,
            ),
            // PDFs and images go in among the pages; other files open as
            // usual.
            Dropped::Files(paths) if to_pages => {
                let (pages, others): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| becomes_pages(path));
                if pages.is_empty() {
                    return (Task::none(), others, true);
                }
                if self.page_commands_wait() {
                    self.notice = Some(crate::fl!("pages-insert-busy"));
                    return (Task::none(), others, false);
                }
                let commit = self.commit_typing();
                let insert = self.insert_files_at(pages, gap);
                (Task::batch([commit, insert]), others, true)
            }
            // A photo dropped on the canvas is an edit only during markup
            // (and never when the user explicitly chose Open in New Tab).
            Dropped::Files(paths)
                if !explicit_open_tab
                    && self.markup_bar
                    && paths.len() == 1
                    && at.is_some_and(|(x, y)| {
                        self.viewer()
                            .is_some_and(|viewer| viewer.layout.hit(x, y).is_some())
                    }) =>
            {
                let path = paths[0].clone();
                let Ok(Some(crate::filetype::FileKind::Image(format))) =
                    crate::filetype::detect_path(&path)
                else {
                    return (Task::none(), paths, true);
                };
                (
                    Task::perform(
                        spawn(move || {
                            std::fs::read(&path)
                                .ok()
                                .and_then(|bytes| crate::paste::decode(&bytes, format))
                        }),
                        move |result| Message::DroppedImage(result.ok().flatten(), at),
                    ),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Files(paths) => (Task::none(), paths, true),
            Dropped::Nothing => (Task::none(), Vec::new(), false),
        }
    }

    /// Tells an image's markup whether the pointer is over the image
    /// window's sidebar.
    pub fn set_pointer_over_outer_sidebar(&mut self, over: bool) {
        self.pointer_over_sidebar = over.then_some(0);
    }

    /// Whether an image annotation is being moved by its body.
    pub(super) fn moving_image(&self) -> bool {
        self.viewer()
            .is_some_and(|viewer| viewer.moving_image().is_some())
    }

    /// An image annotation moved over the sidebar shows the line where it
    /// would go; let go there, it becomes a page (or, in an image's markup,
    /// an image of the window) instead of moving on its page. Shift, or
    /// Command on macOS, moves it there. `None` leaves the message to the
    /// viewer. The page canvas does not see where the pointer is outside
    /// it, so the sidebar tracks that.
    pub(super) fn image_to_panel(&mut self, message: &PdfMessage) -> Option<Task<Message>> {
        if !matches!(message, PdfMessage::Release { .. }) || !self.moving_image() {
            return None;
        }
        self.drop_hover = None;
        let gap = self.pointer_over_sidebar?;
        let moving = self.modifiers.shift() || (cfg!(target_os = "macos") && self.modifiers.logo());
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let (page, annotation) = viewer
            .moving_image()
            .map(|(page, annotation)| (page, annotation.clone()))?;
        viewer.cancel_move();
        let render = viewer.render_annotation(page, &annotation);
        let id = annotation.id;
        Some(Task::perform(render, move |result| {
            Message::AnnotationRendered(result, gap, page, id.clone(), moving)
        }))
    }

    pub(super) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        page: usize,
        id: String,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let added = if self.image_mode {
            self.effects.push(super::Effect::ToSidebar(image));
            Task::none()
        } else {
            self.insert_images_at(vec![image], Some(gap))
        };
        if !moving {
            return added;
        }
        let Some(viewer) = self.viewer_mut() else {
            return added;
        };
        if viewer.annotation(page, &id).is_none() {
            return added;
        }
        let removed = viewer.remove_annotation(page, &id);
        Task::batch([added, self.viewer_task(removed)])
    }

    pub(super) fn dropped_image(
        &mut self,
        image: Option<Bitmap>,
        at: Option<(f32, f32)>,
    ) -> Task<Message> {
        match image {
            Some(image) => self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                Arc::new(image),
                at,
            ))),
            None => {
                self.notice = Some(crate::fl!("drag-image-unsupported"));
                Task::none()
            }
        }
    }

    /// Starts dragging selected text or an area out of the document.
    pub(super) fn drag_out(&mut self, out: Outgoing) -> Task<Message> {
        match out {
            Outgoing::Text(text) => {
                self.start_drag(drag::text_data(&text), None, false);
                Task::none()
            }
            Outgoing::Area(page, rect) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                match viewer.render_area(page, rect) {
                    Some(render) => Task::perform(render, Message::AreaDragReady),
                    None => Task::none(),
                }
            }
        }
    }

    pub(super) fn area_drag_ready(&mut self, result: Result<Bitmap, String>) -> Task<Message> {
        let bitmap = match result {
            Ok(bitmap) => bitmap,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-area-failed", error = error));
                return Task::none();
            }
        };
        let Some(png) = drag::png(&bitmap) else {
            return Task::none();
        };
        let icon = drag::icon(bitmap.width, bitmap.height, &bitmap.pixels);
        self.start_drag(vec![("image/png".to_owned(), png)], icon, false);
        Task::none()
    }

    pub(super) fn page_drag_name(&self, viewer: &PdfViewer, pages: &[usize]) -> String {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::fl!("drag-file-pages"));
        let labels: Vec<String> = pages.iter().map(|page| viewer.page_label(*page)).collect();
        let name = match labels.as_slice() {
            [one] => crate::fl!("drag-file-one-page", name = stem, page = one.as_str()),
            [first, .., last] if pages.windows(2).all(|pair| pair[0] + 1 == pair[1]) => crate::fl!(
                "drag-file-page-range",
                name = stem,
                first = first.as_str(),
                last = last.as_str()
            ),
            [_, _, ..] if labels.len() <= 4 => {
                crate::fl!(
                    "drag-file-page-list",
                    name = stem,
                    labels = labels.join(", ")
                )
            }
            [_, _, ..] => crate::fl!("drag-file-page-count", name = stem, count = labels.len()),
            [] => stem,
        };
        let name = name.replace(['\u{2068}', '\u{2069}'], "");
        format!("{name}.pdf")
    }

    /// The pages dragged out of the window are ready to go, as a PDF.
    pub fn pages_drag_ready(
        &mut self,
        pages: Vec<usize>,
        result: Result<PagesDragFile, String>,
        _theme: &iced::Theme,
    ) -> Task<Message> {
        let PagesDragFile { path, bytes } = match result {
            Ok(file) => file,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-pages-failed", error = error));
                return Task::none();
            }
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let data = vec![
            (crate::paste::PAGES_TYPE.to_owned(), bytes.clone()),
            (crate::dnd::URI_LIST_MIME.to_owned(), drag::uri_list(&path)),
            ("application/pdf".to_owned(), bytes),
        ];
        #[cfg(target_os = "macos")]
        let icon = pages.first().and_then(|&page| {
            let size = viewer.info.page_sizes.get(page)?;
            let previews: Vec<_> = pages
                .iter()
                .take(3)
                .map(|page| viewer.previews.get(page))
                .collect();
            Some(drag::page_icon(
                &previews,
                pages.len(),
                viewer.page_label(page),
                size.width / size.height.max(1.),
                _theme,
            ))
        });
        #[cfg(not(target_os = "macos"))]
        let icon = pages
            .first()
            .and_then(|page| viewer.previews.get(page))
            .and_then(drag::icon_from_handle);
        if self.start_drag(data, icon, true) {
            self.outgoing_pages = Some(OutgoingPages {
                pages,
                handled: false,
            });
        }
        Task::none()
    }

    pub(super) fn start_drag(
        &mut self,
        data: Vec<(String, Vec<u8>)>,
        icon: Option<drag::Icon>,
        allow_move: bool,
    ) -> bool {
        let started = drag::start(data, icon, allow_move);
        if started {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("drag-start-failed"));
        }
        started
    }

    /// Whether this window started the drag under way; the app tells it
    /// how the drag ended.
    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    /// Prevents `drag_ended` from deleting the dragged pages when a
    /// destination window refused the drop.
    pub fn cancel_outgoing_move(&mut self) {
        if let Some(outgoing) = self.outgoing_pages.as_mut() {
            outgoing.handled = true;
        }
    }

    /// Records pages currently being dragged out of this window, for headless
    /// drag-and-drop tests where AppKit does not run the drag session.
    pub fn set_outgoing_pages(&mut self, pages: Vec<usize>) {
        self.outgoing_pages = Some(OutgoingPages {
            pages,
            handled: false,
        });
    }

    /// A drag this window started ended. Pages moved to another window or
    /// app are removed here.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        let Some(outgoing) = self.outgoing_pages.take() else {
            return Task::none();
        };
        if action != Some(Action::Move) || outgoing.handled || self.page_commands_wait() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &mut self.state else {
            return commit;
        };
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        Task::batch([commit, self.viewer_task(task)])
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "drag_tests.rs"]
mod tests;

/// Whether a file dropped among the pages goes in as pages: a PDF, or an
/// image as a page of its own.
fn becomes_pages(path: &std::path::Path) -> bool {
    matches!(
        crate::filetype::detect_path(path),
        Ok(Some(
            crate::filetype::FileKind::Pdf
                | crate::filetype::FileKind::Image(_)
                | crate::filetype::FileKind::Svg
        ))
    )
}

#[cfg(target_os = "macos")]
struct DropCardSymbol {
    sf_name: &'static str,
    active: bool,
}

#[cfg(target_os = "macos")]
impl<Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for DropCardSymbol {
    fn size(&self) -> iced::Size<iced::Length> {
        iced::Size::new(iced::Length::Fixed(30.0), iced::Length::Fixed(30.0))
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        _: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(iced::Size::new(30.0, 30.0))
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: iced::mouse::Cursor,
        _: &iced::Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let color = if self.active {
            crate::ui::reading::accent(theme)
        } else {
            crate::ui::reading::title(theme)
        };
        let Some(handle) =
            crate::ui::reading::symbols_macos::tinted_sf_symbol(self.sf_name, 22.0, 30, color)
        else {
            return;
        };
        let bounds = layout.bounds();
        renderer.draw_image(
            iced::advanced::image::Image::new(handle)
                .filter_method(iced::widget::image::FilterMethod::Linear),
            bounds,
            bounds,
        );
    }
}

fn dropped_files(dropped: Dropped) -> Vec<PathBuf> {
    match dropped {
        Dropped::Files(paths) => paths,
        _ => Vec::new(),
    }
}
