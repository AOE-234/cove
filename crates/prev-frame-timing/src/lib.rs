//! Passive Mac document frame measurements. All producer state belongs to the UI
//! thread. The sole handoff is a bounded try_send. Only the consumer touches disk.
#[cfg(unix)]
mod writer;

use iced_core::{image, window::Id};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const ACTIVE_US: u64 = 250_000;
// Pacing eligibility is independent of whether the writer is enabled.
thread_local! {
    static PACE_DOCUMENTS: RefCell<std::collections::BTreeSet<Id>> = const { RefCell::new(std::collections::BTreeSet::new()) };
}
type RenderWindow = fn(&dyn std::any::Any) -> Option<Id>;
static RENDER_WINDOW: OnceLock<RenderWindow> = OnceLock::new();
pub fn set_render_result_filter(filter: RenderWindow) {
    let _ = RENDER_WINDOW.set(filter);
}
/// Only a homogeneous batch of read-only results for a single viewer is scoped.
pub fn render_result_window<T: 'static>(messages: &[T]) -> Option<Id> {
    if !*PACING {
        return None;
    }
    let (first, rest) = messages.split_first()?;
    let filter = RENDER_WINDOW.get()?;
    let id = filter(first)?;
    rest.iter().all(|m| filter(m) == Some(id)).then_some(id)
}
static EXTERNAL_COMMAND: OnceLock<fn(&dyn std::any::Any) -> bool> = OnceLock::new();
/// Commands arriving through a service channel have no preceding AppKit input.
pub fn set_external_command_filter(filter: fn(&dyn std::any::Any) -> bool) {
    let _ = EXTERNAL_COMMAND.set(filter);
}
pub fn is_external_command(message: &dyn std::any::Any) -> bool {
    *PACING && EXTERNAL_COMMAND.get().is_some_and(|filter| filter(message))
}
static PACING: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("PREV_DISABLE_FRAME_PACING").is_none());
pub fn pacing_document(id: Id, document: bool) {
    PACE_DOCUMENTS.with_borrow_mut(|ids| {
        if document {
            ids.insert(id)
        } else {
            ids.remove(&id)
        }
    });
}
pub fn can_pace(id: Id) -> bool {
    *PACING && PACE_DOCUMENTS.with_borrow(|ids| ids.contains(&id))
}

#[derive(Default, Clone, Copy)]
struct Delivery {
    tick: u64,
    callback: u64,
    target: u64,
    count: usize,
    pixels: [f64; 2],
    lines: [f64; 2],
    pinch: f64,
    pinches: usize,
}

static CLOCK: OnceLock<Instant> = OnceLock::new();
thread_local! { static UI: RefCell<Option<Ui>> = const { RefCell::new(None) }; }

#[derive(Default, Clone, Copy)]
struct Stages {
    update_start: u64,
    update_end: u64,
    update_us: u64,
    messages: usize,
    batches: usize,
    last_batch: usize,
    layout_end: u64,
    layout_us: u64,
}

#[derive(Clone, Copy)]
struct Row {
    window: Id,
    delivery: Delivery,
    seq: u64,
    input: u64,
    previous: u64,
    begin: u64,
    stages: Stages,
    draw_start: u64,
    draw_end: u64,
    submitted: u64,
    tiles: usize,
    bytes: usize,
    sidebar: bool,
    bucket: u8,
    windows: usize,
}

#[derive(Default)]
struct Doc {
    delivery: Delivery,
    pending_input: bool,
    input: u64,
    previous: u64,
    seq: u64,
    sidebar: bool,
    bucket: u8,
    stages: Stages,
}

struct Ui {
    focused: Option<Id>,
    history: VecDeque<Row>,
    docs: BTreeMap<Id, Doc>,
    windows: usize,
    frame: Option<Row>,
    tiles: HashSet<image::Id>,
    sender: crossbeam_channel::Sender<Row>,
}

fn now() -> u64 {
    CLOCK
        .get()
        .map_or(0, |start| start.elapsed().as_micros() as u64 + 1)
}
fn active(doc: &Doc, at: u64) -> bool {
    doc.pending_input || (doc.input != 0 && at.saturating_sub(doc.input) <= ACTIVE_US)
}
fn with(f: impl FnOnce(&mut Ui)) {
    UI.with_borrow_mut(|ui| {
        if let Some(ui) = ui {
            f(ui);
        }
    });
}

