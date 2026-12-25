//! Games made with Autbot: a game folder described by `game.json`, how the
//! engine starts one, and `autbot package`, which turns it into a folder you can
//! hand to players.
//!
//! ```json
//! {
//!   "name": "Woodcutter",
//!   "version": "1.0.0",
//!   "start_scene": "scenes/start.json",
//!   "window_title": "Woodcutter",
//!   "preset": "high",
//!   "agent_api": false,
//!   "admin": false,
//!   "destruction": "survival",
//!   "actions": [{"name": "interact", "bindings": ["key:e", "pad:west"], "doc": "use"}]
//! }
//! ```
//!
//! A game starts with `autbot --game <folder>`, or by running the engine from a
//! folder that has `game.json` next to the executable (what a package is). The
//! working folder becomes the game folder, so scenes, sounds, meshes, saves and
//! the settings file all live with the game.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MANIFEST: &str = "game.json";
const MARKER: &str = ".autbot-package";
const LICENSE: &str = include_str!("../LICENSE");

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub bindings: Vec<String>,
    pub doc: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub start_scene: String,
    pub window_title: String,
    /// Quality preset on first start (the player's own choice wins after that).
    pub preset: Option<String>,
    /// Leave the agent API on in the shipped game (default false for packages).
    pub agent_api: bool,
    /// Allow admin console commands (fly, noclip, teleport) for players.
    pub admin: bool,
    /// Destruction profile (static, light, survival, sandbox, warfare, arcade).
    pub destruction: Option<String>,
    pub actions: Vec<Action>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            name: String::new(),
            version: "0.1.0".into(),
            description: String::new(),
            start_scene: "scenes/start.json".into(),
            window_title: String::new(),
            preset: None,
            agent_api: false,
            admin: false,
            destruction: None,
            actions: vec![],
        }
    }
}

impl Manifest {
    pub fn title(&self) -> &str {
        if self.window_title.is_empty() { &self.name } else { &self.window_title }
    }

    /// Check the manifest against its folder. Errors stop packaging; the strings are what is wrong.
    pub fn check(&self, dir: &Path) -> Result<(), String> {
        let mut errs = vec![];
        if self.name.trim().is_empty() {
            errs.push("name is empty".to_string());
        }
        if self.name.len() > 80 {
            errs.push("name is longer than 80 characters".to_string());
        }
        let scene = dir.join(&self.start_scene);
        if Path::new(&self.start_scene).is_absolute() || self.start_scene.contains("..") {
            errs.push(format!("start_scene must be a path inside the game folder (got '{}')", self.start_scene));
        } else {
            match std::fs::read_to_string(&scene) {
                Ok(t) => {
                    if serde_json::from_str::<Value>(&t).map(|v| !v.is_object()).unwrap_or(true) {
                        errs.push(format!("start_scene {} is not a JSON scene object", self.start_scene));
                    }
                }
                Err(_) => errs.push(format!("start_scene {} does not exist in {}", self.start_scene, dir.display())),
            }
        }
        if let Some(p) = &self.preset
            && !crate::settings::PRESETS.contains(&p.as_str()) && p != "auto" {
                errs.push(format!("preset '{p}' is not one of {}", crate::settings::PRESETS.join(", ")));
            }
        if let Some(d) = &self.destruction
            && !crate::destruction::PROFILES.contains(&d.as_str()) {
                errs.push(format!("destruction '{d}' is not one of {}", crate::destruction::PROFILES.join(", ")));
            }
        let mut probe = crate::input::InputMap::default();
        for a in &self.actions {
            if let Err(e) = probe.define(&a.name, &a.bindings, &a.doc) {
                errs.push(format!("action '{}': {e}", a.name));
            }
        }
        if errs.is_empty() { Ok(()) } else { Err(errs.join("; ")) }
    }
}

pub fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The game this engine is running, if any (set once at start-up).
static GAME: OnceLock<Manifest> = OnceLock::new();

pub fn current() -> Option<&'static Manifest> {
    GAME.get()
}

/// Window title: the game's, or the engine's.
pub fn window_title() -> String {
    current().map(|m| m.title().to_string()).unwrap_or_else(|| "Autbot Engine".into())
}

