use super::*;

/// The document `bytes` hold, if it opens without repair, asks for
/// `password` (or for none), and has `pages` pages.
pub(crate) fn opened_whole(
    engine: &dyn Engine,
    bytes: &[u8],
    password: Option<&str>,
    pages: usize,
) -> Option<Box<dyn Document>> {
    let mut copy = engine.open_bytes(bytes).ok()?;
    let unlocked = match password {
        Some(password) => copy.needs_password() && copy.authenticate(password),
        None => !copy.needs_password(),
    };
    (unlocked && copy.page_count().ok() == Some(pages) && !copy.was_repaired()).then_some(copy)
}

impl DocumentThread {
    pub(super) fn lose_page_order(&mut self) -> Error {
        self.stop_edits(WriteStop::Failed)
    }

    /// Ends edits as well as writes: the window no longer shows the document
    /// as it is. A whole copy can still be exported.
    pub(super) fn stop_edits(&mut self, stop: WriteStop) -> Error {
        self.changed();
        self.page_order_lost = true;
        self.stopped = Some(stop);
        Error::WritesStopped(stop)
    }

    pub(super) fn require_page_order(&self) -> Result<()> {
        match self.stopped {
            Some(stop) if self.page_order_lost => Err(Error::WritesStopped(stop)),
            _ => Ok(()),
        }
    }

    pub(super) fn save(
        &mut self,
        write: GuardedWriter,
        explicit: bool,
        typing: Option<Box<(usize, Edit)>>,
    ) -> Result<()> {
        let explicit = explicit && !self.figures.superseded();
        let images = if explicit {
            &self.figures.active
        } else {
            &self.figures.baseline
        };
        let changed = *images != self.figures.baseline;
        if let Some(stop) = self.stopped {
            // With nothing since the file was read or last written, there
            // is nothing to lose; otherwise the edits are only here.
            return match self.edited() || changed || typing.is_some() || self.typing_on_disk {
                true => Err(Error::WritesStopped(stop)),
                false => Ok(()),
            };
        }
        let owed = self.document.has_changes() || self.redacted.is_some() || self.typing_on_disk;
        if !changed && !owed && typing.is_none() {
            self.filed();
            return Ok(());
        }
        let images = images.clone();
        let result = if let Some(typing) = typing {
            self.save_typing(write, images, *typing)
        } else {
            self.save_checked(write, images, changed)
        };
        if explicit && matches!(result, Ok(true)) {
            self.figures.acknowledge();
        }
        if result.is_err() {
            // MuPDF counts the save as made once it has produced the
            // bytes: its record of the file's last cross-reference table
            // now points into bytes the file may never have got, and a
            // later save would write a file that refers to itself in a
            // loop and opens with no pages. So no later save writes.
            self.stopped = Some(WriteStop::Failed);
        }
        match self.figures.refused.take() {
            Some(error) if result.is_ok() => Err(error),
            _ => result.map(|_| ()),
        }
    }

    /// Keep both copies on the ordinary validated save path. A whole-file
    /// rewrite here would silently invalidate digital signatures. The live
    /// document retains the original value for Undo and the editor keeps
    /// its caret until the user actually commits.
    fn save_typing(
        &mut self,
        write: GuardedWriter,
        images: Enhancements,
        (page, edit): (usize, Edit),
    ) -> Result<bool> {
        let due = self.document.has_changes() || self.redacted.is_some() || self.typing_on_disk;
        let mut copy = match self.copy_of_unchanged() {
            Some(copy) => copy,
            None => {
                let (bytes, live, pages) = self.validated_save()?;
                self.document = live;
                self.check(&bytes, pages)?
            }
        };
        let drafted = match edit {
            Edit::SetField { id, value } => copy.set_field(page, id, &value).map(drop),
            Edit::Add(mark, _) => copy.add_annotation(page, &mark, None),
            Edit::Update(mark, _) => copy.update_annotation(page, &mark, None),
            Edit::Remove(id) => copy.remove_annotation(page, &id).map(drop),
            _ => return Err(Error::Closed),
        };
        if drafted.is_err() {
            // The words stay in the editor, which says so once they are done.
            // What else is due is saved without them.
            return if due {
                self.save_checked(write, images, false)
            } else {
                Ok(false)
            };
        }
        let live = std::mem::replace(&mut self.document, copy);
        let result = self.save_checked(write, images, false);
        self.document = live;
        if result.is_ok() {
            self.typing_on_disk = true;
        }
        result
    }

