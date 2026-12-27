//! Sending someone a PDF without the marks on it, from the menu to the files
//! on disk, each opened again from there.
use super::*;
use prev_pdf::annotation::TextMarkup;

fn marks_on_disk(path: &Path) -> Vec<Annotation> {
    MupdfEngine.open(path).unwrap().annotations(0).unwrap()
}

#[test]
fn a_clean_copy_leaves_every_mark_in_the_open_pdf() {
    use pdf_window::ExportMessage::{Clean, Flatten};
    let (dir, path) = form_in_folder();
    let (mut driver, id) = Driver::timed(25).with_file(&path);
    let doc = driver.prev.doc(id);
    let place = Rect::new(72., 100., 200., 130.);
    for kind in [
        Kind::Markup {
            style: TextMarkup::Highlight,
            quads: vec![place.into()],
        },
        Kind::Note,
        Kind::FreeText,
        Kind::Ink(vec![vec![place.center(), Default::default()]]),
    ] {
        let mut annotation = Annotation::new(new_id(), kind, place);
        annotation.contents = "Private comment".into();
        driver.edit(
            id,
            AgentEdit::Add {
                page: 0,
                annotation,
            },
        );
    }
    driver.edit(id, fill(&path, "Ada Ltd"));
    assert!(driver.run_until(LIMIT, |d| { d.prev.save_state(doc) == SaveState::Saved }));
    let working = std::fs::read(&path).unwrap();
    assert_eq!(marks_on_disk(&path).len(), 4);

    // From the menu, then with the switches, which are one or the other.
    for (name, menu, choices, clean, fields) in [
        ("menu", true, vec![], true, true),
        (
            "clean last",
            false,
            vec![Flatten(true), Clean(true)],
            true,
            true,
        ),
        (
            "flat last",
            false,
            vec![Clean(true), Flatten(true)],
            true,
            false,
        ),
        (
            "off again",
            false,
            vec![Clean(true), Clean(false)],
            false,
            true,
        ),
    ] {
        let copy = dir.path().join(format!("{name}.pdf"));
        if menu {
            let clean = Action::Page(pdf_window::PageAction::ExportClean);
            let task = driver.prev.shortcut(doc, clean);
            driver.add(task);
            let target = pdf_window::ExportMessage::Target(Ok(Some(copy.clone())));
            driver.send_pdf(doc, pdf_window::Message::Export(target));
        } else {
            driver.export(id, &choices, &copy);
        }
        assert!(driver.run_until(LIMIT, |_| copy.is_file()), "{name}");
        assert!(driver.run_until(LIMIT, |d| { d.prev.save_state(doc) == SaveState::Saved }));
        assert_eq!(marks_on_disk(&copy).is_empty(), clean, "{name}");
        let written = qpdf_whole_file(&copy);
        // Flattening draws the words into the page instead.
        if clean && fields {
            assert!(!written.contains("Private comment"), "{name}");
        }
        let form = MupdfEngine.open(&copy).unwrap().fields(0).unwrap();
        assert_eq!(form.iter().any(|f| f.value == "Ada Ltd"), fields, "{name}");
        assert!(std::fs::read(&path).unwrap() == working, "{name}");
    }
    driver.close_and_wait(id, LIMIT);
    let kept = marks_on_disk(&path);
    assert_eq!(kept.len(), 4);
    assert!(kept.iter().all(|mark| mark.contents == "Private comment"));
}
