use super::{column, *};

impl Prev {
    pub fn title(&self, id: window::Id) -> String {
        // This copy is built by hand, not packaged, and would otherwise
        // show "(dev)" after every name. Its owner does not want the mark.
        self.base_title(id)
    }

    fn base_title(&self, id: window::Id) -> String {
        self.windows.get(&id).map_or_else(
            || "Cove".to_owned(),
            |window| window.active_tab().content.title(),
        )
    }

    pub fn theme(&self, _id: window::Id) -> Option<Theme> {
        Some(self.theme.clone())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // Watchers and save timers are tasks owned by the tabs. Their messages
        // carry DocIds even when a tab is outside the active view.
        let now = std::time::Instant::now();
        let benchmarking = self
            .windows
            .values()
            .any(|window| match &window.active_tab().content {
                Content::Document(document) => document.wants_frames(now),
                Content::Start(_) => false,
            });
        let frames = if benchmarking {
            window::frames().map(Message::Frame)
        } else {
            Subscription::none()
        };
        // The start windows look again at their rows' files every few
        // seconds, only while there is one and previews are on.
        let recheck = if self.rechecks_wanted() {
            Subscription::run(recheck_ticks).map(|()| Message::StartRecheck)
        } else {
            Subscription::none()
        };
        let pdf_watch = if self.windows.values().any(|window| {
            window.tabs.iter().any(|tab| {
                matches!(
                    &tab.content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_live_watch()
                ) || matches!(
                    &tab.content,
                    Content::Document(Document {
                        images: Some(_),
                        ..
                    })
                )
            })
        }) {
            Subscription::run(pdf_watch_ticks).map(|()| Message::PdfWatchTick)
        } else {
            Subscription::none()
        };
        let thumb_drag_scroll = if self.windows.values().any(|window| {
            matches!(
                &window.active_tab().content,
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_thumb_drag_scroll()
            )
        }) {
            Subscription::run(thumb_drag_scroll_ticks).map(|()| Message::ThumbDragScrollTick)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            frames,
            recheck,
            pdf_watch,
            thumb_drag_scroll,
            iced::system::theme_changes().map(Message::SystemTheme),
            Subscription::run(portal::accent_changes).map(Message::SystemAccent),
            Subscription::run(crate::external_events).map(Message::External),
            Subscription::run(prev::input::keyboard_changes).map(Message::KeyboardDirection),
            match &self.models_path {
                Some(path) => Subscription::run_with(path.clone(), |path| {
                    ui::assistant::changes(path.clone())
                })
                .map(Message::Models),
                None => Subscription::none(),
            },
            window::close_events().map(Message::WindowClosed),
            window::close_requests().map(Message::CloseRequested),
            event::listen_with(|event, status, id| match (event, status) {
                (
                    Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                    event::Status::Ignored,
                ) => Some(Message::Key(id, key, modifiers)),
                (
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Named(keyboard::key::Named::Escape),
                        ..
                    }),
                    event::Status::Captured,
                ) => Some(Message::EscapeCaptured(id)),
                (
                    Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                    event::Status::Captured,
                ) if matches!(
                    &key,
                    Key::Named(
                        keyboard::key::Named::ArrowUp
                            | keyboard::key::Named::ArrowDown
                            | keyboard::key::Named::ArrowLeft
                            | keyboard::key::Named::ArrowRight
                    )
                ) || shortcuts::lookup(&key, modifiers) == Some(Action::Find)
                    || start_list_key(&key, modifiers) =>
                {
                    Some(Message::StartArrowCaptured(id, key, modifiers))
                }
                (Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), _) => {
                    Some(Message::Modifiers(id, modifiers))
                }
                (
                    Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
                    _,
                ) => Some(Message::MouseReleased(id)),
                (Event::Mouse(iced::mouse::Event::CursorEntered), _) => {
                    Some(Message::Pointer(id, true))
                }
                (Event::Mouse(iced::mouse::Event::CursorLeft), _) => {
                    Some(Message::Pointer(id, false))
                }
                (Event::Window(window::Event::Rescaled(scale)), _) => {
                    Some(Message::ScaleFactor(id, scale))
                }
                (Event::Window(window::Event::Unfocused), _) => Some(Message::WindowUnfocused(id)),
                (Event::Window(window::Event::Focused), _) => Some(Message::WindowFocused(id)),
                (Event::Window(window::Event::Resized(size)), _) => {
                    Some(Message::Resized(id, size))
                }
                (Event::Window(window::Event::Moved(at)), _) => Some(Message::Moved(id, Some(at))),
                (Event::Window(window::Event::FileDropped(path)), _) => {
                    Some(Message::FileDropped(id, path))
                }
                (Event::Mouse(iced::mouse::Event::CursorMoved { position }), _)
                    if prev::drag::watching_pointer() =>
                {
                    Some(Message::PointerMoved(id, position))
                }
                _ => None,
            }),
        ])
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        let Some(window) = self.windows.get(&id) else {
            return text("").into();
        };
        // A folder step keeps the file it left on screen while the next opens.
        let held = self.folder_hold(id);
        let tab = held.unwrap_or_else(|| window.active_tab());
        let doc = tab.id;
        remember_paced_doc(id, doc, window.pair().and_then(|p| p.other(doc)));
        match &tab.content {
            Content::Document(doc) => {
                let pdf = doc.pdf.as_deref();
                prev_frame_timing::pacing_document(
                    id,
                    pdf.is_some()
                        || doc.images.is_some()
                        || doc.markdown.as_deref().is_some_and(|m| m.laser_active()),
                );
                prev_frame_timing::document(
                    id,
                    pdf.and_then(PdfWindow::viewer).map(|v| v.page_count()),
                    pdf.is_some_and(|p| {
                        p.sidebar() == Some(prev::pdf::window::Sidebar::Thumbnails)
                    }),
                    self.windows.len(),
                );
            }
            Content::Start(_) => prev_frame_timing::remove(id),
        }
        // The assistant goes in the window's side, under its bars, where
        // the inspector goes; the window carries its messages back.
        let side = move || {
            self.panel_view(doc)
                .map(|panel| panel.map(prev::ui::Outside::new))
        };
        let mut beside = None;
        let row = self.shows_tab_row(id);
        if !row
            || window.settings_open
            || !matches!(&tab.content, Content::Document(document) if document.tab_strip_visible())
        {
            window.strip.bounds.set(None);
        }
        window.strip.defer_selection.set(
            window.choosing().is_some()
                || !window.fullscreen
                    && matches!(
                        &window.active_tab().content,
                        Content::Document(Document { pdf: Some(pdf), .. })
                            if pdf.sidebar() == Some(pdf_window::Sidebar::Thumbnails)
                    ),
        );
        let strip = row.then(|| {
            let mut pills: Vec<_> = window
                .tabs
                .iter()
                .map(|tab| tabs::Pill {
                    doc: tab.id,
                    name: tab.content.title(),
                    folder: None,
                    closing: self.closing.contains_key(&tab.id),
                    badge: self.tab_badge(tab.id, doc),
                })
                .collect();
            tabs::distinguish(
                &mut pills,
                window.tabs.iter().map(|tab| match &tab.content {
                    Content::Document(document) => Some(document.shown_path()),
                    _ => None,
                }),
            );
            let recents = if window.strip.plus_menu == tabs::PlusMenu::Closed {
                Vec::new()
            } else {
                self.recent_menu_entries()
            };
            // A tab's hover label would cover the Search drop-down that
            // opens just under the row.
            let drop_down = matches!(
                &tab.content,
                Content::Document(document) if document.search_drop_down_open()
            );
            tabs::view(
                &window.strip,
                pills,
                window.active,
                recents,
                (!window.fullscreen).then_some(window.size),
                !drop_down,
            )
            .map(move |message| prev::ui::Outside::new(Message::Strip(id, message)))
        });
        let companion = self.companion(id);
        let body = match &tab.content {
            Content::Start(start) => {
                beside = self.panel_view(doc);
                with_close(id, self.start_view(id, start))
            }
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                // Under the reading bar on the Mac, beside the Inspector.
                let panel = side();
                pdf.view_with_comparison(
                    panel.map(|panel| panel.map(pdf_window::Message::Side)),
                    strip.map(|strip| strip.map(pdf_window::Message::Side)),
                    window.comparison(id),
                    companion,
                )
                .map(move |message| Message::Pdf(doc, message))
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images
                .view_with_companion(
                    side().map(|panel| panel.map(image_window::Message::Side)),
                    strip.map(|strip| strip.map(image_window::Message::Side)),
                    window.size.width,
                    companion,
                )
                .map(move |message| Message::Image(doc, message)),
            Content::Document(Document {
                markdown: Some(document),
                ..
            }) => document
                .view_with_companion(
                    &self.theme,
                    side().map(|panel| panel.map(markdown::Message::Side)),
                    strip.map(|strip| strip.map(markdown::Message::Side)),
                    window.size.width,
                    companion,
                )
                .map(move |message| Message::Markdown(doc, message)),
            Content::Document(document) => {
                // A pending or refused restore has no live reader, but its
                // tab strip must still support switching and closing.
                let body = if self.session.is_opening(doc) {
                    component::empty_state(
                        Icon::Draft,
                        prev::fl!("session-opening"),
                        tab.content.title(),
                    )
                } else {
                    document_view(document)
                };
                let body = match strip {
                    Some(strip) => column![
                        strip.map(|outside| outside.take::<Message>().unwrap_or(Message::Nothing)),
                        body
                    ]
                    .into(),
                    None => body,
                };
                with_close(id, body)
            }
        };
        // Nothing reaches the file being left; the next one is already in charge.
        let body = if held.is_some() {
            body.map(|_| Message::Nothing)
        } else {
            body
        };
        // Layers over the window are always in the tree, empty when not
        // shown, so opening one keeps the state underneath, such as the
        // scroll position.
        let full = || Element::from(space().width(Fill).height(Fill));
        let notice = match &tab.notice {
            Some(notice) => component::snackbar(full(), notice, Message::DismissNotice(doc)),
            None => full(),
        };
        let card_layer = |content: Element<'static, Message>| {
            let area = window.card_area();
            container(container(content).width(area.width).height(area.height))
                .padding(iced::Padding::default().top(area.y).left(area.x))
                .width(Fill)
                .height(Fill)
        };
        // The cards step aside while a split spot at an edge has
        // been chosen and fills half the window.
        let aside = self.chosen_edge(id).is_some();
        if let Content::Document(Document { pdf: Some(pdf), .. }) = &tab.content {
            pdf.set_drop_cards_aside(aside);
        }
        let drop = if (window.drag_hover
            || self
                .window_drop
                .as_ref()
                .is_some_and(|drop| drop.over == Some(window_drop::Over::Start(id))))
            && !window.settings_open
        {
            if matches!(tab.content, Content::Start(_)) {
                start::drop_ring(self.recent().is_empty())
            } else if let Some((owner, at, files)) = window.file_hover
                && owner == doc
                && matches!(&tab.content, Content::Document(d) if d.pdf.is_none())
            {
                let area = window.card_area();
                let lit = window.card_bounds().contains(at);
                let look = pdf_window::CardLook {
                    lit,
                    fill: 0.,
                    fade: pdf_window::Fade::shown(),
                };
                card_layer(pdf_window::join_card(
                    area.size(),
                    files,
                    look,
                    true,
                    Some(aside),
                ))
                .into()
            } else if window.file_hover.is_some()
                || matches!(
                    &tab.content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.has_canvas_drop_overlay() || pdf.sidebar_drop_gap().is_some()
                )
            {
                full()
            } else {
                drop_highlight()
            }
        } else {
            full()
        };
        let rails = self.split_rails(id).unwrap_or_else(full);
        // A tab pulled out of its row over its own window's page
        // brings up the card saying letting go opens it in a new window,
        // over the window below its tab row.
        let on_vacancy = window
            .strip
            .dragging()
            .is_some_and(|drag| window.vacant_at(drag.at).is_some());
        let new_window = if self.new_window_card == Some(id)
            && window.strip.bounds.get().is_some()
            && !on_vacancy
            && !window.settings_open
        {
            let lit = window
                .strip
                .dragging()
                .is_some_and(|drag| window.card_bounds().contains(drag.at));
            card_layer(pdf_window::new_window_overlay(
                window.card_area().size(),
                lit,
                aside,
            ))
            .into()
        } else {
            full()
        };
        let join = match self.join_card {
            Some(card)
                if card.window == id
                    && !window.settings_open
                    && (card.look.fade.now() > 0.
                        || card.look.fade.until() > std::time::Instant::now()) =>
            {
                // On its way out it stays as it was, aside or not.
                let aside = (!card.look.fade.going()).then_some(aside);
                let content = pdf_window::join_overlay(
                    window.card_area().size(),
                    card.tabs,
                    card.look,
                    aside,
                );
                iced::widget::mouse_area(card_layer(content))
                    .interaction(iced::mouse::Interaction::Idle)
                    .into()
            }
            _ => full(),
        };
        let front = self.keyboard_layer(id, window);
        let dialog = |content| ui::fade::slot(content, ui::fade::Look::DIALOG);
        let settings = dialog(window.settings_open.then(|| {
            ui::bound::Bound::new((), self.settings_dialog(id))
                .block_keyboard(front != KeyboardLayer::Settings)
                .into()
        }));
        let share_customizer = dialog(window.share_customizer_open.then(|| {
            ui::bound::Bound::new((), self.share_customizer_dialog(id))
                .block_keyboard(front != KeyboardLayer::Share)
                .into()
        }))
        .into();
        let combine_layer = dialog(self.combine_dialog_view(id).map(|dialog| {
            ui::bound::Bound::new((), dialog)
                .block_keyboard(front != KeyboardLayer::Combine)
                .into()
        }))
        .into();
        // The panel keeps its side in every language, as the inspector does.
        let body = match beside {
            Some(panel) => iced::widget::row![body, panel].into(),
            None => body,
        };
        // Room for a transparent system title bar, in the chrome color, so
        // the bar shows prev's toolbar color behind its buttons and title.
        let body = Element::new(tab_keep::Kept {
            key: doc,
            live: window.tabs.iter().map(|tab| tab.id).collect(),
            content: body,
        });
        let keep = may_keep(window);
        let integrated = window.integrated_reading_bar();
        let body = ui::window_title_strip(
            window.title_bar,
            integrated,
            Message::TitleBarDoubleClicked(id),
            keep,
            body,
        );
        let prompt = self.agent_prompt(id);
        let modal_open = front != KeyboardLayer::Reader;
        let content_blocks_drag = match &window.active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.blocks_title_bar_drag(),
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images.blocks_title_bar_drag(),
            Content::Document(Document {
                markdown: Some(markdown),
                ..
            }) => markdown.blocks_title_bar_drag(),
            _ => false,
        };
        let bar_height = if integrated {
            prev::title_bar_macos::PDF_BAR_HEIGHT
        } else {
            window.title_bar.max(0.0)
        };
        let bar_draggable =
            bar_height > 0.0 && !window.fullscreen && !modal_open && !content_blocks_drag;
        // A Start file's or a tab's right-click menu, over the window.
        let body = self.window_menu_view(id, window, body);
        // Markdown renders its own sheet inside the reader. It blocks the
        // underlying editor itself so the sheet still sees Return and Space.
        let body = ui::bound::Bound::new((), body)
            .block_keyboard(modal_open && front != KeyboardLayer::MarkdownPrompt);
        // Iced sends each operation through all windows. Scope both the
        // count and the focus step to this window's topmost content.
        // Settings already has its own named scrolling region.
        let region = |layer, content| {
            if layer == front {
                container(content).id(window.tab_scope.clone()).into()
            } else {
                content
            }
        };
        let root = ui::smooth::smooth_for(
            doc.0,
            stack![
                region(KeyboardLayer::Reader, Element::from(body)),
                notice,
                drop,
                new_window,
                join,
                rails,
                settings,
                region(KeyboardLayer::Share, share_customizer),
                region(KeyboardLayer::Combine, combine_layer),
                region(KeyboardLayer::Prompt, dialog(prompt).into())
            ],
        );
        // Canvas and tab bounds are measured during draw. Finder can ask
        // for the operation before Cove processes even the first drag event.
        ui::drag_region::scope(bar_draggable, bar_height, root, move || {
            if let Some(surface) = window.surface {
                if window.settings_open
                    || self.drag_origin.is_some()
                    || self
                        .combine_dialog
                        .as_ref()
                        .is_some_and(|d| d.window == Some(id))
                {
                    prev::dnd::clear_file_badge(surface);
                } else {
                    let delay = self.settings.edge_split_delay;
                    window.track_file_badge(
                        surface,
                        !self.window_busy(id) && !self.quit_in_progress(),
                        delay,
                        self.control,
                    );
                }
            }
        })
    }

    pub(super) fn keyboard_layer(&self, id: window::Id, window: &Window) -> KeyboardLayer {
        if self.has_agent_prompt(id) {
            return KeyboardLayer::Prompt;
        }
        if self
            .combine_dialog
            .as_ref()
            .is_some_and(|d| d.window == Some(id))
        {
            return KeyboardLayer::Combine;
        }
        if window.share_customizer_open {
            return KeyboardLayer::Share;
        }
        if window.settings_open {
            KeyboardLayer::Settings
        } else if window
            .active_markdown()
            .and_then(MarkdownWindow::edit_sheet_id)
            .is_some()
        {
            KeyboardLayer::MarkdownPrompt
        } else {
            KeyboardLayer::Reader
        }
    }

    pub(super) fn document_keyboard_available(&self, doc: DocId) -> bool {
        self.locate(doc).is_some_and(|(id, _)| {
            let window = &self.windows[&id];
            window.active_tab().id == doc
                && self.keyboard_layer(id, window) == KeyboardLayer::Reader
        })
    }
}

