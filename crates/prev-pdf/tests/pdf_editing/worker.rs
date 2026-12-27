//! The document thread, render pool, search, and save-validation safeguards.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{display_of, edit_doc, markup_of, note, open_handle, save_handle};

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::StreamExt;
use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Field, Kind, Removed, StampContent, new_id};
use prev_pdf::engine::{
    Bitmap, CropBox, Document, Engine, Error, ExportOptions, Lifted, Link, LinkTarget, Metadata,
    OutlineItem, PageDisplay, RemovedPage, Result, WriteStop,
};
use prev_pdf::geometry::{PixelRect, Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::text::TextLayout;
use prev_pdf::worker::{
    DocumentHandle, Edit, Edited, Opened, PageEdit, RenameMove, RenderPool, SearchEvent, Ticket,
    flatten,
};

fn write_file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn assert_xref_chain_intact(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let mut offsets: Vec<usize> = Vec::new();
    for (index, _) in text.match_indices("startxref") {
        let rest = text[index + "startxref".len()..].trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        offsets.push(digits.parse().unwrap());
    }
    for (index, _) in text.match_indices("trailer") {
        let trailer = &text[index..];
        let trailer = &trailer[..trailer.find("startxref").unwrap_or(trailer.len())];
        if let Some(pos) = trailer.find("/Prev") {
            let rest = trailer[pos + "/Prev".len()..].trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            offsets.push(digits.parse().unwrap());
        }
    }
    assert!(!offsets.is_empty());
    for offset in offsets {
        let at = String::from_utf8_lossy(&bytes[offset..(offset + 20).min(bytes.len())]);
        assert!(
            at.starts_with("xref") || at.split_whitespace().nth(2) == Some("obj"),
            "offset {offset} points at {at:?}"
        );
    }
}

#[test]
fn opens_renders_cancels_authenticates_and_reports_errors() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, info, _) = open_handle(&dir, "nav.pdf", &common::navigation_fixture());
    assert_eq!(
        info.page_sizes,
        vec![
            Size::new(612., 792.),
            Size::new(842., 595.),
            Size::new(792., 612.)
        ]
    );
    assert_eq!(info.page_labels[1].as_deref(), Some("ii"));
    assert!(info.outline.is_empty());
    assert_eq!(flatten(block_on(handle.outline())).unwrap().len(), 2);
    assert!(
        flatten(block_on(handle.links(0)))
            .unwrap()
            .iter()
            .any(|l| matches!(l.target, LinkTarget::Page { index: 1, .. }))
    );

    let pool = RenderPool::new(2);
    let display = display_of(&handle, 0);
    let bitmap = flatten(block_on(pool.render(
        Arc::clone(&display),
        0.5,
        PixelRect {
            x: 0,
            y: 0,
            width: 306,
            height: 396,
        },
        0,
        Ticket::new(),
    )))
    .unwrap();
    assert_eq!((bitmap.width, bitmap.height), (306, 396));
    assert_eq!(
        flatten(block_on(pool.text(Arc::clone(&display), 0, Ticket::new())))
            .unwrap()
            .lines
            .len(),
        2
    );

    let cancelled = Ticket::new();
    cancelled.cancel();
    assert!(
        block_on(pool.render(
            display,
            1.0,
            PixelRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            0,
            cancelled,
        ))
        .is_err()
    );

    let (_missing, opened) =
        DocumentHandle::open(Arc::new(MupdfEngine), dir.path().join("missing.pdf"));
    assert!(flatten(block_on(opened)).is_err());

    // Password authentication flow.
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut opts = PdfWriteOptions::default();
    opts.set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut encrypted = Vec::new();
    source.write_to_with_options(&mut encrypted, opts).unwrap();
    let (enc_handle, opened) = DocumentHandle::open(
        Arc::new(MupdfEngine),
        write_file(&dir, "enc.pdf", &encrypted),
    );
    assert_eq!(flatten(block_on(opened)).unwrap(), Opened::NeedsPassword);
    assert_eq!(
        flatten(block_on(enc_handle.authenticate("nope".into()))).unwrap(),
        None
    );
    assert_eq!(
        flatten(block_on(enc_handle.authenticate("secret".into())))
            .unwrap()
            .unwrap()
            .page_sizes
            .len(),
        3
    );
}

