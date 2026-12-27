//! What keeps one bad file, tool call or subsystem from taking the whole engine down: panics caught at the
//! boundaries (tools, the parts of a frame, file importers), files written so a crash or a full disk never
//! leaves half of one, and the rules for names and paths that come from outside.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

thread_local! {
    /// How many `guard`s are open on this thread: the panic hook then reports a recovered fault, not the end.
    static GUARDED: Cell<u32> = const { Cell::new(0) };
}

/// One test at a time may have a GPU device open: hold what this returns while the device lives. (A dozen devices of
/// one process made and dropped side by side by the test threads ended the test program inside NVIDIA's driver, or
/// left a test spinning in it. The engine itself only ever has one.)
#[cfg(test)]
pub fn gpu_test() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The wgpu instance of all tests, never dropped. Each instance loads the graphics drivers and its end unloads them, up
/// to fifty times over in one run of the tests. The likely cause of an access violation on Windows, which came twice
/// with only such a test left to run. The engine makes one instance and keeps it.
#[cfg(test)]
pub fn gpu_instance() -> wgpu::Instance {
    static ONE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
    ONE.get_or_init(|| wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())).clone()
}

/// True while a panic on this thread would be caught by `guard`.
pub fn guarded() -> bool {
    GUARDED.with(|g| g.get() > 0)
}

/// Run `f`; a panic inside becomes an `Err` with its message. (A stack overflow or a failed allocation still ends
/// the process: parsers need their own depth and size limits.)
pub fn guard<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, String> {
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            GUARDED.with(|g| g.set(g.get() - 1));
        }
    }
    GUARDED.with(|g| g.set(g.get() + 1));
    let _open = Open;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| {
        let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown fault".into());
        format!("internal error in {what}: {msg}")
    })
}

/// `guard` for work that already returns a `Result` with a printable error.
pub fn guard_result<T, E: std::fmt::Display>(what: &str, f: impl FnOnce() -> Result<T, E>) -> Result<T, String> {
    guard(what, f)?.map_err(|e| e.to_string())
}

/// This thread steps back for the frame: called first by every thread that makes things nobody waits for in that instant
/// (plants, towns, people, textures, routes). With all cores busy, the system otherwise gave them the same share as the
/// frame's own threads, and frames took 30 to 80 ms while a city's people were being made. When a core is idle it
/// changes nothing. (macOS has no mild step of this kind: nothing is done there.)
pub fn step_back() {
    // (on Linux a thread passes its priority on to those it starts: the frame's threads have to be there before)
    crate::engine::frame_pool();
    #[cfg(windows)]
    set_priority(-1); // THREAD_PRIORITY_BELOW_NORMAL
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn getpriority(which: i32, who: u32) -> i32;
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // (never upwards, which root could do: a program started with `nice 10` stays at 10)
        // SAFETY: plain system calls; on Linux "process 0" is the calling thread alone
        unsafe { setpriority(0, 0, getpriority(0, 0).max(5)) };
    }
}

/// This thread is one the frame waits for (the main thread and the frame's workers). A step of the frame is over when the
/// last of its threads is done, so with other programs busy on every core, one thread that waited its turn held the frame
/// up by 20 to 50 ms. (Windows only: elsewhere a program may not raise itself.)
pub fn step_forward() {
    #[cfg(windows)]
    set_priority(1); // THREAD_PRIORITY_ABOVE_NORMAL
}

#[cfg(windows)]
fn set_priority(priority: i32) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    // SAFETY: the pseudo handle of the calling thread is always valid
    unsafe { SetThreadPriority(GetCurrentThread(), priority) };
}

/// Where the engine keeps what takes long to make (compiled shaders, textures, planets): `cache/` in the folder of the
/// game, or where `AUTBOT_CACHE_DIR` says.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("AUTBOT_CACHE_DIR") {
        return Some(PathBuf::from(d));
    }
    Some(game_folder(&std::env::current_exe().ok()?)?.join("cache"))
}

/// The folder of the game that this executable belongs to: the nearest one above it with `scenes/` in it (as `main.rs`
/// finds it), else its own. An engine built in `target/release` and its copy in the game's folder so share one cache: with
/// one each, warming one up after an update left the other cold, and that was the one the launcher starts.
fn game_folder(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().skip(1).take(4).find(|d| d.join("scenes").is_dir()).or(exe.parent()).map(Path::to_path_buf)
}

