use crate::annotations::poppler_render;
use crate::beside_redactions::rewritten;
use crate::harness::{open_handle, page_edit, save_handle};
use crate::redaction_leftovers::{PAGE, document, form, one_page, picture, redacted, stream};
use prev_pdf::engine::{Engine, PageDisplay};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::PageEdit;
use std::sync::Arc;

const CORNER: Rect = Rect::new(2., 2., 8., 8.);
const FONTS: &str = "/Font << /F1 @font@ /F2 @font@ >>";

const DRAWN: &str = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
/FirstChar 97 /LastChar 98 /Widths [1 1] /CharProcs << /a @a@ /b @b@ >> \
/Encoding << /Type /Encoding /Differences [97 /a /b] >> >>";

fn open(bytes: &[u8]) -> Arc<dyn PageDisplay> {
    MupdfEngine.open_bytes(bytes).unwrap().display(0).unwrap()
}

fn letters(page: &Arc<dyn PageDisplay>, mark: Rect) -> Vec<(char, Rect)> {
    let text = page.text().unwrap();
    let letters = text.lines.iter().flat_map(|line| &line.chars);
    letters
        .map(|letter| (letter.character, letter.quad.bounds()))
        .filter(|(letter, at)| {
            let (x, y) = ((at.x0 + at.x1) / 2., (at.y0 + at.y1) / 2.);
            let under = (mark.x0..mark.x1).contains(&x) && (mark.y0..mark.y1).contains(&y);
            !letter.is_whitespace() && !under
        })
        .collect()
}

fn dots(page: &Arc<dyn PageDisplay>) -> Vec<[u8; 3]> {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 300,
        height: 300,
    };
    let dots = page.render(1., area).unwrap().pixels;
    let dots = dots.as_chunks::<4>().0.iter();
    dots.map(|[r, g, b, _]| [*r, *g, *b]).collect()
}

fn in_poppler(bytes: &[u8]) -> Vec<[u8; 3]> {
    poppler_render(bytes).pixels.as_chunks().0.to_vec()
}

fn same_dots(old: &[[u8; 3]], new: &[[u8; 3]], mark: Rect) -> bool {
    assert_eq!((old.len(), new.len()), (300 * 300, 300 * 300));
    std::iter::zip(old, new)
        .enumerate()
        .all(|(at, (old, new))| {
            let (x, y) = ((at % 300) as f32, (at / 300) as f32);
            let near = x + 2. > mark.x0 && x - 1. < mark.x1 && y + 2. > mark.y0 && y - 1. < mark.y1;
            near || std::iter::zip(old, new).all(|(old, new)| old.abs_diff(*new) < 48)
        })
}

fn with_form(content: &str, list: &str, drawn: &str) -> Vec<u8> {
    let resources = format!("{FONTS} /XObject << /Fm @form@ >>");
    let page = format!("<< {PAGE} /Contents @content@ /Resources << {resources} >> >>");
    let other = "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>";
    let parts = [
        ("page", page),
        ("content", stream("", content)),
        ("form", form(list, drawn)),
        ("other", other.into()),
    ];
    document("", "/Kids [@page@] /Count 1", &parts)
}

/// Poppler sets letters on quarters of a dot, so that a width given with four
/// digits can turn some of them: what a neighboring dot had counts as the same.
fn in_reach(old: &[[u8; 3]]) -> impl Fn(usize, usize, u8) -> u8 + '_ {
    move |at, color, new| {
        let (x, y) = (at % 300, at / 300);
        let rows = y.saturating_sub(1)..(y + 2).min(300);
        let dots = rows.flat_map(|y| (x.saturating_sub(1)..(x + 2).min(300)).map(move |x| (x, y)));
        let (low, high) = dots
            .map(|(x, y)| old[y * 300 + x][color])
            .fold((u8::MAX, 0), |(low, high), dot| {
                (low.min(dot), high.max(dot))
            });
        new.clamp(low, high)
    }
}

