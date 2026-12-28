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

/// The system's own item keeps its action and its Globe-F shortcut.
pub(super) fn full_screen() -> PredefinedMenuItem {
    let title = MenuState::default().full_screen_title();
    let entry = PredefinedMenuItem::fullscreen(Some(&title));
    FULL_SCREEN.set(Some(entry.clone()));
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

/// Tools ▸ Format: what the Markdown editor's formatting bar offers.
pub(super) fn format_menu(items: &mut HashMap<&'static str, MenuItem>) -> muda::Result<Submenu> {
    let menu = Submenu::new("Format", true);
    for &(action, id) in shortcuts::NAMES {
        if !matches!(action, Action::Format(_)) {
            continue;
        }
        if action == Action::Format(Format::Code) {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        let title = shortcuts::title(action);
        let entry = MenuItem::with_id(id, title, true, accelerator(action));
        menu.append(&entry)?;
        items.insert(id, entry);
    }
    Ok(menu)
}

/// The Inspector's item, and the one that stands in for it while Italic has
/// its key. A key cannot be taken off an item once it has one.
pub(super) fn inspector(items: &mut HashMap<&'static str, MenuItem>) -> [MenuItem; 2] {
    let usual = item("inspector", crate::fl!("menu-inspector"), items);
    let italic = accelerator(Action::Format(Format::Italic));
    let key = accelerator(Action::Inspector).filter(|key| Some(*key) != italic);
    let stand_in = MenuItem::with_id("inspector:editing", usual.text(), true, key);
    items.insert("inspector:editing", stand_in.clone());
    [usual, stand_in]
}

impl FormatMenus {
    pub(super) fn give_italic_its_key(&self, formatting: bool) -> muda::Result<()> {
        let [usual, stand_in] = &self.inspector;
        let (out, shown) = if formatting {
            (usual, stand_in)
        } else {
            (stand_in, usual)
        };
        let items = self.view.items();
        let Some(at) = items.iter().position(|item| item.id() == out.id()) else {
            return Ok(());
        };
        self.view.insert(shown, at)?;
        self.view.remove(out)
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
