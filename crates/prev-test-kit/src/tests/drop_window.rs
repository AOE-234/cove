// Headless window/tab drop driver through the real app and
// document threads; pointer/button match macOS reports, results read from disk.
use super::save::{Driver, form_in_folder};
use super::*;
use iced::{Point, Rectangle, Size, Vector};
use prev::External;
use prev_app::app::window_drop::{SETTLE_CARD, TEST_BUTTON, TEST_POINTER};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::settings;
use std::time::Duration;

pub const LIMIT: Duration = Duration::from_secs(15);
pub const TARGET: Point = Point::new(100.0, 100.0);
pub const GRAB: Vector = Vector::new(300.0, 20.0);

pub fn student(dir: &Path, like: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy(like, &path).unwrap();
    path
}

fn wait_drop(
    driver: &mut Driver,
    msg: &str,
    mut pred: impl FnMut(&prev_app::app::window_drop::WindowDrop) -> bool,
) {
    assert!(
        driver.run_until(LIMIT, |d| d
            .prev
            .window_drop
            .as_ref()
            .is_some_and(&mut pred)),
        "{msg}"
    );
}

/// Opens `path` in a window of its own and waits until it shows.
pub fn own_window(driver: &mut Driver, path: &Path) -> (window::Id, DocId) {
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![
        path.to_path_buf(),
    ])));
    assert!(driver.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty()
            && d.prev.tab_showing(path).is_some_and(|doc| {
                d.prev.locate(doc).is_some_and(|(id, _)| {
                    d.pdf(id).and_then(PdfWindow::viewer).is_some()
                        || d.images(id).is_some_and(|i| i.shown_image().is_some())
                        || matches!(
                            d.prev.tab(doc).map(|t| &t.content),
                            Some(Content::Document(Document {
                                markdown: Some(_),
                                ..
                            }))
                        )
                })
            })
    }));
    let doc = driver.prev.tab_showing(path).unwrap();
    (driver.prev.locate(doc).unwrap().0, doc)
}

pub fn place(driver: &mut Driver, id: window::Id, corner: Point) {
    let window = driver.prev.windows.get_mut(&id).unwrap();
    window.position = Some(corner);
    window.native_open = true;
}

pub struct Setup {
    pub _dir: tempfile::TempDir,
    pub driver: Driver,
    pub target_path: PathBuf,
    pub target: window::Id,
    pub target_doc: DocId,
    pub source_path: PathBuf,
    pub source: window::Id,
    pub source_doc: DocId,
    pub home: Point,
    pub canvas: Rectangle,
}

impl Drop for Setup {
    fn drop(&mut self) {
        use prev_app::app::{
            paired,
            window_drop::{TEST_HIDDEN, TEST_TAB_BUTTON},
        };
        TEST_POINTER.set(None);
        TEST_BUTTON.set(false);
        TEST_HIDDEN.with(|hidden| hidden.borrow_mut().clear());
        TEST_TAB_BUTTON.set(None);
        paired::TEST_EDGE_TIME.set(None);
    }
}

pub fn setup(source_name: &str, source_bytes: Option<Vec<u8>>) -> Setup {
    setup_target("pdf", source_name, source_bytes)
}

