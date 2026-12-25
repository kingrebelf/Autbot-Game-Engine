//! Giving memory back to the system without holding up a frame.
//!
//! mimalloc keeps freed memory for a second and then hands all of it back at once, on whichever thread next needs a
//! fresh page of memory: usually the frame's. After a city has loaded that is gigabytes, and one frame about a second
//! later took 70 to 100 ms, wherever it happened to be. So nobody hands memory back in passing any more; a thread of its
//! own does it every few seconds.

use std::ffi::c_long;

/// `mi_option_purge_delay` in mimalloc.h: milliseconds until freed memory goes back.
const PURGE_DELAY: i32 = 15;
/// What mimalloc uses by itself (version 3).
const USUAL_DELAY: c_long = 1000;

unsafe extern "C" {
    fn mi_option_get(option: i32) -> c_long;
    fn mi_option_set(option: i32, value: c_long);
    fn mi_collect(force: bool);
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
        unsafe { mi_option_set(PURGE_DELAY, 3_600_000) };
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
}
