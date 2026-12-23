use super::*;

fn assert_mesh_has_no_twists(buffers: &mesh::Indexed<SolidVertex2D>, label: &str) {
    assert!(
        !buffers.indices.is_empty() && buffers.indices.len().is_multiple_of(3),
        "{label}"
    );
    let mut ref_sign = 0.0_f32;
    for (idx, tri) in buffers.indices.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = tri.map(|i| buffers.vertices[i as usize].position);
        let area = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]));
        assert!(area.abs() > 1e-6, "{label}: tri {idx} zero area");
        if ref_sign == 0.0 {
            ref_sign = area.signum();
        } else {
            assert_eq!(area.signum(), ref_sign, "{label}: tri {idx} flipped");
        }
    }
}

#[test]
fn laser_strokes_budget_dot_mode_and_yellow_rim() {
    // 1. Separate strokes stay disconnected and expire independently.
    let mut laser = LaserState::default();
    laser.apply(Event::Toggle);
    for x in [20., 260.] {
        laser.apply(Event::Press(Point::new(x, 80.)));
        laser.apply(Event::Move(Point::new(x + 40., 80.)));
        laser.apply(Event::Release);
    }
    let now = Instant::now();
    let lifetime = laser.trail_lifetime();
    for (i, stroke) in laser.trail.strokes.iter_mut().enumerate() {
        for (_, ts) in stroke {
            *ts = if i == 0 { now - lifetime / 2 } else { now };
        }
    }
    let mesh_at = |l: &LaserState, at| {
        build_strokes_mesh(
            l.trail.iter(),
            &[],
            l.cursor,
            l.dragging,
            l.tail,
            lifetime,
            l.color,
            l.size,
            at,
        )
    };
    let mesh = mesh_at(&laser, now);
    let xs: Vec<_> = mesh.vertices.iter().map(|v| v.position[0]).collect();
    assert!(xs.iter().any(|&x| x <= 60.) && xs.iter().any(|&x| x >= 260.));
    assert!(xs.iter().all(|&x| x <= 60. || x >= 260.));
    assert!(
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .all(|t| t.iter().all(|&i| xs[i as usize] <= 60.)
                || t.iter().all(|&i| xs[i as usize] >= 260.))
    );
    laser.prune(now + lifetime / 2);
    let later = mesh_at(&laser, now + lifetime / 2);
    assert!(!later.indices.is_empty() && later.vertices.iter().all(|v| v.position[0] >= 260.));
    laser.prune(now + lifetime);
    assert!(mesh_at(&laser, now + lifetime).indices.is_empty() && !laser.wants_frames());

    // 2. Repeated presses share MAX_TRAIL_POINTS; Dot mode clears/keeps trail empty; only Yellow triggers rim.
    let mut laser = LaserState::default();
    laser.apply(Event::Toggle);
    for _ in 0..MAX_TRAIL_POINTS + 12 {
        laser.apply(Event::Press(Point::new(4., 8.)));
        laser.apply(Event::Move(Point::new(10., 8.)));
        laser.apply(Event::Release);
    }
    assert_eq!(
        (laser.trail_len(), laser.trail.strokes.len()),
        (MAX_TRAIL_POINTS, MAX_TRAIL_POINTS / 2)
    );
    laser.apply(Event::SetTail(false));
    assert!(laser.trail.is_empty());
    laser.apply(Event::Press(Point::new(10., 10.)));
    laser.apply(Event::Move(Point::new(80., 30.)));
    laser.apply(Event::Release);
    assert!(laser.trail.is_empty());

    for (rgb, name) in PRESETS {
        assert_eq!(
            relative_luminance(rgb) > LIGHT_DOT_LUMINANCE_THRESHOLD,
            name == "Yellow",
            "{name}"
        );
    }
}

