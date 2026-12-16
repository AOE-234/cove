use super::tests::navigation_pdf;
use super::*;

fn link_at_55(target: LinkTarget) -> Link {
    Link {
        bounds: Rect::new(50., 50., 80., 70.),
        target,
    }
}

fn press_link(v: &mut PdfViewer, x: f32, y: f32) {
    let link = v.link_at(x, y);
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link,
    });
}

#[test]
fn search_history_back_and_facing_page_preservation() {
    // Back from a far search hit restores exact reading position.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(1.5)));
    let _ = v.update(PdfMessage::ScrollBy {
        dx: 57.5,
        dy: 92.25,
    });
    let before = (v.current, v.view);
    v.search.matches = [(2, Rect::new(50., 360., 78., 371.).into())].into();
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.current, 2);
    assert!(v.can_go_back());
    let _ = v.update(PdfMessage::Back);
    assert_eq!((v.current, v.view), before);

    // Visible search results on either facing page leave forward history intact.
    let (_dir, mut two) = navigation_pdf();
    let _ = two.update(PdfMessage::SetMode(ViewMode::TwoPages));
    let _ = two.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    let _ = two.update(PdfMessage::Back);
    assert_eq!(two.current, 0);
    let saved = (two.view, two.back.clone(), two.forward.clone());
    assert!(!saved.2.is_empty());
    let hit = prev_pdf::text::Hit::from(Rect::new(50., 60., 78., 71.));
    two.search.matches = [(0, hit.clone()), (1, hit)].into();
    for page in [0, 1] {
        let _ = two.update(PdfMessage::NextMatch);
        assert_eq!(two.search.matches[two.search.current.unwrap()].0, page);
        assert_eq!(
            (two.view, &two.back, &two.forward),
            (saved.0, &saved.1, &saved.2)
        );
    }
    let _ = two.update(PdfMessage::Forward);
    assert_eq!(two.current, 2);
}

#[test]
fn link_clicks_respect_selection_late_load_and_force_click_cancel() {
    let (_dir, mut v) = navigation_pdf();
    let (x, y) = v.layout.to_document(0, Point::new(55., 55.)).unwrap();
    v.links.insert(
        0,
        vec![link_at_55(LinkTarget::Uri("https://example.org".into()))],
    );
    for granularity in [Granularity::Character, Granularity::Word, Granularity::Line] {
        v.replace_selection(Some(TextSelection {
            anchor: (0, Point::new(50., 55.)),
            focus: (0, Point::new(80., 55.)),
            granularity,
        }));
        press_link(&mut v, x, y);
        let _ = v.update(PdfMessage::Release { x, y });
        assert_eq!(
            v.take_requests(),
            [Request::OpenUri("https://example.org".into())],
            "{granularity:?}"
        );
    }
    press_link(&mut v, x, y);
    let _ = v.update(PdfMessage::Drag { x: x + 10., y });
    let _ = v.update(PdfMessage::Release { x: x + 10., y });
    assert!(v.take_requests().is_empty());
    assert_ne!(v.selection().unwrap().anchor, v.selection().unwrap().focus);

    // Link loaded during press does not follow on release.
    let (_dir, mut late) = navigation_pdf();
    let (lx, ly) = late.layout.to_document(0, Point::new(55., 55.)).unwrap();
    let press = PdfMessage::Press {
        x: lx,
        y: ly,
        clicks: 1,
        link: late.link_at(lx, ly),
    };
    let _ = late.update(PdfMessage::LinksReady(
        0,
        vec![link_at_55(LinkTarget::Uri("https://example.org".into()))],
    ));
    assert!(late.link_at(lx, ly).is_some());
    let _ = late.update(press);
    let _ = late.update(PdfMessage::Release { x: lx, y: ly });
    assert!(late.take_requests().is_empty());

    // macOS force-click cancels link press before release and opens peek instead.
    {
        let (_dir, mut fc) = navigation_pdf();
        let (fx, fy) = fc.layout.to_document(0, Point::new(55., 55.)).unwrap();
        fc.links.insert(
            0,
            vec![link_at_55(LinkTarget::Page {
                index: 1,
                point: None,
            })],
        );
        press_link(&mut fc, fx, fy);
        let _ = fc.update(PdfMessage::CancelPress);
        let _ = fc.update(PdfMessage::Peek { x: fx, y: fy });
        let _ = fc.update(PdfMessage::Release { x: fx, y: fy });
        assert_eq!(
            (
                fc.current,
                fc.peek.as_ref().unwrap().page,
                fc.back.is_empty()
            ),
            (0, 1, true)
        );
    }
}

