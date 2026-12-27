//! What the inspectors show: facts about a file, readable sizes and
//! dates, and the labeled sections they are drawn in.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{column, row};
use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
use iced::Element;
use iced::widget::{container, text};
use objc2::rc::Retained;
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString};

use crate::ui::{self, Type, component, style};

/// A labeled value in an inspector.
pub type Fact = (String, String);

/// Name, folder, size and modification time of `path`.
pub fn file_facts(path: &Path) -> Vec<Fact> {
    let mut facts = Vec::new();
    if let Some(name) = path.file_name() {
        facts.push((
            crate::fl!("app-fact-name"),
            name.to_string_lossy().into_owned(),
        ));
    }
    if let Some(folder) = path.parent() {
        facts.push((
            crate::fl!("app-fact-folder"),
            prev_store::paths::abbreviate_home(folder)
                .to_string_lossy()
                .into_owned(),
        ));
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        facts.push((crate::fl!("app-fact-size"), human_size(metadata.len())));
        if let Ok(modified) = metadata.modified() {
            facts.push((crate::fl!("app-fact-modified"), date_and_time(modified)));
        }
    }
    facts
}

/// Width of a fact's label column, and the gap before its value.
const FACT_LABEL_WIDTH: f32 = 104.0;
const FACT_GAP: f32 = 8.0;

/// `path` (a folder) as it fits by `fits`: whole when it can be; otherwise
/// its start (`~/Desktop`) and as many of its last folders as fit, with "…"
/// for those between; at worst cut in the middle. Never cut at its end.
pub fn fit_path(path: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(path) {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('/').collect();
    // "~/Library/…/prev-dev/signatures": keep the first two parts ("~" and
    // "Library", or "" and "Users" for a path from the root) and the last.
    let head = parts.len().min(2);
    if parts.len() > head + 1 {
        let start = parts[..head].join("/");
        for kept in (1..parts.len() - head).rev() {
            let candidate = format!("{start}/…/{}", parts[parts.len() - kept..].join("/"));
            if fits(&candidate) {
                return candidate;
            }
        }
        let first = parts[0];
        let last = parts[parts.len() - 1];
        let candidate = format!("{first}/…/{last}");
        if fits(&candidate) {
            return candidate;
        }
    }
    crate::ui::reading::fit_name(path, fits)
}

/// The File section of an information panel `width` points wide, with the
/// name and folder of `path` on one line each, shortened in the middle with
/// one "…" to fit, and the whole of either shown on hover. Size, date and
/// any `more` facts follow as in [`sections_view`].
pub fn file_facts_one_line<'a, Message: Clone + 'a>(
    heading: impl text::IntoFragment<'a>,
    path: &Path,
    width: f32,
    more: Vec<Fact>,
) -> Element<'a, Message> {
    let room = width - 2. * crate::ui::reading::document::SHEET_PAD - FACT_LABEL_WIDTH - FACT_GAP;
    let name_label = crate::fl!("app-fact-name");
    let folder_label = crate::fl!("app-fact-folder");
    let mut content = column![component::section(heading)].spacing(6);
    for (label, value) in file_facts(path).into_iter().chain(more) {
        let fits = |s: &str| ui::font::measure(s, Type::BodyMedium) <= room;
        let shown = if label == folder_label {
            Some(fit_path(&value, fits))
        } else if label == name_label {
            Some(crate::ui::reading::fit_name(&value, fits))
        } else {
            None
        };
        let value: Element<'a, Message> = match shown {
            Some(shown) => {
                let line = ui::aligned(
                    ui::styled(shown.clone(), Type::BodyMedium).wrapping(text::Wrapping::None),
                );
                if shown == value {
                    line
                } else {
                    crate::ui::reading::title_hover(line, value, 0.)
                }
            }
            None => wrapped(value),
        };
        content = content.push(fact_row(label, value));
    }
    content.into()
}

fn wrapped<'a, Message: 'a>(value: String) -> Element<'a, Message> {
    ui::aligned(ui::styled(value, Type::BodyMedium).wrapping(text::Wrapping::WordOrGlyph))
}

fn fact_row<'a, Message: 'a>(label: String, value: Element<'a, Message>) -> Element<'a, Message> {
    let to_value_baseline = iced::padding::top(3);
    row![
        container(ui::aligned_to(
            ui::styled(label, Type::BodySmall).style(style::on_surface_variant),
            FACT_LABEL_WIDTH,
        ))
        .padding(to_value_baseline),
        value,
    ]
    .spacing(FACT_GAP)
    .into()
}

/// Bytes as a short size, in Finder's units.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1000 {
        return crate::fl!("app-size-bytes", count = bytes);
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    for next in 0..4 {
        value /= 1000.0;
        unit = next;
        if value < 1000.0 {
            break;
        }
    }
    let size = if value < 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    match unit {
        0 => crate::fl!("app-size-kb", size = size),
        1 => crate::fl!("app-size-mb", size = size),
        2 => crate::fl!("app-size-gb", size = size),
        _ => crate::fl!("app-size-tb", size = size),
    }
}

