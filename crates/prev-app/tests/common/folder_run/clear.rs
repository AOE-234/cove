use super::*;
use iced::Rectangle;

fn overlap(a: Rectangle, b: Rectangle) -> bool {
    a.intersection(&b)
        .is_some_and(|r| r.width > 0.5 && r.height > 0.5)
}

fn notice_card(app: &mut App, text: &str) -> Rectangle {
    let label = label_bounds(app, text).unwrap_or_else(|| panic!("no notice {text}"));
    Rectangle::new(
        Point::new(label.x - 16., label.y - 8.),
        Size::new(label.width + 56., label.height + 16.),
    )
}

fn folder_parts(app: &mut App, edge: Edge, total: usize, drawer: bool) -> Vec<Rectangle> {
    let next = next_arrow(app, edge, total);
    let mut parts = vec![if edge.side() {
        Rectangle::new(
            Point::new(next.x - 15., next.y - 102.),
            Size::new(30., 123.),
        )
    } else {
        Rectangle::new(
            Point::new(next.x - 178., next.y - 19.),
            Size::new(206., 38.),
        )
    }];
    if drawer {
        let list = label_bounds(app, "List").unwrap();
        let bounds = app_folder(app).bounds.get();
        parts.push(match edge {
            Edge::Bottom => Rectangle::new(
                Point::new(bounds.x + 10., list.y - 10.),
                Size::new(bounds.width - 20., next.y - list.y),
            ),
            Edge::Top => Rectangle::new(
                Point::new(bounds.x + 10., next.y),
                Size::new(bounds.width - 20., 200.),
            ),
            Edge::Left | Edge::Right => Rectangle::new(
                Point::new(list.x - 170., list.y),
                Size::new(200., bounds.height - 80.),
            ),
        });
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
            for size in [Size::new(1000., 700.), Size::new(SMALLEST, 700.)] {
                app.frame(TITLE_BAR, size, false);
                for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
                    side(&mut app, Action::Edge(edge));
                    for drawer in [false, true] {
                        if drawer {
                            side(&mut app, Action::Panel);
                        }
                        app.settle(vec![]);
                        let card = notice_card(&mut app, TEXT);
                        let window = Rectangle::with_size(size);
                        assert!(
                            card.x >= 0. && card.x + card.width <= window.width,
                            "{name} {edge:?}: {card:?} leaves the window"
                        );
                        for part in folder_parts(&mut app, edge, files.len(), drawer) {
                            assert!(
                                !overlap(card, part),
                                "{name}, own {own}, {size:?}, {edge:?}, drawer {drawer}: \
                                 {card:?} covers {part:?}"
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
