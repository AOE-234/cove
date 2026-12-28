use super::*;
use iced::Rectangle;

fn overlap(a: Rectangle, b: Rectangle) -> bool {
    a.intersection(&b)
        .is_some_and(|r| r.width > 0.5 && r.height > 0.5)
}

/// The outermost box around such a text that does not fill the page.
fn card(app: &mut App, is: impl Fn(&str, Rectangle) -> bool) -> Rectangle {
    // The bar over the page has 54 points.
    let page = app.size;
    let texts = reading::inspect_geometry(app).text_ancestors;
    let mut cards = texts.iter().rev().filter_map(|(text, _, around)| {
        let own = |r: &&Rectangle| r.width < page.width - 12. || r.height < page.height - 66.;
        around.iter().find(own).filter(|r| is(text, **r))
    });
    *cards.next().expect("a card")
}

fn folder_parts(app: &mut App, edge: Edge, total: usize, drawer: bool) -> Vec<Rectangle> {
    let next = next_arrow(app, edge, total);
    let (total, of) = (total.to_string(), format!(" of {total}"));
    let counts = |text: &str| text == total || text.ends_with(&of);
    let mut parts = vec![card(app, |text, r| counts(text) && r.contains(next))];
    if drawer {
        parts.push(card(app, |text, _| text == "List"));
    }
    parts
}

#[test]
fn notices_stay_clear_of_the_folder_bar_and_its_drawer() {
    const TEXT: &str = "Couldn’t save edits. Save a copy before moving on.";
    let _guard = options();
    let files = [
        ("1.pdf", form_pdf()),
        ("2.png", ImageFixture::png(300, 200, [190, 90, 50, 255])),
        ("3.svg", ImageFixture::svg(false).into_bytes()),
        ("4.md", b"# Work\n\nText".to_vec()),
    ];
    for (i, (name, _)) in files.iter().enumerate() {
        let mut app = class(&files, &[]);
        for (next, _) in &files[1..=i] {
            step(&mut app, true);
            land(&mut app, next);
        }
        assert_eq!(at(&app), *name);
        for own in [true, false] {
            if own {
                app.window_mut().active_tab_mut().notice = Some(TEXT.into());
            } else {
                app.window_mut().active_tab_mut().notice = None;
                let Content::Document(d) = &mut app.window_mut().active_tab_mut().content else {
                    panic!()
                };
                if let Some(pdf) = &mut d.pdf {
                    pdf.notice = Some(TEXT.into());
                } else if let Some(image) = &mut d.images {
                    image.notice = Some(TEXT.into());
                } else if let Some(md) = &mut d.markdown {
                    md.notice = Some(TEXT.into());
                }
            }
            for size in [Size::new(1000., 700.), Size::new(420., 700.)] {
                app.frame(28., size, false);
                for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
                    side(&mut app, Action::Edge(edge));
                    for drawer in [false, true] {
                        if drawer {
                            side(&mut app, Action::Panel);
                        }
                        app.settle(vec![]);
                        let notice = card(&mut app, |text, _| text == TEXT);
                        let window = Rectangle::with_size(size);
                        assert!(
                            notice.x >= 0. && notice.x + notice.width <= window.width,
                            "{name} {edge:?}: {notice:?} leaves the window"
                        );
                        for part in folder_parts(&mut app, edge, files.len(), drawer) {
                            assert!(
                                !overlap(notice, part),
                                "{name}, own {own}, {size:?}, {edge:?}, drawer {drawer}: \
                                 {notice:?} covers {part:?}"
                            );
                        }
                        if drawer {
                            side(&mut app, Action::ClosePanel);
                        }
                    }
                }
            }
        }
        side(&mut app, Action::Edge(Edge::Bottom));
    }
}

#[test]
fn checkmarks_stay_clear_of_the_scroll_bar() {
    let _guard = options();
    let names: Vec<String> = (1..=40).map(|i| format!("Student {i:02}.md")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|n| (n.as_str(), b"# Work".to_vec()))
        .collect();
    let mut app = class(&files, &[]);
    if !app_folder(&app).prefs.checkmarks {
        side(&mut app, Action::Checkmarks);
    }
    let check = |app: &mut App, place: &str| {
        app.settle(vec![]);
        let row = laid_out_labels(app)
            .into_iter()
            .rfind(|(t, _)| t.contains("Student 02"))
            .unwrap_or_else(|| panic!("{place} lists no files"))
            .1;
        let list = app
            .scrollers()
            .into_iter()
            .filter(|(view, content, _)| {
                content.height > view.height && view.contains(row.center())
            })
            .min_by(|a, b| a.0.width.total_cmp(&b.0.width))
            .unwrap()
            .0;
        let lane = list.x + list.width - 11.;
        for from_lane in [25., 6.] {
            let at = Point::new(lane - from_lane, row.center_y());
            let ticks = app.mouse_click(at).iter().any(|message| {
                let Message::Markdown(_, Md::Side(side)) = message else {
                    return false;
                };
                matches!(side.take::<Action>(), Some(Action::Tick(_)))
            });
            assert!(
                ticks,
                "{place}: no checkmark {from_lane} pt before the lane"
            );
        }
    };
    side(&mut app, Action::List(true));
    side(&mut app, Action::Panel);
    check(&mut app, "the drawer");
    side(&mut app, Action::List(false));
    side(&mut app, Action::ClosePanel);
    side(&mut app, Action::Sidebar);
    check(&mut app, "the sidebar");
    side(&mut app, Action::Sidebar);
    app.send_markdown(Md::Name(true));
    if !app_folder(&app).prefs.expanded {
        side(&mut app, Action::Expand);
    }
    check(&mut app, "the file name menu");
    side(&mut app, Action::Expand);
    side(&mut app, Action::Checkmarks);
}
