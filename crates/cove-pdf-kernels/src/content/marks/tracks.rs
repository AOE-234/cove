//! Where the lines of one path run, to tell whether some lie on top of each other. The path covers what is below
//! them once, but their shares would add up.
//!
//! Lines count as one lane if they have the same direction and are closer than they are wide. Two that are almost
//! that far apart may be missed, as lanes are not placed around each line.

use super::*;

#[derive(Clone, Copy)]
struct Track {
    key: u64,
    from: f64,
    to: f64,
}

#[derive(Default)]
pub struct Tracks(Vec<Track>);

const DIRECTIONS: f64 = 1021.7;

/// Of a line's width. An odd number, as coordinates tend to be round: none should be between two lanes.
const LANE: f64 = 0.893_472_1;

/// What two lines may share of the shorter one, as those that only touch may seem to.
const SLACK: f64 = 1e-3;

/// So many groups of lanes of a very long path are looked at side by side.
const LANES: usize = 16;

impl Tracks {
    /// A line that covers `area`.
    pub fn add(&mut self, a: Point, b: Point, area: f64) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        let (mut x, mut y) = (dx / length, dy / length);
        let near = |v: f64| (v * DIRECTIONS).round();
        if near(x) < 0.0 || near(x) == 0.0 && y < 0.0 {
            (x, y) = (-x, -y);
        }
        let lane = ((a.0 * y - a.1 * x) / (area / length * LANE)).round();
        if !lane.is_finite() {
            return;
        }
        let mix = |key: u64, v: f64| {
            let key = (key ^ (v as i64) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            key ^ key >> 32
        };
        let (s, t) = (a.0 * x + a.1 * y, b.0 * x + b.1 * y);
        self.0.push(Track {
            key: [near(x), near(y), lane].into_iter().fold(0, mix),
            from: s.min(t),
            to: s.max(t),
        });
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn are_apart(&mut self) -> bool {
        apart(&mut self.0)
    }

    /// The same for the parts of a path.
    pub fn all_apart(parts: &[Self]) -> bool {
        par::map(LANES, |i| {
            let own = parts.iter().flat_map(|t| &t.0);
            let mut own: Vec<_> = own
                .filter(|t| t.key as usize % LANES == i)
                .copied()
                .collect();
            apart(&mut own)
        })
        .into_iter()
        .all(|apart| apart)
    }
}

fn apart(tracks: &mut [Track]) -> bool {
    tracks.sort_unstable_by(|a, b| a.key.cmp(&b.key).then(a.from.total_cmp(&b.from)));
    let Some((mut last, rest)) = tracks.split_first() else {
        return true;
    };
    for track in rest {
        if track.key == last.key {
            let shared = last.to.min(track.to) - track.from;
            let shorter = (last.to - last.from).min(track.to - track.from);
            if shared > shorter * SLACK {
                return false;
            }
            if track.to < last.to {
                continue;
            }
        }
        last = track;
    }
    true
}
