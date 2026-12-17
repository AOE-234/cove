//! Markdown Edit Mode (design spec §4.5): Source / Split / Preview editing with
//! syntax highlighting, Undo/Redo, and Cove's atomic external-change-safe save.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::text::highlighter::{Format, Highlighter};
use iced::widget::text_editor;
use iced::{Color, Font, Theme};
use prev_store::atomic::{self, FileIdentity};

use crate::ui::Scheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPane {
    Source,
    Split,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingLeave {
    Close,
    FollowLink {
        path: PathBuf,
        section: Option<String>,
    },
    HistoryBack,
    HistoryForward,
    JumpHistory(bool, usize),
}

#[derive(Debug, Clone)]
pub enum SaveOutcome {
    Saved {
        saved_text: String,
        identity: FileIdentity,
    },
    ExternalConflict,
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum SaveCopyOutcome {
    Saved(PathBuf),
    Cancelled,
    Failed(String),
}

type Snapshot = (String, text_editor::Cursor);

pub struct EditState {
    pub active: bool,
    pub pane: EditPane,
    /// Only created on entering Edit. Keep it across Done, including any
    /// unsaved changes and the selection to return to.
    pub content: Option<text_editor::Content>,
    pub editor_id: iced::widget::Id,
    pub sheet_id: iced::widget::Id,
    /// Exact text last loaded from or saved to disk.
    pub saved_text: Arc<String>,
    /// File identity recorded when `saved_text` was loaded or written.
    pub disk_identity: Option<FileIdentity>,
    /// Whether an atomic save is currently running on the worker thread.
    pub saving: bool,
    /// Set when the file watcher sees the file change on disk while the buffer has unsaved edits.
    pub external_change: bool,
    /// True while showing the external-conflict sheet (`Save as Copy…` / `Show Their Version` / `Cancel`).
    pub conflict_sheet: bool,
    /// True while confirming discard of edits before reloading the external version.
    pub confirm_show_theirs: bool,
    /// Pending close / link navigation waiting on the 3-button `Save / Don't Save / Cancel` sheet.
    pub pending_leave: Option<PendingLeave>,
    /// True once the user chose `Save` in `pending_leave` and we are awaiting save completion.
    pub finish_leave_after_save: bool,
    /// True when the user explicitly chose `Don't Save` to close without saving.
    pub discarded_for_close: bool,
    /// True when the last save attempt failed or hit an external replacement conflict.
    pub last_save_failed: bool,
    /// The notice a failed save showed, taken down when a later save
    /// succeeds while it still shows.
    pub save_failed_notice: Option<String>,
    /// Simple undo/redo snapshots for Source edits (supports ⌘Z, ⇧⌘Z, ⌘Y).
    pub(super) undo_stack: Vec<Snapshot>,
    pub(super) redo_stack: Vec<Snapshot>,
    pub(super) typing: Option<Instant>,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            active: false,
            pane: EditPane::Source,
            content: None,
            editor_id: iced::widget::Id::unique(),
            sheet_id: iced::widget::Id::unique(),
            saved_text: Arc::default(),
            disk_identity: None,
            saving: false,
            external_change: false,
            conflict_sheet: false,
            confirm_show_theirs: false,
            pending_leave: None,
            finish_leave_after_save: false,
            discarded_for_close: false,
            last_save_failed: false,
            save_failed_notice: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            typing: None,
        }
    }
}