    /// Applies the redactions, writes the result to memory and looks at that
    /// file before anything says it is done. If it is not as it should be, the
    /// file on disk stays, and with it the versions kept of it.
    pub(super) fn redact(&mut self) -> Result<usize> {
        let applied = self.document.apply_redactions()?;
        let Some(check) = self.document.redaction_check() else {
            return Ok(applied);
        };
        let checked = self.validated_save().and_then(|(bytes, copy, _)| {
            check(&bytes)?;
            Ok((bytes, copy))
        });
        let (bytes, copy) = checked.map_err(|error| {
            // The notice says only that the redaction stopped, not why.
            eprintln!("prev: the file was kept as it was: {error}");
            Error::WritesStopped(WriteStop::HalfRedacted)
        })?;
        self.document = copy;
        self.redacted = Some(bytes);
        Ok(applied)
    }

    fn validated_save(&mut self) -> Result<(Vec<u8>, Box<dyn Document>, usize)> {
        let pages = self.document.page_count()?;
        if let Some(bytes) = self.redacted.clone()
            && !self.document.has_changes()
        {
            let copy = self.check(&bytes, pages)?;
            return Ok((bytes, copy, pages));
        }
        let (notes, fields) = contents_of(self.document.as_ref(), pages)?;
        let places = self.document.page_places()?;
        let sizes = self.document.page_sizes().ok();
        let bytes = self.document.save()?;
        let mut checked = self.check(&bytes, pages)?;
        // Every note the open document has must be in what would replace
        // the file. A save that lost one is refused, and the
        // open document, which still has it, stays for an export.
        let (saved_notes, saved_fields) = contents_of(checked.as_ref(), pages)?;
        if !notes_kept(&notes, &saved_notes) {
            return Err(Error::SavedLostNotes);
        }
        if saved_fields != fields {
            return Err(Error::Engine(
                "The saved PDF did not keep every form field value.".into(),
            ));
        }
        let same_size = sizes.is_none_or(|open| {
            let saved = checked.page_sizes();
            saved.is_ok_and(|saved| same_sizes(&saved, &open))
        });
        if checked.page_places()? != places || !same_size {
            return Err(Error::Engine(
                "The saved PDF did not keep every page as it was.".into(),
            ));
        }
        // What the save left out of the file stays in memory, so an undo
        // after the save can still put it back. If it cannot be
        // kept, the file is still right: an undo that needed it says it
        // cannot come back, so the save goes on.
        if let Some(kept) = self.document.left_out()
            && let Err(error) = checked.carry(kept)
        {
            eprintln!("prev: what the save left out is not kept for undo: {error}");
        }
        Ok((bytes, checked, pages))
    }

    /// A second reading of the bytes the document came from, while it has no
    /// changes of its own. Nothing was written, so nothing can be lost yet:
    /// the draft's own save is compared like every other.
    fn copy_of_unchanged(&self) -> Option<Box<dyn Document>> {
        let bytes = self.document.unchanged_bytes()?;
        self.check(&bytes, self.document.page_count().ok()?).ok()
    }

    fn save_checked(
        &mut self,
        write: GuardedWriter,
        images: Enhancements,
        changed: bool,
    ) -> Result<bool> {
        let markup = self.document.has_changes() || self.redacted.is_some();
        let with_images = !images.is_empty() || !self.figures.baseline.is_empty();
        if with_images && (self.expected_stamp.is_none() || !self.document.figure_access().1) {
            return Err(Error::Engine(
                "Cannot safely replace images in this file. Export a copy instead.".into(),
            ));
        }
        let (bytes, checked, pages) = self.validated_save()?;
        // The worker always edits the current grade-bearing PDF with its
        // original resources intact. Never adopt the filtered PDF as that
        // base or a later edit would apply the filter twice.
        let materialize = |map: &Enhancements| -> Result<_> {
            let filtered = if map.is_empty() {
                None
            } else {
                Some(crate::sharpen::apply(&bytes, map, None)?)
            };
            let candidate =
                crate::sharpen::validate(filtered.as_deref().unwrap_or(&bytes), pages, None)?;
            figures::compare(self.document.as_ref(), candidate.as_ref(), pages)?;
            Ok(filtered)
        };
        let made = if with_images {
            materialize(&images)
        } else {
            Ok(None)
        };
        // Do not publish a filter that an Undo has replaced meanwhile, or that
        // fits no picture. Still honor a grade due in the same save.
        let superseded = changed && self.figures.superseded();
        let (made, refused) = match made {
            Ok(filtered) if !superseded => (Ok(filtered), None),
            made => {
                let refused = made.err().filter(|_| !superseded);
                if markup || self.typing_on_disk {
                    (materialize(&self.figures.baseline), refused)
                } else {
                    self.figures.refused = refused;
                    self.document = checked;
                    return Ok(false);
                }
            }
        };
        // After an error what is due is still unwritten, so no later save may
        // say there is nothing to do.
        let filtered = made?;
        let current = !superseded && refused.is_none();
        self.figures.refused = refused;
        let bytes = filtered.unwrap_or(bytes);
        // Keep the validated revision for later edits or recovery, even if
        // the writer refused it. Reading the path again could pick up a
        // different file and lose this window's edits.
        self.document = checked;
        let new_stamp = write(&bytes, self.expected_stamp.as_ref()).map_err(|error| {
            self.forget_pages();
            Error::Write(error)
        })?;
        self.set_expected_stamp(new_stamp);
        self.typing_on_disk = false;
        self.redacted = None;
        self.filed();
        Ok(current)
    }

