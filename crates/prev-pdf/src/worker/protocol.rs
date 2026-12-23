use super::*;

/// What the UI needs to lay out a document.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentInfo {
    pub repaired: bool,
    pub has_form: bool,
    pub page_sizes: Vec<Size>,
    pub page_labels: Vec<Option<String>>,
    pub title: Option<String>,
    /// Empty until loaded with `DocumentHandle::outline`, which can be slow
    /// for large documents.
    pub outline: Vec<OutlineItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    Ready(DocumentInfo),
    NeedsPassword,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SearchEvent {
    /// Matches on one page; pages without matches are skipped.
    Matches {
        page: usize,
        hits: Vec<Hit>,
    },
    /// A page whose picture Find should read too (a scan, or letters the
    /// file does not name), sent as the search passes it.
    NeedsReading {
        page: usize,
    },
    /// Pages searched so far, out of the total.
    Progress {
        searched: usize,
        total: usize,
    },
    Finished,
}

/// Filled by the document thread before processing the next edit. An undo
/// queued while a removal reply is in flight can still use the exact object.
pub type RemovalToken = Arc<OnceLock<Removed>>;

/// A change to a page's annotations or form fields.
#[derive(Debug, Clone)]
pub enum Edit {
    Add(Annotation, Option<StampContent>),
    Update(Annotation, Option<StampContent>),
    Remove(String),
    Restore(Removed),
    RemoveForUndo(String, RemovalToken),
    RestoreAfterRemoval(RemovalToken),
    SetField { id: i32, value: String },
}

/// An applied edit. Its undo data survives even if reading back the page fails.
#[derive(Clone)]
pub struct Edited {
    pub other_pages: Vec<usize>,
    pub page: usize,
    /// None when a later edit in the same burst brings the page.
    pub snapshot: Option<Result<EditedPage>>,
    /// Set when the edit removed an annotation, to undo it with.
    pub removed: Option<Removed>,
}

/// The display and interaction data read together after an edit.
#[derive(Clone)]
pub struct EditedPage {
    pub display: Arc<dyn PageDisplay>,
    pub markup: PageMarkup,
}

impl std::fmt::Debug for Edited {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Edited(page {})", self.page)
    }
}

/// A change to the document's pages. Page numbers are those before the
/// change.
#[derive(Debug, Clone)]
pub enum PageEdit {
    /// Turns pages clockwise by quarter turns; negative turns go back.
    Rotate {
        pages: Vec<usize>,
        quarter_turns: i32,
    },
    /// Takes pages out; the outcome holds them, to put back.
    Remove(Vec<usize>),
    /// Puts removed pages back, each at its index, lowest first.
    Restore(Vec<(usize, RemovedPage)>),
    /// Puts pages in a new order: `order[i]` is the page that goes to `i`.
    Reorder(Vec<usize>),
    InsertBlank {
        at: usize,
        size: Size,
    },
    /// Inserts every page of a PDF.
    Insert {
        at: usize,
        bytes: Arc<Vec<u8>>,
    },
    /// Crops pages to a rect in page space.
    Crop {
        pages: Vec<usize>,
        rect: Rect,
    },
    /// Gives pages back the crop boxes they had.
    SetCrop(Vec<(usize, CropBox)>),
    /// Applies every redaction mark. Cannot be undone.
    ApplyRedactions,
}

/// What a page edit returned, to undo it with.
#[derive(Debug, Clone, PartialEq)]
pub enum PageOutcome {
    Done,
    /// The removed pages with the index each had, lowest first.
    Removed(Vec<(usize, RemovedPage)>),
    Inserted {
        at: usize,
        count: usize,
    },
    /// The crop boxes the pages had.
    Cropped(Vec<(usize, CropBox)>),
    /// How many redaction marks were applied.
    Redacted(usize),
}

/// The document after a page edit.
#[derive(Debug, Clone)]
pub struct Restructured {
    pub info: DocumentInfo,
    pub outcome: PageOutcome,
    pub figures: Enhancements,
}

/// The revision of the file used to open or last save a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub dev: u64,
    pub ino: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
}

impl FileStamp {
    /// The revision of a file open to be read, wherever its name points by
    /// now.
    pub fn of_file(file: &fs::File) -> std::io::Result<Self> {
        prev_windows::files::reading(file).map(Self::from_facts)
    }

