use super::laser_bar_drag::{batch, laser_red};
use super::*;

#[test]
fn one_pointer_shows_across_every_edge_with_the_laser() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut wrong = Vec::new();
    for ext in prev_test_kit::EVERY_READER {
        for view in ["one page", "full screen", "Split View"] {
            let mut app = continuity::tall_reader(ext);
            let (title, size) = match view {
                "full screen" => (0., Size::new(1512., 850.)),
                _ => (TITLE_BAR, Size::new(1240., 700.)),
            };
            app.frame(title, size, title == 0.);
            if view == "Split View" {
                show_again(&mut app);
            }
            finish(&mut app);
            app.shortcut(Action::LaserPointer);
            draw_only(&mut app, &cove_theme(false));
            let panes = app.scrollers().into_iter().map(|(at, ..)| at);
            let panes: Vec<_> = panes.filter(|at| at.width > 300.).collect();
            assert_eq!(panes.len(), 1 + usize::from(view == "Split View"));
            for pane in panes {
                let position = pane.center();
                let moved = mouse::Event::CursorMoved { position };
                batch(&mut app, position, vec![moved]);
                assert!(
                    reading_cursor(&mut app) == mouse::Interaction::Hidden
                        && laser_red(&mut app) > 0,
                    "{ext}, {view}: no laser"
                );
                let (far, y) = (pane.x + pane.width, pane.center_y() + 40.);
                for inset in [2., 6., 11., 14., 17., 21., 25.] {
                    for (edge, position) in [
                        ("right", iced::Point::new(far - inset, y)),
                        ("left", iced::Point::new(pane.x + inset, y)),
                    ] {
                        for position in [pane.center(), position] {
                            batch(
                                &mut app,
                                position,
                                vec![mouse::Event::CursorMoved { position }],
                            );
                        }
                        let hidden = reading_cursor(&mut app) == mouse::Interaction::Hidden;
                        if hidden != (laser_red(&mut app) > 0) {
                            wrong.push(format!("{ext}, {view}, {edge} {inset}: {hidden}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "pointer hidden:\n{}", wrong.join("\n"));
}
