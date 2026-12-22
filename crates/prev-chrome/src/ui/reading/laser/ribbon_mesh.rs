use super::*;

/// One resampled point along the moving translucent orb wake trailing behind
/// the solid laser dot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WakeSample {
    pub pos: Point,
    pub t: f32,
    pub soft_half_width: f32,
    pub soft_alpha: f32,
    pub body_half_width: f32,
    pub body_alpha: f32,
}

/// Evaluates centripetal Catmull-Rom (`alpha = 0.5`) between `p1` and `p2`
/// given surrounding control points `p0` and `p3`.
fn catmull_rom_centripetal(p0: Point, p1: Point, p2: Point, p3: Point, u: f32) -> Point {
    let knot = |a: Point, b: Point| a.distance(b).max(1e-4).sqrt();
    let t0 = 0.0_f32;
    let t1 = t0 + knot(p0, p1);
    let t2 = t1 + knot(p1, p2);
    let t3 = t2 + knot(p2, p3);
    let t = t1 + (t2 - t1) * u;

    let lerp_pt = |a: Point, b: Point, ta: f32, tb: f32| {
        let denom = (tb - ta).max(1e-5);
        let w = (t - ta) / denom;
        Point::new(a.x + (b.x - a.x) * w, a.y + (b.y - a.y) * w)
    };

    let a1 = lerp_pt(p0, p1, t0, t1);
    let a2 = lerp_pt(p1, p2, t1, t2);
    let a3 = lerp_pt(p2, p3, t2, t3);
    let b1 = lerp_pt(a1, a2, t0, t2);
    let b2 = lerp_pt(a2, a3, t1, t3);
    lerp_pt(b1, b2, t1, t2)
}

/// Deduplicates near-coincident points and evaluates a centripetal Catmull-Rom
/// centerline flattened to chords `<= CATMULL_CHORD_MAX` (0.5 pt).
fn flatten_catmull_rom(raw: &[(Point, f32)]) -> Vec<(Point, f32)> {
    let mut ctrl: Vec<(Point, f32)> = Vec::with_capacity(raw.len());
    for &(pt, age) in raw {
        if let Some((last, last_age)) = ctrl.last_mut()
            && last.distance(pt) < 1e-3
        {
            *last = pt;
            *last_age = age;
            continue;
        }
        ctrl.push((pt, age));
    }
    let n = ctrl.len();
    if n < 2 {
        return ctrl;
    }
    if n == 2 {
        let (p0, a0) = ctrl[0];
        let (p1, a1) = ctrl[1];
        let dist = p0.distance(p1);
        let steps = (dist / CATMULL_CHORD_MAX).ceil().clamp(1.0, 256.0) as usize;
        let mut out = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let u = s as f32 / steps as f32;
            out.push((
                Point::new(p0.x + (p1.x - p0.x) * u, p0.y + (p1.y - p0.y) * u),
                a0 + (a1 - a0) * u,
            ));
        }
        return out;
    }

    let mut out = Vec::with_capacity(n * 4);
    out.push(ctrl[0]);
    for i in 0..(n - 1) {
        let (p1, a1) = ctrl[i];
        let (p2, a2) = ctrl[i + 1];
        let p0 = if i == 0 {
            Point::new(2.0 * p1.x - p2.x, 2.0 * p1.y - p2.y)
        } else {
            ctrl[i - 1].0
        };
        let p3 = if i + 2 >= n {
            Point::new(2.0 * p2.x - p1.x, 2.0 * p2.y - p1.y)
        } else {
            ctrl[i + 2].0
        };
        let chord = p1.distance(p2);
        let steps = (chord / CATMULL_CHORD_MAX).ceil().clamp(1.0, 64.0) as usize;
        for s in 1..=steps {
            let u = s as f32 / steps as f32;
            let pt = if s == steps {
                p2
            } else {
                catmull_rom_centripetal(p0, p1, p2, p3, u)
            };
            out.push((pt, a1 + (a2 - a1) * u));
        }
    }
    out
}

