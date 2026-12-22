//! The editor works on a proposed copy. Recording or cancelling never changes
//! dispatch, and a reset that would take another shortcut also needs consent.
use super::super::reading::actions::Shape;
use super::*;
use prev_store::settings::SplitOrientation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKey {
    Pen,
    Highlight,
    Underline,
    Strike,
    Squiggly,
    Note,
    Text,
    Area,
    Shape,
    Draw(Shape),
    Eraser,
    StrokeEraser,
    Redact,
    Signature,
    Stamp,
}

impl ToolKey {
    pub fn photo(self) -> bool {
        !matches!(
            self,
            Self::Highlight
                | Self::Underline
                | Self::Strike
                | Self::Squiggly
                | Self::Note
                | Self::Redact
        )
    }
}

pub const TOOLS: &str = "Markup & Grading Tools";
pub const READING: &str = "Reading & Navigation";
pub const VIEW: &str = "View & Split View";
pub const DOCUMENT: &str = "Document & Window";
pub const GROUPS: [&str; 4] = [TOOLS, READING, VIEW, DOCUMENT];

/// One catalog for the settings file, shortcut list and collision messages.
/// Protected actions keep their standard bindings and stay out of the editor.
macro_rules! catalog {
    ($($group:expr => [$($action:expr, $name:literal, $title:literal;)*])*) => {
        pub const NAMES: &[(Action, &str)] = &[$($(($action, $name),)*)*];
        pub const CATALOG: &[(Action, &str, &str)] = &[$($(($action, $group, $title),)*)*];
    };
}

