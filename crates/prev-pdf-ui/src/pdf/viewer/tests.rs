mod jumps;

use super::*;
use iced::futures::{StreamExt, executor::block_on};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};

const EDIT_VIEW: Area = Area {
    x: 0.,
    y: 0.,
    width: 800.,
    height: 600.,
};
const ONE_PIXEL: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: 1,
    height: 1,
};

pub(super) fn navigation_pdf() -> (tempfile::TempDir, PdfViewer) {
    picture_pdf("navigation.pdf", 3)
}

fn picture_pdf(name: &str, pages: usize) -> (tempfile::TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    let pixel = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut pdf = prev_pdf::PictureDocument::new();
    for _ in 0..pages {
        pdf.add(
            &pixel,
            Size::new(600.0, 800.0),
            Rect::new(0.0, 0.0, 1.0, 1.0),
        )
        .unwrap();
    }
    std::fs::write(&path, pdf.finish().unwrap()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected unlocked PDF")
    };
    (dir, PdfViewer::new(handle, info, RenderPool::new(1)))
}

fn parsed(viewer: &mut PdfViewer) {
    for page in 0..viewer.page_count() {
        viewer.displays.insert(
            page,
            flatten(block_on(viewer.handle.display(page))).unwrap(),
        );
    }
}

fn parsed_pdf() -> (tempfile::TempDir, PdfViewer) {
    let (dir, mut viewer) = navigation_pdf();
    parsed(&mut viewer);
    (dir, viewer)
}

fn span(viewer: &PdfViewer, key: &TileKey) -> (f32, f32) {
    let top = viewer.layout.page_area(key.page).unwrap().y + key.y as f32 / viewer.device_scale;
    (top, top + 512.0 / viewer.device_scale)
}

fn grade_box(bottom: f32) -> prev_pdf::annotation::Annotation {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    Annotation::new(new_id(), Kind::FreeText, Rect::new(40., 40., 450., bottom))
}

fn drain(viewer: &mut PdfViewer, task: Task<PdfMessage>, copied: &mut Option<String>) {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return;
    };
    while let Some(action) = block_on(stream.next()) {
        match action {
            iced_runtime::Action::Output(msg) => {
                let next = viewer.update(msg);
                drain(viewer, next, copied);
            }
            iced_runtime::Action::Clipboard(iced_runtime::clipboard::Action::Write {
                contents,
                ..
            }) => *copied = Some(contents),
            _ => {}
        }
    }
}

fn drain_text(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return;
    };
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(msg @ PdfMessage::Fresh(_, _)) = action
            && matches!(&msg, PdfMessage::Fresh(_, inner) if matches!(inner.as_ref(), PdfMessage::TextReady(..)))
        {
            let _ = viewer.update(msg);
        }
    }
}

type DrawLog = Arc<std::sync::Mutex<Vec<(usize, i32, i32, u32)>>>;
type RenderReply = iced::futures::channel::oneshot::Receiver<prev_pdf::engine::Result<Bitmap>>;

struct Logged {
    page: usize,
    log: DrawLog,
    gate: Option<(
        std::sync::mpsc::Sender<()>,
        std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    )>,
}

impl PageDisplay for Logged {
    fn size(&self) -> Size {
        Size::new(600.0, 800.0)
    }
    fn render(&self, _: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        if let Some((started, release)) = &self.gate {
            started.send(()).unwrap();
            release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
        self.log
            .lock()
            .unwrap()
            .push((self.page, area.x, area.y, area.width));
        Ok(Bitmap {
            width: area.width,
            height: area.height,
            pixels: vec![255; (area.width * area.height * 4) as usize],
        })
    }
    fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
        Ok(TextLayout::default())
    }
}

fn logged_page(log: &DrawLog, page: usize) -> Arc<dyn PageDisplay> {
    Arc::new(Logged {
        page,
        log: Arc::clone(log),
        gate: None,
    })
}

