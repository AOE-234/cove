//! Wish #268: every movement is short, is done at once with Animations off,
//! and never stands between a click, a key, a save or a page command and
//! the page it is for. Wish #269: the folder line of a Start card.

use super::*;
use pdf_window::{Bar, PageAction, Sidebar};
use std::time::Duration;

/// A frame of a 120 Hz display.
pub(super) const FRAME: Duration = Duration::from_nanos(8_333_333);
/// No movement may take longer.
pub(super) const LONGEST: usize = 30;

/// Shows frames by its own clock.
pub(super) struct Stage {
    pub(super) app: App,
    clock: Instant,
}

impl Stage {
    pub(super) fn new(mut app: App, animations: bool) -> Self {
        app.prev.settings.animations = animations;
        app.prev.system_animations = true;
        app.prev.apply_motion();
        app.pointer = mouse::Cursor::Unavailable;
        let mut stage = Self {
            app,
            // A fully visible drop card uses Fade::shown(), whose deadline
            // is the wall clock at each view rebuild. If that overtakes the
            // simulated clock, even this zero-duration fade requests another
            // frame forever. Start beyond the fixture's 120 s hang limit.
            // The frame step and maximum movement duration stay unchanged.
            clock: Instant::now() + Duration::from_secs(120),
        };
        stage.rest();
        stage
    }

    /// Takes what finished in the background, then one frame with `events`.
    /// Returns what the window said and whether it asks for another frame.
    pub(super) fn frame(&mut self, events: Vec<Event>) -> (Vec<Message>, bool) {
        self.clock += FRAME;
        let mut said = Vec::new();
        let mut events = events;
        let mut again = false;
        for _ in 0..4 {
            events.push(Event::Window(window::Event::RedrawRequested(self.clock)));
            let messages = self.app.pass(&events);
            events.clear();
            again = self.wants_frame();
            if messages.is_empty() {
                break;
            }
            said.extend(messages.clone());
            self.app.deliver(messages);
        }
        (said, again)
    }

    /// Draws, as a frame does once it is laid out, and tells whether the
    /// window asks for another one.
    fn wants_frame(&mut self) -> bool {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
        self.draw(&theme).0
    }

    /// Whether another frame was requested and whether this one relaid out the view.
    fn draw(&mut self, theme: &Theme) -> (bool, bool) {
        let app = &mut self.app;
        let mut view = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        let (state, _) = view.update(
            &[Event::Window(window::Event::RedrawRequested(self.clock))],
            app.pointer,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        view.draw(
            &mut app.renderer,
            theme,
            &iced::advanced::renderer::Style {
                text_color: theme.palette().text,
            },
            app.pointer,
        );
        app.cache = Some(view.into_cache());
        let again = matches!(
            state,
            iced_runtime::user_interface::State::Updated {
                redraw_request: window::RedrawRequest::NextFrame,
                ..
            }
        );
        (again, state.has_layout_changed())
    }

    pub(super) fn rest(&mut self) {
        for _ in 0..120 {
            if !self.frame(vec![]).1 {
                return;
            }
        }
        panic!("the window never came to rest");
    }

    /// How many frames a movement takes after the one that starts it.
    pub(super) fn frames_to_rest(&mut self) -> usize {
        let mut frames = 0;
        while self.frame(vec![]).1 {
            frames += 1;
            assert!(frames < 200, "the window never came to rest");
        }
        frames
    }

    pub(super) fn picture(&mut self) -> Vec<u8> {
        self.wants_frame();
        let app = &mut self.app;
        let size = Size::new(app.size.width as u32, app.size.height as u32);
        app.renderer.screenshot(size, 1., Color::WHITE)
    }

    /// The same in `theme`.
    pub(super) fn picture_in(&mut self, theme: &Theme) -> Vec<u8> {
        self.app.prev.theme = theme.clone();
        self.draw(theme);
        let app = &mut self.app;
        let size = Size::new(app.size.width as u32, app.size.height as u32);
        app.renderer.screenshot(size, 1., Color::WHITE)
    }

    fn pdf(&mut self, message: P) {
        let doc = self.app.doc();
        self.app.deliver(vec![Message::Pdf(doc, message)]);
    }

    fn press(&mut self, at: iced::Point) -> Vec<String> {
        self.app.pointer = mouse::Cursor::Available(at);
        let (said, _) = self.frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ]);
        let mut said: Vec<_> = said.iter().map(|message| format!("{message:?}")).collect();
        let (more, _) = self.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        said.extend(more.iter().map(|message| format!("{message:?}")));
        said
    }
}