/// Whether a page is being drawn, and whether it may go on.
type Gate = Arc<(std::sync::Mutex<(bool, bool)>, std::sync::Condvar)>;

struct GatedPage {
    name: &'static str,
    gate: Gate,
    rendered: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl PageDisplay for GatedPage {
    fn size(&self) -> Size {
        Size::new(1.0, 1.0)
    }

    fn render(&self, _: f32, _: PixelRect) -> Result<Bitmap> {
        let (state, changed) = &*self.gate;
        let mut state = state.lock().unwrap();
        state.0 = true;
        changed.notify_all();
        drop(changed.wait_while(state, |(_, open)| !*open).unwrap());
        self.rendered.lock().unwrap().push(self.name);
        Ok(Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        })
    }

    fn shared_text(&self) -> Result<Arc<TextLayout>> {
        Ok(Arc::default())
    }
}

#[test]
fn render_pool_priority_and_job_raising() {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    let run_gated = |raise: bool| -> Vec<&'static str> {
        let pool = RenderPool::new(1);
        let gate = Gate::default();
        let rendered = Arc::new(std::sync::Mutex::new(Vec::new()));
        let page = |name| {
            Arc::new(GatedPage {
                name,
                gate: Arc::clone(&gate),
                rendered: Arc::clone(&rendered),
            })
        };
        let blocker = pool.render(page("blocker"), 1.0, area, 0, Ticket::new());
        let state = gate.0.lock().unwrap();
        drop(gate.1.wait_while(state, |(drawing, _)| !*drawing).unwrap());
        let mut jobs = vec![blocker];
        let mut ahead = None;
        if raise {
            let ticket = Ticket::new();
            jobs.push(pool.render(page("in view"), 1.0, area, 16, Ticket::new()));
            jobs.push(pool.render(page("ahead"), 1.0, area, 64, ticket.clone()));
            jobs.push(pool.render(page("other ahead"), 1.0, area, 64, Ticket::new()));
            assert!(
                pool.raise(&ticket, 8)
                    && pool.raise(&ticket, 100)
                    && !pool.raise(&Ticket::new(), 0)
            );
            ahead = Some(ticket);
        } else {
            jobs.push(pool.render(page("low"), 1.0, area, 9, Ticket::new()));
            jobs.push(pool.render(page("high"), 1.0, area, 1, Ticket::new()));
        }
        gate.0.lock().unwrap().1 = true;
        gate.1.notify_all();
        for rx in jobs {
            block_on(rx).unwrap().unwrap();
        }
        if let Some(ticket) = ahead {
            assert!(!pool.raise(&ticket, 0), "already done");
        }
        rendered.lock().unwrap().clone()
    };
    assert_eq!(run_gated(false), ["blocker", "high", "low"]);
    assert_eq!(
        run_gated(true),
        ["blocker", "ahead", "in view", "other ahead"]
    );
}

struct Undrawable;

impl PageDisplay for Undrawable {
    fn size(&self) -> Size {
        Size::new(1.0, 1.0)
    }

    fn render(&self, _: f32, _: PixelRect) -> Result<Bitmap> {
        panic!("a damaged picture")
    }

    fn shared_text(&self) -> Result<Arc<TextLayout>> {
        Ok(Arc::default())
    }
}

#[test]
fn a_page_that_cannot_be_drawn_leaves_its_thread_to_the_others() {
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    let pool = RenderPool::new(1);
    let picture = pool.render(Arc::new(Undrawable), 1.0, area, 0, Ticket::new());
    assert!(block_on(picture).is_err());
    let mut text = pool.text(Arc::new(Undrawable), 0, Ticket::new());
    let waiting = std::time::Instant::now();
    while text.try_recv().unwrap().is_none() {
        assert!(waiting.elapsed().as_secs() < 10, "nothing works any more");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn find_follows_edits_to_pages_it_has_already_read() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "nav.pdf", &common::navigation_fixture());
    let pages_with = |word: &str| -> Vec<usize> {
        block_on(
            handle
                .search(word.into(), Ticket::new())
                .collect::<Vec<_>>(),
        )
        .iter()
        .filter_map(|event| match event {
            SearchEvent::Matches { page, .. } => Some(*page),
            _ => None,
        })
        .collect()
    };
    for _ in 0..2 {
        assert_eq!(pages_with("zebra"), [0; 0]);
        assert_eq!(pages_with("TWO"), [1]);
    }
    let mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 400., 300., 440.));
    let mark = Annotation {
        contents: "a zebra crossing".into(),
        ..mark
    };
    edit_doc(&handle, 0, Edit::Add(mark, None));
    assert_eq!(pages_with("zebra"), [0]);
    let removed = handle.pages(PageEdit::Remove(vec![0]));
    flatten(block_on(removed)).unwrap();
    assert_eq!(pages_with("zebra"), [0; 0]);
    assert_eq!(pages_with("two"), [0]);
}