fn block_worker(pool: &RenderPool) -> (DrawLog, std::sync::mpsc::Sender<()>, RenderReply) {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let ((started, held), (release, gate)) =
        (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    let blocker = Logged {
        page: 100,
        log: Arc::clone(&log),
        gate: Some((started, std::sync::Mutex::new(gate))),
    };
    let blocked = pool.render(Arc::new(blocker), 1.0, ONE_PIXEL, 0, Ticket::new());
    held.recv_timeout(Duration::from_secs(10)).unwrap();
    (log, release, blocked)
}

#[test]
fn page_caches_stand_ins_pinch_rest_and_memory_budget() {
    use crate::memory_budget::{Cache, Inventory};

    // 1. Derived page caches stay bounded and keep sidebar pictures; stale viewer replies rejected.
    let (_d1, mut v) = navigation_pdf();
    let display = flatten(block_on(v.handle.display(0))).unwrap();
    v.thumbnail_pages.insert(12);
    for page in 0..500 {
        v.displays.insert(page, display.clone());
        v.previews.insert(page, Handle::from_rgba(1, 1, vec![0; 4]));
        v.touch_display(page);
        v.trim_page_caches();
    }
    assert!(
        v.displays.len() == 48
            && v.previews.len() == 384
            && v.previews.contains_key(&12)
            && v.displays.contains_key(&499)
            && !v.displays_requested.contains(&100)
    );

    let (_d2, old) = navigation_pdf();
    let (_d3, mut cur) = navigation_pdf();
    let old_disp = flatten(block_on(old.handle.display(0))).unwrap();
    let reply = PdfMessage::Fresh(
        Revision {
            alive: old.alive.clone(),
            pages: old.epoch,
            pictures: None,
            read: None,
        },
        Box::new(PdfMessage::DisplayReady(0, Some(SharedDisplay(old_disp)))),
    );
    assert_eq!(old.epoch, cur.epoch);
    cur.displays.clear();
    let _ = cur.update(reply);
    assert!(!cur.displays.contains_key(&0));

    // 2. Stand-in zoom selection & offscreen culling.
    let (_d4, mut v) = navigation_pdf();
    let now = scale_key(v.render_scale());
    let put = |v: &mut PdfViewer, scale: u32, x: i32, y: i32| {
        let key = TileKey {
            page: 0,
            generation: v.generation(0),
            scale,
            x,
            y,
        };
        v.tiles.insert(
            key,
            (
                Handle::from_rgba(512, 512, vec![0; 512 * 512 * 4]),
                512 * 512 * 4,
                0,
            ),
        );
    };
    let rested = now * 2;
    for x in 0..3 {
        for y in 0..4 {
            put(&mut v, rested, x * 512, y * 512);
        }
    }
    let passed: Vec<u32> = (1..=40).map(|s| now + s * 7).collect();
    for &s in &passed {
        put(&mut v, s, 0, 0);
        put(&mut v, s, 512, 0);
    }
    put(&mut v, now, 0, 0);
    v.tiles.insert(
        TileKey {
            page: 1,
            generation: v.generation(1),
            scale: rested,
            x: 0,
            y: 0,
        },
        (Handle::from_rgba(1, 1, vec![0; 4]), 4, 0),
    );
    let shown = v.stand_in_tiles(0);
    let zooms: HashSet<u32> = shown.iter().map(|(_, s, _)| scale_key(*s)).collect();
    assert!(
        zooms.len() == STAND_IN_ZOOMS
            && !zooms.contains(&now)
            && zooms.contains(&passed[0])
            && zooms.contains(&passed[1])
    );
    assert!(
        shown
            .iter()
            .filter(|(_, s, _)| scale_key(*s) == rested)
            .count()
            == 12
            && shown.len() == 16
            && scale_key(shown.last().unwrap().1) == passed[0]
    );
    let (_d5, mut few) = navigation_pdf();
    for s in [rested, passed[0], passed[1]] {
        put(&mut few, s, 0, 0);
    }
    assert_eq!(few.stand_in_tiles(0).len(), 3);

    let (_d6, mut cull) = navigation_pdf();
    let sc = scale_key(cull.render_scale()) * 2;
    for x in [0, 512, 1024] {
        cull.tiles.insert(
            TileKey {
                page: 0,
                generation: 0,
                scale: sc,
                x,
                y: 0,
            },
            (Handle::from_rgba(512, 512, vec![0; 512 * 512 * 4]), 0, 0),
        );
    }
    let paper = iced::Rectangle {
        x: -256.,
        y: 0.,
        width: 768.,
        height: 256.,
    };
    let clip = iced::Rectangle {
        x: 0.,
        y: 0.,
        width: 256.,
        height: 256.,
    };
    let all = cull.stand_in_tiles(0);
    let vis: Vec<_> = cull
        .visible_stand_ins(0, paper, sc as f32 / 2000., Some(clip))
        .collect();
    assert!(
        all.len() == 3
            && vis.len() == 1
            && vis[0].1.id() == all[1].2.id()
            && cull
                .visible_stand_ins(0, paper, sc as f32 / 2000., None)
                .count()
                == 3
    );

    // 3. Pinch starts sharpening immediately, settles by 45 ms; old-zoom tile kept only as stand-in.
    let (_d7, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::DisplayReady(
        0,
        Some(SharedDisplay(
            flatten(block_on(v.handle.display(0))).unwrap(),
        )),
    ));
    let rested = scale_key(v.render_scale());
    let put4 = |v: &mut PdfViewer, scale: u32| {
        v.tile_bytes += 4;
        v.tiles.insert(
            TileKey {
                page: 0,
                generation: 0,
                scale,
                x: 0,
                y: 0,
            },
            (Handle::from_rgba(1, 1, vec![0; 4]), 4, 0),
        );
    };
    put4(&mut v, rested);
    for _ in 0..5 {
        let _ = v.update(PdfMessage::Zoom(Zoom::By {
            factor: 1.05,
            anchor: (10.0, 10.0),
        }));
        let key = scale_key(v.render_scale());
        put4(&mut v, key);
        assert!(v.tiles_in_flight.keys().any(|tile| tile.scale == key));
    }
    assert_eq!(v.tiles.len(), 6);
    let _ = v.update(PdfMessage::ZoomStill);
    assert!(!v.tiles_in_flight.is_empty());
    std::thread::sleep(ZOOM_STILL);
    let _ = v.update(PdfMessage::ZoomStill);
    let cur_scale = scale_key(v.render_scale());
    assert!(
        v.tiles.keys().map(|k| k.scale).collect::<HashSet<_>>()
            == HashSet::from([rested, cur_scale])
            && v.tile_bytes == 8
    );
    assert!(
        !v.tiles_in_flight.is_empty() && v.tiles_in_flight.keys().all(|k| k.scale == cur_scale)
    );

    let (_d8, mut pause) = parsed_pdf();
    let _ = pause.update(PdfMessage::Zoom(Zoom::By {
        factor: 1.02,
        anchor: (100., 100.),
    }));
    let (_, r) = pause.zooming.unwrap();
    pause.tiles_in_flight.clear();
    pause.zooming = Some((Instant::now() - Duration::from_millis(45), r));
    let _ = pause.update(PdfMessage::ZoomStill);
    assert!(pause.zooming.is_none() && !pause.tiles_in_flight.is_empty());

    let (_d9, mut late) = navigation_pdf();
    let cur_s = scale_key(late.render_scale());
    let mk = |page, scale| TileKey {
        page,
        generation: 0,
        scale,
        x: 0,
        y: 0,
    };
    late.tiles
        .insert(mk(0, cur_s), (Handle::from_rgba(1, 1, vec![0; 4]), 4, 1));
    late.tile_bytes = 4;
    let _ = late.update(PdfMessage::TileReady(
        mk(0, cur_s / 2),
        Ticket::new(),
        Some((Handle::from_rgba(1, 1, vec![0; 4]), 4)),
    ));
    assert!(!late.tiles.contains_key(&mk(0, cur_s / 2)) && late.tile_bytes == 4);
    let _ = late.update(PdfMessage::TileReady(
        mk(1, cur_s / 2),
        Ticket::new(),
        Some((Handle::from_rgba(1, 1, vec![0; 4]), 4)),
    ));
    assert!(late.tiles.contains_key(&mk(1, cur_s / 2)));

    // 4. Memory pressure releases offscreen tiles & keeps visible/stand-in tiles; idle viewer obeys share.
    let (_d10, mut zoom) = parsed_pdf();
    let _ = zoom.update(PdfMessage::Zoom(Zoom::To(16.)));
    let area = zoom.layout.page_area(0).unwrap();
    zoom.view = Area {
        x: area.x,
        y: area.y,
        width: 120.,
        height: 120.,
    };
    let vis0 = zoom.tile_key(
        0,
        &layout::visible_tiles(&area, &zoom.view, zoom.device_scale)[0],
    );
    let far = TileKey {
        x: 10 * layout::TILE as i32,
        ..vis0
    };
    assert!(area.width * zoom.device_scale > far.x as f32);
    for k in [vis0, far] {
        zoom.tiles
            .insert(k, (Handle::from_rgba(1, 1, vec![0; 4]), 4, 0));
        zoom.tile_bytes += 4;
    }
    let mut inv = Inventory::default();
    zoom.inventory(&mut inv, true);
    Cache::release(&mut zoom, &inv.victims(usize::MAX));
    assert!(zoom.tile(&vis0).is_some() && zoom.tile(&far).is_none() && zoom.tile_bytes == 4);

    let (_d11, mut idle) = parsed_pdf();
    let _ = idle.update(PdfMessage::ViewChanged(idle.view));
    let before = super::super::tile_budget::changes();
    let (_other_d, other) = navigation_pdf();
    assert_ne!(super::super::tile_budget::changes(), before);
    drop(other);
    let sc = scale_key(idle.render_scale());
    let over = super::super::tile_budget::per_window() * 8;
    for (tile, bytes) in [
        (
            TileKey {
                page: 0,
                generation: 0,
                scale: sc,
                x: 0,
                y: 0,
            },
            4,
        ),
        (
            TileKey {
                page: 2,
                generation: 0,
                scale: sc,
                x: 0,
                y: 0,
            },
            over,
        ),
        (
            TileKey {
                page: 2,
                generation: 0,
                scale: sc,
                x: 0,
                y: 512,
            },
            4,
        ),
    ] {
        idle.tiles
            .insert(tile, (Handle::from_rgba(1, 1, vec![0; 4]), bytes, 1));
        idle.tile_bytes += bytes;
    }
    idle.fit_tile_memory();
    assert!(
        idle.tile_bytes < over
            && idle.tiles.contains_key(&TileKey {
                page: 0,
                generation: 0,
                scale: sc,
                x: 0,
                y: 0
            })
            && !idle.tiles.contains_key(&TileKey {
                page: 2,
                generation: 0,
                scale: sc,
                x: 0,
                y: 0
            })
    );

    let (_d12, mut stand) = navigation_pdf();
    let old_s = scale_key(stand.render_scale()) / 2;
    for page in [0, 2] {
        stand.tiles.insert(
            mk(page, old_s),
            (Handle::from_rgba(1, 1, vec![0; 4]), over, 1),
        );
        stand.tile_bytes += over;
    }
    assert!(
        stand.layout.visible_pages(&stand.view).contains(&0)
            && !stand.layout.visible_pages(&stand.view).contains(&2)
            && stand.stand_in_tiles(0).len() == 1
    );
    stand.fit_tile_memory();
    assert!(stand.stand_in_tiles(0).len() == 1 && !stand.tiles.contains_key(&mk(2, old_s)));
}

#[test]
fn tile_cost_lookahead_priorities_and_cancellation() {
    // 1. TileCost separates cheap vs slow tiles, resists single spikes, and ignores macOS scheduling pauses.
    enum Fake {
        Work(Duration),
        Paused,
    }
    impl PageDisplay for Fake {
        fn size(&self) -> Size {
            Size::new(100., 100.)
        }
        fn render(&self, _: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            match *self {
                Fake::Paused => std::thread::sleep(Duration::from_millis(9)),
                Fake::Work(w) => {
                    let (start, limit) = (
                        thread_cpu_time().unwrap(),
                        Instant::now() + Duration::from_secs(2),
                    );
                    while thread_cpu_time().unwrap() - start < w {
                        assert!(Instant::now() < limit);
                        std::hint::spin_loop();
                    }
                }
            }
            Ok(Bitmap {
                width: area.width,
                height: area.height,
                pixels: Vec::new(),
            })
        }
        fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
            unimplemented!()
        }
    }
    let timed = |cost: &Arc<TileCost>, took| Timed {
        display: Arc::new(Fake::Work(took)),
        cost: Arc::clone(cost),
    };
    let cheap = Arc::new(TileCost::default());
    assert_eq!(cheap.slow(), None);
    cheap.record(Duration::from_millis(3));
    assert_eq!(cheap.slow(), None);
    timed(&cheap, Duration::ZERO).render(1., ONE_PIXEL).unwrap();
    assert_eq!(cheap.slow(), Some(false));
    let scan = Arc::new(TileCost::default());
    scan.record(Duration::ZERO);
    scan.record(Duration::from_millis(12));
    assert_eq!(scan.slow(), Some(true));
    let big = Arc::new(TileCost::default());
    big.record(Duration::from_millis(30));
    assert_eq!(big.slow(), Some(true));
    let scanned = Arc::new(TileCost::default());
    timed(&scanned, Duration::from_millis(9))
        .render(1., ONE_PIXEL)
        .unwrap();
    assert_eq!(scanned.slow(), Some(true));
    for opening in [0, 1] {
        let text = Arc::new(TileCost::default());
        if opening == 1 {
            text.record(Duration::from_micros(640));
        }
        Timed {
            display: Arc::new(Fake::Paused),
            cost: Arc::clone(&text),
        }
        .render(1., ONE_PIXEL)
        .unwrap();
        if opening == 0 {
            assert_eq!(text.slow(), None);
            text.record(Duration::from_micros(640));
        }
        assert_eq!(text.slow(), Some(false));
    }
    let spike = TileCost::default();
    let us = Duration::from_micros;
    for _ in 0..95 {
        spike.record(us(682));
    }
    spike.record(us(6342));
    assert_eq!(spike.slow(), Some(false));
    spike.record(us(610));
    spike.record(us(45_878));
    assert_eq!(spike.slow(), Some(false));
    spike.record(us(9200));
    assert_eq!(spike.slow(), Some(true));
    spike.record(us(610));
    assert_eq!(spike.slow(), Some(true));

    // 2. Look-ahead ordering, scroll direction reversal, rest shrink, budget room, and eviction priority.
    let (_d1, mut v) = parsed_pdf();
    let view = v.view;
    let visible: HashSet<TileKey> = v
        .plan_ahead(&HashSet::new())
        .0
        .into_iter()
        .filter(|k| span(&v, k).0 < view.y + view.height)
        .collect();
    let (_, chosen, unparsed) = v.plan_ahead(&visible);
    assert!(unparsed.is_empty() && !chosen.is_empty());
    let mut last = 0.0;
    for (_, _, k) in &chosen {
        let (top, _) = span(&v, k);
        assert!(top >= view.y + view.height && top >= last);
        last = top;
    }
    assert!(
        v.ahead_area().y + v.ahead_area().height
            <= view.y + view.height * (1.0 + AHEAD_LEAST) + 0.5
    );
    v.displays.remove(&1);
    assert_eq!(v.plan_ahead(&visible).2, vec![1]);

    let (_d2, mut v) = parsed_pdf();
    let at = |v: &mut PdfViewer, y: f32| {
        let area = Area { y, ..v.view };
        let _ = v.update(PdfMessage::ViewChanged(area));
    };
    at(&mut v, 0.0);
    let resting = v.ahead_area();
    at(&mut v, 300.0);
    at(&mut v, 600.0);
    assert!(
        v.scroll_speed > 0.0
            && v.ahead_area().height > resting.height
            && !v.ahead_in_flight.is_empty()
    );
    assert!(
        v.ahead_in_flight
            .iter()
            .all(|k| span(&v, k).1 > v.view.y + v.view.height)
    );
    at(&mut v, 450.0);
    assert!(v.scroll_speed < 0.0);
    let behind = v.view.y + v.view.height * (1.0 + BEHIND);
    assert!(
        v.tiles_in_flight.keys().all(|k| span(&v, k).0 < behind)
            && v.tiles_in_flight.keys().any(|k| span(&v, k).0 < v.view.y)
    );
    at(&mut v, 600.0);
    at(&mut v, 750.0);
    let fast = v.ahead_area();
    v.scrolled_at = Some(Instant::now() - Duration::from_secs(5));
    let rested = v.ahead_area();
    assert!(
        rested.height < fast.height
            && rested.height <= v.view.height * (1.0 + AHEAD_LEAST + BEHIND) + 1.0
            && rested.y >= v.view.y - v.view.height * BEHIND - 1.0
    );

    // Budget accounting & look-ahead eviction order.
    let (_d3, mut v) = parsed_pdf();
    let tile_sz = (layout::TILE * layout::TILE * 4) as usize;
    let share = 40 * tile_sz;
    assert_eq!(v.ahead_room(share), 30 * tile_sz);
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let flight = v.tiles_in_flight.len();
    assert!(flight > 0 && v.ahead_room(share) == (30 - flight) * tile_sz);
    v.tile_bytes = 30 * tile_sz - flight * tile_sz;
    assert_eq!(v.ahead_room(share), 0);
    let real = super::super::tile_budget::per_window() * 8;
    v.tile_bytes = real / 4 * 3 - flight * tile_sz;
    let queued = v.ahead_in_flight.clone();
    let _ = v.update(PdfMessage::ScrollBy { dx: 0., dy: 1. });
    assert!(v.ahead_in_flight.is_subset(&queued));
    v.tile_bytes = 0;

    let (_d4, mut v) = parsed_pdf();
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let ak = *v.ahead_in_flight.iter().next().unwrap();
    let atick = v.tiles_in_flight[&ak].0.clone();
    let _ = v.update(PdfMessage::TileReady(
        ak,
        atick,
        Some((Handle::from_rgba(1, 1, vec![0; 4]), 4)),
    ));
    assert_eq!(v.tiles[&ak].2, 0);
    v.tile_bytes = super::super::tile_budget::per_window();
    let queued = v.ahead_in_flight.clone();
    let _ = v.update(PdfMessage::ScrollBy { dx: 0., dy: 1. });
    assert_eq!(v.ahead_in_flight, queued);
    v.tile_bytes = 4;

    let (_d5, mut v) = navigation_pdf();
    let unasked = TileKey {
        page: 0,
        generation: 0,
        scale: scale_key(v.render_scale()),
        x: 0,
        y: 0,
    };
    v.use_clock = 10;
    let _ = v.update(PdfMessage::TileReady(
        unasked,
        Ticket::new(),
        Some((Handle::from_rgba(1, 1, vec![0; 4]), 4)),
    ));
    assert_eq!(v.tiles[&unasked].2, 0);

    // 3. Re-queued tiles counted once, drop cancels queued work, unmeasured pages timed, preview survives full budget.
    let (_d6, mut v) = parsed_pdf();
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let key = *v.tiles_in_flight.keys().next().unwrap();
    let (first, second) = (v.tiles_in_flight[&key].0.clone(), Ticket::new());
    v.tiles_in_flight
        .insert(key, (second.clone(), Instant::now()));
    let base_b = v.tile_bytes;
    let drawn = || Some((Handle::from_rgba(1, 1, vec![0; 4]), 100));
    let _ = v.update(PdfMessage::TileReady(key, first.clone(), None));
    assert!(v.tiles_in_flight[&key].0.is(&second));
    let _ = v.update(PdfMessage::TileReady(key, first, drawn()));
    assert!(v.tiles_in_flight[&key].0.is(&second) && v.tile_bytes == base_b + 100);
    let _ = v.update(PdfMessage::TileReady(key, second, drawn()));
    assert!(!v.tiles_in_flight.contains_key(&key) && v.tile_bytes == base_b + 100);
    assert_eq!(
        v.tiles.values().map(|(_, b, _)| b).sum::<usize>(),
        v.tile_bytes
    );

    let (_d7, mut v) = parsed_pdf();
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let mut tickets: Vec<_> = v.tiles_in_flight.values().map(|(t, _)| t.clone()).collect();
    assert!(!tickets.is_empty() && !v.previews_requested.is_empty());
    tickets.extend(v.previews_requested.values().map(|p| p.ticket.clone()));
    tickets.push(v.alive.clone());
    assert!(tickets.iter().all(|t| !t.is_cancelled()));
    drop(v);
    assert!(tickets.iter().all(Ticket::is_cancelled));

    let (_d8, mut v) = parsed_pdf();
    v.slow_pages = true;
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    for p in v
        .tiles_in_flight
        .keys()
        .map(|k| k.page)
        .collect::<HashSet<_>>()
    {
        let timed = v.serial_in_flight.iter().filter(|k| k.page == p).count();
        let all = v.tiles_in_flight.keys().filter(|k| k.page == p).count();
        assert_eq!(timed, all.min(2));
    }
    let cost = Arc::new(TileCost::default());
    v.tile_costs.clear();
    v.tile_costs.insert(0, Arc::clone(&cost));
    v.remap(&[Some(1), Some(0), Some(2)], &HashSet::new());
    assert!(
        Arc::ptr_eq(&v.tile_costs[&1], &cost)
            && !v.tile_costs.contains_key(&0)
            && v.serial_in_flight.is_empty()
            && v.ahead_in_flight.is_empty()
    );

    let (_d9, mut v) = parsed_pdf();
    v.test_share = Some(1);
    let _ = v.schedule();
    assert!(
        v.ahead_in_flight.is_empty()
            && v.previews_requested[&0].priority == 17
            && v.previews_requested[&1].priority < TEXT_PRIORITY
            && !v.previews_requested.contains_key(&2)
    );
    v.slow_pages = true;
    let _ = v.schedule();
    assert_eq!(v.previews_requested[&0].priority, 0);
}

