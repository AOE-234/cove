use super::*;
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::save_tests::Driver;
    use prev::pdf::layout::Area;
    use prev::pdf::viewer::{PdfMessage, Zoom};
    use prev_pdf::engine::Bitmap;
    use prev_pdf::geometry::{Point, Rect, Size};

    fn packet(path: &Path) {
        let mut document = prev_pdf::PictureDocument::new();
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        for _ in 0..3 {
            document
                .add(&pixel, Size::new(600., 800.), Rect::new(0., 0., 1., 1.))
                .unwrap();
        }
        std::fs::write(path, document.finish().unwrap()).unwrap();
    }

    fn send(driver: &mut Driver, doc: DocId, message: PdfMessage) {
        driver.send(Message::Pdf(doc, pdf_window::Message::Viewer(message)));
    }

    #[test]
    fn reading_place_debounces_restores_and_untouched_close_preserves_it_and_the_pdf() {
        let dir = crate::app::test_folder();
        let file = dir.path().join("places.toml");
        let pdf = dir.path().join("packet.pdf");
        packet(&pdf);
        let pdf = std::fs::canonicalize(pdf).unwrap();
        let bytes = std::fs::read(&pdf).unwrap();
        let mtime = std::fs::metadata(&pdf).unwrap().modified().unwrap();
        let mut driver = Driver::new();
        driver.prev.places = prev_store::places::Places::new(Some(file.clone()));
        let window = driver.open(&pdf);
        let doc = driver.prev.doc(window);
        send(
            &mut driver,
            doc,
            PdfMessage::GoTo {
                page: 1,
                point: None,
            },
        );
        send(&mut driver, doc, PdfMessage::Zoom(Zoom::To(1.5)));
        send(
            &mut driver,
            doc,
            PdfMessage::ScrollBy {
                dx: 53.5,
                dy: 63.25,
            },
        );
        let before = driver.viewer(window).view;
        assert!(!file.exists(), "scrolling wrote through immediately");
        assert!(driver.run_until(Duration::from_secs(6), |_| file.exists()));
        let stored = std::fs::read(&file).unwrap();
        let expected = driver.prev.places.get(&pdf).unwrap();
        assert_eq!((expected.page, expected.zoom), (1, 1.5));

        driver.send(Message::CloseRequested(window));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&window)));
        driver.prev.places = prev_store::places::Places::new(Some(file.clone()));
        let reopened = driver.open(&pdf);
        let doc = driver.prev.doc(reopened);
        send(
            &mut driver,
            doc,
            PdfMessage::ViewChanged(Area {
                x: 0.,
                y: 0.,
                ..before
            }),
        );
        let viewer = driver.viewer(reopened);
        assert_eq!(
            (viewer.current, viewer.layout.zoom, viewer.view),
            (1, 1.5, before)
        );
        send(
            &mut driver,
            doc,
            PdfMessage::ViewChanged(Area {
                width: 910.,
                ..before
            }),
        );
        assert!(!driver.prev.dirty_places.contains_key(&doc));
        driver.send(Message::CloseRequested(reopened));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&reopened)));
        assert_eq!(std::fs::read(&file).unwrap(), stored);
        assert_eq!(std::fs::read(&pdf).unwrap(), bytes);
        assert_eq!(std::fs::metadata(&pdf).unwrap().modified().unwrap(), mtime);
    }

    #[test]
    fn clear_recents_aborts_every_dirty_tab_and_only_new_input_writes_a_place() {
        let dir = crate::app::test_folder();
        let place_file = dir.path().join("places.toml");
        let a = dir.path().join("a.pdf");
        let b = dir.path().join("b.pdf");
        packet(&a);
        packet(&b);
        let a = std::fs::canonicalize(a).unwrap();
        let b = std::fs::canonicalize(b).unwrap();
        let mut driver = Driver::new();
        driver.prev.places = prev_store::places::Places::new(Some(place_file.clone()));
        let first = driver.open(&a);
        let a_doc = driver.prev.doc(first);
        driver.send(Message::WindowFocused(first));
        driver.send(Message::External(External::OpenPaths(vec![b.clone()])));
        assert!(driver.run_until(Duration::from_secs(5), |d| {
            d.prev.tab_showing(&b).is_some() && d.pdf(first).and_then(PdfWindow::viewer).is_some()
        }));
        let b_doc = driver.prev.tab_showing(&b).unwrap();
        assert_eq!(driver.prev.locate(b_doc).unwrap().0, first);
        for doc in [a_doc, b_doc] {
            send(
                &mut driver,
                doc,
                PdfMessage::GoTo {
                    page: 1,
                    point: Some(Point::new(0., 43.)),
                },
            );
        }
        let a_due = driver.prev.dirty_places[&a_doc].ticket;
        driver.send(Message::ReadingPlaceDue(a_doc, a_due));
        assert!(driver.prev.places.get(&a).is_some());
        send(&mut driver, a_doc, PdfMessage::ScrollBy { dx: 0., dy: 25. });
        let pending: Vec<_> = driver
            .prev
            .dirty_places
            .iter()
            .map(|(&doc, pending)| (doc, pending.ticket))
            .collect();
        assert_eq!(pending.len(), 2);
        driver.send(Message::External(External::RecentsCleared));
        let empty = std::fs::read(&place_file).unwrap();
        assert!(driver.prev.dirty_places.is_empty());
        for (doc, ticket) in pending {
            driver.send(Message::ReadingPlaceDue(doc, ticket));
        }
        driver.send(Message::Strip(first, tabs::StripMessage::Close(a_doc)));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.tab(a_doc).is_none()));
        let mut disk = prev_store::places::Places::new(Some(place_file.clone()));
        assert_eq!((disk.get(&a), disk.get(&b)), (None, None));
        assert_eq!(std::fs::read(&place_file).unwrap(), empty);

        send(&mut driver, b_doc, PdfMessage::ScrollBy { dx: 0., dy: 50. });
        driver.send(Message::CloseRequested(first));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&first)));
        let mut disk = prev_store::places::Places::new(Some(place_file.clone()));
        assert!(disk.get(&b).is_some(), "close did not flush new input");
        assert!(disk.get(&a).is_none());

        // Exercise the Start action after native confirmation, without
        // opening or modifying the system's actual Recent Documents menu.
        driver.send(Message::External(External::OpenPaths(Vec::new())));
        let start = driver.prev.start_windows()[0];
        let _ = driver.prev.clear_start_recents(Some(start));
        assert!(driver.prev.start_mut(start).unwrap().cleared_here);
        assert!(driver.prev.places.get(&b).is_none());
        assert!(
            prev_store::places::Places::new(Some(place_file))
                .get(&b)
                .is_none()
        );
    }
}