#[test]
fn search_streaming_ocr_eviction_and_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "nav.pdf", &common::navigation_fixture());

    let events: Vec<_> = block_on(handle.search("page".into(), Ticket::new()).collect());
    let pages: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            SearchEvent::Matches { page, .. } => Some(*page),
            _ => None,
        })
        .collect();
    assert_eq!(pages, [1, 2]);
    assert_eq!(events.last(), Some(&SearchEvent::Finished));
    assert!(events.contains(&SearchEvent::Progress {
        searched: 3,
        total: 3,
    }));

    let two: Vec<_> = block_on(handle.search("two".into(), Ticket::new()).collect());
    assert!(
        two.iter()
            .any(|e| matches!(e, SearchEvent::Matches { page: 1, .. }))
    );
    assert!(!two.contains(&SearchEvent::NeedsReading { page: 1 }));
    assert!(two.contains(&SearchEvent::NeedsReading { page: 2 }));

    let first = handle.search("page".into(), Ticket::new());
    let second = handle.search("hello".into(), Ticket::new());
    let second_events: Vec<_> = block_on(second.collect());
    assert!(matches!(
        second_events.first(),
        Some(SearchEvent::Matches { page: 0, .. })
    ));
    let first_events: Vec<_> = block_on(first.collect());
    assert!(!first_events.contains(&SearchEvent::Finished));

    // A 64-page search reports the reader's page and the later ones first, then
    // steps back, and keeps the visible page cached without eviction.
    let kids: String = (3..67).map(|id| format!("{id} 0 R ")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count 64 /Kids [{kids}] >>").into_bytes(),
    ];
    objects.resize(
        66,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 67 0 R /Resources \
          << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>"
            .to_vec(),
    );
    objects.push(common::stream_object(
        "",
        b"BT /F 12 Tf 72 700 Td (page) Tj ET",
    ));
    let (long, _, _) = open_handle(&dir, "long.pdf", &assemble_pdf(&objects));
    let current = display_of(&long, 10);
    let events: Vec<_> = block_on(
        long.search_in_view(None, 10, "page".into(), Ticket::new())
            .collect(),
    );
    let mut events = events.iter();
    for (index, expected) in (10..64).chain((0..10).rev()).enumerate() {
        let Some(SearchEvent::Matches { page, hits }) = events.next() else {
            panic!("no match reported for page {expected}");
        };
        assert_eq!((*page, hits.len()), (expected, 1));
        let progress = SearchEvent::Progress {
            searched: index + 1,
            total: 64,
        };
        assert_eq!(events.next(), Some(&progress));
    }
    assert_eq!(events.as_slice(), [SearchEvent::Finished]);
    assert!(Arc::ptr_eq(&current, &display_of(&long, 10)));
}