/// Resamples a flattened centerline **backward from the front dot** at exact
/// arc-length interval `step`, optionally stopping at `max_length`.
/// Returns samples in tail-to-front order as `(pos, age_s, dist_from_dot)`.
fn resample_from_front(
    dense: &[(Point, f32)],
    step: f32,
    max_length: Option<f32>,
) -> Vec<(Point, f32, f32)> {
    if dense.len() < 2 || step <= 1e-4 {
        return Vec::new();
    }
    let (front_pt, front_age) = *dense.last().unwrap();
    let mut rev: Vec<(Point, f32, f32)> = Vec::new();
    rev.push((front_pt, front_age, 0.0));

    let mut acc = 0.0_f32;
    let mut next_target = step;
    let mut hit_cap = false;

    for i in (0..(dense.len() - 1)).rev() {
        let (p_hi, a_hi) = dense[i + 1];
        let (p_lo, a_lo) = dense[i];
        let seg = p_hi.distance(p_lo);
        if seg <= 1e-5 {
            continue;
        }
        let seg_end = acc + seg;
        let limit = max_length.map_or(seg_end, |m| m.min(seg_end));

        while next_target <= limit + 1e-4 {
            let u = ((next_target - acc) / seg).clamp(0.0, 1.0);
            let pt = Point::new(
                p_hi.x + (p_lo.x - p_hi.x) * u,
                p_hi.y + (p_lo.y - p_hi.y) * u,
            );
            let age = a_hi + (a_lo - a_hi) * u;
            rev.push((pt, age, next_target));
            next_target += step;
        }

        if let Some(max_len) = max_length
            && seg_end >= max_len
        {
            if rev
                .last()
                .is_none_or(|(_, _, d)| (max_len - *d).abs() > 1e-3)
            {
                let u = ((max_len - acc) / seg).clamp(0.0, 1.0);
                let pt = Point::new(
                    p_hi.x + (p_lo.x - p_hi.x) * u,
                    p_hi.y + (p_lo.y - p_hi.y) * u,
                );
                let age = a_hi + (a_lo - a_hi) * u;
                rev.push((pt, age, max_len));
            }
            hit_cap = true;
            break;
        }
        acc = seg_end;
    }

    if !hit_cap {
        let (tail_pt, tail_age) = dense[0];
        if rev
            .last()
            .is_none_or(|(p, _, _)| p.distance(tail_pt) > 0.15 * step)
        {
            rev.push((tail_pt, tail_age, acc));
        }
    }

    if rev.len() < 2 {
        return Vec::new();
    }
    rev.reverse();
    rev
}

/// Computes the dot-anchored, centripetal Catmull-Rom smoothed moving orb wake
/// behind the laser dot from recent pointer samples (`<= 160 ms` old).
#[cfg(test)]
pub fn build_wake_ribbon(
    wake: &[(Point, Instant)],
    cursor: Option<Point>,
    now: Instant,
) -> Vec<WakeSample> {
    build_wake_ribbon_scaled(wake, cursor, now, 1.0)
}

fn build_wake_ribbon_scaled(
    wake: &[(Point, Instant)],
    cursor: Option<Point>,
    now: Instant,
    size_scale: f32,
) -> Vec<WakeSample> {
    let lifetime_s = WAKE_LIFETIME.as_secs_f32();
    let max_len = WAKE_MAX_LENGTH * size_scale.max(0.75);
    let body_base = WAKE_BODY_HALF_W * size_scale;
    let feather = WAKE_FEATHER * size_scale.sqrt();

    let mut raw: Vec<(Point, f32)> = wake
        .iter()
        .filter_map(|&(pt, ts)| {
            let age = now.saturating_duration_since(ts);
            (age < WAKE_LIFETIME).then_some((pt, age.as_secs_f32()))
        })
        .collect();
    if let Some(front) = cursor {
        match raw.last_mut() {
            Some((last_pt, last_age)) if last_pt.distance(front) < 0.25 => {
                *last_pt = front;
                *last_age = 0.0;
            }
            _ => raw.push((front, 0.0)),
        }
    }
    if raw.len() < 2 {
        return Vec::new();
    }

    let dense = flatten_catmull_rom(&raw);
    let resampled = resample_from_front(&dense, WAKE_RESAMPLE_STEP, Some(max_len));
    if resampled.len() < 2 {
        return Vec::new();
    }

    // Build samples from the dot backward, stopping once t reaches 1.0 so the
    // wake fades cleanly to alpha 0 without requiring an end cap.
    let mut rev_samples: Vec<WakeSample> = Vec::with_capacity(resampled.len());
    for &(pos, age_s, dist_from_dot) in resampled.iter().rev() {
        let t = (age_s / lifetime_s)
            .max(dist_from_dot / max_len)
            .clamp(0.0, 1.0);
        let fade = (1.0 - t).powf(1.6);
        let taper = 1.0 - 0.6 * t;
        let body_half_width = body_base * taper;
        rev_samples.push(WakeSample {
            pos,
            t,
            soft_half_width: body_half_width + feather,
            soft_alpha: 0.0,
            body_half_width,
            body_alpha: WAKE_BODY_ALPHA * fade,
        });
        if t >= 1.0 {
            break;
        }
    }
    if rev_samples.len() < 2 {
        return Vec::new();
    }
    rev_samples.reverse();
    rev_samples
}

