use super::*;
use pdf_window::{Message as Pdf, Sidebar};
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::engine::Engine;

const NOTE_A: &str = "Explain how the observed changes relate to the initial measurements. Then compare the second set of readings and show the calculations used to justify each step. Include the units for the final measurement and label all three axes.";
const NOTE_B: &str = "Good use of the evidence. Show the full calculation on the next line and make the comparison with the starting value explicit. State why the upper bound changes, then give the final value and check it against the original observation.";

fn marked_packet(path: &Path) {
    numbered_packet(path, &[(612, 792); 12]);
    let mut pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
    for (page, id, contents) in [(0, "note-a", NOTE_A), (2, "note-b", NOTE_B)] {
        let mut note = Annotation::new(id, Kind::Note, Rect::new(80., 114., 104., 138.));
        note.style.color = Some(Rgb::new(0.93, 0.16, 0.14));
        note.contents = contents.into();
        pdf.add_annotation(page, &note, None).unwrap();
    }
    std::fs::write(path, pdf.save().unwrap()).unwrap();
}

pub(super) fn notes() -> App {
    let mut app = App::open_with("GEOG 210 Field Guide.pdf", marked_packet, held);
    app.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut app);
    app.send_pdf(Pdf::ShowSidebar(Some(Sidebar::Notes)));
    finish(&mut app);
    app
}
