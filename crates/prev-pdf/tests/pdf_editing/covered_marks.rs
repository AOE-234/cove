use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, display_of, edit_doc, markup_of, note, open_handle, page_edit, pdftk_fields,
    qpdf_whole_file, render_pixel, save_handle, set_field,
};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit};
use std::collections::BTreeSet;

pub(crate) type Parts = Vec<(String, String)>;

pub(crate) fn part(parts: &mut Parts, name: &str, body: impl Into<String>) {
    parts.push((name.into(), body.into()));
}

pub(crate) fn pdf(mut parts: Parts) -> Vec<u8> {
    let names: Vec<String> = parts.iter().map(|(name, _)| format!("@{name}@")).collect();
    for (_, body) in &mut parts {
        for (index, name) in names.iter().enumerate() {
            *body = body.replace(name, &format!("{} 0 R", index + 1));
        }
        assert!(!body.contains('@'), "{body}");
    }
    assemble_pdf(
        &parts
            .into_iter()
            .map(|part| part.1.into_bytes())
            .collect::<Vec<_>>(),
    )
}

pub(crate) fn look(words: &str) -> String {
    let drawn = format!("BT /Helv 9 Tf 2 4 Td ({words}) Tj ET");
    let entries = "/Type /XObject /Subtype /Form /BBox [0 0 100 20] \
/Resources << /Font << /Helv @font@ >> >>";
    String::from_utf8(stream_object(entries, drawn.as_bytes())).unwrap()
}

pub(crate) fn words(text: &str, start: &str) -> BTreeSet<String> {
    text.match_indices(start)
        .map(|(at, _)| {
            let word = text[at..].chars();
            word.take_while(char::is_ascii_alphanumeric).collect()
        })
        .collect()
}

pub(crate) fn redact(handle: &DocumentHandle, page: usize, area: Rect) {
    let mark = Annotation::new(new_id(), Kind::Redact, area);
    edit_doc(handle, page, Edit::Add(mark, None));
    page_edit(handle, PageEdit::ApplyRedactions);
}

const FIELDS: &[(&str, &str)] = &[
    (
        "name",
        "/FT /Tx /T (SECRETname) /V (SECRETvalue) /DV (SECRETdefault) /RV (<p>SECRETrich</p>) /TU (SECRETtip) /AP << /N @look@ >> /Rect [72 600 270 624]",
    ),
    (
        "tick",
        "/FT /Btn /T (SECRETbox) /V /SECRETtick /AS /SECRETtick /AP << /N << /SECRETtick @look@ /Off @plain@ >> >> /Rect [72 560 90 578]",
    ),
    (
        "choice",
        "/FT /Ch /Ff 131072 /T (SECRETlist) /V (SECRETchoice) /Opt [(SECRETchoice) (Red)] /Rect [72 520 200 540]",
    ),
    (
        "large",
        "/Parent @size@ /AS /SECRETlarge /AP << /N << /SECRETlarge @look@ /Off @plain@ >> >> /Rect [72 480 90 498]",
    ),
    (
        "small",
        "/Parent @size@ /AS /Off /AP << /N << /KEPTsmall @plain@ /Off @plain@ >> >> /Rect [400 480 418 498]",
    ),
    (
        "off",
        "/Parent @pick@ /AS /Off /AP << /N << /SECREToff @look@ /Off @plain@ >> >> /Rect [72 460 90 478]",
    ),
    (
        "on",
        "/Parent @pick@ /AS /KEPTon /AP << /N << /KEPTon @plain@ /Off @plain@ >> >> /Rect [400 460 418 478]",
    ),
    (
        "copy",
        "/Parent @shared@ /AP << /N @look@ >> /Rect [72 440 200 458]",
    ),
    (
        "first",
        "/Parent @group@ /FT /Tx /T (SECRETfirst) /V (SECRETfirstvalue) /Rect [72 420 200 438]",
    ),
    (
        "second",
        "/Parent @group@ /FT /Tx /T (KEPTsecond) /V (KEPTsecondvalue) /AP << /N @kept@ >> /Rect [400 420 500 438]",
    ),
    (
        "partly",
        "/FT /Tx /Ff 4096 /T (SECRETpartly) /V (SECRETpartlyvalue) /Rect [275 400 390 418]",
    ),
    (
        "beside",
        "/FT /Tx /T (KEPTbeside) /V (KEPTbesidevalue) /TU (KEPTtip) /AP << /N @kept@ >> /Rect [281 380 390 398]",
    ),
    (
        "signed",
        "/FT /Sig /T (SECRETsign) /V << /Type /Sig /Filter /Adobe.PPKLite /Name (SECRETsigner) >> /Rect [72 380 200 398]",
    ),
];

