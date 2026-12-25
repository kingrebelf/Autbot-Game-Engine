//! Work the frame waits for, shared out with the thread that waits.
//!
//! `frame_pool().install(..)` puts the calling thread to sleep, wakes the pool's threads, and wakes the caller once the
//! last of them is done. A frame has some twenty such steps of a few hundred microseconds. Sampled in a big city, the
//! main thread spent 43% of its time in that sleep: with other programs busy, threads just woken wait their turn, and
//! the one thread that surely has a core did nothing. Here the caller takes pieces like the others. If nobody comes to
//! help it does all of them by itself, and a helper who comes late finds nothing left and goes: nobody waits for them.
//!
//! The pieces must not use rayon themselves: on the caller's thread that would be its shared pool (see `frame_pool`).

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Panic = Box<dyn std::any::Any + Send>;

struct Shared {
    n: usize,
    /// the next piece nobody has taken
    next: AtomicUsize,
    /// pieces not done yet
    left: AtomicUsize,
    failed: Mutex<Option<Panic>>,
    caller: std::thread::Thread,
    /// What to do. It lives in the caller's frame: only who has taken a piece may look at it, because the caller stays
    /// until every piece is done.
    job: *const (dyn Fn(usize) + Sync),
}

// SAFETY: `job` points to something `Sync`, looked at as said there; the rest is `Send` and `Sync` by itself.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn work(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.n {
                return;
            }
            // SAFETY: piece `i` is taken and not done, so the caller is still in `share` and its job alive
            let job = unsafe { &*self.job };
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| job(i))) {
                self.failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(p);
            }
            // (from here on the caller may be gone: nothing of it is touched again)
            if self.left.fetch_sub(1, Ordering::AcqRel) == 1 {
                self.caller.unpark();
            }
        }
    }
}

/// Work as one of `helpers`, after calling the others. Waking a thread costs the one who wakes it 10 to 30 microseconds
/// on Windows. When the caller woke all eight, that took it longer than many of these steps do: so it wakes one, and each
/// who comes wakes two more, as long as there are pieces left.
fn help(s: Arc<Shared>, helpers: usize) {
    let others = helpers - 1;
    for part in [others / 2, others - others / 2] {
        if part > 0 && s.next.load(Ordering::Relaxed) < s.n {
            let s = s.clone();
            rayon::spawn(move || help(s, part));
        }
    }
    s.work();
}