type Act = (&'static str, fn(&mut Stage));

const PDF_ACTS: [Act; 14] = [
    ("sidebar opens", |s| {
        s.pdf(P::ShowSidebar(Some(Sidebar::Contents)))
    }),
    ("sidebar closes", |s| s.pdf(P::ShowSidebar(None))),
    ("inspector opens", |s| s.pdf(P::ToggleInspector)),
    ("inspector closes", |s| s.pdf(P::ToggleInspector)),
    ("markup row opens", |s| s.pdf(P::ToggleMarkupBar)),
    ("markup row closes", |s| s.pdf(P::ToggleMarkupBar)),
    ("menu opens", |s| s.pdf(P::Overflow(Some(Bar::Main)))),
    ("menu closes", |s| s.pdf(P::Overflow(None))),
    ("next page", |s| {
        s.pdf(P::Viewer(PdfMessage::GoTo {
            page: 1,
            point: None,
        }));
    }),
    ("far page", |s| {
        s.pdf(P::Viewer(PdfMessage::GoTo {
            page: 9,
            point: None,
        }));
    }),
    ("zoom in", |s| {
        s.pdf(P::Viewer(PdfMessage::Zoom(prev::pdf::viewer::Zoom::In)));
    }),
    ("rotate", rotate),
    ("export opens", |s| s.pdf(P::PageAction(PageAction::Export))),
    ("export closes", |s| {
        let task = s.app.prev.shortcut(s.app.doc(), Action::Escape);
        s.app.absorb(task);
    }),
];

fn act_and_count(stage: &mut Stage, acts: &[Act], moves: bool) {
    for (name, act) in acts {
        act(stage);
        let (_, again) = stage.frame(vec![]);
        assert_eq!(again, moves, "{name}: whether it moves");
        let frames = stage.frames_to_rest();
        if moves {
            assert!(
                (4..=LONGEST).contains(&frames),
                "{name} took {frames} frames"
            );
        } else {
            assert_eq!(frames, 0, "{name} must be done in one frame");
        }
    }
}

/// Turns the page in view, waiting for the file's worker without showing
/// any frames: the movement starts once the page comes back turned.
fn rotate(stage: &mut Stage) {
    let before = stage.app.page_sizes();
    stage.pdf(P::PageAction(PageAction::RotateRight));
    let start = Instant::now();
    while stage.app.page_sizes() == before {
        assert!(start.elapsed() < Duration::from_secs(30), "never turned");
        let held = stage.app.held.as_mut().unwrap();
        held.pool.run_until_stalled();
        while let Ok(action) = held.receiver.try_recv() {
            match action {
                iced_runtime::Action::Widget(op) => stage.app.pending.push(op),
                iced_runtime::Action::Output(message) => stage.app.ready.push(message),
                _ => {}
            }
        }
        let batch = std::mem::take(&mut stage.app.ready);
        stage.app.deliver(batch);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn pdf_movements_are_short_and_done_at_once_with_animations_off() {
    load_ui_fonts();
    for animations in [true, false] {
        let mut stage = Stage::new(fixture(1100.), animations);
        act_and_count(&mut stage, &PDF_ACTS, animations);
    }
}

#[test]
fn other_formats_movements_are_short_and_done_at_once_with_animations_off() {
    let markdown: [Act; 4] = [
        ("outline opens", |s| {
            let doc = s.app.doc();
            s.app.deliver(vec![Message::Markdown(doc, M::Outline)]);
        }),
        ("outline closes", |s| {
            let doc = s.app.doc();
            s.app.deliver(vec![Message::Markdown(doc, M::Outline)]);
        }),
        ("menu opens", |s| {
            let doc = s.app.doc();
            s.app.deliver(vec![Message::Markdown(doc, M::More(true))]);
        }),
        ("menu closes", |s| {
            let doc = s.app.doc();
            s.app.deliver(vec![Message::Markdown(doc, M::More(false))]);
        }),
    ];
    fn image(s: &mut Stage, message: I) {
        let doc = s.app.doc();
        s.app.deliver(vec![Message::Image(doc, message)]);
    }
    let photo: [Act; 4] = [
        ("menu opens", |s| image(s, I::ToggleOverflow)),
        ("menu closes", |s| image(s, I::ToggleOverflow)),
        ("inspector opens", |s| {
            image(s, I::TogglePanel(image_window::Panel::Inspector));
        }),
        ("inspector closes", |s| {
            image(s, I::TogglePanel(image_window::Panel::Inspector));
        }),
    ];
    let start: [Act; 3] = [
        ("settings open", |s| {
            s.app.prev.windows.get_mut(&s.app.id).unwrap().settings_open = true;
        }),
        ("settings close", |s| {
            s.app.prev.windows.get_mut(&s.app.id).unwrap().settings_open = false;
        }),
        ("grid to list", |s| {
            let id = s.app.id;
            s.app.deliver(vec![Message::StartView(
                id,
                prev_store::settings::StartView::List,
            )]);
        }),
    ];
    for animations in [true, false] {
        for (app, acts) in [
            (markdown_app(1040.), &markdown[..]),
            (photo_app(1040.), &photo[..]),
            (svg_app(1040.), &photo[..]),
            (start_app(960., true), &start[..]),
        ] {
            act_and_count(&mut Stage::new(app, animations), acts, animations);
        }
    }
}

/// A panel that closes is seen going: it slides back under its edge, as it
/// came, and leaves nothing behind.
#[test]
fn a_closing_panel_slides_out_of_sight() {
    load_ui_fonts();
    // Ink where the part was; the sample's page is blank there.
    let ink = |stage: &mut Stage, part: Rectangle| {
        let picture = stage.picture();
        (part.y as usize..(part.y + part.height) as usize)
            .flat_map(|y| (part.x as usize..(part.x + part.width) as usize).map(move |x| (x, y)))
            .filter(|(x, y)| picture[4 * (y * 1100 + x)] < 190)
            .count()
    };
    for (opens, closes, part) in [
        (
            0,
            1,
            Rectangle::new(iced::Point::new(0., 60.), Size::new(150., 600.)),
        ),
        (
            2,
            3,
            Rectangle::new(iced::Point::new(900., 60.), Size::new(180., 600.)),
        ),
        (
            4,
            5,
            Rectangle::new(iced::Point::new(200., 56.), Size::new(700., 28.)),
        ),
    ] {
        let name = PDF_ACTS[closes].0;
        let mut stage = Stage::new(fixture(1100.), true);
        let bare = ink(&mut stage, part);
        PDF_ACTS[opens].1(&mut stage);
        stage.rest();
        let full = ink(&mut stage, part);
        assert!(full > bare + 20, "{name}: {full} over {bare}");
        PDF_ACTS[closes].1(&mut stage);
        stage.frame(vec![]);
        stage.frame(vec![]);
        let going = ink(&mut stage, part);
        assert!(
            going > bare + 5,
            "{name}: it is still seen: {going} of {full}"
        );
        stage.rest();
        assert_eq!(ink(&mut stage, part), bare, "{name}: nothing stays");
    }
}

/// Where the viewer is, as everything that acts on a page reads it.
fn place(stage: &Stage) -> String {
    let viewer = stage.app.pdf().viewer().unwrap();
    format!(
        "page {} view {:?} areas {:?}",
        viewer.current, viewer.view, viewer.layout.pages
    )
}

/// The same clicks and commands, given in the middle of a movement and with
/// Animations off, say the same things and end in the same place.
#[test]
fn a_click_in_the_middle_of_a_movement_reaches_the_page_it_is_for() {
    load_ui_fonts();
    let at = iced::Point::new(420., 380.);
    // A menu or a dialog that opens takes the click itself.
    let covers = ["menu opens", "export opens"];
    for (name, act) in PDF_ACTS.iter().filter(|(name, _)| !covers.contains(name)) {
        let [moving, still] = [true, false].map(|animations| {
            let mut stage = Stage::new(fixture(1100.), animations);
            // What closes is open first.
            if name.ends_with("closes") {
                let opens = name.replace("closes", "opens");
                PDF_ACTS.iter().find(|(name, _)| *name == opens).unwrap().1(&mut stage);
                stage.rest();
            }
            act(&mut stage);
            stage.frame(vec![]);
            let (_, again) = stage.frame(vec![]);
            assert_eq!(again, animations, "{name}: still under way");
            let said = stage.press(at);
            (said, place(&stage))
        });
        assert!(
            still.0.iter().any(|said| said.contains("Press")),
            "{name}: the click reached the page: {:?}",
            still.0
        );
        assert_eq!(moving, still, "{name}");
    }
}

/// A page command given while the pages are still on their way acts on the
/// page jumped to, and a save in the middle of a turn holds the whole turn.
#[test]
fn page_commands_and_saves_in_the_middle_of_a_movement_are_complete() {
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    stage.pdf(P::Viewer(PdfMessage::GoTo {
        page: 5,
        point: None,
    }));
    stage.frame(vec![]);
    assert!(stage.frame(vec![]).1, "the jump is under way");
    rotate(&mut stage);
    stage.frame(vec![]);
    assert!(stage.frame(vec![]).1, "the turn is under way");
    let mut expected = vec![(612, 792); 12];
    expected[5] = (792, 612);
    assert_eq!(
        stage.app.saved_and_reopened().page_sizes(),
        expected,
        "saved in the turn"
    );

    // The copy opened for that has its own settings, with Animations off.
    stage.app.prev.apply_motion();
    // Turned again before the first turn has come to rest.
    rotate(&mut stage);
    assert!(stage.frame(vec![]).1, "the second turn is under way");
    expected[5] = (612, 792);
    assert_eq!(stage.app.saved_and_reopened().page_sizes(), expected);
    assert_eq!(stage.app.pdf().viewer().unwrap().current, 5);
}

/// The first name waits for the pointer to rest; the next one along the
/// toolbar comes at once.
#[test]
fn names_along_the_toolbar_come_at_once_after_the_first() {
    load_ui_fonts();
    for animations in [true, false] {
        // Each on a thread, and so with a pointer, of its own.
        std::thread::spawn(move || names_along_the_toolbar(animations))
            .join()
            .unwrap();
    }
}

fn names_along_the_toolbar(animations: bool) {
    let mut stage = Stage::new(fixture(1100.), animations);
    // The wait is measured from when the pointer moved, on the real clock.
    stage.clock = Instant::now();
    let first = iced::Point::new(1100. - 137., 27.);
    let next = first - iced::Vector::new(40., 0.);
    let hover = |stage: &mut Stage, at: iced::Point| {
        stage.app.pointer = mouse::Cursor::Available(at);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: at,
        })]);
    };
    // Below the bar, where only a name shows.
    let below = |stage: &mut Stage| {
        let picture = stage.picture();
        picture[4 * 1100 * 55..4 * 1100 * 90].to_vec()
    };
    let bare = below(&mut stage);
    hover(&mut stage, first);
    for _ in 0..12 {
        stage.frame(vec![]);
    }
    assert!(below(&mut stage) == bare, "the first name waits");
    let shown = (0..600).find_map(|_| {
        stage.frame(vec![]);
        Some(below(&mut stage)).filter(|picture| *picture != bare)
    });
    let shown = shown.expect("the first name shows");
    hover(&mut stage, next);
    stage.frame(vec![]);
    let along = below(&mut stage);
    assert!(
        along != bare && along != shown,
        "the next name shows at once"
    );
}

