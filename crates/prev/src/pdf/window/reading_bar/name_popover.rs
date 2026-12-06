//! The filename popover below the reading bar: wraps the full filename onto up
//! to four lines (then scrolls), selects the stem before the extension on open,
//! shows the folder name (or status / coral error) underneath, and submits on
//! Return or cancels on Esc / outside click.

use std::path::Path;

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::widget::{container, text as label, text_editor};
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

use super::super::{Message, NamePopoverState, PdfWindow, RenamePhase};
use crate::ui::reading as bar;

const POPOVER_BAR_GAP: f32 = 6.0;
const WINDOW_INSET: f32 = 12.0;
const POPOVER_WIDTH: f32 = 320.0;
const POPOVER_RADIUS: f32 = 10.0;
const POPOVER_PADDING: f32 = 12.0;
const LINE_GAP: f32 = 6.0;
const FIELD_SIZE: f32 = 13.0;
const FIELD_LINE_HEIGHT: f32 = 1.3;
/// Four wrapped lines at 13 pt (1.3× line height), after which the field scrolls.
const FIELD_MAX_HEIGHT: f32 = 68.0;
const SUBTITLE_SIZE: f32 = 11.0;

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Name { bar_bottom: f32 },
    More { page_tools: bool },
    PageTools { left: bool, pinned: bool },
}

pub(super) const MORE_WIDTH: f32 = 254.;
pub(super) const PAGE_TOOLS_WIDTH: f32 = 224.;
const OVERLAP: f32 = 4.;

pub(super) struct NamePopover<'a, M> {
    anchor: Element<'a, M>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
}

pub(super) fn anchored_popover<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
) -> Element<'a, M> {
    Element::new(NamePopover {
        anchor: anchor.into(),
        content,
        placement,
        dismissible,
        on_dismiss,
    })
}

impl<'a, M: Clone + 'a> Widget<M, Theme, iced::Renderer> for NamePopover<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.anchor)];
        if let Some(content) = &self.content {
            children.push(Tree::new(content));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.content {
            Some(content) => tree.diff_children(&[&self.anchor, content]),
            None => tree.diff_children(&[&self.anchor]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.anchor
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        let (anchor_tree, rest) = tree.children.split_first_mut()?;
        let Some(content) = self.content.as_mut() else {
            return self.anchor.as_widget_mut().overlay(
                anchor_tree,
                layout,
                renderer,
                viewport,
                translation,
            );
        };
        let bounds = layout.bounds();
        Some(overlay::Element::new(Box::new(NamePopoverOverlay {
            content,
            tree: &mut rest[0],
            anchor: Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                ..bounds
            },
            placement: self.placement,
            dismissible: self.dismissible,
            on_dismiss: self.on_dismiss.clone(),
        })))
    }
}

struct NamePopoverOverlay<'a, 'b, M> {
    content: &'a mut Element<'b, M>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
}