/// Called by the primary app only. Tests and headless tools do not opt in.
#[cfg(not(unix))]
pub fn start(_directory: PathBuf, _build: &'static str) {}

#[cfg(unix)]
pub fn start(directory: PathBuf, build: &'static str) {
    if std::env::var_os("PREV_DISABLE_FRAME_RECORDER").is_some() {
        return;
    }
    let session = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64;
    if CLOCK.set(Instant::now()).is_err() {
        return;
    }
    let (sender, receiver) = crossbeam_channel::bounded(1024);
    let started = std::thread::Builder::new()
        .name("prev-frame-writer".into())
        .spawn(move || writer::run(directory, build, session, receiver));
    if started.is_ok() {
        UI.with_borrow_mut(|ui| {
            *ui = Some(Ui {
                docs: BTreeMap::new(),
                focused: None,
                history: VecDeque::with_capacity(128),
                windows: 0,
                frame: None,
                tiles: HashSet::new(),
                sender,
            })
        });
    }
}

/// Bucket 0 is unknown or inapplicable. Only coarse sizes ever leave the UI.
pub fn document(id: Id, pages: Option<usize>, sidebar: bool, windows: usize) {
    with(|u| {
        u.windows = windows;
        let d = u.docs.entry(id).or_default();
        d.bucket = match pages {
            None | Some(0) => 0,
            Some(1..=10) => 1,
            Some(11..=100) => 2,
            Some(101..=1000) => 3,
            Some(_) => 4,
        };
        d.sidebar = sidebar;
    });
}
pub fn remove(id: Id) {
    pacing_document(id, false);
    with(|u| {
        u.docs.remove(&id);
    });
}
pub fn focus(id: Id) {
    with(|u| u.focused = Some(id));
}
pub fn blur(id: Id) {
    with(|u| {
        if u.focused == Some(id) {
            u.focused = None;
        }
        if let Some(d) = u.docs.get_mut(&id) {
            d.delivery = Delivery::default();
            d.input = 0;
            d.pending_input = false;
            d.previous = 0;
            d.stages = Stages::default();
        }
    });
}
pub fn input(id: Id) {
    with(|u| {
        u.focused = Some(id);
        if let Some(d) = u.docs.get_mut(&id) {
            let at = now();
            if !active(d, at) {
                d.previous = 0;
                d.stages = Stages::default();
            }
            d.input = at;
            d.pending_input = true;
        }
    });
}
/// One receipt per native event, including when Iced consumes its synthetic twin.
pub fn native_input(
    id: Id,
    received: Instant,
    pixels: [f64; 2],
    lines: [f64; 2],
    pinch: Option<f64>,
) {
    input(id);
    with(|u| {
        if let Some(d) = u.docs.get_mut(&id) {
            d.input = timestamp(received);
            d.delivery.count += 1;
            for i in 0..2 {
                d.delivery.pixels[i] += pixels[i];
                d.delivery.lines[i] += lines[i];
            }
            if let Some(value) = pinch {
                d.delivery.pinches += 1;
                d.delivery.pinch += value;
            }
        }
    });
}
fn timestamp(at: Instant) -> u64 {
    CLOCK.get().map_or(0, |origin| {
        at.saturating_duration_since(*origin).as_micros() as u64 + 1
    })
}
pub fn display_tick(id: Id, tick: Instant, callback: Instant, target: Instant) {
    with(|u| {
        if let Some(d) = u.docs.get_mut(&id) {
            d.delivery.tick = timestamp(tick);
            d.delivery.callback = timestamp(callback);
            d.delivery.target = timestamp(target);
        }
    });
}
pub fn clock() -> u64 {
    now()
}
pub fn updated(start: u64, count: usize) {
    if start == 0 || count == 0 {
        return;
    }
    let end = now();
    with(|u| {
        if let Some(d) = u.focused.and_then(|id| u.docs.get_mut(&id)) {
            if d.stages.update_start == 0 {
                d.stages.update_start = start;
            }
            d.stages.update_end = end;
            d.stages.update_us += end - start;
            d.stages.messages += count;
            d.stages.batches += 1;
            d.stages.last_batch = count;
        }
    });
}
pub fn laid_out(id: Id, start: u64) {
    with(|u| {
        if let Some(d) = u.docs.get_mut(&id)
            && u.focused == Some(id)
        {
            let end = now();
            d.stages.layout_end = end;
            d.stages.layout_us += end - start;
        }
    });
}
pub fn begin(id: Id) {
    with(|u| {
        u.frame = None;
        u.tiles.clear();
        let Some(d) = u.docs.get(&id) else { return };
        let begin = now();
        if u.focused == Some(id) {
            u.frame = Some(Row {
                window: id,
                delivery: d.delivery,
                seq: 0,
                input: d.input,
                previous: if active(d, begin) { d.previous } else { 0 },
                begin,
                stages: Stages::default(),
                draw_start: 0,
                draw_end: 0,
                submitted: 0,
                tiles: 0,
                bytes: 0,
                sidebar: d.sidebar,
                bucket: d.bucket,
                windows: u.windows,
            });
        }
    });
}
pub fn drawing() {
    with(|u| {
        if let Some(r) = &mut u.frame {
            r.draw_start = now();
        }
    });
}
pub fn drawn() {
    with(|u| {
        if let Some(r) = &mut u.frame {
            r.draw_end = now();
        }
    });
}
pub fn tile(id: image::Id) {
    with(|u| {
        if u.frame.is_some() {
            u.tiles.insert(id);
        }
    });
}
pub fn uploaded(id: image::Id, bytes: usize) {
    with(|u| {
        if let Some(r) = &mut u.frame
            && u.tiles.contains(&id)
        {
            r.tiles += 1;
            r.bytes += bytes;
        }
    });
}
pub fn submitted() {
    with(|u| {
        let Some(mut r) = u.frame.take() else { return };
        let Some(d) = u.docs.get_mut(&r.window) else {
            return;
        };
        r.submitted = now();
        r.stages = std::mem::take(&mut d.stages);
        d.delivery = Delivery::default();
        if !active(d, r.begin) && r.delivery.tick == 0 {
            // Already-drawn idle frames give context for the next interaction.
            // Aging these out in RAM costs no disk writes and causes no redraws.
            if u.history.len() == 128 {
                u.history.pop_front();
            }
            u.history.push_back(r);
            return;
        }
        for row in u.history.drain(..) {
            let _ = u.sender.try_send(row);
        }
        d.pending_input = false;
        d.seq += 1;
        r.seq = d.seq;
        d.previous = r.submitted;
        let _ = u.sender.try_send(r); // Sequence gaps expose saturation without waiting.
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_arms_only_its_document_and_idle_redraws_emit_no_rows() {
        CLOCK.get_or_init(Instant::now);
        let (sender, rx) = crossbeam_channel::bounded(3);
        UI.with_borrow_mut(|u| {
            *u = Some(Ui {
                docs: BTreeMap::new(),
                focused: None,
                history: VecDeque::with_capacity(128),
                windows: 0,
                frame: None,
                tiles: HashSet::new(),
                sender,
            })
        });
        let id = Id::unique();
        let other = Id::unique();
        document(id, Some(79), true, 2);
        document(other, None, false, 2);
        begin(id);
        drawn();
        submitted();
        assert!(rx.try_recv().is_err());
        input(id);
        begin(other);
        drawn();
        submitted();
        assert!(rx.try_recv().is_err());
        let time = clock();
        updated(time, 3);
        laid_out(id, time);
        begin(id);
        drawing();
        drawn();
        submitted();
        let row = rx.try_recv().unwrap();
        assert_eq!(row.bucket, 2);
        assert!(row.sidebar);
        assert_eq!(row.stages.messages, 3);
        assert_eq!(row.stages.last_batch, 3);
        assert!(row.input <= row.begin && row.begin <= row.submitted);
        blur(id);
        begin(id);
        submitted();
        assert!(rx.try_recv().is_err());
        remove(id);
        input(id);
        begin(id);
        submitted();
        assert!(rx.try_recv().is_err());
        UI.with_borrow_mut(|u| *u = None);
    }
}