const MARKS: &[(&str, &str)] = &[
    (
        "high",
        "/Subtype /Highlight /Rect [72 700 200 714] /QuadPoints [72 714 200 714 72 700 200 700] /Contents (SECREThigh) /RC (<p>SECREThighrich</p>) /T (SECRETauthor) /Subj (SECRETsubject) /Popup @highpop@",
    ),
    (
        "highpop",
        "/Subtype /Popup /Parent @high@ /Rect [400 100 500 150] /Contents (SECREThighpop)",
    ),
    (
        "around",
        "/Subtype /Highlight /Rect [60 700 500 755] /QuadPoints [60 755 500 755 60 740 500 740 300 715 500 715 300 700 500 700] /Contents (KEPTaround) /Popup @aroundpop@",
    ),
    (
        "aroundpop",
        "/Subtype /Popup /Parent @around@ /Rect [100 650 200 690] /Contents (KEPTaroundpop)",
    ),
    (
        "lines",
        "/Subtype /Underline /Rect [60 720 500 755] /QuadPoints [60 755 500 755 60 740 500 740 270 735 500 735 270 720 500 720] /Contents (SECRETlines)",
    ),
    (
        "astray",
        "/Subtype /Squiggly /Rect [72 680 200 690] /QuadPoints [400 60 420 60 400 50 420 50] /Contents (SECRETastray)",
    ),
    (
        "stamp",
        "/Subtype /Stamp /Rect [72 640 200 670] /Contents (SECRETstamp) /AP << /N @look@ >>",
    ),
    (
        "stamppop",
        "/Subtype /Popup /Parent @stamp@ /Rect [400 200 500 250] /Contents (SECRETstamppop)",
    ),
    (
        "partstamp",
        "/Subtype /Stamp /Rect [20 340 61 360] /Contents (SECRETpartstamp) /AP << /N @look@ >>",
    ),
    (
        "nearstamp",
        "/Subtype /Stamp /Rect [20 340 59 360] /Contents (KEPTstamp) /AP << /N @kept@ >>",
    ),
    (
        "sticky",
        "/Subtype /Text /Rect [220 640 240 660] /Contents (SECRETnote) /T (SECRETteacher)",
    ),
    (
        "reply",
        "/Subtype /Text /IRT @sticky@ /Rect [450 640 470 660] /Contents (SECRETreply) /T (SECRETstudent)",
    ),
    (
        "answer",
        "/Subtype /Text /IRT @reply@ /Rect [450 600 470 620] /Contents (SECRETanswer) /Popup @answerpop@",
    ),
    (
        "answerpop",
        "/Subtype /Popup /Parent @answer@ /Rect [400 260 500 300]",
    ),
    (
        "far",
        "/Subtype /Text /Rect [500 640 520 660] /Contents (KEPTnote) /T (KEPTteacher)",
    ),
    (
        "farreply",
        "/Subtype /Text /IRT @far@ /Rect [500 600 520 620] /Contents (KEPTreply)",
    ),
    (
        "typed",
        "/Subtype /FreeText /DA (/Helv 9 Tf 0 g) /Rect [72 340 200 360] /Contents (SECRETtyped) /RC (<p>SECRETtypedrich</p>)",
    ),
    (
        "ink",
        "/Subtype /Ink /InkList [[270 330 290 330]] /Rect [270 325 290 335] /Contents (SECRETink)",
    ),
    (
        "line",
        "/Subtype /Line /L [72 330 200 330] /Rect [72 330 200 330] /Contents (SECRETline)",
    ),
    (
        "square",
        "/Subtype /Square /Rect [200 325 72 315] /Contents (SECRETsquare)",
    ),
    (
        "circle",
        "/Subtype /Circle /Rect [270 300 290 313] /Contents (SECRETcircle)",
    ),
    (
        "polygon",
        "/Subtype /Polygon /Vertices [100 320 120 320 110 330] /Rect [100 320 120 330] /Contents (SECRETpolygon)",
    ),
    (
        "polyline",
        "/Subtype /PolyLine /Vertices [100 320 120 320 110 330] /Rect [100 320 120 330] /Contents (SECRETpolyline)",
    ),
    (
        "link",
        "/Subtype /Link /Rect [72 320 120 330] /A << /S /URI /URI (https://example.org/SECRETlink) >>",
    ),
    (
        "nearlink",
        "/Subtype /Link /Rect [300 320 350 330] /A << /S /URI /URI (https://example.org/KEPTlink) >>",
    ),
    (
        "file",
        "/Subtype /FileAttachment /Rect [130 320 150 330] /Contents (SECRETfile) /FS << /Type /Filespec /F (SECRETfile.txt) >>",
    ),
    (
        "below",
        "/Subtype /Circle /Rect [100 280 150 311] /Contents (KEPTcircle)",
    ),
];

