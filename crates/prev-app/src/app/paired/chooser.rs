//! A ticket names one invitation to fill one side of a particular window.
//! The empty side never enters the tab list or the document command path.
use super::*;
use prev_store::settings::SplitOrientation;
use std::sync::atomic::{AtomicU64, Ordering};
use ui::reading::{self as bar, split::Companion};

#[derive(Clone, Copy, Debug)]
pub enum ComparisonState {
    Choosing(Choosing),
    Paired(Pair),
}

impl ComparisonState {
    pub(in crate::app) fn orientation(self) -> SplitOrientation {
        match self {
            Self::Choosing(c) => c.orientation,
            Self::Paired(p) => p.orientation,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ticket {
    pub(in crate::app) window: window::Id,
    pub owner: DocId,
    request_id: u64,
}

impl Ticket {
    fn fresh(window: window::Id, owner: DocId) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            window,
            owner,
            request_id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Choosing {
    pub ticket: Ticket,
    orientation: SplitOrientation,
    pub(super) empty_first: bool,
    pub(super) scroll: LinkedScroll,
    ratio: f32,
    drag_start: Option<f32>,
    pub(in crate::app) menu: bool,
    pub hovering: bool,
    pending: bool,
}

#[derive(Clone, Debug)]
pub enum Choice {
    ToggleMenu,
    Close,
    Swap,
    Resize(Drag),
    Again,
    Tab(DocId),
    Picker,
    Files(Result<Vec<PathBuf>, String>),
    Probed(tab_open::Probed),
}

impl Tab {
    pub fn can_share_pane(&self) -> bool {
        let Content::Document(d) = &self.content else {
            return false;
        };
        self.compare_candidate()
            || (d.markdown.is_none()
                && d.images.is_none()
                && d.pdf.is_none()
                && Kind::of(&self.content) == Kind::Viewer)
            || d.markdown.as_ref().is_some_and(|m| !m.split_view_active())
            || d.images.as_ref().is_some_and(|p| !p.split_view_active())
    }

    pub(super) fn can_choose(&self) -> bool {
        self.can_share_pane()
            && matches!(&self.content, Content::Document(d)
            if d.pdf.as_ref().is_some_and(|p| p.has_document())
            || d.markdown.is_some() || d.images.as_ref().is_some_and(|p| p.is_current_ready()))
    }

    fn orientation(&self) -> Option<SplitOrientation> {
        let Content::Document(d) = &self.content else {
            return None;
        };
        d.split_orientation()
    }
}

impl Window {
    pub fn pair(&self) -> Option<Pair> {
        match self.comparison_state? {
            ComparisonState::Paired(pair) => Some(pair),
            _ => None,
        }
    }

    pub fn choosing(&self) -> Option<Choosing> {
        match self.comparison_state? {
            ComparisonState::Choosing(c) => Some(c),
            _ => None,
        }
    }

    pub fn vacant_at(&self, point: iced::Point) -> Option<Ticket> {
        let c = self.choosing()?;
        (c.ticket.owner == self.active_tab().id
            && !self.settings_open
            && self.companion_bounds.get().contains(point))
        .then_some(c.ticket)
    }

    pub(super) fn companion_length(&self) -> Option<f32> {
        let bounds = self.companion_bounds.get();
        let (first, ratio) = match self.comparison_state? {
            ComparisonState::Choosing(c) => (c.empty_first, c.ratio),
            ComparisonState::Paired(p) => (p.docs[0] != self.active_tab().id, p.ratio),
        };
        let extent = match self.comparison_state?.orientation() {
            SplitOrientation::Vertical => bounds.width,
            SplitOrientation::Horizontal => bounds.height,
        };
        (extent > 1.).then_some(extent / if first { ratio } else { 1. - ratio })
    }
}

impl Prev {
    // The viewport's widget tree is rebuilt across split transitions.
    // Reflow Markdown around the same paragraph.
    pub(super) fn preserve_view(&mut self, doc: DocId) -> Task<Message> {
        if let Some(md) = self.markdown_mut(doc) {
            return md
                .preserve_reading_position()
                .map(move |m| Message::Markdown(doc, m));
        }
        if let Some(position) = self.carry(doc) {
            return self.return_to(doc, position);
        }
        Task::none()
    }

    pub(in crate::app) fn position_reference(
        &mut self,
        owner: DocId,
        action: ui::reading::split::Reference,
    ) -> Task<Message> {
        if self.pdf_mut(owner).is_some() {
            self.with_pdf(owner, |p| p.position_reference(action))
        } else if self.markdown_mut(owner).is_some() {
            self.update_markdown(owner, |p| p.position_reference(action))
        } else {
            self.with_images(owner, |p| p.position_reference(action))
        }
    }

    pub(in crate::app) fn toggle_orientation(
        &mut self,
        doc: DocId,
        orientation: SplitOrientation,
    ) -> Option<Task<Message>> {
        let (id, _) = self.locate(doc)?;
        let active = self.windows[&id]
            .comparison_state
            .map(ComparisonState::orientation);
        self.show_split(doc, (active != Some(orientation)).then_some(orientation))
    }

    // Internal layout requests, including edge drops, never toggle off. An explicit second
    // view of the same document keeps its own reader's command path.
    pub fn show_split(
        &mut self,
        doc: DocId,
        orientation: Option<SplitOrientation>,
    ) -> Option<Task<Message>> {
        let (id, _) = self.locate(doc)?;
        let win = &self.windows[&id];
        if win.active_tab().id != doc || self.quit_in_progress() {
            return Some(Task::none());
        }
        if win.comparison_state.is_none() && !win.active_tab().can_choose() {
            return None;
        }
        // An orientation choice also creates the empty pane. The same
        // flyout remains usable while the reader adjusts or closes it.
        if self.window_busy_for_split(id, true) {
            return Some(Task::none());
        }
        let peer = self.windows[&id].pair().and_then(|p| p.other(doc));
        let place = self.preserve_view(doc);
        let other_place = peer.map_or_else(Task::none, |other| self.preserve_view(other));
        let win = self.windows.get_mut(&id)?;
        win.companion_bounds.set(iced::Rectangle::default());
        match (win.comparison_state.as_mut(), orientation) {
            (Some(_), None) => win.set_pair(None),
            (Some(ComparisonState::Choosing(c)), Some(o)) => {
                c.orientation = o;
                c.drag_start = None;
                c.menu = false;
            }
            (Some(ComparisonState::Paired(p)), Some(o)) => {
                p.orientation = o;
                p.drag_start = None;
            }
            (None, _) => {
                win.comparison_state = Some(ComparisonState::Choosing(Choosing {
                    ticket: Ticket::fresh(id, doc),
                    orientation: orientation
                        .or_else(|| win.active_tab().orientation())
                        .unwrap_or_default(),
                    empty_first: false,
                    scroll: LinkedScroll::default(),
                    ratio: 0.5,
                    drag_start: None,
                    menu: false,
                    hovering: false,
                    pending: false,
                }));
            }
        }
        if let Some(o) = orientation {
            self.save_and_broadcast_split_orientation(o);
        }
        Some(Task::batch([place, other_place]))
    }

    pub(in crate::app) fn choose(&mut self, ticket: Ticket, choice: Choice) -> Task<Message> {
        let Ticket {
            window: id, owner, ..
        } = ticket;
        let Some(mut c) = self
            .windows
            .get(&id)
            .and_then(Window::choosing)
            .filter(|c| c.ticket == ticket && self.active(id) == Some(owner))
        else {
            return Task::none();
        };
        if self.quit_in_progress() || self.window_busy_for_split(id, matches!(choice, Choice::Swap))
        {
            if matches!(choice, Choice::Files(_) | Choice::Probed(_)) {
                c.pending = false;
                self.windows.get_mut(&id).unwrap().comparison_state =
                    Some(ComparisonState::Choosing(c));
            }
            return Task::none();
        }
        let mut task = Task::none();
        match choice {
            Choice::Close => return self.show_split(owner, None).unwrap_or_default(),
            Choice::ToggleMenu => c.menu = !c.menu,
            Choice::Swap => {
                c.empty_first ^= true;
                c.scroll.rates.swap(0, 1);
                c.ratio = 1. - c.ratio;
                c.drag_start = None;
                c.hovering = false;
                let win = self.windows.get_mut(&id).unwrap();
                win.companion_bounds.set(iced::Rectangle::default());
                task = self.preserve_view(owner);
            }
            Choice::Resize(Drag::Started) => c.drag_start = Some(c.ratio),
            Choice::Resize(Drag::Ended) => c.drag_start = None,
            Choice::Resize(Drag::Moved(delta)) => {
                if let (Some(start), Some(length)) =
                    (c.drag_start, self.windows[&id].companion_length())
                    && delta.is_finite()
                {
                    let min = (160. / length).clamp(0.25, 0.5);
                    c.ratio = (start + delta / length).clamp(min, 1. - min);
                }
            }
            Choice::Again => {
                let win = self.windows.get_mut(&id).unwrap();
                win.set_pair(None);
                let place = self.preserve_view(owner);
                let open = self.position_reference(
                    owner,
                    ui::reading::split::Reference::Fill {
                        empty_first: c.empty_first,
                        scroll: c.scroll,
                        first_share: c.ratio,
                        orientation: c.orientation,
                    },
                );
                return Task::batch([place, open]);
            }
            Choice::Tab(doc) => return self.fill_pane(ticket, doc),
            Choice::Picker => {
                c.menu = false;
                c.pending = true;
                c.ticket = Ticket::fresh(id, owner);
                task = Task::perform(dialog::open_split_file(), move |paths| {
                    Message::Choose(c.ticket, Choice::Files(paths))
                });
            }
            Choice::Files(files) => {
                c.pending = false;
                c.menu = false;
                c.hovering = false;
                match files {
                    Ok(paths) if paths.len() == 1 => {
                        c.ticket = Ticket::fresh(id, owner);
                        c.pending = true;
                        task = Task::run(
                            tab_open::probe_paths(paths, filetype::detect_path),
                            move |(mut files, _)| {
                                Message::Choose(c.ticket, Choice::Probed(files.remove(0)))
                            },
                        );
                    }
                    Ok(paths) if paths.is_empty() => {}
                    _ => {
                        self.tab_mut(owner).unwrap().notice =
                            Some("Choose one document for Split View.".into())
                    }
                }
            }
            Choice::Probed(file) => {
                c.pending = false;
                self.windows.get_mut(&id).unwrap().comparison_state =
                    Some(ComparisonState::Choosing(c));
                return self.choose_file(ticket, file);
            }
        }
        self.windows.get_mut(&id).unwrap().comparison_state = Some(ComparisonState::Choosing(c));
        task
    }

    fn choose_file(&mut self, ticket: Ticket, file: tab_open::Probed) -> Task<Message> {
        let path = file.path;
        if let Some(doc) =
            showing(&self.windows, &path).or_else(|| self.session.sleeping_owner(&path))
        {
            // An image tab may own a whole folder. Never change the owner's
            // currently displayed photo to make a second file appear.
            if self
                .images_mut(doc)
                .is_some_and(|images| prev_store::paths::canonical(images.current_path()) != path)
            {
                self.tab_mut(ticket.owner).unwrap().notice =
                    Some("That photo belongs to an open group. Select it in its tab first.".into());
                return Task::none();
            }
            return self.fill_pane(ticket, doc);
        }
        let Some(info) = file.metadata.filter(|m| m.is_file()) else {
            self.tab_mut(ticket.owner).unwrap().notice =
                Some("Cove couldn’t open that document.".into());
            return Task::none();
        };
        let mut d = Document {
            path: path.clone(),
            kind: file.kind,
            pdf: None,
            images: None,
            markdown: None,
        };
        let (doc, start, load) = match &d.kind {
            Ok(Some(FileKind::Pdf)) => {
                let (pdf, load) = self.prepare_pdf(&path);
                d.pdf = Some(Box::new(pdf));
                let (doc, start) = self.insert_tab(Content::Document(d), ticket.window);
                (doc, start, load.map(move |m| Message::Pdf(doc, m)))
            }
            Ok(Some(FileKind::Markdown)) => {
                let (md, load) = self.prepare_markdown(&path);
                d.markdown = Some(Box::new(md));
                let (doc, start) = self.insert_tab(Content::Document(d), ticket.window);
                (doc, start, load.map(move |m| Message::Markdown(doc, m)))
            }
            Ok(Some(FileKind::Image(_) | FileKind::Svg)) => {
                let source = match d.kind {
                    Ok(Some(FileKind::Image(format))) => Source::Raster(format),
                    _ => Source::Svg,
                };
                let (image, load) = self.prepare_images(vec![(path.clone(), source)]);
                d.kind = Ok(None);
                d.images = Some(Box::new(image));
                let (doc, start) = self.insert_tab(Content::Document(d), ticket.window);
                self.session.probed_photos(
                    doc,
                    BTreeMap::from([(
                        path.clone(),
                        prev_store::atomic::FileIdentity::from_metadata(&info),
                    )]),
                );
                (doc, start, load.map(move |m| Message::Image(doc, m)))
            }
            _ => {
                self.tab_mut(ticket.owner).unwrap().notice =
                    Some("Choose a PDF, Markdown file, photo or SVG.".into());
                return Task::none();
            }
        };
        let recent = if prev::recents_macos::note_probed_file(&path, &info) {
            self.opened_recents(vec![start::RecentFile::new(
                path,
                &info,
                self.previews_on(),
            )])
        } else {
            Task::none()
        };
        Task::batch([start, load, recent, self.fill_pane(ticket, doc)])
    }

    pub(in crate::app) fn fill_pane(&mut self, ticket: Ticket, doc: DocId) -> Task<Message> {
        let id = ticket.window;
        let Some(c) = self
            .windows
            .get(&id)
            .and_then(Window::choosing)
            .filter(|c| c.ticket == ticket && self.active(id) == Some(ticket.owner))
        else {
            return Task::none();
        };
        if self.quit_in_progress() || self.window_busy(id) {
            return Task::none();
        }
        if doc == ticket.owner {
            return self.choose(ticket, Choice::Again);
        }
        let Some((source, _)) = self.locate(doc) else {
            return Task::none();
        };
        if !self.tab(doc).is_some_and(Tab::can_share_pane) || self.window_busy(source) {
            return Task::none();
        }
        let moved = if source != id {
            if !self.can_move_tab(doc) {
                return Task::none();
            }
            self.move_tab(doc, tab_move::Destination::Companion(id))
        } else {
            Task::none()
        };
        if self.locate(doc).map(|p| p.0) != Some(id) {
            return moved;
        }
        let open = self.wake_session_tab(doc);
        let place = self.preserve_view(ticket.owner);
        let docs = if c.empty_first {
            [doc, ticket.owner]
        } else {
            [ticket.owner, doc]
        };
        let win = self.windows.get_mut(&id).unwrap();
        win.companion_bounds.set(iced::Rectangle::default());
        win.set_pair(Some(Pair {
            docs,
            ratio: c.ratio,
            orientation: c.orientation,
            drag_start: None,
            scroll: c.scroll,
        }));
        Task::batch([moved, open, place])
    }
}

impl Prev {
    pub(in crate::app) fn companion(&self, id: window::Id) -> Option<Companion<'_>> {
        let win = &self.windows[&id];
        let active = win.active_tab().id;
        let state = win.comparison_state?;
        let bounds = &win.companion_bounds;
        let orientation = state.orientation();
        if let ComparisonState::Choosing(c) = state {
            let ticket = c.ticket;
            return Some(Companion {
                link: None,
                body: self.vacancy(id, c).map(ui::Outside::new),
                first: c.empty_first,
                ratio: c.ratio,
                orientation,
                bounds,
                resize: Box::new(move |drag| {
                    ui::Outside::new(Message::Choose(ticket, Choice::Resize(drag)))
                }),
            });
        }
        let pair = win.pair()?;
        let other = pair.other(active)?;
        let peer = self.tab(other)?;
        if win.live_pair_candidate(active).is_some() && win.live_pair_candidate(other).is_some() {
            // Retain the two-PDF canvas, pinch routing and linking controls.
            return None;
        }
        let Content::Document(d) = &peer.content else {
            return None;
        };
        let first = pair.docs[0] == other;
        let send = move |action| Message::Pair(id, active, other, action);
        let page = if let Some(pdf) = &d.pdf {
            pdf.comparison_canvas()
                .map(move |m| send(PaneAction::Peer(Box::new(m))))
        } else if let Some(image) = &d.images {
            use prev::image::canvas::CanvasEvent;
            image.comparison_canvas().map(move |m| match m {
                image_window::Message::Markup(_, ref message) if passive_view(message) => {
                    Message::Image(other, m)
                }
                image_window::Message::Canvas(
                    CanvasEvent::ViewChanged { .. }
                    | CanvasEvent::Tick(_)
                    | CanvasEvent::ZoomBy { .. }
                    | CanvasEvent::Pan { .. },
                ) => Message::Image(other, m),
                _ => Message::Nothing,
            })
        } else if let Some(md) = &d.markdown {
            let width = if orientation == SplitOrientation::Vertical {
                win.size.width * if first { pair.ratio } else { 1. - pair.ratio }
            } else {
                win.size.width
            };
            md.comparison_canvas(&self.theme, width)
                .map(move |m| match m {
                    markdown::Message::Scrolled(_) => Message::Markdown(other, m),
                    _ => Message::Nothing,
                })
        } else {
            container(text("Opening…")).center(Fill).into()
        };
        let page = ui::bound::Bound::new(other, page);
        let page = if d.pdf.is_some() {
            page.viewport_only()
        } else {
            page.block_keyboard(true)
        };
        let page = page.observe(move |event, cursor, bounds| {
            (cursor.is_over(bounds)
                && match event {
                    // Only a secondary press may reach the inactive PDF canvas.
                    Event::Mouse(iced::mouse::Event::ButtonPressed(button)) => {
                        d.pdf.is_none() || !bar::context_menu::secondary(*button, self.modifiers)
                    }
                    Event::Touch(iced::touch::Event::FingerPressed { .. }) => true,
                    _ => false,
                })
            .then(|| (send(PaneAction::Activate), true))
        });
        Some(Companion {
            link: pair.scroll.enabled.then_some(bar::split::ScrollLink {
                scroll: pair.scroll,
                mode: self.settings.linked_scroll_mode,
            }),
            body: Element::from(page).map(ui::Outside::new),
            first,
            ratio: pair.ratio,
            orientation,
            bounds,
            resize: Box::new(move |drag| ui::Outside::new(send(PaneAction::Resize(drag)))),
        })
    }

    fn vacancy(&self, id: window::Id, c: Choosing) -> Element<'_, Message> {
        use iced::widget::{button, column};
        let win = &self.windows[&id];
        let send = move |choice| Message::Choose(c.ticket, choice);
        let incoming = self.window_drop.as_ref().filter(
            |drop| matches!(drop.over, Some(window_drop::Over::Vacant(t)) if t == c.ticket),
        );
        let over = incoming.is_some()
            || c.hovering
            || win
                .strip
                .dragging()
                .is_some_and(|drag| drag.pulled && win.vacant_at(drag.at).is_some());
        let ready = incoming.is_none_or(|drop| drop.chosen);
        let body: Element<'_, Message> = if c.menu && !over {
            let label = |name| {
                text(name)
                    .size(12)
                    .font(bar::name_font())
                    .style(|t| text::Style {
                        color: Some(bar::ink(t)),
                    })
            };
            let mut list = column![
                pane_button("Open File…".into(), send(Choice::Picker)),
                pane_button("This Document Again".into(), send(Choice::Again)),
                container(label("Open Tabs")).padding([5, 8]),
            ]
            .spacing(2);
            let mut count = 0;
            let mut names = BTreeMap::<_, Vec<&Path>>::new();
            for tab in self.windows.values().flat_map(|w| &w.tabs) {
                if let Content::Document(d) = &tab.content {
                    names
                        .entry(tab.content.title())
                        .or_default()
                        .push(d.shown_path());
                }
            }
            let others = std::iter::once((id, win)).chain(
                self.windows
                    .iter()
                    .filter(|(w, _)| **w != id)
                    .map(|(&w, v)| (w, v)),
            );
            for (source, window) in others {
                if source != id && self.window_busy(source) {
                    continue;
                }
                for tab in &window.tabs {
                    if tab.id == c.ticket.owner
                        || !tab.can_share_pane()
                        || (source != id && !self.can_move_tab(tab.id))
                    {
                        continue;
                    }
                    let Content::Document(d) = &tab.content else {
                        continue;
                    };
                    let name = tab.content.title();
                    let detail = bar::open_menu::distinguishing_folder(
                        d.shown_path(),
                        names[&name].iter().copied(),
                    );
                    list = list.push(ui::bound::Bound::new(
                        tab.id,
                        file_button(
                            name,
                            detail,
                            Some(shown_path(d.shown_path())),
                            send(Choice::Tab(tab.id)),
                        ),
                    ));
                    count += 1;
                }
            }
            if count == 0 {
                list = list.push(container(text("No other tabs").size(12)).padding([3, 8]));
            }
            list = list.push(container(label("Recent Files")).padding([5, 8]));
            let recents = self.recent_menu_entries();
            if recents.is_empty() {
                list = list.push(container(text("No recent files").size(12)).padding([3, 8]));
            }
            // Hovering a recent file shows its name and folder,
            // read like Finder, as in the ⋯ Open File lists.
            for (name, path) in recents {
                let (location, missing) = bar::open_menu::recent_detail(&path);
                let file = path
                    .file_name()
                    .map_or_else(|| name.clone(), |n| n.to_string_lossy().into_owned());
                let row = file_button(
                    name,
                    None,
                    None,
                    send(Choice::Files(Ok(vec![path.clone()]))),
                );
                list = list.push(ui::bound::Bound::new(
                    path,
                    bar::recent_reveal(row, file, location, missing, bar::FilePlacement::Menu),
                ));
            }
            let card = column![
                bar::reading_scroll::decorate(
                    bar::reading_scroll::scroll(list, bar::reading_scroll::Kind::Menu).width(Fill),
                    bar::reading_scroll::Kind::Menu,
                ),
                small_button("Cancel", send(Choice::ToggleMenu))
            ]
            .spacing(6);
            let card = container(card)
                .padding(8)
                .max_width(286)
                .max_height(368)
                .style(bar::menu_surface);
            // Like every panel, a click outside it closes it (Escape does too).
            let close = send(Choice::ToggleMenu);
            ui::bound::Bound::new((), card)
                .observe(move |event, cursor, bounds| {
                    (matches!(
                        event,
                        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_))
                    ) && cursor.position().is_some_and(|p| !bounds.contains(p)))
                    .then(|| (close.clone(), false))
                })
                .into()
        } else {
            let plus = button(
                text("+")
                    .size(28)
                    .align_x(Center)
                    .align_y(Center)
                    .width(Fill)
                    .height(Fill),
            )
            .width(44)
            .height(44)
            .padding(0)
            .on_press(send(Choice::ToggleMenu))
            .style(|t, s| button::Style {
                background: Some(bar::cta_fill(t, s).into()),
                text_color: bar::cta_ink(t),
                border: iced::border::rounded(22),
                ..Default::default()
            });
            let hint = if over && ready {
                "Release to open here"
            } else if over {
                "Hold to open here"
            } else if c.pending {
                "Opening…"
            } else {
                "Choose or drop a document"
            };
            column![
                bar::hover(plus, "Choose a document"),
                text(hint).align_x(Center).size(13).style(|t| text::Style {
                    color: Some(bar::title(t))
                }),
                small_button("Cancel", send(Choice::Close))
            ]
            .align_x(Center)
            .spacing(12)
            .into()
        };
        let center = container(body)
            .padding(if c.menu {
                iced::Padding::default().top(42).bottom(8).left(8).right(8)
            } else {
                iced::Padding::from(8)
            })
            .center(Fill);
        container(center)
            .width(Fill)
            .height(Fill)
            .style(move |t| {
                if over {
                    container::Style::default()
                        .background(bar::selection_fill(t))
                        .border(
                            iced::border::rounded(12)
                                .width(if ready { 3. } else { 1.5 })
                                .color(bar::active_ink(t)),
                        )
                } else {
                    bar::reading_page(t)
                }
            })
            .into()
    }
}