catalog! {
    TOOLS => [
        Action::Pointer(true), "pointer-hand", "Hand";
        Action::Pointer(false), "pointer-cursor", "Cursor";
        Action::LaserPointer, "laser-pointer", "Laser Pointer";
        Action::Tool(ToolKey::Pen), "pen", "Pen (Freehand)";
        Action::Tool(ToolKey::Highlight), "highlight", "Highlight";
        Action::Tool(ToolKey::Underline), "underline", "Underline";
        Action::Tool(ToolKey::Strike), "strikethrough", "Strikethrough";
        Action::Tool(ToolKey::Squiggly), "squiggly", "Squiggly Underline";
        Action::Tool(ToolKey::Note), "add-note", "Add Note";
        Action::Tool(ToolKey::Text), "text-box", "Text Box";
        Action::Tool(ToolKey::Eraser), "eraser", "Circle Eraser";
        Action::Tool(ToolKey::StrokeEraser), "stroke-eraser", "Stroke Eraser";
        Action::Tool(ToolKey::Shape), "shape", "Last Shape";
        Action::Tool(ToolKey::Draw(Shape::Arrow)), "arrow", "Arrow";
        Action::Tool(ToolKey::Draw(Shape::Line)), "line", "Line";
        Action::Tool(ToolKey::Draw(Shape::Rectangle)), "rectangle", "Rectangle";
        Action::Tool(ToolKey::Draw(Shape::RoundedRectangle)), "rounded-rectangle", "Rounded Rectangle";
        Action::Tool(ToolKey::Draw(Shape::Oval)), "oval", "Oval";
        Action::Tool(ToolKey::Draw(Shape::Star)), "star", "Star";
        Action::Tool(ToolKey::Draw(Shape::Polygon)), "polygon", "Polygon";
        Action::Tool(ToolKey::Draw(Shape::SpeechBubble)), "speech-bubble", "Speech Bubble";
        Action::Tool(ToolKey::Draw(Shape::Loupe)), "loupe", "Loupe";
        Action::Tool(ToolKey::Draw(Shape::Mask)), "mask", "Mask";
        Action::Tool(ToolKey::Signature), "signature", "Signatures";
        Action::Tool(ToolKey::Stamp), "stamp", "Paste Image Stamp";
        Action::Tool(ToolKey::Area), "select-area", "Select Area";
        Action::Tool(ToolKey::Redact), "redact", "Mark for Redaction";
        Action::Crop, "crop", "Crop";
        Action::ShowMarkup, "markup", "Show Markup Toolbar";
    ]
    READING => [
        Action::Find, "find", "Find";
        Action::ShowAllResults, "show-all-results", "Show All Results";
        Action::FindNext, "find-next", "Find Next";
        Action::FindPrevious, "find-previous", "Find Previous";
        Action::NextPage, "next-page", "Next Page";
        Action::PreviousPage, "previous-page", "Previous Page";
        Action::FirstPage, "first-page", "First Page";
        Action::LastPage, "last-page", "Last Page";
        Action::NextFile, "next-file", "Next File";
        Action::PreviousFile, "previous-file", "Previous File";
        Action::Back, "back", "Back";
        Action::Forward, "forward", "Forward";
        Action::GoToPage, "go-to-page", "Go to Page";
        Action::ToggleBookmark, "bookmark", "Toggle Bookmark";
        Action::HideSidebar, "hide-sidebar", "Hide Sidebar";
        Action::Thumbnails, "thumbnails", "Pages";
        Action::Contents, "contents", "Contents";
        Action::NotesSidebar, "notes", "Highlights and Notes";
        Action::BookmarksSidebar, "bookmarks", "Bookmarks";
        Action::RecognizeText, "recognize-text", "Recognize Text";
    ]
    VIEW => [
        Action::ZoomIn, "zoom-in", "Zoom In";
        Action::ZoomOut, "zoom-out", "Zoom Out";
        Action::ActualSize, "actual-size", "Actual Size";
        Action::ZoomToFit, "zoom-to-fit", "Fit Page / Zoom to Fit";
        Action::FitWidth, "fit-width", "Fit Width";
        Action::Layout(Layout::OnePage), "one-page", "One Page";
        Action::Layout(Layout::TwoPages), "two-pages", "Two Pages";
        Action::ToggleSplitView, "split-view", "Toggle Split View";
        Action::SplitOrientation(SplitOrientation::Vertical), "split-side", "Side by Side";
        Action::SplitOrientation(SplitOrientation::Horizontal), "split-stack", "Top & Bottom";
        Action::CompareTabs, "compare-tabs", "Compare Recent Tabs";
        Action::SwapSides, "swap-sides", "Swap Panes";
        Action::LinkScrolling, "link-scrolling", "Link Scrolling";
        Action::Reading(Control::Zoom), "lock-zoom", "Lock Zoom";
        Action::Reading(Control::Horizontal), "lock-horizontal", "Lock Horizontal Scroll";
        Action::Reading(Control::Vertical), "lock-vertical", "Lock Vertical Scroll";
        Action::Paper(PaperMode::Original), "paper-original", "Original Paper";
        Action::Paper(PaperMode::Night), "paper-night", "Night Paper";
        Action::Paper(PaperMode::Hearth), "paper-hearth", "Hearth Paper";
        Action::CycleBackdrop(false), "next-backdrop", "Next Backdrop";
        Action::CycleBackdrop(true), "previous-backdrop", "Previous Backdrop";
        Action::PixelGrid, "pixel-grid", "SVG Pixel Grid";
        Action::Slideshow, "slideshow", "Slideshow";
        Action::ToggleFullscreen, "full-screen", "Full Screen";
        Action::Inspector, "inspector", "Inspector";
    ]
    DOCUMENT => [
        Action::Open, "open", "Open";
        Action::OpenFolder, "open-folder", "Open Folder";
        Action::CombineFiles, "combine-files", "Combine Files";
        Action::NewWindow, "new-window", "New Window";
        Action::NewTab, "new-tab", "New Tab";
        Action::ReopenClosedTab, "reopen-closed-tab", "Reopen Closed Tab";
        Action::StartScreen, "start-screen", "Start Screen";
        Action::MergeAllWindows, "merge-all-windows", "Merge All Windows";
        Action::NextTab, "next-tab", "Next Tab";
        Action::PreviousTab, "previous-tab", "Previous Tab";
        Action::SelectTab(1), "select-tab-1", "Select Tab 1";
        Action::SelectTab(2), "select-tab-2", "Select Tab 2";
        Action::SelectTab(3), "select-tab-3", "Select Tab 3";
        Action::SelectTab(4), "select-tab-4", "Select Tab 4";
        Action::SelectTab(5), "select-tab-5", "Select Tab 5";
        Action::SelectTab(6), "select-tab-6", "Select Tab 6";
        Action::SelectTab(7), "select-tab-7", "Select Tab 7";
        Action::SelectTab(8), "select-tab-8", "Select Tab 8";
        Action::Rename, "rename", "Rename";
        Action::RevealInFinder, "reveal-in-finder", "Show in Finder";
        Action::RevertTo, "revert-to", "Revert To";
        Action::Print, "print", "Print";
        Action::Export, "export", "Export";
        Action::RotateLeft, "rotate-left", "Rotate Left";
        Action::RotateRight, "rotate-right", "Rotate Right";
        Action::AdjustColor, "adjust-color", "Adjust Color";
        Action::ResizeImage, "resize-image", "Resize Image";
        Action::FlipHorizontal, "flip-horizontal", "Flip Horizontal";
        Action::FlipVertical, "flip-vertical", "Flip Vertical";
        Action::InsertPagesFromFile, "insert-file", "Insert Pages from File";
        Action::InsertBlankPage, "insert-blank-page", "Insert Blank Page";
        Action::EditMarkdown, "edit-markdown", "Edit Markdown";
        Action::CustomizeToolbar, "customize-toolbar", "Customize Toolbar";
        Action::Tips, "tips", "Cove Tips";
    ]
    "" => [
        Action::CloseWholeWindow, "close-whole-window", "Close Window";
        Action::CloseWindow, "close-window", "Close";
        Action::Save, "save", "Save";
        Action::MoveToTrash, "move-to-trash", "Move to Trash";
        Action::Quit, "quit", "Quit";
        Action::Settings, "settings", "Settings";
        Action::Copy, "copy", "Copy";
        Action::Paste, "paste", "Paste";
        Action::SelectAll, "select-all", "Select All";
        Action::Undo, "undo", "Undo";
        Action::Redo, "redo", "Redo";
    ]
}