fn graded() -> Vec<u8> {
    let mut parts = Parts::new();
    part(
        &mut parts,
        "catalog",
        "<< /Type /Catalog /Pages @pages@ /StructTreeRoot @tree@ /AcroForm << /DA (/Helv 9 Tf 0 g) \
/DR << /Font << /Helv @font@ >> >> /CO [@name@ @beside@] /XFA @xfa@ /SigFlags 3 \
/Fields [@name@ @tick@ @choice@ @size@ @pick@ @shared@ @group@ @partly@ @beside@ @signed@] >> >>",
    );
    part(
        &mut parts,
        "pages",
        "<< /Type /Pages /Resources << >> /Kids [@one@ @two@] /Count 2 >>",
    );
    let all = FIELDS.iter().chain(MARKS);
    let listed: String = all.map(|(name, _)| format!("@{name}@ ")).collect();
    part(
        &mut parts,
        "one",
        format!("<< /Type /Page /Parent @pages@ /MediaBox [0 0 612 792] /Annots [{listed}] >>"),
    );
    part(
        &mut parts,
        "two",
        "<< /Type /Page /Parent @pages@ /MediaBox [0 0 612 792] /Annots [@other@] >>",
    );
    part(
        &mut parts,
        "font",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    part(&mut parts, "look", look("SECRETlook"));
    part(&mut parts, "kept", look("KEPTlook"));
    part(&mut parts, "plain", look(""));
    let data = stream_object("", b"<data>SECRETxfa</data>");
    part(&mut parts, "xfa", String::from_utf8(data).unwrap());
    part(
        &mut parts,
        "size",
        "<< /FT /Btn /Ff 49152 /T (KEPTsize) /V /SECRETlarge /Kids [@large@ @small@] >>",
    );
    part(
        &mut parts,
        "pick",
        "<< /FT /Btn /Ff 49152 /T (KEPTpick) /V /KEPTon /Kids [@off@ @on@] >>",
    );
    part(
        &mut parts,
        "shared",
        "<< /FT /Tx /T (KEPTshared) /V (SECRETshared) /DV (SECRETshareddefault) /Kids [@copy@ @other@] >>",
    );
    part(
        &mut parts,
        "group",
        "<< /T (KEPTgroup) /Kids [@first@ @second@] >>",
    );
    part(
        &mut parts,
        "other",
        "<< /Type /Annot /Subtype /Widget /F 4 /P @two@ /Parent @shared@ /Rect [72 700 200 720] /AP << /N @look@ >> >>",
    );
    part(&mut parts, "tree", "<< /Type /StructTreeRoot /K @whole@ >>");
    part(
        &mut parts,
        "whole",
        "<< /S /Document /P @tree@ /K [@tagone@ @tagtwo@] /ActualText (All of SECRETwhole) >>",
    );
    part(
        &mut parts,
        "tagone",
        "<< /S /Form /P @whole@ /Alt (SECRETalt) /K << /Type /OBJR /Obj @name@ >> >>",
    );
    part(
        &mut parts,
        "tagtwo",
        "<< /S /Form /P @whole@ /Alt (KEPTalt) /K [<< /Type /OBJR /Obj @beside@ >>] >>",
    );
    for (name, body) in FIELDS {
        part(
            &mut parts,
            name,
            format!("<< /Type /Annot /Subtype /Widget /F 4 /P @one@ {body} >>"),
        );
    }
    for (name, body) in MARKS {
        part(
            &mut parts,
            name,
            format!("<< /Type /Annot /F 4 /P @one@ {body} >>"),
        );
    }
    pdf(parts)
}

#[test]
fn marks_and_fields_a_redaction_touches_leave_nothing_in_the_saved_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = graded();
    let (handle, _, path) = open_handle(&dir, "graded.pdf", &file);
    let (other, _, other_path) = open_handle(&dir, "other.pdf", &file);
    redact(&handle, 0, Rect::new(60., 60., 280., 480.));
    save_handle(&handle, &path);

    let written = qpdf_whole_file(&path);
    assert_eq!(words(&written, "SECRET"), BTreeSet::new());
    let original = String::from_utf8_lossy(&file);
    assert_eq!(words(&written, "KEPT"), words(&original, "KEPT"));
    let raw = std::fs::read(&path).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&raw).matches("startxref").count(),
        1
    );

    let mut fields = vec![
        ("KEPTsize", ""),
        ("KEPTpick", "KEPTon"),
        ("KEPTshared", ""),
        ("KEPTgroup.KEPTsecond", "KEPTsecondvalue"),
        ("KEPTbeside", "KEPTbesidevalue"),
    ];
    let read = pdftk_fields(&path, true);
    assert_eq!(read, crate::harness::owned_pairs(&fields));
    let reopened = MupdfEngine.open(&path).unwrap();
    let mut shown: Vec<_> = reopened.annotations(0).unwrap();
    shown.sort_by(|a, b| a.contents.cmp(&b.contents));
    let shown: Vec<_> = shown.iter().map(|mark| mark.contents.as_str()).collect();
    let kept = [
        "KEPTaround",
        "KEPTcircle",
        "KEPTnote",
        "KEPTreply",
        "KEPTstamp",
    ];
    assert_eq!(shown, kept);
    assert_eq!(reopened.links(0).unwrap().len(), 1);

    for grade in ["typed over", "typed later"] {
        set_field(&handle, 1, "KEPTshared", grade);
        save_handle(&handle, &path);
    }
    assert!(!qpdf_whole_file(&path).contains("typed over"));
    fields[2].1 = "typed later";
    assert_eq!(
        pdftk_fields(&path, true),
        crate::harness::owned_pairs(&fields)
    );

    assert_eq!(std::fs::read(&other_path).unwrap(), file);
    save_handle(&other, &other_path);
    let untouched = qpdf_whole_file(&other_path);
    assert_eq!(words(&untouched, "SECRET"), words(&original, "SECRET"));
}