/// Find the game to run (`--game`, else `game.json` beside the executable), make its folder the
/// working folder and fill in the start-up options it decides. Returns a note for the log.
pub fn resolve(game: Option<&str>, o: &mut crate::Opts) -> Result<Option<String>, String> {
    let dir = match game {
        Some(g) => PathBuf::from(g),
        None => match std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            Some(d) if d.join(MANIFEST).is_file() => d,
            _ => return Ok(None),
        },
    };
    let m = read_manifest(&dir)?;
    m.check(&dir).map_err(|e| format!("game.json in {}: {e}", dir.display()))?;
    std::env::set_current_dir(&dir).map_err(|e| format!("cannot open the game folder {}: {e}", dir.display()))?;
    if o.scene.is_none() {
        o.scene = Some(m.start_scene.clone());
    }
    if o.preset.is_none() {
        o.preset = m.preset.clone();
    }
    // a shipped game keeps the agent API off unless game.json says otherwise (headless always has it)
    if !m.agent_api && !o.port_given && o.command == "play" {
        o.no_api = true;
    }
    let note = format!("{} {} ({})", m.name, m.version, dir.display());
    let _ = GAME.set(m);
    Ok(Some(note))
}

/// What the game sets on a fresh engine: admin, destruction profile, game actions.
pub fn apply(e: &mut crate::engine::Engine) {
    let Some(m) = current() else { return };
    e.admin = m.admin;
    if let Some(d) = &m.destruction
        && let Err(err) = e.exec(&format!("destroy {d}")) {
            e.console.print(format!("game.json destruction: {err}"));
        }
    for a in &m.actions {
        if let Err(err) = e.input_map.define(&a.name, &a.bindings, &a.doc) {
            e.console.print(format!("game.json action {}: {err}", a.name));
        }
    }
}

fn slug(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "game".into() } else { s }
}

/// Files and folders that belong to one player or one machine, never to a package. `top`: directly in the game folder.
fn skip(name: &str, top: bool) -> bool {
    let everywhere = matches!(name, ".git" | MARKER) || name.ends_with(".tmp");
    // (a game's own scenes/saves or models/cache stays)
    everywhere || (top && matches!(name, "saves" | "screenshots" | "builds" | "cache" | "target" | "autbot_settings.json" | "autbot_crash.log" | "autbot_faults.log"))
}

/// `p` inside `root`, with forward slashes.
fn relative(p: &Path, root: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Is this a path that stays inside the folder it is joined to?
fn inside(p: &str) -> bool {
    use std::path::Component::{CurDir, Normal};
    !p.is_empty() && !p.contains(':') && !crate::robust::is_network_path(p) && Path::new(p).components().all(|c| matches!(c, Normal(_) | CurDir))
}

/// Files that scenes and data name by path.
const NAMED_BY_PATH: &[&str] = &["glb", "gltf", "wav", "ogg", "png", "jpg", "jpeg", "dds", "rhai", "json"];
/// Folders whose files are named by their stem: `"harbour_intro"` is `cinematics/harbour_intro.json`.
const NAMED_BY_STEM: &[&str] = &["cinematics", "voices", "prefabs"];
/// Folders and files the engine reads by itself wherever it runs.
const ALWAYS_READ: &[&str] = &["missions", "gameplay", "rules/lifecycle.json", "rules/placement.json"];

/// What a game needs from a folder: the files named, directly or by one another, and the paths that are not there.
struct Needs<'a> {
    from: &'a Path,
    /// Every file that can be meant by its stem.
    stems: std::collections::HashMap<String, Vec<String>>,
    found: std::collections::BTreeSet<String>,
    missing: std::collections::BTreeSet<String>,
    queue: Vec<String>,
}

