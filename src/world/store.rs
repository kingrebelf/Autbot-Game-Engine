//! The world store: entities of the cells that are not live, kept compactly by cell, with an id index so
//! tools can still read and change them, a memory budget that spills the least recently used cells to disk,
//! and one background thread that does the encoding, decoding and file work.
//!
//! A cell's entities are kept as JSON lines (one entity per line, `serde_json`, which is already a dependency;
//! nothing heavier is pulled in): adding an entity to a stored cell is appending one line, a cell can be written
//! to disk and read back as it is, and the same text goes into saves. A city cell of 3,000 building parts is
//! about 0.6 MB.
//!
//! States of a cell (`Cell::data`, `Cell::live`):
//! - live: its entities are in the engine's live list (`live`, `Data::Empty`). A cell the store has never seen
//!   is live too: that is what every cell is until streaming first unloads it.
//! - decoded: entities held here as a list, on their way in (a finished load waiting for its turn to be applied)
//!   or out (unloaded, the encoding not back yet).
//! - in RAM: encoded bytes (`Data::Ram`).
//! - on disk: spilled to `cache/world/<world-id>/<cell>.cell` (`Data::Disk`).
//!
//! Every change to a cell bumps its `rev`; work sent to the thread carries the rev it was made from, and a
//! result for an older rev is dropped (the next frame asks again for whatever is still wanted). Results also
//! carry the store's `epoch`, so nothing from before a `clear` (a scene load) lands in the new world.

use super::cells::CellKey;
use crate::scene::Entity;
use crossbeam_channel::{Receiver, Sender};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The simulation clock when a cell was last live: whole days and the hour (the engine's `day`, `time_of_day`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SimTime {
    pub day: f64,
    pub time: f64,
}

impl SimTime {
    pub fn days(&self) -> f64 {
        self.day + self.time / 24.0
    }
}

#[derive(Clone, Debug)]
pub enum Data {
    /// No entities kept here (live, or a cell with nothing in it).
    Empty,
    /// Decoded entities, with the bytes they came from while those are still true (so a load that is called
    /// off can go back to RAM without encoding again).
    Decoded(Arc<Vec<Entity>>, Option<Arc<Vec<u8>>>),
    Ram(Arc<Vec<u8>>),
    /// Spilled to the cell's file; the number is its size in bytes.
    Disk(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Encode,
    Decode,
    Write,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub data: Data,
    /// Entities of the cell kept in the store (0 for a live cell: those are counted in the live list).
    pub count: u32,
    pub live: bool,
    /// The streamer wants this cell live: its load is on the way or waiting to be applied.
    pub want_live: bool,
    rev: u32,
    inflight: Option<(Op, u32)>,
    /// When the cell was last live (None = never, in this world).
    pub last_visit: Option<SimTime>,
    /// Store clock when last touched, for the least-recently-used spill.
    used: u64,
}

impl Cell {
    fn new() -> Cell {
        Cell { data: Data::Empty, count: 0, live: true, want_live: false, rev: 0, inflight: None, last_visit: None, used: 0 }
    }

    /// A short name of the state, for tools.
    pub fn state(&self) -> &'static str {
        match (&self.data, self.live) {
            (_, true) => "live",
            (Data::Decoded(..), false) if self.want_live => "ready",
            (_, false) if self.want_live => "loading",
            (Data::Decoded(..), false) => "unloading",
            (Data::Ram(_), false) => "ram",
            (Data::Disk(_), false) => "disk",
            (Data::Empty, false) => "empty",
        }
    }

    pub fn ram_bytes(&self) -> u64 {
        match &self.data {
            Data::Ram(b) => b.len() as u64,
            Data::Decoded(_, Some(b)) => b.len() as u64,
            _ => 0,
        }
    }

    pub fn disk_bytes(&self) -> u64 {
        match self.data {
            Data::Disk(n) => n,
            _ => 0,
        }
    }
}

enum Src {
    Ram(Arc<Vec<u8>>),
    File(PathBuf),
}

