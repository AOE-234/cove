use super::*;

impl Prev {
    /// Shows window `over`'s cards, or its tab row's gap, under the
    /// pointer, the one under it `settle` of the way to chosen.
    pub(super) fn show_drop(&mut self, over: Over, settle: f32) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let target = over.target();
        let chosen = drop.chosen;
        match over {
            Over::Edge(_, edge) => {
                // Keep the centre cards visible, with no card selected.
                let at = edge.bounds().center();
                if self.pdf_shown_in(target).is_some() && self.cards_for(&drop).is_some() {
                    self.show_drop(Over::Pages(target, at), 0.)
                } else if self.windows[&target].kind == Kind::Viewer
                    && self.windows[&drop.source].kind == Kind::Viewer
                {
                    self.show_drop(Over::Join(target, at), 0.)
                } else {
                    self.clear_cards(target)
                }
            }
            Over::Rails(_) | Over::Vacant(_) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                self.clear_cards(target)
            }
            Over::Pages(_, local) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                let Some(cards) = self.cards_for(&drop) else {
                    return Task::none();
                };
                let Some(doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
                    return Task::none();
                };
                let rail = (self.settings.edge_split_delay.duration().is_some()
                    && self.tab(drop.doc).is_some_and(Tab::can_share_pane))
                .then(|| self.windows[&target].split_targets(false))
                .flatten()
                .map(|edges| edges[0].bounds());
                let Some(pdf) = self.pdf_mut(doc) else {
                    return Task::none();
                };
                let hover = pdf
                    .window_drag_with_rails(Some((local.x, local.y)), cards, chosen, settle, rail)
                    .map(move |message| Message::Pdf(doc, message));
                if cards.add
                    && let Some(gap) = pdf.sidebar_drop_gap()
                    && let Some(drag) = self.window_drop.as_mut()
                {
                    drag.over = Some(over);
                    drag.chosen = true;
                    drag.spot = Some((
                        Spot::Card(target, DropTarget::PagesGap(gap)),
                        Instant::now(),
                    ));
                }
                hover
            }
            Over::Join(..) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                let on_card = matches!(drop.spot, Some((Spot::Join(id), _)) if id == target);
                let now = Instant::now();
                // It fades in, or back in from where it was fading out.
                let fade = match self.join_card {
                    Some(card) if card.window == target && !fade_is_out(card.look.fade) => {
                        card.look.fade
                    }
                    Some(card) if card.window == target => {
                        Fade::new(now, card.look.fade.at(now), 1.0, Fade::IN)
                    }
                    _ => Fade::new(now, 0.0, 1.0, Fade::IN),
                };
                self.join_card = Some(JoinCard {
                    window: target,
                    tabs: drop.docs.len(),
                    look: CardLook {
                        lit: on_card && chosen,
                        fill: if on_card { settle } else { 0.0 },
                        fade,
                    },
                });
                Task::none()
            }
            Over::Row(_, local) => {
                let task = self.clear_cards(target);
                let name = self
                    .tab(drop.doc)
                    .map(|tab| tab.content.title())
                    .unwrap_or_default();
                // Every tab the window brings waits in the gap, in the order
                // they land, the first under the pointer.
                let group = if drop.docs.len() > 1 {
                    drop.docs
                        .iter()
                        .map(|&doc| {
                            let name = self
                                .tab(doc)
                                .map(|tab| tab.content.title())
                                .unwrap_or_default();
                            (doc, name)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(Some(tabs::Incoming {
                        doc: drop.doc,
                        name,
                        left: local.x - TAB_GRAB,
                        settled: chosen,
                        group,
                    }));
                }
                task
            }
        }
    }

    /// The cards (and any tab row gap) the drag brought up go, fading out.
    pub(super) fn disarm(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.as_mut() else {
            return Task::none();
        };
        let Some(target) = drop.armed.take() else {
            return Task::none();
        };
        drop.spot = None;
        drop.chosen = false;
        let clear = self.clear_cards(target);
        if let Some(window) = self.windows.get(&target) {
            window.strip.set_incoming(None);
        }
        self.join_card_leaves(target);
        let fade = self.fade_dragged();
        Task::batch([clear, fade])
    }

    fn clear_cards(&mut self, target: window::Id) -> Task<Message> {
        self.join_card_leaves(target);
        let Some(doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
            return Task::none();
        };
        let Some(pdf) = self.pdf_mut(doc) else {
            return Task::none();
        };
        pdf.window_drag_over(None, WindowCards::BOTH, false, 0.0)
            .map(move |message| Message::Pdf(doc, message))
    }

    /// The join card over window `target`, if up, fades out.
    fn join_card_leaves(&mut self, target: window::Id) {
        if let Some(card) = self.join_card.as_mut().filter(|card| card.window == target)
            && !fade_is_out(card.look.fade)
        {
            let now = Instant::now();
            card.look.fade = Fade::new(now, card.look.fade.at(now), 0.0, Fade::OUT);
            card.look.lit = false;
            card.look.fill = 0.;
        }
    }

    /// What is dragged shows as the drag says: a window over a
    /// tab bar turns into its tab there; over cards it is a faint ghost, so
    /// they show through it; anywhere else it shows fully. Each change
    /// fades smoothly.
    pub(super) fn fade_dragged(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        match drop.origin {
            Origin::Tab => {
                // Over its own window's page the card there fades it too
                //.
                prev::drag_preview_macos::set_faded(
                    drop.armed.is_some() || self.new_window_card.is_some(),
                );
                Task::none()
            }
            // A window whose tabs all joined another is gone.
            Origin::TopBar { .. } if !self.windows.contains_key(&drop.source) => Task::none(),
            Origin::TopBar { .. } => {
                let shown = match (drop.armed, drop.over) {
                    (Some(_), Some(Over::Row(..))) => INTO_TAB,
                    (Some(_), Some(_)) => prev::drag_preview_macos::FADED,
                    _ => 1.0,
                };
                if (shown - drop.shown).abs() < 0.001 {
                    return Task::none();
                }
                let into_tab = shown == INTO_TAB;
                let out_of_tab = drop.shown == INTO_TAB;
                if let Some(drop) = self.window_drop.as_mut() {
                    drop.shown = shown;
                    drop.shown_since = Instant::now();
                }
                // The first time anything comes up, a picture of the window
                // is taken, for it to fly into the tab bar later.
                let picture = if into_tab || out_of_tab {
                    self.fly_with_tab(&drop, into_tab)
                } else if !drop.pictured && shown < 1.0 {
                    self.take_picture(&drop)
                } else {
                    Task::none()
                };
                let fade =
                    self.fade_window_to(drop.source, shown, prev::drag_preview_macos::FADE_SECONDS);
                Task::batch([fade, picture])
            }
        }
    }

    /// A picture of the window moved by its top bar shrinks into the tab
    /// it becomes (`into`), or grows back out of it, as Safari's
    /// windows do. The first time, the picture is taken first.
    fn fly_with_tab(&mut self, drop: &WindowDrop, into: bool) -> Task<Message> {
        if !drop.pictured {
            return self.take_picture(drop);
        }
        self.fly_picture(drop, into)
    }

    /// Takes a picture of the window moved by its top bar, once a drag.
    pub(super) fn take_picture(&mut self, drop: &WindowDrop) -> Task<Message> {
        if let Some(drop) = self.window_drop.as_mut() {
            drop.pictured = true;
        }
        let (source, serial) = (drop.source, drop.serial);
        window::screenshot(source).map(move |shot| Message::WindowDropShot(source, serial, shot))
    }

    /// The picture of the dragged window flies between the window and the
    /// tab it becomes, if it is ready.
    fn fly_picture(&mut self, drop: &WindowDrop, into: bool) -> Task<Message> {
        let (Some(window_rect), Some(tab_rect)) = (self.dragged_rect(drop), self.tab_rect(drop))
        else {
            return Task::none();
        };
        let (from, to) = if into {
            (window_rect, tab_rect)
        } else {
            (tab_rect, window_rect)
        };
        let alpha = if into {
            (Self::fading_from(drop), 0.0)
        } else {
            (0.9, 0.0)
        };
        self.fly(drop.source, from, to, alpha)
    }

    /// Flies window `source`'s picture from `from` to `to`, its opacity
    /// going as `alpha` says, a step each frame, and lands it once there.
    pub(super) fn fly(
        &mut self,
        source: window::Id,
        from: Rectangle,
        to: Rectangle,
        alpha: (f64, f64),
    ) -> Task<Message> {
        let Some((pictured, picture)) = self.window_drop_picture.as_ref() else {
            return Task::none();
        };
        if *pictured != source {
            return Task::none();
        }
        {
            let flight = prev::drag_preview_macos::fly(
                &picture.rgba,
                (picture.width, picture.height),
                (
                    f64::from(from.x),
                    f64::from(from.y),
                    f64::from(from.width),
                    f64::from(from.height),
                ),
                alpha.0,
            );
            let Some(flight) = flight else {
                return Task::none();
            };
            self.start_motion(window_motion::Motion {
                mover: window_motion::Mover::Flight(flight),
                alpha,
                rect: Some((from, to)),
                start: Instant::now(),
                seconds: prev::drag_preview_macos::FLIGHT_SECONDS,
                instant: self.motion_off(),
            })
        }
    }

    /// The screenshot of the window moved by its top bar, for its picture.
    pub(in super::super) fn window_drop_shot(
        &mut self,
        source: window::Id,
        serial: u64,
        shot: window::Screenshot,
    ) -> Task<Message> {
        prev_frame_timing::scope_redraw([]);
        let Some(size) = self.windows.get(&source).map(|window| window.size) else {
            return Task::none();
        };
        let scale = (520.0 / size.width.max(1.0)).min(1.0);
        let frame = drag_preview::PreviewFrame {
            size: Size::new(size.width * scale, size.height * scale),
            scale,
            anchor: iced::Vector::ZERO,
            cut: None,
        };
        let edge = [128, 128, 128, 96];
        Task::perform(
            prev::bg::spawn(move || {
                drag_preview::thumbnail(
                    &shot.rgba,
                    shot.size.width,
                    shot.size.height,
                    shot.scale_factor,
                    frame,
                    edge,
                )
            }),
            move |picture| Message::WindowDropPicture(source, serial, picture.ok().flatten()),
        )
    }

    /// The picture of the window moved by its top bar is ready: if it is
    /// over a tab bar still, it flies into its tab now.
    pub fn window_drop_picture(
        &mut self,
        source: window::Id,
        serial: u64,
        picture: Option<drag_preview::Thumbnail>,
    ) -> Task<Message> {
        prev_frame_timing::scope_redraw([]);
        // Only for the drag that asked for it: one arriving after its drag
        // ended is dropped, so the next drag never flies an old picture
        //.
        let Some(drop) = self
            .window_drop
            .clone()
            .filter(|drop| drop.source == source && drop.serial == serial)
        else {
            return Task::none();
        };
        let Some(picture) = picture else {
            return Task::none();
        };
        self.window_drop_picture = Some((source, picture));
        if drop.shown == INTO_TAB {
            return self.fly_picture(&drop, true);
        }
        Task::none()
    }

    /// How strongly the window shows now, as it fades into its tab: the
    /// picture flying into the tab starts there, so nothing pops.
    fn fading_from(drop: &WindowDrop) -> f64 {
        let faded =
            drop.shown_since.elapsed().as_secs_f64() / prev::drag_preview_macos::FADE_SECONDS;
        (1.0 - faded).clamp(0.35, 1.0)
    }

    /// Where the window being dragged is on the screen.
    pub(super) fn dragged_rect(&self, drop: &WindowDrop) -> Option<Rectangle> {
        let window = self.windows.get(&drop.source)?;
        let corner = match drop.origin {
            Origin::TopBar { .. } => window.position?,
            Origin::Tab => return None,
        };
        Some(Rectangle::new(corner, window.size))
    }

    /// Where the tab the dragged window becomes is drawn on the screen, in
    /// the tab bar it is over.
    fn tab_rect(&self, drop: &WindowDrop) -> Option<Rectangle> {
        let Some(Over::Row(target, local)) = drop.over else {
            return None;
        };
        let window = self.windows.get(&target)?;
        let corner = window.position?;
        let row = window.strip.bounds.get()?;
        let pill = window
            .strip
            .drawn(drop.doc)
            .map(|pill| pill + iced::Vector::new(row.x, row.y))
            .unwrap_or_else(|| {
                Rectangle::new(
                    Point::new(local.x - TAB_GRAB, row.y + 4.0),
                    Size::new(160.0, 28.0),
                )
            });
        Some(pill + iced::Vector::new(corner.x, corner.y))
    }

    /// Where window `target`'s new tabs end up: the end of its tab bar, on
    /// the screen.
    pub(super) fn row_end(&self, target: window::Id) -> Option<Rectangle> {
        let window = self.windows.get(&target)?;
        let corner = window.position?;
        let row = window.strip.bounds.get().unwrap_or_else(|| {
            Rectangle::new(Point::new(0.0, 54.0), Size::new(window.size.width, 32.0))
        });
        let width = 160.0_f32.min(row.width / 2.0);
        Some(Rectangle::new(
            Point::new(
                corner.x + row.x + row.width - width - 40.0,
                corner.y + row.y + 4.0,
            ),
            Size::new(width, 28.0),
        ))
    }
}