/// Marks `word`, or a corner without anything, and expects all else to stay in
/// Cove and in Poppler.
#[track_caller]
pub(crate) fn all_else_stays(bytes: &[u8], word: Option<&str>) {
    let before = open(bytes);
    let mark = word.map_or(CORNER, |word| {
        before.search(word).unwrap()[0].quads[0].bounds()
    });
    let saved = rewritten(bytes, &[mark]);
    let after = open(&saved);
    let (old, new) = (letters(&before, mark), letters(&after, mark));
    assert_eq!(old.len(), new.len());
    for (letter, at) in old {
        let stays = new.iter().any(|(other, to)| {
            letter == *other && (at.x0 - to.x0).abs() < 0.1 && (at.y0 - to.y0).abs() < 0.1
        });
        assert!(stays, "{letter} at {at:?} moved");
    }
    looks_the_same_beside(bytes, &saved, mark);
}

/// In Cove and in Poppler.
#[track_caller]
pub(crate) fn looks_the_same_beside(bytes: &[u8], saved: &[u8], mark: Rect) {
    let (before, after) = (open(bytes), open(saved));
    assert!(same_dots(&dots(&before), &dots(&after), mark), "in Cove");
    let (old, new) = (in_poppler(bytes), in_poppler(saved));
    let nearest = in_reach(&old);
    let near: Vec<_> = (new.iter().enumerate())
        .map(|(at, dot)| [0, 1, 2].map(|color| nearest(at, color, dot[color])))
        .collect();
    assert!(same_dots(&near, &new, mark), "in Poppler");
}

#[test]
fn text_after_a_redaction_stays_though_its_size_or_width_changes() {
    let name = "BT /F1 24 Tf 20 200 Td (NAME) Tj";
    let block = "q 1 0 0 1 20 100 cm BT /F1 10 Tf (block) Tj ET Q";
    for content in [
        "BT /F1 10 Tf 20 200 Td (NAME) Tj /F1 24 Tf ( section 2) Tj ET",
        &format!("{name} /F1 10 Tf ( section 2) Tj ET"),
        &format!("{name} 50 Tz ( section 2) Tj ET"),
        &format!("{name} /F1 10 Tf [( sec) -300 (tion 2)] TJ ET"),
        "BT /F1 24 Tf 20 200 Td [(Dear )-10(NAME)] TJ /F1 10 Tf ( and) Tj 0 -30 Td (next) Tj ET",
        "BT /F1 24 Tf 80 Tz 3 Tw 2 Tc 20 200 Td (a NAME b) Tj /F1 10 Tf 90 Tz ( c) Tj ET",
        &format!("{name} ET {block}"),
    ] {
        all_else_stays(&one_page(FONTS, content), Some("NAME"));
    }
    let number = "BT /F1 24 Tf 20 200 Td [(Name)-2000] TJ /F1 8 Tf (after) Tj ET";
    all_else_stays(&one_page(FONTS, number), None);
}

#[test]
fn text_with_the_font_of_a_graphics_state_stays() {
    let state = "/ExtGState << /G << /Type /ExtGState /Font [@font@ 18] /LW 2 >> >>";
    let shown = "BT 20 200 Td (keep these) Tj ET";
    let line = "20 150 m 200 150 l S";
    for content in [
        &format!("/G gs {shown}"),
        &format!("BT /F1 14 Tf 20 100 Td (Top) Tj ET q /G gs {shown} Q BT 20 60 Td (low) Tj ET"),
        &format!("/G gs /F1 9 Tf {shown}"),
        &format!("/F1 9 Tf 2 Tc /G gs {shown} /F1 9 Tf BT 20 60 Td (low) Tj ET"),
        &format!("6 w {line} /G gs {line} 6 w 20 50 m 200 50 l S {shown}"),
    ] {
        let page = one_page(&format!("{FONTS} {state}"), content);
        let once = rewritten(&page, &[CORNER]);
        all_else_stays(&page, None);
        all_else_stays(&once, None);
    }
}

