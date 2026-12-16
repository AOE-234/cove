use super::*;
use iced::{Point, Rectangle, Size};
pub(crate) use prev_app::app::drag_preview::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_preview_is_sized_from_its_window_at_every_size() {
        let row = |w: f32| Rectangle::new(Point::new(0.0, 54.0), Size::new(w, 32.0));
        let sizes = [
            (420.0, 320.0),
            (420.0, 900.0),
            (640.0, 480.0),
            (756.0, 945.0),
            (900.0, 700.0),
            (1200.0, 800.0),
            (1512.0, 945.0),
            (1728.0, 1080.0),
            (2560.0, 1410.0),
        ];
        for (width, height) in sizes {
            let window = Size::new(width, height);
            for from_x in [0.0, width / 3.0, width] {
                let frame = preview_frame(window, Some(row(width)), from_x);
                let at = format!("{width}×{height}, pressed {from_x} in");
                assert!(
                    (MIN_WIDTH - 0.5..=MAX_WIDTH + 0.5).contains(&frame.size.width)
                        || frame.size.height >= MAX_HEIGHT - 0.5,
                    "{at}: {:?}",
                    frame.size
                );
                assert!(
                    frame.size.width <= MAX_WIDTH + 0.5 && frame.size.height <= MAX_HEIGHT + 0.5,
                    "{at}"
                );
                let (long, short) = (
                    frame.size.width.max(frame.size.height),
                    frame.size.width.min(frame.size.height),
                );
                assert!(
                    long >= MIN_WIDTH - 0.5 && short >= 100.0 && frame.size.width < width / 2.0,
                    "{at}"
                );
                let shape = width / (height - 32.0);
                assert!(
                    (frame.size.width / frame.size.height - shape).abs() < 0.01,
                    "{at}: stretched"
                );
                assert!(
                    (frame.anchor.x - from_x * frame.scale).abs() < 0.01
                        && (0.0..=frame.size.width).contains(&frame.anchor.x),
                    "{at}: {:?}",
                    frame.anchor
                );
                assert!((frame.anchor.y - tab_move::GRAB_TOP * frame.scale).abs() < 0.01);
                assert_eq!(frame.cut, Some((54.0, 32.0)));
            }
        }
        let whole = preview_frame(Size::new(900.0, 700.0), None, 100.0);
        assert!(
            whole.cut.is_none()
                && (whole.size.width / whole.size.height - 900.0 / 700.0).abs() < 0.01
        );
    }

    #[test]
    fn the_preview_picture_leaves_out_the_tab_row_and_rounds_its_corners() {
        let (width, height, density) = (1800u32, 1400u32, 2.0);
        let mut shot = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            let color = match y / 2 {
                0..54 => [40, 80, 200, 255],
                54..86 => [220, 30, 30, 255],
                _ => [250, 250, 250, 255],
            };
            for x in 0..width {
                let at = ((y * width + x) * 4) as usize;
                shot[at..at + 4].copy_from_slice(&color);
            }
        }
        let row = Rectangle::new(Point::new(0.0, 54.0), Size::new(900.0, 32.0));
        let frame = preview_frame(Size::new(900.0, 700.0), Some(row), 300.0);
        let picture = thumbnail(&shot, width, height, density, frame, [128, 128, 128, 96]).unwrap();
        let (w, h) = (picture.width, picture.height);
        assert_eq!(
            (w, h),
            (
                (frame.size.width * density).round() as u32,
                (frame.size.height * density).round() as u32
            )
        );
        let pixel = |x: u32, y: u32| -> [u8; 4] {
            let at = ((y * w + x) * 4) as usize;
            picture.rgba[at..at + 4].try_into().unwrap()
        };
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let [r, g, b, _] = pixel(x, y);
                assert!(!(r > 150 && g < 100 && b < 100), "tab row at {x},{y}");
            }
        }
        let [r, g, b, a] = pixel(w / 2, (10.0 * density) as u32);
        assert!(b > 150 && r < 100 && g < 120 && a == 255);
        let [r, g, b, a] = pixel(w / 2, h / 2);
        assert!(r > 240 && g > 240 && b > 240 && a == 255);
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(pixel(x, y)[3], 0, "corner {x},{y}");
        }
        assert_eq!((pixel(w / 2, 0)[3], pixel(0, h / 2)[3]), (255, 255));
        assert!(pixel(1, h / 2)[0] < pixel(20, h / 2)[0] - 20);
    }
}