    fn set_expected_stamp(&mut self, stamp: Option<FileStamp>) {
        self.expected_stamp = stamp;
        *self
            .shared_stamp
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = stamp;
    }

    pub(super) fn rename(&mut self, move_file: Renamer) -> Result<RenameMove> {
        if let Some(stop) = self.stopped {
            return Err(Error::WritesStopped(stop));
        }
        let outcome = move_file(&self.path, self.expected_stamp);
        match &outcome {
            RenameMove::Moved { path, identity } => {
                self.path = path.clone();
                self.set_expected_stamp(*identity);
            }
            RenameMove::Stopped(_) | RenameMove::Recovery(_) => {
                self.stopped = Some(WriteStop::Failed);
            }
            RenameMove::Refused(_) => {}
        }
        Ok(outcome)
    }

    /// The document a save's `bytes` hold: it asks for the password this one
    /// was unlocked with (or for none, as this one).
    fn check(&self, bytes: &[u8], pages: usize) -> Result<Box<dyn Document>> {
        opened_whole(self.engine.as_ref(), bytes, self.password.as_deref(), pages)
            .ok_or(Error::SavedUnreadable)
    }

    pub(super) fn enhanced_copy(
        &self,
        edits: crate::sharpen::Enhancements,
        write: EnhancedWriter,
    ) -> Result<()> {
        self.require_page_order()?;
        if edits.values().all(Vec::is_empty) {
            return Err(Error::Engine("No images are sharpened.".into()));
        }
        if !self.document.figure_access().1 {
            return Err(Error::PasswordProtected);
        }
        let password = self.password.as_deref();
        let bytes = crate::sharpen::apply(&self.document.copy_whole()?, &edits, password)?;
        let pages = self.document.page_count()?;
        let validate = |staged: &[u8]| {
            let copy = crate::sharpen::validate(staged, pages, password)?;
            figures::compare(self.document.as_ref(), copy.as_ref(), pages)?;
            if !notes_kept(
                &notes_of(self.document.as_ref(), pages),
                &notes_of(copy.as_ref(), pages),
            ) {
                return Err(Error::SavedLostNotes);
            }
            Ok(())
        };
        write(&bytes, &validate).map_err(Error::Write)
    }

    pub(super) fn export(&mut self, options: &ExportOptions, write: Writer) -> Result<()> {
        if options.pages.is_some() {
            self.require_page_order()?;
        }
        // A whole copy remains for recovery. Sharpened pictures are known by
        // their page, so once the order is lost it goes without them.
        let sharpened = !self.figures.active.is_empty() && !self.page_order_lost;
        let pages = match &options.pages {
            Some(pages) => pages.len(),
            None => self.document.page_count()?,
        };
        let bytes = if sharpened {
            self.figure_copy()?.export(options)?
        } else {
            self.document.export(options)?
        };
        self.check_export(&bytes, options, pages)?;
        write(&bytes).map_err(Error::Engine)
    }

    /// Whether an export's `bytes` open as a document of their own,
    /// without repair, asking for the password chosen for it (or for
    /// none), with `pages` pages.
    fn check_export(&self, bytes: &[u8], options: &ExportOptions, pages: usize) -> Result<()> {
        let password = options.password.as_deref().filter(|p| !p.is_empty());
        opened_whole(self.engine.as_ref(), bytes, password, pages)
            .map(drop)
            .ok_or_else(|| Error::Engine("the copy did not come out as it should".into()))
    }

    /// Every page of the open document, as they are now, copied page by
    /// page into a new unprotected document, for printing: what the
    /// document's catalog points to beyond its pages (bookmarks to pages
    /// taken out, say) is left behind.
    pub(super) fn print_copy(&self) -> Result<Vec<u8>> {
        let pages: Vec<usize> = (0..self.document.page_count()?).collect();
        let bytes = self.extract_visible(&pages)?;
        opened_whole(self.engine.as_ref(), &bytes, None, pages.len())
            .map(|_| bytes)
            .ok_or_else(|| Error::Engine("the copy for printing did not come out whole".into()))
    }
}

/// Each page's notes, as [`notes_of`] gives them, and every field's page,
/// number and value.
type Contents = (Vec<Option<Vec<NoteMark>>>, Vec<(usize, i32, String)>);