static HURRY: AtomicBool = AtomicBool::new(false);

/// Is the world being loaded behind the splash (see [`hurry`])?
pub fn hurried() -> bool {
    HURRY.load(Ordering::Relaxed)
}

/// The world is being loaded and nobody plays yet (`on`), or play begins. The threads that step back for the frame have
/// no frame to step back for while loading, and with another program busy on every core (a build, a video export) they
/// hardly got a turn: loading seemed to hang. Until play begins they take their equal share. (Windows only: elsewhere
/// a program may not raise itself.)
pub fn hurry(on: bool) {
    if HURRY.swap(on, Ordering::Relaxed) == on {
        return;
    }
    #[cfg(windows)]
    {
        let pace = move |_: rayon::BroadcastContext| set_priority(if on { 0 } else { -1 });
        rayon::spawn_broadcast(pace);
        crate::engine::side_pool().spawn_broadcast(pace);
    }
}

/// Windows shows a window that has not answered for five seconds as a white copy marked "not responding", also when
/// its picture goes on moving: loading is such a case (see `splash::Curtain`). Off for this process.
pub fn no_ghost_window() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn DisableProcessWindowsGhosting();
        }
        // SAFETY: takes nothing, returns nothing, may be called at any time
        unsafe { DisableProcessWindowsGhosting() };
    }
}

/// Rayon's shared pool, made before the engine first uses it so that its threads step back for the frame.
pub fn start_shared_pool() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Err(e) = rayon::ThreadPoolBuilder::new().start_handler(|_| step_back()).build_global() {
            log::warn!("the shared thread pool was already there: {e}");
        }
    });
}

/// Work for later, on a few threads of its own. Not on rayon's: a frame that uses rayon waits for whatever its threads
/// are in the middle of, so a long job there is a stutter here.
pub fn later(what: &'static str, job: impl FnOnce() + Send + 'static) {
    type Job = (&'static str, Box<dyn FnOnce() + Send>);
    static JOBS: std::sync::OnceLock<crossbeam_channel::Sender<Job>> = std::sync::OnceLock::new();
    let tx = JOBS.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded::<Job>();
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get() / 4).clamp(1, 4) {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name("later".into()).spawn(move || {
                step_back();
                for (what, job) in rx {
                    if let Err(e) = guard(what, job) {
                        log::error!("{e}");
                    }
                }
            });
        }
        tx
    });
    let _ = tx.send((what, Box::new(job)));
}

/// Faults of the parts of a frame (see `Engine::guarded`).
#[derive(Default)]
pub struct Faults {
    counts: std::collections::BTreeMap<&'static str, (u32, String)>,
    /// an emergency save was tried
    pub saved: bool,
}

/// A part of the frame that fails this often is switched off until the world is loaded again.
pub const MAX_FAULTS: u32 = 5;

impl Faults {
    pub fn off(&self, part: &str) -> bool {
        self.counts.get(part).is_some_and(|c| c.0 >= MAX_FAULTS)
    }
    /// Count a fault; true when the part has just been switched off.
    pub fn add(&mut self, part: &'static str, msg: String) -> bool {
        let c = self.counts.entry(part).or_default();
        c.0 += 1;
        c.1 = msg;
        c.0 == MAX_FAULTS
    }
    /// A new world: give every part another chance.
    pub fn reset(&mut self) {
        self.counts.clear();
        self.saved = false;
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::Value::Object(self.counts.iter().map(|(k, (n, m))| (k.to_string(), serde_json::json!({"faults": n, "last": m, "off": *n >= MAX_FAULTS}))).collect())
    }
}

/// Write a file so that it is either the old one or the whole new one: a temporary file of this process beside
/// it, flushed to the disk, then renamed over it.
pub fn write_atomic(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    use std::io::Write;
    static N: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
    }
    let mut name = path.file_name().ok_or_else(|| format!("{} is not a file name", path.display()))?.to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(name);
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes.as_ref())?;
        f.sync_all()
    });
    let done = written.and_then(|_| {
        // (on Windows a virus scanner or a reader may hold the old file for a moment)
        let mut r = std::fs::rename(&tmp, path);
        for ms in [10, 40, 150] {
            if r.is_ok() || !cfg!(windows) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(ms));
            r = std::fs::rename(&tmp, path);
        }
        r
    });
    done.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot write {}: {e}", path.display())
    })
}

