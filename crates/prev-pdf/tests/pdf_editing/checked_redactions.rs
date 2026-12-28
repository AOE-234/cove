use super::*;
use crate::beside_redactions::rewritten;
use crate::redaction_leftovers::{PAGE, document, form, stream};

type Parts = Vec<(&'static str, String)>;

const FIRST: &str = "BT /F1 12 Tf 20 100 Td (Passed) Tj ET /New Do \
q 100 0 0 40 100 190 cm /Other Do Q 0 g 10 190 110 65 re f";
const LISTED: &str = "/New @new@ /Im @im@ /Other @other@";
const MARKS: &str = "@note@ @link@";
const TAG: &str = "/S /P /P @tree@ /Pg @one@ /K 0";

fn page(marks: &str, list: &str) -> String {
    format!(
        "<< {PAGE} /Contents @first@ /Annots [{marks}] \
/Resources << /Font << /F1 @font@ /Thin @thin@ >> /XObject << {list} >> >> >>"
    )
}

/// A font whose letters take no room, like many accents.
const THIN: &str = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
/FirstChar 97 /LastChar 97 /Widths [0] /CharProcs << /a @accent@ >> \
/Encoding << /Type /Encoding /Differences [97 /a] >> >>";

fn thin() -> [(&'static str, String); 2] {
    let drawn = stream("", "0 0 d0 0 0 .1 1 re f");
    [("thin", THIN.into()), ("accent", drawn)]
}

fn dots(samples: &str) -> String {
    let entries = "/Type /XObject /Subtype /Image /Width 10 /Height 1 /ColorSpace /DeviceGray \
/BitsPerComponent 8 /Filter /ASCIIHexDecode";
    stream(entries, &format!("{samples}>"))
}

fn letters(shown: &str) -> String {
    form("/Resources << /Font << /F1 @font@ >> >>", shown)
}

fn old_form() -> String {
    letters("BT /F1 12 Tf 20 240 Td (SECRETform) Tj ET BT /F1 12 Tf 150 240 Td (kept) Tj ET")
}

fn widget() -> String {
    "<< /Type /Annot /Subtype /Widget /F 4 /Parent @field@ /Rect [30 215 90 230] >>".into()
}

fn field(entries: &str) -> String {
    format!("<< /FT /Tx /T (name) {entries} >>")
}

fn before() -> Parts {
    let [thin, accent] = thin();
    let first = "/P << /MCID 0 >> BDC BT /F1 12 Tf 20 200 Td (SECRETword) Tj ET EMC \
BT /F1 12 Tf 20 100 Td (Passed) Tj ET /Old Do q 100 0 0 40 100 190 cm /Im Do Q";
    let link = "/Rect [200 60 240 80] /A << /S /URI /URI (https://example.com) >>";
    let second = format!("<< {PAGE} /Contents @second@ /Annots [@copy@] >>");
    let chapter = "<< /Title (On SECRETword) /Parent @outline@ /Dest [@two@ /Fit] >>";
    let note = "/NM (kept) /Contents (Good) /Rect [200 20 220 40]";
    vec![
        (
            "one",
            page(&format!("@answer@ {MARKS}"), "/Old @old@ /Im @im@"),
        ),
        ("two", second),
        ("first", stream("", first)),
        ("second", stream("", "0 0 9 9 re f")),
        ("old", old_form()),
        ("new", "null".into()),
        ("im", dots("00102030405060708090")),
        ("other", "null".into()),
        ("tree", "<< /Type /StructTreeRoot /K @tag@ >>".into()),
        ("tag", format!("<< {TAG} /ActualText (SECRETword) >>")),
        ("field", field("/V (SECRETanswer) /Kids [@answer@ @copy@]")),
        ("answer", widget()),
        ("copy", widget()),
        ("note", format!("<< /Type /Annot /Subtype /Text {note} >>")),
        ("link", format!("<< /Type /Annot /Subtype /Link {link} >>")),
        (
            "outline",
            "<< /First @chapter@ /Last @chapter@ /Count 1 >>".into(),
        ),
        ("chapter", chapter.into()),
        thin,
        accent,
    ]
}

/// The paper as it is redacted, but for `changes`.
fn after(changes: &[(&'static str, String)]) -> Vec<u8> {
    let right = [
        ("one", page(MARKS, LISTED)),
        ("first", stream("", FIRST)),
        ("old", "null".into()),
        ("new", letters("BT /F1 12 Tf 150 240 Td (kept) Tj ET")),
        ("im", "null".into()),
        ("other", dots("ffff2030405060708090")),
        ("tag", format!("<< {TAG} >>")),
        ("field", field("/Kids [@copy@]")),
        ("answer", "null".into()),
    ];
    let mut parts = before();
    for (name, body) in right.iter().chain(changes) {
        let part = parts.iter_mut().find(|part| part.0 == *name).unwrap();
        part.1.clone_from(body);
    }
    file(&parts)
}

fn file(parts: &[(&str, String)]) -> Vec<u8> {
    let catalog = "/StructTreeRoot @tree@ /Outlines @outline@ \
/Names << /Dests << /Names [(SECRETword) [@two@ /Fit]] >> >> \
/AcroForm << /Fields [@field@] /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv @font@ >> >> >>";
    document(catalog, "/Kids [@one@ @two@] /Count 2", parts)
}

/// The paper's file after its redactions are applied and saved.
fn redacted_by(engine: Arc<dyn Engine>) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir().unwrap();
    let original = file(&before());
    let path = write_file(&dir, "paper.pdf", &original);
    let (handle, opened) = DocumentHandle::open(engine, path.clone());
    flatten(block_on(opened)).unwrap();
    let area = Rect::new(10., 45., 120., 110.);
    let mark = Annotation::new(new_id(), Kind::Redact, area);
    edit_doc(&handle, 0, Edit::Add(mark, None));
    let applied = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let writes = Arc::new(AtomicUsize::new(0));
    let saved = flatten(block_on(
        handle.save(counting_writer(&writes, path.clone())),
    ));
    let written = std::fs::read(&path).unwrap();
    if let Err(error) = applied {
        assert_eq!(saved, Err(error.clone()));
        assert_eq!(written, original);
        return Err(error);
    }
    saved.unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    Ok(written)
}

#[test]
fn a_file_redacted_as_it_should_be_replaces_the_original() {
    redacted_by(Arc::new(MupdfEngine)).unwrap();
    let right = after(&[]);
    let written = redacted_by(Arc::new(StubSaveEngine(Some(right.clone())))).unwrap();
    assert!(written == right, "another file was written than checked");
}

#[test]
fn a_file_that_holds_anything_redacted_or_lost_anything_else_replaces_nothing() {
    let more = |drawn: &str| vec![("first", stream("", &format!("{FIRST} {drawn}")))];
    let other = |old: &str, new: &str| {
        assert!(FIRST.contains(old));
        vec![("first", stream("", &FIRST.replace(old, new)))]
    };
    let spoken = "/Span << /ActualText (SECRETword) >> BDC (Passed) Tj EMC";
    let listed = page(MARKS, &format!("/Old @old@ {LISTED}"));
    let tag = |entries: &str| vec![("tag", format!("<< {entries} >>"))];
    let whole_field = field("/Kids [@answer@ @copy@]");
    let cases: Vec<(&str, Parts)> = vec![
        ("a letter", more("BT /F1 12 Tf 30 200 Td (S) Tj ET")),
        ("unseen", more("BT 3 Tr /F1 12 Tf 30 200 Td (S) Tj ET")),
        (
            "without a shape",
            more("BT 3 Tr /F1 12 Tf 30 200 Td ( ) Tj ET"),
        ),
        ("an accent", more("BT /Thin 12 Tf 30 200 Td (a) Tj ET")),
        ("a moved letter", other("20 100 Td", "20 104 Td")),
        ("another letter", other("Passed", "Failed")),
        ("a lost letter", vec![("new", letters(""))]),
        ("dots", vec![("other", dots("00102030405060708090"))]),
        ("other dots", vec![("other", dots("ffff2030405060708099"))]),
        ("a lost picture", other("/Other Do", "")),
        ("an old form", vec![("old", old_form()), ("one", listed)]),
        ("a tag", tag(&format!("{TAG} /ActualText (SECRETword)"))),
        (
            "a tag of no page",
            tag("/S /P /P @tree@ /Alt (A SECRETword)"),
        ),
        ("words to read out", other("(Passed) Tj", spoken)),
        ("a box", vec![("answer", widget()), ("field", whole_field)]),
        (
            "an answer",
            vec![("field", field("/V (SECRETanswer) /Kids [@copy@]"))],
        ),
        ("a lost link", vec![("one", page("@note@", LISTED))]),
        ("a lost note", vec![("one", page("@link@", LISTED))]),
    ];
    for (name, changes) in cases {
        let refused = redacted_by(Arc::new(StubSaveEngine(Some(after(&changes)))));
        let half = Error::WritesStopped(WriteStop::HalfRedacted);
        assert_eq!(refused.err(), Some(half), "{name}");
    }
}

#[test]
fn a_right_redaction_is_not_refused_for_letters_that_are_hard_to_see() {
    let word = Rect::new(18., 88., 90., 104.);
    let everything = Rect::new(0., 0., 300., 300.);
    let alone = "BT /F1 12 Tf 20 200 Td (SECRETword ) Tj ET BT 20 100 Td (Passed) Tj ET";
    let unseen = "BT 3 Tr /F1 12 Tf 20 200 Td (SECRETword  ) Tj 0 -100 Td ( Passed) Tj ET";
    let off = "BT /F1 12 Tf -200 200 Td (off) Tj 220 0 Td (SECRETword) Tj ET";
    let cropped = format!("0 0 300 300 re W n {off}");
    let inside = "q 20 197 60 12 re W n BT /F1 12 Tf 20 200 Td (SECRET) Tj 150 0 Td (far) Tj ET Q";
    let nowhere = "0 0 9 9 re W n 50 50 9 9 re W n BT /F1 12 Tf 20 100 Td (unseen) Tj ET \
q 40 0 0 40 100 190 cm /Im Do Q";
    let through_letters = "q BT 7 Tr /F1 12 Tf 20 200 Td (SECRETword) Tj ET \
100 0 0 40 10 190 cm /Im Do Q";
    let whole_word = Rect::new(18., 86., 97., 104.);
    let accent = "BT /F1 12 Tf 20 200 Td (SECRETword) Tj /Thin 20 Tf 10 -23 Td (a) Tj ET";
    for (content, mark) in [
        (alone, word),
        (unseen, word),
        (off, everything),
        (&cropped, everything),
        (inside, word),
        (nowhere, word),
        (through_letters, whole_word),
        (accent, word),
    ] {
        let page = format!(
            "<< {PAGE} /Contents @content@ /Resources << /Font << /F1 @font@ /Thin @thin@ >> \
/XObject << /Im @im@ >> >> >>"
        );
        let [thin, accent] = thin();
        let parts = [
            ("page", page),
            ("content", stream("", content)),
            ("im", dots("00102030405060708090")),
            thin,
            accent,
        ];
        rewritten(&document("", "/Kids [@page@] /Count 1", &parts), &[mark]);
    }
}
