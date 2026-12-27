use super::*;
use prev_pdf::annotation::{Annotation, Kind, TextMarkup};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Quad;

const WORDS: &str = "Explain how the observed changes relate to the initial measurements. Then compare the second set of readings and show the calculations used to justify each step, with units.";

fn marked(kind: Kind, words: &str) -> App {
    load_ui_fonts();
    let write = |path: &Path| {
        numbered_packet(path, &[(612, 792); 2]);
        let mut pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
        let mut mark = Annotation::new("mark", kind, Rect::new(80., 114., 204., 138.));
        mark.contents = words.into();
        pdf.add_annotation(0, &mark, None).unwrap();
        std::fs::write(path, pdf.save().unwrap()).unwrap();
    };
    let mut app = App::open_with("Notes.pdf", write, held);
    app.frame(TITLE_BAR, Size::new(960., 700.), false);
    finish(&mut app);
    app.send_pdf(P::ShowSidebar(Some(pdf_window::Sidebar::Notes)));
    finish(&mut app);
    app
}

fn highlight() -> Kind {
    Kind::Markup {
        style: TextMarkup::Highlight,
        quads: vec![Quad::from(Rect::new(80., 114., 204., 138.))],
    }
}

fn open(app: &mut App) -> bool {
    let whole = label_bounds(app, WORDS).is_some();
    assert_eq!(label_bounds(app, "less").is_some(), whole, "less");
    assert_eq!(label_bounds(app, "more").is_some(), !whole, "more");
    whole
}

#[test]
fn a_long_note_or_highlight_opens_and_closes_from_its_card() {
    ui::motion::set_reduced(true);
    for kind in [highlight(), Kind::Note] {
        for opener in ["more", "Page 1"] {
            let mut app = marked(kind.clone(), WORDS);
            assert!(!open(&mut app));
            toolbar_click_label(&mut app, opener);
            finish(&mut app);
            assert!(open(&mut app), "{opener}");
            toolbar_click_label(&mut app, "less");
            assert!(!open(&mut app), "{opener}");
        }
    }
}

#[test]
fn a_quick_second_click_closes_a_highlight() {
    ui::motion::set_reduced(true);
    let mut app = marked(highlight(), WORDS);
    let words = label_bounds(&mut app, "more").unwrap().center() - iced::Vector::new(0., 40.);
    toolbar_click(&mut app, words);
    assert!(label_bounds(&mut app, WORDS).is_some());
    toolbar_click(&mut app, words);
    assert!(
        label_bounds(&mut app, WORDS).is_none(),
        "the second click left it open"
    );
}

#[test]
fn a_short_note_of_several_lines_closes_too() {
    ui::motion::set_reduced(true);
    let mut app = marked(Kind::Note, "Check:\nunits\naxis labels");
    assert!(label_bounds(&mut app, "less").is_none());
    toolbar_click_label(&mut app, "Check: units axis labels");
    assert!(label_bounds(&mut app, "Check:\nunits\naxis labels").is_some());
    toolbar_click_label(&mut app, "less");
    assert!(label_bounds(&mut app, "Check: units axis labels").is_some());
    assert!(label_bounds(&mut app, "less").is_none());
}