pub fn title(action: Action) -> &'static str {
    CATALOG
        .iter()
        .find(|r| r.0 == action)
        .map_or("Escape", |r| r.2)
}

fn protected(action: Action) -> bool {
    !CATALOG.iter().any(|r| r.0 == action && !r.1.is_empty())
}

pub fn typing_key(key: &Key, modifiers: Modifiers) -> bool {
    let held = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::LOGO;
    matches!(key, Key::Character(_)) && !modifiers.intersects(held)
}

impl Binding {
    pub fn record(key: &Key, modifiers: Modifiers) -> Result<Self, String> {
        let invalid = "Press a letter or a key with a modifier.";
        let bits = modifier_bits(modifiers).ok_or(invalid)?;
        let key = match key.as_ref() {
            Key::Character(s)
                if s.len() == 1
                    && (s.as_bytes()[0].is_ascii_alphabetic()
                        || (bits & !SHIFT != 0 && s.as_bytes()[0].is_ascii_graphic())) =>
            {
                KeyName::Character(s.to_ascii_lowercase())
            }
            Key::Named(n) if bits & !SHIFT != 0 && named_label(n) != "?" => KeyName::Named(n),
            _ => return Err(invalid.into()),
        };
        let binding = Self {
            modifiers: bits,
            key,
        };
        if let Some(name) = binding.reserved() {
            return Err(format!("Reserved for {name}. Try another key."));
        }
        Ok(binding)
    }

