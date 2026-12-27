//! Draws a whole page on several cores, one strip of rows each. The window
//! has its own tiles; this is for programs that want the page as a picture.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mupdf::{DisplayList, Error, IRect, Matrix, Page};

use crate::kernels::{self, KERNELS};

/// Waking the other threads costs less than this.
const WORTH_HELP: Duration = Duration::from_micros(300);

/// A page on white paper, as rows of three bytes per pixel.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// The picture from top to bottom. Together these are all its bytes.
    pub strips: Vec<Vec<u8>>,
}

/// Starts MuPDF, the helper threads and the graphics processor, which otherwise
/// the first page has to wait for.
pub fn warm_up() {
    kernels::read_large_files();
    mupdf::prepare_thread();
    mupdf::prepare_fonts();
    mupdf::prepare_gpu();
    LazyLock::force(&POOL);
}

/// The page and its annotations.
pub fn draw_page(page: &Page, ctm: &Matrix) -> Result<Picture, Error> {
    draw_page_with(page, ctm, POOL.threads)
}

/// The number of threads changes only how the picture is cut, not its bytes.
pub fn draw_page_with(page: &Page, ctm: &Matrix, threads: usize) -> Result<Picture, Error> {
    record_page(page, ctm)?.draw(threads)
}

/// As many as [`draw_page`] draws with.
pub fn threads() -> usize {
    POOL.threads
}

/// A page read and ready to draw at one size.
pub struct Recorded {
    list: DisplayList,
    ctm: Matrix,
    area: IRect,
}

pub fn record_page(page: &Page, ctm: &Matrix) -> Result<Recorded, Error> {
    let area = page.bounds()?.transform(ctm).round();
    Ok(Recorded {
        list: page.to_display_list_for(&KERNELS, ctm, area)?,
        ctm: ctm.clone(),
        area,
    })
}

impl Recorded {
    pub fn draw(self, threads: usize) -> Result<Picture, Error> {
        let Self { list, ctm, area } = self;
        let (width, height) = (area.width(), area.height());
        let rows = match threads {
            1 => height.max(1),
            _ => (height / (threads * 3)).clamp(32, 256),
        };
        let count = height.div_ceil(rows);
        let page = Arc::new(Strips {
            list,
            ctm,
            area,
            rows,
            next: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            drawn: Mutex::new(Drawn {
                strips: (0..count).map(|_| None).collect(),
                missing: count,
            }),
            finished: Condvar::new(),
        });

        let mut alone = threads > 1;
        loop {
            let start = Instant::now();
            let Some(index) = page.draw_next() else {
                break;
            };
            let left = count - (index + 1).min(count);
            if alone && start.elapsed() * left as u32 > WORTH_HELP {
                POOL.help(&page, left.min(threads - 1));
                alone = false;
            }
        }

        let mut drawn = lock(&page.drawn);
        while drawn.missing > 0 {
            drawn = page
                .finished
                .wait(drawn)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let strips = std::mem::take(&mut drawn.strips);
        drop(drawn);
        if !alone && threads > 1 {
            POOL.finish(&page);
        }
        #[cfg(test)]
        assert_eq!(Arc::strong_count(&page), 1);
        Ok(Picture {
            width,
            height,
            strips: strips
                .into_iter()
                .map(|strip| strip.unwrap_or(Err(Error::UnexpectedNullPtr)))
                .collect::<Result<_, _>>()?,
        })
    }
}

/// A page being drawn. Each thread takes the next strip until none is left.
struct Strips {
    list: DisplayList,
    ctm: Matrix,
    area: IRect,
    rows: usize,
    next: AtomicUsize,
    // Changes only under the pool's queue lock, including the last Arc drop.
    active: AtomicUsize,
    drawn: Mutex<Drawn>,
    finished: Condvar,
}

struct Drawn {
    strips: Vec<Option<Result<Vec<u8>, Error>>>,
    missing: usize,
}

impl Strips {
    fn draw_next(&self) -> Option<usize> {
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        let top = index * self.rows;
        let (width, height) = (self.area.width(), self.area.height());
        if top >= height {
            return None;
        }
        // Counts the strip even if drawing it panics, so that nobody waits for it.
        let mut done = Done {
            page: self,
            index,
            strip: None,
        };
        let mut rgb = vec![0; width * 3 * self.rows.min(height - top)];
        let origin = (self.area.x0, self.area.y0 + top as i32);
        done.strip = Some(
            self.list
                .draw_rows(&self.ctm, origin, width, &mut rgb)
                .map(|()| rgb),
        );
        Some(index)
    }
}

struct Done<'a> {
    page: &'a Strips,
    index: usize,
    strip: Option<Result<Vec<u8>, Error>>,
}

impl Drop for Done<'_> {
    fn drop(&mut self) {
        let mut drawn = lock(&self.page.drawn);
        drawn.strips[self.index] = self.strip.take();
        drawn.missing -= 1;
        if drawn.missing == 0 {
            self.page.finished.notify_all();
        }
    }
}

struct Pool {
    threads: usize,
    calls: Mutex<VecDeque<Arc<Strips>>>,
    called: Condvar,
    idle: Condvar,
}

static POOL: LazyLock<Arc<Pool>> = LazyLock::new(|| {
    let pool = Arc::new(Pool {
        threads: mupdf::fast_cores(),
        calls: Mutex::default(),
        called: Condvar::new(),
        idle: Condvar::new(),
    });
    for _ in 1..pool.threads {
        let pool = Arc::clone(&pool);
        // Without a helper the others have more to do.
        let _ = std::thread::Builder::new()
            .name("page strips".into())
            .spawn(move || pool.serve());
    }
    pool
});

impl Pool {
    fn help(&self, page: &Arc<Strips>, helpers: usize) {
        lock(&self.calls).extend(std::iter::repeat_n(Arc::clone(page), helpers));
        self.called.notify_all();
    }

    fn finish(&self, page: &Arc<Strips>) {
        let mut calls = lock(&self.calls);
        calls.retain(|entry| !Arc::ptr_eq(entry, page));
        while page.active.load(Ordering::Relaxed) != 0 {
            calls = self.idle.wait(calls).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn serve(&self) {
        mupdf::prepare_thread();
        loop {
            let mut calls = lock(&self.calls);
            let page = loop {
                match calls.pop_front() {
                    Some(page) => break page,
                    None => {
                        calls = self
                            .called
                            .wait(calls)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            };
            page.active.fetch_add(1, Ordering::Relaxed);
            drop(calls);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                while page.draw_next().is_some() {}
            }));
            let _calls = lock(&self.calls);
            let last = page.active.fetch_sub(1, Ordering::Relaxed) == 1;
            drop(page);
            if last {
                self.idle.notify_all();
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
fn drawing_releases_every_worker_reference() {
    let mut doc = mupdf::pdf::PdfDocument::new().unwrap();
    doc.new_page_at(0, 2048.0, 2048.0).unwrap();
    let page = doc.load_page(0).unwrap();
    // Queue many more helpers than there are workers. draw checks the sole
    // remaining reference just before returning the finished picture.
    for _ in 0..4 {
        let picture = draw_page_with(&page, &Matrix::IDENTITY, 128).unwrap();
        assert_eq!(picture.strips.iter().map(Vec::len).sum::<usize>(), 2048 * 2048 * 3);
        assert!(picture.strips.iter().flatten().all(|&c| c == 255));
    }
}