impl<'a> Needs<'a> {
    fn new(from: &'a Path) -> Self {
        let mut n = Needs { from, stems: Default::default(), found: Default::default(), missing: Default::default(), queue: vec![] };
        for d in NAMED_BY_STEM {
            for f in std::fs::read_dir(from.join(d)).into_iter().flatten().flatten().map(|f| f.path()) {
                if f.extension().is_some_and(|x| x == "json")
                    && let Some(s) = f.file_stem()
                {
                    n.stems.entry(s.to_string_lossy().into_owned()).or_default().push(relative(&f, from));
                }
            }
        }
        for a in ALWAYS_READ {
            let p = from.join(a);
            if p.is_file() {
                n.add(a);
            }
            for f in std::fs::read_dir(&p).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|x| x == "json")) {
                n.add(&relative(&f, from));
            }
        }
        n
    }

    fn add(&mut self, rel: &str) {
        if self.found.insert(rel.to_string()) {
            self.queue.push(rel.to_string());
        }
    }

    /// A string that may name a file. Only a `whole` value is reported when there is none: words in a script may
    /// be put together from parts, or be a file it writes.
    fn name(&mut self, s: &str, whole: bool) {
        if let Some(files) = self.stems.get(s).cloned() {
            files.iter().for_each(|f| self.add(f));
        }
        // the prop library's models: the ones a town has, or all of them where a town is planned while playing
        let prop = s.strip_prefix(crate::architect::props::MESH).map(|id| id.strip_suffix(crate::architect::props::indoor::INSIDE).unwrap_or(id)).filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        if prop.is_some() || matches!(s, "plan_settlement" | "plan_city") {
            for f in std::fs::read_dir(self.from.join("assets/props")).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.is_file()) {
                let stem = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                if stem == "index" || prop.is_none_or(|id| id == stem) {
                    self.add(&relative(&f, self.from));
                }
            }
            return;
        }
        let ext = s.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
        if s.len() > 400 || s.contains(['\n', '"', '*', '{']) || !NAMED_BY_PATH.contains(&ext.as_str()) {
            return;
        }
        let p = s.replace('\\', "/");
        let p = p.trim_start_matches("./");
        if inside(p) && self.from.join(p).is_file() {
            self.add(p);
        } else if whole && ext != "json" {
            self.missing.insert(s.to_string());
        }
    }

    /// Everything a script or other text puts between quotes.
    fn text(&mut self, t: &str) {
        for q in ['"', '`'] {
            // (every piece between two quotes, inside or outside: a stray quote cannot shift the rest)
            for w in t.split(q) {
                self.name(w, false);
            }
        }
    }

    fn json(&mut self, v: &Value) {
        match v {
            Value::String(s) if s.contains('\n') || s.contains('"') => self.text(s),
            Value::String(s) => self.name(s, true),
            Value::Array(a) => a.iter().for_each(|v| self.json(v)),
            Value::Object(o) => o.iter().for_each(|(k, v)| {
                self.name(k, false);
                // where a model came from is a note, not a file the game reads
                if k != "source" || v.as_str().is_some_and(|s| s.contains(['\n', '('])) {
                    self.json(v)
                }
            }),
            _ => {}
        }
    }

    fn file(&mut self, rel: &str) {
        let path = self.from.join(rel);
        let ext = rel.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "json" => {
                if let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
                    self.json(&v);
                }
            }
            "rhai" => {
                if let Ok(t) = std::fs::read_to_string(&path) {
                    self.text(&t);
                }
            }
            "gltf" | "glb" => {
                let doc = std::fs::read(&path).ok().and_then(|b| if ext == "glb" { crate::assets::geom::read_glb_container(&b).ok().map(|g| g.0) } else { serde_json::from_slice(&b).ok() });
                let dir = rel.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
                for u in doc.iter().flat_map(crate::assets::geom::external_uris) {
                    let f = format!("{dir}{}", crate::assets::geom::percent_decode(&u));
                    if inside(&f) && self.from.join(&f).is_file() {
                        self.add(&f);
                    } else {
                        self.missing.insert(f);
                    }
                }
                // the import's record: licence, simpler models and collision shapes
                let side = format!("{}.asset.json", rel.trim_end_matches(&format!(".{ext}")));
                if self.from.join(&side).is_file() {
                    self.add(&side);
                }
            }
            _ => {}
        }
    }

    fn finish(mut self) -> (Vec<String>, Vec<String>) {
        while let Some(f) = self.queue.pop() {
            self.file(&f);
        }
        (self.found.into_iter().collect(), self.missing.into_iter().collect())
    }
}

/// Files the game's scenes and data name that are not in its folder.
pub fn missing_files(dir: &Path, m: &Manifest) -> Vec<String> {
    let mut n = Needs::new(dir);
    n.add(&m.start_scene);
    for f in std::fs::read_dir(dir.join("scenes")).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|x| x == "json")) {
        n.add(&relative(&f, dir));
    }
    n.finish().1
}