enum Job {
    Encode(u32, CellKey, u32, Arc<Vec<Entity>>),
    Decode(u32, CellKey, u32, Src),
    Write(u32, CellKey, u32, PathBuf, Arc<Vec<u8>>),
}

enum Done {
    Encoded(u32, CellKey, u32, Arc<Vec<u8>>),
    Decoded(u32, CellKey, u32, Result<(Vec<Entity>, Arc<Vec<u8>>), String>),
    Written(u32, CellKey, u32, Result<u64, String>),
}

pub fn encode(ents: &[Entity]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ents.len() * 256);
    for e in ents {
        append(&mut out, e);
    }
    out
}

fn append(out: &mut Vec<u8>, e: &Entity) {
    // (an Entity always serialises; the fallback keeps a line per entity whatever happens)
    if serde_json::to_writer(&mut *out, e).is_err() {
        out.extend_from_slice(b"{}");
    }
    out.push(b'\n');
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Entity>, String> {
    bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice::<Entity>(l).map_err(|e| format!("world store: bad entity record: {e}")))
        .collect()
}

fn worker(jobs: Receiver<Job>, done: Sender<Done>) {
    for job in jobs {
        let r = match job {
            Job::Encode(ep, k, rev, ents) => Done::Encoded(ep, k, rev, Arc::new(encode(&ents))),
            Job::Decode(ep, k, rev, src) => {
                let bytes = match src {
                    Src::Ram(b) => Ok(b),
                    Src::File(p) => std::fs::read(&p).map(Arc::new).map_err(|e| format!("cannot read {}: {e}", p.display())),
                };
                Done::Decoded(ep, k, rev, bytes.and_then(|b| decode(&b).map(|v| (v, b))))
            }
            Job::Write(ep, k, rev, path, bytes) => {
                let r = (|| {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
                    }
                    std::fs::write(&path, &*bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                    Ok(bytes.len() as u64)
                })();
                Done::Written(ep, k, rev, r)
            }
        };
        if done.send(r).is_err() {
            break;
        }
    }
}

/// What a journaled call did in the store: each entity it touched, as it was and as it is (None = not stored).
pub type Log = HashMap<u32, (Option<Entity>, Option<Entity>)>;

pub struct Store {
    /// Filled while a tool call that can be undone runs.
    pub log: Option<Log>,
    pub cells: HashMap<CellKey, Cell>,
    /// Which cell holds each entity kept in the store (live entities are not listed).
    ids: HashMap<u32, CellKey>,
    /// Highest entity id ever kept, so new ids stay unique even while the entity with the highest id is unloaded.
    pub max_id: u32,
    pub dir: PathBuf,
    epoch: u32,
    clock: u64,
    jobs: Option<Sender<Job>>,
    done: Option<Receiver<Done>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Cells with `want_live` (so a frame looks at those, not at every cell).
    wanting: std::collections::HashSet<CellKey>,
    /// Something changed since the last `maintain` (it is skipped otherwise: a still camera costs nothing).
    dirty: bool,
    last_budget: u64,
    /// Errors from the thread (a cell file that could not be written or read), for get_state and the console.
    pub errors: Vec<String>,
    /// Cells written to disk and read back, since the start.
    pub spills: u64,
    pub unspills: u64,
}

impl Drop for Store {
    fn drop(&mut self) {
        self.jobs = None; // the thread ends when its channel closes
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { log: None, cells: HashMap::new(), ids: HashMap::new(), max_id: 0, dir, epoch: 0, clock: 0, jobs: None, done: None, thread: None, wanting: Default::default(), dirty: false, last_budget: u64::MAX, errors: vec![], spills: 0, unspills: 0 }
    }

    fn send(&mut self, job: Job) {
        if self.jobs.is_none() {
            let (jtx, jrx) = crossbeam_channel::unbounded();
            let (dtx, drx) = crossbeam_channel::unbounded();
            // one plain thread: never the frame pool or rayon's global pool, which the frame needs
            self.thread = std::thread::Builder::new().name("world-store".into()).spawn(move || worker(jrx, dtx)).ok();
            self.jobs = Some(jtx);
            self.done = Some(drx);
        }
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }

    fn note(&mut self, id: u32, before: Option<Entity>, after: Option<Entity>) {
        if let Some(l) = &mut self.log {
            l.entry(id).or_insert((before, None)).1 = after;
        }
    }

    /// Forget everything (a new scene): the cell files go, and results still on their way are ignored.
    pub fn clear(&mut self) {
        if self.log.is_some() {
            let keys: Vec<CellKey> = self.cells.iter().filter(|(_, c)| !c.live && c.count > 0).map(|(k, _)| *k).collect();
            for x in keys.into_iter().filter_map(|k| self.read(k).ok()).flatten().collect::<Vec<_>>() {
                self.note(x.id, Some(x), None);
            }
        }
        self.cells.clear();
        self.ids.clear();
        self.wanting.clear();
        self.max_id = 0;
        self.epoch = self.epoch.wrapping_add(1);
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    pub fn path(&self, k: CellKey) -> PathBuf {
        self.dir.join(format!("{}_{}_{}_{}_{}.cell", k.body, k.layer, k.face, k.i, k.j))
    }

    fn touch(&mut self, k: CellKey) -> &mut Cell {
        self.clock += 1;
        self.dirty = true;
        let clock = self.clock;
        let c = self.cells.entry(k).or_insert_with(Cell::new);
        c.used = clock;
        c
    }

    /// Entities kept in the store (not live).
    pub fn stored_entities(&self) -> usize {
        self.ids.len()
    }

    pub fn contains(&self, id: u32) -> bool {
        self.ids.contains_key(&id)
    }

    pub fn cell_of(&self, id: u32) -> Option<CellKey> {
        self.ids.get(&id).copied()
    }

    /// Is this cell's content in the live list? (A cell never unloaded is.)
    pub fn is_live(&self, k: CellKey) -> bool {
        self.cells.get(&k).is_none_or(|c| c.live)
    }

    pub fn ram_bytes(&self) -> u64 {
        self.cells.values().map(|c| c.ram_bytes()).sum()
    }

    pub fn disk_bytes(&self) -> u64 {
        self.cells.values().map(|c| c.disk_bytes()).sum()
    }

    pub fn pending(&self) -> usize {
        self.cells.values().filter(|c| c.inflight.is_some()).count()
    }

    /// Take a live cell out of the live list: its entities (already removed from the live list by the caller)
    /// are kept here and encoded on the thread.
    pub fn unload(&mut self, k: CellKey, ents: Vec<Entity>, now: SimTime) {
        let epoch = self.epoch;
        for e in &ents {
            self.max_id = self.max_id.max(e.id);
        }
        let ids: Vec<u32> = ents.iter().map(|e| e.id).collect();
        if self.log.is_some() && self.is_live(k) {
            for x in &ents {
                self.note(x.id, None, Some(x.clone()));
            }
        }
        let c = self.touch(k);
        if !c.live {
            // (should not happen: a cell is unloaded once; keep what is there and add these)
            for e in ents {
                self.add(k, e);
            }
            return;
        }
        c.live = false;
        c.want_live = false;
        c.last_visit = Some(now);
        c.rev = c.rev.wrapping_add(1);
        c.count = ents.len() as u32;
        let rev = c.rev;
        if ents.is_empty() {
            c.data = Data::Empty;
        } else {
            let a = Arc::new(ents);
            c.data = Data::Decoded(a.clone(), None);
            c.inflight = Some((Op::Encode, rev));
            self.send(Job::Encode(epoch, k, rev, a));
        }
        for id in ids {
            self.ids.insert(id, k);
        }
    }

    /// Add one entity to a cell that is not live (spawned far away, or loaded from a save). Cheap: one line is
    /// appended to the cell's bytes (or to its file).
    pub fn add(&mut self, k: CellKey, e: Entity) {
        self.max_id = self.max_id.max(e.id);
        let id = e.id;
        if self.log.is_some() {
            self.note(id, None, Some(e.clone()));
        }
        let path = self.path(k);
        let mut failed = false;
        let c = self.touch(k);
        if c.live {
            // a cell that was live (or never seen) becomes a stored one holding just this
            c.live = false;
            c.want_live = false;
            c.data = Data::Empty;
            c.count = 0;
        }
        c.rev = c.rev.wrapping_add(1);
        c.count += 1;
        match &mut c.data {
            Data::Empty => {
                let mut b = vec![];
                append(&mut b, &e);
                c.data = Data::Ram(Arc::new(b));
            }
            Data::Ram(b) => append(Arc::make_mut(b), &e),
            Data::Decoded(v, b) => {
                Arc::make_mut(v).push(e);
                *b = None;
            }
            Data::Disk(n) => {
                use std::io::Write;
                let mut line = vec![];
                append(&mut line, &e);
                let ok = std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut f| f.write_all(&line)).is_ok();
                if ok {
                    *n += line.len() as u64;
                } else {
                    // the file is gone: nothing sensible to append to (should not happen); keep the entity anyway
                    failed = true;
                    c.data = Data::Ram(Arc::new(line));
                    c.count = 1;
                }
            }
        }
        if failed {
            self.errors.push(format!("cannot append to {}", path.display()));
        }
        self.ids.insert(id, k);
    }

