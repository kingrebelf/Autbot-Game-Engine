//! Editor core: the change journal, undo/redo, transactions, rollback and multi-agent workspaces.
//!
//! Every successful call of a mutating tool goes through [`run_tool`] (hooked into `tools::call`), which
//! captures what the call changed and records it in the journal (`journal.rs`). The tools here
//! (`undo`, `redo`, `history`, transactions, `rollback_changes`, workspaces) read and replay that journal.
//! Agents and the Studio UI use the same tools, so they do exactly the same things.
//!
//! Every tool also accepts two optional parameters that are taken off before validation:
//! `_agent` (who is making the call, recorded as the change's author; default "agent", and "player"
//! for the console and Ctrl+Z) and `_workspace` (the workspace the change belongs to).
//!
//! Guide: docs/EDITING.md.

pub mod hash;
pub mod journal;
pub mod workspaces;
#[cfg(test)]
mod tests;

use crate::engine::{Engine, StampDef};
use crate::scene::Entity;
use crate::tools::{boolean, int, obj, string, Tool};
use journal::{Doc, Item, Journal, Meta, Scope, Status};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use workspaces::{Region, Workspace};

/// The engine's editor state (`Engine::editor`).
pub type Editor = Journal;

/// `_agent` and `_workspace` as passed to a call.
#[derive(Clone, Debug, Default)]
pub struct MetaIn {
    pub agent: Option<String>,
    pub workspace: Option<String>,
}

/// Take `_agent` and `_workspace` off a call's parameters. `None` when there are none (nothing is copied).
pub fn strip_meta(p: &Value) -> Result<Option<(Value, MetaIn)>, String> {
    let Some(m) = p.as_object() else { return Ok(None) };
    if !m.contains_key("_agent") && !m.contains_key("_workspace") {
        return Ok(None);
    }
    let mut m = m.clone();
    let mut get = |k: &str| -> Result<Option<String>, String> {
        match m.remove(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
            Some(Value::String(s)) if s.len() <= 64 => Ok(Some(s.trim().to_string())),
            Some(_) => Err(format!("'{k}' must be a name (a string of at most 64 characters)")),
        }
    };
    let meta = MetaIn { agent: get("_agent")?, workspace: get("_workspace")? };
    Ok(Some((Value::Object(m), meta)))
}

/// Names that start with `set_` but change nothing the journal keeps (the camera, input, the clock's pause...).
const SET_NOT_EDITS: &[&str] = &["set_camera", "set_input", "set_paused", "set_autosave", "set_minimap", "set_bindings", "set_vehicle_physics"];
/// Other tools that change the world.
const EDIT_TOOLS: &[&str] = &[
    "batch", "scatter", "command", "run_script", "load_scene", "load_game", "undo_terrain", "apply_impulse", "damage", "fell_tree", "restore", "swing",
    "npc_behave", "play_animation", "remove_body", "define_body",
];

/// Whether a tool's successful calls are journaled: its `edits` flag, or else by name.
pub fn mutates(t: &Tool) -> bool {
    if let Some(b) = t.edits {
        return b;
    }
    let n = t.name;
    if EDIT_TOOLS.contains(&n) {
        return true;
    }
    if n.starts_with("set_") {
        return !SET_NOT_EDITS.contains(&n);
    }
    ["spawn_", "update_", "delete_entit", "edit_", "plan_", "clear_", "transform_", "duplicate_", "place_", "fix_"].iter().any(|p| n.starts_with(p))
}

/// How much a call can change (see `journal::Scope`).
pub fn scope(t: &Tool, p: &Value) -> Scope {
    let id = p.get("id").and_then(|v| v.as_u64()).map(|v| v as u32);
    match (t.name, id) {
        ("spawn_entity" | "spawn_light", _) => Scope::Spawn,
        ("update_entity" | "delete_entity" | "apply_impulse" | "set_light" | "play_animation", Some(id)) => Scope::Entity(id),
        _ => {
            let wide = matches!(t.name, "load_scene" | "load_game" | "command" | "batch" | "run_script");
            let mut sections = vec![];
            if wide || t.category == "universe and procgen" {
                sections.push("universe");
            }
            if wide || t.category == "destruction" {
                sections.push("destruction");
            }
            if wide || t.category == "architect" {
                sections.push("plans");
            }
            Scope::Full { sections }
        }
    }
}