/// Wish #269: with a name of two lines, the date and folder line keeps all
/// of its height, so the tails of its letters show.
#[test]
fn a_two_line_name_leaves_the_folder_line_whole() {
    for width in [700., 960., 1280.] {
        let mut app = start_app(width, true);
        let name = "Latin Vocabulary Weeks 01-08 with every exception and reading.md";
        let sample = app._dir.path().join(name);
        std::fs::write(&sample, SAMPLE_MD).unwrap();
        app.prev.recent_files[0].path = sample;
        let tree = inspect_geometry(&mut app);
        let (_, title, _) = tree
            .text_ancestors
            .iter()
            .find(|(text, ..)| text.starts_with("Latin Vocabulary"))
            .expect("the card's name");
        assert!(
            title.height > 30.,
            "{width}: the name takes two lines: {title:?}"
        );
        let (text, line, around) = tree
            .text_ancestors
            .iter()
            .filter(|(_, bounds, _)| {
                bounds.y >= title.y + title.height - 1. && (bounds.x - title.x).abs() < 4.
            })
            .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .expect("the folder line");
        // The last is the line itself; the one before holds and clips it.
        let room = around.iter().rev().nth(1).expect("the line's box");
        // A line of this size is 15.6 high when nothing squeezes it.
        assert!(
            line.height > 15.5,
            "{width}: {text:?} is squeezed to {line:?}"
        );
        assert!(
            room.y <= line.y + 0.1 && room.y + room.height >= line.y + line.height - 0.1,
            "{width}: {text:?} at {line:?} is cut to {room:?}"
        );
        // Nothing of the card is cut by what holds it either.
        for outer in &around[..around.len() - 1] {
            assert!(
                outer.y + outer.height >= room.y + room.height - 0.1,
                "{width}: {room:?} reaches out of {outer:?}"
            );
        }
    }
}