    /// Read a stored cell's entities, wherever they are (decoding, or reading its file, right here).
    pub fn read(&self, k: CellKey) -> Result<Vec<Entity>, String> {
        let Some(c) = self.cells.get(&k) else { return Ok(vec![]) };
        if c.live {
            return Ok(vec![]);
        }
        match &c.data {
            Data::Empty => Ok(vec![]),
            Data::Decoded(v, _) => Ok((**v).clone()),
            Data::Ram(b) => decode(b),
            Data::Disk(_) => decode(&std::fs::read(self.path(k)).map_err(|e| format!("cannot read {}: {e}", self.path(k).display()))?),
        }
    }

    /// One stored entity by id.
    pub fn get(&self, id: u32) -> Option<Entity> {
        let k = self.cell_of(id)?;
        self.read(k).ok()?.into_iter().find(|e| e.id == id)
    }

    /// Change a stored cell's entities in place (for tools that edit unloaded entities). `f` may change, add
    /// or remove entities; the id index follows. Entities `f` adds must belong to this cell.
    pub fn edit<R>(&mut self, k: CellKey, f: impl FnOnce(&mut Vec<Entity>) -> R) -> Result<R, String> {
        if self.is_live(k) {
            return Err(format!("cell {k} is live"));
        }
        let mut ents = self.read(k)?;
        let before: Vec<u32> = ents.iter().map(|e| e.id).collect();
        let was = self.log.is_some().then(|| ents.clone());
        let r = f(&mut ents);
        if let Some(was) = was {
            let now: HashMap<u32, &Entity> = ents.iter().map(|x| (x.id, x)).collect();
            for x in was {
                // (most of the cell is usually left alone)
                match now.get(&x.id) {
                    Some(n) if crate::editor::hash::fingerprint(&x) == crate::editor::hash::fingerprint(n) => {}
                    n => self.note(x.id, Some(x.clone()), n.map(|n| (*n).clone())),
                }
            }
        }
        for id in before {
            if self.ids.get(&id) == Some(&k) {
                self.ids.remove(&id);
            }
        }
        for e in &ents {
            self.ids.insert(e.id, k);
            self.max_id = self.max_id.max(e.id);
        }
        let was_disk = matches!(self.cells.get(&k).map(|c| &c.data), Some(Data::Disk(_)));
        if was_disk {
            let _ = std::fs::remove_file(self.path(k));
        }
        let c = self.touch(k);
        c.rev = c.rev.wrapping_add(1);
        c.count = ents.len() as u32;
        c.data = match &c.data {
            // (keep a decoded list decoded: it is on its way in or out)
            Data::Decoded(..) => Data::Decoded(Arc::new(ents), None),
            _ if ents.is_empty() => Data::Empty,
            _ => Data::Ram(Arc::new(encode(&ents))),
        };
        Ok(r)
    }