impl<M: Clone> overlay::Overlay<M, Theme, iced::Renderer> for NamePopoverOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = match self.placement {
            Placement::Name { bar_bottom } => {
                let width = (bounds.width - 2.0 * WINDOW_INSET).clamp(0.0, POPOVER_WIDTH);
                let max_height =
                    (bounds.height - bar_bottom - POPOVER_BAR_GAP - WINDOW_INSET).max(0.0);
                layout::Limits::new(Size::new(width, 0.0), Size::new(width, max_height))
            }
            Placement::More { .. } => layout::Limits::new(Size::ZERO, bounds),
            Placement::PageTools { .. } => {
                let width = if bounds.width >= MORE_WIDTH + PAGE_TOOLS_WIDTH {
                    PAGE_TOOLS_WIDTH
                } else {
                    // At the minimum window width both menus still fit.
                    (bounds.width - MORE_WIDTH + OVERLAP).max(0.)
                };
                layout::Limits::new(Size::new(width, 0.), Size::new(width, bounds.height))
            }
        };
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        let max_x = (bounds.width - size.width).max(0.);
        let max_y = (bounds.height - size.height).max(0.);
        let position = match self.placement {
            Placement::Name { bar_bottom } => Point::new(
                self.anchor
                    .x
                    .clamp(WINDOW_INSET, (max_x - WINDOW_INSET).max(WINDOW_INSET)),
                bar_bottom + POPOVER_BAR_GAP,
            ),
            Placement::More { page_tools } => {
                let x = if page_tools && bounds.width < 480. {
                    0.
                } else if crate::ui::dir::rtl() {
                    (self.anchor.x + self.anchor.width - size.width).clamp(0., max_x)
                } else {
                    self.anchor.x.clamp(0., max_x)
                };
                let below = self.anchor.y + self.anchor.height + super::POPOVER_GAP;
                let y = if below <= max_y {
                    below
                } else {
                    (self.anchor.y - size.height - super::POPOVER_GAP).max(0.)
                };
                Point::new(x, y)
            }
            Placement::PageTools { left, .. } => {
                // More insets each row by nine points. Leave a four-point
                // bridge under that outer margin between the two surfaces.
                let x = if left {
                    self.anchor.x - 9. - size.width + OVERLAP
                } else {
                    self.anchor.x + self.anchor.width + 9. - OVERLAP
                };
                Point::new(x.clamp(0., max_x), self.anchor.y.clamp(0., max_y))
            }
        };
        node.move_to(position)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        let bounds = layout.bounds();
        self.content
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        if let Placement::PageTools { left, pinned } = self.placement {
            // Cover the gap only at row height so moving to an adjacent
            // More row still dismisses a hover-open panel.
            let bridge_x = if left {
                bounds.x + bounds.width
            } else {
                self.anchor.x + self.anchor.width
            };
            let other_x = if left { self.anchor.x } else { bounds.x };
            let bridge = Rectangle {
                x: bridge_x.min(other_x),
                y: self.anchor.y,
                width: (other_x - bridge_x).abs(),
                height: self.anchor.height,
            };
            if !pinned
                && matches!(
                    event,
                    Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                )
                && !cursor.is_over(bounds)
                && !cursor.is_over(self.anchor)
                && !cursor.is_over(bridge)
            {
                shell.publish(self.on_dismiss.clone());
            }
            // The parent More overlay owns outside presses and Escape.
            if !cursor.is_over(bounds) || matches!(event, Event::Keyboard(_)) {
                return;
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                if !self.dismissible {
                    shell.capture_event();
                    return;
                }
                if !cursor.is_over(self.anchor) {
                    shell.publish(self.on_dismiss.clone());
                }
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => {
                if self.dismissible {
                    shell.publish(self.on_dismiss.clone());
                }
                shell.capture_event();
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            }) if matches!(self.placement, Placement::Name { .. }) => {
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        if let Event::Mouse(_) = event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let interaction = self
            .content
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer);
        if matches!(self.placement, Placement::PageTools { .. }) && cursor.is_over(bounds) {
            interaction.max(mouse::Interaction::Idle)
        } else {
            interaction
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, iced::Renderer>> {
        let bounds = layout.bounds();
        self.content
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &bounds, Vector::ZERO)
    }
}

