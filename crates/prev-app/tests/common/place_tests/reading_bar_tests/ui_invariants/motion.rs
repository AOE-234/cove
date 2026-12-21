//! 120 Hz animations, instant no-motion fallback, mid-movement click/save/page-command
//! integrity, Start two-line folder card, animated More flyouts, and Laser More stability.

use super::*;
use pdf_window::{Bar, PageAction, Sidebar};
use std::time::Duration;

pub(super) const FRAME: Duration = Duration::from_nanos(8_333_333);
pub(super) const LONGEST: usize = 30;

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
            clock: Instant::now() + Duration::from_secs(120),
        };
        stage.rest();
        stage
    }

    pub(super) fn frame(&mut self, mut events: Vec<Event>) -> (Vec<Message>, bool) {
        self.clock += FRAME;
        let (mut said, mut again) = (Vec::new(), false);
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

    pub(super) fn clock(&self) -> Instant {
        self.clock
    }

    fn wants_frame(&mut self) -> bool {
        self.draw(&cove_theme(false)).0
    }

    fn draw(&mut self, theme: &Theme) -> (bool, bool) {
        let state = self
            .app
            .probe(|p| p.redraw(self.clock, theme, theme.palette().text));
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
        panic!("window never came to rest");
    }

    pub(super) fn frames_to_rest(&mut self) -> usize {
        let mut frames = 0;
        while self.frame(vec![]).1 {
            frames += 1;
            assert!(frames < 200, "window never came to rest");
        }
        frames
    }

    pub(super) fn picture(&mut self) -> Vec<u8> {
        self.wants_frame();
        self.app.renderer.screenshot(
            Size::new(self.app.size.width as u32, self.app.size.height as u32),
            1.,
            Color::WHITE,
        )
    }

    fn pdf(&mut self, message: P) {
        let d = self.app.doc();
        self.app.deliver(vec![Message::Pdf(d, message)]);
    }

    fn press(&mut self, at: iced::Point) -> Vec<String> {
        self.app.pointer = mouse::Cursor::Available(at);
        let (said, _) = self.frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ]);
        let (more, _) = self.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        said.iter().chain(&more).map(|m| format!("{m:?}")).collect()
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
        }))
    }),
    ("far page", |s| {
        s.pdf(P::Viewer(PdfMessage::GoTo {
            page: 9,
            point: None,
        }))
    }),
    ("zoom in", |s| {
        s.pdf(P::Viewer(PdfMessage::Zoom(prev::pdf::viewer::Zoom::In)))
    }),
    ("rotate", rotate),
    ("export opens", |s| s.pdf(P::PageAction(PageAction::Export))),
    ("export closes", |s| {
        let t = s.app.prev.shortcut(s.app.doc(), Action::Escape);
        s.app.absorb(t);
    }),
];

fn act_and_count(stage: &mut Stage, acts: &[Act], moves: bool) {
    for (name, act) in acts {
        act(stage);
        let (_, again) = stage.frame(vec![]);
        assert_eq!(again, moves, "{name}");
        let frames = stage.frames_to_rest();
        if moves {
            assert!((4..=LONGEST).contains(&frames), "{name}: {frames}");
        } else {
            assert_eq!(frames, 0, "{name}");
        }
    }
}

pub(super) fn rotate(stage: &mut Stage) {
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
                iced_runtime::Action::Output(msg) => stage.app.ready.push(msg),
                _ => {}
            }
        }
        let batch = std::mem::take(&mut stage.app.ready);
        stage.app.deliver(batch);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn laser_active(app: &mut App) -> bool {
    let d = app.doc();
    if let Some(p) = app.prev.pdf_mut(d) {
        p.laser_active()
    } else if let Some(m) = app.prev.markdown_mut(d) {
        m.laser_active()
    } else {
        app.prev.images_mut(d).unwrap().laser_active()
    }
}