fn copy_dir(from: &Path, to: &Path, files: &mut Vec<String>, root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if skip(&name, to == root) {
            continue;
        }
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(&name));
        if ft.is_dir() {
            copy_dir(&src, &dst, files, root)?;
        } else if ft.is_file() {
            std::fs::copy(&src, &dst).map_err(|e| format!("cannot copy {}: {e}", src.display()))?;
            files.push(relative(&dst, root));
        }
        // links are left out on purpose: a package must not reach outside itself
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = std::fs::metadata(p) {
        let mut perm = m.permissions();
        perm.set_mode(perm.mode() | 0o755);
        let _ = std::fs::set_permissions(p, perm);
    }
}
#[cfg(not(unix))]
fn make_executable(_: &Path) {}

/// Build a package: the engine executable, the game folder and launchers, in `out`.
/// `exe` is the engine binary to ship (default: this one); `target` is "windows", "linux" or "macos"
/// (default: this system), which decides the executable's name and the launchers.
pub fn package(game: &Path, out: &Path, exe: Option<&Path>, target: Option<&str>) -> Result<Value, String> {
    let m = read_manifest(game)?;
    m.check(game)?;
    let game_abs = std::fs::canonicalize(game).map_err(|e| format!("{}: {e}", game.display()))?;
    if out.exists() {
        let out_abs = std::fs::canonicalize(out).map_err(|e| e.to_string())?;
        if out_abs.starts_with(&game_abs) || game_abs.starts_with(&out_abs) {
            return Err("the output folder must not be inside the game folder (or the other way round)".into());
        }
        let empty = std::fs::read_dir(out).map(|mut d| d.next().is_none()).unwrap_or(true);
        if !empty && !out.join(MARKER).exists() {
            return Err(format!("{} is not empty and is not an earlier package; choose an empty or new folder", out.display()));
        }
    } else {
        let parent_abs = out.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| std::fs::canonicalize(p).unwrap_or(p.to_path_buf()));
        if parent_abs.is_some_and(|p| p.starts_with(&game_abs)) {
            return Err("the output folder must not be inside the game folder".into());
        }
    }
    let target = target.unwrap_or(std::env::consts::OS);
    let target = match target {
        "windows" | "linux" | "macos" => target,
        t => return Err(format!("target '{t}' must be windows, linux or macos")),
    };
    let exe_src = match exe {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe().map_err(|e| format!("cannot find the engine executable: {e}"))?,
    };
    if !exe_src.is_file() {
        return Err(format!("engine executable {} does not exist", exe_src.display()));
    }
    if exe.is_none() && target != std::env::consts::OS {
        return Err(format!("packaging for {target} needs that system's engine executable: pass --exe (from a release package)"));
    }
    // what the last package put here: whatever the game no longer has goes, the player's own files stay
    let old: Vec<String> = std::fs::read_to_string(out.join(MARKER)).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("file ")).filter(|f| inside(f)).map(String::from).collect();
    let mut files = vec![];
    copy_dir(game, out, &mut files, out)?;
    let name = slug(&m.name);
    let mut exe_name = if target == "windows" { format!("{name}.exe") } else { name.clone() };
    // a game called "Scenes" must not take the name of its scenes folder
    if game.join(&exe_name).exists() {
        exe_name = if target == "windows" { format!("{name}-game.exe") } else { format!("{name}-game") };
    }
    let exe_dst = out.join(&exe_name);
    std::fs::copy(&exe_src, &exe_dst).map_err(|e| format!("cannot copy the engine: {e}"))?;
    make_executable(&exe_dst);
    files.push(exe_name.clone());
    // launchers: the executable runs the game by itself; these just make it obvious and keep logs
    let title = crate::robust::file_name_of(m.title());
    let mut launchers = vec![];
    match target {
        "windows" => {
            let bat = format!("@echo off\r\ncd /d \"%~dp0\"\r\nstart \"\" \"%~dp0{exe_name}\" %*\r\n");
            let p = format!("Play {title}.bat");
            std::fs::write(out.join(&p), bat).map_err(|e| e.to_string())?;
            launchers.push(p);
        }
        _ => {
            let sh = format!("#!/bin/sh\ncd \"$(dirname \"$0\")\" && exec \"./{exe_name}\" \"$@\"\n");
            for p in ["play.sh".to_string(), if target == "macos" { format!("Play {title}.command") } else { String::new() }] {
                if p.is_empty() {
                    continue;
                }
                std::fs::write(out.join(&p), &sh).map_err(|e| e.to_string())?;
                make_executable(&out.join(&p));
                launchers.push(p);
            }
        }
    }
    files.extend(launchers.iter().cloned());
    std::fs::write(out.join("AUTBOT_LICENSE.txt"), LICENSE).map_err(|e| e.to_string())?;
    let readme = format!(
        "{title} {version}\n\n{desc}{desc_nl}How to play: run {run}.\nSaves and settings are kept in this folder (saves/, autbot_settings.json).\n\nMade with Autbot Engine {engine}. See AUTBOT_LICENSE.txt.\n",
        title = m.name,
        version = m.version,
        desc = m.description,
        desc_nl = if m.description.is_empty() { "" } else { "\n\n" },
        run = launchers.first().cloned().unwrap_or(exe_name.clone()),
        engine = crate::engine::VERSION
    );
    std::fs::write(out.join("README.txt"), readme).map_err(|e| e.to_string())?;
    files.push("AUTBOT_LICENSE.txt".into());
    files.push("README.txt".into());
    let now: std::collections::HashSet<&str> = files.iter().map(|f| f.as_str()).collect();
    let mut removed = 0;
    for f in old.iter().filter(|f| !now.contains(f.as_str())) {
        if std::fs::remove_file(out.join(f)).is_ok() {
            removed += 1;
            // and the folders that leaves empty (remove_dir refuses the others)
            for d in Path::new(f).ancestors().skip(1).filter(|d| !d.as_os_str().is_empty()) {
                if std::fs::remove_dir(out.join(d)).is_err() {
                    break;
                }
            }
        }
    }
    let list: String = files.iter().map(|f| format!("file {f}\n")).collect();
    std::fs::write(out.join(MARKER), format!("{}\n{}\n{list}", m.name.replace(['\r', '\n'], " "), crate::engine::VERSION)).map_err(|e| e.to_string())?;
    let missing = missing_files(game, &m);
    let bytes: u64 = files.iter().filter_map(|f| std::fs::metadata(out.join(f)).ok()).map(|m| m.len()).sum();
    Ok(json!({"game": m.name, "version": m.version, "target": target, "out": out.display().to_string(), "executable": exe_name, "launchers": launchers, "files": files.len(), "bytes": bytes, "removed": removed, "missing_files": missing}))
}

