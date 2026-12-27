//! Fork-join helpers on scoped threads. Work is handed out in order, one unit at a time, so uneven rows balance.

use std::any::Any;
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};

pub fn threads() -> usize {
    static COUNT: LazyLock<usize> = LazyLock::new(|| std::thread::available_parallelism().map_or(1, NonZeroUsize::get));
    *COUNT
}

/// Work that helpers may join in.
struct Call {
    /// Good until [`on_threads`] returns, which waits for all helpers.
    worker: *const (dyn Fn() + Sync),
    /// Helpers at work on it.
    busy: Mutex<usize>,
    free: Condvar,
    panic: Mutex<Option<Box<dyn Any + Send>>>,
}

// SAFETY: the worker may be shared, and is only used while it lives.
unsafe impl Send for Call {}
// SAFETY: the same.
unsafe impl Sync for Call {}

/// Threads that wait for work: to start one takes longer than many a piece of work.
#[derive(Default)]
struct Crew {
    calls: Mutex<Calls>,
    called: Condvar,
}

#[derive(Default)]
struct Calls {
    /// One entry for each helper that is wanted.
    wanted: VecDeque<Arc<Call>>,
    idle: usize,
}

static CREW: LazyLock<Crew> = LazyLock::new(Crew::default);

impl Crew {
    fn call(&'static self, call: &Arc<Call>, helpers: usize) {
        let mut calls = lock(&self.calls);
        calls.wanted.extend(std::iter::repeat_n(Arc::clone(call), helpers));
        let missing = calls.wanted.len().saturating_sub(calls.idle);
        drop(calls);
        self.called.notify_all();
        for _ in 0..missing {
            // Without it the others have more to do.
            let _ = std::thread::Builder::new().spawn(|| self.serve());
        }
    }

    /// Ends a call that needs no more helpers, once those at work on it are done.
    fn end(&self, call: &Arc<Call>) {
        lock(&self.calls).wanted.retain(|c| !Arc::ptr_eq(c, call));
        let mut busy = lock(&call.busy);
        while *busy > 0 {
            busy = call.free.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn serve(&self) {
        let mut calls = lock(&self.calls);
        loop {
            let Some(call) = calls.wanted.pop_front() else {
                // More threads than ever work at once are not kept.
                if calls.idle >= 2 * threads() {
                    return;
                }
                calls.idle += 1;
                calls = self.called.wait(calls).unwrap_or_else(PoisonError::into_inner);
                calls.idle -= 1;
                continue;
            };
            *lock(&call.busy) += 1;
            drop(calls);
            // SAFETY: the one who called waits while anyone is busy with it.
            let worker = unsafe { &*call.worker };
            if let Err(panic) = catch_unwind(AssertUnwindSafe(worker)) {
                *lock(&call.panic) = Some(panic);
            }
            *lock(&call.busy) -= 1;
            call.free.notify_all();
            calls = lock(&self.calls);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `worker` on up to `limit` threads at once, the calling thread included. A thread the system refuses to
/// start is simply missing: the others take its share.
pub fn on_threads(limit: usize, worker: impl Fn() + Sync) {
    let helpers = threads().min(limit).saturating_sub(1);
    if helpers == 0 {
        return worker();
    }
    let worker: &(dyn Fn() + Sync) = &worker;
    // SAFETY: only the lifetime changes, and `end` waits for all who use it.
    let worker = unsafe { std::mem::transmute::<&(dyn Fn() + Sync), &'static (dyn Fn() + Sync)>(worker) };
    let call = Arc::new(Call { worker, busy: Mutex::new(0), free: Condvar::new(), panic: Mutex::new(None) });
    CREW.call(&call, helpers);
    let own = catch_unwind(AssertUnwindSafe(worker));
    CREW.end(&call);
    let others = lock(&call.panic).take();
    if let Some(panic) = own.err().or(others) {
        resume_unwind(panic);
    }
}

/// Splits `data` into chunks of `len` and calls `f(state, index, chunk)` for each; every thread owns one state.
pub fn chunks_mut<T: Send, S>(
    data: &mut [T],
    len: usize,
    state: impl Fn() -> S + Sync,
    f: impl Fn(&mut S, usize, &mut [T]) + Sync,
) {
    let len = len.max(1);
    let count = data.len().div_ceil(len);
    let queue = Mutex::new(data.chunks_mut(len).enumerate());
    on_threads(count, || {
        let mut own = state();
        loop {
            let next = queue.lock().ok().and_then(|mut q| q.next());
            let Some((i, chunk)) = next else { break };
            f(&mut own, i, chunk);
        }
    });
}

/// `(0..n).map(f)` in parallel, results in order.
pub fn map<R: Send>(n: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let mut out: Vec<Option<R>> = (0..n).map(|_| None).collect();
    chunks_mut(&mut out, 1, || (), |(), i, slot| slot[0] = Some(f(i)));
    out.into_iter().flatten().collect()
}

/// Calls `f(state, index)` for each index, with no output slice.
pub fn each<S>(n: usize, state: impl Fn() -> S + Sync, f: impl Fn(&mut S, usize) + Sync) {
    let next = AtomicUsize::new(0);
    on_threads(n, || {
        let mut own = state();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                break;
            }
            f(&mut own, i);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_help_each_other_and_a_panic_comes_through() {
        for round in 0..200 {
            let sums = map(20, |i| map(30, |k| i * k).into_iter().sum::<usize>());
            assert!(sums.iter().enumerate().all(|(i, sum)| *sum == i * 435), "round {round}");
        }
        let panic = catch_unwind(|| each(100, || (), |(), i| assert!(i != 57, "the fifty-eighth")));
        assert_eq!(panic.unwrap_err().downcast_ref::<&str>(), Some(&"the fifty-eighth"));
        assert_eq!(map(1000, |i| i).len(), 1000);
    }
}
