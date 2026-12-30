use super::*;

const HALF_REDACTED: &str = "No pages were added. Redacting stopped partway in the PDF you dragged, so its pages may still hold what you meant to remove.";
const SOURCE_BUSY: &str = "No pages were added. The PDF you dragged is still finishing another change. Try again in a moment.";

impl Prev {
    /// Esc: the cards go, and come up no more in this drag, which ends as
    /// a plain move.
    pub(in super::super) fn cancel_window_drop(&mut self) -> Task<Message> {
        if let Some(drop) = self.window_drop.as_mut() {
            drop.cancelled = true;
            drop.over = None;
        }
        self.disarm()
    }

    /// The window drag ends with nothing dropped: whatever it brought up
    /// goes, and the window moved by its top bar shows fully again.
    pub(in super::super) fn end_window_drop(&mut self) -> Task<Message> {
        let task = self.disarm();
        self.window_drop_picture = None;
        let restore = match self.window_drop.take() {
            Some(drop) if matches!(drop.origin, Origin::Tab) => {
                if let Some(window) = self.windows.get_mut(&drop.source)
                    && window
                        .file_split
                        .is_some_and(|hold| hold.tab == Some(drop.doc))
                {
                    window.file_split = None;
                }
                Task::none()
            }
            Some(drop)
                if matches!(drop.origin, Origin::TopBar { .. })
                    && drop.shown < 1.0
                    && self.windows.contains_key(&drop.source) =>
            {
                self.fade_window_to(drop.source, 1.0, prev::drag_preview_macos::FADE_SECONDS)
            }
            _ => Task::none(),
        };
        // Anything still moving goes on with frames of its own.
        let going = self.keep_motion_going();
        Task::batch([task, restore, going])
    }

    /// The window moved by its top bar was let go.
    pub(super) fn window_dropped(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let Origin::TopBar { home, .. } = drop.origin else {
            return self.end_window_drop();
        };
        let (task, dropped) = self.drop_where_armed(&drop, pointer_now());
        let mut tasks = vec![task];
        match dropped {
            // Its pages were copied: it glides back where it started, as a
            // drag that ends in another app does, and shows fully again.
            Some(Dropped::Copied) => {
                if let Some(home) = home {
                    if let Some(drop) = self.window_drop.as_mut() {
                        drop.shown = 1.0;
                    }
                    let from = self
                        .windows
                        .get(&drop.source)
                        .and_then(|window| window.position)
                        .unwrap_or(home);
                    tasks.push(self.glide_window_to(
                        drop.source,
                        from,
                        home,
                        prev::drag_preview_macos::FLIGHT_SECONDS,
                    ));
                }
            }
            // Its tabs joined another window: it is gone, or (if some tab
            // could not move after all) shows fully again where let go.
            Some(Dropped::Moved) | None => {}
        }
        tasks.push(self.end_window_drop());
        Task::batch(tasks)
    }

    /// A tab released over an overlay stays put on a miss. Return `true`
    /// when the overlay consumed the release.
    pub(in super::super) fn tab_dropped(
        &mut self,
        doc: DocId,
        screen: Option<Point>,
    ) -> (Task<Message>, bool) {
        let Some(drop) = self.window_drop.clone().filter(|drop| drop.doc == doc) else {
            return (Task::none(), false);
        };
        let (task, dropped) = self.drop_where_armed(&drop, screen);
        let end = self.end_window_drop();
        // A missed card or an unfinished hold consumed the drag too.
        // Falling through would detach the tab into an unrelated window.
        let consumed = drop.cancelled || drop.over.is_some();
        (Task::batch([task, end]), dropped.is_some() || consumed)
    }

