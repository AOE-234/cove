//! Selection controls, context menu and Look Up.
use super::*;

impl MarkdownWindow {
    pub(super) fn open_context(&mut self, point: Option<iced::Point>, pill: bool) -> Task<Message> {
        if point.is_some() {
            self.chrome.context_revision = self.content_revision;
            self.chrome.pill_dismissed = true;
            if pill || self.chrome.pending_word_context {
                self.chrome.pending_word_context = false;
                self.chrome.context_word = !pill;
                self.chrome.context_cleared_selection = None;
            } else {
                self.chrome.context_word = false;
                self.chrome.context_cleared_selection = self.chrome.selection.take();
            }
        } else {
            self.chrome.context_word = false;
            self.chrome.pending_word_context = false;
            self.chrome.context_cleared_selection = None;
        }
        self.chrome.context = point;
        self.chrome.context_drill = false;
        self.chrome.context_link = None;

        let pending = std::mem::take(&mut self.chrome.pending_block_context);
        self.chrome.context_block_hit = point.is_some() && pending;
        if !self.chrome.context_block_hit {
            self.chrome.context_rich = None;
            self.chrome.context_code = point
                .filter(|_| !pill)
                .and_then(|_| self.hovered_code_source());
        }
        Task::none()
    }

    pub(crate) fn selection_pill_visible(&self) -> bool {
        self.selection_pill_enabled
            && !self.chrome.selecting.get()
            && !self.chrome.pill_dismissed
            && self.chrome.context.is_none()
            && self.chrome.name.is_none()
            && !self.overflow
            && !self.tips
            && !self.export_open()
            && self
                .chrome
                .selection
                .as_ref()
                .is_some_and(|s| !s.text.trim().is_empty())
    }

