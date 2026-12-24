use super::pdf_window::Message as Pdf;
use super::place::{AppHarness as App, pdf_fixtures};
use super::*;
use prev::pdf::viewer::editing::EditMessage;
use std::sync::Arc;

pub fn numbered_packet(path: &Path, sizes: &[(u32, u32)]) {
    if sizes == [(612, 792); 12] {
        static STANDARD: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        std::fs::write(path, STANDARD.get_or_init(|| numbered_packet_bytes(sizes))).unwrap();
        return;
    }
    std::fs::write(path, numbered_packet_bytes(sizes)).unwrap();
}

pub fn numbered_packet_bytes(sizes: &[(u32, u32)]) -> Vec<u8> {
    numbered(sizes, None)
}

pub fn open_with_field(sizes: &[(u32, u32)], page: usize, rows: std::ops::Range<u32>) -> App {
    App::open_pdf("packet.pdf", |path| {
        std::fs::write(path, numbered(sizes, Some((page, rows)))).unwrap()
    })
}

pub fn tab_to_field(app: &mut App) {
    let tab = Pdf::Edit(EditMessage::TabField(false));
    let task = app.prev.update(Message::Pdf(app.doc(), tab));
    app.load(task);
    app.settle(vec![]);
    assert!(app.viewer().edit.field.is_some());
    app.send_pdf(Pdf::Edit(EditMessage::CommitField));
}

pub fn pasted_title(title: &str) -> EditMessage {
    use iced::widget::text_editor::{Action, Edit};
    EditMessage::NoteTitleAction(Action::Edit(Edit::Paste(Arc::new(title.to_owned()))))
}

fn numbered(sizes: &[(u32, u32)], field: Option<(usize, std::ops::Range<u32>)>) -> Vec<u8> {
    let count = sizes.len();
    let kids: Vec<_> = (3..3 + count).map(|id| format!("{id} 0 R")).collect();
    let font = 3 + 2 * count;
    let form = match field {
        Some(_) => format!(" /AcroForm << /Fields [{} 0 R] >>", font + 1),
        None => String::new(),
    };
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{form} >>").into_bytes(),
        format!(
            "<< /Type /Pages /Count {count} /Kids [{}] >>",
            kids.join(" ")
        )
        .into_bytes(),
    ];
    for (i, (w, h)) in sizes.iter().enumerate() {
        let annots = match &field {
            Some((page, _)) if *page == i => format!(" /Annots [{} 0 R]", font + 1),
            _ => String::new(),
        };
        let contents = 3 + count + i;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {contents} 0 R{annots} >>").into_bytes());
    }
    for i in 1..=count {
        objects.push(pdf_fixtures::stream_object(
            "",
            format!("BT /F1 18 Tf 36 72 Td ({i}) Tj ET").as_bytes(),
        ));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    if let Some((page, rows)) = field {
        let (_, h) = sizes[page];
        let (low, high) = (h - rows.end, h - rows.start);
        objects.push(format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [50 {low} 65 {high}] /P {} 0 R >>", page + 3).into_bytes());
    }
    pdf_fixtures::assemble_pdf(&objects)
}
