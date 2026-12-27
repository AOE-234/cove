use super::*;

#[test]
fn an_uncontrolled_menu_opens_and_closes_beside_an_open_sibling() {
    use iced::advanced::{clipboard, renderer::Headless};
    use iced_runtime::UserInterface;

    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        font::TEXT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    // The right menu stays open even when an outside press asks it to close.
    let left = menu("Style", vec![Entry::item("Thin", "thin")]);
    let right = menu("Paper", vec![Entry::item("Night", "night")]).open(true, |_| "toggle");
    let mut ui = UserInterface::build(
        iced::widget::row![left, right].spacing(80),
        Size::new(480., 320.),
        Default::default(),
        &mut renderer,
    );
    let mut press = |position| {
        let (state, _) = ui.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            ))],
            Cursor::Available(position),
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        state.has_layout_changed()
    };
    let button = Point::new(10., 10.);
    let opened = press(button);
    assert!(
        press(Point::new(450., 290.)),
        "outside press closed the menu"
    );
    assert!(opened, "the menu opened");
    assert!(press(button), "the menu reopened");
    assert!(press(button), "the button closed the menu");
}

#[test]
fn picks_mark_the_one_selected() {
    let dropdown = pick(["Light", "Dark"], Some("Dark"), str::len);
    assert_eq!(dropdown.label, "Dark");
    assert!(!dropdown.placeholder);
    let checked: Vec<bool> = dropdown
        .entries
        .iter()
        .map(|entry| matches!(entry, Entry::Item { checked: true, .. }))
        .collect();
    assert_eq!(checked, [false, true]);
    assert!(pick(["Light", "Dark"], None, str::len).placeholder);
}

#[test]
fn entries_take_icons_and_checks() {
    let entry = Entry::item("Remove column", 1)
        .icon(Icon::Close)
        .checked(true);
    assert!(matches!(
        entry,
        Entry::Item {
            icon: Some(Icon::Close),
            checked: true,
            ..
        }
    ));
    assert!(matches!(
        Entry::<u8>::divider().icon(Icon::Close),
        Entry::Divider
    ));
}

/// Loads the bundled fonts, so that another test loading them meanwhile
/// cannot change a width between two measurements.
fn load_fonts() {
    let mut system = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap();
    font::files().for_each(|file| system.load_font(file));
}

#[test]
fn long_labels_end_in_an_ellipsis() {
    load_fonts();
    let label = "Stream input 1 from the stage box";
    let width = font::measure(label, Type::LabelLarge);
    assert_eq!(fit(label, Type::LabelLarge, width), label);
    let fitted = fit(label, Type::LabelLarge, width / 2.0);
    assert!(fitted.ends_with('…'), "{fitted}");
    assert!(font::measure(&fitted, Type::LabelLarge) <= width / 2.0);
    assert!(fitted.len() > "…".len() + 4, "{fitted}");
    assert_eq!(fit(label, Type::LabelLarge, 0.0), "…");
}

/// A window with a drop-down picking a shade and a word beside it.
fn window() -> iced_test::Simulator<'static, &'static str> {
    holding(pick(["Light", "Dark"], Some("Light"), |shade| shade))
}

/// A window with `dropdown` and a word beside it.
fn holding(dropdown: Dropdown<&'static str>) -> iced_test::Simulator<'static, &'static str> {
    let content = iced::widget::row![dropdown, iced::widget::text("Aside")]
        .spacing(40)
        .padding(20);
    iced_test::Simulator::with_size(
        iced::Settings {
            fonts: font::files().collect(),
            default_font: font::TEXT,
            ..iced::Settings::default()
        },
        Size::new(400.0, 300.0),
        content,
    )
}

#[test]
fn a_choice_sends_its_message_and_closes_the_menu() {
    let mut simulator = window();
    assert!(simulator.find("Dark").is_err(), "closed at first");
    simulator.click("Light").expect("the button");
    simulator.click("Dark").expect("the menu's item");
    assert!(simulator.find("Dark").is_err(), "closed after choosing");
    assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["Dark"]);
}

#[test]
fn a_tooltip_on_the_button_gives_way_to_the_open_menu() {
    let dropdown = pick(["Light", "Dark"], Some("Light"), |shade| shade);
    let content = iced::widget::row![
        iced::widget::tooltip(
            dropdown,
            iced::widget::text("Pick a shade"),
            iced::widget::tooltip::Position::Bottom,
        ),
        iced::widget::text("Aside"),
    ]
    .spacing(40)
    .padding(20);
    let mut simulator = iced_test::Simulator::with_size(
        iced::Settings {
            fonts: font::files().collect(),
            default_font: font::TEXT,
            ..iced::Settings::default()
        },
        Size::new(400.0, 300.0),
        content,
    );
    let button = simulator.find("Light").expect("the button").bounds();
    let hover = |simulator: &mut iced_test::Simulator<'_, &str>| {
        simulator.point_at(button.center());
        let _ = simulator.simulate([Event::Mouse(mouse::Event::CursorMoved {
            position: button.center(),
        })]);
    };
    hover(&mut simulator);
    assert!(simulator.find("Pick a shade").is_ok(), "shown on hover");
    simulator.click("Light").expect("the button");
    assert!(simulator.find("Dark").is_ok(), "open");
    assert!(
        simulator.find("Pick a shade").is_err(),
        "hidden while the menu is open"
    );
    let _ = simulator.tap_key(keyboard::key::Named::Escape);
    hover(&mut simulator);
    assert!(
        simulator.find("Pick a shade").is_err(),
        "suppressed until leaving"
    );
    let outside = simulator.find("Aside").unwrap().bounds().center();
    simulator.point_at(outside);
    let _ = simulator.simulate([Event::Mouse(mouse::Event::CursorMoved {
        position: outside,
    })]);
    hover(&mut simulator);
    assert!(
        simulator.find("Pick a shade").is_ok(),
        "back after re-entering"
    );
}