/// Cross-section profile of one sample along a ribbon (`offsets` strictly ascending).
#[derive(Clone, Copy)]
struct Profile<const K: usize> {
    pos: Point,
    offsets: [f32; K],
    alphas: [f32; K],
}

fn unit_vec(dx: f32, dy: f32) -> Option<Vector> {
    let len = (dx * dx + dy * dy).sqrt();
    (len > 1e-5).then_some(Vector::new(dx / len, dy / len))
}

fn perp(v: Vector) -> Vector {
    Vector::new(-v.y, v.x)
}

/// Appends a twist-free, overlap-free ribbon strip (with curvature-clamped inner
/// offsets and 10-segment half-fan caps at cusps `|phi| > 100°`) into `buffers`.
fn append_ribbon_mesh<const K: usize>(
    samples: &[Profile<K>],
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    let n = samples.len();
    if n < 2 {
        return;
    }

    // Segment unit tangents and lengths between consecutive samples.
    let mut seg_t = Vec::with_capacity(n - 1);
    let mut seg_len = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let dx = samples[i + 1].pos.x - samples[i].pos.x;
        let dy = samples[i + 1].pos.y - samples[i].pos.y;
        let len = (dx * dx + dy * dy).sqrt();
        seg_len.push(len);
        let t = if len > 1e-5 {
            Vector::new(dx / len, dy / len)
        } else if let Some(&prev) = seg_t.last() {
            prev
        } else {
            Vector::new(1.0, 0.0)
        };
        seg_t.push(t);
    }

    // Per-sample incoming/outgoing tangents, turn angles, and cusp flags.
    let mut t_in = vec![Vector::new(1.0, 0.0); n];
    let mut t_out = vec![Vector::new(1.0, 0.0); n];
    let mut phi = vec![0.0_f32; n];
    let mut is_cusp = vec![false; n];
    for i in 0..n {
        let ti = if i == 0 { seg_t[0] } else { seg_t[i - 1] };
        let to = if i + 1 >= n { seg_t[n - 2] } else { seg_t[i] };
        t_in[i] = ti;
        t_out[i] = to;
        let cross = ti.x * to.y - ti.y * to.x;
        let dot = (ti.x * to.x + ti.y * to.y).clamp(-1.0, 1.0);
        phi[i] = cross.atan2(dot);
        if i > 0 && i + 1 < n && phi[i].abs() > CUSP_ANGLE_RAD {
            is_cusp[i] = true;
        }
    }

    // Split into contiguous non-cusp runs; emit a 10-segment half-fan cap at each cusp.
    let mut run_start = 0_usize;
    for i in 1..n {
        if is_cusp[i] || i == n - 1 {
            append_contiguous_strip(
                &samples[run_start..=i],
                &seg_t[run_start..i],
                &seg_len[run_start..i],
                rgb,
                buffers,
            );
            if is_cusp[i] {
                append_cusp_cap(&samples[i], t_in[i], t_out[i], rgb, buffers);
                run_start = i;
            }
        }
    }
}