    pub(crate) fn markdown_pill_overlay<'a>(
        &'a self,
        viewport_width: f32,
        side_pad: f32,
        column_width: f32,
    ) -> Option<Element<'a, Message>> {
        use crate::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};
        if !self.selection_pill_visible() {
            return None;
        }
        let sel = self.chrome.selection.as_ref()?;
        let mut actions = vec![PillAction {
            glyph: if self.chrome.pill_copied {
                PillGlyph::CopiedCheck
            } else {
                PillGlyph::Icon(Icon::ContentCopy)
            },
            tip: "Copy ⌘C".to_owned(),
            on_press: Message::PillCopy,
        }];
        actions.push(PillAction {
            glyph: PillGlyph::Icon(Icon::Search),
            tip: "Look Up ⌃⌘D".to_owned(),
            on_press: Message::LookUpSelected,
        });
        if let Some(url) = selection_pill::single_bare_url(&sel.text) {
            actions.push(PillAction {
                glyph: PillGlyph::Icon(Icon::OpenInNew),
                tip: "Open Link".to_owned(),
                on_press: Message::LinkClicked(url),
            });
        }
        let vp_h = self.geometry.viewport.max(320.0);
        let pointer = self.chrome.pill_pointer.get();
        // Markdown lays out `container(document).max_width(width).width(Fill)` inside
        // `page` padded by `side_pad`, so the text column starts at `side_pad` and
        // ends at `side_pad + column_width` (leaving real right-margin room whenever
        // `viewport_width > side_pad + column_width + 40`).
        let col_left = side_pad.max(16.0);
        let col_right = (col_left + column_width).min(viewport_width - 16.0);
        if col_right <= col_left || column_width < 40. {
            return None;
        }
        let anchor_y = pointer
            .map(|p| p.y.clamp(24.0, (vp_h - 48.0).max(24.0)))
            .unwrap_or(120.0);
        let anchor_x = pointer
            .map(|p| p.x.clamp(col_left, col_right))
            .unwrap_or((col_left + col_right) * 0.5);
        let line = iced::Rectangle::new(
            iced::Point::new(col_left, (anchor_y - 10.0).max(8.0)),
            iced::Size::new((anchor_x - col_left).clamp(40.0, column_width), 20.0),
        );
        let placement = selection_pill::place(PlacementInput {
            first_line: line,
            last_line: line,
            viewport: iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(viewport_width, vp_h),
            ),
            column_right: col_right,
            margin_edge: viewport_width,
            // One column: its margin never lies across other text.
            reach: f32::INFINITY,
            button_count: actions.len(),
            pointer,
        });
        let pill = selection_pill::overlay(
            placement,
            actions,
            self.chrome.modifiers.shift(),
            Some(Message::PillContext),
        );
        Some(
            ui::bound::Bound::new((), pill)
                .observe(move |event, cursor, _| {
                    if matches!(
                        event,
                        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                            iced::mouse::Button::Right
                        ))
                    ) && let Some(pos) = cursor.position()
                    {
                        self.chrome
                            .lookup_window_point
                            .set(Some((f64::from(pos.x), f64::from(pos.y))));
                    }
                    None
                })
                .into(),
        )
    }

    pub(crate) fn with_context<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        let page = Element::new(ui::bound::Bound::new((), page).observe(
            move |event, cursor, bounds| {
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Left
                    ))
                ) && cursor.is_over(bounds)
                {
                    self.chrome.selecting.set(true);
                }
                if let Some(pos) = cursor.position_in(bounds)
                    && matches!(
                        event,
                        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                            iced::mouse::Button::Left
                        ))
                    )
                {
                    self.chrome.selecting.set(false);
                    self.chrome.pill_pointer.set(Some(pos));
                    self.chrome.lookup_window_point.set(Some((
                        f64::from(bounds.x + pos.x),
                        f64::from(bounds.y + pos.y),
                    )));
                } else if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                        iced::mouse::Button::Left
                    ))
                ) {
                    self.chrome.selecting.set(false);
                }
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Left
                    ))
                ) && self.chrome.selection.is_some()
                {
                    return Some((Message::TextSelected(None), false));
                }
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Other(winit::platform::force_click::BUTTON)
                    ))
                ) && self.chrome.selection.is_some()
                {
                    return Some((Message::LookUpSelected, true));
                }
                None
            },
        ));
        use bar::context_menu::{action, command, view_row};
        doc::with_context(
            page,
            self.chrome.context,
            move || {
                // The few things done with what was clicked
                // first, then the document's own commands in one named
                // submenu, so the menu grows more advanced further down.
                use crate::shortcuts::Action;
                let share = Some(Message::Share);
                let view = view_row(
                    self.chrome.context_drill,
                    Message::ContextDrill,
                    || {
                        let resize = |size| {
                            (self.font_size != size).then_some(Message::ContextTextSize(size))
                        };
                        vec![
                            action(
                                Icon::ZoomIn,
                                crate::fl!("reading-larger-text"),
                                Action::ZoomIn,
                                resize(step_size(self.font_size, true)),
                            ),
                            action(
                                Icon::ZoomOut,
                                crate::fl!("reading-smaller-text"),
                                Action::ZoomOut,
                                resize(step_size(self.font_size, false)),
                            ),
                            action(
                                Icon::OneToOne,
                                crate::fl!("reading-actual-size"),
                                Action::ActualSize,
                                resize(crate::NORMAL_SIZE),
                            ),
                        ]
                    },
                    share,
                    self.has_content().then_some(Message::Print),
                );
                let mut groups: Vec<Vec<Element<'a, Message>>> = Vec::new();
                let mut ask = self.ask_source().is_some().then(|| {
                    doc::menu_row(
                        Icon::SmartToy,
                        doc::without_ellipsis(&self.ask_destination.label()),
                        "",
                        Some(Message::Ask(
                            self.ask_destination.clone(),
                            self.content_revision,
                        )),
                    )
                });
                if let Some(selection) = &self.chrome.selection {
                    let lookup = Some(Message::LookUpSelected);
                    groups.push(bar::context_menu::selection(
                        &selection.text,
                        lookup,
                        Message::SearchSelected,
                        Message::SearchWebSelected,
                        ask.take(),
                    ));
                    groups.push(vec![action(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy"),
                        Action::Copy,
                        Some(Message::CopySelected),
                    )]);
                }
                if let Some(link) = &self.chrome.context_link {
                    groups.push(vec![
                        command(
                            Icon::Link,
                            crate::fl!("reading-open-link"),
                            Message::LinkClicked(link.clone()),
                        ),
                        command(
                            Icon::ContentCopy,
                            crate::fl!("reading-copy-link"),
                            Message::CopyLink(link.clone()),
                        ),
                    ]);
                }
                // Over a code block or diagram, Ask acts on that block and comes first.
                let mut block: Vec<_> = ask.into_iter().collect();
                let copy = |label: &str, source: &str| {
                    command(
                        Icon::ContentCopy,
                        label,
                        Message::CopyBlock(source.to_owned()),
                    )
                };
                if let Some((source, kind, index)) = &self.chrome.context_rich {
                    match kind {
                        crate::rich::RichKind::Mermaid => {
                            block.push(copy("Copy Diagram Source", source));
                            if let Some(index) = *index {
                                let label = if self.rich_show_source.contains(&index) {
                                    "Show Diagram"
                                } else {
                                    "Show Source"
                                };
                                block.push(command(
                                    Icon::Edit,
                                    label,
                                    Message::ToggleMermaidSource(index),
                                ));
                            }
                        }
                        crate::rich::RichKind::Math => block.push(copy("Copy LaTeX", source)),
                    }
                } else if let Some(code) = &self.chrome.context_code {
                    block.push(copy(&crate::fl!("reading-copy-code"), code));
                }
                groups.push(block);
                if self.chrome.selection.is_none() {
                    groups.push(vec![command(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy-all-markdown"),
                        Message::CopySource,
                    )]);
                }
                groups.push(vec![view]);
                doc::menu(doc::menu_groups(groups))
            },
            Message::Context,
        )
    }

    pub(crate) fn look_up_selected(&mut self) -> Task<Message> {
        self.chrome.pill_dismissed = true;
        let position = self
            .chrome
            .context
            .take()
            .map(|point| (f64::from(point.x), f64::from(point.y)))
            .or_else(|| self.chrome.lookup_window_point.get())
            .or_else(crate::lookup_macos::pointer_in_key_window);
        if let Some((text, position)) = self.chrome.selection.as_ref().zip(position) {
            crate::lookup_macos::show(&text.text, position, f64::from(self.font_size));
        }
        Task::none()
    }

    pub(crate) fn look_up_word(&mut self, word: &str) -> Task<Message> {
        if let Some(at) = crate::lookup_macos::pointer_in_key_window() {
            crate::lookup_macos::show(word, at, f64::from(self.font_size));
        }
        Task::none()
    }
}
