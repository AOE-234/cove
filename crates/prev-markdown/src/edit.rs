//! Markdown Edit Mode: Source / Split / Preview editing with syntax
//! highlighting, Undo/Redo, and Cove's atomic external-change-safe save. See
//! docs/decisions/0009-markdown-edit-and-selection-pill.md.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::text::highlighter::{Format, Highlighter};
use iced::widget::text_editor;
use iced::{Font, Theme};
use prev_store::atomic::{self, FileIdentity};

use crate::shortcuts;
use crate::ui::Scheme;

/// The byte order mark a file may begin with. It is kept in the file and out
/// of the text.
pub(super) const MARK: &str = "\u{feff}";

/// Whether the file begins with that mark, as far as it can be read.
pub(super) fn is_marked(path: &Path) -> bool {
    use std::io::Read;
    let mut start = [0; MARK.len()];
    std::fs::File::open(path).is_ok_and(|mut file| file.read_exact(&mut start).is_ok())
        && start == *MARK.as_bytes()
}

mod changes;
use changes::Snapshot;
mod passage;
pub(super) use passage::Passage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPane {
    Source,
    Split,
    Preview,
}

/// What the formatting bar found at the caret, until the words or the
/// selection change.
#[derive(Default)]
struct Lit {
    text: Arc<String>,
    at: Option<(text_editor::Cursor, Option<String>)>,
    selected: Range<usize>,
    formats: Vec<(shortcuts::Format, bool)>,
}

/// Showing the file's version instead of the text typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ShowTheirs {
    No,
    /// The question is open: the typing stays whatever is read meanwhile.
    Asking,
    /// The next read of the file replaces the text.
    Agreed,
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
        /// The [`EditState::load`] the save was begun in.
        load: Option<u64>,
    },
    ExternalConflict,
    Locked,
    Failed(String),
    /// A save that did not succeed, with its file and the
    /// [`EditState::load`] it was begun in.
    NotSaved {
        path: PathBuf,
        load: u64,
        why: Box<SaveOutcome>,
    },
}