/// The hour and minute, for [`written`]. Each region puts the parts that a
/// template like this one names in its own order.
pub const TIME: &str = "jmm";
pub const WEEKDAY: &str = "EEEE";
pub const DAY: &str = "MMMd";
pub const DAY_AND_YEAR: &str = "yMMMd";
const NARROW_SPACE: char = '\u{202f}';

/// `time` as this Mac's region writes what `template` names. Each style is
/// kept, as making one takes longer than writing a whole list of dates.
pub fn written(time: impl Into<SystemTime>, template: &'static str) -> String {
    written_in(
        time.into(),
        template,
        &NSLocale::autoupdatingCurrentLocale(),
    )
}

fn written_in(time: SystemTime, template: &'static str, region: &NSLocale) -> String {
    type RegionalStyle = (Retained<NSString>, Retained<NSDateFormatter>);
    thread_local! {
        static STYLES: RefCell<HashMap<&'static str, RegionalStyle>> = RefCell::default();
    }
    STYLES.with_borrow_mut(|styles| {
        let locale = region.localeIdentifier();
        if let Some((saved, style)) = styles.get(template)
            && *saved == locale
        {
            return in_style(style, time);
        }
        let style = date_style(template, region);
        let text = in_style(&style, time);
        styles.insert(template, (locale, style));
        text
    })
}

/// Short enough for one line of an inspector.
pub fn date_and_time(time: impl Into<SystemTime>) -> String {
    let time = time.into();
    format!("{}, {}", written(time, DAY_AND_YEAR), written(time, TIME))
}

fn date_style(template: &str, region: &NSLocale) -> Retained<NSDateFormatter> {
    let style = NSDateFormatter::new();
    style.setLocale(Some(region));
    style.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
    style
}

fn in_style(style: &NSDateFormatter, time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    };
    style
        .stringFromDate(&NSDate::dateWithTimeIntervalSince1970(seconds))
        .to_string()
        .replace(NARROW_SPACE, " ")
}

/// A page's size, given in points, in the units of this Mac's region first.
pub fn page_size(width: f32, height: f32) -> String {
    size_in(width, height, NSLocale::currentLocale().usesMetricSystem())
}