/// A path that reaches another machine. Windows takes any mix of two slashes for one (`\\host`, `//host`, `/\host`).
pub fn is_network_path(p: &str) -> bool {
    let mut c = p.trim_start().chars();
    let slash = |c: Option<char>| matches!(c, Some('/' | '\\'));
    slash(c.next()) && slash(c.next())
}

/// Names Windows keeps for devices, with or without an extension: a file called `nul.json` is the null device there.
pub fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
        || (stem.chars().count() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.chars().last().is_some_and(|c| c.is_ascii_digit() && c != '0'))
}

/// A name about to become a file name: refused when Windows keeps it for a device.
pub fn check_not_reserved(name: &str) -> Result<(), String> {
    if reserved_name(name) { Err(format!("the name '{name}' is reserved by Windows (con, prn, aux, nul, com1, lpt1...); choose another")) } else { Ok(()) }
}

/// Run a program to its end and collect what it prints, stopping it when it takes longer than `limit`.
pub fn output_within(cmd: &mut std::process::Command, limit: std::time::Duration) -> Result<std::process::Output, String> {
    use std::process::Stdio;
    fn drain(r: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = vec![];
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut b);
            }
            b
        })
    }
    let mut c = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let (out, err) = (drain(c.stdout.take()), drain(c.stderr.take()));
    let end = std::time::Instant::now() + limit;
    loop {
        match c.try_wait() {
            Ok(Some(status)) => return Ok(std::process::Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() }),
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(50)),
            r => {
                // (its output is not waited for: a program it started may hold the pipe open)
                let _ = c.kill();
                let _ = c.wait();
                return Err(r.err().map_or_else(|| format!("it did not finish within {} s and was stopped", limit.as_secs()), |e| e.to_string()));
            }
        }
    }
}

/// A title as a file name on every system: characters Windows refuses become spaces, no dots or spaces at the end.
pub fn file_name_of(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_control() || "<>:\"/\\|?*%&^".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.trim_end_matches(['.', ' ']).trim_start_matches('.').chars().take(100).collect();
    if s.is_empty() { "Game".into() } else if reserved_name(&s) { format!("{s} Game") } else { s }
}

/// Nodes a glTF scene may visit (a file whose nodes share children over and over grows without end).
const MAX_GLTF_VISITS: usize = 500_000;

/// The node hierarchy can be walked: no cycles, no more than 64 levels, not endless.
pub fn check_gltf_nodes(doc: &gltf::Document) -> Result<(), String> {
    let kids: Vec<Vec<usize>> = doc.nodes().map(|n| n.children().map(|c| c.index()).collect()).collect();
    let mut stack: Vec<(usize, u32)> = doc.scenes().flat_map(|s| s.nodes().map(|n| (n.index(), 0)).collect::<Vec<_>>()).collect();
    if stack.is_empty() {
        stack = (0..kids.len()).map(|i| (i, 0)).collect();
    }
    let mut visits = 0;
    while let Some((i, depth)) = stack.pop() {
        visits += 1;
        if depth > 64 {
            return Err("node hierarchy is deeper than 64 levels or has a cycle".into());
        }
        if visits > MAX_GLTF_VISITS {
            return Err("node hierarchy has too many nodes".into());
        }
        stack.extend(kids[i].iter().map(|&c| (c, depth + 1)));
    }
    Ok(())
}

/// The files a glTF names must be beside it, not on another machine.
fn check_gltf_uris(path: &Path) -> Result<(), String> {
    let g = gltf::Gltf::open(path).map_err(|e| e.to_string())?;
    let bufs = g.buffers().filter_map(|b| match b.source() {
        gltf::buffer::Source::Uri(u) => Some(u.to_string()),
        _ => None,
    });
    let imgs = g.images().filter_map(|i| match i.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri.to_string()),
        _ => None,
    });
    for u in bufs.chain(imgs).filter(|u| !u.starts_with("data:")) {
        if is_network_path(&u) || is_network_path(&crate::assets::geom::percent_decode(&u)) || u.to_ascii_lowercase().starts_with("file:") {
            return Err(format!("it names a file outside its folder: {u}"));
        }
    }
    check_gltf_nodes(&g.document)
}

