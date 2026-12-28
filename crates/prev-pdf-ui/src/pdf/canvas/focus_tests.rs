use super::*;

#[test]
fn focus_loss_releases_command_hand() {
    let (_dir, viewer) = two_page_pdf_with_word();
    let mut input = canvas_input(&viewer, Cache::new());
    let at = iced::Point::new(140., 140.);
    let interaction = |state| match state {
        UiState::Updated {
            mouse_interaction, ..
        } => mouse_interaction,
        _ => panic!("no cursor"),
    };
    let normal = interaction(input(at, &[]).0);
    let held = Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::LOGO));
    assert_eq!(interaction(input(at, &[held]).0), mouse::Interaction::Grab);
    let (returned, _) = input(
        at,
        &[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Window(window::Event::Unfocused),
            Event::Window(window::Event::Focused),
        ],
    );
    assert_eq!(interaction(returned), normal);
}
