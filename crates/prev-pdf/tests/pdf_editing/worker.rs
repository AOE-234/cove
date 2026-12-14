//! The document thread and render pool.

use crate::common;

use std::sync::Arc;

use futures::StreamExt;
use futures::executor::block_on;
use prev_pdf::engine::{Bitmap, Engine, LinkTarget, PageDisplay};
use prev_pdf::geometry::{PixelRect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::text::TextLayout;
use prev_pdf::worker::{DocumentHandle, Opened, RenderPool, SearchEvent, Ticket, flatten};

fn engine() -> Arc<dyn Engine> {
    Arc::new(MupdfEngine)
}

fn fixture(dir: &tempfile::TempDir, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join("fixture.pdf");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open_ready(dir: &tempfile::TempDir) -> (DocumentHandle, prev_pdf::worker::DocumentInfo) {
    let (handle, opened) =
        DocumentHandle::open(engine(), fixture(dir, &common::navigation_fixture()));
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(info) => (handle, info),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

#[test]
fn opens_with_layout_info() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, info) = open_ready(&dir);
    assert_eq!(
        info.page_sizes,
        vec![
            Size::new(612.0, 792.0),
            Size::new(842.0, 595.0),
            Size::new(792.0, 612.0)
        ]
    );
    assert_eq!(info.page_labels[1].as_deref(), Some("ii"));
    assert!(info.outline.is_empty(), "loaded separately");
    assert_eq!(flatten(block_on(handle.outline())).unwrap().len(), 2);
    let links = flatten(block_on(handle.links(0))).unwrap();
    assert!(
        links
            .iter()
            .any(|link| matches!(link.target, LinkTarget::Page { index: 1, .. }))
    );
}

#[test]
fn renders_on_the_pool() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let pool = RenderPool::new(2);
    let display = flatten(block_on(handle.display(0))).unwrap();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 306,
        height: 396,
    };
    let bitmap = flatten(block_on(pool.render(
        Arc::clone(&display),
        0.5,
        area,
        0,
        Ticket::new(),
    )))
    .unwrap();
    assert_eq!((bitmap.width, bitmap.height), (306, 396));
    let text = flatten(block_on(pool.text(display, 0, Ticket::new()))).unwrap();
    assert_eq!(text.lines.len(), 2);
}

#[test]
fn cancelled_jobs_resolve_as_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let pool = RenderPool::new(1);
    let display = flatten(block_on(handle.display(0))).unwrap();
    let ticket = Ticket::new();
    ticket.cancel();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 10,
        height: 10,
    };
    assert!(block_on(pool.render(display, 1.0, area, 0, ticket)).is_err());
}

type Gate = Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

/// A page whose render waits until the gate opens, then records its name.
struct GatedPage {
    name: &'static str,
    gate: Gate,
    rendered: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl PageDisplay for GatedPage {
    fn size(&self) -> Size {
        Size::new(1.0, 1.0)
    }

    fn render(&self, _: f32, _: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        let (open, changed) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
        drop(open);
        self.rendered.lock().unwrap().push(self.name);
        Ok(Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        })
    }

    fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
        Ok(TextLayout::default())
    }
}

#[test]
fn higher_priority_jobs_run_first() {
    let pool = RenderPool::new(1);
    let gate: Gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let rendered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let page = |name| {
        Arc::new(GatedPage {
            name,
            gate: Arc::clone(&gate),
            rendered: Arc::clone(&rendered),
        })
    };
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };

    let blocker = pool.render(page("blocker"), 1.0, area, 0, Ticket::new());
    // Wait until the only worker is inside the blocker, so the next two queue.
    while !pool.is_idle_queue() {
        std::thread::yield_now();
    }
    let low = pool.render(page("low"), 1.0, area, 9, Ticket::new());
    let high = pool.render(page("high"), 1.0, area, 1, Ticket::new());
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    for receiver in [blocker, low, high] {
        block_on(receiver).unwrap().unwrap();
    }
    assert_eq!(*rendered.lock().unwrap(), vec!["blocker", "high", "low"]);
}