fn size_in(width: f32, height: f32, metric: bool) -> String {
    let inches = |points: f32| {
        let text = format!("{:.2}", points / 72.0);
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let millimetres = |points: f32| format!("{:.0}", points / 72.0 * 25.4);
    let (width_in, height_in) = (inches(width), inches(height));
    let (width_mm, height_mm) = (millimetres(width), millimetres(height));
    let both = if metric {
        crate::fl!(
            "pdf-inspector-page-size-value",
            width_mm = width_mm,
            height_mm = height_mm,
            width_in = width_in,
            height_in = height_in
        )
    } else {
        crate::fl!(
            "pdf-inspector-page-size-value-inches",
            width_mm = width_mm,
            height_mm = height_mm,
            width_in = width_in,
            height_in = height_in
        )
    };
    // The size in brackets wraps as one piece, never in the middle.
    match both.find('(') {
        Some(at) => format!("{}{}", &both[..at], both[at..].replace(' ', "\u{a0}")),
        None => both,
    }
}

/// When a photo was taken, `YYYY-MM-DD HH:MM:SS` where it was, as a readable
/// date and time. Other text is shown as it is.
pub fn photo_date(raw: &str) -> String {
    NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S")
        .ok()
        .and_then(|taken| Local.from_local_datetime(&taken).earliest())
        .map_or_else(|| raw.to_owned(), date_and_time)
}

/// A PDF date, `D:YYYYMMDDHHmmSSOHH'mm'` with everything after the year
/// optional, as a readable local time. Other text is shown as it is.
pub fn pdf_date(raw: &str) -> String {
    let text = raw.trim().trim_start_matches("D:");
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    let part = |range: std::ops::Range<usize>, default: u32| {
        digits
            .get(range)
            .and_then(|part| part.parse().ok())
            .unwrap_or(default)
    };
    let Some(year) = digits.get(0..4).and_then(|year| year.parse::<i32>().ok()) else {
        return raw.to_owned();
    };
    let Some(date) = NaiveDate::from_ymd_opt(year, part(4..6, 1), part(6..8, 1)) else {
        return raw.to_owned();
    };
    let Some(naive) = date.and_hms_opt(part(8..10, 0), part(10..12, 0), part(12..14, 0)) else {
        return raw.to_owned();
    };
    // The zone: Z, or +HH'mm' / -HH'mm'; local time when absent.
    let zone = &text[digits.len()..];
    let offset = match zone.chars().next() {
        Some('Z') => Some(0),
        Some(sign @ ('+' | '-')) => {
            let numbers: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let hours: i32 = numbers.get(0..2).and_then(|h| h.parse().ok()).unwrap_or(0);
            let minutes: i32 = numbers.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
            let seconds = hours * 3600 + minutes * 60;
            Some(if sign == '-' { -seconds } else { seconds })
        }
        _ => None,
    };
    let when = |naive: NaiveDateTime| match offset
        .and_then(chrono::FixedOffset::east_opt)
        .and_then(|zone| zone.from_local_datetime(&naive).single())
    {
        Some(time) => Some(date_and_time(time)),
        None => Local
            .from_local_datetime(&naive)
            .earliest()
            .map(date_and_time),
    };
    when(naive).unwrap_or_else(|| raw.to_owned())
}

/// Sections of facts, as the inspectors show them: a heading, then each
/// label beside its value. Empty values are left out.
pub fn sections_view<'a, Message: Clone + 'a>(
    sections: Vec<(impl text::IntoFragment<'a>, Vec<Fact>)>,
) -> Element<'a, Message> {
    let mut content = column![].spacing(6);
    for (heading, facts) in sections {
        let facts: Vec<Fact> = facts
            .into_iter()
            .filter(|(_, value)| !value.trim().is_empty())
            .collect();
        if facts.is_empty() {
            continue;
        }
        content = content.push(component::section(heading));
        for (label, value) in facts {
            content = content.push(fact_row(label, wrapped(value)));
        }
    }
    content.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(human_size(512), "512 bytes");
        assert_eq!(human_size(1_500), "1.5 KB");
        assert_eq!(human_size(73_332), "73 KB");
        assert_eq!(human_size(25_965_009), "26 MB");
    }

    #[test]
    fn pdf_dates_in_the_repeated_hour_use_the_earlier_instant() {
        let raw = "D:20261101013000";
        let candidates = Local.with_ymd_and_hms(2026, 11, 1, 1, 30, 0);
        if let chrono::LocalResult::Ambiguous(first, _) = candidates {
            assert_eq!(pdf_date(raw), date_and_time(first));
        }
    }

    #[test]
    fn dates_follow_region_changes_on_the_same_thread() {
        let time = chrono::Utc
            .with_ymd_and_hms(2026, 12, 4, 12, 0, 0)
            .unwrap()
            .into();
        for (locale, date) in [("en_US", "Dec 4, 2026"), ("en_GB", "4 Dec 2026")] {
            let region = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
            assert_eq!(written_in(time, DAY_AND_YEAR, &region), date);
        }
    }

    #[test]
    fn pdf_dates_become_readable() {
        let at = |hour| {
            let time = chrono::Utc.with_ymd_and_hms(2024, 3, 15, hour, 30, 0);
            date_and_time(time.unwrap())
        };
        assert_eq!(pdf_date("D:20240315143000Z"), at(14));
        assert_eq!(pdf_date("D:20240315143000+02'00'"), at(12));
        assert!(pdf_date("D:2024").contains("2024"));
        assert_eq!(pdf_date("sometime"), "sometime");
    }

    #[test]
    fn dates_and_page_sizes_read_as_the_macs_region_writes_them() {
        let taken = NaiveDate::from_ymd_opt(2026, 12, 4)
            .and_then(|day| day.and_hms_opt(14, 5, 0))
            .and_then(|time| Local.from_local_datetime(&time).single())
            .unwrap();
        let shown = |region: &str, template| {
            let region = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(region));
            in_style(&date_style(template, &region), taken.into())
        };
        for (template, wanted) in [
            (TIME, "2:05 PM"),
            (WEEKDAY, "Friday"),
            (DAY, "Dec 4"),
            (DAY_AND_YEAR, "Dec 4, 2026"),
        ] {
            assert_eq!(shown("en_US", template), wanted);
        }
        assert_eq!(shown("en_GB", DAY_AND_YEAR), "4 Dec 2026");
        assert_eq!(photo_date("2026-12-04 14:05:00"), date_and_time(taken));
        assert_eq!(photo_date("unknown"), "unknown");

        let direction_marks = ['\u{2068}', '\u{2069}'];
        let size = |metric| size_in(612., 792., metric).replace(direction_marks, "");
        assert_eq!(size(false), "8.5 × 11 in (216\u{a0}×\u{a0}279\u{a0}mm)");
        assert_eq!(size(true), "216 × 279 mm (8.5\u{a0}×\u{a0}11\u{a0}in)");
    }
}
