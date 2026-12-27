//! When the graphics card is lost: say so with what is known, and end.
//!
//! The driver takes the card away from a program after a driver update, a reset (Windows resets a card that has worked
//! on one thing for two seconds), a fault, or when video memory runs out. Nothing can be drawn after that, and taking
//! the renderer apart is not safe either: a call into the driver may never come back. An engine that tried hung for 40
//! minutes, its last words a panic about "Parent device is lost". So the process ends without cleaning up: at once where
//! a panic says that a call has failed, else after [`GRACE`], which leaves the window time to close by itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the engine may take to end by itself.
const GRACE: Duration = Duration::from_secs(10);

static LOST: AtomicBool = AtomicBool::new(false);
/// What there is to say, with the card's own figures once `nvidia-smi` has answered.
static WORDS: Mutex<String> = Mutex::new(String::new());
static ASKED: AtomicBool = AtomicBool::new(false);

/// What the engine drew last, kept for the report.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Scene {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub hour: f32,
}

struct Seen {
    now: Scene,
    at: Instant,
    frame: u64,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// Told once a frame.
pub fn drawing(now: Scene) {
    if let Ok(mut s) = SEEN.try_lock() {
        let frame = s.as_ref().map_or(0, |s| s.frame + 1);
        *s = Some(Seen { now, at: Instant::now(), frame });
    }
}

pub fn lost() -> bool {
    LOST.load(Ordering::SeqCst)
}

/// For the person at the screen.
pub fn words() -> String {
    WORDS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Does this panic tell of a lost card? (The library's own words, for a thread that finds out before the callback ran.)
pub fn tells_of_it(panic: &str) -> bool {
    lost() || panic.contains("device is lost") || panic.contains("Device is lost")
}

fn say(reason: &str, scene: Option<(Scene, f32, u64)>) -> String {
    let cause = if reason.to_lowercase().contains("out of memory") {
        "The graphics card ran out of video memory. Close other programs that use the card, or choose a lower preset (--preset medium)."
    } else {
        "The graphics card stopped answering or was reset. Usual causes: a driver update, another program that keeps the card busy, or an unstable card. Start the engine again; if it comes back, update the graphics driver."
    };
    let mut s = format!("The graphics card was lost: {reason}\n{cause}");
    if let Some((v, ago, frame)) = scene {
        let [x, y, z] = v.eye;
        s += &format!(
            "\nLast frame: number {frame}, {ago:.1} s before, eye at x {x:.1}, y {y:.1}, z {z:.1}, yaw {:.0}, {:.1} h.",
            v.yaw, v.hour
        );
    }
    s
}

/// Called by the graphics library, with locks of its own held: nothing here may touch the device or take long.
pub fn note(reason: &str) {
    if LOST.swap(true, Ordering::SeqCst) {
        return;
    }
    let scene = SEEN.try_lock().ok().and_then(|s| s.as_ref().map(|s| (s.now, s.at.elapsed().as_secs_f32(), s.frame)));
    let text = say(reason, scene);
    log::error!("{text}");
    *WORDS.lock().unwrap_or_else(|e| e.into_inner()) = text;
    write_report();
    let _ = std::thread::Builder::new().name("card figures".into()).spawn(|| {
        if let Some(f) = card_figures() {
            log::error!("{f}");
            let mut w = WORDS.lock().unwrap_or_else(|e| e.into_inner());
            w.push('\n');
            w.push_str(&f);
        }
        write_report();
        ASKED.store(true, Ordering::SeqCst);
    });
    let _ = std::thread::Builder::new().name("card lost".into()).spawn(|| {
        std::thread::sleep(GRACE);
        eprintln!("\nerror: the engine did not end by itself after the graphics card was lost: ended here.");
        leave_now(1);
    });
}

/// End after a panic that tells of a lost card.
pub fn leave_after_panic(panic: &str) -> ! {
    note(panic);
    // (the figures take a moment, and are worth it: they tell a full card from a reset one)
    let t = Instant::now();
    while !ASKED.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("\nerror: {}\nDetails were written to autbot_crash.log.", words());
    leave_now(1)
}

fn write_report() {
    let text = format!("Autbot Engine {}\n\n{}\n\ncommand line: {}\n", crate::engine::VERSION, words(), std::env::args().collect::<Vec<_>>().join(" "));
    let _ = std::fs::write("autbot_crash.log", text);
}

/// What an NVIDIA card says of itself now: a full card and a busy one look the same from inside the engine.
fn card_figures() -> Option<String> {
    let mut c = std::process::Command::new("nvidia-smi");
    c.args(["--query-gpu=name,driver_version,memory.used,memory.total,utilization.gpu", "--format=csv,noheader"]);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let out = c.stdin(std::process::Stdio::null()).output().ok().filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    (!lines.is_empty()).then(|| format!("Cards just after (name, driver, memory used, memory, load): {}", lines.join("; ")))
}

/// End the process without unloading anything: the driver's own farewell may wait for the lost card for ever.
pub fn leave_now(code: i32) -> ! {
    use std::io::Write;
    static ONE: OnceLock<()> = OnceLock::new();
    if ONE.set(()).is_err() {
        // (another thread is on its way out already)
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    let _ = std::io::stderr().flush();
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn TerminateProcess(process: isize, code: u32) -> i32;
        }
        // SAFETY: the pseudo handle of this process is always valid
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn _exit(code: i32) -> !;
        }
        // SAFETY: ends the process at once, whatever the other threads do
        unsafe { _exit(code) }
    }
    #[allow(unreachable_code)]
    std::process::abort()
}

/// `AUTBOT_TEST_CARD_LOST=panic` or `hang`: what happens when the card goes, without losing one (tests/cli.rs).
pub fn rehearse() {
    match std::env::var("AUTBOT_TEST_CARD_LOST").as_deref() {
        Ok("panic") => panic!("wgpu error: Parent device is lost"),
        Ok("hang") => {
            note("Device is lost");
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_card_and_a_reset_one_are_told_apart() {
        let v = Scene { eye: [300.0, 1.7, 2755.0], yaw: 180.0, hour: 13.0 };
        let full = say("Out of memory", Some((v, 0.5, 7)));
        assert!(full.contains("video memory") && full.contains("z 2755.0") && full.contains("number 7"), "{full}");
        let reset = say("Device is lost", None);
        assert!(!reset.contains("video memory") && !reset.contains("Last frame"), "{reset}");
    }

    #[test]
    fn the_librarys_words_are_known() {
        assert!(tells_of_it("wgpu error: Validation Error\n\nCaused by:\n  Parent device is lost\n"));
        assert!(!tells_of_it("index out of bounds: the len is 3 but the index is 7"));
    }
}
