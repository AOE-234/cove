use super::*;

#[test]
fn shortcuts_conflict_updates_the_native_menu_accelerator() {
    // Use a separate process because the live key map is shared.
    const CHILD: &str = "COVE_NATIVE_CONFLICT_TEST";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed")
        );
        return;
    }
    let eraser = Action::Tool(shortcuts::ToolKey::Eraser);
    let mut draft = shortcuts::propose(
        &toml::Table::new(),
        Action::Tool(shortcuts::ToolKey::Pen),
        shortcuts::Change::Set(shortcuts::Binding::parse("E").unwrap()),
    )
    .unwrap();
    draft
        .resolve_next(Some(shortcuts::Binding::parse("Ctrl+Shift+J").unwrap()))
        .unwrap();
    assert!(shortcuts::configure(&draft.keys).is_empty());
    assert_eq!(
        accelerator(eraser),
        Some(Accelerator::new(Modifiers::SHIFT | COMMAND, Code::KeyJ))
    );
}

#[test]
fn shortcuts_leave_printable_letters_to_the_focused_view() {
    assert_eq!(
        menu_action("markup-tool-redact"),
        Some(Action::Tool(shortcuts::ToolKey::Redact))
    );
    assert_eq!(
        menu_action("redact"),
        Some(Action::Page(PageAction::Redact))
    );
    let key = shortcuts::Binding::parse("Ctrl+Shift+J").unwrap();
    assert_eq!(
        native_accelerator(&key),
        Some(Accelerator::new(Modifiers::SHIFT | COMMAND, Code::KeyJ))
    );
}
