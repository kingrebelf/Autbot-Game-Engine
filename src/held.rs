//! What held a frame up: was its thread working, or waiting? A long frame whose thread worked all the time has too much
//! to do; one whose thread hardly ran was kept waiting by a lock, the system or other programs, and the timer that shows
//! the long time is then only where it happened to stand. For benchmarks (`AUTBOT_BENCH_CSV`, "slow frame" lines).

/// Readings at one moment: of the calling thread, and of the whole program.
#[derive(Clone, Copy, Debug)]
pub struct Meter {
    at: std::time::Instant,
    /// clock ticks of the processor by now, and those this thread ran for (Windows); nanoseconds elsewhere
    ticks: u64,
    ran: u64,
    /// times the program touched memory the system had not (or no longer) given it
    faults: u64,
    /// memory in bytes that the program holds
    memory: u64,
    /// and what its allocator has given back so far (memory.rs)
    given: u64,
}

/// What happened between two readings.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub wall_ms: f32,
    /// how much of it the thread was running
    pub ran_ms: f32,
    pub faults: u64,
    pub memory_mb: f32,
    /// how much the allocator gave back meanwhile, on its own thread
    pub given_mb: f32,
}

impl Meter {
    pub fn now() -> Self {
        let (ticks, ran, faults, memory) = read();
        Self { at: std::time::Instant::now(), ticks, ran, faults, memory, given: crate::memory::given_back() }
    }

    pub fn since(&self) -> Held {
        let n = Self::now();
        let wall_ms = (n.at - self.at).as_secs_f32() * 1000.0;
        let share = n.ran.saturating_sub(self.ran) as f64 / n.ticks.saturating_sub(self.ticks).max(1) as f64;
        Held { wall_ms, ran_ms: wall_ms * share.min(1.0) as f32, faults: n.faults.saturating_sub(self.faults), memory_mb: (n.memory as f64 / 1048576.0 - self.memory as f64 / 1048576.0) as f32, given_mb: n.given.saturating_sub(self.given) as f32 / 1048576.0 }
    }
}

impl Held {
    pub const COLUMNS: &'static str = "frame thread ms,frame thread ran ms,page faults,memory change MB,given back MB";
    pub fn cells(&self) -> String {
        format!("{:.3},{:.3},{},{:.2},{:.2}", self.wall_ms, self.ran_ms, self.faults, self.memory_mb, self.given_mb)
    }
    pub fn words(&self) -> String {
        format!("its thread ran {:.1} of {:.1} ms, {} page faults, memory {:+.1} MB ({:.1} given back)", self.ran_ms, self.wall_ms, self.faults, self.memory_mb, self.given_mb)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn read() -> (u64, u64, u64, u64) {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        page_faults: u32,
        /// peak and present working set, four pool quotas, committed memory, its peak
        rest: [usize; 8],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetCurrentProcess() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let (mut ran, mut c) = (0, Counters { size, ..Default::default() });
    // SAFETY: both pseudo handles are always valid, and the system writes only to the two variables it is given
    unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size);
        QueryThreadCycleTime(GetCurrentThread(), &mut ran);
        (std::arch::x86_64::_rdtsc(), ran, c.page_faults as u64, c.rest[6] as u64)
    }
}

#[cfg(target_os = "linux")]
fn read() -> (u64, u64, u64, u64) {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, t: *mut [i64; 2]) -> i32;
    }
    let clock = |id| {
        let mut t = [0i64; 2];
        // SAFETY: writes one timespec (two 64-bit numbers on the 64-bit systems the engine runs on)
        unsafe { clock_gettime(id, &mut t) };
        t[0] as u64 * 1_000_000_000 + t[1] as u64
    };
    // (the file first, so that the clocks are read right before the wall clock of `Meter::now`: a thread taken off its core
    // in between would seem to have run longer than it did)
    // (the numbers after the name in brackets: small and large page faults are the 8th and 10th, the pages held the 22nd)
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let n: Vec<u64> = stat.rsplit(')').next().unwrap_or("").split_whitespace().map(|x| x.parse().unwrap_or(0)).collect();
    let get = |i: usize| n.get(i).copied().unwrap_or(0);
    (clock(1), clock(3), get(7) + get(9), get(21) * 4096)
}

#[cfg(not(any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
fn read() -> (u64, u64, u64, u64) {
    (0, 0, 0, 0)
}

#[cfg(all(test, any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
mod tests {
    use super::*;

    #[test]
    fn a_thread_that_waits_is_told_from_one_that_works() {
        let m = Meter::now();
        std::thread::sleep(std::time::Duration::from_millis(60));
        let h = m.since();
        assert!(h.wall_ms > 55.0 && h.ran_ms < 0.3 * h.wall_ms, "asleep: {h:?}");
        // (work until the thread has run for 60 ms: a busy machine may take it off its core meanwhile)
        // (one reading ends the loop and is the one judged: a second could come out a little lower, since it is a share of
        // the wall clock, and the thread may lose its core between the two clocks)
        let (m, mut x) = (Meter::now(), 1u64);
        let mut h = m.since();
        while h.ran_ms < 60.0 && h.wall_ms < 20_000.0 {
            for i in 0..100_000u64 {
                x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(i));
            }
            h = m.since();
        }
        assert!(h.ran_ms >= 60.0, "at work: {h:?}");
        // 64 MB touched for the first time. The readings are of the whole program: the tests that run beside this one may
        // give memory back at the same moment, and the allocator may hand out memory the program holds already for a part
        // of it (half of every piece, in one run on Windows). So look several times, keeping the memory, and add up what came.
        let (mut kept, mut seen) = (vec![], vec![]);
        let new = |seen: &[Held]| seen.iter().any(|h| h.faults > 0) && seen.iter().map(|h| h.memory_mb.max(0.0)).sum::<f32>() > 32.0;
        while kept.len() < 8 && !new(&seen) {
            let m = Meter::now();
            kept.push(std::hint::black_box(vec![1u8; 64 << 20]));
            seen.push(m.since());
        }
        assert!(new(&seen), "new memory: {seen:?}");
    }
}
