//! Compact, measured Contents rows. Only abbreviated titles need a tooltip.
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

const PAD: f32 = 5.;
const WRAP_AT: f32 = 182.;

fn indent(depth: usize) -> f32 {
    depth.min(5) as f32 * 7.
}

pub(super) fn list(
    window: &PdfWindow,
    viewer: &PdfViewer,
    width: f32,
    size: f32,
) -> Element<'static, Message> {
    let mut rows = Vec::new();
    let mut path = vec![];
    let nested = (viewer.info.outline.iter()).any(|item| !item.children.is_empty());
    let mut stack = vec![viewer.info.outline.iter().enumerate()];
    while let Some(level) = stack.last_mut() {
        let Some((index, item)) = level.next() else {
            stack.pop();
            path.pop();
            continue;
        };
        // A leaf lines up with titles that have a disclosure before them.
        // Flat outlines need no extra gutter.
        let inset = indent(path.len())
            + if (nested || !path.is_empty()) && item.children.is_empty() {
                18.
            } else {
                0.
            };
        path.push(index);
        let branch = !item.children.is_empty();
        let collapsed = branch && window.collapsed_outline.contains(&path);
        // Reserve the divider, scroll track, list padding and title insets.
        let available = width - 1. - 8. - PAD * 2. - 20.;
        let room = available - inset - if branch { 18. } else { 0. };
        let (title, clipped) =
            (window.contents_fits).fit(&item.title, room, size, available >= WRAP_AT);
        let target = match &item.target {
            Some(LinkTarget::Page { index, point }) => Some((*index, *point)),
            Some(LinkTarget::Uri(_)) | None => None,
        };
        let row = component::outline_row(
            title,
            inset,
            size,
            branch.then(|| (collapsed, Message::ToggleOutline(path.clone()))),
            target.is_some_and(|(page, _)| page == viewer.current),
            target.map(|(page, point)| Message::Viewer(PdfMessage::GoTo { page, point })),
        );
        rows.push(if clipped {
            component::tip(row, item.title.clone())
        } else {
            row
        });
        if branch && !collapsed {
            stack.push(item.children.iter().enumerate());
        } else {
            path.pop();
        }
    }
    column(rows).padding(PAD).width(Fill).into()
}

/// Titles already fitted at this panel width, so that opening or closing one
/// does not measure all the others again.
#[derive(Default)]
pub(super) struct Fits(RefCell<FitsAt>);

type FitsAt = ((u32, bool), HashMap<(String, u32), (String, bool)>);

impl Fits {
    fn fit(&self, title: &str, room: f32, size: f32, wrap: bool) -> (String, bool) {
        let (at, known) = &mut *self.0.borrow_mut();
        // A panel being dragged wider passes many widths.
        if *at != (size.to_bits(), wrap) || known.len() > 20_000 {
            *at = (size.to_bits(), wrap);
            known.clear();
        }
        known
            .entry((title.to_owned(), room.to_bits()))
            .or_insert_with(|| fit(title, room, size, wrap))
            .clone()
    }
}

pub(super) fn fit(title: &str, room: f32, size: f32, wrap: bool) -> (String, bool) {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = title.as_str();
    let measure = |s: &str| ui::font::measure_at(s, size, ui::Type::LabelLarge.font(false));
    let limit = if wrap && room >= 135. { 3 } else { 1 };
    let mut lines = Vec::new();
    for line in 1..=limit {
        if measure(rest) <= room {
            lines.push(rest);
            return (lines.join("\n"), false);
        }
        let ends: Vec<_> = rest
            .grapheme_indices(true)
            .map(|(i, g)| i + g.len())
            .collect();
        let last = line == limit;
        let count = ends.partition_point(|&i| {
            if last {
                measure(&format!("{}…", &rest[..i])) <= room
            } else {
                measure(&rest[..i]) <= room
            }
        });
        if count == 0 || last {
            let end = if count == 0 { 0 } else { ends[count - 1] };
            lines.push(rest[..end].trim_end());
            return (format!("{}…", lines.join("\n")), true);
        }
        let prefix = &rest[..ends[count - 1]];
        let end = if rest[prefix.len()..].starts_with(' ') {
            prefix.len()
        } else {
            prefix.rfind(' ').unwrap_or(prefix.len())
        };
        lines.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    unreachable!()
}

#[test]
fn compact_contents_wraps_only_when_there_is_room_and_keeps_graphemes_whole() {
    assert_eq!((indent(1), indent(200)), (7., 35.));
    let long = "How to read a spectrum and identify the most important peaks";
    let (single, clipped) = fit(long, 180., 13., false);
    assert!(clipped && single.ends_with('…') && !single.contains('\n'));
    let (normal, clipped) = fit(long, 210., 13., true);
    assert!(
        !clipped && (2..=3).contains(&normal.lines().count()),
        "{normal}"
    );
    assert_eq!(normal.replace('\n', " "), long);
    let (huge, clipped) = fit(&"e\u{301}".repeat(300), 220., 13., true);
    assert!(clipped && huge.lines().count() == 3);
    assert!(
        huge.trim_end_matches('…')
            .lines()
            .all(|s| s.ends_with('\u{301}'))
    );
}