/// An eraser sends an edit for each stroke it cuts. The ones waiting together
/// are read back once, and a save between them still writes exactly the edits
/// asked for before it.
#[test]
fn queued_edits_share_one_reading_and_keep_their_place_around_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "burst.pdf", &common::navigation_fixture());
    // Hold the document until everything below is waiting.
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let held = handle.rename(Box::new(move |_, _| {
        gate.recv().unwrap();
        RenameMove::Refused("held".into())
    }));
    let mark = |id: &str, contents: &str| Annotation {
        id: id.into(),
        ..note(contents, 20.0)
    };
    let first = handle.edit(0, Edit::Add(mark("one", "keep"), None));
    let second = handle.edit(0, Edit::Add(mark("two", "first"), None));
    let third = handle.edit(0, Edit::Update(mark("two", "second"), None));
    let fails = handle.edit(0, Edit::Remove("not there".into()));
    let target = path.clone();
    let save = handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }));
    let after = handle.edit(0, Edit::Remove("one".into()));
    let elsewhere = handle.edit(1, Edit::Add(mark("three", "keep"), None));
    release.send(()).unwrap();
    block_on(held).unwrap().unwrap();

    let marks = |edited: &Edited| {
        let page = edited.snapshot.as_ref()?.as_ref().unwrap();
        let marks = &page.markup.annotations;
        Some(
            marks
                .iter()
                .map(|a| (a.id.clone(), a.contents.clone()))
                .collect::<Vec<_>>(),
        )
    };
    let pair = |id: &str, contents: &str| (id.to_string(), contents.to_string());
    assert_eq!(marks(&flatten(block_on(first)).unwrap()), None);
    assert_eq!(marks(&flatten(block_on(second)).unwrap()), None);
    // The last edit that worked brings the page.
    assert_eq!(
        marks(&flatten(block_on(third)).unwrap()),
        Some(vec![pair("one", "keep"), pair("two", "second")])
    );
    assert!(flatten(block_on(fails)).is_err());
    flatten(block_on(save)).unwrap();
    assert_eq!(
        marks(&flatten(block_on(after)).unwrap()),
        Some(vec![pair("two", "second")])
    );
    assert_eq!(
        marks(&flatten(block_on(elsewhere)).unwrap()),
        Some(vec![pair("three", "keep")])
    );
    let saved = MupdfEngine.open(&path).unwrap();
    let on_page = |page| {
        let marks = saved.annotations(page).unwrap();
        marks
            .into_iter()
            .map(|a| (a.id, a.contents))
            .collect::<Vec<_>>()
    };
    assert_eq!(on_page(0), [pair("one", "keep"), pair("two", "second")]);
    assert!(on_page(1).is_empty());
}

#[test]
fn repeated_saves_undo_after_save_and_cross_page_radio_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "save.pdf", &common::navigation_fixture());
    let mut ids = Vec::new();
    for round in 0..3 {
        let a = Annotation::new(
            new_id(),
            Kind::Square,
            Rect::new(10. + round as f32 * 60., 10., 50. + round as f32 * 60., 50.),
        );
        ids.push(a.id.clone());
        edit_doc(&handle, 0, Edit::Add(a, None));
        save_handle(&handle, &path);
        assert_xref_chain_intact(&std::fs::read(&path).unwrap());
    }
    let found: Vec<String> = MupdfEngine
        .open(&path)
        .unwrap()
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert!(ids.iter().all(|id| found.contains(id)));
    assert_eq!(
        markup_of(&handle, 0)
            .annotations
            .iter()
            .filter(|a| a.kind == Kind::Square)
            .count(),
        3
    );

    let kept = note("keep", 20.0);
    edit_doc(&handle, 0, Edit::Add(kept.clone(), None));
    save_handle(&handle, &path);
    let removed = edit_doc(&handle, 0, Edit::Remove(kept.id.clone())).unwrap();
    save_handle(&handle, &path);
    let restored = flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
    assert!(
        restored
            .snapshot
            .unwrap()
            .unwrap()
            .markup
            .annotations
            .iter()
            .any(|a| a.id == kept.id && a.contents == "keep")
    );
    save_handle(&handle, &path);
    assert_xref_chain_intact(&std::fs::read(&path).unwrap());

    // Radio button change on page 0 invalidates cached display on page 1.
    let radio_pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [6 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [7 0 R] >>".to_vec(),
        b"<< /FT /Btn /Ff 49152 /T (grade) /V /B /Kids [6 0 R 7 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [20 20 40 40] /P 3 0 R /AS /Off /AP << /N << /A 8 0 R /Off 9 0 R >> >> >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [20 20 40 40] /P 4 0 R /AS /B /AP << /N << /B 8 0 R /Off 9 0 R >> >> >>".to_vec(),
        stream_object("/BBox [0 0 20 20]", b"0 g 0 0 20 20 re f"),
        stream_object("/BBox [0 0 20 20]", b""),
    ]);
    let (radio, _, _) = open_handle(&dir, "radio.pdf", &radio_pdf);
    let before = display_of(&radio, 1);
    assert!(Arc::ptr_eq(&before, &display_of(&radio, 1)));
    edit_doc(
        &radio,
        0,
        Edit::SetField {
            id: 6,
            value: "A".into(),
        },
    );
    assert!(!Arc::ptr_eq(&before, &display_of(&radio, 1)));
    let fields = markup_of(&radio, 1).fields;
    assert!(fields[0].value == "A" && !fields[0].is_on());
}