/// Whole saves preserve widget numbers. Compare the actual values, including
/// empty fields, without depending on the order of widgets on a page.
fn contents_of(document: &dyn Document, pages: usize) -> Result<Contents> {
    let mut notes = Vec::with_capacity(pages);
    let mut values = Vec::new();
    for page in 0..pages {
        let (marks, fields) = document.marks_and_fields(page)?;
        notes.push(marks.ok().map(note_marks));
        values.extend(
            fields
                .into_iter()
                .map(|field| (page, field.id, field.value)),
        );
    }
    values.sort_unstable();
    Ok((notes, values))
}

fn same_sizes(saved: &[Size], open: &[Size]) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= MARK_DRIFT;
    saved.len() == open.len()
        && std::iter::zip(saved, open)
            .all(|(a, b)| near(a.width, b.width) && near(a.height, b.height))
}

/// How far a mark's edges may drift through a save's own rounding, in points.
const MARK_DRIFT: f32 = 1.0;

/// A note as a saved copy must still hold it. One without a name goes by its
/// kind, as object numbers can change when a whole file is rewritten.
struct NoteMark {
    key: String,
    contents: String,
    rect: Rect,
}

impl NoteMark {
    fn new(note: crate::annotation::Annotation) -> Self {
        let key = if note.named {
            format!("named {}", note.id)
        } else {
            let kind = format!("{:?}", note.kind);
            let kind = kind.split(['(', '{', ' ']).next();
            kind.unwrap_or_default().to_owned()
        };
        Self {
            key,
            contents: note.contents,
            rect: note.rect,
        }
    }

    fn kept_as(&self, saved: &Self) -> bool {
        let sides = |rect: &Rect| [rect.x0, rect.y0, rect.x1, rect.y1];
        let moved = std::iter::zip(sides(&self.rect), sides(&saved.rect))
            .any(|(open, saved)| (open - saved).abs() > MARK_DRIFT);
        self.key == saved.key && self.contents == saved.contents && !moved
    }
}

/// Each page's notes, to tell whether a saved copy kept them. `None` for a
/// page whose notes could not be read.
fn notes_of(document: &dyn Document, pages: usize) -> Vec<Option<Vec<NoteMark>>> {
    (0..pages)
        .map(|page| document.annotations(page).ok().map(note_marks))
        .collect()
}

fn note_marks(notes: Vec<crate::annotation::Annotation>) -> Vec<NoteMark> {
    notes.into_iter().map(NoteMark::new).collect()
}

/// Whether every note of `open` is in `saved`, page by page, with its words
/// and in its place. A page the open document could not read is not compared;
/// notes the saved copy gained (a pop-up MuPDF adds) are not a loss.
fn notes_kept(open: &[Option<Vec<NoteMark>>], saved: &[Option<Vec<NoteMark>>]) -> bool {
    open.iter().zip(saved).all(|(open, saved)| {
        let Some(open) = open else {
            return true;
        };
        let Some(saved) = saved else {
            return open.is_empty();
        };
        let mut rest: Vec<&NoteMark> = saved.iter().collect();
        open.iter().all(|mark| {
            let kept = rest.iter().position(|saved| mark.kept_as(saved));
            kept.map(|at| rest.swap_remove(at)).is_some()
        })
    })
}

#[test]
fn undoing_a_filter_cannot_leave_a_discarded_draft_on_disk() {
    use crate::annotation::{Annotation, Kind};
    use crate::mupdf_engine::MupdfEngine;
    let mut worker = DocumentThread::new(
        MupdfEngine
            .open_bytes(&super::identity_tests::sample_pdf())
            .unwrap(),
        Arc::new(MupdfEngine),
        PathBuf::new(),
        None,
        Default::default(),
    );
    let disk = Arc::new(Mutex::new(Vec::new()));
    let writer = || -> GuardedWriter {
        let disk = Arc::clone(&disk);
        Box::new(move |bytes, _| {
            *disk.lock().unwrap() = bytes.to_vec();
            Ok(None)
        })
    };
    let mut note = Annotation::new("draft", Kind::Note, Rect::new(5., 5., 30., 30.));
    note.contents = "discard me".into();
    worker
        .save(writer(), false, Some(Box::new((0, Edit::Add(note, None)))))
        .unwrap();
    let notes = || {
        MupdfEngine
            .open_bytes(&disk.lock().unwrap())
            .unwrap()
            .annotations(0)
            .unwrap()
    };
    assert_eq!(notes().len(), 1);
    // The filter revision changed after the worker started the explicit save.
    worker.figures.revision += 1;
    assert!(
        !worker
            .save_checked(writer(), Default::default(), true)
            .unwrap()
    );
    assert!(notes().is_empty());
}
