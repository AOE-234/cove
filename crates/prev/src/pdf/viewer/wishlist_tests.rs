use super::tests::navigation_pdf;
use super::*;

#[test]
fn back_from_a_far_search_hit_restores_the_exact_reading_position() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(1.5)));
    let _ = viewer.update(PdfMessage::ScrollBy {
        dx: 57.5,
        dy: 92.25,
    });
    let before = (viewer.current, viewer.view);
    viewer.search.matches = vec![(2, Rect::new(50., 360., 78., 371.).into())];
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 2);
    assert!(viewer.can_go_back());
    let _ = viewer.update(PdfMessage::Back);
    assert_eq!((viewer.current, viewer.view), before);
}

#[test]
fn visible_search_results_on_either_facing_page_leave_forward_history_intact() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::SetMode(ViewMode::TwoPages));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    let _ = viewer.update(PdfMessage::Back);
    assert_eq!(viewer.current, 0);
    let before = (viewer.view, viewer.back.clone(), viewer.forward.clone());
    assert!(!before.2.is_empty());
    let hit = prev_pdf::text::Hit::from(Rect::new(50., 60., 78., 71.));
    viewer.search.matches = vec![(0, hit.clone()), (1, hit)];
    for page in [0, 1] {
        let _ = viewer.update(PdfMessage::NextMatch);
        assert_eq!(
            viewer.search.matches[viewer.search.current.unwrap()].0,
            page
        );
        assert_eq!(viewer.view, before.0);
        assert_eq!(viewer.back, before.1);
        assert_eq!(viewer.forward, before.2);
    }
    let _ = viewer.update(PdfMessage::Forward);
    assert_eq!(viewer.current, 2);
}

#[test]
fn an_already_loaded_link_follows_on_the_first_click_inside_each_kind_of_selection() {
    let (_dir, mut viewer) = navigation_pdf();
    let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
    let link = Link {
        bounds: Rect::new(50., 50., 80., 70.),
        target: LinkTarget::Uri("https://example.org".into()),
    };
    viewer.links.insert(0, vec![link]);
    for granularity in [Granularity::Character, Granularity::Word, Granularity::Line] {
        viewer.selection = Some(TextSelection {
            anchor: (0, Point::new(50., 55.)),
            focus: (0, Point::new(80., 55.)),
            granularity,
        });
        let _ = viewer.update(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: viewer.link_at(x, y),
        });
        let _ = viewer.update(PdfMessage::Release { x, y });
        assert_eq!(
            viewer.take_requests(),
            [Request::OpenUri("https://example.org".into())],
            "{granularity:?}"
        );
    }
    let _ = viewer.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: viewer.link_at(x, y),
    });
    let _ = viewer.update(PdfMessage::Drag { x: x + 10., y });
    let _ = viewer.update(PdfMessage::Release { x: x + 10., y });
    assert!(viewer.take_requests().is_empty());
    assert_ne!(
        viewer.selection.unwrap().anchor,
        viewer.selection.unwrap().focus
    );
}

#[test]
fn a_link_loaded_during_the_press_does_not_follow_on_release() {
    let (_dir, mut viewer) = navigation_pdf();
    let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
    let press = PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: viewer.link_at(x, y),
    };
    let _ = viewer.update(PdfMessage::LinksReady(
        0,
        vec![Link {
            bounds: Rect::new(50., 50., 80., 70.),
            target: LinkTarget::Uri("https://example.org".into()),
        }],
    ));
    assert!(viewer.link_at(x, y).is_some());
    let _ = viewer.update(press);
    let _ = viewer.update(PdfMessage::Release { x, y });
    assert!(viewer.take_requests().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_force_click_cancels_the_pdf_link_press_before_release() {
    let (_dir, mut viewer) = navigation_pdf();
    let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
    viewer.links.insert(
        0,
        vec![Link {
            bounds: Rect::new(50., 50., 80., 70.),
            target: LinkTarget::Page {
                index: 1,
                point: None,
            },
        }],
    );
    let _ = viewer.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: viewer.link_at(x, y),
    });
    let _ = viewer.update(PdfMessage::CancelPress);
    let _ = viewer.update(PdfMessage::Peek { x, y });
    let _ = viewer.update(PdfMessage::Release { x, y });
    assert_eq!(viewer.current, 0);
    assert_eq!(viewer.peek.as_ref().unwrap().page, 1);
    assert!(viewer.back.is_empty());
}
