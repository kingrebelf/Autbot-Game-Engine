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

/// Files and folders that belong to one player, never to a package.
fn skip(name: &str) -> bool {
    matches!(name, "saves" | "screenshots" | "autbot_settings.json" | "autbot_crash.log" | ".git" | "target" | MARKER) || name.ends_with(".tmp")
}

fn copy_dir(from: &Path, to: &Path, files: &mut Vec<String>, root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if skip(&name) {
            continue;
        }
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(&name));
        if ft.is_dir() {
            copy_dir(&src, &dst, files, root)?;
        } else if ft.is_file() {
            std::fs::copy(&src, &dst).map_err(|e| format!("cannot copy {}: {e}", src.display()))?;
            files.push(dst.strip_prefix(root).unwrap_or(&dst).display().to_string());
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
    let mut files = vec![];
    copy_dir(game, out, &mut files, out)?;
    let name = slug(&m.name);
    let exe_name = if target == "windows" { format!("{name}.exe") } else { name.clone() };
    let exe_dst = out.join(&exe_name);
    std::fs::copy(&exe_src, &exe_dst).map_err(|e| format!("cannot copy the engine: {e}"))?;
    make_executable(&exe_dst);
    files.push(exe_name.clone());
    // launchers: the executable runs the game by itself; these just make it obvious and keep logs
    let title = m.title();
    let mut launchers = vec![];
    match target {
        "windows" => {
            let bat = format!("@echo off\r\ncd /d \"%~dp0\"\r\nstart \"\" \"{exe_name}\" %*\r\n");
            let p = format!("Play {}.bat", title.replace(['"', '%', '&', '|', '<', '>', '^'], ""));
            std::fs::write(out.join(&p), bat).map_err(|e| e.to_string())?;
            launchers.push(p);
        }
        _ => {
            let sh = format!("#!/bin/sh\ncd \"$(dirname \"$0\")\" && exec \"./{exe_name}\" \"$@\"\n");
            for p in ["play.sh".to_string(), if target == "macos" { format!("Play {}.command", title.replace(['"', '/', '\\', '$', '`'], "")) } else { String::new() }] {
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
    std::fs::write(out.join(MARKER), format!("{}\n{}\n", m.name, crate::engine::VERSION)).map_err(|e| e.to_string())?;
    let bytes: u64 = files.iter().filter_map(|f| std::fs::metadata(out.join(f)).ok()).map(|m| m.len()).sum();
    Ok(json!({"game": m.name, "version": m.version, "target": target, "out": out.display().to_string(), "executable": exe_name, "launchers": launchers, "files": files.len(), "bytes": bytes}))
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
    std::fs::write(&manifest_path, text).map_err(|err| format!("cannot write {}: {err}", manifest_path.display()))?;
    Ok(json!({"game": dir.display().to_string(), "manifest": manifest_path.display().to_string(), "start_scene": scene_path.display().to_string(), "actions": m.actions.len()}))
}

// ------------------------------------------------------------------ tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, string, Tool};
    vec![
        Tool::new("create_game", "games", "Make a game folder from the world as it is now: game.json (name, start scene, destruction profile, game actions) and scenes/start.json. Edit game.json to set the window title, preset, admin and whether the agent API stays on.")
            .param(string("dir", "Folder for the game (created).").req())
            .param(string("name", "The game's name.").req())
            .param(boolean("overwrite", "Replace an existing game.json and start scene."))
            .returns("{game, manifest, start_scene, actions}")
            .run(|e, p| {
                let dir = crate::agent::check_path(p["dir"].as_str().unwrap_or(""), None)?;
                create_game(e, &dir, p["name"].as_str().unwrap_or(""), p["overwrite"].as_bool().unwrap_or(false))
            }),
        Tool::new("check_game", "games", "Check a game folder's game.json: required fields, that the start scene exists and parses, preset, destruction profile and action bindings.")
            .param(string("dir", "The game folder.").req())
            .returns("{ok, manifest, problems}")
            .run(|_, p| {
                let dir = crate::agent::check_path(p["dir"].as_str().unwrap_or(""), None)?;
                let m = read_manifest(&dir)?;
                let problems = m.check(&dir).err();
                Ok(json!({"ok": problems.is_none(), "manifest": m, "problems": problems}))
            }),
        Tool::new("package_game", "games", "Package a game folder for players: copies the game (without saves, screenshots or personal settings), this engine's executable named after the game, launchers, a README and the Autbot licence into an empty folder. The packaged game starts straight into its start scene with the Autbot splash. Also: autbot package --game <dir> --out <dir>.")
            .param(string("game", "The game folder (with game.json).").req())
            .param(string("out", "Output folder: new, empty, or an earlier package of this game.").req())
            .param(string("exe", "Engine executable to ship instead of this one (to package for another system)."))
            .param(string("target", "windows, linux or macos (default: this system).").choices(&["windows", "linux", "macos"]))
            .returns("{game, version, target, out, executable, launchers, files, bytes}")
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
}