#[test]
fn search_streams_matches_per_page() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let events: Vec<SearchEvent> = block_on(handle.search("page".into(), Ticket::new()).collect());
    let pages: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            SearchEvent::Matches { page, .. } => Some(*page),
            _ => None,
        })
        .collect();
    assert_eq!(pages, vec![1, 2]);
    assert_eq!(events.last(), Some(&SearchEvent::Finished));
    assert!(events.contains(&SearchEvent::Progress {
        searched: 3,
        total: 3
    }));
}

#[test]
fn sparse_pages_only_need_recognition_when_their_native_words_did_not_match() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    // Both short pages look like scans. Only the second says "two".
    let events: Vec<_> = block_on(handle.search("two".into(), Ticket::new()).collect());
    assert!(events.iter().any(|event| matches!(event, SearchEvent::Matches { page: 1, .. })));
    assert!(!events.contains(&SearchEvent::NeedsReading { page: 1 }));
    assert!(events.contains(&SearchEvent::NeedsReading { page: 2 }));
}

#[test]
fn a_long_search_keeps_the_display_the_reader_is_using() {
    let dir = tempfile::tempdir().unwrap();
    let kids: String = (3..67).map(|id| format!("{id} 0 R ")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count 64 /Kids [{kids}] >>").into_bytes(),
    ];
    objects.resize(66, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec());
    let (handle, opened) = DocumentHandle::open(engine(), fixture(&dir, &common::assemble_pdf(&objects)));
    assert!(matches!(flatten(block_on(opened)).unwrap(), Opened::Ready(_)));
    let current = flatten(block_on(handle.display(10))).unwrap();
    let events: Vec<_> = block_on(handle.search_from(10, "page".into(), Ticket::new()).collect());
    assert_eq!(events.last(), Some(&SearchEvent::Finished));
    assert!(events.contains(&SearchEvent::Progress { searched: 64, total: 64 }));
    let after = flatten(block_on(handle.display(10))).unwrap();
    assert!(Arc::ptr_eq(&current, &after), "Find evicted the visible page");
}

#[test]
fn a_new_search_replaces_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let first = handle.search("page".into(), Ticket::new());
    let second = handle.search("hello".into(), Ticket::new());
    let second_events: Vec<SearchEvent> = block_on(second.collect());
    assert!(matches!(
        second_events.first(),
        Some(SearchEvent::Matches { page: 0, .. })
    ));
    let first_events: Vec<SearchEvent> = block_on(first.collect());
    assert!(
        !first_events.contains(&SearchEvent::Finished),
        "replaced search never finishes"
    );
}

#[test]
fn password_flow() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut bytes = Vec::new();
    source.write_to_with_options(&mut bytes, options).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (handle, opened) = DocumentHandle::open(engine(), fixture(&dir, &bytes));
    assert_eq!(flatten(block_on(opened)).unwrap(), Opened::NeedsPassword);
    assert_eq!(
        flatten(block_on(handle.authenticate("nope".into()))).unwrap(),
        None
    );
    let info = flatten(block_on(handle.authenticate("secret".into())))
        .unwrap()
        .unwrap();
    assert_eq!(info.page_sizes.len(), 3);
}

#[test]
fn open_errors_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (_handle, opened) = DocumentHandle::open(engine(), dir.path().join("missing.pdf"));
    assert!(flatten(block_on(opened)).is_err());
}