fn full_scope() -> Scope {
    Scope::Full { sections: journal::SECTIONS.to_vec() }
}

/// Run `f` with the journal taken out of the engine, so both can be borrowed.
fn with_journal<R>(e: &mut Engine, f: impl FnOnce(&mut Journal, &mut Engine) -> R) -> R {
    let mut j = std::mem::take(&mut e.editor);
    let r = f(&mut j, e);
    e.editor = j;
    r
}

/// Author and workspace of a call: `_agent` (default "agent") and `_workspace` (default: the author's newest open workspace).
fn resolve_meta(e: &Engine, m: &MetaIn, default_author: &str) -> Result<Meta, String> {
    let author = m.agent.clone().unwrap_or_else(|| default_author.to_string());
    let workspace = match &m.workspace {
        Some(w) => {
            let ws = e.editor.workspaces.iter().find(|x| &x.name == w).ok_or_else(|| format!("unknown workspace '{w}' (workspace_create makes one, workspace_list lists them)"))?;
            if !ws.is_open() {
                return Err(format!("workspace '{w}' was merged; create a new one"));
            }
            w.clone()
        }
        None => e.editor.workspaces.iter().rev().find(|w| w.owner == author && w.is_open()).map(|w| w.name.clone()).unwrap_or_default(),
    };
    Ok(Meta { author, workspace })
}

fn emit_changed(e: &mut Engine, seq: Option<u64>, tool: &str, action: &str, meta: &Meta) {
    let t = e.time;
    e.agent.emit(t, "changed", json!({"seq": seq, "tool": tool, "action": action, "author": meta.author, "workspace": meta.workspace}));
}

/// The hook in `tools::call`: run a tool and journal what it changed.
pub fn run_tool(e: &mut Engine, tool: &Tool, params: &Value, meta: &MetaIn, f: impl FnOnce(&mut Engine, &Value) -> Result<Value, String>) -> Result<Value, String> {
    if e.editor.depth > 0 {
        return nested(e, params, f);
    }
    let m = resolve_meta(e, meta, "agent")?;
    e.editor.call_meta = m.clone();
    if !e.editor.cfg.enabled || !mutates(tool) {
        return nested(e, params, f);
    }
    journaled(e, tool.name, params, scope(tool, params), m, f)
}

fn nested(e: &mut Engine, params: &Value, f: impl FnOnce(&mut Engine, &Value) -> Result<Value, String>) -> Result<Value, String> {
    e.editor.depth += 1;
    let r = f(e, params);
    e.editor.depth -= 1;
    r
}

/// Capture, run, diff, check region claims, record.
fn journaled(e: &mut Engine, name: &str, params: &Value, scope: Scope, m: Meta, f: impl FnOnce(&mut Engine, &Value) -> Result<Value, String>) -> Result<Value, String> {
    let pre = with_journal(e, |j, e| j.pre(e, &scope));
    e.world.store.log = Some(Default::default());
    let r = nested(e, params, f);
    let log = e.world.store.log.take().unwrap_or_default();
    let mut items = with_journal(e, |j, e| j.post(e, pre));
    Journal::add_stored(&mut items, log);
    if items.is_empty() {
        return r;
    }
    if let Err(msg) = check_claims(&e.editor.workspaces, &m, &items) {
        let refs: Vec<&Item> = items.iter().collect();
        if let Err(er) = Journal::apply(e, &refs, true) {
            log::warn!("editor: could not take back a refused edit: {er}");
        }
        return Err(format!("{name}: {msg}"));
    }
    let seq = e.editor.record(name, params, &m, items);
    emit_changed(e, seq, name, "edit", &m);
    r
}