impl EditState {
    pub fn reset_from_disk(&mut self, text: Arc<String>, identity: Option<FileIdentity>) {
        self.saved_text = text;
        self.disk_identity = identity;
        self.content = None;
        if self.active {
            self.editor_mut();
        }
        self.external_change = false;
        self.conflict_sheet = false;
        self.confirm_show_theirs = false;
        self.saving = false;
        self.last_save_failed = false;
        self.typing = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub(super) fn editor_mut(&mut self) -> &mut text_editor::Content {
        self.content
            .get_or_insert_with(|| text_editor::Content::with_text(&self.saved_text))
    }

    pub fn current_text(&self) -> String {
        self.content.as_ref().map_or_else(
            || self.saved_text.as_ref().clone(),
            text_editor::Content::text,
        )
    }

    pub fn is_dirty(&self) -> bool {
        self.content
            .as_ref()
            .is_some_and(|editor| editor.text() != *self.saved_text)
    }

    fn snapshot(&mut self) -> Snapshot {
        let editor = self.editor_mut();
        (editor.text(), editor.cursor())
    }

    pub fn perform(&mut self, action: text_editor::Action) -> bool {
        use text_editor::{Action, Edit};
        let last = self.typing.take();
        let now = Instant::now();
        let before = action.is_edit().then(|| self.snapshot());
        let insert = matches!(action, Action::Edit(Edit::Insert(_)));
        let word = matches!(action, Action::Edit(Edit::Insert(c)) if !c.is_whitespace());
        self.editor_mut().perform(action);
        let Some(before) = before else { return false };
        if before.0 == self.current_text() {
            return false;
        }
        // The space ends the preceding word. Movement, paste and deletion break a run.
        if !insert || last.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
            self.undo_stack.push(before);
            if self.undo_stack.len() > 200 {
                self.undo_stack.remove(0);
            }
        }
        self.typing = word.then_some(now);
        self.redo_stack.clear();
        self.last_save_failed = false;
        self.discarded_for_close = false;
        true
    }

    pub(super) fn replay(&mut self, redo: bool) {
        self.typing = None;
        let now = self.snapshot();
        let (from, to) = if redo {
            (&mut self.redo_stack, &mut self.undo_stack)
        } else {
            (&mut self.undo_stack, &mut self.redo_stack)
        };
        if let Some((text, cursor)) = from.pop() {
            to.push(now);
            let mut editor = text_editor::Content::with_text(&text);
            editor.move_to(cursor);
            self.content = Some(editor);
        }
    }
}

/// Writes `contents` to `path` using Cove's atomic external-change-safe writer:
/// 1. Refuses if the file's identity or exact on-disk bytes no longer match what was loaded/last saved.
/// 2. Writes to a sibling temporary file in the same folder and calls `sync_all()`.
/// 3. Reads the sibling temporary file back and verifies its exact bytes match `contents`.
/// 4. Re-checks the target's `FileIdentity` immediately before atomic `rename`.
pub fn atomic_save_markdown(
    path: &Path,
    contents: &str,
    expected_identity: Option<&FileIdentity>,
    expected_saved_text: &str,
) -> SaveOutcome {
    if let Some(expected) = expected_identity
        && expected.require_at(path).is_err()
    {
        return SaveOutcome::ExternalConflict;
    }
    // Belt-and-suspenders content check: catch even same-size, same-mtime edits.
    if let Ok(on_disk) = std::fs::read(path) {
        if on_disk != expected_saved_text.as_bytes() {
            return SaveOutcome::ExternalConflict;
        }
    } else if expected_identity.is_some() {
        return SaveOutcome::ExternalConflict;
    }

    match atomic::write_checked_if_unchanged(path, contents.as_bytes(), expected_identity) {
        Ok(identity) => SaveOutcome::Saved {
            saved_text: contents.to_owned(),
            identity,
        },
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            SaveOutcome::ExternalConflict
        }
        // A file locked in Finder. ⌘S tries again, so
        // unlocking it is the way on.
        Err(err) if crate::saving::refused_as_locked(path, &err) => {
            SaveOutcome::Failed(crate::fl!("markdown-save-failed-locked"))
        }
        Err(err) => SaveOutcome::Failed(err.to_string()),
    }
}

/// Converts a Markdown heading title into a GitHub/GFM-style `#anchor` slug.
pub fn slugify_heading(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
            last_dash = false;
        } else if (ch.is_whitespace() || ch == '-') && !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_end_matches('-').to_owned()
}

/// Lightweight per-line Markdown syntax highlighter for `iced::widget::text_editor`.
#[derive(Debug, Clone, PartialEq)]
pub struct HighlightSettings {
    pub dark: bool,
    pub primary: Color,
    pub title: Color,
    pub ink: Color,
    pub hint: Color,
}

impl HighlightSettings {
    pub fn from_theme(theme: &Theme) -> Self {
        let s = Scheme::of(theme);
        Self {
            dark: s.dark,
            primary: s.primary,
            title: s.on_surface,
            ink: s.on_surface_variant,
            hint: s.hint,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TokenKind {
    Heading,
    Marker,
    Link,
    Code,
    Quote,
}

pub struct MarkdownHighlighter {
    settings: HighlightSettings,
    current_line: usize,
    in_fence: bool,
}

impl Highlighter for MarkdownHighlighter {
    type Settings = HighlightSettings;
    type Highlight = TokenKind;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Self::Highlight)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            settings: settings.clone(),
            current_line: 0,
            in_fence: false,
        }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.settings = new_settings.clone();
    }

