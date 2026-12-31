//! Giving memory back to the system without holding up a frame.
//!
//! mimalloc keeps freed memory for a second and then hands all of it back at once, on whichever thread next needs a
//! fresh page of memory: usually the frame's. After a city has loaded that is gigabytes, and one frame about a second
//! later took 70 to 100 ms, wherever it happened to be. So nobody hands memory back in passing any more; a thread of its
//! own does it every few seconds. And not in one go there either: on Windows a program's memory is locked while it goes
//! back, and 857 MB held a frame up for 60 ms. It goes in pieces of at most 4 MB with a pause after each
//! (`vendor/libmimalloc-sys`, a mimalloc that can do this).

use std::cell::Cell;
use std::ffi::c_long;
use std::sync::atomic::{AtomicU64, Ordering};

/// `mi_option_purge_delay` in mimalloc.h: milliseconds until freed memory goes back.
const PURGE_DELAY: i32 = 15;
/// What mimalloc uses by itself (version 3).
const USUAL_DELAY: c_long = 1000;

unsafe extern "C" {
    fn mi_option_get(option: i32) -> c_long;
    fn mi_option_set(option: i32, value: c_long);
    fn mi_collect(force: bool);
    /// ours: names a function that is told how much went back, after each piece
    fn mi_autbot_on_purged(told: Option<extern "C" fn(usize)>);
}

/// After this much the keeper waits a moment, so that whoever wanted memory meanwhile gets it.
const AT_ONCE: usize = 4 << 20;
const PAUSE: std::time::Duration = std::time::Duration::from_millis(2);

/// Bytes given back since the program started.
static GIVEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// On the keeper: bytes given back since its last pause. Other threads never pause.
    static SINCE: Cell<Option<usize>> = const { Cell::new(None) };
}

/// (called from inside the allocator: it must not ask for memory)
extern "C" fn gave_back(bytes: usize) {
    GIVEN.fetch_add(bytes as u64, Ordering::Relaxed);
    if let Some(n) = SINCE.get() {
        let n = n + bytes;
        SINCE.set(Some(if n < AT_ONCE { n } else { 0 }));
        if n >= AT_ONCE {
            std::thread::sleep(PAUSE);
        }
    }
}

/// Bytes the keeper has given back to the system so far.
pub fn given_back() -> u64 {
    GIVEN.load(Ordering::Relaxed)
}

/// Called once, when the program starts. With `MIMALLOC_PURGE_DELAY` set (1000 = as mimalloc does it) all stays as that says.
pub fn start_keeper() {
    // SAFETY: plain calls into the allocator, allowed from any thread at any time
    if std::env::var_os("MIMALLOC_PURGE_DELAY").is_some() || unsafe { mi_option_get(PURGE_DELAY) } != USUAL_DELAY {
        return;
    }
    let made = std::thread::Builder::new().name("memory".into()).spawn(|| {
        // (an hour: never in passing. Set here, so that without this thread mimalloc goes on by itself)
        // SAFETY: as above
        unsafe {
            mi_autbot_on_purged(Some(gave_back));
            mi_option_set(PURGE_DELAY, 3_600_000);
        }
        SINCE.set(Some(0));
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            // (mimalloc does nothing for a thread that has never asked it for memory)
            drop(std::hint::black_box(vec![0u8; 64]));
            // SAFETY: as above
            unsafe { mi_collect(true) };
        }
    });
    if let Err(e) = made {
        log::warn!("memory goes back to the system in passing: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The options are known by number only: a new version of mimalloc may count them differently.
    #[test]
    fn the_allocator_still_has_its_purge_delay_at_this_number() {
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_none() {
            // SAFETY: a plain call into the allocator
            assert_eq!(unsafe { mi_option_get(PURGE_DELAY) }, USUAL_DELAY);
        }
    }

    /// The engine must be built with its own mimalloc, and that must tell of each piece.
    #[test]
    fn memory_goes_back_in_small_pieces() {
        static MOST: AtomicU64 = AtomicU64::new(0);
        extern "C" fn told(bytes: usize) {
            MOST.fetch_max(bytes as u64, Ordering::Relaxed);
            gave_back(bytes);
        }
        let before = given_back();
        // SAFETY: plain calls into the allocator
        unsafe { mi_autbot_on_purged(Some(told)) };
        // (only one thread at a time may hand memory back and mimalloc sends the others away: beside other busy tests twenty
        // tries in a row went by with nothing, so it goes by the clock)
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 60 {
            drop(std::hint::black_box((0..8).map(|_| vec![1u8; 24 << 20]).collect::<Vec<_>>()));
            // SAFETY: as above
            unsafe { mi_collect(true) };
            if given_back() - before >= 64 << 20 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // SAFETY: as above
        unsafe { mi_autbot_on_purged(None) };
        assert!(given_back() - before >= 64 << 20, "only {} bytes went back", given_back() - before);
        assert!(MOST.load(Ordering::Relaxed) <= AT_ONCE as u64, "{} bytes in one piece", MOST.load(Ordering::Relaxed));
    }
}