/// Every `startxref` and `/Prev` offset points at a cross-reference table
/// or stream, so readers need no repair.
fn assert_xref_chain_intact(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let mut offsets: Vec<usize> = Vec::new();
    for (index, _) in text.match_indices("startxref") {
        let rest = text[index + "startxref".len()..].trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        offsets.push(digits.parse().unwrap());
    }
    // Only trailers: outline items have /Prev entries too.
    for (index, _) in text.match_indices("trailer") {
        let trailer = &text[index..];
        let trailer = &trailer[..trailer.find("startxref").unwrap_or(trailer.len())];
        if let Some(position) = trailer.find("/Prev") {
            let rest = trailer[position + "/Prev".len()..].trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            offsets.push(digits.parse().unwrap());
        }
    }
    assert!(!offsets.is_empty());
    for offset in offsets {
        let at = &bytes[offset..(offset + 20).min(bytes.len())];
        let at = String::from_utf8_lossy(at);
        assert!(
            at.starts_with("xref") || at.split_whitespace().nth(2) == Some("obj"),
            "offset {offset} points at {at:?}"
        );
    }
}

#[test]
fn repeated_saves_stay_valid_and_keep_every_edit() {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;
    use prev_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let mut ids = Vec::new();
    for round in 0..3 {
        let annotation = Annotation::new(
            new_id(),
            Kind::Square,
            Rect::new(
                10.0 + round as f32 * 60.0,
                10.0,
                50.0 + round as f32 * 60.0,
                50.0,
            ),
        );
        ids.push(annotation.id.clone());
        flatten(block_on(handle.edit(0, Edit::Add(annotation, None)))).unwrap();
        let target = path.clone();
        flatten(block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        }))))
        .unwrap();
        assert_xref_chain_intact(&std::fs::read(&path).unwrap());
    }
    let reopened = MupdfEngine.open(&path).unwrap();
    let found: Vec<String> = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|annotation| annotation.id)
        .collect();
    for id in &ids {
        assert!(found.contains(id), "{id} lost, found {found:?}");
    }
    // Edits after a save still land in the document.
    let markup = flatten(block_on(handle.markup(0))).unwrap();
    assert_eq!(
        markup
            .annotations
            .iter()
            .filter(|annotation| annotation.kind == Kind::Square)
            .count(),
        3
    );
}

#[test]
fn removals_undo_after_a_save() {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;
    use prev_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let save = |handle: &DocumentHandle| {
        let target = path.clone();
        flatten(block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        }))))
        .unwrap();
    };
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(20.0, 20.0, 40.0, 40.0));
    note.contents = "keep".into();
    flatten(block_on(handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
    save(&handle);
    let removed = flatten(block_on(handle.edit(0, Edit::Remove(note.id.clone()))))
        .unwrap()
        .removed
        .unwrap();
    save(&handle);
    let restored = flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
    assert!(
        restored
            .snapshot
            .unwrap()
            .markup
            .annotations
            .iter()
            .any(|annotation| annotation.id == note.id && annotation.contents == "keep")
    );
    save(&handle);
    assert_xref_chain_intact(&std::fs::read(&path).unwrap());
}

/// A job raised while waiting runs before others that were ahead of it; one
/// already done cannot be raised.
#[test]
fn a_waiting_job_can_be_raised() {
    let pool = RenderPool::new(1);
    let gate: Gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let rendered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let page = |name| {
        Arc::new(GatedPage {
            name,
            gate: Arc::clone(&gate),
            rendered: Arc::clone(&rendered),
        })
    };
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };

    let blocker = pool.render(page("blocker"), 1.0, area, 0, Ticket::new());
    while !pool.is_idle_queue() {
        std::thread::yield_now();
    }
    let ahead = Ticket::new();
    let in_view = pool.render(page("in view"), 1.0, area, 16, Ticket::new());
    let later = pool.render(page("ahead"), 1.0, area, 64, ahead.clone());
    let other = pool.render(page("other ahead"), 1.0, area, 64, Ticket::new());
    assert!(pool.raise(&ahead, 8));
    // Raising never lowers.
    assert!(pool.raise(&ahead, 100));
    assert!(!pool.raise(&Ticket::new(), 0));
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    for receiver in [blocker, in_view, later, other] {
        block_on(receiver).unwrap().unwrap();
    }
    assert_eq!(
        *rendered.lock().unwrap(),
        vec!["blocker", "ahead", "in view", "other ahead"]
    );
    assert!(!pool.raise(&ahead, 0), "already done");
}

