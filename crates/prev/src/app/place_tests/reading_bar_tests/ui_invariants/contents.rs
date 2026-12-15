use super::*;
use prev_pdf::engine::{LinkTarget, OutlineItem};
use ui::resize::Drag;

const TITLE: &str = "Understanding coastal erosion and the movement of sand";

fn sample(width: f32) -> App {
    outlined(fixture(width))
}

/// `app` with its outline open beside it.
pub(super) fn outlined(mut app: App) -> App {
    let entry = |title: &str, index| OutlineItem {
        title: title.into(),
        target: Some(LinkTarget::Page { index, point: None }),
        children: vec![],
    };
    let mut branch = entry("The changing shoreline", 0);
    branch.children = vec![entry("Field notes", 1), entry("Sampling sites", 2)];
    let outline = vec![
        branch,
        entry(TITLE, 3),
        entry("Storm surge and tides", 4),
        entry("ملاحظات ميدانية عن حركة الرمال", 5),
        entry(
            "Interpreting the survey results over time and comparing the effects of storms across the region",
            6,
        ),
    ];
    let doc = app.doc();
    app.deliver(vec![
        Message::Pdf(doc, P::OutlineLoaded(1, 0, outline)),
        Message::Pdf(doc, P::ShowSidebar(Some(pdf_window::Sidebar::Contents))),
    ]);
    finish(&mut app);
    app
}

fn resize(app: &mut App, by: f32) {
    for drag in [Drag::Started, Drag::Moved(by), Drag::Ended] {
        app.deliver(vec![Message::Pdf(app.doc(), P::SidebarResized(drag))]);
    }
    finish(app);
}

fn title(app: &mut App) -> (String, Rectangle) {
    laid_out_labels(app)
        .into_iter()
        .find(|(s, _)| s.starts_with("Understanding"))
        .unwrap()
}

#[test]
fn ui_invariant_contents_reflows_on_resize_and_reveals_only_clipped_titles() {
    load_ui_fonts();
    let mut app = sample(1120.);
    let first = label_bounds(&mut app, "Field notes").unwrap();
    let second = label_bounds(&mut app, "Sampling sites").unwrap();
    let parent = label_bounds(&mut app, "The changing shoreline").unwrap();
    assert!((first.x - parent.x - 7.).abs() < 1.);
    assert!((second.y - first.y - 24.).abs() < 1.);
    let (normal, rect) = title(&mut app);
    assert_eq!(normal.replace('\n', " "), TITLE);
    assert!((2..=3).contains(&normal.lines().count()));
    assert!(rect.height > first.height);
    resize(&mut app, -16.);
    let (narrow, rect) = title(&mut app);
    assert!(narrow.ends_with('…') && !narrow.contains('\n'), "{narrow}");
    premium_audit::hover_until_tip(&mut app, rect.center());
    assert!(label_bounds(&mut app, TITLE).is_some());
    move_pointer(&mut app, iced::Point::new(500., 400.));
    resize(&mut app, 260.);
    assert_eq!(title(&mut app).0, TITLE);
    toolbar_click_label(&mut app, TITLE);
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().current, 3);
    let branch = label_bounds(&mut app, "The changing shoreline").unwrap();
    for visible in [false, true] {
        toolbar_click(&mut app, iced::Point::new(14., branch.center_y()));
        assert_eq!(label_bounds(&mut app, "Field notes").is_some(), visible);
    }
}

pub(super) fn pictures(out: &Path, light: &Theme, dark: &Theme) {
    let mut app = sample(1380.);
    for (theme, mode) in [(light, "light"), (dark, "dark")] {
        render_with_theme(
            &mut app,
            theme.clone(),
            out,
            &format!("51-contents-wide-{mode}.png"),
        );
    }
    resize(&mut app, -16.);
    let (_, rect) = title(&mut app);
    premium_audit::hover_until_tip(&mut app, rect.center());
    render_with_theme(&mut app, light.clone(), out, "51-contents-hover-light.png");
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    toolbar_click_label(&mut app, "Reading Locks");
    toolbar_click_label(&mut app, "Lock Zoom");
    for (theme, mode) in [(light, "light"), (dark, "dark")] {
        render_with_theme(
            &mut app,
            theme.clone(),
            out,
            &format!("51-reading-locks-{mode}.png"),
        );
    }
}