/// Zero every NaN and infinity in the float accessors: one of them in a position, a key or a weight would spread
/// into bounds, poses and physics.
fn clean_floats(doc: &gltf::Document, buffers: &mut [gltf::buffer::Data]) {
    for a in doc.accessors().filter(|a| a.data_type() == gltf::accessor::DataType::F32) {
        let Some(v) = a.view() else { continue };
        let Some(b) = buffers.get_mut(v.buffer().index()) else { continue };
        let (n, stride) = (a.dimensions().multiplicity(), v.stride().unwrap_or(a.size()));
        for i in 0..a.count() {
            let at = v.offset().saturating_add(a.offset()).saturating_add(i.saturating_mul(stride));
            let Some(bytes) = b.0.get_mut(at..at.saturating_add(n * 4)) else { break };
            for f in bytes.chunks_exact_mut(4) {
                // (exponent all ones: NaN or infinity)
                if f[3] & 0x7f == 0x7f && f[2] & 0x80 != 0 {
                    f.fill(0);
                }
            }
        }
    }
}

pub type GltfImport = (gltf::Document, Vec<gltf::buffer::Data>, Vec<gltf::image::Data>);

/// `gltf::import` for files from anywhere: the crate panics on several kinds of damaged file, this returns an error.
pub fn import_gltf(path: impl AsRef<Path>) -> Result<GltfImport, String> {
    let p: PathBuf = path.as_ref().into();
    guard_result("the glTF importer", || {
        check_gltf_uris(&p)?;
        let mut r = gltf::import(&p).map_err(|e| e.to_string())?;
        clean_floats(&r.0, &mut r.1);
        Ok::<_, String>(r)
    })
    .map_err(|e| format!("cannot read {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_has_one_cache_folder() {
        let game = std::env::temp_dir().join(format!("autbot_cache_{}", std::process::id()));
        std::fs::create_dir_all(game.join("scenes")).unwrap();
        assert_eq!(game_folder(&game.join("target/release/autbot")), Some(game.clone()));
        assert_eq!(game_folder(&game.join("autbot")), Some(game.clone()));
        std::fs::remove_dir_all(&game).unwrap();
        assert_eq!(game_folder(&game.join("bin/autbot")), Some(game.join("bin")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn threads_that_make_things_step_back_and_the_frame_does_not() {
        // (the nice value of the calling thread is field 19 of its stat line; the name in brackets may hold spaces)
        fn nice() -> i32 {
            let s = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
            s[s.rfind(')').unwrap() + 2..].split(' ').nth(16).unwrap().parse().unwrap()
        }
        let own = nice();
        let lowered = std::thread::spawn(|| {
            step_back();
            nice()
        });
        // (never upwards: a test run started with `nice` stays where it is)
        assert_eq!(lowered.join().unwrap(), own.max(5));
        assert_eq!(crate::engine::side_pool().install(nice), own.max(5));
        assert_eq!(crate::engine::frame_pool().install(nice), own, "the frame's threads keep their share");
        assert_eq!(nice(), own);
    }

    #[test]
    fn a_panic_becomes_an_error() {
        assert_eq!(guard("a test", || 3), Ok(3));
        let e = guard("a test", || -> i32 { panic!("boom {}", 7) }).unwrap_err();
        assert_eq!(e, "internal error in a test: boom 7");
        assert!(!guarded(), "the guard closes after a panic");
        let v: Vec<i32> = vec![];
        assert!(guard("a test", || v[std::hint::black_box(3)]).is_err());
        assert_eq!(guard_result("x", || Err::<(), _>("no")), Err("no".to_string()));
    }

    #[test]
    fn atomic_writes_replace_and_leave_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("autbot-robust-{}", std::process::id()));
        let f = dir.join("sub/a.json");
        write_atomic(&f, "one").unwrap();
        write_atomic(&f, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "two");
        // many writers at once: the file is always one whole version
        std::thread::scope(|s| {
            for i in 0..8 {
                let f = f.clone();
                s.spawn(move || write_atomic(&f, vec![b'0' + i; 50_000]).unwrap());
            }
        });
        let b = std::fs::read(&f).unwrap();
        assert!(b.len() == 50_000 && b.iter().all(|x| *x == b[0]));
        assert_eq!(std::fs::read_dir(dir.join("sub")).unwrap().count(), 1, "no temporary files stay");
        // a write that cannot work keeps the old file
        std::fs::create_dir_all(dir.join("taken")).unwrap();
        assert!(write_atomic(&dir.join("taken"), "x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_and_paths() {
        for p in ["\\\\host\\share", "//host/share", "/\\host\\share", "\\/host/share", "  //host"] {
            assert!(is_network_path(p), "{p}");
        }
        for p in ["a//b", "/usr/share", "C:\\x", "models/x.glb", "", "\\x"] {
            assert!(!is_network_path(p), "{p}");
        }
        for n in ["con", "NUL.json", "com1", "LPT9.txt", "aux "] {
            assert!(reserved_name(n), "{n}");
        }
        for n in ["console", "com", "com0", "com10", "null", "autosave"] {
            assert!(!reserved_name(n), "{n}");
        }
        assert_eq!(file_name_of("Zombie: Night"), "Zombie Night");
        assert_eq!(file_name_of("a/b\\c?*"), "a b c");
        assert_eq!(file_name_of("..."), "Game");
        assert_eq!(file_name_of("Con"), "Con Game");
        assert_eq!(file_name_of("Lost."), "Lost");
    }

    #[test]
    fn damaged_gltf_files_are_errors() {
        let dir = std::env::temp_dir().join(format!("autbot-badgltf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tri = r#""buffers":[{"byteLength":48,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAAAA"}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],"asset":{"version":"2.0"}"#;
        let acc = |ty: u32| format!(r#""accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},{{"bufferView":1,"componentType":{ty},"count":3,"type":"SCALAR"}}]"#);
        let mesh = r#""meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}]"#;
        let chain: Vec<String> = (0..60).map(|i| if i < 59 { format!(r#"{{"children":[{0},{0}]}}"#, i + 1) } else { "{\"mesh\":0}".into() }).collect();
        let cases = [
            ("float_indices", format!(r#"{{{tri},{},{mesh},"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#, acc(5126))),
            ("cycle", format!(r#"{{{tri},{},{mesh},"nodes":[{{"mesh":0,"children":[1]}},{{"children":[0]}}],"scenes":[{{"nodes":[0]}}]}}"#, acc(5125))),
            ("double_children", format!(r#"{{{tri},{},{mesh},"nodes":[{}],"scenes":[{{"nodes":[0]}}]}}"#, acc(5125), chain.join(","))),
            ("image_no_type", format!(r#"{{{tri},{},{mesh},"images":[{{"bufferView":0}}],"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#, acc(5125))),
            ("network", r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":4,"uri":"//host/share/a.bin"}]}"#.to_string()),
            ("odd_percent", r#"{"asset":{"version":"2.0"},"images":[{"uri":"%aé.png"}]}"#.to_string()),
            ("truncated", r#"{"asset":{"version"#.to_string()),
        ];
        for (name, text) in cases {
            let f = dir.join(format!("{name}.gltf"));
            std::fs::write(&f, text).unwrap();
            let p = f.to_str().unwrap();
            assert!(crate::scene::load_gltf(p).is_err(), "scene: {name}");
            assert!(crate::anim::load(p).is_err(), "anim: {name}");
            assert!(crate::assets::geom::load(&f).is_err(), "geom: {name}");
            // (the index reads only the JSON: it may accept some of these, but it must return)
            let _ = guard("index", || crate::assets::index::gltf_stats(&f)).unwrap();
        }
        let ok = dir.join("ok.gltf");
        std::fs::write(&ok, format!(r#"{{{tri},{},{mesh},"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}]}}"#, acc(5125))).unwrap();
        assert!(crate::scene::load_gltf(ok.to_str().unwrap()).is_ok(), "{:?}", crate::scene::load_gltf(ok.to_str().unwrap()).err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_program_that_hangs_is_stopped() {
        use std::process::Command;
        use std::time::{Duration, Instant};
        let o = output_within(Command::new("sh").args(["-c", "echo hi; echo no >&2; exit 3"]), Duration::from_secs(10)).unwrap();
        assert_eq!((o.status.code(), &o.stdout[..], &o.stderr[..]), (Some(3), &b"hi\n"[..], &b"no\n"[..]));
        let t = Instant::now();
        let e = output_within(Command::new("sleep").arg("30"), Duration::from_millis(200)).unwrap_err();
        assert!(e.contains("was stopped") && t.elapsed() < Duration::from_secs(5), "{e}");
        assert!(output_within(&mut Command::new("no-such-program-here"), Duration::from_secs(1)).is_err());
    }
}