#[test]
fn pdf_and_other_formats_movements_are_short_and_instant_with_animations_off() {
    load_ui_fonts();
    let md_acts: [Act; 4] = [
        ("outline opens", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Markdown(d, M::Outline)]);
        }),
        ("outline closes", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Markdown(d, M::Outline)]);
        }),
        ("menu opens", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Markdown(d, M::More(true))]);
        }),
        ("menu closes", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Markdown(d, M::More(false))]);
        }),
    ];
    let photo_acts: [Act; 4] = [
        ("menu opens", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Image(d, I::ToggleOverflow)]);
        }),
        ("menu closes", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Image(d, I::ToggleOverflow)]);
        }),
        ("inspector opens", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Image(
                d,
                I::TogglePanel(image_window::Panel::Inspector),
            )]);
        }),
        ("inspector closes", |s| {
            let d = s.app.doc();
            s.app.deliver(vec![Message::Image(
                d,
                I::TogglePanel(image_window::Panel::Inspector),
            )]);
        }),
    ];
    let start_acts: [Act; 3] = [
        ("settings open", |s| {
            s.app.prev.windows.get_mut(&s.app.id).unwrap().settings_open = true
        }),
        ("settings close", |s| {
            s.app.prev.windows.get_mut(&s.app.id).unwrap().settings_open = false
        }),
        ("grid to list", |s| {
            s.app.deliver(vec![Message::StartView(
                s.app.id,
                prev_store::settings::StartView::List,
            )])
        }),
    ];
    for animations in [true, false] {
        for (app, acts) in [
            (fixture(1100.), &PDF_ACTS[..]),
            (markdown_app(1040.), &md_acts[..]),
            (photo_app(1040.), &photo_acts[..]),
            (svg_app(1040.), &photo_acts[..]),
            (start_app(960., true), &start_acts[..]),
        ] {
            act_and_count(&mut Stage::new(app, animations), acts, animations);
        }
    }
}

#[test]
fn closing_panels_slide_out_and_clicks_mid_movement_reach_the_page() {
    load_ui_fonts();
    let ink = |stage: &mut Stage, part: Rectangle| {
        let pic = stage.picture();
        (part.y as usize..(part.y + part.height) as usize)
            .flat_map(|y| (part.x as usize..(part.x + part.width) as usize).map(move |x| (x, y)))
            .filter(|(x, y)| pic[4 * (y * 1100 + x)] < 190)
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
        let mut stage = Stage::new(fixture(1100.), true);
        let bare = ink(&mut stage, part);
        PDF_ACTS[opens].1(&mut stage);
        stage.rest();
        assert!(ink(&mut stage, part) > bare + 20);
        PDF_ACTS[closes].1(&mut stage);
        stage.frame(vec![]);
        stage.frame(vec![]);
        assert!(ink(&mut stage, part) > bare + 5);
        stage.rest();
        assert_eq!(ink(&mut stage, part), bare);
    }

    let place = |s: &Stage| {
        let v = s.app.viewer();
        format!(
            "page {} view {:?} areas {:?}",
            v.current, v.view, v.layout.pages
        )
    };
    let at = iced::Point::new(420., 380.);
    for (name, act) in PDF_ACTS
        .iter()
        .filter(|(n, _)| !["menu opens", "export opens"].contains(n))
    {
        let [moving, still] = [true, false].map(|animations| {
            let mut stage = Stage::new(fixture(1100.), animations);
            if name.ends_with("closes") {
                let opens = name.replace("closes", "opens");
                PDF_ACTS.iter().find(|(n, _)| *n == opens).unwrap().1(&mut stage);
                stage.rest();
            }
            act(&mut stage);
            stage.frame(vec![]);
            assert_eq!(stage.frame(vec![]).1, animations, "{name}");
            (stage.press(at), place(&stage))
        });
        assert!(
            still.0.iter().any(|s| s.contains("Press")) && moving == still,
            "{name}"
        );
    }
}

#[test]
fn page_commands_and_saves_in_the_middle_of_a_movement_are_complete() {
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    stage.pdf(P::Viewer(PdfMessage::GoTo {
        page: 5,
        point: None,
    }));
    stage.frame(vec![]);
    assert!(stage.frame(vec![]).1);
    rotate(&mut stage);
    stage.frame(vec![]);
    assert!(stage.frame(vec![]).1);
    let mut expected = vec![(612, 792); 12];
    expected[5] = (792, 612);
    assert_eq!(stage.app.saved_and_reopened().page_sizes(), expected);
    stage.app.prev.apply_motion();
    rotate(&mut stage);
    assert!(stage.frame(vec![]).1);
    expected[5] = (612, 792);
    assert_eq!(stage.app.saved_and_reopened().page_sizes(), expected);
    assert_eq!(stage.app.viewer().current, 5);
}