    /// Ask for a cell to become live. Returns true when it is ready to be taken (`take_live`).
    pub fn request_load(&mut self, k: CellKey) -> bool {
        let epoch = self.epoch;
        let path = self.path(k);
        let Some(c) = self.cells.get_mut(&k) else { return false };
        if c.live {
            return false;
        }
        if !c.want_live {
            c.want_live = true;
            self.wanting.insert(k);
            self.dirty = true;
        }
        match &c.data {
            Data::Empty | Data::Decoded(..) => true,
            Data::Ram(b) => {
                if c.inflight.is_none_or(|(op, _)| op != Op::Decode) {
                    let job = Job::Decode(epoch, k, c.rev, Src::Ram(b.clone()));
                    c.inflight = Some((Op::Decode, c.rev));
                    self.send(job);
                }
                false
            }
            Data::Disk(_) => {
                if c.inflight.is_none_or(|(op, _)| op != Op::Decode) {
                    let job = Job::Decode(epoch, k, c.rev, Src::File(path));
                    c.inflight = Some((Op::Decode, c.rev));
                    self.send(job);
                }
                false
            }
        }
    }

    /// The streamer no longer wants this cell (it moved away before the load finished).
    pub fn cancel_load(&mut self, k: CellKey) {
        if let Some(c) = self.cells.get_mut(&k)
            && !c.live {
                c.want_live = false;
                self.dirty = true;
            }
        self.wanting.remove(&k);
    }

    pub fn is_ready(&self, k: CellKey) -> bool {
        self.cells.get(&k).is_some_and(|c| !c.live && c.want_live && matches!(c.data, Data::Empty | Data::Decoded(..)))
    }

    /// Cells whose load is done, waiting to be applied.
    pub fn ready(&self) -> Vec<(CellKey, u32)> {
        self.wanting.iter().filter(|k| self.is_ready(**k)).map(|k| (*k, self.cells[k].count)).collect()
    }

    /// Cells the streamer has asked for and not yet taken.
    pub fn wanting(&self) -> impl Iterator<Item = &CellKey> {
        self.wanting.iter()
    }

    /// Make a ready cell live: its entities leave the store and go to the caller (for the live list).
    pub fn take_live(&mut self, k: CellKey) -> Option<(Vec<Entity>, Option<SimTime>)> {
        if !self.is_ready(k) {
            return None;
        }
        let c = self.touch(k);
        let ents = match std::mem::replace(&mut c.data, Data::Empty) {
            Data::Decoded(v, _) => Arc::try_unwrap(v).unwrap_or_else(|v| (*v).clone()),
            _ => vec![],
        };
        c.live = true;
        c.want_live = false;
        c.count = 0;
        c.rev = c.rev.wrapping_add(1);
        c.inflight = None;
        let last = c.last_visit;
        self.wanting.remove(&k);
        for e in &ents {
            self.ids.remove(&e.id);
            if self.log.is_some() {
                self.note(e.id, Some(e.clone()), None);
            }
        }
        Some((ents, last))
    }

    /// Record a cell's last visit from a save (creates a live record if the cell has none).
    pub fn set_last_visit(&mut self, k: CellKey, t: SimTime) {
        self.cells.entry(k).or_insert_with(Cell::new).last_visit = Some(t);
    }

    /// Apply what the thread finished, then keep RAM under `ram_budget` bytes by spilling the least recently
    /// used cells to disk. Cheap when there is nothing to do. With `block`, waits until no work is in flight
    /// (tests, saves).
    pub fn pump(&mut self, ram_budget: u64, block: bool) {
        loop {
            self.receive(block && self.pending() > 0);
            self.maintain(ram_budget);
            if !block || self.pending() == 0 {
                break;
            }
        }
    }

