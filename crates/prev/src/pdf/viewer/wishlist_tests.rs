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
    viewer.search.matches = [(2, Rect::new(50., 360., 78., 371.).into())].into();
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
    viewer.search.matches = [(0, hit.clone()), (1, hit)].into();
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

/// History and the beginning of the file are different destinations. At the
/// beginning another Back must do nothing, leaving the return trip intact.
#[test]
fn back_without_a_link_returns_to_the_start_and_forward_retraces_both_axes() {
    for mode in [ViewMode::Continuous, ViewMode::SinglePage, ViewMode::TwoPages] {
        let (_dir, mut viewer) = navigation_pdf();
        let _ = viewer.update(PdfMessage::SetMode(mode));
        let _ = viewer.update(PdfMessage::Zoom(Zoom::To(1.75)));
        let zoom = viewer.layout.zoom;
        let _ = viewer.update(PdfMessage::NextPage);
        let _ = viewer.update(PdfMessage::ScrollBy {dx: 104.5,dy: 221.25});
        let place = (viewer.current, viewer.view);
        assert!(place.0 > 0 && place.1.y > 0.);
        assert!(viewer.back.is_empty());
        assert!(viewer.can_go_back(), "Back from {place:?} in {mode:?}");
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!((viewer.current, viewer.view.x, viewer.view.y), (0, 0., 0.), "{mode:?}");
        assert_eq!(viewer.layout.zoom, zoom);
        assert_eq!(viewer.mode, mode);
        assert!(!viewer.can_go_back() && viewer.can_go_forward());
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!(viewer.forward.len(), 1);
        let _ = viewer.update(PdfMessage::Forward);
        assert_eq!(viewer.current, place.0);
        assert!((viewer.view.y - place.1.y).abs() < 0.01 && (viewer.view.x - place.1.x).abs() < 0.01,
            "{mode:?}: {:?} vs {:?}", viewer.view, place.1);
        assert!(!viewer.can_go_forward());
    }
}

#[test]
fn following_links_remembers_both_ends_and_skips_noop_destinations() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::ScrollBy {dx: 0., dy: 145.5});
    let origin = viewer.view;
    let jump = |index, y| PdfMessage::FollowLink(LinkTarget::Page {
        index, point: Some(Point::new(0., y)),
    });
    let _ = viewer.update(jump(0, 362.));
    let within_page = viewer.view;
    assert!(within_page.y > origin.y);
    let _ = viewer.update(jump(2, 45.));
    let end = viewer.view;
    assert_eq!(viewer.current, 2);
    let _ = viewer.update(PdfMessage::Back);
    assert!((viewer.view.y - within_page.y).abs() < 0.01);
    let _ = viewer.update(jump(0, 362.));
    let _ = viewer.update(jump(99, 54.));
    assert!(viewer.can_go_forward(), "a dead or identical link is not a new branch");
    let _ = viewer.update(PdfMessage::Forward);
    assert!((viewer.view.y - end.y).abs() < 0.01);
    let _ = viewer.update(PdfMessage::Back);
    let _ = viewer.update(PdfMessage::Back);
    assert!((viewer.view.y - origin.y).abs() < 0.01);
    let _ = viewer.update(PdfMessage::Back);
    assert_eq!(viewer.view.y, 0.);
    let _ = viewer.update(PdfMessage::Forward);
    assert!((viewer.view.y - origin.y).abs() < 0.01);
    let _ = viewer.update(jump(1, 123.));
    assert_eq!(viewer.current, 1);
    assert!(!viewer.can_go_forward());
}

#[test]
fn repeated_returns_to_the_beginning_keep_history_bounded() {
    let (_dir, mut viewer) = navigation_pdf();
    for _ in 0..HISTORY + 5 {
        let _ = viewer.update(PdfMessage::ScrollBy {dx:0.,dy:104.});
        let _ = viewer.update(PdfMessage::Back);
    }
    assert!(viewer.forward.len() <= HISTORY && !viewer.forward.is_empty());
    let _ = viewer.update(PdfMessage::Forward);
    assert!((viewer.view.y - 104.).abs() < 0.01);
    assert!(!viewer.can_go_forward(), "identical stops should not require more clicks");
}

#[test]
fn wave_one_direct_mutations_respect_locks_but_search_and_page_jumps_work() {
    use crate::ui::reading::controls::ViewLocks;
    let (_dir, mut viewer) = navigation_pdf();
    assert_eq!(viewer.locks, ViewLocks::default());
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(3.)));
    let locks = ViewLocks {
        zoom: true,
        horizontal: true,
        vertical: true,
    };
    viewer.set_locks(locks);
    let before = viewer.view;
    for message in [
        PdfMessage::Zoom(Zoom::By {
            factor: 1.2,
            anchor: (140., 80.),
        }),
        PdfMessage::Zoom(Zoom::FitPage),
        PdfMessage::ScrollBy { dx: 89., dy: 33. },
        PdfMessage::Pan { dx: 37., dy: 44. },
        PdfMessage::UserViewChanged(Area {
            x: before.x + 12.,
            y: before.y + 45.,
            ..before
        }),
    ] {
        let _ = viewer.update(message);
        assert_eq!(viewer.view, before);
        assert_eq!(viewer.layout.zoom, 3.);
    }
    assert_eq!(
        viewer.edge_velocity(before.right(), before.bottom()),
        (0., 0.)
    );
    let _ = viewer.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert_eq!(viewer.current, 1);
    assert!(viewer.view.y > before.y);
    viewer.search.matches = [(2, Rect::new(50., 360., 78., 371.).into())].into();
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 2);
    let hit = viewer.view;
    viewer.set_locks(ViewLocks {
        vertical: false,
        ..locks
    });
    let _ = viewer.update(PdfMessage::Pan { dx: 10., dy: -40. });
    assert_eq!((viewer.view.x, viewer.view.y), (hit.x, hit.y - 40.));
    viewer.set_locks(ViewLocks {
        horizontal: false,
        ..locks
    });
    let _ = viewer.update(PdfMessage::Pan { dx: 10., dy: -40. });
    assert_eq!((viewer.view.x, viewer.view.y), (hit.x + 10., hit.y - 40.));
    let (_dir, reopened) = navigation_pdf();
    assert_eq!(reopened.locks, ViewLocks::default());
}