#[test]
fn toolbar_hover_chaining_start_folder_line_and_animated_more_sweeps() {
    load_ui_fonts();

    // 1. Toolbar tooltip chaining in both motion modes.
    for animations in [true, false] {
        std::thread::spawn(move || {
            let mut stage = Stage::new(fixture(1100.), animations);
            stage.clock = Instant::now();
            let first = iced::Point::new(1100. - 137., 27.);
            let hover = |s: &mut Stage, at: iced::Point| {
                s.app.pointer = mouse::Cursor::Available(at);
                s.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
                    position: at,
                })]);
            };
            let below = |s: &mut Stage| s.picture()[4 * 1100 * 55..4 * 1100 * 90].to_vec();
            let bare = below(&mut stage);
            hover(&mut stage, first);
            for _ in 0..12 {
                stage.frame(vec![]);
            }
            assert_eq!(below(&mut stage), bare);
            let shown = (0..600)
                .find_map(|_| {
                    stage.frame(vec![]);
                    Some(below(&mut stage)).filter(|p| *p != bare)
                })
                .unwrap();
            hover(&mut stage, first - iced::Vector::new(40., 0.));
            stage.frame(vec![]);
            let along = below(&mut stage);
            assert!(along != bare && along != shown);
        })
        .join()
        .unwrap();
    }

    // 2. Two-line Start card leaves folder line unclipped.
    for width in [700., 960., 1280.] {
        let mut app = start_app(width, true);
        let sample = app
            ._dir
            .path()
            .join("Latin Vocabulary Weeks 01-08 with every exception and reading.md");
        std::fs::write(&sample, SAMPLE_MD).unwrap();
        app.prev.recent_files[0].path = sample;
        let tree = inspect_geometry(&mut app);
        let (_, title, _) = tree
            .text_ancestors
            .iter()
            .find(|(t, ..)| t.starts_with("Latin Vocabulary"))
            .unwrap();
        assert!(title.height > 30.);
        let (_, line, around) = tree
            .text_ancestors
            .iter()
            .filter(|(_, b, _)| b.y >= title.y + title.height - 1. && (b.x - title.x).abs() < 4.)
            .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .unwrap();
        let room = around.iter().rev().nth(1).unwrap();
        assert!(
            line.height > 15.5
                && room.y <= line.y + 0.1
                && room.y + room.height >= line.y + line.height - 0.1
        );
        assert!(
            around[..around.len() - 1]
                .iter()
                .all(|o| o.y + o.height >= room.y + room.height - 0.1)
        );
    }

    // 3. Animated More sweeps across all readers + sidebar close relayout count.
    let sweep = |stage: &mut Stage, rows: &[(&str, &str)]| {
        let col = label_bounds(&mut stage.app, rows[0].0).unwrap().center_x();
        for &(row, choice) in rows {
            let pos = iced::Point::new(col, label_bounds(&mut stage.app, row).unwrap().center_y());
            stage.app.pointer = mouse::Cursor::Available(pos);
            stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
                position: pos,
            })]);
            assert!(
                stage.frames_to_rest() <= LONGEST && label_bounds(&mut stage.app, choice).is_some(),
                "{row}"
            );
        }
    };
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
    stage.clock = Instant::now();
    for _ in 0..2 {
        let pos = label_bounds(&mut stage.app, "Laser Pointer")
            .unwrap()
            .center();
        stage.app.pointer = mouse::Cursor::Available(pos);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: pos,
        })]);
    }
    let help = "Point things out without leaving marks on the document.";
    assert!(label_bounds(&mut stage.app, help).is_none());
    for _ in 0..90 {
        stage.frame(vec![]);
    }
    assert!(label_bounds(&mut stage.app, help).is_some());
    let pos = label_bounds(&mut stage.app, "Page Tools").unwrap().center();
    stage.app.pointer = mouse::Cursor::Available(pos);
    stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
        position: pos,
    })]);
    stage.rest();
    assert!(
        label_bounds(&mut stage.app, help).is_none()
            && label_bounds(&mut stage.app, "Rotate Left").is_some()
    );

    type ReaderSweep = (App, fn(&mut Stage), &'static [(&'static str, &'static str)]);
    let reader_sweeps: [ReaderSweep; 3] = [
        (
            markdown_app(1100.),
            |s| {
                let d = s.app.doc();
                s.app.deliver(vec![Message::Markdown(d, M::More(true))]);
            },
            &[
                ("Page Layout", "Scroll Speed"),
                ("Paper", "Night"),
                ("Split View", "Top & Bottom"),
                ("Reading Locks", "Lock Zoom"),
            ],
        ),
        (
            photo_app(1100.),
            |s| {
                let d = s.app.doc();
                s.app.deliver(vec![Message::Image(d, I::ToggleOverflow)]);
            },
            &[
                ("Image Display", "Actual Size"),
                ("Canvas Backdrop", "Checkerboard"),
                ("Split View", "Top & Bottom"),
                ("Reading Locks", "Lock Zoom"),
                ("Image Tools", "Crop"),
            ],
        ),
        (
            svg_app(1100.),
            |s| {
                let d = s.app.doc();
                s.app.deliver(vec![Message::Image(d, I::ToggleOverflow)]);
            },
            &[
                ("Image Display", "Actual Size"),
                ("Canvas Backdrop", "Checkerboard"),
                ("Split View", "Top & Bottom"),
                ("Reading Locks", "Lock Zoom"),
            ],
        ),
    ];
    for (app, open_fn, rows) in reader_sweeps {
        let mut s = Stage::new(app, true);
        open_fn(&mut s);
        s.rest();
        sweep(&mut s, rows);
    }

    let mut stage = Stage::new(fixture(1100.), true);
    stage.pdf(P::ShowSidebar(Some(Sidebar::Contents)));
    stage.rest();
    stage.pdf(P::Overflow(Some(Bar::Main)));
    stage.rest();
    let row = label_bounds(&mut stage.app, "Paper").unwrap();
    stage.pdf(P::ShowSidebar(None));
    let theme = stage.app.prev.theme.clone();
    let mut relayouts = 0;
    let end = (1..=LONGEST).find(|_| {
        stage.clock += FRAME;
        let (again, changed) = stage.draw(&theme);
        if changed {
            relayouts += 1;
        }
        !again
    });
    assert!(
        end.is_some_and(|f| f >= 4)
            && relayouts == 1
            && label_bounds(&mut stage.app, "Paper") == Some(row)
    );
}