    fn receive(&mut self, block: bool) {
        let Some(rx) = self.done.clone() else { return };
        let mut first = block;
        loop {
            let msg = if first {
                first = false;
                match rx.recv_timeout(std::time::Duration::from_secs(10)) {
                    Ok(m) => m,
                    Err(_) => break,
                }
            } else {
                match rx.try_recv() {
                    Ok(m) => m,
                    Err(_) => break,
                }
            };
            self.apply(msg);
        }
    }

    fn apply(&mut self, msg: Done) {
        self.dirty = true;
        let epoch = self.epoch;
        let (ep, k, rev) = match &msg {
            Done::Encoded(e, k, r, _) | Done::Decoded(e, k, r, _) | Done::Written(e, k, r, _) => (*e, *k, *r),
        };
        if ep != epoch {
            return;
        }
        let path = self.path(k);
        let Some(c) = self.cells.get_mut(&k) else { return };
        let current = c.rev == rev && !c.live;
        // whatever the result, this cell's work is done (a stale result is asked for again when still wanted)
        if c.inflight.is_some_and(|(_, r)| r == rev) {
            c.inflight = None;
        }
        match msg {
            Done::Encoded(.., bytes) => {
                if current && let Data::Decoded(_, b) = &mut c.data {
                    *b = Some(bytes);
                    if !c.want_live {
                        c.data = Data::Ram(b.take().unwrap_or_default());
                    }
                }
            }
            Done::Decoded(.., r) => match r {
                Ok((ents, bytes)) if current && matches!(c.data, Data::Ram(_) | Data::Disk(_)) => {
                    if matches!(c.data, Data::Disk(_)) {
                        self.unspills += 1;
                        let _ = std::fs::remove_file(&path);
                    }
                    c.data = Data::Decoded(Arc::new(ents), Some(bytes));
                }
                Ok(_) => {}
                Err(e) => self.errors.push(format!("cell {k}: {e}")),
            },
            Done::Written(.., r) => match r {
                Ok(n) if current && matches!(c.data, Data::Ram(_)) && !c.want_live => {
                    c.data = Data::Disk(n);
                    self.spills += 1;
                }
                Ok(_) => {}
                Err(e) => self.errors.push(format!("cell {k}: {e}")),
            },
        }
        if self.errors.len() > 64 {
            self.errors.drain(..32);
        }
    }

    fn maintain(&mut self, ram_budget: u64) {
        if !std::mem::take(&mut self.dirty) && ram_budget >= self.last_budget {
            self.last_budget = ram_budget;
            return;
        }
        self.last_budget = ram_budget;
        let epoch = self.epoch;
        // decoded cells nobody wants any more go back to bytes: kept ones as they were, edited ones encoded again
        let mut jobs = vec![];
        for (k, c) in self.cells.iter_mut() {
            if c.live || c.want_live || c.inflight.is_some() {
                continue;
            }
            if let Data::Decoded(v, b) = &c.data {
                if let Some(b) = b {
                    c.data = Data::Ram(b.clone());
                } else {
                    c.inflight = Some((Op::Encode, c.rev));
                    jobs.push(Job::Encode(epoch, *k, c.rev, v.clone()));
                }
            }
        }
        // over the budget: spill the least recently used cells in RAM
        let ram = self.ram_bytes();
        if ram > ram_budget {
            let mut lru: Vec<(u64, CellKey, u64)> =
                self.cells.iter().filter(|(_, c)| !c.live && !c.want_live && c.inflight.is_none() && matches!(c.data, Data::Ram(_))).map(|(k, c)| (c.used, *k, c.ram_bytes())).collect();
            lru.sort_unstable();
            let mut over = ram - ram_budget;
            for (_, k, n) in lru {
                if over == 0 {
                    break;
                }
                let path = self.path(k);
                let c = self.cells.get_mut(&k).unwrap();
                if let Data::Ram(b) = &c.data {
                    c.inflight = Some((Op::Write, c.rev));
                    jobs.push(Job::Write(epoch, k, c.rev, path, b.clone()));
                }
                over = over.saturating_sub(n);
            }
        }
        for j in jobs {
            self.send(j);
        }
    }