/// Make a game folder from what is in the engine now: game.json plus the current scene as the start scene.
pub fn create_game(e: &mut crate::engine::Engine, dir: &Path, name: &str, overwrite: bool) -> Result<Value, String> {
    let manifest_path = dir.join(MANIFEST);
    if manifest_path.exists() && !overwrite {
        return Err(format!("{} already exists (pass overwrite: true to replace it and the start scene)", manifest_path.display()));
    }
    std::fs::create_dir_all(dir.join("scenes")).map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    let m = Manifest { name: name.to_string(), destruction: Some(e.destroy.cfg.profile.clone()), actions: e.input_map.custom.iter().map(|(n, c)| Action { name: n.clone(), bindings: c.defaults.clone(), doc: c.doc.clone() }).collect(), ..Default::default() };
    let scene_path = dir.join(&m.start_scene);
    e.save_scene_file(&scene_path.display().to_string())?;
    let text = serde_json::to_string_pretty(&m).map_err(|err| err.to_string())?;
    crate::robust::write_atomic(&manifest_path, text)?;
    // the models, sounds, scripts and data the world uses come along, at the same paths
    let here = std::env::current_dir().map_err(|err| err.to_string())?;
    let mut needs = Needs::new(&here);
    if let Some(v) = std::fs::read(&scene_path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        needs.json(&v);
    }
    let (found, missing) = needs.finish();
    let mut copied = 0;
    for f in &found {
        let to = dir.join(f);
        if to.exists() && (!overwrite || matches!((std::fs::canonicalize(&to), std::fs::canonicalize(here.join(f))), (Ok(a), Ok(b)) if a == b)) {
            continue;
        }
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(|err| format!("cannot create {}: {err}", p.display()))?;
        }
        std::fs::copy(here.join(f), &to).map_err(|err| format!("cannot copy {f}: {err}"))?;
        copied += 1;
    }
    Ok(json!({"game": dir.display().to_string(), "manifest": manifest_path.display().to_string(), "start_scene": scene_path.display().to_string(), "actions": m.actions.len(), "files_copied": copied, "missing_files": missing}))
}