#[test]
fn redactions_find_what_lies_under_them_on_turned_and_cropped_pages() {
    for turn in [0_usize, 90, 180, 270] {
        let mut parts = Parts::new();
        part(
            &mut parts,
            "catalog",
            "<< /Type /Catalog /Pages @pages@ /AcroForm << /Fields [@a@ @b@ @c@ @d@] /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv @font@ >> >> >> >>",
        );
        part(
            &mut parts,
            "pages",
            "<< /Type /Pages /Resources << >> /Kids [@page@] /Count 1 >>",
        );
        part(
            &mut parts,
            "page",
            format!(
                "<< /Type /Page /Parent @pages@ /MediaBox [-100 50 700 850] /CropBox [-50 100 650 800] \
/Rotate {turn} /Annots [@a@ @b@ @c@ @d@ @e@ @f@] >>"
            ),
        );
        part(
            &mut parts,
            "font",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        );
        for (name, word, at) in [
            ("a", "SECRETfield", "100 300 180 320"),
            ("b", "KEPTabove", "100 331 180 351"),
            ("c", "KEPTbelow", "100 269 180 289"),
            ("d", "KEPTright", "191 300 271 320"),
        ] {
            part(
                &mut parts,
                name,
                format!(
                    "<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /T ({word}) /V ({word}value) /P @page@ /Rect [{at}] >>"
                ),
            );
        }
        part(
            &mut parts,
            "e",
            "<< /Type /Annot /Subtype /Highlight /Rect [175 295 300 305] /QuadPoints [175 305 300 305 175 295 300 295] /Contents (SECREThigh) /P @page@ >>",
        );
        part(
            &mut parts,
            "f",
            "<< /Type /Annot /Subtype /Highlight /Rect [191 295 300 299] /QuadPoints [191 299 300 299 191 295 300 295] /Contents (KEPThigh) /P @page@ >>",
        );

        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "turned.pdf", &pdf(parts));
        let notes = [
            ("SECRETnominal", 600., 600.),
            ("SECRETdrawn", 480., 600.),
            ("KEPTleft", 560., 600.),
            ("KEPTright", 640., 600.),
            ("KEPTover", 600., 560.),
            ("KEPTunder", 600., 640.),
        ];
        for (words, x, y) in notes {
            let mut mark = note(words, y);
            mark.rect = Rect::new(x, y, x + 14., y + 14.);
            edit_doc(&handle, 0, Edit::Add(mark, None));
        }
        let (x, y) = [(487., 607.), (501., 607.), (501., 621.), (487., 621.)][turn / 90];
        let drawn = display_of(&handle, 0);
        assert_ne!(render_pixel(&*drawn, x as i32, y as i32), [255; 4]);
        for (x, y) in [(607., 607.), (x, y)] {
            let pin = Rect::new(x - 3., y - 3., x + 3., y + 3.);
            let mark = Annotation::new(new_id(), Kind::Redact, pin);
            edit_doc(&handle, 0, Edit::Add(mark, None));
        }
        let [left, bottom, right, top] = [90., 290., 190., 330.];
        let shown = match turn {
            0 => Rect::new(left + 50., 800. - top, right + 50., 800. - bottom),
            90 => Rect::new(bottom - 100., left + 50., top - 100., right + 50.),
            180 => Rect::new(650. - right, bottom - 100., 650. - left, top - 100.),
            _ => Rect::new(800. - top, 650. - right, 800. - bottom, 650. - left),
        };
        redact(&handle, 0, shown);
        save_handle(&handle, &path);

        let written = qpdf_whole_file(&path);
        assert_eq!(words(&written, "SECRET"), BTreeSet::new(), "turned {turn}");
        let (saved, _, _) = open_handle(&dir, "read-back.pdf", &std::fs::read(&path).unwrap());
        assert_eq!(cove_fields(&saved, 0), cove_fields(&handle, 0));
        assert_eq!(markup_of(&saved, 0).annotations.len(), 5, "turned {turn}");
        let names: Vec<_> = cove_fields(&handle, 0)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let names: BTreeSet<_> = names.iter().map(String::as_str).collect();
        assert_eq!(
            names,
            BTreeSet::from(["KEPTabove", "KEPTbelow", "KEPTright"]),
            "turned {turn}"
        );
        assert_eq!(markup_of(&handle, 0).annotations.len(), 5, "turned {turn}");
    }
}