#[test]
fn real_worker_queue_ordering_and_ahead_memory_cap() {
    // 1. Tile drawn ahead moves up when reached without duplicate request; remaining ahead waits for text.
    let (_d1, mut v) = navigation_pdf();
    let worker = v.serial_pool();
    let (log, release, blocked) = block_worker(&worker);
    for page in 0..v.page_count() {
        v.displays.insert(page, logged_page(&log, page));
        v.previews_requested.insert(
            page,
            PendingPreview {
                pool: Arc::clone(&worker),
                ticket: Ticket::new(),
                priority: 0,
                generation: v.generation(page),
            },
        );
        v.texts_requested.insert(page, Ticket::new());
    }
    let first = v.schedule();
    let view = v.view;
    let key = *v
        .ahead_in_flight
        .iter()
        .min_by(|a, b| span(&v, a).0.total_cmp(&span(&v, b).0))
        .unwrap();
    let ticket = v.tiles_in_flight[&key].0.clone();
    let in_view = worker.render(logged_page(&log, 99), 1., ONE_PIXEL, 32, Ticket::new());
    let text = worker.render(
        logged_page(&log, 98),
        1.,
        ONE_PIXEL,
        TEXT_PRIORITY,
        Ticket::new(),
    );
    let after = v.update(PdfMessage::ViewChanged(Area {
        y: span(&v, &key).1 - view.height + 1.0,
        ..view
    }));
    assert!(
        !v.ahead_in_flight.contains(&key)
            && v.tiles_in_flight[&key].0.is(&ticket)
            && !ticket.is_cancelled()
    );
    let still_ahead: Vec<_> = v.ahead_in_flight.iter().copied().collect();
    release.send(()).unwrap();
    for t in [first, after] {
        if let Some(mut s) = iced_runtime::task::into_stream(t) {
            while block_on(s.next()).is_some() {}
        }
    }
    for r in [blocked, in_view, text] {
        block_on(r).unwrap().unwrap();
    }
    let log = log.lock().unwrap();
    let at = |(p, x, y)| log.iter().position(|r| (r.0, r.1, r.2) == (p, x, y));
    let tile_i = at((key.page, key.x, key.y)).unwrap();
    assert!(tile_i < log.iter().position(|r| r.0 == 99).unwrap());
    let text_i = log.iter().position(|r| r.0 == 98).unwrap();
    for a in still_ahead {
        if let Some(pos) = at((a.page, a.x, a.y)) {
            assert!(pos > text_i);
        }
    }

    // 2. Scan previews promote in visibility order; unmeasured scan draws preview before parallel tiles.
    let (_d2, mut v) = navigation_pdf();
    let pool = Arc::clone(&v.pool);
    let (log, release, blocked) = block_worker(&pool);
    let mut reqs = Vec::new();
    for p in [2, 1, 0] {
        let disp = logged_page(&log, p);
        v.tile_costs
            .entry(p)
            .or_default()
            .record(Duration::from_millis(10));
        reqs.push(v.request_preview(p, &disp, AHEAD_PRIORITY - 4));
        v.displays.insert(p, disp);
    }
    assert_eq!(v.layout.visible_pages(&v.view), vec![0]);
    let (_v1, _v2) = (v.schedule(), v.schedule());
    let after_text = pool.render(
        logged_page(&log, 99),
        1.,
        ONE_PIXEL,
        TEXT_PRIORITY + 1,
        Ticket::new(),
    );
    release.send(()).unwrap();
    block_on(blocked).unwrap().unwrap();
    block_on(after_text).unwrap().unwrap();
    for req in reqs {
        let mut s = iced_runtime::task::into_stream(req).unwrap();
        let Some(iced_runtime::Action::Output(PdfMessage::Fresh(_, msg))) = block_on(s.next())
        else {
            panic!()
        };
        assert!(matches!(*msg, PdfMessage::PreviewReady(_, _, Some(_))));
    }
    let log = log.lock().unwrap().clone();
    let small = PREVIEW_WIDTH as u32;
    let pos_small = |p| log.iter().position(|r| r.0 == p && r.3 == small).unwrap();
    let sharp = log.iter().position(|r| r.0 == 0 && r.3 != small).unwrap();
    let text = log.iter().position(|r| r.0 == 99).unwrap();
    assert!(
        pos_small(0) < sharp
            && sharp < pos_small(1)
            && pos_small(1) < text
            && text < pos_small(2)
            && log.iter().filter(|r| r.3 == small).count() == 3
    );

    let (_d3, mut v) = navigation_pdf();
    v.slow_pages = true;
    let (log, release, blocked) = block_worker(&v.pool);
    for p in 0..v.page_count() {
        v.displays.insert(p, logged_page(&log, p));
        v.texts_requested.insert(p, Ticket::new());
    }
    let tasks = v.schedule();
    let parallel: Vec<_> = v
        .tiles_in_flight
        .keys()
        .filter(|k| {
            k.page == 0 && !v.serial_in_flight.contains(k) && !v.ahead_in_flight.contains(k)
        })
        .copied()
        .collect();
    assert!(!parallel.is_empty() && v.previews_requested.contains_key(&0));
    release.send(()).unwrap();
    if let Some(mut s) = iced_runtime::task::into_stream(tasks) {
        while block_on(s.next()).is_some() {}
    }
    block_on(blocked).unwrap().unwrap();
    let log = log.lock().unwrap();
    let pw = PREVIEW_WIDTH.round() as u32;
    let prev_i = log.iter().position(|r| r.0 == 0 && r.3 == pw).unwrap();
    for k in parallel {
        assert!(
            prev_i
                < log
                    .iter()
                    .position(|r| (r.0, r.1, r.2) == (0, k.x, k.y) && r.3 != pw)
                    .unwrap()
        );
    }

    // 3. Abandoned ahead tiles stay within the 3/4 ahead memory share.
    let (_d4, mut v) = picture_pdf("long.pdf", 48);
    parsed(&mut v);
    let share = 12 * 1024 * 1024;
    v.test_share = Some(share);
    let start = v.view;
    let mut held = Vec::new();
    for y in [0.0, 4500.0, 9500.0, 14500.0, 19500.0] {
        let moved = v.update(PdfMessage::ViewChanged(Area { y, ..start }));
        let again = v.schedule();
        let ahead = v.ahead_in_flight.clone();
        let mut s = iced_runtime::task::into_stream(Task::batch([moved, again])).unwrap();
        while let Some(action) = block_on(s.next()) {
            if let iced_runtime::Action::Output(msg @ PdfMessage::Fresh(..)) = action
                && matches!(&msg, PdfMessage::Fresh(_, inner) if matches!(inner.as_ref(), PdfMessage::TileReady(k, _, Some(_)) if ahead.contains(k)))
            {
                held.push(msg);
            }
        }
    }
    assert!(held.len() > 4);
    let mut most = 0;
    for msg in held {
        let _ = v.update(msg);
        most = most.max(v.tile_bytes);
    }
    assert!(
        most <= share / 4 * 3 && v.tile_bytes == v.tiles.values().map(|(_, b, _)| b).sum::<usize>()
    );
}