fn append_contiguous_strip<const K: usize>(
    samples: &[Profile<K>],
    seg_t: &[Vector],
    seg_len: &[f32],
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    let n = samples.len();
    if n < 2 {
        return;
    }

    let mut normals = vec![Vector::new(0.0, 1.0); n];
    let mut phi = vec![0.0_f32; n];
    let mut rho_raw = vec![f32::INFINITY; n];

    for i in 0..n {
        let ti = if i == 0 { seg_t[0] } else { seg_t[i - 1] };
        let to = if i + 1 >= n { seg_t[n - 2] } else { seg_t[i] };
        let sum = Vector::new(ti.x + to.x, ti.y + to.y);
        let bisector = unit_vec(sum.x, sum.y).unwrap_or(to);
        normals[i] = perp(bisector);

        let cross = ti.x * to.y - ti.y * to.x;
        let dot = (ti.x * to.x + ti.y * to.y).clamp(-1.0, 1.0);
        phi[i] = cross.atan2(dot);

        let local_step = match (i > 0, i + 1 < n) {
            (true, true) => seg_len[i - 1].min(seg_len[i]),
            (true, false) => seg_len[i - 1],
            (false, true) => seg_len[i],
            (false, false) => 1.0,
        };
        rho_raw[i] = local_step / phi[i].abs().max(1e-4);
    }

    // Windowed minimum curvature radius over +/- 2 neighboring samples.
    let mut rho = vec![f32::INFINITY; n];
    for (i, radius) in rho.iter_mut().enumerate() {
        let lo = i.saturating_sub(2);
        let hi = (i + 2).min(n - 1);
        let mut r = f32::INFINITY;
        for &cand in &rho_raw[lo..=hi] {
            r = r.min(cand);
        }
        *radius = r;
    }

    // Exact per-side safe offset caps: combine a 0.9 * rho inner-side
    // curvature clamp with exact segment non-inversion limits so every sub-quad
    // preserves strictly positive signed area on U-turns, zigzags, and circles.
    let mut pos_limit = vec![f32::INFINITY; n];
    let mut neg_limit = vec![f32::INFINITY; n];
    for i in 0..n {
        let cap = (0.9 * rho[i]).max(0.08);
        if phi[i] > 1e-4 {
            pos_limit[i] = pos_limit[i].min(cap);
        } else if phi[i] < -1e-4 {
            neg_limit[i] = neg_limit[i].min(cap);
        }
    }
    for i in 0..(n - 1) {
        let d = seg_len[i];
        let t = seg_t[i];
        let n0 = normals[i];
        let n1 = normals[i + 1];
        // Exact 2D triangle signed-area identities for quad (a, b, c, d):
        //   2*Area(a, c, b) = (s_{k+1} - s_k) * [d*(t x n0) + s'_{k+1}*(n1 x n0)]
        //   2*Area(a, d, c) = (s'_{k+1} - s'_k) * [d*(t x n1) + s_k*(n1 x n0)]
        // Bounding the sign-opposing side ensures strictly positive signed area
        // for EVERY sub-quad on EVERY non-cusp path (U-turns, zigzags, circles).
        let t_x_n0 = (t.x * n0.y - t.y * n0.x).max(1e-4);
        let t_x_n1 = (t.x * n1.y - t.y * n1.x).max(1e-4);
        let n1_x_n0 = n1.x * n0.y - n1.y * n0.x;
        if n1_x_n0 < -1e-5 {
            let denom = -n1_x_n0;
            pos_limit[i + 1] = pos_limit[i + 1].min((0.85 * d * t_x_n0 / denom).max(1e-3));
            pos_limit[i] = pos_limit[i].min((0.85 * d * t_x_n1 / denom).max(1e-3));
        } else if n1_x_n0 > 1e-5 {
            let denom = n1_x_n0;
            neg_limit[i + 1] = neg_limit[i + 1].min((0.85 * d * t_x_n0 / denom).max(1e-3));
            neg_limit[i] = neg_limit[i].min((0.85 * d * t_x_n1 / denom).max(1e-3));
        }
    }

    let base_vertex = buffers.vertices.len() as u32;
    for i in 0..n {
        let sample = &samples[i];
        let norm = normals[i];
        let max_pos = sample
            .offsets
            .iter()
            .copied()
            .filter(|&o| o > 0.0)
            .fold(0.0_f32, f32::max);
        let max_neg = sample
            .offsets
            .iter()
            .copied()
            .filter(|&o| o < 0.0)
            .map(f32::abs)
            .fold(0.0_f32, f32::max);
        let pos_scale = if max_pos > 1e-5 && pos_limit[i] < max_pos {
            pos_limit[i] / max_pos
        } else {
            1.0
        };
        let neg_scale = if max_neg > 1e-5 && neg_limit[i] < max_neg {
            neg_limit[i] / max_neg
        } else {
            1.0
        };

        for k in 0..K {
            let raw_off = sample.offsets[k];
            let off = if raw_off > 0.0 {
                raw_off * pos_scale
            } else if raw_off < 0.0 {
                raw_off * neg_scale
            } else {
                0.0
            };
            let px = sample.pos.x + norm.x * off;
            let py = sample.pos.y + norm.y * off;
            let packed = color::pack(rgb.scale_alpha(sample.alphas[k]));
            buffers.vertices.push(SolidVertex2D {
                position: [px, py],
                color: packed,
            });
        }
    }

    let k_u32 = K as u32;
    for i in 0..(n - 1) {
        let row0 = base_vertex + (i as u32) * k_u32;
        let row1 = base_vertex + ((i + 1) as u32) * k_u32;
        for k in 0..(K - 1) {
            let a = row0 + k as u32;
            let b = row0 + (k + 1) as u32;
            let c = row1 + (k + 1) as u32;
            let d = row1 + k as u32;
            buffers.indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
}

/// 10-segment half-fan cap around a sharp cusp (`|phi| > 100°`) using the
/// positive half of the sample's radial profile so the turn rounds cleanly.
fn append_cusp_cap<const K: usize>(
    sample: &Profile<K>,
    t_in: Vector,
    t_out: Vector,
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    // Extract positive-side rings (radius, alpha) from center outward.
    let half = K / 2;
    if half == 0 {
        return;
    }
    let mut rings: [(f32, f32); 4] = [(0.0, 0.0); 4];
    let ring_count = half.min(3);
    rings[0] = (0.0, sample.alphas[half]);
    for r in 0..ring_count {
        rings[r + 1] = (sample.offsets[half + r].abs(), sample.alphas[half + r]);
    }
    let total_rings = ring_count + 1;

    // Fan around the outward bisector direction (opposite the turn interior).
    let apex_dir = unit_vec(t_in.x - t_out.x, t_in.y - t_out.y).unwrap_or(t_in);
    let apex_angle = apex_dir.y.atan2(apex_dir.x);
    let start_angle = apex_angle - std::f32::consts::FRAC_PI_2;

    let base_vertex = buffers.vertices.len() as u32;
    let center_color = color::pack(rgb.scale_alpha(rings[0].1));
    buffers.vertices.push(SolidVertex2D {
        position: [sample.pos.x, sample.pos.y],
        color: center_color,
    });

    for &(radius, alpha) in rings.iter().take(total_rings).skip(1) {
        let packed = color::pack(rgb.scale_alpha(alpha));
        for step in 0..=CUSP_CAP_SEGMENTS {
            let theta =
                start_angle + std::f32::consts::PI * (step as f32 / CUSP_CAP_SEGMENTS as f32);
            let px = sample.pos.x + theta.cos() * radius;
            let py = sample.pos.y + theta.sin() * radius;
            buffers.vertices.push(SolidVertex2D {
                position: [px, py],
                color: packed,
            });
        }
    }

    let stride = (CUSP_CAP_SEGMENTS + 1) as u32;
    let ring1_base = base_vertex + 1;
    for step in 0..(CUSP_CAP_SEGMENTS as u32) {
        buffers
            .indices
            .extend_from_slice(&[base_vertex, ring1_base + step, ring1_base + step + 1]);
    }
    for ring_idx in 1..(total_rings - 1) {
        let inner = base_vertex + 1 + ((ring_idx - 1) as u32) * stride;
        let outer = base_vertex + 1 + (ring_idx as u32) * stride;
        for step in 0..(CUSP_CAP_SEGMENTS as u32) {
            let a = inner + step;
            let b = outer + step;
            let c = outer + step + 1;
            let d = inner + step + 1;
            buffers.indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

/// Convenience entry point for `prev-speed laser` benchmarking of the exact
/// production zero-tessellation GPU ribbon mesh builder (returns `(vertices, triangles)`).
pub fn benchmark_frame_mesh(
    trail_src: &[(Point, Instant)],
    wake_src: &[(Point, Instant)],
    cursor_pos: Point,
    now: Instant,
) -> (usize, usize) {
    let buffers = build_frame_mesh(
        trail_src,
        wake_src,
        Some(cursor_pos),
        true,
        true,
        LaserTrailDuration::Long.duration(),
        DEFAULT_COLOR,
        LaserSize::Medium,
        now,
    );
    (buffers.vertices.len(), buffers.indices.len() / 3)
}

/// Builds the single combined `Mesh::Solid` vertex/index buffer for one frame
/// (trail strip first, then orb wake strip on top) with zero CPU tessellation.
#[expect(
    clippy::too_many_arguments,
    reason = "The benchmark supplies independent trail, style and clock inputs"
)]
pub fn build_frame_mesh(
    trail_src: &[(Point, Instant)],
    wake_src: &[(Point, Instant)],
    cursor_pos: Option<Point>,
    dragging: bool,
    tail_enabled: bool,
    lifetime: Duration,
    rgb_bytes: [u8; 3],
    size: LaserSize,
    now: Instant,
) -> mesh::Indexed<SolidVertex2D> {
    build_strokes_mesh(
        std::iter::once(trail_src),
        wake_src,
        cursor_pos,
        dragging,
        tail_enabled,
        lifetime,
        rgb_bytes,
        size,
        now,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Draw each stroke separately with the same cursor, style and clock"
)]
pub(super) fn build_strokes_mesh<'a>(
    strokes: impl Iterator<Item = &'a [(Point, Instant)]>,
    wake_src: &[(Point, Instant)],
    cursor_pos: Option<Point>,
    dragging: bool,
    tail_enabled: bool,
    lifetime: Duration,
    rgb_bytes: [u8; 3],
    size: LaserSize,
    now: Instant,
) -> mesh::Indexed<SolidVertex2D> {
    let mut buffers = mesh::Indexed {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let core = core_color(rgb_bytes);
    let size_scale = size.scale();
    let lifetime_s = lifetime.as_secs_f32().max(0.05);

    // 1. Trail ribbon (6 vertices per sample: glow -> core -> glow).
    let mut strokes = strokes.filter(|_| tail_enabled).peekable();
    while let Some(trail_src) = strokes.next() {
        let mut raw: Vec<(Point, f32)> = trail_src
            .iter()
            .map(|&(pt, ts)| (pt, now.saturating_duration_since(ts).as_secs_f32()))
            .collect();
        if dragging
            && strokes.peek().is_none()
            && let Some(pos) = cursor_pos
        {
            match raw.last_mut() {
                // Align the tip without refreshing the timestamp of a stationary pointer.
                Some((last_pt, _)) if last_pt.distance(pos) < MIN_STEP => {
                    *last_pt = pos;
                }
                _ => raw.push((pos, 0.0)),
            }
        }
        // Interpolate across the cutoff before dropping expired samples.
        let first_alive = raw
            .iter()
            .position(|&(_, age)| (1.0 - age / lifetime_s).clamp(0.0, 1.0) > 0.005)
            .unwrap_or(raw.len());
        let active_raw = &raw[first_alive.saturating_sub(1)..];
        if active_raw.len() >= 2 {
            let dense = flatten_catmull_rom(active_raw);
            let total_len: f32 = dense.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
            let delta = (total_len / 1200.0).max(1.5);
            let resampled = resample_from_front(&dense, delta, None);
            let first_live = resampled
                .iter()
                .position(|&(_, age, _)| (1.0 - age / lifetime_s).clamp(0.0, 1.0) > 0.005)
                .unwrap_or(resampled.len());
            let live = &resampled[first_live..];
            if live.len() >= 2 {
                let profiles: Vec<Profile<6>> = live
                    .iter()
                    .map(|&(pos, age, _)| {
                        let l = (1.0 - age / lifetime_s).clamp(0.0, 1.0);
                        let c = TRAIL_CORE_HALF_W * size_scale * (0.24 + 0.76 * l);
                        let g = (TRAIL_GLOW_HALF_W * size_scale * (0.24 + 0.76 * l))
                            .max(c + 1.0 * size_scale.max(0.75));
                        let mid = (c + TRAIL_GLOW_GAP * size_scale.sqrt()).min(g - 0.15);
                        let a_c = TRAIL_CORE_ALPHA * l.powf(0.90);
                        let a_g = TRAIL_GLOW_ALPHA * l.powf(1.30);
                        Profile {
                            pos,
                            offsets: [-g, -mid, -c, c, mid, g],
                            alphas: [0.0, a_g, a_c, a_c, a_g, 0.0],
                        }
                    })
                    .collect();
                append_ribbon_mesh(&profiles, core, &mut buffers);
            }
        }
    }

    // 2. Moving translucent orb wake ribbon (4 vertices per sample).
    let wake_samples = build_wake_ribbon_scaled(wake_src, cursor_pos, now, size_scale);
    if wake_samples.len() >= 2 {
        let profiles: Vec<Profile<4>> = wake_samples
            .iter()
            .map(|s| Profile {
                pos: s.pos,
                offsets: [
                    -s.soft_half_width,
                    -s.body_half_width,
                    s.body_half_width,
                    s.soft_half_width,
                ],
                alphas: [0.0, s.body_alpha, s.body_alpha, 0.0],
            })
            .collect();
        append_ribbon_mesh(&profiles, core, &mut buffers);
    }

    buffers
}