/// `content` with the close button in its top right corner, for a window
/// without a toolbar to end with it, where the window manager draws no
/// title bar.
fn with_close<'a>(id: window::Id, content: Element<'a, Message>) -> Element<'a, Message> {
    match prev::ui::close_window(Message::CloseRequested(id)) {
        Some(close) => stack![content, container(close).align_right(Fill).padding(8)].into(),
        None => content,
    }
}

fn document_view(document: &Document) -> Element<'_, Message> {
    let status = match &document.kind {
        Ok(Some(kind)) => prev::fl!("app-viewer-missing", kind = kind_name(*kind)),
        Ok(None) => prev::fl!("app-cannot-open"),
        Err(error) => prev::fl!("app-cannot-read", error = error.to_string()),
    };
    let name = document.path.file_name().map_or_else(
        || document.path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    container(component::empty_state(Icon::BrokenImage, name, status))
        .style(style::surface)
        .into()
}

fn drop_highlight<'a>() -> Element<'a, Message> {
    container(space())
        .width(Fill)
        .height(Fill)
        .style(style::drop_target)
        .into()
}

fn kind_name(kind: FileKind) -> String {
    match kind {
        FileKind::Pdf => prev::fl!("app-kind-pdf"),
        FileKind::Image(format) => {
            prev::fl!("app-kind-image", format = prev::i18n::format_name(format))
        }
        FileKind::Svg => prev::fl!("app-kind-svg"),
        FileKind::Markdown => prev::fl!("app-kind-markdown"),
    }
}

/// Ticks every [`start::preview::RECHECK`] while subscribed, for the start
/// windows to look again at their rows' files.
fn recheck_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-start-ticks".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(start::preview::RECHECK);
                    // Ends once the subscription, and with it the
                    // receiver, is gone.
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}

fn pdf_watch_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-pdf-watch-ticks".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}

fn thumb_drag_scroll_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-thumb-drag-scroll".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(window_motion::FRAME);
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}