/// MuPDF, except that no bytes it is given ever open, as if what a save
/// or an export made were damaged.
struct NothingReadsBack;

impl Engine for NothingReadsBack {
    fn open(
        &self,
        path: &std::path::Path,
    ) -> prev_pdf::engine::Result<Box<dyn prev_pdf::engine::Document>> {
        MupdfEngine.open(path)
    }

    fn open_bytes(
        &self,
        _: &[u8],
    ) -> prev_pdf::engine::Result<Box<dyn prev_pdf::engine::Document>> {
        Err(prev_pdf::engine::Error::Open("damaged".into()))
    }
}

/// A save or an export whose result does not open is never handed to be
/// written: the file stays as it was, the export's destination is never
/// touched, and no later save of that document is written either.
#[test]
fn what_does_not_open_is_never_written() {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::engine::{Error, ExportOptions, WriteStop};
    use prev_pdf::geometry::Rect;
    use prev_pdf::worker::Edit;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(&dir, &common::navigation_fixture());
    let before = std::fs::read(&path).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(NothingReadsBack), path.clone());
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::Ready(_)
    ));
    let writes = Arc::new(AtomicUsize::new(0));
    let writer = |writes: &Arc<AtomicUsize>| -> prev_pdf::worker::Writer {
        let writes = writes.clone();
        Box::new(move |_: &[u8]| {
            writes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    };
    let note = Annotation::new(new_id(), Kind::Square, Rect::new(10.0, 10.0, 50.0, 50.0));
    flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
    let saved = flatten(block_on(handle.save(writer(&writes))));
    assert!(matches!(saved, Err(Error::SavedUnreadable)), "{saved:?}");
    let again = flatten(block_on(handle.save(writer(&writes))));
    assert!(
        matches!(again, Err(Error::WritesStopped(WriteStop::Failed))),
        "{again:?}"
    );
    for pages in [None, Some(vec![0])] {
        let options = ExportOptions {
            pages,
            ..Default::default()
        };
        let exported = flatten(block_on(handle.export(options, writer(&writes))));
        assert!(
            exported.is_err(),
            "an export that does not open was written"
        );
    }
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

mod short_save {
    use super::*;
    use prev_pdf::annotation::{Annotation, Field, Kind, Removed, StampContent, new_id};
    use prev_pdf::engine::{
        CropBox, Document, Error, ExportOptions, Lifted, Link, Metadata, OutlineItem, RemovedPage,
        Result,
    };
    use prev_pdf::geometry::Rect;
    use prev_pdf::worker::Edit;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ShortSaveEngine;

    impl Engine for ShortSaveEngine {
        fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
            Ok(Box::new(ShortSave(MupdfEngine.open(path)?)))
        }

        fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
            MupdfEngine.open_bytes(bytes)
        }
    }

    struct ShortSave(Box<dyn Document>);

    // Everything but serialization is an ordinary MuPDF document.
    macro_rules! forward_to_mupdf {
        ($(fn $name:ident($receiver:ident: $receiver_type:ty $(, $arg:ident: $ty:ty)*)
            -> $result:ty;)*) => {
            $(fn $name($receiver: $receiver_type $(, $arg: $ty)*) -> $result {
                $receiver.0.$name($($arg),*)
            })*
        };
    }

    impl Document for ShortSave {
        fn save(&mut self) -> Result<Vec<u8>> {
            Ok(common::form_fixture())
        }

        forward_to_mupdf! {
            fn needs_password(self: &Self) -> bool;
            fn authenticate(self: &mut Self, password: &str) -> bool;
            fn page_count(self: &Self) -> Result<usize>;
            fn page_size(self: &Self, index: usize) -> Result<Size>;
            fn page_label(self: &Self, index: usize) -> Option<String>;
            fn title(self: &Self) -> Option<String>;
            fn metadata(self: &Self) -> Metadata;
            fn outline(self: &Self) -> Result<Vec<OutlineItem>>;
            fn links(self: &Self, index: usize) -> Result<Vec<Link>>;
            fn display(self: &Self, index: usize) -> Result<Arc<dyn PageDisplay>>;
            fn annotations(self: &Self, page: usize) -> Result<Vec<Annotation>>;
            fn add_annotation(self: &mut Self, page: usize, annotation: &Annotation, content: Option<&StampContent>) -> Result<()>;
            fn update_annotation(self: &mut Self, page: usize, annotation: &Annotation, content: Option<&StampContent>) -> Result<()>;
            fn remove_annotation(self: &mut Self, page: usize, id: &str) -> Result<Removed>;
            fn restore_annotation(self: &mut Self, page: usize, removed: &Removed) -> Result<()>;
            fn fields(self: &Self, page: usize) -> Result<Vec<Field>>;
            fn set_field(self: &mut Self, page: usize, id: i32, value: &str) -> Result<()>;
            fn has_changes(self: &Self) -> bool;
            fn was_repaired(self: &Self) -> bool;
            fn rotate_page(self: &mut Self, page: usize, quarter_turns: i32) -> Result<()>;
            fn remove_page(self: &mut Self, page: usize) -> Result<RemovedPage>;
            fn restore_page(self: &mut Self, at: usize, removed: &RemovedPage) -> Result<()>;
            fn move_page(self: &mut Self, from: usize, to: usize) -> Result<()>;
            fn insert_blank_page(self: &mut Self, at: usize, size: Size) -> Result<()>;
            fn insert_document(self: &mut Self, at: usize, bytes: &[u8]) -> Result<usize>;
            fn extract_pages(self: &Self, pages: &[usize]) -> Result<Vec<u8>>;
            fn crop_page(self: &mut Self, page: usize, rect: Rect) -> Result<CropBox>;
            fn set_crop_box(self: &mut Self, page: usize, crop: &CropBox) -> Result<CropBox>;
            fn apply_redactions(self: &mut Self) -> Result<usize>;
            fn lift_annotation(self: &Self, page: usize, id: &str) -> Result<Lifted>;
            fn draft_annotation(self: &mut Self, page: usize, annotation: &Annotation, fresh: bool) -> Result<Arc<dyn PageDisplay>>;
            fn annotation_layer(self: &Self, page: usize) -> Result<Arc<dyn PageDisplay>>;
            fn export(self: &mut Self, options: &ExportOptions) -> Result<Vec<u8>>;
            fn copy_whole(self: &Self) -> Result<Vec<u8>>;
        }
    }

    /// Wish 162: a save whose bytes open fine, with every page, but have
    /// lost a note (as MuPDF's cross-document race once lost a typed grade)
    /// is refused before it replaces the file.
    struct LosesNotesEngine;

    impl Engine for LosesNotesEngine {
        fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
            let original = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
            Ok(Box::new(LosesNotes {
                document: MupdfEngine.open(path)?,
                original,
            }))
        }

        fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
            MupdfEngine.open_bytes(bytes)
        }
    }

    /// An ordinary MuPDF document whose save gives the file as it was
    /// read: every page is there, the note added since is not.
    struct LosesNotes {
        document: Box<dyn Document>,
        original: Vec<u8>,
    }

    impl Document for LosesNotes {
        fn save(&mut self) -> Result<Vec<u8>> {
            Ok(self.original.clone())
        }

        fn needs_password(&self) -> bool {
            self.document.needs_password()
        }
        fn authenticate(&mut self, password: &str) -> bool {
            self.document.authenticate(password)
        }
        fn page_count(&self) -> Result<usize> {
            self.document.page_count()
        }
        fn page_size(&self, index: usize) -> Result<Size> {
            self.document.page_size(index)
        }
        fn page_label(&self, index: usize) -> Option<String> {
            self.document.page_label(index)
        }
        fn title(&self) -> Option<String> {
            self.document.title()
        }
        fn metadata(&self) -> Metadata {
            self.document.metadata()
        }
        fn outline(&self) -> Result<Vec<OutlineItem>> {
            self.document.outline()
        }
        fn links(&self, index: usize) -> Result<Vec<Link>> {
            self.document.links(index)
        }
        fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>> {
            self.document.display(index)
        }
        fn annotations(&self, page: usize) -> Result<Vec<Annotation>> {
            self.document.annotations(page)
        }
        fn add_annotation(
            &mut self,
            page: usize,
            annotation: &Annotation,
            content: Option<&StampContent>,
        ) -> Result<()> {
            self.document.add_annotation(page, annotation, content)
        }
        fn update_annotation(
            &mut self,
            page: usize,
            annotation: &Annotation,
            content: Option<&StampContent>,
        ) -> Result<()> {
            self.document.update_annotation(page, annotation, content)
        }
        fn remove_annotation(&mut self, page: usize, id: &str) -> Result<Removed> {
            self.document.remove_annotation(page, id)
        }
        fn restore_annotation(&mut self, page: usize, removed: &Removed) -> Result<()> {
            self.document.restore_annotation(page, removed)
        }
        fn fields(&self, page: usize) -> Result<Vec<Field>> {
            self.document.fields(page)
        }
        fn set_field(&mut self, page: usize, id: i32, value: &str) -> Result<()> {
            self.document.set_field(page, id, value)
        }
        fn has_changes(&self) -> bool {
            self.document.has_changes()
        }
        fn was_repaired(&self) -> bool {
            self.document.was_repaired()
        }
        fn rotate_page(&mut self, page: usize, quarter_turns: i32) -> Result<()> {
            self.document.rotate_page(page, quarter_turns)
        }
        fn remove_page(&mut self, page: usize) -> Result<RemovedPage> {
            self.document.remove_page(page)
        }
        fn restore_page(&mut self, at: usize, removed: &RemovedPage) -> Result<()> {
            self.document.restore_page(at, removed)
        }
        fn move_page(&mut self, from: usize, to: usize) -> Result<()> {
            self.document.move_page(from, to)
        }
        fn insert_blank_page(&mut self, at: usize, size: Size) -> Result<()> {
            self.document.insert_blank_page(at, size)
        }
        fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize> {
            self.document.insert_document(at, bytes)
        }
        fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>> {
            self.document.extract_pages(pages)
        }
        fn crop_page(&mut self, page: usize, rect: Rect) -> Result<CropBox> {
            self.document.crop_page(page, rect)
        }
        fn set_crop_box(&mut self, page: usize, crop: &CropBox) -> Result<CropBox> {
            self.document.set_crop_box(page, crop)
        }
        fn apply_redactions(&mut self) -> Result<usize> {
            self.document.apply_redactions()
        }
        fn lift_annotation(&self, page: usize, id: &str) -> Result<Lifted> {
            self.document.lift_annotation(page, id)
        }
        fn draft_annotation(
            &mut self,
            page: usize,
            annotation: &Annotation,
            fresh: bool,
        ) -> Result<Arc<dyn PageDisplay>> {
            self.document.draft_annotation(page, annotation, fresh)
        }
        fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>> {
            self.document.annotation_layer(page)
        }
        fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>> {
            self.document.export(options)
        }
        fn copy_whole(&self) -> Result<Vec<u8>> {
            self.document.copy_whole()
        }
    }

    #[test]
    fn a_save_that_lost_a_note_is_refused_before_it_replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let before = common::navigation_fixture();
        let path = fixture(&dir, &before);
        let (handle, opened) = DocumentHandle::open(Arc::new(LosesNotesEngine), path.clone());
        let Opened::Ready(_) = flatten(block_on(opened)).unwrap() else {
            panic!("fixture asks for a password");
        };
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 35.0, 35.0));
        note.contents = "Grade: A-".into();
        flatten(block_on(handle.edit(1, Edit::Add(note, None)))).unwrap();

        let writes = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&writes);
        let target = path.clone();
        let result = flatten(block_on(handle.save(Box::new(move |bytes| {
            called.fetch_add(1, Ordering::SeqCst);
            std::fs::write(target, bytes).map_err(|error| error.to_string())
        }))));
        assert_eq!(
            writes.load(Ordering::SeqCst),
            0,
            "a save that lost the note replaced the file ({result:?})"
        );
        assert_eq!(result, Err(Error::SavedLostNotes));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // The note is still in the window, to export.
        let kept = flatten(block_on(handle.markup(1))).unwrap().annotations;
        assert!(
            kept.iter().any(|note| note.contents == "Grade: A-"),
            "{kept:?}"
        );
    }

    #[test]
    fn a_readable_save_missing_the_new_form_value_never_reaches_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let before = common::form_fixture();
        let path = fixture(&dir, &before);
        let (handle, opened) = DocumentHandle::open(Arc::new(ShortSaveEngine), path.clone());
        flatten(block_on(opened)).unwrap();
        flatten(block_on(handle.edit(
            0,
            Edit::SetField {
                id: 6,
                value: "95/100".into(),
            },
        )))
        .unwrap();
        let result = flatten(block_on(handle.save(Box::new(|_| panic!("lost grade")))));
        assert!(matches!(result, Err(Error::Engine(reason)) if reason.contains("form field")));
        assert_eq!(std::fs::read(path).unwrap(), before);
        let fields = flatten(block_on(handle.markup(0))).unwrap().fields;
        assert!(fields.iter().any(|field| field.value == "95/100"));
    }

    #[test]
    fn short_readable_save_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let before = common::navigation_fixture();
        let path = fixture(&dir, &before);
        let (handle, opened) = DocumentHandle::open(Arc::new(ShortSaveEngine), path.clone());
        let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
            panic!("fixture asks for a password");
        };
        assert_eq!(info.page_sizes.len(), 3);

        let short = MupdfEngine.open_bytes(&common::form_fixture()).unwrap();
        assert_eq!(short.page_count().unwrap(), 1);
        assert!(!short.needs_password() && !short.was_repaired());
        let note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 35.0, 35.0));
        flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();

        let writes = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&writes);
        let target = path.clone();
        let result = flatten(block_on(handle.save(Box::new(move |bytes| {
            called.fetch_add(1, Ordering::SeqCst);
            std::fs::write(target, bytes).map_err(|error| error.to_string())
        }))));
        assert_eq!(result, Err(Error::SavedUnreadable));
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(MupdfEngine.open(&path).unwrap().page_count().unwrap(), 3);
    }
}