    /// Every stored entity (for saves), reading spilled cells from disk.
    pub fn all_entities(&self) -> Vec<Entity> {
        let mut keys: Vec<CellKey> = self.cells.iter().filter(|(_, c)| !c.live && c.count > 0).map(|(k, _)| *k).collect();
        keys.sort_unstable();
        let mut out = Vec::with_capacity(self.ids.len());
        for k in keys {
            match self.read(k) {
                Ok(v) => out.extend(v),
                Err(e) => log::error!("world store: {e}"),
            }
        }
        out
    }

    /// Take every stored entity back out (streaming turned off, or the grid changed): all cells become live.
    pub fn drain_all(&mut self) -> Vec<Entity> {
        let out = self.all_entities();
        let visits: Vec<(CellKey, SimTime)> = self.cells.iter().filter_map(|(k, c)| c.last_visit.map(|t| (*k, t))).collect();
        let max_id = self.max_id;
        self.clear();
        self.max_id = max_id;
        for (k, t) in visits {
            self.set_last_visit(k, t);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(i: u32) -> CellKey {
        CellKey { body: 0, layer: 0, face: 2, i, j: 7 }
    }

    fn ent(id: u32) -> Entity {
        Entity { id, name: format!("e{id}"), position: [id as f32, 1.0, 2.0], tags: vec!["t".into()], data: serde_json::json!({"hp": id}), ..Default::default() }
    }

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("autbot-store-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    const NOW: SimTime = SimTime { day: 2.0, time: 6.0 };

    #[test]
    fn encode_round_trip() {
        let v: Vec<Entity> = (1..50).map(ent).collect();
        let back = decode(&encode(&v)).unwrap();
        assert_eq!(serde_json::to_value(&v).unwrap(), serde_json::to_value(&back).unwrap());
        assert!(decode(b"").unwrap().is_empty());
        assert!(decode(b"{bad\n").is_err());
    }

    #[test]
    fn unload_lookup_edit_and_load_back() {
        let mut s = store("cycle");
        assert!(s.is_live(key(1)), "unseen cells are live");
        s.unload(key(1), (1..=10).map(ent).collect(), NOW);
        assert!(!s.is_live(key(1)));
        assert_eq!(s.stored_entities(), 10);
        assert_eq!(s.max_id, 10);
        // readable while the encoding is still on its way, and after
        assert_eq!(s.get(3).unwrap().name, "e3");
        s.pump(u64::MAX, true);
        assert!(matches!(s.cells[&key(1)].data, Data::Ram(_)));
        assert_eq!(s.get(7).unwrap().data["hp"], 7);
        // edit an unloaded entity, delete one, add one
        s.edit(key(1), |v| {
            v.iter_mut().find(|e| e.id == 4).unwrap().name = "renamed".into();
            v.retain(|e| e.id != 5);
        })
        .unwrap();
        s.add(key(1), ent(42));
        assert_eq!(s.get(4).unwrap().name, "renamed");
        assert!(s.get(5).is_none() && !s.contains(5));
        assert_eq!(s.get(42).unwrap().id, 42);
        assert_eq!(s.stored_entities(), 10);
        assert_eq!(s.max_id, 42);
        // load it back
        assert!(!s.request_load(key(1)));
        s.pump(u64::MAX, true);
        assert!(s.is_ready(key(1)));
        let (ents, last) = s.take_live(key(1)).unwrap();
        assert_eq!(ents.len(), 10);
        assert_eq!(last, Some(NOW));
        assert!(s.is_live(key(1)));
        assert_eq!(s.stored_entities(), 0);
        assert!(ents.iter().any(|e| e.name == "renamed"));
    }

    #[test]
    fn add_to_unseen_cell_and_empty_cells() {
        let mut s = store("add");
        s.add(key(3), ent(9));
        assert!(!s.is_live(key(3)));
        assert_eq!(s.read(key(3)).unwrap().len(), 1);
        s.unload(key(4), vec![], NOW);
        assert!(s.request_load(key(4)), "an empty cell is ready at once");
        assert_eq!(s.take_live(key(4)).unwrap().0.len(), 0);
    }

    #[test]
    fn spill_to_disk_and_back() {
        let mut s = store("spill");
        for c in 0..8 {
            s.unload(key(c), (c * 100 + 1..=c * 100 + 50).map(ent).collect(), NOW);
        }
        s.pump(u64::MAX, true);
        let all = s.ram_bytes();
        assert!(all > 0 && s.disk_bytes() == 0);
        // a budget of a quarter: the oldest cells go to disk
        s.pump(all / 4, true);
        assert!(s.ram_bytes() <= all / 4, "{} > {}", s.ram_bytes(), all / 4);
        assert!(s.disk_bytes() > 0);
        assert!(s.spills >= 5);
        assert_eq!(s.cells[&key(0)].state(), "disk", "least recently used first");
        assert!(s.path(key(0)).exists());
        // lookups and edits still work on spilled cells
        assert_eq!(s.get(25).unwrap().name, "e25");
        s.add(key(0), ent(77));
        assert_eq!(s.get(77).unwrap().id, 77, "appended to the file");
        s.edit(key(0), |v| v.iter_mut().for_each(|e| e.emissive = 2.0)).unwrap();
        assert_eq!(s.get(1).unwrap().emissive, 2.0);
        // a spilled cell comes back on demand
        let spilled = s.cells.iter().find(|(_, c)| c.state() == "disk").map(|(k, _)| *k).unwrap();
        s.request_load(spilled);
        s.pump(u64::MAX, true);
        let (ents, _) = s.take_live(spilled).unwrap();
        assert_eq!(ents.len(), 50);
        assert!(s.unspills >= 1);
        assert!(!s.path(spilled).exists());
        // saves see everything, spilled or not
        assert_eq!(s.all_entities().len(), 8 * 50 + 1 - 50);
        let dir = s.dir.clone();
        drop(s);
        assert!(!dir.exists(), "the cache folder goes with the store");
    }

    #[test]
    fn cancelled_load_goes_back_without_reencoding() {
        let mut s = store("cancel");
        s.unload(key(1), (1..=5).map(ent).collect(), NOW);
        s.pump(u64::MAX, true);
        s.request_load(key(1));
        s.pump(u64::MAX, true);
        assert!(s.is_ready(key(1)));
        s.cancel_load(key(1));
        s.pump(u64::MAX, true);
        assert_eq!(s.cells[&key(1)].state(), "ram");
        assert_eq!(s.stored_entities(), 5);
    }

    #[test]
    fn stale_results_are_dropped() {
        let mut s = store("stale");
        s.unload(key(1), (1..=5).map(ent).collect(), NOW);
        s.pump(u64::MAX, true);
        // a load in flight, then an edit: the decoded result is for the old data and must not win
        s.request_load(key(1));
        s.edit(key(1), |v| v.push(ent(99))).unwrap();
        s.pump(u64::MAX, true);
        // asked again (the streamer does this every frame) it comes back with the edit
        s.request_load(key(1));
        s.pump(u64::MAX, true);
        let (ents, _) = s.take_live(key(1)).unwrap();
        assert!(ents.iter().any(|e| e.id == 99), "{:?}", ents.iter().map(|e| e.id).collect::<Vec<_>>());
        // results from before a clear are ignored
        s.unload(key(2), (1..=5).map(ent).collect(), NOW);
        s.clear();
        s.pump(u64::MAX, true);
        assert!(s.cells.is_empty());
    }

    #[test]
    fn drain_keeps_visits() {
        let mut s = store("drain");
        s.unload(key(1), (1..=3).map(ent).collect(), NOW);
        s.add(key(2), ent(10));
        let all = s.drain_all();
        assert_eq!(all.len(), 4);
        assert_eq!(s.stored_entities(), 0);
        assert!(s.is_live(key(1)));
        assert_eq!(s.cells[&key(1)].last_visit, Some(NOW));
        assert_eq!(s.max_id, 10);
    }
}