struct NothingReadsBack;

impl Engine for NothingReadsBack {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        MupdfEngine.open(path)
    }

    fn open_bytes(&self, _: &[u8]) -> Result<Box<dyn Document>> {
        Err(Error::Open("damaged".into()))
    }
}

struct StubSaveEngine(Option<Vec<u8>>);

impl Engine for StubSaveEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        let saved = match &self.0 {
            Some(bytes) => bytes.clone(),
            None => std::fs::read(path).map_err(|e| Error::Open(e.to_string()))?,
        };
        Ok(Box::new(StubSave(MupdfEngine.open(path)?, saved, false)))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

/// The document, its save bytes, and whether page edits fail midway.
struct StubSave(Box<dyn Document>, Vec<u8>, bool);

macro_rules! forward_to_mupdf {
    ($(fn $name:ident($receiver:ident: $receiver_type:ty $(, $arg:ident: $ty:ty)*) -> $result:ty;)*) => {
        $(fn $name($receiver: $receiver_type $(, $arg: $ty)*) -> $result {
            $receiver.0.$name($($arg),*)
        })*
    };
}

impl Document for StubSave {
    fn save(&mut self) -> Result<Vec<u8>> {
        if self.2 {
            return self.0.save();
        }
        Ok(self.1.clone())
    }

    fn page_sizes(&self) -> Result<Vec<Size>> {
        if self.2 && self.0.has_changes() {
            return Err(Error::Engine("cannot read the new layout".into()));
        }
        self.0.page_sizes()
    }

    fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize> {
        if self.2 {
            self.0.insert_blank_page(at, Size::new(90., 90.))?;
            return Err(Error::Engine("stopped halfway".into()));
        }
        self.0.insert_document(at, bytes)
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
        fn set_field(self: &mut Self, page: usize, id: i32, value: &str) -> Result<Vec<usize>>;
        fn has_changes(self: &Self) -> bool;
        fn was_repaired(self: &Self) -> bool;
        fn rotate_page(self: &mut Self, page: usize, quarter_turns: i32) -> Result<()>;
        fn remove_page(self: &mut Self, page: usize) -> Result<RemovedPage>;
        fn restore_page(self: &mut Self, at: usize, removed: &RemovedPage) -> Result<()>;
        fn move_page(self: &mut Self, from: usize, to: usize) -> Result<()>;
        fn insert_blank_page(self: &mut Self, at: usize, size: Size) -> Result<()>;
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

fn counting_writer(
    writes: &Arc<AtomicUsize>,
    target: std::path::PathBuf,
) -> prev_pdf::worker::Writer {
    let called = Arc::clone(writes);
    Box::new(move |bytes| {
        called.fetch_add(1, Ordering::SeqCst);
        std::fs::write(&target, bytes).map_err(|e| e.to_string())
    })
}

#[test]
fn unreadable_short_or_lossy_saves_never_replace_the_original_file() {
    let dir = tempfile::tempdir().unwrap();
    let nav = common::navigation_fixture();
    let form = common::form_fixture();

    // 1. Unreadable output blocks saves, subsequent saves, and exports.
    let path = write_file(&dir, "unreadable.pdf", &nav);
    let (handle, opened) = DocumentHandle::open(Arc::new(NothingReadsBack), path.clone());
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::Ready(_)
    ));
    let writes = Arc::new(AtomicUsize::new(0));
    edit_doc(
        &handle,
        0,
        Edit::Add(
            Annotation::new(new_id(), Kind::Square, Rect::new(10., 10., 50., 50.)),
            None,
        ),
    );
    assert!(matches!(
        flatten(block_on(
            handle.save(counting_writer(&writes, path.clone()))
        )),
        Err(Error::SavedUnreadable)
    ));
    assert!(matches!(
        flatten(block_on(
            handle.save(counting_writer(&writes, path.clone()))
        )),
        Err(Error::WritesStopped(WriteStop::Failed))
    ));
    for pages in [None, Some(vec![0])] {
        let exported = flatten(block_on(handle.export(
            ExportOptions {
                pages,
                ..Default::default()
            },
            counting_writer(&writes, path.clone()),
        )));
        assert!(exported.is_err());
    }
    assert_eq!(
        (writes.load(Ordering::SeqCst), std::fs::read(&path).unwrap()),
        (0, nav.clone())
    );

