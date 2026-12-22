//! One menu item, with its label and shortcut.
use super::*;

fn action_of(id: &str) -> Option<Action> {
    ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .map(|(_, action)| *action)
}

/// The item for action `id`, with its label and shortcut, recorded so
/// [`sync_menu_state`] can enable or disable it dynamically.
pub(super) fn item(
    id: &'static str,
    label: String,
    items: &mut HashMap<&'static str, MenuItem>,
) -> MenuItem {
    let key = action_of(id).and_then(accelerator);
    let entry = MenuItem::with_id(id, label, true, key);
    items.insert(id, entry.clone());
    entry
}

/// Show single-letter shortcuts without making AppKit intercept typing.
pub(super) fn tool_label(title: String, action: Action) -> String {
    if accelerator(action).is_some() {
        title
    } else {
        shortcuts::hint(title, action)
    }
}

/// Copy, Paste and Select All: the system's own items while they keep
/// their standard shortcuts, so text fields still get those keys; prev's,
/// with the shortcut the settings give, when that changed.
pub(super) fn standard(
    id: &'static str,
    label: String,
    system: fn(Option<&str>) -> PredefinedMenuItem,
    standard: Code,
    items: &mut HashMap<&'static str, MenuItem>,
) -> Box<dyn IsMenuItem> {
    let action = action_of(id);
    let unchanged = action
        .and_then(accelerator)
        .is_some_and(|key| key == Accelerator::new(Modifiers::META, standard));
    if unchanged {
        Box::new(system(Some(&label)))
    } else {
        Box::new(item(id, label, items))
    }
}

/// Next File or Previous File, with the key that steps while nothing is typed.
pub(super) fn stepper(next: bool, items: &mut HashMap<&'static str, MenuItem>) -> MenuItem {
    let (id, label, action) = if next {
        (
            "next-file",
            crate::fl!("folder-next-file"),
            Action::NextFile,
        )
    } else {
        let label = crate::fl!("folder-previous-file");
        ("previous-file", label, Action::PreviousFile)
    };
    item(id, tool_label(label, action), items)
}