impl PdfWindow {
    pub(super) fn name_popover_panel<'a>(
        &'a self,
        popover: &'a NamePopoverState,
    ) -> Element<'a, Message> {
        let read_only = !matches!(popover.phase, RenamePhase::Editing);
        let mut editor = text_editor(&popover.content)
            .id(self.name_popover_id.clone())
            .font(crate::ui::font::TEXT)
            .size(FIELD_SIZE)
            .line_height(iced::widget::text::LineHeight::Relative(FIELD_LINE_HEIGHT))
            .padding(0)
            .height(Length::Shrink)
            .max_height(FIELD_MAX_HEIGHT)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .style(move |t: &Theme, _status| {
                let dark = t.extended_palette().is_dark;
                let value = if read_only {
                    Color {
                        a: 0.65,
                        ..bar::title(t)
                    }
                } else {
                    bar::title(t)
                };
                text_editor::Style {
                    background: Color::TRANSPARENT.into(),
                    border: iced::Border::default(),
                    placeholder: bar::muted(t),
                    value,
                    selection: if read_only {
                        Color::TRANSPARENT
                    } else {
                        Color {
                            a: if dark { 0.34 } else { 0.24 },
                            ..bar::accent(t)
                        }
                    },
                }
            });
        if !read_only {
            editor = editor
                .on_action(Message::NamePopoverAction)
                .key_binding(|press| match press.key.as_ref() {
                    Key::Named(Named::Enter) => {
                        Some(text_editor::Binding::Custom(Message::RenameSubmitted))
                    }
                    Key::Named(Named::Escape) => {
                        Some(text_editor::Binding::Custom(Message::CloseNamePopover))
                    }
                    Key::Named(Named::Tab) => Some(text_editor::Binding::Sequence(Vec::new())),
                    _ => text_editor::Binding::from_key_press(press),
                });
        }

        let field = container(editor)
            .width(Length::Fill)
            .padding([5, 7])
            .style(move |t| {
                let border_color = if read_only {
                    bar::search_outline(t)
                } else {
                    Color {
                        a: 0.45,
                        ..bar::accent(t)
                    }
                };
                container::Style::default()
                    .background(bar::tone(t, 0xf6efe6, 0x26211e))
                    .border(iced::border::rounded(6).width(1).color(border_color))
            });

        let line_two: Element<'a, Message> = match &popover.phase {
            RenamePhase::WaitingToSettle { .. } => label(crate::fl!("rename-saving"))
                .size(SUBTITLE_SIZE)
                .wrapping(iced::widget::text::Wrapping::None)
                .style(|t| iced::widget::text::Style {
                    color: Some(bar::muted(t)),
                })
                .into(),
            RenamePhase::Renaming { .. } => label(crate::fl!("rename-renaming"))
                .size(SUBTITLE_SIZE)
                .wrapping(iced::widget::text::Wrapping::None)
                .style(|t| iced::widget::text::Style {
                    color: Some(bar::muted(t)),
                })
                .into(),
            RenamePhase::Editing => match &popover.error {
                Some(message) => label(message.as_str())
                    .size(SUBTITLE_SIZE)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .style(|t| iced::widget::text::Style {
                        color: Some(bar::accent(t)),
                    })
                    .into(),
                None => folder_line(&self.path),
            },
        };

        let content = iced::widget::column![field, line_two]
            .spacing(LINE_GAP)
            .width(Length::Fill);

        container(content)
            .width(Length::Fill)
            .padding(POPOVER_PADDING)
            .style(|t| {
                container::Style::default()
                    .background(bar::tone(t, 0xfffdfa, 0x302a26))
                    .color(bar::ink(t))
                    .border(
                        iced::border::rounded(POPOVER_RADIUS)
                            .width(1)
                            .color(bar::tone(t, 0xe4d9ce, 0x51463e)),
                    )
                    .shadow(iced::Shadow {
                        color: Color::from_rgba8(50, 34, 26, 0.18),
                        offset: iced::Vector::new(0., 4.),
                        blur_radius: 12.,
                    })
            })
            .into()
    }
}

fn folder_line<'a>(path: &Path) -> Element<'a, Message> {
    let (short, full) = crate::rename::folder_labels(path);
    let text = label(short)
        .size(SUBTITLE_SIZE)
        .wrapping(iced::widget::text::Wrapping::None)
        .style(|t| iced::widget::text::Style {
            color: Some(bar::muted(t)),
        });
    if full.is_empty() {
        text.into()
    } else {
        bar::hover(text, full)
    }
}