    /// A cached hover cannot establish where the button came up.
    fn drop_where_armed(
        &mut self,
        drop: &WindowDrop,
        screen: Option<Point>,
    ) -> (Task<Message>, Option<Dropped>) {
        let over = screen.and_then(|screen| self.drop_over(drop, screen, None));
        let (Some(armed), Some(over)) = (drop.armed, over) else {
            return (Task::none(), None);
        };
        let chosen = match drop.spot {
            Some((spot @ Spot::Edge(..), since)) => {
                drop.chosen
                    && spot
                        .settle(self.settings.edge_split_delay)
                        .is_some_and(|wait| paired::edge_now() >= since + wait)
            }
            _ => drop.chosen,
        };
        if drop.cancelled
            || !chosen
            || armed != over.target()
            || self.window_busy(armed)
            || !drop.docs.iter().all(|&doc| self.can_move_tab(doc))
        {
            return (Task::none(), None);
        }
        // A stationary pointer can see a new gap before the next window
        // tick. Require the line that is shown now, in the same receiver.
        let Some((previous, _)) = drop.spot else {
            return (Task::none(), None);
        };
        let confirmed = match self.spot_at(over) {
            Some(Spot::Card(id, DropTarget::PagesGap(gap))) => {
                matches!(previous, Spot::Card(window, DropTarget::PagesGap(_)) if window == id)
                    && self.pdf_shown_in(id).and_then(PdfWindow::sidebar_drop_gap) == Some(gap)
            }
            Some(spot) => spot == previous,
            None => false,
        };
        if !confirmed {
            return (Task::none(), None);
        }
        match over {
            Over::Start(target) => (self.join_tabs(drop, target, None), Some(Dropped::Moved)),
            Over::Rails(_) => (Task::none(), None),
            Over::Edge(target, edge) => {
                let task = self.open_on_side(target, edge, paired::Choice::Tab(drop.doc));
                let moved = self.locate(drop.doc).is_some_and(|(id, _)| id == target);
                if !moved {
                    return (task, None);
                }
                // The window's other tabs come along, in order,
                // behind the split, just as when joining a tab bar.
                let rest = self.bring_companions(drop, target);
                (Task::batch([task, rest]), Some(Dropped::Moved))
            }
            Over::Vacant(ticket) => {
                let dock = self.fill_pane(ticket, drop.doc);
                if self.locate(drop.doc).map(|p| p.0) != Some(ticket.window) {
                    return (dock, None);
                }
                let rest = self.bring_companions(drop, ticket.window);
                (Task::batch([dock, rest]), Some(Dropped::Moved))
            }
            Over::Row(target, _) => {
                let window = &self.windows[&target];
                let index = window
                    .strip
                    .landing()
                    .filter(|_| window.strip.incoming() == Some(drop.doc))
                    .map(|slot| window.row_place(slot));
                window.strip.set_incoming(None);
                let task = self.join_tabs(drop, target, index);
                // The tabs slide into place from where the tab was shown.
                if let Some(window) = self.windows.get(&target) {
                    window.strip.arrive_with(drop.doc, &drop.docs);
                }
                (task, Some(Dropped::Moved))
            }
            Over::Join(target, _) => self.fly_and_join(drop, target),
            Over::Pages(target, local) => {
                let Some(target_doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
                    return (Task::none(), None);
                };
                let Some(choice) = self
                    .pdf_mut(target_doc)
                    .and_then(|pdf| pdf.window_drop_target(local.x, local.y))
                else {
                    return (Task::none(), None);
                };
                self.drop_on_pages(drop, target, target_doc, choice, local)
            }
        }
    }

    /// Every tab `drop` brings joins window `target`, in order, at place
    /// `index` among its tabs or last; the one its window showed is shown.
    fn join_tabs(
        &mut self,
        drop: &WindowDrop,
        target: window::Id,
        index: Option<usize>,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        for (step, &doc) in drop.docs.iter().enumerate() {
            tasks.push(self.move_tab(
                doc,
                tab_move::Destination::Window(target, index.map(|at| at + step)),
            ));
        }
        if self.active(target) != Some(drop.doc) {
            tasks.push(self.select(target, drop.doc));
        }
        Task::batch(tasks)
    }

    fn fly_and_join(
        &mut self,
        drop: &WindowDrop,
        target: window::Id,
    ) -> (Task<Message>, Option<Dropped>) {
        let flight = self.fly_into_row(drop, target);
        let joined = self.join_tabs(drop, target, None);
        (Task::batch([flight, joined]), Some(Dropped::Moved))
    }

    /// The dragged window's other tabs, in order, behind the one dropped.
    fn bring_companions(&mut self, drop: &WindowDrop, target: window::Id) -> Task<Message> {
        let rest = drop.docs.iter().filter(|&&doc| doc != drop.doc);
        Task::batch(rest.map(|&doc| self.move_tab(doc, tab_move::Destination::Companion(target))))
    }