    // 2. A save that loses a note replaces nothing.
    let path = write_file(&dir, "lost_note.pdf", &nav);
    let (handle, opened) = DocumentHandle::open(Arc::new(StubSaveEngine(None)), path.clone());
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::Ready(_)
    ));
    edit_doc(&handle, 1, Edit::Add(note("Grade: A-", 10.0), None));
    let writes = Arc::new(AtomicUsize::new(0));
    assert_eq!(
        flatten(block_on(
            handle.save(counting_writer(&writes, path.clone()))
        )),
        Err(Error::SavedLostNotes)
    );
    assert_eq!(
        (writes.load(Ordering::SeqCst), std::fs::read(&path).unwrap()),
        (0, nav.clone())
    );
    assert!(
        markup_of(&handle, 1)
            .annotations
            .iter()
            .any(|n| n.contents == "Grade: A-")
    );

    // 3. A save without a new form value never reaches the writer.
    let path = write_file(&dir, "lost_form.pdf", &form);
    let (handle, opened) =
        DocumentHandle::open(Arc::new(StubSaveEngine(Some(form.clone()))), path.clone());
    flatten(block_on(opened)).unwrap();
    edit_doc(
        &handle,
        0,
        Edit::SetField {
            id: 6,
            value: "95/100".into(),
        },
    );
    let result = flatten(block_on(handle.save(Box::new(|_| panic!("lost grade")))));
    assert!(matches!(result, Err(Error::Engine(reason)) if reason.contains("form field")));
    assert_eq!(std::fs::read(&path).unwrap(), form);
    assert!(
        markup_of(&handle, 0)
            .fields
            .iter()
            .any(|f| f.value == "95/100")
    );

    // 4. A save short of pages is refused.
    let path = write_file(&dir, "short.pdf", &nav);
    let (handle, opened) =
        DocumentHandle::open(Arc::new(StubSaveEngine(Some(form.clone()))), path.clone());
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("not ready");
    };
    assert_eq!(info.page_sizes.len(), 3);
    let short = MupdfEngine.open_bytes(&form).unwrap();
    assert!(short.page_count().unwrap() == 1 && !short.needs_password() && !short.was_repaired());
    edit_doc(&handle, 0, Edit::Add(note("Note", 10.0), None));
    let writes = Arc::new(AtomicUsize::new(0));
    assert_eq!(
        flatten(block_on(
            handle.save(counting_writer(&writes, path.clone()))
        )),
        Err(Error::SavedUnreadable)
    );
    assert_eq!(
        (writes.load(Ordering::SeqCst), std::fs::read(&path).unwrap()),
        (0, nav)
    );
    assert_eq!(MupdfEngine.open(&path).unwrap().page_count().unwrap(), 3);
}

struct NamesItsThread(std::sync::Mutex<String>);

impl Engine for NamesItsThread {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        let thread = std::thread::current();
        *self.0.lock().unwrap() = thread.name().unwrap_or_default().to_owned();
        MupdfEngine.open(path)
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

/// macOS writes the names of a program's threads into its crash notes.
#[test]
fn a_crash_note_does_not_say_which_file_was_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(&dir, "Ada Lovelace essay.pdf", &common::form_fixture());
    let engine = Arc::new(NamesItsThread(Default::default()));
    let (_handle, opened) = DocumentHandle::open(engine.clone(), path);
    flatten(block_on(opened)).unwrap();
    let name = engine.0.lock().unwrap();
    assert!(!name.is_empty() && !name.contains("Ada"), "{name}");
}

/// Fails partway through insertion, or reading the pages after a move.
struct FailedPages;