    fn change_line(&mut self, line: usize) {
        self.current_line = line;
        if line == 0 {
            self.in_fence = false;
        }
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let mut spans = Vec::new();
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            self.in_fence = !self.in_fence;
            spans.push((0..line.len(), TokenKind::Marker));
            self.current_line += 1;
            return spans.into_iter();
        }
        if self.in_fence {
            spans.push((0..line.len(), TokenKind::Code));
            self.current_line += 1;
            return spans.into_iter();
        }
        if trimmed.starts_with('#') {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if hashes <= 6
                && trimmed
                    .as_bytes()
                    .get(hashes)
                    .is_none_or(|&b| b == b' ' || b == b'\t')
            {
                let marker_end = (lead + hashes + 1).min(line.len());
                spans.push((lead..marker_end, TokenKind::Marker));
                if marker_end < line.len() {
                    spans.push((marker_end..line.len(), TokenKind::Heading));
                }
                self.current_line += 1;
                return spans.into_iter();
            }
        }
        if trimmed.starts_with('>') {
            spans.push((lead..(lead + 1).min(line.len()), TokenKind::Marker));
            if lead + 1 < line.len() {
                spans.push((lead + 1..line.len(), TokenKind::Quote));
            }
            self.current_line += 1;
            return spans.into_iter();
        }
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            spans.push((lead..lead + 2, TokenKind::Marker));
        }
        // Highlight inline code (`...`) and markdown links ([text](url))
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                if let Some(rel_end) = line[i + 1..].find('`') {
                    let end = i + 1 + rel_end + 1;
                    spans.push((i..end, TokenKind::Code));
                    i = end;
                    continue;
                }
            } else if bytes[i] == b'['
                && let Some(close_bracket) = line[i + 1..].find("](")
            {
                let paren_start = i + 1 + close_bracket + 2;
                if let Some(close_paren) = line[paren_start..].find(')') {
                    let end = paren_start + close_paren + 1;
                    spans.push((i..end, TokenKind::Link));
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
        self.current_line += 1;
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current_line
    }
}

pub fn format_token(token: &TokenKind, theme: &Theme) -> Format<Font> {
    let s = Scheme::of(theme);
    match token {
        TokenKind::Heading => Format {
            color: Some(s.on_surface),
            font: Some(Font {
                weight: iced::font::Weight::Semibold,
                ..Font::MONOSPACE
            }),
        },
        TokenKind::Marker => Format {
            color: Some(s.hint),
            font: None,
        },
        TokenKind::Link => Format {
            color: Some(s.primary),
            font: None,
        },
        TokenKind::Code => Format {
            color: Some(s.on_surface),
            font: Some(Font::MONOSPACE),
        },
        TokenKind::Quote => Format {
            color: Some(s.on_surface_variant),
            font: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_save_writes_and_refuses_external_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "# Original\nHello").unwrap();
        let id1 = FileIdentity::of_path(&path).unwrap();

        // Normal save succeeds and updates disk + identity.
        let id2 = match atomic_save_markdown(
            &path,
            "# Updated\nWorld",
            Some(&id1),
            "# Original\nHello",
        ) {
            SaveOutcome::Saved { identity, .. } => identity,
            other => panic!("expected Saved, got {other:?}"),
        };
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Updated\nWorld");

        // Another program replaces the file on disk -> Cove MUST refuse to overwrite it.
        std::fs::write(&path, "# External Edit\nKeep this!").unwrap();
        let outcome =
            atomic_save_markdown(&path, "# Stale Cove Edit", Some(&id2), "# Updated\nWorld");
        assert!(
            matches!(outcome, SaveOutcome::ExternalConflict),
            "must refuse to overwrite externally changed file, got {outcome:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# External Edit\nKeep this!",
            "externally written file must remain untouched"
        );
    }

    #[test]
    fn slugify_heading_handles_punctuation_and_spaces() {
        assert_eq!(
            slugify_heading("Week 1: Getting Started!"),
            "week-1-getting-started"
        );
        assert_eq!(slugify_heading("A — B  C"), "a-b-c");
    }
}
