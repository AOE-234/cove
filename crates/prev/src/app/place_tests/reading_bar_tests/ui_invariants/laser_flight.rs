//! A real reader widget and its red dot, without opening a Mac window.
use super::*;
use iced::Point as At;
use iced::mouse::Event as Mouse;

fn orb(app: &mut App, name: &str) -> Option<At> {
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let (w, h, rgba) = render_app_rgba(app, theme);
    let mut x = 0;
    let mut y = 0;
    let mut count = 0;
    for (i, c) in rgba.as_chunks::<4>().0.iter().enumerate().skip(180 * w as usize) {
        if c[0].abs_diff(234) < 4 && c[1].abs_diff(51) < 4 && c[2].abs_diff(35) < 4 {
            x += i as u64 % u64::from(w);
            y += i as u64 / u64::from(w);
            count += 1;
        }
    }
    if let Some(dir) = std::env::var_os("COVE_FLIGHT_EVIDENCE") {
        ::image::RgbaImage::from_raw(w, h, rgba)
            .unwrap()
            .save(Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
    }
    (count > 35).then(|| {
        At::new(
            x as f32 / (2. * count as f32),
            y as f32 / (2. * count as f32),
        )
    })
}

fn point(app: &mut App, p: At) {
    app.pointer = mouse::Cursor::Available(p);
    app.settle(vec![Event::Mouse(Mouse::CursorMoved { position: p })]);
}

fn leave(app: &mut App) {
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![Event::Mouse(Mouse::CursorLeft)]);
}

fn tick(app: &mut App, time: Instant) {
    let replies = app.pass(&[Event::Window(window::Event::RedrawRequested(time))]);
    app.deliver(replies);
}

#[test]
fn ui_invariant_a_laser_stroke_ends_even_if_the_release_goes_to_another_window() {
    for exited in [false, true] {
        let mut app = fixture(980.);
        app.shortcut(Action::LaserPointer);
        point(&mut app, At::new(240., 340.));
        app.settle(vec![Event::Mouse(Mouse::ButtonPressed(
            mouse::Button::Left,
        ))]);
        point(&mut app, At::new(360., 340.));
        if exited {
            leave(&mut app);
        } else {
            app.settle(vec![Event::Window(window::Event::Unfocused)]);
        }
        // No release in this window. The moving dot and its brief wake
        // may cross the middle of the page. The drawn stroke must not.
        point(&mut app, At::new(710., 340.));
        tick(&mut app, Instant::now() + Duration::from_millis(270));
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
        let (w, _, rgba) = render_app_rgba(&mut app, theme);
        let red = |first, last| {
            (652..708)
                .map(|y: usize| {
                    (first..last)
                        .filter(|&x: &usize| {
                            let i = 4 * (y * w as usize + x);
                            rgba[i] > rgba[i + 1].saturating_add(60)
                                && rgba[i] > rgba[i + 2].saturating_add(60)
                        })
                        .count()
                })
                .sum::<usize>()
        };
        assert!(red(500, 700) > 120, "missing first stroke");
        assert_eq!(red(820, 1230), 0, "unwanted line, exited={exited}");
        assert!(red(1380, 1460) > 35, "the pointer should still work");
    }
}

#[test]
fn ui_invariant_laser_bounces_only_after_exit_and_returns_without_a_click() {
    // Other UI tests change the shared reduced-motion switch. Exercise
    // both preferences in our own copy of this test process.
    const CHILD: &str = "COVE_FLIGHT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let test = format!(
            "{}::ui_invariant_laser_bounces_only_after_exit_and_returns_without_a_click",
            module_path!().split_once("::").unwrap().1
        );
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && out.contains("1 passed"),
            "{out}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    for format in ["PDF", "Markdown", "Photo", "SVG"] {
        let mut app = match format {
            "PDF" => fixture(980.),
            "Markdown" => markdown_app(980.),
            "Photo" => photo_app(980.),
            _ => svg_app(980.),
        };
        // The default deliberately keeps window and toolbar springs off.
        // Selecting the Laser should still give a moving pointer.
        app.prev.settings.animations = false;
        let _ = app.prev.update(Message::AnimationsEnabled(Some(true)));
        assert!(ui::motion::reduced(), "leave window motion off");
        app.shortcut(Action::LaserPointer);
        let position = At::new(524., 339.);
        point(&mut app, position);
        let shot = |app: &mut App, phase: &str| orb(app, &format!("{format}-{phase}"));
        assert!(
            shot(&mut app, "00-point").is_some_and(|p| p.distance(position) < 2.),
            "{format} initial dot"
        );
        point(&mut app, At::new(503., 22.));
        assert!(shot(&mut app, "01-toolbar").is_none(), "{format} toolbar");
        point(&mut app, position);
        leave(&mut app);
        let base = Instant::now();
        tick(&mut app, base + Duration::from_millis(175));
        let airborne = shot(&mut app, "02-away")
            .unwrap_or_else(|| panic!("{format} lost the ball on window exit"));
        assert!(
            airborne.distance(position) > 25.,
            "{format} stationary {airborne:?}"
        );
        app.settle(vec![
            Event::Window(window::Event::Unfocused),
            Event::Mouse(Mouse::CursorEntered),
        ]);
        let back = At::new(211., 439.);
        point(&mut app, back);
        let returning = shot(&mut app, "03-returning").expect("still visible during return");
        assert!(
            returning.distance(back) > 10.,
            "{format} jumped to the cursor"
        );
        tick(&mut app, base + Duration::from_millis(700));
        assert!(
            shot(&mut app, "04-attached").is_some_and(|p| p.distance(back) < 2.),
            "{format} did not reconnect"
        );
        // Repeat the exit after the OS requests reduced motion. Its
        // accessibility setting wins even when window motion is enabled.
        app.prev.settings.animations = true;
        let _ = app.prev.update(Message::AnimationsEnabled(Some(false)));
        assert!(ui::motion::reduced());
        leave(&mut app);
        assert!(
            shot(&mut app, "05-reduced").is_none(),
            "{format} reduced motion"
        );
        point(&mut app, position);
        assert!(shot(&mut app, "06-inactive").is_some_and(|p| p.distance(position) < 2.));
    }
}
