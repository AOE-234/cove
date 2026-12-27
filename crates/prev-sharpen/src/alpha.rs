//! Pictures that are partly see-through: color and coverage are restored
//! apart, so a faint edge is never mixed with the color of the paper.
use crate::{Choice, Settings, restore};
use std::sync::atomic::AtomicBool;

/// The color of a transparent pixel is undefined. Extend nearby visible
/// colors under the clip so that no filter can pull a black or white fringe
/// into a colored outline. Never sample a pixel we wrote.
pub fn extend_colors(rgb: &mut [[u8; 3]], alpha: &[u8], w: usize) {
    if w == 0 {
        return;
    }
    let h = alpha.len() / w;
    for (i, &a) in alpha.iter().enumerate() {
        if a != 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let mut sum = [0u32; 3];
        let mut weight = 0;
        for row in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for col in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = row * w + col;
                let k = u32::from(alpha[j]) * if row == y || col == x { 2 } else { 1 };
                for (s, c) in sum.iter_mut().zip(rgb[j]) {
                    *s += k * u32::from(c);
                }
                weight += k;
            }
        }
        if weight > 0 {
            rgb[i] = sum.map(|s| ((s + weight / 2) / weight) as u8);
        }
    }
}

/// [`restore`] for rows of red, green, blue and coverage.
pub fn restore_rgba(
    input: &[u8],
    w: usize,
    scale: usize,
    settings: Settings,
    stop: &AtomicBool,
) -> Option<Vec<u8>> {
    let pixels = input.as_chunks::<4>().0;
    let mut color: Vec<[u8; 3]> = pixels.iter().map(|&[r, g, b, _]| [r, g, b]).collect();
    let coverage = if pixels.iter().all(|p| p[3] == 255) {
        None
    } else {
        let alpha: Vec<u8> = pixels.iter().map(|p| p[3]).collect();
        extend_colors(&mut color, &alpha, w);
        // Coverage holds shapes, whatever the picture is of.
        let settings = Settings {
            rescue: Choice::Off,
            ..settings
        };
        Some(restore::<1>(&alpha, w, scale, settings, stop)?)
    };
    let color = restore::<3>(color.as_flattened(), w, scale, settings, stop)?;
    let mut out = Vec::with_capacity(color.len() / 3 * 4);
    for (i, &[r, g, b]) in color.as_chunks::<3>().0.iter().enumerate() {
        out.extend([r, g, b, coverage.as_ref().map_or(255, |c| c[i])]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_with_no_width_or_size_stays_empty() {
        let mut color = [[7; 3]];
        extend_colors(&mut color, &[0], 0);
        assert_eq!(color, [[7; 3]]);
        let stop = AtomicBool::new(false);
        let settings = Settings::default();
        for (pixels, w, scale) in [
            (&[][..], 0, 1),
            (&[], 4, 1),
            (&[9; 4], 0, 1),
            (&[9; 4], 1, 0),
        ] {
            assert_eq!(
                restore_rgba(pixels, w, scale, settings, &stop),
                Some(vec![])
            );
        }
    }
}
