use super::*;
use prev_test_kit::EVERY_READER;

#[derive(Default)]
struct Visible {
    geometry: GeometryTree,
    clip: Option<Rectangle>,
    next_clip: Option<Rectangle>,
}

impl Operation for Visible {
    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: Rectangle) {
        self.geometry.container(id, bounds);
    }
    fn scrollable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        _: Rectangle,
        _: iced::Vector,
        _: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.next_clip = Some(bounds);
    }
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        let old = self.clip;
        if let Some(view) = self.next_clip.take() {
            self.clip = Some(view);
        }
        let pushed = self.geometry.pending.take();
        if let Some(parent) = pushed {
            self.geometry.active.push(parent);
        }
        visit(self);
        if pushed.is_some() {
            self.geometry.active.pop();
        }
        self.clip = old;
    }
    fn text(&mut self, id: Option<&iced::widget::Id>, bounds: Rectangle, content: &str) {
        if self.clip.is_none_or(|clip| clip.intersects(&bounds)) {
            self.geometry.text(id, bounds, content);
        }
    }
}

fn visible(app: &mut App) -> GeometryTree {
    let mut check = Visible::default();
    app.operate(&mut check);
    check.geometry
}

#[test]
fn controls_stay_in_the_window_and_clear_of_the_window_buttons() {
    ui::motion::set_reduced(true);
    for name in EVERY_READER.into_iter().chain(["start", "settings"]) {
        let mut app = match name {
            "pdf" => fixture(760.),
            "md" => markdown_app(760.),
            "png" => photo_app(760.),
            "svg" => svg_app(760.),
            "start" => start_app(760., false),
            "settings" => {
                open_settings_tab(start_app(760., false), settings_view::SettingsTab::General)
            }
            _ => unreachable!(),
        };
        let mut seen = 0;
        for width in [420., 540., 760., 1728.] {
            app.frame(TITLE_BAR, Size::new(width, 780.), false);
            app.settle(vec![]);
            let scene = format!("{name} {width}");
            assert_scene_text_enclosure(&mut app, &scene);
            let mut geo = visible(&mut app);
            if name == "settings" {
                let mut start = start_app(width, false);
                start.frame(TITLE_BAR, app.size, false);
                let behind = visible(&mut start);
                geo.texts.retain(|entry| !behind.texts.contains(entry));
                geo.text_ancestors.retain(|(label, bounds, _)| {
                    !behind.texts.iter().any(|(s, b)| s == label && b == bounds)
                });
                assert!(!geo.texts.is_empty());
            }
            let lights = Rectangle {
                x: 0.,
                y: 18.,
                width: 79.,
                height: 18.,
            };
            let mut controls = Vec::new();
            for (_, _, parents) in &geo.text_ancestors {
                let Some(&button) = parents
                    .iter()
                    .rev()
                    .find(|r| (22. ..=48.).contains(&r.height) && (22. ..=180.).contains(&r.width))
                else {
                    continue;
                };
                if controls.contains(&button)
                    || button.y >= app.size.height
                    || button.y + button.height <= 0.
                {
                    continue;
                }
                assert!(
                    button.x >= -1.
                        && button.x + button.width <= width + 1.
                        && button.y >= -1.
                        && button.y + button.height <= app.size.height + 1.
                        && !button.intersects(&lights),
                    "{scene}: {button:?}"
                );
                for prior in &controls {
                    if let Some(hit) = button.intersection(prior) {
                        assert!(
                            hit.width <= 1.5 || hit.height <= 1.5 || hit == button || hit == *prior,
                            "{scene}: controls {button:?} and {prior:?} overlap"
                        );
                    }
                }
                controls.push(button);
            }
            seen += controls.len();
            let mut labels = Vec::new();
            for (text, r) in &geo.texts {
                if text.trim().is_empty()
                    || r.width <= 0.
                    || r.height <= 0.
                    || r.y >= app.size.height
                    || r.y + r.height <= 0.
                {
                    continue;
                }
                assert!(
                    !r.intersects(&lights),
                    "{scene}: {text} {r:?} covers the window buttons"
                );
                if r.y < 54. || name == "settings" || name == "start" {
                    assert!(r.y >= -1., "{scene}: {text} {r:?}");
                    for (other, b) in &labels {
                        if let Some(hit) = r.intersection(b) {
                            assert!(
                                hit.width <= 1.5 || hit.height <= 1.5,
                                "{scene}: {text} {r:?} overlaps {other} {b:?}"
                            );
                        }
                    }
                    labels.push((text, *r));
                }
            }
        }
        assert!(seen > 0, "{name}: no controls");
    }
}

#[test]
fn picture_search_fits_and_both_arrows_answer_across_widths() {
    for mut app in [photo_app(760.), svg_app(760.)] {
        for width in [420., 520., 640., 760., 900., 1100., 1312., 1728.] {
            app.frame(TITLE_BAR, Size::new(width, 420.), false);
            app.shortcut(Action::Find);
            app.send_image(I::SearchChanged("glycogenesis".into()));
            finish(&mut app);
            let field = search_text::search_box(&mut app).unwrap();
            let needed = search_text::measure("glycogenesis", ui::reading::SEARCH_TEXT).ceil() + 2.;
            assert!(
                field.width >= needed && field.x >= 0. && field.x + field.width <= width,
                "{width}: {field:?} needs {needed}"
            );
            let mut arrows = [false; 2];
            for x in (field.x as usize..width as usize).step_by(6) {
                for msg in app.mouse_click(iced::Point::new(x as f32, field.center_y())) {
                    if let Message::Image(id, I::StepMatch { previous }) = msg {
                        assert_eq!(id, app.doc());
                        arrows[usize::from(previous)] = true;
                    }
                }
                if arrows == [true, true] {
                    break;
                }
            }
            assert_eq!(arrows, [true, true], "{width}: {field:?}");
        }
    }
}

#[test]
fn the_bottom_folder_bar_leaves_room_for_the_whole_picture() {
    for ext in EVERY_READER
        .into_iter()
        .filter(|ext| matches!(*ext, "png" | "svg"))
    {
        let mut app = continuity::folder_reader(ext);
        app.frame(TITLE_BAR, Size::new(760., 280.), false);
        app.shortcut(Action::ZoomToFit);
        finish(&mut app);
        let bar = label_bounds(&mut app, "1 of 2").unwrap();
        let view = app.scroller().0;
        let picture = app
            .prev
            .images_mut(app.doc())
            .unwrap()
            .placement()
            .unwrap()
            .image;
        let bottom = view.y + picture.y + picture.height;
        assert!(
            picture.height > 0. && bottom <= bar.center_y() - 18.,
            "{ext}: picture ends at {bottom}, bar {bar:?}"
        );
    }
}
