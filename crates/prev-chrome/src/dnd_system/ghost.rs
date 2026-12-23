//! The stack of paper that follows the pointer while pages are dragged. Sizes
//! are pixels, two to the point.

use prev_windows::drag::Picture;
use tiny_skia::{
    FillRule, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Rect, Stroke,
    Transform,
};

use crate::dnd::Icon;

/// How solid the stack is while it is carried, of 255.
const CARRIED: u8 = 220;

struct Stack {
    pixels: Pixmap,
    front: (f32, f32),
}

fn paint(color: iced::Color) -> Paint<'static> {
    let mut paint = Paint::default();
    let color = tiny_skia::Color::from_rgba(
        color.r.clamp(0., 1.),
        color.g.clamp(0., 1.),
        color.b.clamp(0., 1.),
        color.a.clamp(0., 1.),
    );
    paint.set_color(color.unwrap_or(tiny_skia::Color::TRANSPARENT));
    paint
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let radius = radius.min(width / 2.).min(height / 2.);
    // How far a curve's handles reach to follow a circle.
    let reach = radius * 0.5523;
    let (right, bottom) = (x + width, y + height);
    let mut path = PathBuilder::new();
    path.move_to(x + radius, y);
    path.line_to(right - radius, y);
    path.cubic_to(
        right - radius + reach,
        y,
        right,
        y + radius - reach,
        right,
        y + radius,
    );
    path.line_to(right, bottom - radius);
    path.cubic_to(
        right,
        bottom - radius + reach,
        right - radius + reach,
        bottom,
        right - radius,
        bottom,
    );
    path.line_to(x + radius, bottom);
    path.cubic_to(
        x + radius - reach,
        bottom,
        x,
        bottom - radius + reach,
        x,
        bottom - radius,
    );
    path.line_to(x, y + radius);
    path.cubic_to(x, y + radius - reach, x + radius - reach, y, x + radius, y);
    path.close();
    path.finish()
}

/// Text in the middle of a box.
fn centered(
    canvas: &mut Pixmap,
    text: &str,
    size: u32,
    weight: i32,
    ink: iced::Color,
    (x, y, width, height): (f32, f32, f32, f32),
) {
    let Some(mask) = prev_windows::text::mask(text, size, weight) else {
        return;
    };
    let Some(mut drawn) = Pixmap::new(mask.width as u32, mask.height as u32) else {
        return;
    };
    for (pixel, alpha) in drawn.pixels_mut().iter_mut().zip(&mask.alpha) {
        let a = f32::from(*alpha) / 255. * ink.a;
        *pixel = tiny_skia::ColorU8::from_rgba(
            (ink.r * 255.) as u8,
            (ink.g * 255.) as u8,
            (ink.b * 255.) as u8,
            (a * 255.) as u8,
        )
        .premultiply();
    }
    canvas.draw_pixmap(
        (x + (width - mask.width as f32) / 2.).round() as i32,
        (y + (height - mask.height as f32) / 2.).round() as i32,
        drawn.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

/// Softens a shadow: three passes of an average come close to the bell
/// curve a real blur has.
fn soften(pixels: &mut [u8], width: usize, height: usize, blur: f32) {
    let reach = (blur / 2.).round() as usize;
    if reach == 0 {
        return;
    }
    let mut line = Vec::new();
    let mut pass = |start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|at| u32::from(pixels[start + at * step])));
        let mut sum: u32 = line[..reach.min(count)].iter().sum();
        for at in 0..count {
            sum += line.get(at + reach).copied().unwrap_or(0);
            if at > reach {
                sum -= line[at - reach - 1];
            }
            pixels[start + at * step] = (sum / (2 * reach as u32 + 1)) as u8;
        }
    };
    for _ in 0..3 {
        (0..height).for_each(|row| pass(row * width, 1, width));
        (0..width).for_each(|column| pass(column, width, height));
    }
}

fn shadow(canvas: &mut Pixmap, path: &Path, color: iced::Color, blur: f32) {
    let (width, height) = (canvas.width(), canvas.height());
    let Some(mut mask) = Mask::new(width, height) else {
        return;
    };
    mask.fill_path(
        path,
        FillRule::Winding,
        true,
        Transform::from_translate(0., 12.),
    );
    soften(mask.data_mut(), width as usize, height as usize, blur);
    if let Some(all) = Rect::from_xywh(0., 0., width as f32, height as f32) {
        canvas.fill_rect(all, &paint(color), Transform::identity(), Some(&mask));
    }
}