#[test]
fn a_form_keeps_the_font_and_lines_of_the_page() {
    let line = "20 150 m 200 150 l S";
    let hello = "BT 20 200 Td (hello NAME) Tj ET";
    let own = "/Resources << /Font << /F1 @other@ >> >>";
    for (before, list, content) in [
        (
            "BT /F1 12 Tf ET 5 w",
            "/Resources << >>",
            format!("{hello} 1 w {line}"),
        ),
        ("/F1 12 Tf 8 w", "", format!("{hello} 1 w {line}")),
        ("/F1 12 Tf 3 Tr 2 Tc", own, format!("0 Tr 0 Tc {hello}")),
        (
            "/F1 12 Tf",
            own,
            format!("q /F1 20 Tf BT 20 100 Td (big) Tj ET Q {hello}"),
        ),
        (
            "/F1 12 Tf",
            own,
            "BT 20 200 Td [(hello ) -500 (NAME  ) 300 (more)] TJ ET".to_owned(),
        ),
    ] {
        let after = "BT /F2 9 Tf 0 Tr 20 40 Td (low) Tj ET 20 30 m 90 30 l S";
        let page = with_form(&format!("{before} /Fm Do {after}"), list, &content);
        all_else_stays(&page, None);
        all_else_stays(&page, Some("NAME"));
    }
}

#[test]
fn text_after_a_restore_too_many_stays() {
    let text = "BT /F1 7 Tf 20 100 Td (after) Tj ET";
    let bar = "10 20 30 10 re f";
    for content in [
        format!("q 1 0 0 rg {bar} Q Q 80 20 30 10 re f {text}"),
        format!("2 0 0 2 0 0 cm 1 0 0 rg {bar} Q 60 20 30 10 re f {text}"),
        format!("1 0 0 rg {bar} Q 2 0 0 2 0 0 cm 0 0 1 rg 50 20 30 10 re f Q {bar} {text}"),
        "BT /F1 7 Tf 20 100 Td (one) Tj Q ( two) Tj ET".into(),
    ] {
        all_else_stays(&one_page(FONTS, &content), None);
        let page = with_form("/Fm Do", &format!("/Resources << {FONTS} >>"), &content);
        all_else_stays(&page, None);
    }
}

#[test]
fn text_outside_of_a_text_block_stays() {
    for content in [
        "/F1 12 Tf 20 200 Td [(NAME)-100(Rest)-200(50)] TJ",
        "/F1 1 Tf 9 0 0 9 20 100 Tm [(NAME )] TJ q 1 0 0 1 5 5 cm Q 9 0 0 9 20 60 Tm (two) Tj",
        "BT /F1 12 Tf 20 200 Td (NAME) Tj ET ( after) Tj 0 -30 Td (low) Tj ( end) Tj",
        "BT /F1 12 Tf 14 TL 20 200 Td (NAME) Tj q 1 0 0 rg Q ( b) Tj T* (c) Tj ET",
        "/F1 12 Tf 14 TL 20 200 Td (NAME) Tj (b) ' 2 1 (c) \" BT 20 60 Td (d) Tj ET",
    ] {
        all_else_stays(&one_page(FONTS, content), None);
        all_else_stays(&one_page(FONTS, content), Some("NAME"));
    }
}

#[test]
fn a_mark_with_numbers_missing_redacts_only_its_whole_lines() {
    let text =
        "BT /F1 12 Tf 20 20 Td (one) Tj 0 40 Td (two) Tj 0 140 Td (NAME) Tj 60 0 Td (last) Tj ET";
    let more = "20 215 60 215 20 195 60 195 150 100 160 90";
    for (corners, rect) in [
        ("20 215 60 195", "20 195 60 215"),
        (more, "20 195 60 215"),
        ("", "20 195 60 215"),
    ] {
        let mark = format!(
            "/Annots [<< /Type /Annot /Subtype /Redact /Rect [{rect}] /QuadPoints [{corners}] >>]"
        );
        let content = ("content", stream("", text));
        let page = format!("<< {PAGE} /Contents @content@ /Resources << {FONTS} >> {mark} >>");
        let bytes = document("", "/Kids [@page@] /Count 1", &[("page", page), content]);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "marked.pdf", &bytes);
        page_edit(&handle, PageEdit::ApplyRedactions);
        save_handle(&handle, &path);
        let after = open(&std::fs::read(&path).unwrap());
        let text: String = letters(&after, CORNER).iter().map(|(c, _)| *c).collect();
        let mut text: Vec<_> = text.chars().collect();
        text.sort_unstable();
        let mut left: Vec<_> = "onetwolast".chars().collect();
        left.sort_unstable();
        assert_eq!(text, left, "{corners}");
        let area = Rect::new(20., 85., 60., 105.);
        assert!(
            same_dots(&dots(&open(&bytes)), &dots(&after), area),
            "{corners}"
        );
    }
}