    /// The dragged window, small, flies from under the pointer into window
    /// `target`'s tab bar, where its tabs go.
    fn fly_into_row(&mut self, drop: &WindowDrop, target: window::Id) -> Task<Message> {
        let Some(to) = self.row_end(target) else {
            return Task::none();
        };
        match drop.origin {
            Origin::Tab => {
                if let Some((flight, (x, y, width, height), alpha)) =
                    prev::drag_preview_macos::preview_to_flight()
                {
                    let from = Rectangle::new(
                        Point::new(x as f32, y as f32),
                        Size::new(width as f32, height as f32),
                    );
                    return self.start_motion(window_motion::Motion {
                        mover: window_motion::Mover::Flight(flight),
                        alpha: (alpha.max(0.6), 0.0),
                        rect: Some((from, to)),
                        start: Instant::now(),
                        seconds: prev::drag_preview_macos::FLIGHT_SECONDS,
                        instant: self.motion_off(),
                    });
                }
                Task::none()
            }
            Origin::TopBar { size, .. } => {
                let small = Size::new(size.width * FROM_CARD, size.height * FROM_CARD);
                let from = Rectangle::new(
                    Point::new(
                        drop.pointer.x - small.width / 2.0,
                        drop.pointer.y - small.height / 2.0,
                    ),
                    small,
                );
                self.fly(drop.source, from, to, (0.9, 0.0))
            }
        }
    }

    /// Window drag `drop` let go on window `target`'s `choice`.
    fn drop_on_pages(
        &mut self,
        drop: &WindowDrop,
        target: window::Id,
        target_doc: DocId,
        choice: DropTarget,
        local: Point,
    ) -> (Task<Message>, Option<Dropped>) {
        let cards = self.cards_for(drop);
        let doc = drop.doc;
        match choice {
            DropTarget::OpenInNewTab if cards.tabs > 0 => self.fly_and_join(drop, target),
            DropTarget::AddToThisPdf | DropTarget::PagesGap(_) if cards.add => {
                match self.drop_offer(doc) {
                    Some(Offer::File(path)) => {
                        // Exactly as the file dropped from Finder.
                        let Some(pdf) = self.pdf_mut(target_doc) else {
                            return (Task::none(), None);
                        };
                        let (task, _, taken) = pdf.drop_in_with_target(
                            local.x,
                            local.y,
                            prev::drag::Dropped::Files(vec![path]),
                            prev::drag::Action::Copy,
                            false,
                            choice,
                        );
                        (
                            task.map(move |message| Message::Pdf(target_doc, message)),
                            taken.then_some(Dropped::Copied),
                        )
                    }
                    Some(Offer::Pdf) => self.copy_pages_in(doc, target_doc, choice),
                    None => (Task::none(), None),
                }
            }
            _ => (Task::none(), None),
        }
    }

    /// PDF `doc`'s pages, with every edit accepted in it, go into PDF
    /// `target_doc` where `choice` says.
    pub(in super::super) fn copy_pages_in(
        &mut self,
        doc: DocId,
        target_doc: DocId,
        choice: DropTarget,
    ) -> (Task<Message>, Option<Dropped>) {
        let Some(pdf) = self.pdf_mut(target_doc) else {
            return (Task::none(), None);
        };
        let (commit_here, id) = pdf.begin_window_insert(choice);
        let commit_here = commit_here.map(move |message| Message::Pdf(target_doc, message));
        let Some(id) = id else {
            return (commit_here, None);
        };
        let Some(source) = self.pdf_mut(doc) else {
            if let Some(pdf) = self.pdf_mut(target_doc) {
                pdf.cancel_pending_insert(id);
            }
            return (commit_here, None);
        };
        let half_redacted = source.half_redacted();
        let (commit_there, bytes) = source.export_document();
        let commit_there = commit_there.map(move |message| Message::Pdf(doc, message));
        let Some(bytes) = bytes else {
            // The dragged PDF is busy with a page change, or half redacted:
            // say so where the user let go, rather than nothing happening.
            if let Some(pdf) = self.pdf_mut(target_doc) {
                pdf.cancel_pending_insert(id);
                pdf.set_notice(if half_redacted {
                    HALF_REDACTED.to_owned()
                } else {
                    SOURCE_BUSY.to_owned()
                });
            }
            return (Task::batch([commit_here, commit_there]), None);
        };
        let insert = Task::perform(bytes, move |result| {
            Message::Pdf(
                target_doc,
                pdf_window::Message::InsertRead(id, result.map(|bytes| vec![bytes])),
            )
        });
        (
            Task::batch([commit_here, commit_there, insert]),
            Some(Dropped::Copied),
        )
    }
}