#[test]
fn laser_wake_ribbon_caps_and_dot_anchoring() {
    // 1. Fast 300 pt flick caps arc length <= 56 pt, alpha <= 0.48, radius ~ DOT_RADIUS, and expires at 160 ms.
    let now = Instant::now();
    let wake: Vec<_> = (0..=15)
        .map(|i| {
            let f = i as f32 / 15.0;
            (
                Point::new(f * 300., 100.),
                now - Duration::from_millis(((1. - f) * 80.).round() as u64),
            )
        })
        .collect();
    let front = Point::new(300., 100.);
    let samples = build_wake_ribbon(&wake, Some(front), now);
    let arc_len: f32 = samples
        .windows(2)
        .map(|w| w[0].pos.distance(w[1].pos))
        .sum();
    let tip = samples.last().unwrap();
    assert!(samples.len() >= 10 && arc_len <= WAKE_MAX_LENGTH + 0.01);
    assert!(tip.body_alpha <= 0.4801 && (tip.body_half_width - DOT_RADIUS).abs() < 0.05);
    assert!(build_wake_ribbon(&wake, Some(front), now + WAKE_LIFETIME).is_empty());

    // 2. Wake samples stay anchored behind moving dot without crawling across 10 frames.
    let (t0, speed) = (Instant::now(), 600.0_f32);
    let mut base: Option<Vec<f32>> = None;
    for frame in 0..10 {
        let now = t0 + Duration::from_millis(frame * 8);
        let front_x = 400. + speed * (frame as f32 * 0.008);
        let wake: Vec<_> = (0..24)
            .map(|i| {
                let dt = (23 - i) as f32 * 0.004;
                (
                    Point::new(front_x - speed * dt, 200.),
                    now - Duration::from_secs_f32(dt),
                )
            })
            .collect();
        let samples = build_wake_ribbon(&wake, Some(Point::new(front_x, 200.)), now);
        assert!(samples.len() >= 20);
        let rel: Vec<f32> = samples
            .iter()
            .rev()
            .take(20)
            .map(|s| front_x - s.pos.x)
            .collect();
        if let Some(prev) = &base {
            assert!(prev.iter().zip(&rel).all(|(&a, &b)| (a - b).abs() <= 0.01));
        } else {
            base = Some(rel);
        }
    }
}

#[test]
fn laser_mesh_twists_scaling_and_software_render() {
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::{Cache, UserInterface};

    // 1. Sharp turns, zigzags, 180 deg cusps, and tight circles stay twist-free.
    let now = Instant::now();
    let timed = |pts: Vec<Point>| -> Vec<(Point, Instant)> {
        let n = pts.len().max(1);
        pts.into_iter()
            .enumerate()
            .map(|(i, p)| (p, now - Duration::from_millis(((n - 1 - i) as u64) * 5)))
            .collect()
    };
    let uturn: Vec<_> = (0..=8)
        .map(|i| Point::new(100. + i as f32 * 2., 100.))
        .chain((1..=8).map(|i| {
            let th = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / 8.);
            Point::new(116. + 2. * th.cos(), 102. + 2. * th.sin())
        }))
        .chain((1..=8).map(|i| Point::new(116. - i as f32 * 2., 104.)))
        .collect();
    let (mut x, mut y) = (50.0_f32, 100.0_f32);
    let mut zigzag = vec![Point::new(x, y)];
    for i in 0..14 {
        let ang = if i % 2 == 0 { 60.0_f32 } else { -60.0_f32 }.to_radians();
        x += 4. * ang.cos();
        y += 4. * ang.sin();
        zigzag.push(Point::new(x, y));
    }
    let cusp: Vec<_> = (0..=10)
        .map(|i| Point::new(50. + i as f32 * 4., 150.))
        .chain((1..=10).map(|i| Point::new(90. - i as f32 * 4., 150.05)))
        .collect();
    let circle: Vec<_> = (0..=24)
        .map(|i| {
            let th = std::f32::consts::TAU * (i as f32 / 24.);
            Point::new(200. + 4. * th.cos(), 200. + 4. * th.sin())
        })
        .collect();
    for (label, pts) in [
        ("U-turn", uturn),
        ("zigzag", zigzag),
        ("cusp", cusp),
        ("circle", circle),
    ] {
        let m = build_frame_mesh(
            &timed(pts),
            &[],
            None,
            false,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        assert_mesh_has_no_twists(&m, label);
    }

    // 2. Trail joins cursor cleanly and Large ribbon scales visibly thicker than Small.
    let trail = [
        (Point::new(10., 10.), now - Duration::from_millis(100)),
        (Point::new(40., 10.), now - Duration::from_millis(50)),
    ];
    let cursor = Point::new(72.5, 10.);
    let small = build_frame_mesh(
        &trail,
        &[],
        Some(cursor),
        true,
        true,
        Duration::from_millis(1500),
        DEFAULT_COLOR,
        LaserSize::Small,
        now,
    );
    let large = build_frame_mesh(
        &trail,
        &[],
        Some(cursor),
        true,
        true,
        Duration::from_millis(1500),
        DEFAULT_COLOR,
        LaserSize::Large,
        now,
    );
    let max_x = small
        .vertices
        .iter()
        .map(|v| v.position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let span_y = |m: &mesh::Indexed<SolidVertex2D>| {
        m.vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::NEG_INFINITY, f32::max)
            - m.vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::INFINITY, f32::min)
    };
    assert!((max_x - cursor.x).abs() < 0.05 && span_y(&large) > span_y(&small) * 1.5);

    // 3. Software renderer draws the trail/wake mesh behind the dot.
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut state = LaserState::default();
    state.apply(Event::SetActive(true));
    state.set_demo_trail(
        (0..5)
            .map(|i| Point::new(60. + i as f32 * 50., 120.))
            .collect(),
    );
    let theme = crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, false, true);
    let mut ui = UserInterface::build(
        overlay(&state, false, Vec::new()),
        Size::new(340., 240.),
        Cache::new(),
        &mut renderer,
    );
    ui.draw(
        &mut renderer,
        &theme,
        &iced::advanced::renderer::Style::default(),
        mouse::Cursor::Unavailable,
    );
    let rgba = renderer.screenshot(Size::new(340, 240), 1.0, Color::WHITE);
    let tinted = (105..135usize)
        .flat_map(|py| (80..240usize).map(move |px| (py * 340 + px) * 4))
        .filter(|&i| {
            rgba[i] > rgba[i + 1].saturating_add(12) && rgba[i] > rgba[i + 2].saturating_add(12)
        })
        .count();
    assert!(tinted >= 200, "only {tinted} tinted pixels");
}