impl SaveOutcome {
    /// Marks which file, and which reading of it, this save was for: the
    /// window may show another by the time it ends.
    pub(super) fn begun_in(self, path: PathBuf, load: u64) -> Self {
        match self {
            SaveOutcome::Saved {
                saved_text,
                identity,
                ..
            } => SaveOutcome::Saved {
                saved_text,
                identity,
                load: Some(load),
            },
            why => SaveOutcome::NotSaved {
                path,
                load,
                why: Box::new(why),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub enum SaveCopyOutcome {
    Saved(PathBuf),
    Failed(String),
}

/// The editor and the words in it. Reading them out copies the whole file,
/// so that is done once per change, and the rest of the window shares them.
pub struct Buffer {
    pub editor: text_editor::Content,
    text: Arc<String>,
}

impl Buffer {
    pub(super) fn holding(text: &Arc<String>) -> Self {
        let editor = text_editor::Content::with_text(text);
        let read = editor.text();
        let text = if read == **text {
            Arc::clone(text)
        } else {
            Arc::new(read)
        };
        Self { editor, text }
    }
}

/// New lines end as the file's do. The editor ends its own with a line feed
/// alone and the clipboard with a carriage return as well, so a file would
/// hold both. A file of one line has no ending to follow.
fn ended_alike(file: &text_editor::Content, action: text_editor::Action) -> text_editor::Action {
    use text_editor::{Action, Edit, LineEnding};
    let ending = match file.line(0).map(|line| line.ending) {
        Some(ending) if ending != LineEnding::None => ending.as_str(),
        _ => return action,
    };
    match action {
        Action::Edit(Edit::Enter) => Action::Edit(Edit::Paste(Arc::new(ending.to_owned()))),
        Action::Edit(Edit::Paste(text)) if text.contains(['\r', '\n']) => {
            let plain = text.replace("\r\n", "\n").replace('\r', "\n");
            Action::Edit(Edit::Paste(Arc::new(plain.replace('\n', ending))))
        }
        action => action,
    }
}

/// Letters that follow each other faster than this reach the page together.
pub(super) const TYPING_PAUSE: Duration = Duration::from_millis(90);
/// The longest refresh of the page that a letter may carry itself.
const SHORT_REFRESH: Duration = Duration::from_millis(2);

pub struct EditState {
    pub active: bool,
    pub pane: EditPane,
    pub(super) pane_width: std::cell::Cell<f32>,
    pub(super) preview_pending: bool,
    /// When the page last took in the text, and how long that took.
    pub(super) refreshed: Option<(Instant, Duration)>,
    /// Only created on entering Edit. Keep it across Done, including any
    /// unsaved changes and the selection to return to.
    pub content: Option<Buffer>,
    pub editor_id: iced::widget::Id,
    pub sheet_id: iced::widget::Id,
    /// Exact text last loaded from or saved to disk.
    pub saved_text: Arc<String>,
    /// Counts the texts read into this window. A save begun in an earlier
    /// one says nothing about the text shown now.
    pub(super) load: u64,
    /// File identity recorded when `saved_text` was loaded or written.
    pub disk_identity: Option<FileIdentity>,
    /// Whether an atomic save is currently running on the worker thread.
    pub saving: bool,
    /// Set when the file watcher sees the file change on disk while the buffer has unsaved edits.
    pub external_change: bool,
    /// True while showing the external-conflict sheet (`Save as Copy…` / `Show Their Version` / `Cancel`).
    pub conflict_sheet: bool,
    pub(super) show_theirs: ShowTheirs,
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
    lit: std::cell::RefCell<Lit>,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    pub(super) typing: Option<Instant>,
    /// The part of the page that is open to write in.
    pub(super) passage: Option<Passage>,
    pub(super) pair: Option<crate::landing::Pair>,
    /// The line being put in its place, until what shows is laid out.
    pub(super) placing: Option<crate::landing::Placing>,
    pub(super) more: bool,
    pub(super) kept: bool,
    pub(super) revert: Option<crate::revert::Reverting>,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            active: false,
            pane: EditPane::Source,
            pane_width: std::cell::Cell::new(1040.),
            preview_pending: false,
            refreshed: None,
            content: None,
            editor_id: iced::widget::Id::unique(),
            sheet_id: iced::widget::Id::unique(),
            saved_text: Arc::default(),
            load: 0,
            disk_identity: None,
            saving: false,
            external_change: false,
            conflict_sheet: false,
            show_theirs: ShowTheirs::No,
            pending_leave: None,
            finish_leave_after_save: false,
            discarded_for_close: false,
            last_save_failed: false,
            save_failed_notice: None,
            lit: Default::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            typing: None,
            passage: None,
            pair: None,
            placing: None,
            more: false,
            kept: false,
            revert: None,
        }
    }
}

impl EditState {
    /// The first letter after a pause need not wait for more to follow, unless
    /// the page takes long to take it in.
    pub(super) fn refresh_at_once(&self) -> bool {
        self.refreshed
            .is_some_and(|(at, took)| at.elapsed() >= TYPING_PAUSE && took <= SHORT_REFRESH)
    }

    pub fn reset_from_disk(&mut self, text: Arc<String>, identity: Option<FileIdentity>) {
        self.load += 1;
        self.saved_text = text;
        self.disk_identity = identity;
        self.content = None;
        if self.active {
            self.buffer();
        }
        self.external_change = false;
        self.conflict_sheet = false;
        self.show_theirs = ShowTheirs::No;
        self.saving = false;
        self.last_save_failed = false;
        self.typing = None;
        self.passage = None;
        self.pair = None;
        self.placing = None;
        self.revert = None;
        self.save_failed_notice = None;
        self.kept = false;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Whether the words at the caret, or all those selected, have `format`.
    pub(super) fn has_format(&self, format: shortcuts::Format) -> bool {
        let text = self.text();
        // The caret alone does not tell a double click from a triple one.
        let at = (self.typed_in()).map(|b| (b.editor.cursor(), b.editor.selection()));
        let mut lit = self.lit.borrow_mut();
        if !Arc::ptr_eq(&lit.text, text) || lit.at != at {
            *lit = Lit {
                text: Arc::clone(text),
                at,
                selected: self.selected(),
                formats: Vec::new(),
            };
        }
        if let Some((_, on)) = lit.formats.iter().find(|(known, _)| *known == format) {
            return *on;
        }
        let on = crate::format::active(text, &lit.selected, format);
        lit.formats.push((format, on));
        on
    }

    fn buffer(&mut self) -> &mut Buffer {
        self.content
            .get_or_insert_with(|| Buffer::holding(&self.saved_text))
    }

    /// For the cursor and selection only. Words change in `perform` and
    /// `put`, which keep the shared copy of them in step.
    pub(super) fn editor_mut(&mut self) -> &mut text_editor::Content {
        &mut self.buffer().editor
    }

    pub(super) fn text(&self) -> &Arc<String> {
        self.content.as_ref().map_or(&self.saved_text, |buffer| {
            debug_assert_eq!(*buffer.text, buffer.editor.text());
            &buffer.text
        })
    }

    pub fn current_text(&self) -> &str {
        self.text()
    }

    pub fn is_dirty(&self) -> bool {
        *self.text() != self.saved_text
    }

    /// The file now holds `text`, which the buffer may have moved on from.
    pub(super) fn saved(&mut self, text: String, identity: FileIdentity) {
        self.saved_text = if text == **self.text() {
            Arc::clone(self.text())
        } else {
            Arc::new(text)
        };
        self.disk_identity = Some(identity);
    }

    pub fn perform(&mut self, action: text_editor::Action) -> bool {
        let edit = action.is_edit();
        let begins = self.begins_step(&action);
        let buffer = self.buffer();
        let before = buffer.snapshot("typing");
        buffer.editor.perform(ended_alike(&buffer.editor, action));
        if !edit {
            return false;
        }
        let text = buffer.editor.text();
        if text == *buffer.text {
            return false;
        }
        buffer.text = Arc::new(text);
        if begins {
            self.remember(before);
        }
        self.changed();
        true
    }

    /// Whether `action` is a step of its own to Undo, not one more letter of
    /// a word. The space ends the preceding word. Movement, paste and deletion
    /// break a run.
    fn begins_step(&mut self, action: &text_editor::Action) -> bool {
        use text_editor::{Action, Edit};
        let last = self.typing.take();
        let now = Instant::now();
        let insert = matches!(action, Action::Edit(Edit::Insert(_)));
        let word = matches!(action, Action::Edit(Edit::Insert(c)) if !c.is_whitespace());
        self.typing = word.then_some(now);
        !insert || last.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1))
    }
}

/// Writes `contents` to `path` using Cove's atomic external-change-safe writer:
/// 1. Refuses if the file's identity or exact on-disk bytes no longer match what was loaded/last saved,
///    but for a byte order mark, which it writes again.
/// 2. Writes to a sibling temporary file in the same folder and calls `sync_all()`.
/// 3. Reads the sibling temporary file back and verifies its exact bytes match `contents`.
/// 4. Checks the target revision both before and after the atomic exchange.
pub fn atomic_save_markdown(
    path: &Path,
    contents: &str,
    expected_identity: Option<&FileIdentity>,
    expected_saved_text: &str,
) -> SaveOutcome {
    save_marked(path, contents, None, expected_identity, expected_saved_text)
}

/// The same, with the mark `marked` says rather than the one the file has.
pub(super) fn save_marked(
    path: &Path,
    contents: &str,
    marked: Option<bool>,
    expected_identity: Option<&FileIdentity>,
    expected_saved_text: &str,
) -> SaveOutcome {
    let mut has_mark = false;
    if let Some(expected) = expected_identity {
        match expected.read_current(path) {
            Ok(bytes) if bytes == expected_saved_text.as_bytes() => {}
            Ok(bytes)
                if bytes.strip_prefix(MARK.as_bytes()) == Some(expected_saved_text.as_bytes()) =>
            {
                has_mark = true;
            }
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                return SaveOutcome::Failed(crate::saving::save_error(path, e));
            }
            _ => return SaveOutcome::ExternalConflict,
        }
    }