    fn reserved(&self) -> Option<&'static str> {
        if let Some((_, action)) = defaults().iter().find(|(b, a)| b == self && protected(*a)) {
            return Some(title(*action));
        }
        match (self.modifiers, self.character(), self.named()) {
            (CTRL, Some("x"), _) => Some("Cut"),
            (CTRL, Some("h"), _) => Some("Hide"),
            (CTRL, Some("m"), _) => Some("Minimize"),
            (m, Some("h"), _) if m == CTRL | ALT => Some("Hide Others"),
            (m, Some("f"), _) if m == CTRL | MAC_CONTROL => Some("Full Screen"),
            (m, Some("d"), _) if m == CTRL | MAC_CONTROL => Some("Look Up"),
            (CTRL, _, Some(Named::Enter)) => Some("Finish Note"),
            (CTRL, _, Some(Named::Backspace | Named::Delete)) => Some("Delete Selection"),
            (_, _, Some(Named::Escape)) => Some("Cancel"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Change {
    Set(Binding),
    Clear,
    Reset,
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub keys: toml::Table,
    pub conflicts: Vec<(Binding, Action)>,
}

impl Proposal {
    /// Work through reset conflicts one key at a time. Each choice is part of
    /// the draft map, so later suggestions cannot reuse a previous choice.
    pub fn suggestions(&self) -> Vec<Binding> {
        let Some((lost, action)) = self.conflicts.first() else {
            return vec![];
        };
        let (map, _) = build(&self.keys, SYSTEM);
        let defaults = defaults();
        let mut choices = Vec::new();
        let letters = lost
            .character()
            .into_iter()
            .flat_map(str::chars)
            .chain(title(*action).chars())
            .filter(char::is_ascii_alphabetic)
            .map(|c| c.to_ascii_lowercase());
        for letter in letters {
            let key = KeyName::Character(letter.to_string());
            for modifiers in [
                lost.modifiers,
                lost.modifiers | SHIFT,
                lost.modifiers | ALT,
                NONE,
                SHIFT,
                ALT,
                ALT | SHIFT,
            ] {
                let candidate = Binding {
                    key: key.clone(),
                    modifiers,
                };
                if choices.contains(&candidate)
                    || map
                        .iter()
                        .chain(&defaults)
                        .any(|(key, _)| *key == candidate)
                    || candidate.reserved().is_some()
                {
                    continue;
                }
                choices.push(candidate);
                if choices.len() == 3 {
                    return choices;
                }
            }
        }
        choices
    }

    pub fn resolve_next(&mut self, replacement: Option<Binding>) -> Result<(), String> {
        let Some((_, action)) = self.conflicts.first() else {
            return Err("This shortcut has already been resolved.".into());
        };
        if let Some(binding) = replacement {
            if let Some(reason) = binding.reserved() {
                return Err(format!("Reserved for {reason}. Try another key."));
            }
            let (map, _) = build(&self.keys, SYSTEM);
            if let Some((_, taken)) = map.iter().find(|(b, _)| *b == binding) {
                return Err(format!(
                    "Already used by {}. Try another key.",
                    title(*taken)
                ));
            }
            let mut keep = vec![binding];
            keep.extend(
                map.into_iter()
                    .filter_map(|(b, a)| (a == *action).then_some(b)),
            );
            write(&mut self.keys, *action, &keep);
        }
        self.conflicts.remove(0);
        Ok(())
    }
}

/// Rebuild the effective map immediately before the single settings write.
pub fn validate(keys: &toml::Table) -> Result<(), String> {
    let (map, problems) = build(keys, SYSTEM);
    if let Some(problem) = problems.into_iter().next() {
        return Err(problem);
    }
    let standard = defaults();
    for (i, (key, action)) in map.iter().enumerate() {
        if map[..i].iter().any(|(other, _)| other == key) {
            return Err(format!("{} is assigned twice.", key.label()));
        }
        if !standard.iter().any(|(k, a)| k == key && a == action)
            && let Some(reason) = key.reserved()
        {
            return Err(format!("{} is reserved for {reason}.", key.label()));
        }
    }
    Ok(())
}

fn name(action: Action) -> &'static str {
    NAMES.iter().find(|(a, _)| *a == action).unwrap().1
}

pub fn customized(keys: &toml::Table, action: Action) -> bool {
    let key = name(action);
    keys.contains_key(key) || keys.get(SYSTEM).and_then(|v| v.get(key)).is_some()
}

fn remove(keys: &mut toml::Table, action: Action) {
    let key = name(action);
    keys.remove(key);
    if let Some(table) = keys.get_mut(SYSTEM).and_then(toml::Value::as_table_mut) {
        table.remove(key);
        if table.is_empty() {
            keys.remove(SYSTEM);
        }
    }
}

pub fn restore(keys: &toml::Table) -> toml::Table {
    let mut next = keys.clone();
    for &(action, _) in NAMES {
        remove(&mut next, action);
    }
    next
}

fn write(keys: &mut toml::Table, action: Action, bindings: &[Binding]) {
    let key = name(action);
    let table = if keys.get(SYSTEM).and_then(|t| t.get(key)).is_some() {
        keys.get_mut(SYSTEM).unwrap().as_table_mut().unwrap()
    } else {
        keys
    };
    table.insert(
        key.into(),
        match bindings {
            [b] => toml::Value::String(b.written()),
            _ => toml::Value::Array(
                bindings
                    .iter()
                    .map(|b| toml::Value::String(b.written()))
                    .collect(),
            ),
        },
    );
}

pub fn propose(
    keys: &toml::Table,
    action: Action,
    change: Change,
) -> Result<Proposal, &'static str> {
    if protected(action) {
        return Err(title(action));
    }
    let existing = build(keys, SYSTEM).0;
    let mut next = keys.clone();
    let desired = match change {
        Change::Reset => {
            remove(&mut next, action);
            defaults()
                .into_iter()
                .filter_map(|(b, a)| (a == action).then_some(b))
                .collect()
        }
        Change::Set(b) => {
            if let Some(reason) = b.reserved() {
                return Err(reason);
            }
            write(&mut next, action, std::slice::from_ref(&b));
            vec![b]
        }
        Change::Clear => {
            write(&mut next, action, &[]);
            Vec::new()
        }
    };
    let mut conflicts = Vec::new();
    for (b, other) in &existing {
        if *other == action || !desired.contains(b) {
            continue;
        }
        if protected(*other) {
            return Err(title(*other));
        }
        conflicts.push((b.clone(), *other));
        // Save the unbinding, so moving the winner again
        // cannot revive it. Keep the others.
        let keep: Vec<_> = existing
            .iter()
            .filter(|(k, a)| a == other && !desired.contains(k))
            .map(|(k, _)| k.clone())
            .collect();
        write(&mut next, *other, &keep);
    }
    Ok(Proposal {
        keys: next,
        conflicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_store::settings::Settings;

    const PEN: Action = Action::Tool(ToolKey::Pen);
    const ERASER: Action = Action::Tool(ToolKey::Eraser);

    fn assign(keys: &toml::Table, action: Action, key: &str) -> Proposal {
        propose(keys, action, Change::Set(Binding::parse(key).unwrap())).unwrap()
    }

    fn resolve(keys: &toml::Table, key: &str) -> Option<Action> {
        let binding = Binding::parse(key).unwrap();
        let (map, problems) = build(keys, SYSTEM);
        assert!(problems.is_empty(), "{problems:?}");
        map.into_iter()
            .find_map(|(b, a)| (b == binding).then_some(a))
    }

    #[test]
    fn shortcut_catalog_is_unique_and_defaults_are_unchanged() {
        for (i, (a, n)) in NAMES.iter().enumerate() {
            assert!(!NAMES[..i].iter().any(|(k, s)| k == a || s == n), "{a:?}");
            assert_eq!(CATALOG[i].0, *a);
        }
        for (i, (key, a)) in defaults().iter().enumerate() {
            assert!(defaults()[..i].iter().all(|(k, _)| k != key), "{a:?}");
            assert_eq!(Binding::parse(&key.label()).unwrap(), *key);
        }
        assert_eq!(resolve(&toml::Table::new(), "P"), Some(PEN));
        assert_eq!(resolve(&toml::Table::new(), "Shift+P"), None);
        // The user: "Don't need an unlocked all the way they can
        // just click the locked to unlock it."
        assert!(CATALOG.iter().all(|(_, _, title)| *title != "Unlock All"));
    }

    #[test]
    fn shortcuts_save_reload_clear_reset_restore_and_preserve_other_systems() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("settings.toml");
        let mut s = Settings::default();
        let other = if SYSTEM == "linux" {
            "windows"
        } else {
            "linux"
        };
        s.keys = toml::from_str(&format!("[{other}]\npen = 'F5'\n[{SYSTEM}]\npen = 'F6'")).unwrap();
        s.keys = assign(&s.keys, PEN, "J").keys;
        s.keys = assign(&s.keys, ERASER, "Cmd+Shift+E").keys;
        s.keys = assign(&s.keys, Action::ToggleSplitView, "Cmd+Alt+B").keys;
        s.save_to(&file).unwrap();
        let mut keys = Settings::load_from(&file).unwrap().keys;
        assert_eq!(resolve(&keys, "J"), Some(PEN));
        assert_eq!(resolve(&keys, "Ctrl+Shift+E"), Some(ERASER));
        assert_eq!(resolve(&keys, "Ctrl+Alt+B"), Some(Action::ToggleSplitView));
        assert_eq!(resolve(&keys, "P"), None);
        keys = propose(&keys, PEN, Change::Reset).unwrap().keys;
        assert!(!customized(&keys, PEN));
        assert_eq!(resolve(&keys, "P"), Some(PEN));
        assert_eq!(resolve(&keys, "Ctrl+Shift+E"), Some(ERASER));
        keys = propose(&keys, ERASER, Change::Clear).unwrap().keys;
        assert_eq!(resolve(&keys, "Ctrl+Shift+E"), None);
        assert_eq!(resolve(&keys, "E"), None);
        let restored = restore(&keys);
        assert_eq!(restored[other]["pen"].as_str(), Some("F5"));
        assert_eq!(build(&restored, SYSTEM).0, defaults());
    }

    #[test]
    fn shortcuts_replacement_is_explicit_for_both_recording_and_reset() {
        let keys = toml::Table::new();
        let proposed = assign(&keys, PEN, "E");
        assert_eq!(proposed.conflicts, [(Binding::parse("E").unwrap(), ERASER)]);
        assert_eq!(resolve(&keys, "E"), Some(ERASER));
        assert_eq!(resolve(&proposed.keys, "E"), Some(PEN));
        assert!(customized(&proposed.keys, ERASER));
        let reset = propose(&proposed.keys, ERASER, Change::Reset).unwrap();
        assert_eq!(reset.conflicts[0].1, PEN);
        assert_eq!(resolve(&reset.keys, "E"), Some(ERASER));
        assert_eq!(resolve(&reset.keys, "P"), None);
        let tabs = assign(&keys, PEN, "Cmd+Shift+]");
        assert_eq!(tabs.conflicts[0].1, Action::NextTab);
        assert_eq!(
            build(&tabs.keys, SYSTEM)
                .0
                .iter()
                .filter(|(_, a)| *a == Action::NextTab)
                .count(),
            1
        );
    }

    #[test]
    fn shortcuts_suggestions_rank_the_same_letter_and_preserve_aliases() {
        let keys = toml::Table::new();
        let mut draft = assign(&keys, PEN, "E");
        let choices = draft.suggestions();
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[0], Binding::parse("Shift+E").unwrap());
        assert_eq!(choices[1], Binding::parse("Alt+E").unwrap());
        for key in ["Cmd+Q", "Cmd+H", "Cmd+Shift+]", "E", "L"] {
            assert!(
                draft
                    .resolve_next(Some(Binding::parse(key).unwrap()))
                    .is_err()
            );
        }
        draft.resolve_next(Some(choices[0].clone())).unwrap();
        validate(&draft.keys).unwrap();
        assert_eq!(resolve(&draft.keys, "Shift+E"), Some(ERASER));
        let mut aliases = assign(&keys, PEN, "Cmd+Shift+]");
        let other = build(&aliases.keys, SYSTEM)
            .0
            .into_iter()
            .find(|(_, a)| *a == Action::NextTab)
            .unwrap()
            .0;
        aliases
            .resolve_next(Some(Binding::parse("Shift+J").unwrap()))
            .unwrap();
        assert_eq!(
            resolve(&aliases.keys, &other.label()),
            Some(Action::NextTab)
        );
        validate(&aliases.keys).unwrap();
    }

    #[test]
    fn shortcuts_pending_choices_exclude_other_assignments_and_protected_keys() {
        let mut keys = toml::Table::new();
        write(
            &mut keys,
            Action::LaserPointer,
            &[
                Binding::parse("Shift+E").unwrap(),
                Binding::parse("Alt+E").unwrap(),
            ],
        );
        let mut draft = assign(&keys, PEN, "E");
        assert!(
            draft
                .suggestions()
                .iter()
                .all(|b| b.reserved().is_none() && resolve(&draft.keys, &b.written()).is_none())
        );
        draft.resolve_next(None).unwrap();
        assert_eq!(resolve(&draft.keys, "E"), Some(PEN));
        assert!(
            !build(&draft.keys, SYSTEM)
                .0
                .iter()
                .any(|(_, a)| *a == ERASER)
        );
        write(&mut keys, PEN, &[Binding::parse("Shift+E").unwrap()]);
        assert!(validate(&keys).is_err());
    }

    #[test]
    fn shortcuts_protect_system_keys_and_accept_modifiers() {
        for c in ["c", "x", "v", "z", "w", "q", "a", "s", ","] {
            assert!(
                Binding::record(&Key::Character(c.into()), Modifiers::COMMAND).is_err(),
                "{c}"
            );
        }
        {
            let key = Binding::record(
                &Key::Character("j".into()),
                Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::COMMAND,
            )
            .unwrap();
            assert_eq!(key.label(), "⌃⌥⇧⌘J");
            assert_eq!(Binding::parse(&key.label()).unwrap(), key);
        }
    }
}
