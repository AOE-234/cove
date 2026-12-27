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

/// What the Markdown editor's formatting bar and its More menu offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Heading,
    List,
    Code,
    Quote,
    Link,
    Checklist,
    Divider,
}

pub const TOOLS: &str = "Markup & Grading Tools";
pub const READING: &str = "Reading & Navigation";
pub const VIEW: &str = "View & Split View";
pub const DOCUMENT: &str = "Document & Window";
pub const EDITING: &str = "Markdown Editing";
pub const GROUPS: [&str; 5] = [TOOLS, READING, VIEW, DOCUMENT, EDITING];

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
        Action::Sharpen, "sharpen", "Sharpen Image";
        Action::ResizeImage, "resize-image", "Resize Image";
        Action::FlipHorizontal, "flip-horizontal", "Flip Horizontal";
        Action::FlipVertical, "flip-vertical", "Flip Vertical";
        Action::InsertPagesFromFile, "insert-file", "Insert Pages from File";
        Action::InsertBlankPage, "insert-blank-page", "Insert Blank Page";
        Action::CustomizeToolbar, "customize-toolbar", "Customize Toolbar";
        Action::Tips, "tips", "Cove Tips";
    ]
    EDITING => [
        Action::EditMarkdown, "edit-markdown", "Edit Markdown";
        Action::Format(Format::Bold), "format-bold", "Bold";
        Action::Format(Format::Italic), "format-italic", "Italic";
        Action::Format(Format::Heading), "format-heading", "Heading";
        Action::Format(Format::List), "format-list", "List";
        Action::Format(Format::Code), "format-code", "Code";
        Action::Format(Format::Quote), "format-quote", "Quote";
        Action::Format(Format::Link), "format-link", "Link";
        Action::Format(Format::Checklist), "format-checklist", "Checklist";
        Action::Format(Format::Divider), "format-divider", "Divider";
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
        let bits = modifier_bits(modifiers);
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
            (COMMAND, Some("x"), _) => Some("Cut"),
            (COMMAND, Some("h"), _) => Some("Hide"),
            (COMMAND, Some("m"), _) => Some("Minimize"),
            (m, Some("h"), _) if m == COMMAND | ALT => Some("Hide Others"),
            (m, Some("f"), _) if m == COMMAND | CONTROL => Some("Full Screen"),
            (m, Some("d"), _) if m == COMMAND | CONTROL => Some("Look Up"),
            (COMMAND, _, Some(Named::Enter)) => Some("Finish Note"),
            (COMMAND, _, Some(Named::Backspace | Named::Delete)) => Some("Delete Selection"),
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
        let (map, _) = build(&self.keys);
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
            let (map, _) = build(&self.keys);
            if let Some((_, taken)) = map
                .iter()
                .find(|(b, a)| *b == binding && !shares(*a, *action))
            {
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
    let (map, problems) = build(keys);
    if let Some(problem) = problems.into_iter().next() {
        return Err(problem);
    }
    let standard = defaults();
    for (i, (key, action)) in map.iter().enumerate() {
        if map[..i]
            .iter()
            .any(|(other, taken)| other == key && !shares(*taken, *action))
        {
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
    keys.contains_key(key) || keys.get(MAC_TABLE).and_then(|v| v.get(key)).is_some()
}

fn remove(keys: &mut toml::Table, action: Action) {
    let key = name(action);
    keys.remove(key);
    if let Some(table) = keys.get_mut(MAC_TABLE).and_then(toml::Value::as_table_mut) {
        table.remove(key);
        if table.is_empty() {
            keys.remove(MAC_TABLE);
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
    let table = if keys.get(MAC_TABLE).and_then(|t| t.get(key)).is_some() {
        keys.get_mut(MAC_TABLE).unwrap().as_table_mut().unwrap()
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
    let existing = build(keys).0;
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
        if *other == action || !desired.contains(b) || shares(*other, action) {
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
mod tests;