#[test]
fn ui_invariant_laser_keeps_more_steady_and_scrolled() {
    ui::motion::set_reduced(false);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut adding_note = fixture(820.);
    adding_note.send_pdf(P::ReadingAddNoteButton);
    for (name, mut app, full) in [
        ("PDF", fixture(1100.), false),
        ("PDF switching from Add Note", adding_note, false),
        ("PDF narrow", fixture(420.), false),
        ("PDF near overflow", fixture(770.), false),
        ("PDF expanded window", fixture(1240.), false),
        ("PDF compact near overflow", fixture(740.), true),
        ("PDF expanded near overflow", fixture(1150.), true),
        ("PDF compact full screen", fixture(900.), true),
        ("PDF expanded full screen", fixture(1512.), true),
        ("Markdown", markdown_app(1100.), false),
        ("Markdown narrow", markdown_app(420.), false),
        ("Photo", photo_app(1100.), false),
        ("SVG", svg_app(1100.), false),
        ("Markdown full screen", markdown_app(1512.), true),
        ("Photo full screen", photo_app(1512.), true),
        ("SVG full screen", svg_app(1512.), true),
        ("Photo narrow", photo_app(450.), false),
        ("SVG narrow", svg_app(545.), false),
    ] {
        let width = app.size.width;
        app.frame(
            if full { 0. } else { TITLE_BAR },
            Size::new(width, 820.),
            full,
        );
        let mut stage = Stage::new(app, true);
        stage.press(iced::Point::new(width - 21., 27.));
        let (top, bottom, laser) = (
            label_bounds(&mut stage.app, "Start Screen").expect(name),
            label_bounds(&mut stage.app, "Settings…").expect(name),
            label_bounds(&mut stage.app, "Laser Pointer").expect(name),
        );
        let ink = |s: &mut Stage| {
            let rgba = s.picture();
            let right = width as usize - 17;
            let left = right - ui::reading::more::ROW_WIDTH as usize;
            let mut pixels = Vec::new();
            for y in top.y as usize..(bottom.y + bottom.height) as usize {
                if (y as f32 - laser.center_y()).abs() > 16. {
                    let line = y * width as usize;
                    pixels.extend_from_slice(&rgba[4 * (line + left)..4 * (line + right)]);
                }
            }
            pixels
        };
        let opening = ink(&mut stage);
        stage.rest();
        assert_ne!(opening, ink(&mut stage), "{name}");
        for on in [true, false, true, false] {
            stage.press(laser.center());
            let (first, row, active) = (
                ink(&mut stage),
                label_bounds(&mut stage.app, "Laser Pointer"),
                laser_active(&mut stage.app),
            );
            stage.rest();
            let (opaque, settled) = (
                ink(&mut stage),
                label_bounds(&mut stage.app, "Laser Pointer"),
            );
            if first != opaque || row != Some(laser) || settled != row || active != on {
                failures.push(format!(
                    "{name} on={on}: row {laser:?}->{row:?}->{settled:?}, active={active}"
                ));
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    for (mut app, full) in [
        (fixture(1100.), false),
        (fixture(1512.), true),
        (markdown_app(1100.), false),
        (photo_app(1100.), false),
        (svg_app(1100.), false),
    ] {
        let width = app.size.width;
        app.frame(
            if full { 0. } else { TITLE_BAR },
            Size::new(width, 320.),
            full,
        );
        let mut stage = Stage::new(app, true);
        stage.press(iced::Point::new(width - 21., 27.));
        stage.rest();
        let vp = menu_scroll(&mut stage.app).0;
        stage.app.pointer = mouse::Cursor::Available(iced::Point::new(vp.x + 3., vp.y + 16.));
        stage.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -70. },
        })]);
        stage.rest();
        let before = menu_scroll(&mut stage.app);
        let at = label_bounds(&mut stage.app, "Laser Pointer")
            .unwrap()
            .center()
            - before.2;
        assert!(before.2.y > 0. && vp.contains(at));
        for on in [true, false] {
            stage.press(at);
            assert!(laser_active(&mut stage.app) == on && menu_scroll(&mut stage.app) == before);
        }
    }
}

