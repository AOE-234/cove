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
    let unpicked = pick(["Light", "Dark"], None, str::len).placeholder("Pick one");
    assert_eq!(unpicked.label, "Pick one");
    assert!(unpicked.placeholder);
    // A placeholder does not replace a value picked.
    let picked = pick(["Light"], Some("Light"), str::len).placeholder("Pick one");
    assert_eq!(picked.label, "Light");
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
    assert!(matches!(
        Entry::item("Prism", 2).badge(Icon::Flare),
        Entry::Item {
            badge: Some(Icon::Flare),
            ..
        }
    ));
}

#[test]
fn a_badge_widens_the_menu() {
    let plain = natural_width(&[Entry::item("Prism", 1)]);
    let badged = natural_width(&[Entry::item("Prism", 1).badge(Icon::Flare)]);
    assert_eq!(badged - plain, BADGE_ROOM);
}

#[test]
fn long_labels_end_in_an_ellipsis() {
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
fn window(look: Look) -> iced_test::Simulator<'static, &'static str> {
    holding(pick(["Light", "Dark"], Some("Light"), |shade| shade).look(look))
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
    for look in [Look::Quiet, Look::Outlined] {
        let mut simulator = window(look);
        assert!(simulator.find("Dark").is_err(), "closed at first");
        simulator.click("Light").expect("the button");
        simulator.click("Dark").expect("the menu's item");
        assert!(simulator.find("Dark").is_err(), "closed after choosing");
        assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["Dark"]);
    }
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
    let mut simulator = window(Look::Outlined);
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

#[test]
fn a_choice_kept_open_leaves_the_menu_open() {
    let mut simulator = holding(menu(
        "Style",
        vec![
            Entry::heading("Width"),
            Entry::item("Thin", "thin").keep_open(),
            Entry::divider(),
            Entry::item("Reset", "reset"),
        ],
    ));
    simulator.click("Style").expect("the button");
    assert!(simulator.find("Width").is_ok(), "the heading");
    simulator.click("Thin").expect("the kept open item");
    assert!(simulator.find("Thin").is_ok(), "still open");
    simulator.click("Reset").expect("the closing item");
    assert!(simulator.find("Thin").is_err(), "closed");
    assert_eq!(
        simulator.into_messages().collect::<Vec<_>>(),
        ["thin", "reset"]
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
fn swatches_send_their_colors() {
    let swatch = |color, message| Swatch {
        color,
        selected: false,
        message,
    };
    let mut simulator = holding(menu(
        "Color",
        vec![
            Entry::heading("Border"),
            Entry::swatches(
                vec![swatch(Some(Color::BLACK), "black"), swatch(None, "none")],
                6,
            )
            .keep_open(),
        ],
    ));
    simulator.click("Color").expect("the button");
    let heading = simulator.find("Border").expect("the heading").bounds();
    // The swatches start under the heading, at the menu's start less
    // their own padding.
    let top = heading.y + heading.height + 4.0 + 4.0;
    let start = heading.x - 16.0 + 12.0;
    for index in [0.0, 1.0] {
        simulator.point_at(Point::new(
            start + index * (SWATCH + SWATCH_GAP) + SWATCH / 2.0,
            top + 16.0,
        ));
        let _ = simulator.simulate(iced_test::simulator::click());
    }
    assert!(simulator.find("Border").is_ok(), "kept open");
    assert_eq!(
        simulator.into_messages().collect::<Vec<_>>(),
        ["black", "none"]
    );
}

#[test]
fn the_menu_fits_its_widest_entry() {
    let swatches = (0..6)
        .map(|_| Swatch {
            color: None,
            selected: false,
            message: (),
        })
        .collect();
    let entries = vec![Entry::heading("A"), Entry::swatches(swatches, 4)];
    assert_eq!(
        natural_width(&entries),
        4.0 * SWATCH + 3.0 * SWATCH_GAP + 24.0
    );
    assert_eq!(natural_width::<()>(&[Entry::divider()]), 0.0);
}