// ------------------------------------------------------------------ tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, string, Tool};
    vec![
        Tool::new("create_game", "games", "Make a game folder from the world as it is now: game.json (name, start scene, destruction profile, game actions) and scenes/start.json, plus the files the world uses (models with their textures, sounds, scripts, prefabs, cutscenes, voices, missions and gameplay data), at the same paths. missing_files lists what the scene names but was not found. Edit game.json to set the window title, preset, admin and whether the agent API stays on.")
            .param(string("dir", "Folder for the game (created).").req())
            .param(string("name", "The game's name.").req())
            .param(boolean("overwrite", "Replace an existing game.json and start scene."))
            .returns("{game, manifest, start_scene, actions, files_copied, missing_files}")
            .run(|e, p| {
                let dir = crate::agent::check_path(p["dir"].as_str().unwrap_or(""), None)?;
                create_game(e, &dir, p["name"].as_str().unwrap_or(""), p["overwrite"].as_bool().unwrap_or(false))
            }),
        Tool::new("check_game", "games", "Check a game folder's game.json: required fields, that the start scene exists and parses, preset, destruction profile and action bindings. missing_files lists models, sounds and scripts that its scenes and data name but the folder does not have.")
            .param(string("dir", "The game folder.").req())
            .returns("{ok, manifest, problems, missing_files}")
            .run(|_, p| {
                let dir = crate::agent::check_path(p["dir"].as_str().unwrap_or(""), None)?;
                let m = read_manifest(&dir)?;
                let problems = m.check(&dir).err();
                Ok(json!({"ok": problems.is_none(), "manifest": m, "missing_files": missing_files(&dir, &m), "problems": problems}))
            }),
        Tool::new("package_game", "games", "Package a game folder for players: copies the game (without saves, screenshots or personal settings), this engine's executable named after the game, launchers, a README and the Autbot licence into an empty folder. Packaging again into the same folder removes files the game no longer has. The packaged game starts straight into its start scene with the Autbot splash. Also: autbot package --game <dir> --out <dir>.")
            .param(string("game", "The game folder (with game.json).").req())
            .param(string("out", "Output folder: new, empty, or an earlier package of this game.").req())
            .param(string("exe", "Engine executable to ship instead of this one (to package for another system)."))
            .param(string("target", "windows, linux or macos (default: this system).").choices(&["windows", "linux", "macos"]))
            .returns("{game, version, target, out, executable, launchers, files, bytes, removed, missing_files}")
            .run(|_, p| {
                let game = crate::agent::check_path(p["game"].as_str().unwrap_or(""), None)?;
                let out = crate::agent::check_path(p["out"].as_str().unwrap_or(""), None)?;
                let exe = p["exe"].as_str().map(|s| crate::agent::check_path(s, None)).transpose()?;
                package(&game, &out, exe.as_deref(), p["target"].as_str())
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("autbot_pkg_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn make_game(dir: &Path) {
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        std::fs::write(dir.join("scenes/start.json"), "{\"universe\": {}}").unwrap();
        std::fs::write(dir.join("saves/quicksave.json"), "{}").unwrap();
        std::fs::write(dir.join("autbot_settings.json"), "{}").unwrap();
        std::fs::write(dir.join(MANIFEST), json!({"name": "Wood Cutter!", "version": "1.2.0", "actions": [{"name": "interact", "bindings": ["e"]}]}).to_string()).unwrap();
    }

    #[test]
    fn manifest_checks() {
        let d = tmp("check");
        make_game(&d);
        let m = read_manifest(&d).unwrap();
        assert!(m.check(&d).is_ok());
        let bad = Manifest { name: "".into(), start_scene: "../x.json".into(), preset: Some("ultraa".into()), actions: vec![Action { name: "jump".into(), ..Default::default() }], ..Default::default() };
        let e = bad.check(&d).unwrap_err();
        for want in ["name is empty", "start_scene must be", "preset 'ultraa'", "built-in action"] {
            assert!(e.contains(want), "{want} missing from: {e}");
        }
        assert!(serde_json::from_str::<Manifest>("{\"nmae\": 1}").is_err(), "unknown keys are refused");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn package_copies_the_game_without_personal_files() {
        let (g, out) = (tmp("game"), tmp("out"));
        make_game(&g);
        let exe = g.parent().unwrap().join(format!("autbot_pkg_fake_exe_{}", std::process::id()));
        std::fs::write(&exe, b"engine").unwrap();
        let r = package(&g, &out, Some(&exe), Some("windows")).unwrap();
        assert_eq!(r["executable"], "wood-cutter.exe");
        assert!(out.join("wood-cutter.exe").is_file());
        assert!(out.join("scenes/start.json").is_file());
        assert!(out.join("game.json").is_file());
        assert!(out.join("Play Wood Cutter!.bat").is_file());
        assert!(out.join("AUTBOT_LICENSE.txt").is_file());
        assert!(!out.join("saves").exists(), "saves stay with the player");
        assert!(!out.join("autbot_settings.json").exists());
        // packaging again into the same folder is allowed; into a foreign folder is not
        assert!(package(&g, &out, Some(&exe), Some("linux")).is_ok());
        assert!(out.join("play.sh").is_file());
        let foreign = tmp("foreign");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join("mine.txt"), "x").unwrap();
        assert!(package(&g, &foreign, Some(&exe), None).unwrap_err().contains("not empty"));
        assert!(package(&g, &g.join("dist"), Some(&exe), None).unwrap_err().contains("inside the game folder"));
        for d in [&g, &out, &foreign] {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_file(&exe);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Wood Cutter!"), "wood-cutter");
        assert_eq!(slug("???"), "game");
    }

    #[test]
    fn a_game_brings_the_files_it_names() {
        let d = tmp("needs");
        for (f, t) in [
            ("models/hut.gltf", r#"{"buffers": [{"uri": "hut%20a.bin"}], "images": [{"uri": "gone.png"}]}"#),
            ("models/hut a.bin", "x"),
            ("models/hut.asset.json", "{}"),
            ("sounds/bell.wav", "x"),
            ("sounds/unused.wav", "x"),
            ("cinematics/intro.json", r#"{"voice": "ada", "music": "sounds/bell.wav"}"#),
            ("cinematics/other.json", "{}"),
            ("voices/ada.json", "{}"),
            ("missions/one.json", "{}"),
            ("assets/props/index.json", "{}"),
            ("assets/props/bench_slats.glb", "x"),
            ("assets/props/trash_can.glb", "x"),
        ] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        let mut n = Needs::new(&d);
        n.json(&json!({"entities": [
            {"mesh": "./models\\hut.gltf", "script": "fn init() {\n play_cutscene(\"intro\"); play_sound(\"made/up.wav\");\n}"},
            {"mesh": "models/lost.glb"},
            {"mesh": "../outside.glb"},
            {"mesh": "arch:p:bench_slats"},
        ]}));
        let (found, missing) = n.finish();
        assert_eq!(found, ["assets/props/bench_slats.glb", "assets/props/index.json", "cinematics/intro.json", "missions/one.json", "models/hut a.bin", "models/hut.asset.json", "models/hut.gltf", "sounds/bell.wav", "voices/ada.json"]);
        assert_eq!(missing, ["../outside.glb", "models/gone.png", "models/lost.glb"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn packaging_again_removes_what_the_game_dropped() {
        let (g, out) = (tmp("again"), tmp("again_out"));
        make_game(&g);
        std::fs::create_dir_all(g.join("old/saves")).unwrap();
        std::fs::write(g.join("old/saves/a.wav"), "x").unwrap();
        // the name is also a folder of the game, and the title has characters no file name may have
        std::fs::write(g.join(MANIFEST), json!({"name": "Scenes", "window_title": "Who: Me?"}).to_string()).unwrap();
        let exe = g.join("../autbot_pkg_fake_exe2");
        std::fs::write(&exe, b"engine").unwrap();
        let r = package(&g, &out, Some(&exe), Some("linux")).unwrap();
        assert_eq!(r["executable"], "scenes-game");
        assert!(out.join("scenes/start.json").is_file() && out.join("old/saves/a.wav").is_file());
        std::fs::create_dir_all(out.join("saves")).unwrap();
        std::fs::write(out.join("saves/mine.json"), "{}").unwrap();
        std::fs::remove_dir_all(g.join("old")).unwrap();
        let r = package(&g, &out, Some(&exe), Some("windows")).unwrap();
        assert!(r["removed"].as_u64().unwrap() >= 3, "the file, the other system's program and launcher: {r}");
        assert!(!out.join("old").exists() && !out.join("play.sh").exists() && !out.join("scenes-game").exists());
        assert!(out.join("Play Who Me.bat").is_file() && out.join("saves/mine.json").is_file());
        for d in [&g, &out] {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_file(exe);
    }
}