fn check_claims(wss: &[Workspace], m: &Meta, items: &[Item]) -> Result<(), String> {
    let pts: Vec<[f32; 2]> = items.iter().flat_map(|i| i.positions()).collect();
    match workspaces::violation(wss, &m.author, &m.workspace, &pts) {
        Some((w, p)) => Err(format!(
            "refused: the edit reaches ({:.1}, {:.1}), inside the region claimed by workspace '{}' (owner '{}'). Nothing was changed. Edit elsewhere, pass _workspace: \"{}\" if you work for that workspace, or ask the owner to workspace_release it.",
            p[0], p[1], w.name, w.owner, w.name
        )),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- the player

/// A console line typed by the player: `undo [n]`, `redo [n]` and `history [n]` are handled here, any other
/// command runs through the console and is journaled (author "player") when it changes something.
pub fn player_command(e: &mut Engine, line: &str) -> Result<String, String> {
    let mut words = line.split_whitespace();
    let cmd = words.next().unwrap_or("");
    let n = words.next().and_then(|w| w.parse::<usize>().ok());
    match cmd {
        "undo" => return undo_redo(e, false, n.unwrap_or(1)),
        "redo" => return undo_redo(e, true, n.unwrap_or(1)),
        "history" => {
            let h = e.editor.history(n.unwrap_or(10), None, None);
            if h.is_empty() {
                return Ok("no changes in the journal".into());
            }
            return Ok(h.iter().map(|c| format!("#{} {} by {} {}", c["seq"], c["tool"].as_str().unwrap_or(""), c["author"].as_str().unwrap_or(""), c["summary"])).collect::<Vec<_>>().join("\n"));
        }
        _ => {}
    }
    if e.editor.depth > 0 || !e.editor.cfg.enabled {
        return e.exec(line);
    }
    let m = resolve_meta(e, &MetaIn::default(), "player")?;
    e.editor.call_meta = m.clone();
    let line = line.to_string();
    journaled(e, "console", &json!({"line": line}), full_scope(), m, move |e, _| e.exec(&line).map(Value::String)).map(|v| v.as_str().unwrap_or("").to_string())
}

fn undo_redo(e: &mut Engine, redo: bool, steps: usize) -> Result<String, String> {
    let m = Meta { author: "player".into(), workspace: String::new() };
    let r = with_journal(e, |j, e| if redo { j.redo(e, steps) } else { j.undo(e, steps, None, false) })?;
    emit_changed(e, Some(e.editor.last_seq()), if redo { "redo" } else { "undo" }, if redo { "redo" } else { "undo" }, &m);
    let list = r[if redo { "redone" } else { "undone" }].as_array().map(|a| a.iter().map(|c| format!("{} (#{})", c["tool"].as_str().unwrap_or(""), c["seq"])).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    Ok(format!("{} {list}", if redo { "redid" } else { "undid" }))
}

/// Ctrl+Z / Ctrl+Y (Ctrl+Shift+Z) in the game window.
pub fn keyboard(e: &mut Engine, redo: bool) {
    let msg = match undo_redo(e, redo, 1) {
        Ok(s) => s,
        Err(s) => s,
    };
    e.console.print(msg.clone());
    let _ = e.game_ui.toast(&msg, 2.0);
}

// ---------------------------------------------------------------- the engine as a Doc

impl Doc for Engine {
    fn visit_entities(&self, f: &mut dyn FnMut(&Entity)) {
        for x in self.scripts.ctx.borrow().entities.iter() {
            f(x);
        }
    }
    fn entity(&self, id: u32) -> Option<Entity> {
        self.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).cloned().or_else(|| crate::world::get(self, id))
    }
    fn put_entities(&mut self, es: Vec<Entity>) {
        // those that are not live go back to the world store or, where the camera is, into the live world
        let live: HashSet<u32> = self.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
        let (es, away): (Vec<Entity>, Vec<Entity>) = es.into_iter().partition(|x| live.contains(&x.id) || !crate::world::would_store(self, x));
        crate::world::remove_ids(self, &es.iter().chain(&away).map(|x| x.id).filter(|id| !live.contains(id)).collect());
        for x in away {
            self.script_inited.remove(&format!("entity:{}", x.id));
            {
                let mut c = self.scripts.ctx.borrow_mut();
                c.next_id = c.next_id.max(x.id);
            }
            crate::world::place(self, x);
        }
        let mut c = self.scripts.ctx.borrow_mut();
        let mut index: std::collections::HashMap<u32, usize> = c.entities.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
        for x in es {
            let id = x.id;
            self.rigid.remove(&id);
            match index.get(&id) {
                Some(&i) => {
                    if c.entities[i].script != x.script {
                        self.script_inited.remove(&format!("entity:{id}"));
                    }
                    c.entities[i] = x;
                }
                None => {
                    self.script_inited.remove(&format!("entity:{id}"));
                    c.next_id = c.next_id.max(id);
                    index.insert(id, c.entities.len());
                    c.entities.push(x);
                }
            }
        }
    }
    fn remove_entities(&mut self, ids: &HashSet<u32>) {
        self.scripts.ctx.borrow_mut().entities.retain(|x| !ids.contains(&x.id));
        crate::world::remove_ids(self, ids);
        for id in ids {
            self.rigid.remove(id);
        }
    }
    fn stamps(&self) -> Vec<Value> {
        self.stamps.iter().map(|s| serde_json::to_value(s).unwrap_or(Value::Null)).collect()
    }
    fn set_stamps(&mut self, s: Vec<Value>) -> Result<(), String> {
        let mut st: Vec<StampDef> = s.into_iter().map(serde_json::from_value).collect::<Result<_, _>>().map_err(|er| format!("terrain edits: {er}"))?;
        st.truncate(Engine::MAX_TERRAIN_EDITS);
        self.stamps = st;
        self.compile_stamps();
        Ok(())
    }
    fn scripts(&self) -> Vec<(String, String)> {
        self.scripts.globals.clone()
    }
    fn set_script(&mut self, name: &str, src: Option<&str>) {
        self.scripts.globals.retain(|(n, _)| n != name);
        self.script_inited.remove(&format!("global:{name}"));
        if let Some(s) = src {
            self.scripts.globals.push((name.to_string(), s.to_string()));
        }
    }
    fn settings(&self) -> Value {
        serde_json::to_value(&self.settings).unwrap_or(Value::Null)
    }
    fn set_settings(&mut self, changes: &Map<String, Value>) -> Result<(), String> {
        let mut v = serde_json::to_value(&self.settings).map_err(|er| er.to_string())?;
        for (k, x) in changes {
            v[k] = x.clone();
        }
        let next: crate::settings::Settings = serde_json::from_value(v).map_err(|er| format!("settings: {er}"))?;
        let old = std::mem::replace(&mut self.settings, next);
        self.apply_settings_change(&old);
        Ok(())
    }
    fn section(&self, name: &str) -> Value {
        match name {
            "universe" => serde_json::to_value(&self.cosmos.universe).unwrap_or(Value::Null),
            "destruction" => crate::destruction::save(self),
            "plans" => crate::architect::agent::journal_plans(self),
            _ => Value::Null,
        }
    }
    fn set_section(&mut self, name: &str, v: &Value) -> Result<(), String> {
        match name {
            "universe" => {
                if &self.section("universe") != v {
                    let u: crate::universe::Universe = serde_json::from_value(v.clone()).map_err(|er| format!("universe: {er}"))?;
                    self.set_universe(u)?;
                }
                Ok(())
            }
            "destruction" => crate::destruction::load(self, v),
            n if n.starts_with("plan:") || n.starts_with("city:") => {
                crate::architect::agent::restore_plan(self, n, v);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

// ---------------------------------------------------------------- tools

fn author(e: &Engine) -> String {
    if e.editor.call_meta.author.is_empty() { "agent".into() } else { e.editor.call_meta.author.clone() }
}

fn ws_index(e: &Engine, name: &str) -> Result<usize, String> {
    e.editor.workspaces.iter().position(|w| w.name == name).ok_or_else(|| format!("no workspace '{name}' (workspace_list lists them)"))
}

fn owner_or_force(w: &Workspace, who: &str, force: bool, what: &str) -> Result<(), String> {
    if w.owner != who && !force {
        return Err(format!("{what}: workspace '{}' belongs to '{}', not '{who}'. Pass force: true to do it anyway.", w.name, w.owner));
    }
    Ok(())
}

/// A claimed region of another owner that overlaps `r`.
fn overlap<'a>(wss: &'a [Workspace], r: &Region, owner: &str, skip: &str) -> Option<&'a Workspace> {
    wss.iter().find(|w| w.claimed && w.is_open() && w.owner != owner && w.name != skip && w.region.as_ref().is_some_and(|x| x.overlaps(r)))
}

fn workspace_stats(j: &Journal, w: &Workspace) -> Value {
    let mine: Vec<&journal::Change> = j.changes.iter().filter(|c| c.workspace == w.name).collect();
    let count = |s: fn(&Status) -> bool| mine.iter().filter(|c| s(&c.status)).count();
    let mut authors: Vec<&str> = mine.iter().map(|c| c.author.as_str()).collect();
    authors.sort_unstable();
    authors.dedup();
    let sel: HashSet<u64> = mine.iter().filter(|c| c.status == Status::Active).map(|c| c.seq).collect();
    let conflicts = j.conflicts(&sel);
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    v["changes"] = json!({"active": count(|s| *s == Status::Active), "accepted": count(|s| *s == Status::Accepted), "reverted": count(|s| matches!(s, Status::Reverted(_)))});
    v["authors"] = json!(authors);
    v["conflicts"] = json!(conflicts.into_iter().take(20).collect::<Vec<_>>());
    v
}

pub fn tools() -> Vec<Tool> {
    const CAT: &str = "editing";
    vec![
        Tool::new("undo", CAT, "Undo the last change (a tool call that changed the world, a whole batch, or a whole committed transaction), or the last `steps` steps. With `author`, only that author's changes are undone, and it refuses when a later change by someone else touched the same things (unless `force`). Ctrl+Z in the game window and the console command `undo` do the same.")
            .param(int("steps", "How many steps to undo (default 1).").range(1.0, 1000.0))
            .param(string("author", "Only undo changes made by this author (an `_agent` name, or \"player\")."))
            .param(boolean("force", "With author: undo even if later changes by others touched the same things (their edits to those things are lost)."))
            .returns("{undone: [{seq, tool, author}], can_undo, can_redo}")
            .read_only()
            .run(|e, p| {
                let steps = p["steps"].as_u64().unwrap_or(1) as usize;
                let a = p["author"].as_str().map(String::from);
                let force = p["force"].as_bool().unwrap_or(false);
                let r = with_journal(e, |j, e| j.undo(e, steps, a.as_deref(), force))?;
                let m = e.editor.call_meta.clone();
                emit_changed(e, Some(e.editor.last_seq()), "undo", "undo", &m);
                Ok(r)
            }),
        Tool::new("redo", CAT, "Redo what undo took back, most recent first. Any new change clears what can be redone. Ctrl+Y (or Ctrl+Shift+Z) and the console command `redo` do the same.")
            .param(int("steps", "How many steps to redo (default 1).").range(1.0, 1000.0))
            .returns("{redone: [{seq, tool, author}], can_undo, can_redo}")
            .read_only()
            .run(|e, p| {
                let steps = p["steps"].as_u64().unwrap_or(1) as usize;
                let r = with_journal(e, |j, e| j.redo(e, steps))?;
                let m = e.editor.call_meta.clone();
                emit_changed(e, Some(e.editor.last_seq()), "redo", "redo", &m);
                Ok(r)
            }),
        Tool::new("history", CAT, "The change journal, newest first: every tool call that changed the world, with its author, workspace, transaction and what it changed. With `seq`, one change in full (its parameters and each thing before and after).")
            .param(int("limit", "Most changes to list (default 50).").range(1.0, 10_000.0))
            .param(string("author", "Only changes by this author."))
            .param(string("workspace", "Only changes in this workspace."))
            .param(int("seq", "Return this one change in full.").min(1.0))
            .returns("{changes: [{seq, tool, author, workspace?, transaction?, time, status, summary, keys}], can_undo, can_redo, last_seq, bytes, evicted, open_transactions} or {change}")
            .read_only()
            .run(|e, p| {
                let j = &e.editor;
                if let Some(seq) = p["seq"].as_u64() {
                    return j.find(seq).map(|c| json!({"change": c.to_json(true)})).ok_or_else(|| format!("history: no change {seq} in memory (it may have been evicted or aborted)"));
                }
                let limit = p["limit"].as_u64().unwrap_or(50) as usize;
                let txns: Vec<Value> = j.txns.iter().map(|(a, t)| json!({"author": a, "transaction": t.id, "name": t.name, "started": t.started})).collect();
                Ok(json!({
                    "changes": j.history(limit, p["author"].as_str(), p["workspace"].as_str()),
                    "can_undo": j.changes.len(), "can_redo": j.undone.len(), "last_seq": j.last_seq(),
                    "bytes": j.bytes, "max_bytes": j.cfg.max_bytes, "max_changes": j.cfg.max_changes, "evicted": j.evicted, "enabled": j.cfg.enabled,
                    "open_transactions": txns,
                }))
            }),
        Tool::new("journal_config", CAT, "Settings of the change journal: turn it off or on, change how many changes and how much memory it keeps (oldest changes are dropped first), or clear it.")
            .param(boolean("enabled", "Record changes (default true)."))
            .param(int("max_changes", "Most changes kept, undone ones included (default 500).").range(1.0, 100_000.0))
            .param(int("max_mb", "Most memory the journal may use, estimated, in MB (default 256).").range(1.0, 16_384.0))
            .param(boolean("clear", "Forget every change (nothing can be undone afterwards)."))
            .returns("{enabled, max_changes, max_mb, changes, bytes}")
            .read_only()
            .run(|e, p| {
                let j = &mut e.editor;
                if let Some(b) = p["enabled"].as_bool() {
                    j.cfg.enabled = b;
                }
                if let Some(n) = p["max_changes"].as_u64() {
                    j.cfg.max_changes = n as usize;
                }
                if let Some(n) = p["max_mb"].as_u64() {
                    j.cfg.max_bytes = (n as usize) << 20;
                }
                if p["clear"].as_bool().unwrap_or(false) {
                    j.clear();
                }
                j.enforce_cap();
                Ok(json!({"enabled": j.cfg.enabled, "max_changes": j.cfg.max_changes, "max_mb": j.cfg.max_bytes >> 20, "changes": j.changes.len(), "bytes": j.bytes}))
            }),
        Tool::new("begin_transaction", CAT, "Start a transaction for the calling author (`_agent`): the changes they make until commit_transaction undo as one step, and abort_transaction reverts them all. One open transaction per author.")
            .param(string("name", "What the transaction does, e.g. 'build the harbour'.").req())
            .returns("{transaction, name, author}")
            .read_only()
            .run(|e, p| {
                let a = author(e);
                e.editor.begin(&a, p["name"].as_str().unwrap_or(""))
            }),
        Tool::new("commit_transaction", CAT, "Close the calling author's open transaction. Its changes stay and undo as one step.")
            .returns("{transaction, name, changes}")
            .read_only()
            .run(|e, _| {
                let a = author(e);
                e.editor.commit(&a)
            }),
        Tool::new("abort_transaction", CAT, "Revert everything the calling author's open transaction changed and close it. Refuses when later changes by others touched the same things, unless force.")
            .param(boolean("force", "Abort even if others changed the same things since (their edits to those things are lost)."))
            .returns("{transaction, name, reverted}")
            .read_only()
            .run(|e, p| {
                let a = author(e);
                let force = p["force"].as_bool().unwrap_or(false);
                let r = with_journal(e, |j, e| j.abort(e, &a, force))?;
                let m = e.editor.call_meta.clone();
                emit_changed(e, None, "abort_transaction", "abort", &m);
                Ok(r)
            }),
        Tool::new("rollback_changes", CAT, "Revert just some changes out of order: everything by one author, in one workspace, in one transaction, or since a seq (filters combine). Changes by others are kept. If a later change by someone else touched the same entity, terrain edit, script or setting, nothing is reverted and the conflicts are listed; pass partial to revert the rest, or force to revert anyway. The rollback is itself a change, so undo takes it back.")
            .param(string("author", "Changes by this author."))
            .param(string("workspace", "Changes in this workspace."))
            .param(int("transaction", "Changes in this transaction (its id from begin_transaction or history).").min(1.0))
            .param(int("since_seq", "Changes with this seq or later.").min(1.0))
            .param(boolean("force", "Revert conflicting things too (later edits by others to them are lost)."))
            .param(boolean("partial", "Leave conflicting things as they are and revert the rest."))
            .returns("{ok, reverted: [seq], change?, conflicts: [{key, change, later, later_author}]}")
            .read_only()
            .run(rollback),
        Tool::new("workspace_create", CAT, "Create a workspace: a named branch of one agent's work. Changes by its owner are tagged with it (the owner's newest open workspace is used when a call passes no `_workspace`). With a region and claim: true, edits inside the region by other authors are refused.")
            .param(string("name", "Workspace name.").req())
            .param(string("owner", "Owner (default: the calling `_agent`)."))
            .param(obj("region", "Area of the world: {x, z, radius} or {min: [x, z], max: [x, z]} in the site frame."))
            .param(boolean("claim", "Claim the region at once (needs region)."))
            .param(string("description", "What the workspace is for."))
            .returns("{workspace}")
            .read_only()
            .run(|e, p| {
                let name = p["name"].as_str().unwrap_or("").trim().to_string();
                if name.is_empty() || name.len() > 64 {
                    return Err("workspace_create: name must be 1 to 64 characters".into());
                }
                if e.editor.workspaces.iter().any(|w| w.name == name) {
                    return Err(format!("workspace_create: '{name}' already exists"));
                }
                let owner = p["owner"].as_str().map(String::from).unwrap_or_else(|| author(e));
                let region = p.get("region").filter(|v| !v.is_null()).map(Region::parse).transpose()?;
                let claim = p["claim"].as_bool().unwrap_or(false);
                if claim {
                    let r = region.as_ref().ok_or("workspace_create: claim needs a region")?;
                    if let Some(o) = overlap(&e.editor.workspaces, r, &owner, &name) {
                        return Err(format!("workspace_create: the region overlaps the region claimed by '{}' (owner '{}')", o.name, o.owner));
                    }
                }
                let w = Workspace { name, owner, description: p["description"].as_str().unwrap_or("").into(), region, claimed: claim, status: "open".into(), created: journal::now(), created_seq: e.editor.last_seq() };
                let v = serde_json::to_value(&w).unwrap_or(Value::Null);
                e.editor.workspaces.push(w);
                Ok(json!({"workspace": v}))
            }),
        Tool::new("workspace_list", CAT, "Every workspace with its owner, region and claim, its changes (active, accepted, reverted), who made them, and conflicts: things its changes touched that later changes outside it touched too.")
            .param(boolean("open_only", "Leave out merged workspaces."))
            .returns("{workspaces: [{name, owner, region, claimed, status, changes, authors, conflicts}]}")
            .read_only()
            .run(|e, p| {
                let open = p["open_only"].as_bool().unwrap_or(false);
                let j = &e.editor;
                Ok(json!({"workspaces": j.workspaces.iter().filter(|w| !open || w.is_open()).map(|w| workspace_stats(j, w)).collect::<Vec<_>>()}))
            }),
        Tool::new("workspace_claim", CAT, "Claim a workspace's region (optionally giving a new region): edits inside it by other authors are refused unless they pass `_workspace` with its name. Only the owner can claim, unless force.")
            .param(string("name", "Workspace name.").req())
            .param(obj("region", "New region: {x, z, radius} or {min: [x, z], max: [x, z]}."))
            .param(boolean("force", "Claim although you are not the owner."))
            .returns("{workspace}")
            .read_only()
            .run(|e, p| {
                let i = ws_index(e, p["name"].as_str().unwrap_or(""))?;
                let who = author(e);
                owner_or_force(&e.editor.workspaces[i], &who, p["force"].as_bool().unwrap_or(false), "workspace_claim")?;
                if !e.editor.workspaces[i].is_open() {
                    return Err("workspace_claim: the workspace was merged".into());
                }
                let region = match p.get("region").filter(|v| !v.is_null()) {
                    Some(r) => Region::parse(r)?,
                    None => e.editor.workspaces[i].region.clone().ok_or("workspace_claim: the workspace has no region; pass one")?,
                };
                let (name, owner) = (e.editor.workspaces[i].name.clone(), e.editor.workspaces[i].owner.clone());
                if let Some(o) = overlap(&e.editor.workspaces, &region, &owner, &name) {
                    return Err(format!("workspace_claim: the region overlaps the region claimed by '{}' (owner '{}')", o.name, o.owner));
                }
                let w = &mut e.editor.workspaces[i];
                w.region = Some(region);
                w.claimed = true;
                Ok(json!({"workspace": w}))
            }),
        Tool::new("workspace_release", CAT, "Release a workspace's claim: others may edit its region again. The workspace and its changes stay.")
            .param(string("name", "Workspace name.").req())
            .param(boolean("force", "Release although you are not the owner."))
            .returns("{workspace}")
            .read_only()
            .run(|e, p| {
                let i = ws_index(e, p["name"].as_str().unwrap_or(""))?;
                let who = author(e);
                owner_or_force(&e.editor.workspaces[i], &who, p["force"].as_bool().unwrap_or(false), "workspace_release")?;
                let w = &mut e.editor.workspaces[i];
                w.claimed = false;
                Ok(json!({"workspace": w}))
            }),
        Tool::new("workspace_merge", CAT, "Accept a workspace's work: its changes are marked accepted (rollback_changes {workspace} no longer reverts them; undo still can), its claim is released and it is closed.")
            .param(string("name", "Workspace name.").req())
            .param(boolean("force", "Merge although you are not the owner."))
            .returns("{workspace, accepted}")
            .read_only()
            .run(|e, p| {
                let i = ws_index(e, p["name"].as_str().unwrap_or(""))?;
                let who = author(e);
                owner_or_force(&e.editor.workspaces[i], &who, p["force"].as_bool().unwrap_or(false), "workspace_merge")?;
                let name = e.editor.workspaces[i].name.clone();
                let mut n = 0;
                for c in e.editor.changes.iter_mut().filter(|c| c.workspace == name && c.status == Status::Active) {
                    c.status = Status::Accepted;
                    n += 1;
                }
                let w = &mut e.editor.workspaces[i];
                w.claimed = false;
                w.status = "merged".into();
                Ok(json!({"workspace": w, "accepted": n}))
            }),
    ]
}

fn rollback(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (a, w, t, s) = (p["author"].as_str(), p["workspace"].as_str(), p["transaction"].as_u64(), p["since_seq"].as_u64());
    if a.is_none() && w.is_none() && t.is_none() && s.is_none() {
        return Err("rollback_changes: pass at least one of author, workspace, transaction, since_seq (undo takes back the last change)".into());
    }
    let (force, partial) = (p["force"].as_bool().unwrap_or(false), p["partial"].as_bool().unwrap_or(false));
    let sel = e.editor.select(a, w, t, s);
    if sel.is_empty() {
        return Err("rollback_changes: no active changes match (history lists them)".into());
    }
    let mut sections: Vec<&'static str> = vec![];
    for c in e.editor.changes.iter().filter(|c| sel.contains(&c.seq)) {
        for k in c.keys() {
            if let journal::Key::Section(n) = k
                && let Some(s) = journal::SECTIONS.iter().find(|s| *s == n || (**s == "plans" && (n.starts_with("plan:") || n.starts_with("city:"))))
                && !sections.contains(s) {
                    sections.push(s);
                }
        }
    }
    let m = e.editor.call_meta.clone();
    let m = Meta { author: if m.author.is_empty() { "agent".into() } else { m.author }, workspace: m.workspace };
    let (seqs, conflicts, items) = with_journal(e, |j, e| -> Result<_, String> {
        let pre = j.pre(e, &Scope::Full { sections });
        e.world.store.log = Some(Default::default());
        let done = j.revert(e, &sel, force, partial);
        let log = e.world.store.log.take().unwrap_or_default();
        let (seqs, conflicts) = done?;
        let mut items = j.post(e, pre);
        Journal::add_stored(&mut items, log);
        Ok((seqs, conflicts, items))
    })?;
    if seqs.is_empty() {
        return Ok(json!({"ok": false, "reverted": [], "conflicts": conflicts, "note": "nothing was reverted: later changes by others touched the same things. Pass partial: true to revert the rest, or force: true to revert them too."}));
    }
    let mut sorted = seqs.clone();
    sorted.sort_unstable();
    let change = e.editor.record("rollback_changes", p, &m, items);
    // (a rollback that changed nothing still marks them, so they are not picked again)
    e.editor.mark_reverted(&sorted, change.unwrap_or(0));
    emit_changed(e, change, "rollback_changes", "rollback", &m);
    Ok(json!({"ok": true, "reverted": sorted, "change": change, "conflicts": conflicts}))
}