impl Engine for FailedPages {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
        Ok(Box::new(StubSave(MupdfEngine.open(path)?, bytes, true)))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        MupdfEngine.open_bytes(bytes)
    }
}

/// The window keeps the pages it had when a page change fails. With other
/// pages in the document, the next grade would go to the wrong one.
#[test]
fn after_a_page_change_that_stopped_halfway_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let nav = common::navigation_fixture();
    for change in [
        PageEdit::Insert {
            at: 0,
            bytes: Arc::new(nav.clone()),
        },
        PageEdit::Reorder(vec![2, 0, 1]),
    ] {
        let path = write_file(&dir, "half.pdf", &nav);
        let (handle, opened) = DocumentHandle::open(Arc::new(FailedPages), path.clone());
        assert!(matches!(
            flatten(block_on(opened)).unwrap(),
            Opened::Ready(_)
        ));
        edit_doc(&handle, 0, Edit::Add(note("Accepted", 30.0), None));
        let failed = flatten(block_on(handle.pages(change)));
        let mark = flatten(block_on(
            handle.edit(1, Edit::Add(note("Grade: A-", 10.0), None)),
        ));
        assert!(matches!(mark, Err(Error::WritesStopped(WriteStop::Failed))));
        assert!(flatten(block_on(handle.extract(vec![1]))).is_err());
        let writes = Arc::new(AtomicUsize::new(0));
        let selected = ExportOptions {
            pages: Some(vec![1]),
            ..Default::default()
        };
        assert!(
            flatten(block_on(
                handle.export(selected, counting_writer(&writes, path.clone()))
            ))
            .is_err()
        );
        let save = flatten(block_on(
            handle.save(counting_writer(&writes, path.clone())),
        ));
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&path).unwrap(), nav);
        assert!(matches!(
            failed,
            Err(Error::WritesStopped(WriteStop::Failed))
        ));
        assert!(matches!(save, Err(Error::WritesStopped(WriteStop::Failed))));

        // Page 1 is now second. A whole recovery copy keeps its earlier mark,
        // not the refused one, even with a sharpened picture.
        handle.set_figures([(0, Vec::new())].into());
        let copy = dir.path().join("recover.pdf");
        flatten(block_on(handle.export(
            ExportOptions::default(),
            counting_writer(&writes, copy.clone()),
        )))
        .unwrap();
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        let recovered = MupdfEngine.open(&copy).unwrap();
        let marks = recovered.annotations(1).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].contents, "Accepted");
    }
}

/// A saved copy that has the note but not its words, or has it elsewhere, has
/// lost what the reader wrote. Rounding of a fraction of a point has not.
#[test]
fn a_save_that_changed_a_notes_words_or_place_replaces_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let nav = common::navigation_fixture();
    let graded = |words: &str, y: f32| {
        let mut grade = note(words, y);
        grade.id = "grade".into();
        Edit::Add(grade, None)
    };
    for (name, words, y, kept) in [
        ("same", "Grade: A-", 10.0, true),
        ("rounded", "Grade: A-", 10.3, true),
        ("words", "Grade: B", 10.0, false),
        ("place", "Grade: A-", 60.0, false),
    ] {
        let (other, _, saved) = open_handle(&dir, &format!("{name}-saved.pdf"), &nav);
        edit_doc(&other, 1, graded(words, y));
        save_handle(&other, &saved);
        let written = std::fs::read(&saved).unwrap();

        let path = write_file(&dir, &format!("{name}.pdf"), &nav);
        let engine = Arc::new(StubSaveEngine(Some(written.clone())));
        let (handle, opened) = DocumentHandle::open(engine, path.clone());
        flatten(block_on(opened)).unwrap();
        edit_doc(&handle, 1, graded("Grade: A-", 10.0));
        let writes = Arc::new(AtomicUsize::new(0));
        let result = flatten(block_on(
            handle.save(counting_writer(&writes, path.clone())),
        ));
        let on_disk = std::fs::read(&path).unwrap();
        if kept {
            result.unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(on_disk, written, "{name}");
        } else {
            assert_eq!(result, Err(Error::SavedLostNotes), "{name}");
            assert_eq!((writes.load(Ordering::SeqCst), on_disk), (0, nav.clone()));
        }
    }
}
