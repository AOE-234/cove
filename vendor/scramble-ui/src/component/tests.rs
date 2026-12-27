use super::*;

/// A document view: it takes the wheel only while Command is held.
#[derive(Default)]
struct Zoomable {
    command: std::cell::Cell<bool>,
}

impl iced::advanced::Widget<&'static str, Theme, iced::Renderer> for Zoomable {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fixed(300.0), Length::Fixed(3000.0))
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(limits.resolve(
            Length::Fixed(300.0),
            Length::Fixed(3000.0),
            iced::Size::new(300.0, 3000.0),
        ))
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        _renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &iced::advanced::renderer::Style,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
    }

    fn update(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, &'static str>,
        _viewport: &iced::Rectangle,
    ) {
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                self.command.set(modifiers.command());
            }
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) if self.command.get() => {
                shell.publish("zoom");
                shell.capture_event();
            }
            _ => {}
        }
    }
}

/// A scrollable just scrolled keeps the wheel from its content for a moment.
#[test]
fn a_modifier_hands_the_wheel_back_to_the_content() {
    use iced::mouse::{self, ScrollDelta};
    use iced::{Event, Size, keyboard};
    let scroll = iced::widget::scrollable(Element::new(Zoomable::default())).height(200);
    let mut simulator =
        iced_test::Simulator::with_size(iced::Settings::default(), Size::new(300.0, 200.0), scroll);
    simulator.point_at(iced::Point::new(150.0, 100.0));
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    });
    let _ = simulator.simulate([wheel.clone()]);
    let _ = simulator.simulate([
        Event::Keyboard(keyboard::Event::ModifiersChanged(
            keyboard::Modifiers::COMMAND,
        )),
        wheel,
    ]);
    assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["zoom"]);
}

/// `view` as drawn at 2x in 300 by 200 points: one grey level a pixel.
fn drawn(view: Element<'_, &'static str>) -> Vec<Vec<u8>> {
    use iced::advanced::renderer::{Headless, Style};
    // Before the first drawing: another test may load them between two.
    let mut fonts = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap();
    font::files().for_each(|file| fonts.load_font(file));
    drop(fonts);
    let mut renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
        iced::Font::DEFAULT,
        16.into(),
        Some("tiny-skia"),
    ))
    .unwrap();
    let theme = Theme::Light;
    let mut ui = iced_runtime::UserInterface::build(
        view,
        iced::Size::new(300.0, 200.0),
        iced_runtime::user_interface::Cache::default(),
        &mut renderer,
    );
    let style = Style {
        text_color: iced::Color::BLACK,
    };
    ui.draw(
        &mut renderer,
        &theme,
        &style,
        iced::mouse::Cursor::Unavailable,
    );
    let pixels = renderer.screenshot(iced::Size::new(600, 400), 2.0, iced::Color::WHITE);
    let grey: Vec<u8> = pixels.chunks(4).map(|p| p[1]).collect();
    grey.chunks(600).map(<[u8]>::to_vec).collect()
}

#[test]
fn a_fields_resting_label_stands_where_its_value_will() {
    // The rows inside the box, clear of its outline and its raised label.
    let foot = |value| {
        let field = text_field("Lines", value, Backdrop::Surface, |input| input);
        let rows = drawn(field);
        let inked = |y: &usize| rows[*y][32..60].iter().any(|&level| level < 200);
        (32..98).rev().find(inked).unwrap()
    };
    assert_eq!(foot(""), foot("Lines"));
}

#[test]
fn a_contents_title_keeps_clear_of_its_pills_left_edge() {
    let row = outline_row("Hills".into(), 14.0, 13.0, None, false, Some("go"));
    let rows = drawn(row);
    let first = (0..600)
        .find(|&x| rows.iter().any(|row| row[x] < 128))
        .unwrap();
    // 14 points of indent, 10 of padding, then the H's own margin.
    assert!((48..52).contains(&first), "starts at pixel {first}");
}