pub fn setup_target(target_kind: &str, source_name: &str, source_bytes: Option<Vec<u8>>) -> Setup {
    let (dir, form) = form_in_folder();
    let root = form.parent().unwrap().to_path_buf();
    let target_path = root.join(format!("Student B.{target_kind}"));
    if let Some(data) = sample(target_kind).1 {
        std::fs::write(&target_path, data).unwrap();
    } else {
        std::fs::copy(&form, &target_path).unwrap();
    }
    let source_path = match source_bytes {
        Some(bytes) => {
            let path = root.join(source_name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
        None => student(&root, &form, source_name),
    };
    let mut driver = Driver::new();
    let target = if target_kind == "md" {
        driver.open_markdown(&target_path, LIMIT).0
    } else {
        driver.open(&target_path)
    };
    let target_doc = driver.prev.doc(target);
    place(&mut driver, target, TARGET);
    let size = driver.prev.windows[&target].size;
    let canvas = Rectangle::new(
        Point::new(0.0, 92.0),
        Size::new(size.width, size.height - 92.0),
    );
    if let Some(pdf) = driver.pdf(target) {
        pdf.lay_out_canvas(canvas);
    } else {
        let mut view = AppHarness::from_window(test_folder(), driver.prev, target, size);
        super::reading::draw_only(&mut view, &super::reading::cove_theme(false));
        assert!(view.window().document_area().is_some(), "{target_kind}");
        driver.prev = view.prev;
    }
    let (source, source_doc) = own_window(&mut driver, &source_path);
    assert_ne!(source, target);
    let home = Point::new(TARGET.x + size.width + 100.0, TARGET.y);
    place(&mut driver, source, home);
    driver.send(Message::WindowFocused(target));
    driver.send(Message::WindowFocused(source));
    Setup {
        _dir: dir,
        driver,
        target_path,
        target,
        target_doc,
        source_path,
        source,
        source_doc,
        home,
        canvas,
    }
}

pub fn wait_for_choice(driver: &mut Driver, target: window::Id) {
    wait_drop(driver, "the intended target never lit", |drop| {
        drop.armed == Some(target) && drop.chosen
    });
}

pub fn past_settle(driver: &mut Driver) {
    for _ in 0..3 {
        if let Some(drop) = driver.prev.window_drop.as_mut() {
            drop.shown_since -= SETTLE_CARD;
            if let Some((_, since)) = &mut drop.spot {
                *since -= SETTLE_CARD;
            }
            let serial = drop.serial;
            driver.send(Message::WindowDropTick(serial));
        }
    }
}

pub fn next_drag_frame(driver: &mut Driver) {
    let before = driver.drop_ticks;
    assert!(
        driver.run_until(LIMIT, |d| d.drop_ticks > before),
        "the drag must schedule a frame"
    );
}

impl Setup {
    pub fn on_target(&self, local: Point) -> Point {
        Point::new(TARGET.x + local.x, TARGET.y + local.y)
    }

    pub fn card(&self, add: bool) -> Point {
        let (add_card, open_card) = pdf_window::drop_card_bounds(self.canvas);
        self.on_target(if add { add_card } else { open_card }.center())
    }

    pub fn move_to(&mut self, pointer: Point) {
        TEST_POINTER.set(Some(pointer));
        TEST_BUTTON.set(true);
        self.driver
            .send(Message::Moved(self.source, Some(pointer - GRAB)));
    }

    pub fn move_on(&mut self, pointer: Point) {
        self.move_to(pointer);
        next_drag_frame(&mut self.driver);
    }

    pub fn settle(&mut self) {
        settle(&mut self.driver);
    }

    pub fn let_go(&mut self) {
        TEST_BUTTON.set(false);
        assert!(
            self.driver
                .run_until(LIMIT, |d| d.prev.window_drop.is_none())
        );
    }

    pub fn pages(&self, id: window::Id) -> usize {
        self.driver
            .pdf(id)
            .and_then(PdfWindow::viewer)
            .map_or(0, |v| v.page_count())
    }

    pub fn cards_up(&self) -> bool {
        self.driver
            .pdf(self.target)
            .is_some_and(PdfWindow::has_canvas_drop_overlay)
    }

    pub fn save_target(&mut self) {
        self.driver
            .send(Message::Perform(self.target, Action::Save));
        let doc = self.target_doc;
        assert!(
            self.driver
                .run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved)
        );
    }
}

pub fn settle(driver: &mut Driver) {
    wait_drop(driver, "the pointer is on something to choose", |d| {
        d.spot.is_some()
    });
    let delay = driver.prev.settings.edge_split_delay;
    if let Some((spot, since)) = driver.prev.window_drop.as_mut().unwrap().spot.as_mut() {
        *since -= spot.settle(delay).unwrap() + Duration::from_millis(20);
    }
    wait_drop(driver, "staying on it chooses it", |d| d.chosen);
}

pub fn fields_on_disk(path: &Path, page: usize) -> Vec<(String, String)> {
    MupdfEngine
        .open(path)
        .unwrap()
        .fields(page)
        .unwrap()
        .into_iter()
        .map(|f| (f.name, f.value))
        .collect()
}

pub fn page_count_on_disk(path: &Path) -> usize {
    MupdfEngine.open(path).unwrap().page_count().unwrap()
}

pub fn second_tab(s: &mut Setup) -> (PathBuf, DocId) {
    let second = student(
        s.source_path.parent().unwrap(),
        &s.source_path,
        "Student C.pdf",
    );
    s.driver.send(Message::WindowFocused(s.source));
    s.driver.send(Message::OpenInTabs(true));
    s.driver
        .send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(
        s.driver
            .run_until(LIMIT, |d| d.prev.open_batches.is_empty())
    );
    let c = s.driver.prev.tab_showing(&second).unwrap();
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.source);
    let source = s.source;
    assert!(s.driver.run_until(LIMIT, |d| {
        d.pdf(source).and_then(PdfWindow::viewer).is_some()
    }));
    place(&mut s.driver, s.source, s.home);
    s.driver.send(Message::WindowFocused(s.source));
    (second, c)
}

pub fn edge_point(area: Rectangle, orientation: settings::SplitOrientation, first: bool) -> Point {
    use settings::SplitOrientation::{Horizontal, Vertical};
    match (orientation, first) {
        (Vertical, true) => Point::new(area.x + 74., area.center_y()),
        (Vertical, false) => Point::new(area.x + area.width - 20., area.center_y()),
        (Horizontal, true) => Point::new(area.center_x(), area.y + 18.),
        (Horizontal, false) => Point::new(area.center_x(), area.y + area.height - 18.),
    }
}

pub const EVERY_EDGE: [(settings::SplitOrientation, bool); 4] = [
    (settings::SplitOrientation::Vertical, true),
    (settings::SplitOrientation::Vertical, false),
    (settings::SplitOrientation::Horizontal, true),
    (settings::SplitOrientation::Horizontal, false),
];

pub fn sample(format: &str) -> (String, Option<Vec<u8>>) {
    match format {
        "pdf" => ("Student A.pdf".into(), None),
        "md" => ("Notes.md".into(), Some(b"# Notes\n\nGraded in Cove.\n".to_vec())),
        "png" => (
            "Lab photo.png".into(),
            Some(ImageFixture::png(150, 100, [200, 30, 30, 255])),
        ),
        "svg" => (
            "Diagram.svg".into(),
            Some(
                br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="#c84"/></svg>"##
                    .to_vec(),
            ),
        ),
        _ => unreachable!(),
    }
}

pub fn tabs_showing(driver: &Driver, path: &Path) -> usize {
    driver
        .prev
        .windows
        .values()
        .flat_map(|w| w.tabs.iter())
        .filter(|t| matches!(&t.content, Content::Document(d) if d.shown_path() == path))
        .count()
}