#[test]
fn ui_invariant_laser_more_switching_tools_grid_reopen_resize_and_customize() {
    use ui::reading::document as bar;

    ui::motion::set_reduced(false);
    load_ui_fonts();

    // 1. One-click switching between More and Laser Options.
    let picture_laser = |following: f32| 1100. - bar::END - (following + 0.5) * bar::PITCH;
    for (mut app, x) in [
        (fixture(1100.), 900.),
        (fixture(1512.), 1304.),
        (markdown_app(1100.), 900.),
        (photo_app(1100.), picture_laser(3.)), // Markup, Share, More
        (svg_app(1100.), picture_laser(3.)),   // Markup, Share, More
    ] {
        if app.size.width == 1512. {
            app.full_screen(true);
        }
        let (more, laser) = (
            iced::Point::new(app.size.width - 21., 27.),
            iced::Point::new(x, 27.),
        );
        let mut stage = Stage::new(app, true);
        stage.press(more);
        stage.rest();
        let toggle = label_bounds(&mut stage.app, "Laser Pointer")
            .unwrap()
            .center();
        stage.press(toggle);
        for (at, opts, menu) in [
            (laser, true, false),
            (laser, false, false),
            (laser, true, false),
            (more, false, true),
            (laser, true, false),
        ] {
            stage.press(at);
            assert_eq!(
                label_bounds(&mut stage.app, "Turn Off Laser").is_some(),
                opts
            );
            assert_eq!(
                label_bounds(&mut stage.app, "Reading Locks").is_some(),
                menu
            );
            assert!(stage.frames_to_rest() <= LONGEST);
        }
        let off = label_bounds(&mut stage.app, "Turn Off Laser")
            .unwrap()
            .center();
        stage.press(off);
        assert!(
            label_bounds(&mut stage.app, "Turn Off Laser").is_none()
                && !laser_active(&mut stage.app)
        );
    }

    // 2. Laser-off More shows no duplicate Tools grid across formats & widths.
    fn overflow_tools(app: &mut App, svg: bool) -> bool {
        let tools = label_bounds(app, "Tools");
        if !svg {
            return tools.is_some();
        }
        // Pixel Grid always lives in SVG's More. Only a displaced Fit
        // button should precede it when Laser takes its place on the bar.
        let label = tools.expect("SVG Pixel Grid");
        let first = iced::Point::new(label.x + bar::PITCH / 2., label.y + label.height + 22.);
        let sent = app.mouse_click(first);
        for message in &sent {
            match message {
                Message::Image(_, I::TogglePixelGrid) => return false,
                Message::Image(_, I::ActualSize | I::FitToWindow) => return true,
                _ => {}
            }
        }
        panic!("unexpected first SVG tool: {sent:?}");
    }
    for (name, make, widths) in [
        (
            "PDF",
            fixture as fn(f32) -> App,
            &[780., 788., 796., 1220., 1240., 1252.][..],
        ),
        (
            "PDF full screen",
            fixture,
            &[748., 752., 756., 1136., 1140., 1168.],
        ),
        ("Photo", photo_app, &[468., 480., 504.]),
        (
            "SVG",
            svg_app,
            &[524. + bar::PITCH, 540. + bar::PITCH, 564. + bar::PITCH],
        ),
        (
            "Markdown",
            markdown_app,
            &[420., 480., 560., 660., 780., 1100., 1240.],
        ),
    ] {
        let full = name == "PDF full screen";
        let mut stage = Stage::new(make(1100.), true);
        for &w in widths {
            stage
                .app
                .frame(if full { 0. } else { TITLE_BAR }, Size::new(w, 820.), full);
            let more = iced::Point::new(w - 21., 27.);
            stage.press(more);
            stage.rest();
            assert!(
                !laser_active(&mut stage.app)
                    && label_bounds(&mut stage.app, "Laser Pointer").is_some()
                    && !overflow_tools(&mut stage.app, name == "SVG"),
                "{name} at {w}"
            );
            if name == "Markdown" {
                for (lbl, thr) in [
                    ("Back", 560.),
                    ("Forward", 560.),
                    ("Assistant", 660.),
                    ("Share…", 480.),
                ] {
                    assert_eq!(label_bounds(&mut stage.app, lbl).is_some(), w < thr);
                }
            }
            stage.press(more);
            stage.rest();
            assert!(label_bounds(&mut stage.app, "Laser Pointer").is_none());
        }
    }

    // 3. Narrow Laser-off Tools grid contains only missing PDF commands.
    struct Grid {
        top: f32,
        bottom: f32,
        tiles: Vec<Rectangle>,
    }
    impl Operation for Grid {
        fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
            f(self);
        }
        fn container(&mut self, _: Option<&iced::widget::Id>, b: Rectangle) {
            if b.y > self.top
                && b.y + b.height < self.bottom
                && (b.width - (ui::reading::more::ROW_WIDTH - 16.) / 7.).abs() < 0.1
                && !self.tiles.contains(&b)
            {
                self.tiles.push(b);
            }
        }
    }
    for split in [false, true] {
        let mut app = fixture(1100.);
        if split {
            show_again(&mut app);
            finish(&mut app);
        }
        app.frame(
            TITLE_BAR,
            Size::new(420., if split { 320. } else { 820. }),
            false,
        );
        let mut stage = Stage::new(app, true);
        let bar: Vec<_> = (0..420)
            .step_by(8)
            .flat_map(|x| click_at(&mut stage.app, x as f32, 27.))
            .map(|m| format!("{m:?}"))
            .collect();
        stage.press(iced::Point::new(399., 27.));
        stage.rest();
        let mut grid = Grid {
            top: label_bounds(&mut stage.app, "Tools").unwrap().y,
            bottom: label_bounds(&mut stage.app, "Undo").unwrap().y,
            tiles: Vec::new(),
        };
        stage.app.operate(&mut grid);
        // Split View keeps its own button and the sidebar's on the bar.
        assert_eq!(grid.tiles.len(), 9, "split {split}");
        let mut quiet = 0;
        for tile in grid.tiles {
            match &click_at(&mut stage.app, tile.center_x(), tile.center_y())[..] {
                [] => quiet += 1,
                [one] => assert!(!bar.contains(&format!("{one:?}"))),
                many => panic!("one tile sent {many:?}"),
            }
        }
        // Back and Forward, with nowhere to go yet.
        assert_eq!(quiet, 2);
    }

    // On a narrow photo or SVG bar the Laser steps into ⋯ first,
    // as on the PDF bar, so turning it on moves no other tool there.
    for (app, svg) in [(photo_app(450.), false), (svg_app(505. + bar::PITCH), true)] {
        let width = app.size.width;
        let mut stage = Stage::new(app, true);
        let more = iced::Point::new(width - 21., 27.);
        stage.press(more);
        stage.rest();
        let laser = label_bounds(&mut stage.app, "Laser Pointer")
            .unwrap()
            .center();
        stage.press(laser);
        stage.press(more);
        stage.press(more);
        stage.rest();
        assert!(laser_active(&mut stage.app) && !overflow_tools(&mut stage.app, svg));
    }

    // 4. Laser More refreshes on reopen, resize, and toolbar customization.
    for (mut app, full, svg) in [(fixture(790.), false, false), (fixture(1150.), true, false)] {
        let width = app.size.width;
        let title = if full { 0. } else { TITLE_BAR };
        app.frame(title, Size::new(width, 820.), full);
        let mut stage = Stage::new(app, true);
        let more = iced::Point::new(width - 21., 27.);
        let tools = |s: &mut Stage| overflow_tools(&mut s.app, svg);
        stage.press(more);
        stage.rest();
        assert!(!tools(&mut stage));
        let laser = label_bounds(&mut stage.app, "Laser Pointer")
            .unwrap()
            .center();
        stage.press(laser);
        assert!(laser_active(&mut stage.app) && !tools(&mut stage));
        stage.press(more);
        stage.press(more);
        stage.rest();
        assert!(tools(&mut stage));
        for w in [1512., width] {
            stage.app.frame(title, Size::new(w, 820.), full);
            stage.rest();
            assert!(
                label_bounds(&mut stage.app, "Laser Pointer").is_some()
                    && tools(&mut stage) == (w == width)
            );
        }
        let laser = label_bounds(&mut stage.app, "Laser Pointer").unwrap();
        for on in [false, true, false] {
            stage.press(laser.center());
            assert!(
                laser_active(&mut stage.app) == on
                    && label_bounds(&mut stage.app, "Laser Pointer") == Some(laser)
                    && tools(&mut stage)
            );
        }
        stage.press(more);
        stage.press(more);
        stage.rest();
        assert!(label_bounds(&mut stage.app, "Laser Pointer").is_some() && !tools(&mut stage));
    }

    let mut stage = Stage::new(fixture(1100.), true);
    stage.press(iced::Point::new(1079., 27.));
    stage.rest();
    let app = &mut stage.app;
    assert!(label_bounds(app, "Laser Pointer").is_some() && label_bounds(app, "Tools").is_none());
    let original = app.pdf().reading_bar_layout().clone();
    let custom = pdf_window::ReadingBarLayout::from_settings(Some(&settings::ReadingBar {
        left: TOOLS_LEFT.iter().map(|s| s.to_string()).collect(),
        right: TOOLS_RIGHT.iter().map(|s| s.to_string()).collect(),
    }));
    let doc = app.doc();
    for (layout, hidden) in [(custom, true), (original, false)] {
        app.prev
            .pdf_mut(doc)
            .unwrap()
            .set_reading_bar_layout(layout);
        app.settle(vec![]);
        assert!(
            label_bounds(app, "Laser Pointer").is_some()
                && label_bounds(app, "Tools").is_some() == hidden
        );
    }
}