#[test]
fn history_back_forward_links_and_bounds() {
    for mode in [
        ViewMode::Continuous,
        ViewMode::SinglePage,
        ViewMode::TwoPages,
    ] {
        let (_dir, mut v) = navigation_pdf();
        let _ = v.update(PdfMessage::SetMode(mode));
        let _ = v.update(PdfMessage::Zoom(Zoom::To(1.75)));
        let zoom = v.layout.zoom;
        let _ = v.update(PdfMessage::NextPage);
        let _ = v.update(PdfMessage::ScrollBy {
            dx: 104.5,
            dy: 221.25,
        });
        let place = (v.current, v.view);
        assert!(
            place.0 > 0 && place.1.y > 0. && v.back.is_empty() && v.can_go_back(),
            "{mode:?}"
        );
        let _ = v.update(PdfMessage::Back);
        assert_eq!(
            (v.current, v.view.x, v.view.y, v.layout.zoom, v.mode),
            (0, 0., 0., zoom, mode)
        );
        assert!(!v.can_go_back() && v.can_go_forward());
        let _ = v.update(PdfMessage::Back);
        assert_eq!(v.forward.len(), 1);
        let _ = v.update(PdfMessage::Forward);
        assert_eq!(v.current, place.0);
        assert!(
            (v.view.y - place.1.y).abs() < 0.01
                && (v.view.x - place.1.x).abs() < 0.01
                && !v.can_go_forward(),
            "{mode:?}"
        );
    }

    // Following links remembers both ends and skips noop/dead destinations.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::ScrollBy { dx: 0., dy: 145.5 });
    let origin = v.view;
    let jump = |index, y| {
        PdfMessage::FollowLink(LinkTarget::Page {
            index,
            point: Some(Point::new(0., y)),
        })
    };
    let _ = v.update(jump(0, 362.));
    let within_page = v.view;
    assert!(within_page.y > origin.y);
    let _ = v.update(jump(2, 45.));
    let end = v.view;
    assert_eq!(v.current, 2);
    let _ = v.update(PdfMessage::Back);
    assert!((v.view.y - within_page.y).abs() < 0.01);
    let _ = v.update(jump(0, 362.));
    let _ = v.update(jump(99, 54.));
    assert!(
        v.can_go_forward(),
        "dead or identical link is not a new branch"
    );
    let _ = v.update(PdfMessage::Forward);
    assert!((v.view.y - end.y).abs() < 0.01);
    for expected in [within_page.y, origin.y, 0.] {
        let _ = v.update(PdfMessage::Back);
        assert!((v.view.y - expected).abs() < 0.01);
    }
    let _ = v.update(PdfMessage::Forward);
    assert!((v.view.y - origin.y).abs() < 0.01);
    let _ = v.update(jump(1, 123.));
    assert_eq!((v.current, v.can_go_forward()), (1, false));

    // Repeated returns to start stay bounded and deduplicated.
    let (_dir, mut b) = navigation_pdf();
    for _ in 0..HISTORY + 5 {
        let _ = b.update(PdfMessage::ScrollBy { dx: 0., dy: 104. });
        let _ = b.update(PdfMessage::Back);
    }
    assert!(b.forward.len() <= HISTORY && !b.forward.is_empty());
    let _ = b.update(PdfMessage::Forward);
    assert!((b.view.y - 104.).abs() < 0.01 && !b.can_go_forward());
}

#[test]
fn wave_one_direct_mutations_respect_locks_but_search_and_page_jumps_work() {
    use crate::ui::reading::controls::ViewLocks;
    let (_dir, mut v) = navigation_pdf();
    assert_eq!(v.locks, ViewLocks::default());
    let _ = v.update(PdfMessage::Zoom(Zoom::To(3.)));
    let locks = ViewLocks {
        zoom: true,
        horizontal: true,
        vertical: true,
    };
    v.set_locks(locks);
    let before = v.view;
    for msg in [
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
        let _ = v.update(msg);
        assert_eq!((v.view, v.layout.zoom), (before, 3.));
    }
    assert_eq!(v.edge_velocity(before.right(), before.bottom()), (0., 0.));
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert!(v.current == 1 && v.view.y > before.y);
    v.search.matches = [(2, Rect::new(50., 360., 78., 371.).into())].into();
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!(v.current, 2);
    let hit = v.view;
    v.set_locks(ViewLocks {
        vertical: false,
        ..locks
    });
    let _ = v.update(PdfMessage::Pan { dx: 10., dy: -40. });
    assert_eq!((v.view.x, v.view.y), (hit.x, hit.y - 40.));
    v.set_locks(ViewLocks {
        horizontal: false,
        ..locks
    });
    let _ = v.update(PdfMessage::Pan { dx: 10., dy: -40. });
    assert_eq!((v.view.x, v.view.y), (hit.x + 10., hit.y - 40.));
    assert_eq!(navigation_pdf().1.locks, ViewLocks::default());
}