/// Do the pieces 0 to `n` with the frame's threads and this one, in any order; back when all are done.
fn share(n: usize, job: &(dyn Fn(usize) + Sync)) {
    if n <= 1 {
        (0..n).for_each(job);
        return;
    }
    let job: *const (dyn Fn(usize) + Sync + '_) = job;
    // SAFETY: only the lifetime is dropped; `Shared::job` says why nobody uses it after this function
    let job: *const (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute(job) };
    let s = Arc::new(Shared { n, next: AtomicUsize::new(0), left: AtomicUsize::new(n), failed: Mutex::new(None), caller: std::thread::current(), job });
    let pool = crate::engine::frame_pool();
    let (helpers, first) = (pool.current_num_threads().min(n - 1), s.clone());
    pool.spawn(move || help(first, helpers));
    s.work();
    // the last pieces are being done by others: they take a moment, less than going to sleep and waking up does
    let mut spins = 0;
    while s.left.load(Ordering::Acquire) > 0 {
        if spins < 3000 {
            spins += 1;
            std::hint::spin_loop();
        } else {
            std::thread::park();
        }
    }
    let failed = s.failed.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(p) = failed {
        resume_unwind(p);
    }
}

/// What `f` makes of the pieces 0 to `n`, in their order.
pub fn each<R: Send>(n: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let out: Vec<Mutex<Option<R>>> = (0..n).map(|_| Mutex::new(None)).collect();
    share(n, &|i| {
        let r = f(i);
        *out[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    });
    out.into_iter().map(|r| r.into_inner().unwrap_or_else(|e| e.into_inner()).expect("every piece is done")).collect()
}

/// What `f` makes of each piece of `size` things (the last may be shorter), in their order. It is told the piece's number.
pub fn chunks<'a, T: Sync, R: Send>(list: &'a [T], size: usize, f: impl Fn(usize, &'a [T]) -> R + Sync) -> Vec<R> {
    each(list.len().div_ceil(size), |i| f(i, &list[i * size..((i + 1) * size).min(list.len())]))
}

/// `chunks` for things that change.
pub fn chunks_mut<T: Send, R: Send>(list: &mut [T], size: usize, f: impl Fn(usize, &mut [T]) -> R + Sync) -> Vec<R> {
    let parts: Vec<Mutex<&mut [T]>> = list.chunks_mut(size).map(Mutex::new).collect();
    each(parts.len(), |i| f(i, &mut parts[i].lock().unwrap_or_else(|e| e.into_inner())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_come_back_in_order_and_each_is_done_once() {
        for n in [0usize, 1, 2, 7, 1000] {
            let done = AtomicUsize::new(0);
            let got = each(n, |i| {
                done.fetch_add(1, Ordering::Relaxed);
                format!("piece {i}")
            });
            assert_eq!(done.into_inner(), n);
            assert!(got.len() == n && got.iter().enumerate().all(|(i, g)| *g == format!("piece {i}")));
        }
        let list: Vec<u64> = (0..1003).collect();
        assert_eq!(chunks(&list, 64, |k, part| (k, part.len(), part.iter().sum::<u64>())).iter().fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2)), (120, 1003, 1003 * 501));
        let mut list = list;
        chunks_mut(&mut list, 10, |_, part| part.iter_mut().for_each(|x| *x *= 2));
        assert!(list.iter().enumerate().all(|(i, x)| *x == 2 * i as u64));
    }

    /// Many callers at once, on borrowed things that are gone right after: no helper touches them late, and nobody waits
    /// for ever.
    #[test]
    fn many_callers_at_once() {
        std::thread::scope(|s| {
            for t in 0..8usize {
                s.spawn(move || {
                    for round in 0..2000 {
                        let own: Vec<usize> = (0..2 + (round + t) % 40).collect();
                        let sum: usize = chunks(&own, 1 + round % 3, |_, p| p.iter().sum::<usize>()).into_iter().sum();
                        assert_eq!(sum, own.len() * (own.len() - 1) / 2);
                    }
                });
            }
        });
    }

    #[test]
    fn a_fault_in_a_piece_reaches_the_caller() {
        let r = catch_unwind(|| each(100, |i| assert!(i != 57, "piece {i} fails")));
        let p = r.expect_err("it fails");
        assert_eq!(p.downcast_ref::<String>().map(|s| s.as_str()), Some("piece 57 fails"));
        assert_eq!(each(100, |i| i).len(), 100, "and the next call works");
    }

    /// How long the caller is held up by a small step, its helpers asleep before it: `cargo test --release
    /// how_long_a_small_step_takes -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_small_step_takes() {
        use rayon::prelude::*;
        fn busy(us: u64) {
            let t = std::time::Instant::now();
            while t.elapsed().as_nanos() < us as u128 * 1000 {
                std::hint::spin_loop();
            }
        }
        let pool = crate::engine::frame_pool();
        for (n, us) in [(4, 5), (16, 5), (16, 20), (64, 20)] {
            let time = |f: &dyn Fn()| {
                let mut t: Vec<f32> = (0..400)
                    .map(|_| {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        let t = std::time::Instant::now();
                        f();
                        t.elapsed().as_secs_f32() * 1e6
                    })
                    .collect();
                t.sort_by(f32::total_cmp);
                (t[t.len() / 2], t[t.len() * 9 / 10])
            };
            let alone = time(&|| (0..n).for_each(|_| busy(us)));
            let waits = time(&|| pool.install(|| (0..n).into_par_iter().for_each(|_| busy(us))));
            let along = time(&|| drop(each(n, |_| busy(us))));
            println!("{n} pieces of {us} us: alone {alone:.0?}, waiting for the pool {waits:.0?}, working along {along:.0?} us (median, 90%)");
        }
    }
}