#[test]
fn drawn_letters_keep_what_they_take_from_the_list_of_the_page() {
    let list = "/Font << /T3 @letters@ /F1 @font@ >> /XObject << /Im @picture@ >>";
    let shown = "BT /T3 20 Tf 20 200 Td (abab) Tj /F1 12 Tf 100 0 Td (NAME) Tj ET";
    let from_page = "/T3 20 Tf /Fm Do BT /F1 12 Tf 100 100 Td (NAME) Tj ET";
    let (all, own) = (format!("/Resources << {list} >>"), "/Resources << >>");
    for (content, form_list, drawn) in [
        (shown, own, ""),
        ("/Fm Do", all.as_str(), shown),
        ("/Fm Do", "", shown),
        (from_page, own, "BT 20 200 Td (abab) Tj ET"),
    ] {
        let resources = format!("/Resources << {list} /Fm @form@ >>").replace(">> /Fm", "/Fm");
        let page = document(
            "",
            "/Kids [@page@] /Count 1",
            &[
                (
                    "page",
                    format!("<< {PAGE} /Contents @content@ {resources} >> >>"),
                ),
                ("content", stream("", content)),
                ("form", form(form_list, drawn)),
                ("letters", DRAWN.into()),
                ("a", stream("", "1 0 d0 /Im Do")),
                ("b", stream("", "1 0 d0 BT /F1 1 Tf (x) Tj ET")),
                ("picture", picture("\0\x30\x60")),
            ],
        );
        all_else_stays(&page, None);
        all_else_stays(&page, Some("NAME"));
    }
}

#[test]
fn a_picture_only_marked_letters_draw_leaves_the_file() {
    let list = "/Font << /T3 @letters@ /F1 @font@ >> \
/XObject << /Im @kept@ /Of @other@ /F1 @beside@ /BI @below@ >> /ColorSpace << /C1 /DeviceGray >>";
    let shown = "BT /T3 20 Tf 20 200 Td (aa) Tj 60 0 Td (b) Tj ET \
q 20 0 0 20 80 160 cm /F1 Do Q q 20 0 0 20 80 180 cm /BI Do Q";
    let first = "1 0 d0 /Im Do q .5 0 0 .5 0 0 cm \
BI /W 9 /H 1 /BPC 8 /CS /C1 ID ( /Of Do( EI Q BT /F1 1 Tf (x) Tj ET";
    let page = document(
        "",
        "/Kids [@page@] /Count 1",
        &[
            (
                "page",
                format!("<< {PAGE} /Contents @content@ /Resources << {list} >> >>"),
            ),
            ("content", stream("", shown)),
            ("letters", DRAWN.into()),
            ("a", stream("", first)),
            ("b", stream("", "1 0 d0 /Of Do")),
            ("kept", picture("KEPTPICTURE")),
            ("other", picture("LETTERSECRET")),
            ("beside", picture("BESIDESECRET")),
            ("below", picture("BELOWSECRET")),
        ],
    );
    let mark = Rect::new(75., 75., 110., 145.);
    let (written, pages) = redacted(&page, &[mark]);
    assert!(written.contains("KEPTPICTURE"));
    assert!(!written.contains("SECRET"));
    let (old, new) = (dots(&open(&page)), dots(&pages[0]));
    assert!(same_dots(&old, &new, mark));
}