#[test]
fn text_tickets_async_copy_and_edit_reply_ordering() {
    use prev_pdf::worker::Edit;

    // 1. Text tickets follow view, ignore stale failures during Copy; zoom defers text/OCR cleanly.
    let (_d1, mut v) = parsed_pdf();
    let _ = v.schedule();
    let first = v.texts_requested[&0].clone();
    let page = SharedDisplay(Arc::clone(&v.displays[&0]));
    let _ = v.update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert!(!first.is_cancelled());
    let _ = v.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    assert!(first.is_cancelled() && !v.texts_requested.contains_key(&0));
    v.select_all();
    let copy = v.copy_selection();
    let second = v.texts_requested[&0].clone();
    let _ = v.schedule();
    assert!(!second.is_cancelled());
    let _ = v.update(PdfMessage::TextReady(0, page, None, Some(first)));
    assert!(v.texts_requested[&0].is(&second) && v.pending_copy.is_some());
    drain_text(&mut v, copy);
    assert!(v.texts.contains_key(&0) && !v.texts_requested.contains_key(&0));

    let (_d2, mut v) = parsed_pdf();
    let disp = Arc::clone(&v.displays[&0]);
    let _ = v.update(PdfMessage::Zoom(Zoom::By {
        factor: 1.2,
        anchor: (120., 90.),
    }));
    v.select_all();
    let _ = v.copy_selection();
    let _ = v.request_ocr(0, &disp, false);
    let _ = v.request_ocr(0, &disp, true);
    assert!(
        v.ocr_manual_waiting.contains(&0)
            && v.ocr_attempted.is_empty()
            && v.ocr_in_flight.is_empty()
            && v.texts_requested.is_empty()
            && v.pending_copy.is_some()
    );
    v.ocr_manual_waiting.clear();
    v.zooming.as_mut().unwrap().0 = Instant::now() - ZOOM_STILL;
    let _ = v.update(PdfMessage::ZoomStill);
    assert!(v.zooming.is_none() && v.texts_requested.len() == 3);
    let t0 = v.texts_requested[&0].clone();
    drop(v);
    assert!(t0.is_cancelled());

    // 2. Waiting copy captures selection snapshot, finishes after offscreen edit, and reports unreadable/unopenable pages.
    let (_d3, mut v) = navigation_pdf();
    for (p, grade) in [(0, "PAGE ONE"), (1, "PAGE TWO")] {
        let mut note = grade_box(100.);
        note.contents = grade.into();
        let ch = flatten(block_on(v.handle.edit(p, Edit::Add(note, None))))
            .unwrap()
            .snapshot
            .unwrap();
        if p == 1 {
            v.texts.insert(p, Arc::new(ch.display.text().unwrap()));
        }
        v.displays.insert(p, ch.display);
    }
    let select = |v: &mut PdfViewer, p| {
        let (x0, y0) = v.layout.to_document(p, Point::new(37., 37.)).unwrap();
        let _ = v.text_press(x0, y0, 1);
        let (x1, y1) = v.layout.to_document(p, Point::new(445., 95.)).unwrap();
        v.drag(x1, y1);
    };
    select(&mut v, 0);
    let asked = v.copy_selection();
    assert!(v.pending_copy.is_some());
    select(&mut v, 1);
    let mut copied = None;
    drain(&mut v, asked, &mut copied);
    assert_eq!(copied.as_deref(), Some("PAGE ONE"));

    let (_d4, mut v) = parsed_pdf();
    v.select_all();
    for p in [0, 1] {
        v.texts.insert(p, Arc::new(TextLayout::default()));
    }
    let waiting = v.copy_selection();
    assert!(v.pending_copy.is_some() && v.texts_requested.contains_key(&2));
    let edited = prev_pdf::worker::Edited {
        other_pages: Vec::new(),
        page: 2,
        snapshot: Ok(prev_pdf::worker::EditedPage {
            display: v.displays[&2].clone(),
            markup: PageMarkup::default(),
        }),
        removed: None,
    };
    let t = v.update(PdfMessage::Edited(editing::Sent::plain(&v), Ok(edited)));
    let mut copied = None;
    drain(&mut v, t, &mut copied);
    drain(&mut v, waiting, &mut copied);
    assert!(v.pending_copy.is_none() && v.texts.contains_key(&2));

    struct Unreadable;
    impl PageDisplay for Unreadable {
        fn size(&self) -> Size {
            Size::new(600., 800.)
        }
        fn render(&self, _: f32, a: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            Ok(Bitmap {
                width: a.width,
                height: a.height,
                pixels: vec![255; (a.width * a.height * 4) as usize],
            })
        }
        fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
            Err(prev_pdf::engine::Error::Engine(
                "cannot read this page".into(),
            ))
        }
    }
    let (_d5, mut v) = navigation_pdf();
    v.displays.insert(0, Arc::new(Unreadable));
    v.select_all();
    v.selection.get_mut().as_mut().unwrap().focus.0 = 0;
    let mut task = v.copy_selection();
    let (x, y) = v.layout.to_document(0, Point::new(50., 50.)).unwrap();
    let _ = v.text_press(x, y, 1);
    let _ = v.release(x, y);
    let mut replies = 0;
    while replies < 5 {
        let Some(mut s) = iced_runtime::task::into_stream(task) else {
            break;
        };
        let Some(iced_runtime::Action::Output(m)) = block_on(s.next()) else {
            break;
        };
        replies += 1;
        task = v.update(m);
    }
    let notices: Vec<_> = v
        .take_requests()
        .into_iter()
        .filter(|r| matches!(r, Request::Notice(_)))
        .collect();
    assert!(replies == 1 && v.pending_copy.is_none() && notices.len() == 1);
    assert!(matches!(&notices[0], Request::Notice(n) if n.contains('1')));

    let (_d6, mut v) = navigation_pdf();
    v.select_all();
    let _ = v.copy_selection();
    assert!(v.pending_copy.is_some() && v.displays_requested.contains(&1));
    let _ = v.update(PdfMessage::DisplayReady(1, None));
    assert!(
        v.pending_copy.is_none()
            && v.take_requests()
                .iter()
                .any(|r| matches!(r, Request::Notice(n) if n.contains('2')))
    );
    let (_d7, mut v) = navigation_pdf();
    v.select_all();
    v.selection.get_mut().as_mut().unwrap().focus.0 = 0;
    let _ = v.copy_selection();
    let _ = v.update(PdfMessage::DisplayReady(1, None));
    assert!(v.pending_copy.is_some());

    // 3. Stale text/markup/display/preview/edit replies never overwrite newer edits.
    let (_d8, mut v) = parsed_pdf();
    let _ = v.update(PdfMessage::ViewChanged(v.view));
    let before = SharedDisplay(v.displays[&0].clone());
    let edited = flatten(block_on(v.handle.edit(0, Edit::Add(grade_box(100.), None)))).unwrap();
    let _ = v.edited(editing::Sent::plain(&v), Ok(edited));
    let _ = v.update(PdfMessage::TextReady(
        0,
        before,
        Some(Arc::new(TextLayout::default())),
        None,
    ));
    assert!(!v.texts.contains_key(&0));
    let new_txt = Arc::new(TextLayout::default());
    let now = SharedDisplay(v.displays[&0].clone());
    let _ = v.update(PdfMessage::TextReady(0, now, Some(new_txt.clone()), None));
    assert!(Arc::ptr_eq(&v.texts[&0], &new_txt));

    let (_d9, mut v) = navigation_pdf();
    let before_m = flatten(block_on(v.handle.markup(0))).unwrap();
    let mut note = grade_box(120.);
    note.contents = "FINAL GRADE".into();
    let ed = flatten(block_on(v.handle.edit(0, Edit::Add(note, None)))).unwrap();
    let _ = v.update(PdfMessage::Edited(editing::Sent::plain(&v), Ok(ed)));
    let _ = v.update(PdfMessage::MarkupReady(0, Some(before_m)));
    assert!(
        v.markup[&0].annotations.len() == 1
            && v.markup[&0].annotations[0].contents == "FINAL GRADE"
    );

    let (_d10, mut v) = navigation_pdf();
    let mut note = grade_box(120.);
    note.contents = "FIRST GRADE".into();
    let e1 = flatten(block_on(v.handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
    note.contents = "FINAL GRADE".into();
    let e2 = flatten(block_on(v.handle.edit(0, Edit::Update(note, None)))).unwrap();
    for (ord, rep) in [(2, e2), (1, e1)] {
        let t = v.update(PdfMessage::Edited(
            editing::Sent::numbered(&v, ord),
            Ok(rep),
        ));
        drain_text(&mut v, t);
    }
    v.select_all();
    assert!(
        v.selected_text()
            .unwrap_or_default()
            .contains("FINAL GRADE")
            && v.markup[&0].annotations[0].contents == "FINAL GRADE"
    );

    let (_d11, mut v) = navigation_pdf();
    let old = v.ensure_display(2);
    let mut note = grade_box(100.);
    note.contents = "FINAL GRADE".into();
    let ed = flatten(block_on(v.handle.edit(2, Edit::Add(note, None)))).unwrap();
    let fresh = Arc::clone(&ed.snapshot.as_ref().unwrap().display);
    let _ = v.update(PdfMessage::Edited(editing::Sent::numbered(&v, 1), Ok(ed)));
    let mut s = iced_runtime::task::into_stream(old).unwrap();
    while let Some(a) = block_on(s.next()) {
        if let iced_runtime::Action::Output(m) = a {
            let _ = v.update(m);
        }
    }
    assert!(Arc::ptr_eq(&v.displays[&2], &fresh));
    let go = v.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    drain_text(&mut v, go);
    v.select_all();
    assert!(
        v.selected_text()
            .unwrap_or_default()
            .contains("FINAL GRADE")
    );

    let (_d12, mut v) = parsed_pdf();
    let before_g = v.generation(0);
    let ed = flatten(block_on(v.handle.edit(0, Edit::Add(grade_box(100.), None)))).unwrap();
    let _ = v.edited(editing::Sent::plain(&v), Ok(ed));
    let (old_h, new_h) = (
        Handle::from_rgba(1, 1, vec![1; 4]),
        Handle::from_rgba(1, 1, vec![2; 4]),
    );
    let _ = v.update(PdfMessage::PreviewReady(0, before_g, Some(old_h.clone())));
    assert!(v.previews.get(&0).is_none_or(|k| k.id() != old_h.id()));
    let _ = v.update(PdfMessage::PreviewReady(
        0,
        v.generation(0),
        Some(new_h.clone()),
    ));
    assert_eq!(v.previews[&0].id(), new_h.id());
}

#[test]
fn history_selection_drag_pen_overlay_and_coalesced_erase_flushing() {
    use crate::pdf::{history::Change, layout::visible_tiles, viewer::editing::EditMessage};
    use prev_pdf::{
        annotation::{Annotation, Kind},
        text::{TextChar, TextLayout, TextLine},
    };

    // 1. Page deletion deduplicates history; Back/Forward and remap keep consistent stacks.
    let (_d1, mut v) = navigation_pdf();
    v.scroll_to(0., 125.);
    let a = v.here().unwrap();
    let (b, c) = ((1, a.1), (2, a.1));
    v.back = vec![c, b, c, a, b];
    v.forward = vec![a, b];
    v.selected_pages.insert(1);
    let mut s = iced_runtime::task::into_stream(v.remove_pages()).unwrap();
    let Some(iced_runtime::Action::Output(removed)) = block_on(s.next()) else {
        panic!()
    };
    let _ = v.update(removed);
    assert!(v.back == [(1, c.1)] && !v.can_go_forward());
    let _ = v.update(PdfMessage::Back);
    assert!(v.current == 1 && v.back.is_empty() && v.can_go_back());
    let _ = v.update(PdfMessage::Back);
    assert!((v.current, v.view.y) == (0, 0.) && !v.can_go_back());

    let (_d2, mut v) = navigation_pdf();
    let avail = |v: &PdfViewer| (v.can_go_back(), v.can_go_forward());
    let jump = |page| PdfMessage::GoTo {
        page,
        point: Some(Point::new(0., 90.)),
    };
    v.scroll_to(0., 125.);
    let origin = v.view.y;
    assert!(v.back.is_empty() && avail(&v) == (true, false));
    let _ = v.update(jump(1));
    let dest = v.view.y;
    assert!(dest > origin && avail(&v) == (true, false));
    let _ = v.update(PdfMessage::Back);
    assert!((v.view.y - origin).abs() < 0.01 && v.back.is_empty() && avail(&v) == (true, true));
    let _ = v.update(PdfMessage::Forward);
    assert!((v.view.y - dest).abs() < 0.01 && avail(&v) == (true, false));
    let _ = v.update(PdfMessage::Back);
    let _ = v.update(jump(2));
    assert_eq!(avail(&v), (true, false));
    let _ = v.update(PdfMessage::Back);
    v.remap(&[Some(0), Some(1)], &Default::default());
    v.info.page_sizes.truncate(2);
    assert!(v.back.is_empty() && avail(&v) == (true, false));
    let pt = Point::new(1., 75.);
    v.current = 1;
    v.back = vec![(1, pt), (0, pt)];
    v.forward = vec![(0, pt), (1, pt)];
    v.remap(&[Some(1), None], &Default::default());
    assert!(v.back == [(0, pt)] && v.forward == [(0, pt)]);
    let _ = v.update(PdfMessage::Back);
    assert!(v.current == 0 && v.back.is_empty() && avail(&v) == (true, true));
    v.back = vec![(1, pt)];
    v.forward.clear();
    v.remap(&[Some(0)], &Default::default());
    assert!(v.back.is_empty() && avail(&v) == (true, false));
    let _ = v.update(PdfMessage::Back);
    assert!((v.current, v.view.y) == (0, 0.) && v.back.is_empty() && avail(&v) == (false, true));

    // 2. Dragging inside selected text starts a new selection without DragOut/FreeText; Area still drags out.
    let (_d3, mut v) = navigation_pdf();
    let chars: Vec<TextChar> = "Hello world from grading"
        .chars()
        .enumerate()
        .map(|(i, character)| TextChar {
            character,
            quad: Rect::new(50. + i as f32 * 8., 100., 58. + i as f32 * 8., 114.).into(),
        })
        .collect();
    v.texts.insert(
        0,
        Arc::new(TextLayout {
            lines: vec![TextLine {
                bounds: Rect::new(50., 100., 242., 114.),
                chars,
            }],
        }),
    );
    let doc = |v: &PdfViewer, x, y| v.layout.to_document(0, Point::new(x, y)).unwrap();
    let drag_sel = |v: &mut PdfViewer, x0, y0, x1, y1| {
        let ((ax, ay), (bx, by)) = (doc(v, x0, y0), doc(v, x1, y1));
        let _ = v.update(PdfMessage::Press {
            x: ax,
            y: ay,
            clicks: 1,
            link: None,
        });
        let _ = v.update(PdfMessage::Drag { x: bx, y: by });
        let _ = v.update(PdfMessage::Release { x: bx, y: by });
    };
    drag_sel(&mut v, 52., 107., 140., 107.);
    assert_eq!(v.selected_text().as_deref(), Some("Hello world"));
    drag_sel(&mut v, 98., 107., 178., 107.);
    assert!(
        !v.take_requests()
            .iter()
            .any(|r| matches!(r, Request::DragOut(_)))
            && v.edit.text.is_none()
            && v.edits_sent == 0
            && v.selected_text().as_deref() == Some("world from")
    );
    v.edit.tool = crate::pdf::markup::Tool::Area;
    v.edit.area = Some((0, Rect::new(40., 80., 200., 160.)));
    let ((ax, ay), (bx, by)) = (doc(&v, 100., 120.), doc(&v, 120., 120.));
    let _ = v.update(PdfMessage::Press {
        x: ax,
        y: ay,
        clicks: 1,
        link: None,
    });
    let _ = v.update(PdfMessage::Drag { x: bx, y: by });
    assert!(
        v.take_requests()
            .iter()
            .any(|r| matches!(r, Request::DragOut(editing::Outgoing::Area(0, _))))
    );

    // 3. Pen pending overlay, multi-gen tile fallback, geometry boundary, and rejected undo/redo cursor preservation.
    let (_d4, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::ViewChanged(EDIT_VIEW));
    let tile = visible_tiles(&v.layout.page_area(0).unwrap(), &EDIT_VIEW, v.device_scale)[0];
    let base_key = v.tile_key(0, &tile);
    let _ = v.update(PdfMessage::TileReady(
        base_key,
        Ticket::new(),
        Some((Handle::from_rgba(1, 1, vec![255; 4]), 4)),
    ));
    assert!(v.tile(&base_key).is_some());
    v.edit.tool = crate::pdf::markup::Tool::Draw;
    let ((p0x, p0y), (p1x, p1y)) = (doc(&v, 80., 100.), doc(&v, 160., 140.));
    let _ = v.update(PdfMessage::Press {
        x: p0x,
        y: p0y,
        clicks: 1,
        link: None,
    });
    let _ = v.update(PdfMessage::Drag { x: p1x, y: p1y });
    let _ = v.update(PdfMessage::Release { x: p1x, y: p1y });
    assert_eq!(v.pending_overlays(0).count(), 1);
    *v.generations.entry(0).or_insert(0) += 3;
    let newer = TileKey {
        generation: v.generation(0),
        ..base_key
    };
    assert!(v.tile(&newer).is_some());
    let _ = v.update(PdfMessage::Editing(EditMessage::Undo));
    assert!(v.pending_overlays(0).count() == 0 && v.edit.lift.is_none());
    v.geometry_generations.insert(0, newer.generation);
    assert!(v.tile(&newer).is_none());

    let (_d5, mut v) = navigation_pdf();
    v.edit.history.record(Change::Field {
        page: 0,
        id: 99999,
        before: "B".into(),
        after: "A".into(),
    });
    for undo in [true, false] {
        if !undo {
            v.edit.history.undo().unwrap();
        }
        let mut s = iced_runtime::task::into_stream(v.update(PdfMessage::Editing(if undo {
            EditMessage::Undo
        } else {
            EditMessage::Redo
        })))
        .unwrap();
        let Some(iced_runtime::Action::Output(msg @ PdfMessage::Edited(_, Err(_)))) =
            block_on(s.next())
        else {
            panic!()
        };
        let _ = v.update(msg);
        assert!(
            v.edit.history.labels().undo.is_some() == undo
                && v.edit.history.labels().redo.is_some() != undo
        );
    }

    // 4. Coalesced erase flushes deferred refresh on trailing error, reverse replies, and preserves active preview receiver.
    let (_d6, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::ViewChanged(EDIT_VIEW));
    let add_stroke = |v: &mut PdfViewer, id: &str, y: f32| {
        let mut ann = Annotation::new(
            id,
            Kind::Ink(vec![vec![Point::new(50., y), Point::new(150., y)]]),
            Rect::new(48., y - 4., 152., y + 4.),
        );
        ann.style.line_width = 2.;
        if let Some(mut s) = iced_runtime::task::into_stream(v.add(0, ann, None)) {
            while let Some(a) = block_on(s.next()) {
                if let iced_runtime::Action::Output(m) = a {
                    let _ = v.update(m);
                }
            }
        }
    };
    let next_out = |task: Task<PdfMessage>| {
        let mut s = iced_runtime::task::into_stream(task).unwrap();
        while let Some(a) = block_on(s.next()) {
            if let iced_runtime::Action::Output(m) = a {
                return m;
            }
        }
        panic!("expected output")
    };
    for (id, y) in [("stroke-a", 120.), ("stroke-b", 180.), ("stroke-c", 240.)] {
        add_stroke(&mut v, id, y);
    }
    v.previews_requested.clear();
    let (t1, t2) = (
        v.remove_annotation(0, "stroke-a"),
        v.remove_annotation(0, "nonexistent-stroke-id"),
    );
    let _ = v.update(next_out(t1));
    assert!(!v.previews_requested.contains_key(&0));
    let _ = v.update(next_out(t2));
    assert!(v.previews_requested.contains_key(&0));

    v.previews_requested.clear();
    let (ra, rb) = (
        v.remove_annotation(0, "stroke-b"),
        v.remove_annotation(0, "stroke-c"),
    );
    let (ma, mb) = (next_out(ra), next_out(rb));
    let _ = v.update(mb);
    assert!(!v.previews_requested.contains_key(&0));
    let _ = v.update(ma);
    assert!(v.previews_requested.contains_key(&0));

    add_stroke(&mut v, "stroke-d", 180.);
    v.previews_requested.clear();
    v.previews.clear();
    let (first, trailing) = (
        v.remove_annotation(0, "stroke-d"),
        v.remove_annotation(0, "absent"),
    );
    let _ = v.update(next_out(first));
    assert!(!v.previews_requested.contains_key(&0));
    let disp = Arc::clone(&v.displays[&0]);
    let req = v.request_preview(0, &disp, AHEAD_PRIORITY - 4);
    let pending = v.previews_requested[&0].ticket.clone();
    let _ = v.update(next_out(trailing));
    assert!(v.previews_requested[&0].ticket.is(&pending) && !pending.is_cancelled());
    let _ = v.update(next_out(req));
    assert!(v.previews.contains_key(&0) && !v.previews_requested.contains_key(&0));
}

#[test]
fn rotation_keeps_the_same_point_in_the_middle_of_the_page_view() {
    let (_dir, mut viewer) = navigation_pdf();
    viewer.view = EDIT_VIEW;
    let zoom = viewer.update(PdfMessage::Zoom(Zoom::To(3.)));
    drain(&mut viewer, zoom, &mut None);
    let (x, y) = viewer
        .layout
        .to_document(0, Point::new(240., 320.))
        .unwrap();
    viewer.scroll_to(x - 400., y - 300.);
    let rotate = viewer.rotate_pages_at(1, Some(0));
    drain(&mut viewer, rotate, &mut None);
    let (page, p) = viewer
        .layout
        .hit(viewer.view.x + 400., viewer.view.y + 300.)
        .unwrap();
    assert_eq!(page, 0);
    assert!((p.x - 480.).abs() < 1. && (p.y - 240.).abs() < 1., "{p:?}");
}