    fn from_facts(facts: prev_windows::files::Facts) -> Self {
        Self {
            len: facts.len,
            dev: facts.volume,
            ino: facts.id,
            mtime_sec: facts.modified_sec,
            mtime_nsec: facts.modified_nsec,
        }
    }

    /// Whether this is still what `path` names, before the file is moved,
    /// written over or handed on.
    pub fn still_at(&self, path: &Path) -> bool {
        prev_windows::files::known(path).is_ok_and(|(facts, metadata)| {
            !metadata.is_symlink() && Self::from_facts(facts) == *self
        })
    }

    pub fn of_path(path: &Path) -> std::io::Result<Self> {
        let (facts, metadata) = prev_windows::files::at(path)?;
        if metadata.is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "the file is a symbolic link",
            ));
        }
        Ok(Self::from_facts(facts))
    }
}

/// The writer must validate the staged bytes before publishing its new file.
pub type EnhancedWriter =
    Box<dyn FnOnce(&[u8], &dyn Fn(&[u8]) -> Result<()>) -> std::result::Result<(), String> + Send>;

/// Writes a saved document's bytes to its file.
pub type Writer = Box<dyn FnOnce(&[u8]) -> std::result::Result<(), String> + Send>;

/// Checks the expected revision when writing and returns the new revision.
pub type GuardedWriter = Box<
    dyn FnOnce(&[u8], Option<&FileStamp>) -> std::result::Result<Option<FileStamp>, String> + Send,
>;

/// Outcome of a rename performed on the document thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameMove {
    /// The file moved to `path`, which now has `identity`.
    Moved {
        path: PathBuf,
        identity: Option<FileStamp>,
    },
    /// The rename was refused or failed safely; the file stays at its old path.
    Refused(String),
    /// The file changed before or during the move: stop further writes so prev never
    /// writes over the wrong file.
    Stopped(String),
}

/// Moves the document's file on the document thread, given its current path
/// and the identity recorded when it was opened or last saved.
pub type Renamer = Box<dyn FnOnce(&std::path::Path, Option<FileStamp>) -> RenameMove + Send>;

/// Annotations of every page that has any.
pub type DocumentAnnotations = Vec<(usize, Vec<Annotation>)>;

/// A page's annotations and form fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageMarkup {
    pub annotations: Vec<Annotation>,
    pub fields: Vec<Field>,
}

pub(super) enum Request {
    Markup(usize, oneshot::Sender<Result<PageMarkup>>),
    AllAnnotations(oneshot::Sender<Result<DocumentAnnotations>>),
    Edit(usize, Box<Edit>, oneshot::Sender<Result<Edited>>),
    Figures(u64, Enhancements),
    Save(
        GuardedWriter,
        bool,
        Option<Box<(usize, Edit)>>,
        oneshot::Sender<Result<()>>,
    ),
    DiskMatchesOpened(oneshot::Sender<bool>),
    StopWrites,
    Rename(Renamer, oneshot::Sender<Result<RenameMove>>),
    Pages(PageEdit, oneshot::Sender<Result<Restructured>>),
    Extract(Vec<usize>, oneshot::Sender<Result<Vec<u8>>>),
    Lift(usize, String, oneshot::Sender<Result<Lifted>>),
    Draft(
        usize,
        Box<Annotation>,
        bool,
        oneshot::Sender<Result<Arc<dyn PageDisplay>>>,
    ),
    AnnotationLayer(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Metadata(oneshot::Sender<Metadata>),
    Export(ExportOptions, Writer, oneshot::Sender<Result<()>>),
    EnhancedCopy(
        crate::sharpen::Enhancements,
        EnhancedWriter,
        oneshot::Sender<Result<()>>,
    ),
    PrintCopy(oneshot::Sender<Result<Vec<u8>>>),
    Authenticate(String, oneshot::Sender<Result<Option<DocumentInfo>>>),
    Display(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Links(usize, oneshot::Sender<Result<Vec<Link>>>),
    Outline(oneshot::Sender<Result<Vec<OutlineItem>>>),
    Search {
        view: Option<Ticket>,
        origin: usize,
        needle: String,
        ticket: Ticket,
        events: stream::UnboundedSender<SearchEvent>,
    },
}