    let bytes: std::borrow::Cow<'_, str> = if marked.unwrap_or(has_mark) {
        [MARK, contents].concat().into()
    } else {
        contents.into()
    };
    match atomic::write_if_unchanged(path, bytes.as_bytes(), expected_identity) {
        Ok(identity) => SaveOutcome::Saved {
            saved_text: contents.to_owned(),
            identity,
            load: None,
        },
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            SaveOutcome::ExternalConflict
        }
        // A file locked in Finder. ⌘S tries again, so
        // unlocking it is the way on.
        Err(err) if crate::saving::refused_as_locked(path, &err) => SaveOutcome::Locked,
        Err(err) => SaveOutcome::Failed(crate::saving::save_error(path, err)),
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

#[derive(Debug, Clone, Copy)]
pub enum TokenKind {
    Heading,
    Marker,
    Link,
    Code,
    Quote,
}

pub struct MarkdownHighlighter {
    /// Whether each line coloured so far, and the next one, starts inside a
    /// code block. An edit colours again from its own line, not the top.
    fenced: Vec<bool>,
}

impl Highlighter for MarkdownHighlighter {
    // Cove uses one theme name in both appearances. The editor must
    // invalidate the visible lines when the actual colours change.
    type Settings = Scheme;
    type Highlight = TokenKind;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Self::Highlight)>;

    fn new(_: &Self::Settings) -> Self {
        Self {
            fenced: vec![false],
        }
    }

    fn update(&mut self, _: &Self::Settings) {
        self.change_line(0);
    }

    fn change_line(&mut self, line: usize) {
        self.fenced.truncate(line + 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let mut spans = Vec::new();
        let in_fence = self.fenced.last() == Some(&true);
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            self.fenced.push(!in_fence);
            spans.push((0..line.len(), TokenKind::Marker));
            return spans.into_iter();
        }
        self.fenced.push(in_fence);
        if in_fence {
            spans.push((0..line.len(), TokenKind::Code));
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
                return spans.into_iter();
            }
        }
        if trimmed.starts_with('>') {
            spans.push((lead..(lead + 1).min(line.len()), TokenKind::Marker));
            if lead + 1 < line.len() {
                spans.push((lead + 1..line.len(), TokenKind::Quote));
            }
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
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.fenced.len() - 1
    }
}

/// The same colours in the letters of the page.
pub(super) fn format_passage(token: &TokenKind, theme: &Theme) -> Format<Font> {
    let format = format_token(token, theme);
    match token {
        TokenKind::Heading => Format {
            font: None,
            ..format
        },
        _ => format,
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