#[test]
fn escape_a_click_outside_or_the_button_closes_the_menu() {
    let mut simulator = window();
    let open = |simulator: &mut iced_test::Simulator<'_, &str>| {
        simulator.click("Light").expect("the button");
        assert!(simulator.find("Dark").is_ok(), "open");
    };
    open(&mut simulator);
    let _ = simulator.tap_key(keyboard::key::Named::Escape);
    assert!(simulator.find("Dark").is_err(), "closed by Escape");
    open(&mut simulator);
    simulator.click("Aside").expect("the word beside");
    assert!(simulator.find("Dark").is_err(), "closed by a click outside");
    open(&mut simulator);
    simulator.click("Light").expect("the button");
    assert!(simulator.find("Dark").is_err(), "closed by the button");
    assert_eq!(simulator.into_messages().count(), 0);
}

/// A picture's small action, such as Delete, keeps the menu open for the
/// next one; choosing the picture itself closes it.
#[test]
fn a_picture_action_leaves_the_menu_open() {
    let picture = iced::widget::image::Handle::from_rgba(2, 1, vec![0; 8]);
    let entries = vec![
        Entry::heading("Saved"),
        Entry::picture(picture, "Mine", "use").action(Icon::Close, "Delete", "delete"),
    ];
    let mut simulator = holding(menu("Signature", entries));
    simulator.click("Signature").expect("the button");
    let label = simulator.find("Mine").expect("the picture").bounds();
    simulator
        .click(Icon::Close.codepoint().to_string().as_str())
        .expect("the action");
    assert!(simulator.find("Saved").is_ok(), "still open");
    simulator.point_at(label.center());
    let _ = simulator.simulate(iced_test::simulator::click());
    assert!(simulator.find("Saved").is_err(), "closed");
    assert_eq!(
        simulator.into_messages().collect::<Vec<_>>(),
        ["delete", "use"]
    );
}

#[test]
fn the_app_can_keep_whether_the_menu_is_open() {
    let toggle = |open| if open { "open" } else { "close" };
    let entries = || vec![Entry::item("Thin", "thin"), Entry::note("Nothing more")];
    // Closed, a press asks to open it, and it waits for the app.
    let mut simulator = holding(menu("Style", entries()).open(false, toggle));
    simulator.click("Style").expect("the button");
    assert!(simulator.find("Thin").is_err(), "the app opens it");
    assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["open"]);
    // Open, a choice asks to close it.
    let mut simulator = holding(menu("Style", entries()).open(true, toggle));
    assert!(simulator.find("Nothing more").is_ok(), "the note");
    simulator.click("Thin").expect("the item");
    assert_eq!(
        simulator.into_messages().collect::<Vec<_>>(),
        ["thin", "close"]
    );
    // And so do Escape and the button.
    let mut simulator = holding(menu("Style", entries()).open(true, toggle));
    let _ = simulator.tap_key(keyboard::key::Named::Escape);
    simulator.click("Style").expect("the button");
    assert_eq!(
        simulator.into_messages().collect::<Vec<_>>(),
        ["close", "close"]
    );
}

#[test]
fn the_menu_fits_its_widest_entry() {
    load_fonts();
    let wide = "The longest entry in the menu";
    let entries = [Entry::heading("A"), Entry::item(wide, ()), Entry::divider()];
    assert_eq!(
        natural_width(&entries),
        font::measure(wide, Type::LabelLarge) + ROW_ROOM
    );
    assert_eq!(natural_width::<()>(&[Entry::divider()]), 0.0);
}

#[test]
fn a_press_another_widget_took_leaves_the_menu_closed() {
    use iced::advanced::{clipboard, renderer::Headless};

    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        font::TEXT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    for taken in [true, false] {
        let mut button: Element<'_, bool> = menu("Style", vec![Entry::item("Thin", true)])
            .open(false, |open| open)
            .into();
        let mut tree = Tree::new(&button);
        let limits = layout::Limits::new(Size::ZERO, Size::new(200.0, 60.0));
        let node = button.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        if taken {
            shell.capture_event();
        }
        button.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Layout::new(&node),
            Cursor::Available(Point::new(10.0, 10.0)),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &node.bounds(),
        );
        assert_eq!(messages.is_empty(), taken);
    }
}