/// Wish #280: the outgoing flyout and its replacement share an overlay
/// group. Keep the pointer there through the last frame of each fade across
/// every document format so both the fast UI gate and full suite catch any
/// stale overlay layout.
#[test]
fn ui_invariant_moving_down_more_keeps_the_next_submenu_and_delayed_help_live() {
    load_ui_fonts();
    // Straight down the menu, in the first row's column. A move from one
    // label's centre to the next, which differ in width, also heads left
    // toward the open submenu, which keeps it a moment (wish #285, `Aim`).
    let sweep = |stage: &mut Stage, rows: &[(&str, &str)]| {
        let column = label_bounds(&mut stage.app, rows[0].0)
            .expect(rows[0].0)
            .center_x();
        for &(row, choice) in rows {
            let position = iced::Point::new(
                column,
                label_bounds(&mut stage.app, row).expect(row).center_y(),
            );
            stage.app.pointer = mouse::Cursor::Available(position);
            stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
            assert!(stage.frames_to_rest() <= LONGEST, "{row}");
            assert!(label_bounds(&mut stage.app, choice).is_some(), "{choice}");
        }
    };

    // PDF: full cascade + delayed hover help + Page Tools.
    let mut stage = Stage::new(fixture(1100.), true);
    stage.pdf(P::Overflow(Some(Bar::Main)));
    stage.rest();
    sweep(
        &mut stage,
        &[
            ("Page Layout", "Two Pages"),
            ("Paper", "Night"),
            ("Split View", "Top & Bottom"),
            ("Reading Locks", "Lock Zoom"),
        ],
    );

    // Hover deadlines start on the real clock. The first move closes
    // the flyout and the next one starts the newly available row help.
    stage.clock = Instant::now();
    for _ in 0..2 {
        let position = label_bounds(&mut stage.app, "Laser Pointer")
            .expect("Laser Pointer")
            .center();
        stage.app.pointer = mouse::Cursor::Available(position);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
    let help = "Point things out without leaving marks on the document.";
    assert!(label_bounds(&mut stage.app, help).is_none());
    for _ in 0..90 {
        stage.frame(vec![]);
    }
    assert!(label_bounds(&mut stage.app, help).is_some());
    let position = label_bounds(&mut stage.app, "Page Tools")
        .expect("Page Tools")
        .center();
    stage.app.pointer = mouse::Cursor::Available(position);
    stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    stage.rest();
    assert!(label_bounds(&mut stage.app, help).is_none());
    assert!(label_bounds(&mut stage.app, "Rotate Left").is_some());

    // Markdown, Photo, and SVG: every reader's animated `...` submenu cascade.
    let mut md = Stage::new(markdown_app(1100.), true);
    let doc = md.app.doc();
    md.app.deliver(vec![Message::Markdown(doc, M::More(true))]);
    md.rest();
    sweep(
        &mut md,
        &[
            ("Page Layout", "Scroll Speed"),
            ("Paper", "Night"),
            ("Split View", "Top & Bottom"),
            ("Reading Locks", "Lock Zoom"),
        ],
    );

    let mut photo = Stage::new(photo_app(1100.), true);
    let doc = photo.app.doc();
    photo.app.deliver(vec![Message::Image(doc, I::ToggleOverflow)]);
    photo.rest();
    sweep(
        &mut photo,
        &[
            ("Image Display", "Actual Size"),
            ("Canvas Backdrop", "Checkerboard"),
            ("Split View", "Top & Bottom"),
            ("Reading Locks", "Lock Zoom"),
            ("Image Tools", "Crop"),
        ],
    );

    let mut svg = Stage::new(svg_app(1100.), true);
    let doc = svg.app.doc();
    svg.app.deliver(vec![Message::Image(doc, I::ToggleOverflow)]);
    svg.rest();
    sweep(
        &mut svg,
        &[
            ("Image Display", "Actual Size"),
            ("Canvas Backdrop", "Checkerboard"),
            ("Split View", "Top & Bottom"),
            ("Reading Locks", "Lock Zoom"),
        ],
    );
}

#[test]
fn ui_invariant_closing_the_sidebar_keeps_more_laid_out() {
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    stage.pdf(P::ShowSidebar(Some(Sidebar::Contents)));
    stage.rest();
    stage.pdf(P::Overflow(Some(Bar::Main)));
    stage.rest();
    let row = label_bounds(&mut stage.app, "Paper").unwrap();
    stage.pdf(P::ShowSidebar(None));
    // Update and draw the same view. A second build between the two
    // would hide a stale overlay layout on the final frame.
    let theme = stage.app.prev.theme.clone();
    let mut relayouts = Vec::new();
    let end = (1..=LONGEST).find(|frame| {
        stage.clock += FRAME;
        let (again, changed) = stage.draw(&theme);
        if changed {
            relayouts.push(*frame);
        }
        !again
    });
    assert!(end.is_some_and(|frames| frames >= 4));
    assert_eq!(relayouts.len(), 1, "sidebar relayouts at {relayouts:?}");
    assert_eq!(label_bounds(&mut stage.app, "Paper"), Some(row));
}