fn small_button(label: &'static str, message: Message) -> Element<'static, Message> {
    iced::widget::button(text(label).size(12.))
        .padding([3, 8])
        .style(|t, s| bar::menu_row_style(t, s, false))
        .on_press(message)
        .into()
}

fn pane_button(title: String, message: Message) -> Element<'static, Message> {
    file_button(title, None, None, message)
}

fn file_button(
    title: String,
    detail: Option<String>,
    path: Option<String>,
    message: Message,
) -> Element<'static, Message> {
    use iced::widget::{button, responsive};
    let name = responsive(move |size| {
        let (shown, shortened) = bar::file_label(&title, detail.as_deref(), 13., size.width);
        let label = text(shown)
            .size(13)
            .wrapping(text::Wrapping::None)
            .width(Fill);
        match &path {
            Some(path) if shortened => {
                let folder = Path::new(path).parent().map(shown_path).unwrap_or_default();
                bar::hover_with_hint(label, title.clone(), folder)
            }
            Some(path) => bar::hover(label, path.clone()),
            None => label.into(),
        }
    });
    button(container(name).height(18).width(Fill).clip(true))
        .padding([5, 8])
        .width(Fill)
        .style(|t, s| bar::menu_row_style(t, s, false))
        .on_press(message)
        .into()
}