fn stack(icon: &Icon) -> Option<Stack> {
    let page = icon.page.as_ref()?;
    let palette = page.colors;
    let count = icon.count.map(|count| count.to_string());
    let pill = count.as_ref().map_or(0., |text| {
        let width = prev_windows::text::mask(text, 23, prev_windows::text::SEMIBOLD)
            .map_or(0, |mask| mask.width);
        (width as f32 + 24.).max(40.)
    });
    let backs = icon.count.unwrap_or(1).saturating_sub(1).min(2);
    let (width, height) = (icon.width as f32, icon.height as f32);
    let (x, y) = (40., 52. + 8. * backs as f32);
    let across = (x + width + 40. + (10. * backs as f32).max(4. + pill / 2.)).ceil();
    // Room below for the shadow, which falls downwards.
    let down = (y + height + if count.is_some() { 25. } else { 2. }).ceil();
    let mut canvas = Pixmap::new(across as u32, down as u32)?;
    let plain = Transform::identity();
    let preview = (!icon.rgba.is_empty()).then(|| {
        let mut pixels = icon.rgba.clone();
        for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
            for channel in [r, g, b] {
                *channel = ((u16::from(*channel) * u16::from(*a)) / 255) as u8;
            }
        }
        pixels
    });
    for card in (0..=backs).rev() {
        let (left, top) = (x + 10. * card as f32, y - 8. * card as f32);
        let path = rounded(left, top, width, height, 12.)?;
        if card == backs {
            shadow(&mut canvas, &path, palette.shadow, palette.blur * 2.);
        }
        let fill = if card == 0 && preview.is_some() {
            iced::Color::WHITE
        } else {
            palette.back
        };
        canvas.fill_path(&path, &paint(fill), FillRule::Winding, plain, None);
        if card == 0 {
            if let Some(picture) = &preview
                && let Some(picture) = PixmapRef::from_bytes(picture, icon.width, icon.height)
            {
                let mut inside = Mask::new(canvas.width(), canvas.height())?;
                inside.fill_path(&path, FillRule::Winding, true, plain);
                canvas.draw_pixmap(
                    left as i32,
                    top as i32,
                    picture,
                    &PixmapPaint::default(),
                    plain,
                    Some(&inside),
                );
            } else if let Some(label) = &page.label {
                let whole = (left, top, width, height);
                centered(&mut canvas, label, 22, 400, page.hint, whole);
            }
        }
        let edge = Stroke {
            width: 2.,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, &paint(palette.border), &edge, plain, None);
    }
    if let Some(count) = count {
        let place = (x + width + 4. - pill / 2., y + height + 4. - 20., pill, 40.);
        let path = rounded(place.0, place.1, place.2, place.3, 20.)?;
        canvas.fill_path(
            &path,
            &paint(palette.accent),
            FillRule::Winding,
            plain,
            None,
        );
        let ring = Stroke {
            width: 3.,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, &paint(palette.ring), &ring, plain, None);
        centered(
            &mut canvas,
            &count,
            23,
            prev_windows::text::SEMIBOLD,
            palette.count,
            place,
        );
    }
    Some(Stack {
        pixels: canvas,
        front: (x, y),
    })
}

fn undimmed(pixels: &Pixmap) -> Vec<u8> {
    pixels
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect()
}

/// The stack under the pointer, a little see-through, at the size the main
/// screen shows things.
pub(super) fn carried(icon: &Icon) -> Option<Picture> {
    let stack = stack(icon)?;
    let held = (
        stack.front.0 + icon.width as f32 / 2.,
        stack.front.1 + icon.height as f32 * 0.6,
    );
    let scale = prev_windows::display::main_scale() as f32 / 2.;
    let size = |pixels: u32| ((pixels as f32 * scale).ceil() as u32).max(1);
    let mut shown = Pixmap::new(size(stack.pixels.width()), size(stack.pixels.height()))?;
    let smooth = PixmapPaint {
        opacity: f32::from(CARRIED) / 255.,
        quality: tiny_skia::FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    let smaller = Transform::from_scale(scale, scale);
    shown.draw_pixmap(0, 0, stack.pixels.as_ref(), &smooth, smaller, None);
    Some(Picture {
        width: shown.width(),
        height: shown.height(),
        rgba: undimmed(&shown),
        held_at: ((held.0 * scale) as i32, (held.1 * scale) as i32),
    })
}

/// The in-window stack is made once per preview and theme, then drawn
/// as one translucent image so overlapping cards keep the same opacity.
pub struct GhostBitmap {
    pub handle: iced::widget::image::Handle,
    pub size: iced::Size,
    pub front_origin: iced::Vector,
}

pub fn ghost_bitmap(icon: &Icon) -> Option<GhostBitmap> {
    let stack = stack(icon)?;
    let (width, height) = (stack.pixels.width(), stack.pixels.height());
    Some(GhostBitmap {
        handle: iced::widget::image::Handle::from_rgba(width, height, undimmed(&stack.pixels)),
        size: iced::Size::new(width as f32 / 2., height as f32 / 2.),
        front_origin: iced::Vector::new(stack.front.0 / 2., stack.front.1 / 2.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_softened_shadow_keeps_its_middle_and_fades_at_its_edge() {
        let (width, height) = (41, 41);
        let mut pixels = vec![0u8; width * height];
        for y in 8..33 {
            pixels[y * width + 8..y * width + 33].fill(240);
        }
        soften(&mut pixels, width, height, 4.);
        assert!(pixels[20 * width + 20] > 230);
        let edge = pixels[20 * width + 8];
        assert!((60..180).contains(&edge), "{edge}");
        assert_eq!(pixels[0], 0);
    }
}