#[test]
fn laser_309_releasing_after_a_pause_does_not_dim_the_last_segment() {
    let start = Instant::now();
    let tip = Point::new(28., 20.);
    let stroke = [
        (Point::new(0., 20.), start),
        (tip, start + Duration::from_millis(8)),
    ];
    let alpha = |dragging, ms| {
        let mesh = build_frame_mesh(
            &stroke,
            &[],
            Some(tip),
            dragging,
            true,
            LaserTrailDuration::Medium.duration(),
            DEFAULT_COLOR,
            LaserSize::Medium,
            start + Duration::from_millis(ms),
        );
        mesh.vertices
            .iter()
            .map(|v| v.color.components()[3])
            .fold(0., f32::max)
    };
    let held = alpha(true, 908);
    let released = alpha(false, 916);
    assert!(
        released > 0.35 && (held - released).abs() < 0.01,
        "{held} -> {released}"
    );
}

#[test]
fn laser_309_a_resumed_line_fades_between_samples_after_a_pause() {
    let start = Instant::now();
    let lifetime = LaserTrailDuration::Medium.duration();
    let mut trail = Trail::default();
    for (x, ms) in [(0., 0), (15., 750), (30., 758)] {
        trail.push(
            Point::new(x, 20.),
            start + Duration::from_millis(ms),
            x == 0.,
        );
    }
    // The midpoint of the first segment is still visible when its start expires.
    let mut middle = |ms| {
        let now = start + Duration::from_millis(ms);
        trail.prune(now, lifetime);
        let mesh = build_strokes_mesh(
            trail.iter(),
            &[],
            None,
            false,
            true,
            lifetime,
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        mesh.vertices
            .iter()
            .filter(|v| (v.position[0] - 7.5).abs() < 0.01)
            .map(|v| v.color.components()[3])
            .fold(0., f32::max)
    };
    let (before, after) = (middle(1492), middle(1500));
    assert!(
        before > 0.2 && (before - after).abs() < 0.01,
        "{before} -> {after}"
    );
    assert_eq!(middle(1900), 0.);
    trail.prune(start + Duration::from_millis(2258), lifetime);
    assert!(trail.is_empty());
}
