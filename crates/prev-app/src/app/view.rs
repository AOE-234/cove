use super::{column, *};
use prev_store::atomic::FileIdentity;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

mod page;

impl Prev {
    pub fn title(&self, id: window::Id) -> String {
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
        let moving = self.windows.values().any(|window| {
            matches!(&window.active_tab().content, Content::Document(d) if d.wants_frames(now))
        });
        let frames = if moving {
            window::frames().map(|_| Message::Frame)
        } else {
            Subscription::none()
        };
        // The start windows look again at their rows' files every few
        // seconds, only while there is one and previews are on.
        let recheck = if self.rechecks_wanted() {
            Subscription::run_with(start::preview::RECHECK, ticks).map(|()| Message::StartRecheck)
        } else {
            Subscription::none()
        };
        let files = self
            .windows
            .values()
            .flat_map(|w| &w.tabs)
            .filter_map(|tab| {
                let Content::Document(d) = &tab.content else {
                    return None;
                };
                if let Some(pdf) = d.pdf.as_ref().filter(|pdf| pdf.wants_live_watch()) {
                    Some((
                        pdf.path().to_owned(),
                        pdf.watched_stamp().map(pdf_file_identity),
                    ))
                } else {
                    d.images.as_ref()?.watched_file()
                }
            })
            .collect::<Vec<_>>();
        let empty = files.is_empty();
        *self.watched.0.lock().unwrap() = files;
        let pdf_watch = if empty {
            Subscription::none()
        } else {
            Subscription::run_with(self.watched.clone(), watch_files)
        };
        let thumb_drag_scroll = if self.windows.values().any(|window| {
            matches!(
                &window.active_tab().content,
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_thumb_drag_scroll()
            )
        }) {
            Subscription::run_with(window_motion::FRAME, ticks)
                .map(|()| Message::ThumbDragScrollTick)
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
                    )
                || window.fullscreen
                    && window.tabs.len() > 1
                    && self.settings.edge_split_delay.duration().is_some()
                    && window.split_area(false).is_some(),
        );
        let strip = row.then(|| {
            let order = window.row_order();
            let row = || order.iter().map(|&at| &window.tabs[at]);
            let mut pills: Vec<_> = row()
                .map(|tab| tabs::Pill {
                    doc: tab.id,
                    name: tab.content.title(),
                    folder: None,
                    closing: self.closing.contains_key(&tab.id),
                    badge: self.tab_badge(tab.id, doc),
                    page: window.page_mark(tab.id),
                })
                .collect();
            tabs::distinguish(
                &mut pills,
                row().map(|tab| match &tab.content {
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
                window.row_active(),
                recents,
                (!window.fullscreen).then_some(window.size),
                !drop_down,
            )
            .map(move |message| prev::ui::Outside::new(Message::Strip(id, message)))
        });
        // The cards step aside while a split spot at an edge has
        // been chosen and fills half the window. The page draws its own, so
        // it hears first.
        let aside = self.chosen_edge(id).is_some();
        if let Content::Document(Document { pdf: Some(pdf), .. }) = &tab.content {
            pdf.set_drop_cards_aside(aside);
        }
        let body = match &tab.content {
            Content::Start(start) => {
                beside = self.panel_view(doc);
                self.start_view(id, start)
            }
            Content::Document(document) => {
                let (comparison, companion) = (window.comparison(id), self.companion(id));
                self.page(id, tab, document, strip, comparison, companion)
            }
        };
        // The file that comes next gets ready in the same place, out of
        // sight. Only the tabs and another step still work meanwhile.
        let next = held.and_then(|_| {
            let next = window.active_tab();
            let Content::Document(document) = &next.content else {
                return None;
            };
            let row = row.then(|| space().width(Fill).height(tabs::HEIGHT).into());
            let page = self.page(id, next, document, row, None, window.blank_companion());
            Some((next.id, page))
        });
        let body = match &next {
            Some((next, _)) => {
                let next = *next;
                body.map(move |message| folder::hold::while_held(next, message))
            }
            None => body,
        };
        // Layers over the window are always in the tree, empty when not
        // shown, so opening one keeps the state underneath, such as the
        // scroll position.
        let full = || Element::from(space().width(Fill).height(Fill));
        let notice = window.notice();
        let card_layer = |content: Element<'static, Message>| {
            let area = window.card_area();
            container(container(content).width(area.width).height(area.height))
                .padding(iced::Padding::default().top(area.y).left(area.x))
                .width(Fill)
                .height(Fill)
        };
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
            next,
            handed_over: false,
            keys: window.modifiers,
        });
        let keep = keep_scrolling(window);
        let integrated = window.integrated_reading_bar();
        let body = ui::window_title_strip(
            window.title_bar,
            integrated,
            Message::TitleBarDoubleClicked(id),
            keep,
            body,
        );
        let prompt = self.agent_prompt(id);
        let modal_open = !front.reading();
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
        let body = ui::bound::Bound::new((), body).block_keyboard(!matches!(
            front,
            KeyboardLayer::Reader | KeyboardLayer::MarkdownPrompt
        ));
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
        } else if self.folder_hold(id).is_some() {
            KeyboardLayer::Held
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

/// How often open PDFs and photos look for changes made outside Cove.
const PDF_WATCH: std::time::Duration = std::time::Duration::from_millis(600);

/// How often the same change is told again while it waits, for example for an
/// edit that is still to be saved.
const WATCH_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Ticks after each `every` while subscribed.
fn ticks(every: &std::time::Duration) -> impl iced::futures::Stream<Item = ()> + use<> {
    let every = *every;
    iced::futures::stream::unfold((), move |()| async move {
        prev::bg::delay(every).await;
        Some(((), ()))
    })
}

/// Subscription identity stays stable across tab changes. Never hold the
/// list lock while checking paths on a potentially unavailable volume.
#[derive(Clone, Default)]
pub(super) struct Watched(Arc<Mutex<Vec<WatchedFile>>>);
type WatchedFile = (PathBuf, Option<FileIdentity>);
impl std::hash::Hash for Watched {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}
/// The changes already told, and when.
#[derive(Default)]
struct Told(HashMap<PathBuf, (FileIdentity, std::time::Instant)>);
impl Told {
    /// Whether a file changed in a way not told in the last few seconds.
    fn news(&mut self, files: &[WatchedFile], now: std::time::Instant) -> bool {
        let mut news = false;
        let mut waiting = HashMap::new();
        for (path, was) in files {
            let Ok(found) = FileIdentity::of_path(path) else {
                continue;
            };
            if Some(&found) == was.as_ref() {
                continue;
            }
            let told = (self.0.get(path))
                .filter(|(told, at)| *told == found && now.duration_since(*at) < WATCH_AGAIN)
                .map(|(_, at)| *at);
            news |= told.is_none();
            waiting.insert(path.clone(), (found, told.unwrap_or(now)));
        }
        self.0 = waiting;
        news
    }
}
fn watch_files(files: &Watched) -> impl iced::futures::Stream<Item = Message> + use<> {
    let files = files.clone();
    let (mut tx, rx) = iced::futures::channel::mpsc::channel(0);
    std::thread::Builder::new()
        .name("cove-file-watch".into())
        .spawn(move || {
            let mut told = Told::default();
            loop {
                std::thread::sleep(PDF_WATCH);
                if tx.is_closed() {
                    break;
                }
                let snapshot = files.0.lock().unwrap().clone();
                // At most one wake in flight. The existing handler rechecks
                // current paths, pending edits and ownership on delivery.
                if told.news(&snapshot, std::time::Instant::now())
                    && tx.try_send(Message::PdfWatchTick).is_err()
                {
                    told = Told::default();
                }
            }
        })
        .expect("start file watch");
    rx
}

#[cfg(test)]
#[test]
fn idle_watch_sends_only_replacements_even_with_equal_length() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper");
    std::fs::write(&path, b"abc").unwrap();
    let was = prev_store::atomic::FileIdentity::of_path(&path).unwrap();
    let watch_changed = |path: &Path, was: Option<&FileIdentity>| {
        Told::default().news(
            &[(path.to_owned(), was.cloned())],
            std::time::Instant::now(),
        )
    };
    assert!(!watch_changed(&path, Some(&was)));
    let next = dir.path().join("next");
    std::fs::write(&next, b"def").unwrap();
    std::fs::rename(next, &path).unwrap();
    assert!(watch_changed(&path, Some(&was)));
    assert!(watch_changed(&path, None));
    let refreshed = FileIdentity::of_path(&path).unwrap();
    assert!(!watch_changed(&path, Some(&refreshed)));
}

/// A photo with markup cannot take in the new file yet; that is no reason to
/// wake the window twice a second for as long as it stays open.
#[cfg(test)]
#[test]
fn a_change_that_has_to_wait_is_told_once_and_again_after_a_few_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo");
    std::fs::write(&path, b"abc").unwrap();
    let files = [(path.clone(), FileIdentity::of_path(&path).ok())];
    std::fs::write(&path, b"abcdef").unwrap();
    let (mut told, start) = (Told::default(), std::time::Instant::now());
    assert!(told.news(&files, start));
    assert!(!told.news(&files, start + PDF_WATCH));
    // Another change is news at once.
    std::fs::write(&path, b"abcdefghi").unwrap();
    assert!(told.news(&files, start + PDF_WATCH * 2));
    assert!(!told.news(&files, start + PDF_WATCH * 3));
    assert!(told.news(&files, start + PDF_WATCH * 2 + WATCH_AGAIN));
    // Taken in: nothing more to tell.
    let shown = [(path.clone(), FileIdentity::of_path(&path).ok())];
    assert!(!told.news(&shown, start + WATCH_AGAIN * 3));
}