#[test]
fn changing_radio_selection_refreshes_the_other_page() {
    use prev_pdf::worker::Edit;
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [6 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [7 0 R] >>".to_vec(),
        b"<< /FT /Btn /Ff 49152 /T (grade) /V /B /Kids [6 0 R 7 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [20 20 40 40] /P 3 0 R /AS /Off /AP << /N << /A 8 0 R /Off 9 0 R >> >> >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [20 20 40 40] /P 4 0 R /AS /B /AP << /N << /B 8 0 R /Off 9 0 R >> >> >>".to_vec(),
        common::stream_object("/BBox [0 0 20 20]", b"0 g 0 0 20 20 re f"),
        common::stream_object("/BBox [0 0 20 20]", b""),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, opened) = DocumentHandle::open(engine(), fixture(&dir, &bytes));
    flatten(block_on(opened)).unwrap();
    let other = || flatten(block_on(handle.display(1))).unwrap();
    let before = other();
    assert!(Arc::ptr_eq(&before, &other()));
    flatten(block_on(handle.edit(
        0,
        Edit::SetField {
            id: 6,
            value: "A".into(),
        },
    )))
    .unwrap();
    assert!(!Arc::ptr_eq(&before, &other()));
    let fields = flatten(block_on(handle.markup(1))).unwrap().fields;
    assert_eq!(fields[0].value, "A");
    assert!(!fields[0].is_on());
}
