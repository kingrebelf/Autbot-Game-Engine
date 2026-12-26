//! Terrain edits with a spatial index, so that a height query only visits the edits that reach it.
//!
//! A terrain edit (`procgen::Stamp`) changes the ground inside a circle. Before this module every height query, on
//! the CPU and in the shaders, looped over every edit, and so their number was capped at 128. A city needs thousands
//! (a flatten per plot, a string of them along each road), and a height query is made for every terrain vertex,
//! every plant and every step of the player, so the loop has to visit only the edits near the point.
//!
//! The index is a hash grid of 3D cells, 64 m on a side, of the body-fixed position. A cell is keyed by the integer
//! part of a `WPos` shifted right by 6 (exact at any planet radius: no f32 rounding decides which cell a point is
//! in). Each edit is listed in every cell that the box round its reach overlaps (radius plus falloff, plus 2 m for
//! rounding). An edit whose box would cover more than `BIG_CELLS` cells (a 300 m town clearing) goes in a second,
//! coarse grid of 1024 m cells instead, and a huge one (a 5 km flatten) in a third of 16 km cells, all kept in the
//! same table; one too big even for that in a short list that every query checks. A query looks up its cell in
//! each grid that has edits.
//!
//! Order matters: a flatten blends towards its height from what the edits before it made, so edits must apply in
//! the order they were made. Each cell lists its edits in that order, and a query merges the cell's list with the
//! big list by index; an edit that does not reach the point changes nothing, so skipping it gives the same result,
//! to the bit, as the old loop over all of them (`tests::grid_matches_the_plain_loop`).
//!
//! The same table goes to the GPU (`GpuEdits`, `stamp_height` and `edit_iter` in shaders/planet.wgsl): one storage
//! buffer holds a small header, the cirque lakes and volcanoes, the edits, the hash table and the index lists. The
//! CPU and GPU use the same cell size, key and hash, so the two can be compared entry by entry.
//!
//! Edits added one at a time (an agent's `batch` of 5000 `edit_terrain` calls) go to a short tail that queries
//! check one by one; the grid is rebuilt only when the tail passes `TAIL_MAX`, so adding N edits costs N/64
//! rebuilds rather than N.

use crate::procgen::{Stamp, WPos};
use glam::IVec3;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Three grids: fine cells 2^6 = 64 m on a side, where a typical plot or road edit (10-30 m radius) touches 1 to 8
/// cells and a cell holds the edits of a few plots, so a query visits a handful; coarse cells 2^10 = 1024 m for the
/// edits too big for the fine ones (town and field clearings, 100 m to 1.5 km across); and 2^14 = 16 km cells for
/// the huge ones (a 5 km flatten). A grid with no edits is not looked up (`Grid::levels`).
pub const CELL_LOG2: [i32; 3] = [6, 10, 14];
/// An edit goes to the first grid in which its box covers at most this many cells (4 x 4 x 4), or else to the big
/// list that every query checks: edits of more than about 25 km, which should not exist.
pub const BIG_CELLS: i64 = 64;
/// Edits added one by one wait in a tail of at most this many (checked one by one, like the old loop) before the
/// grid is rebuilt to hold them. Sets this small are not indexed at all.
pub const TAIL_MAX: usize = 64;
/// Set on the high word of an occupied table entry.
const OCCUPIED: u32 = 0x8000_0000;
/// Each axis of a cell keeps 19 bits (wrapping every 2^19 x 64 m = 33,500 km). Two cells that wrap onto one key
/// share a bucket holding both their edits: still exact, just slower, and only on bodies far bigger than the Earth.
const AXIS_MASK: u32 = 0x7_FFFF;

/// Far enough from an edit's centre that it no longer changes the height or the plants: the height blend ends at
/// radius + falloff (at least 0.01), the vegetation mask at radius + falloff / 2 + 2 m (planet.wgsl
/// vegetation_mask). Plus 2 m for the f32 arithmetic of the distance and a fraction a shader may not have wrapped.
pub fn reach(st: &Stamp) -> f64 {
    let length = st.road.map_or(0.0, |[x, y, z, _]| glam::Vec3::new(x, y, z).length());
    length as f64 + st.radius.max(0.0) as f64 + (st.falloff.max(0.01) as f64).max(st.falloff as f64 * 0.5 + 2.0) + 2.0
}

/// The cell of a point in grid `level`: its integer metres, shifted (arithmetic, so it floors below zero).
#[inline]
pub fn cell_of(p: WPos, level: usize) -> IVec3 {
    let l = CELL_LOG2[level];
    IVec3::new(p.i.x >> l, p.i.y >> l, p.i.z >> l)
}

/// The 63-bit key of a cell of grid `level` on GPU body `body` (0..8): x and the low 13 bits of y in the low word;
/// the rest of y, z, the level and the body in the high word. Twin of `edit_key` in planet.wgsl.
#[inline]
pub fn cell_key(c: IVec3, level: usize, body: u32) -> (u32, u32) {
    let (x, y, z) = (c.x as u32 & AXIS_MASK, c.y as u32 & AXIS_MASK, c.z as u32 & AXIS_MASK);
    (x | y << 19, (y >> 13) | z << 6 | (level as u32) << 25 | (body & 7) << 28 | OCCUPIED)
}

/// Where a key starts looking in the table. Twin of `stamp_slot` in planet.wgsl (u32 arithmetic only).
#[inline]
pub fn slot_hash(lo: u32, hi: u32) -> u32 {
    let mut h = lo.wrapping_mul(0x9e37_79b1) ^ hi.wrapping_add(0x7f4a_7c15).wrapping_mul(0x85eb_ca77);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// The grid an edit goes in and the range of its cells there that it can reach, or None for the big list.
fn cell_box(st: &Stamp) -> Option<(usize, IVec3, IVec3)> {
    let r = reach(st);
    let c = st.center.i.as_dvec3() + st.center.f.as_dvec3();
    let lo = (c - r).floor();
    let hi = (c + r).floor();
    for (level, l) in CELL_LOG2.iter().enumerate() {
        let cl = |v: f64| ((v as i64) >> l) as i32;
        let (a, b) = (IVec3::new(cl(lo.x), cl(lo.y), cl(lo.z)), IVec3::new(cl(hi.x), cl(hi.y), cl(hi.z)));
        let n = (b - a + IVec3::ONE).as_i64vec3();
        if n.x * n.y * n.z <= BIG_CELLS {
            return Some((level, a, b));
        }
    }
    None
}

/// The hash grid over a list of edits, in the layout the GPU reads (see the module notes).
#[derive(Clone, Debug, Default)]
pub struct Grid {
    /// open addressing, linear probing, at most half full: (key low, key high | OCCUPIED, first, count); empty = 0
    pub table: Vec<[u32; 4]>,
    /// the edits of each cell (indices, ascending), one run per table entry
    pub idx: Vec<u32>,
    /// edits too big for the cells (indices, ascending)
    pub big: Vec<u32>,
    /// bit l set: grid level l has edits
    pub levels: u32,
}

impl Grid {
    /// Index `items`: (GPU body, edit, index). Indices must ascend.
    pub fn build<'a>(items: impl Iterator<Item = (u32, &'a Stamp, u32)>) -> Grid {
        let mut pairs: Vec<(u64, u32)> = vec![];
        let mut big = vec![];
        let mut levels = 0u32;
        for (body, st, k) in items {
            let Some((level, a, b)) = cell_box(st) else {
                big.push(k);
                continue;
            };
            levels |= 1 << level;
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let (lo, hi) = cell_key(IVec3::new(x, y, z), level, body);
                        pairs.push(((hi as u64) << 32 | lo as u64, k));
                    }
                }
            }
        }
        // (by key, then by index: each cell's run keeps the edits in the order they were made)
        if pairs.len() < 20_000 {
            pairs.sort_unstable();
        } else {
            // (a start world full of towns: most of the time an edit takes to show)
            use rayon::prelude::*;
            crate::engine::frame_pool().install(|| pairs.par_sort_unstable());
        }
        pairs.dedup();
        let cells = pairs.chunk_by(|a, b| a.0 == b.0).count();
        let size = (cells * 2).next_power_of_two().max(16);
        let mask = size as u32 - 1;
        let mut table = vec![[0u32; 4]; size];
        let mut idx = Vec::with_capacity(pairs.len());
        for run in pairs.chunk_by(|a, b| a.0 == b.0) {
            let (lo, hi) = (run[0].0 as u32, (run[0].0 >> 32) as u32);
            let mut s = slot_hash(lo, hi) & mask;
            while table[s as usize][1] & OCCUPIED != 0 {
                s = (s + 1) & mask;
            }
            table[s as usize] = [lo, hi, idx.len() as u32, run.len() as u32];
            idx.extend(run.iter().map(|p| p.1));
        }
        Grid { table, idx, big, levels }
    }

    /// The run of edits listed in cell `c` of grid `level` on `body` (empty if none).
    #[inline]
    pub fn cell(&self, c: IVec3, level: usize, body: u32) -> &[u32] {
        if self.levels & 1 << level == 0 {
            return &[];
        }
        let (lo, hi) = cell_key(c, level, body);
        let mask = self.table.len() as u32 - 1;
        let mut s = slot_hash(lo, hi) & mask;
        loop {
            let e = &self.table[s as usize];
            if e[1] & OCCUPIED == 0 {
                return &[];
            }
            if e[0] == lo && e[1] == hi {
                return &self.idx[e[2] as usize..(e[2] + e[3]) as usize];
            }
            s = (s + 1) & mask;
        }
    }

    fn bytes(&self) -> usize {
        self.table.len() * 16 + (self.idx.len() + self.big.len()) * 4
    }
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

/// One body's compiled terrain edits, in the order they were made, with their spatial index. Cheap to share
/// (`Arc<Stamps>`) with the threads that build plants, rocks and navigation; never changed in place: adding an edit
/// makes a new one (`pushed`) that shares the grid.
#[derive(Clone, Debug)]
pub struct Stamps {
    list: Vec<Stamp>,
    /// indexes `list[..grid_n]`; the rest is the tail, checked one by one
    grid: Arc<Grid>,
    grid_n: usize,
    /// a hash of the edits (fold over all of them in order), for caches keyed by the ground
    hash: u64,
    /// unique per value made (a new number for every change), for caches that must notice a change
    generation: u64,
    /// the `generation` of the list this one grew from by adding edits at its end, and nothing else (`added_since`)
    root: u64,
}

impl Default for Stamps {
    fn default() -> Self {
        Stamps::new(vec![])
    }
}

impl std::ops::Deref for Stamps {
    type Target = [Stamp];
    fn deref(&self) -> &[Stamp] {
        &self.list
    }
}

impl<'a> IntoIterator for &'a Stamps {
    type Item = &'a Stamp;
    type IntoIter = std::slice::Iter<'a, Stamp>;
    fn into_iter(self) -> Self::IntoIter {
        self.list.iter()
    }
}

fn fold_hash(mut h: u64, st: &Stamp) -> u64 {
    for v in [st.center.i.x as u32, st.center.i.y as u32, st.center.i.z as u32, st.center.f.x.to_bits(), st.center.f.y.to_bits(), st.center.f.z.to_bits(), st.radius.to_bits(), st.height.to_bits(), st.kind.to_bits(), st.falloff.to_bits()] {
        h = (h ^ v as u64).wrapping_mul(0x100_0000_01b3);
    }
    if let Some(road) = st.road {
        for v in road {
            h = (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

const HASH0: u64 = 0xcbf2_9ce4_8422_2325;

impl Stamps {
    /// Index a whole list at once (loading a scene, rebuilding after an undo).
    pub fn new(list: Vec<Stamp>) -> Stamps {
        let hash = list.iter().fold(HASH0, fold_hash);
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        let mut s = Stamps { list, grid: Arc::new(Grid::default()), grid_n: 0, hash, generation, root: generation };
        if s.list.len() > TAIL_MAX {
            s.reindex();
        }
        s
    }

    fn reindex(&mut self) {
        self.grid = Arc::new(Grid::build(self.list.iter().enumerate().map(|(k, st)| (0, st, k as u32))));
        self.grid_n = self.list.len();
    }

    /// These edits and one more after them. The grid is shared, the new edit waits in the tail until it is full.
    pub fn pushed(&self, st: Stamp) -> Stamps {
        let mut list = Vec::with_capacity(self.list.len() + 1);
        list.extend_from_slice(&self.list);
        list.push(st);
        let mut s = Stamps { list, grid: self.grid.clone(), grid_n: self.grid_n, hash: fold_hash(self.hash, &st), generation: GENERATION.fetch_add(1, Ordering::Relaxed), root: self.root };
        if s.list.len() - s.grid_n > TAIL_MAX {
            s.reindex();
        }
        s
    }

    /// These edits without the last one (undo). Cheap while the last one is still in the tail.
    pub fn popped(&self) -> Stamps {
        let mut list = self.list.clone();
        list.pop();
        if list.len() < self.grid_n {
            return Stamps::new(list);
        }
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        Stamps { hash: list.iter().fold(HASH0, fold_hash), list, grid: self.grid.clone(), grid_n: self.grid_n, generation, root: generation }
    }

    /// Which list this one grew from (see `added_since`).
    pub fn root(&self) -> u64 {
        self.root
    }

    /// The edits added since this list had `root` and `len` edits; None if anything else happened to it.
    pub fn added_since(&self, root: u64, len: usize) -> Option<&[Stamp]> {
        if self.root == root { self.list.get(len..) } else { None }
    }

    /// No edits, shared (for queries of the bare ground).
    pub fn none() -> &'static Stamps {
        static NONE: std::sync::OnceLock<Stamps> = std::sync::OnceLock::new();
        NONE.get_or_init(Stamps::default)
    }

    /// A hash of the edits (same edits in the same order, same hash).
    pub fn content_hash(&self) -> u64 {
        self.hash
    }

    /// A number no other `Stamps` value has had: changes with every edit, even when an allocation is reused.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The edits that may reach `p`, in the order they were made. Those that do not reach it change nothing there,
    /// so applying only these gives exactly what applying all of them would.
    #[inline]
    pub fn near(&self, p: WPos) -> Near<'_> {
        if self.grid_n == 0 {
            return Near { list: &self.list, runs: [&[]; 4], tail: 0 };
        }
        let g = &self.grid;
        Near { list: &self.list, runs: [g.cell(cell_of(p, 0), 0, 0), g.cell(cell_of(p, 1), 1, 0), g.cell(cell_of(p, 2), 2, 0), &g.big], tail: self.grid_n }
    }
}

/// See `Stamps::near`: the runs of the point's cells in the three grids and the big list merged by index, then the tail.
pub struct Near<'a> {
    list: &'a [Stamp],
    runs: [&'a [u32]; 4],
    tail: usize,
}

impl<'a> Iterator for Near<'a> {
    type Item = &'a Stamp;
    #[inline]
    fn next(&mut self) -> Option<&'a Stamp> {
        let mut best = usize::MAX;
        let mut k = u32::MAX;
        for (r, run) in self.runs.iter().enumerate() {
            if let Some(&i) = run.first() {
                if i < k {
                    (k, best) = (i, r);
                }
            }
        }
        if best == usize::MAX {
            let t = self.list.get(self.tail)?;
            self.tail += 1;
            return Some(t);
        }
        self.runs[best] = &self.runs[best][1..];
        Some(&self.list[k as usize])
    }
}

/// Records before the edits in the GPU buffer: cirque lakes in 0..256, volcanoes in 256..512 (planet.wgsl
/// STAMP_SPECIALS, STAMP_VOLC0). They change as the camera moves and are written every frame; the edits only when
/// they change.
pub const GPU_SPECIALS: usize = 512;
pub const GPU_VOLC0: usize = 256;
/// vec4u words of header before the records: (edits, lakes, volcanoes, table mask), (table offset, index offset,
/// first word of the big list, its length), (grid levels in use, 0, 0, 0)
pub const GPU_HEAD: usize = 3;

/// The edits of the bodies being drawn, with their grid, ready for the stamps buffer (see `Renderer::write_stamp_edits`).
#[derive(Default)]
pub struct GpuEdits {
    pub edits: Vec<crate::procgen::GpuStamp>,
    roads: Vec<[f32; 4]>,
    pub grid: Grid,
}

/// Edits the GPU's buffer has room for after those it was made with. Every query of a height there checks each of
/// them, so they are few; the next edit after them has the whole buffer made again.
pub const GPU_SPARE: usize = 16;

/// Where the next edits go in a buffer laid out by `GpuEdits::words`: adding one is a few small writes, making the
/// buffer again was 30 to 50 ms in a world full of towns. An added edit goes on the list of big ones, which every query
/// checks (in the order they were made, as always).
#[derive(Clone, Debug)]
pub struct GpuTail {
    edits: usize,
    edits_at: usize,
    roads: usize,
    roads_at: usize,
    /// first free index word (from the start of the buffer, in words)
    word_at: usize,
    big: usize,
    left: usize,
}

impl GpuTail {
    /// Add edit `s` of GPU body `body`: what to write, as (first word, words). None: no room.
    pub fn add(&mut self, body: u32, s: &Stamp) -> Option<Vec<(usize, Vec<u32>)>> {
        self.left = self.left.checked_sub(1)?;
        let mut out = vec![];
        let road = s.road.map_or(0.0, |v| {
            out.push(((self.roads_at + self.roads) * 4, bytemuck::cast_slice(&v).to_vec()));
            self.roads += 1;
            self.roads as f32
        });
        out.push(((self.edits_at + 3 * self.edits) * 4, bytemuck::cast_slice(bytemuck::bytes_of(&gpu_stamp(body, s, road))).to_vec()));
        out.push((self.word_at, vec![self.edits as u32]));
        self.edits += 1;
        self.word_at += 1;
        self.big += 1;
        Some(out)
    }

    /// How many edits there are now, and how many on the list of big ones (header words 0 and 7).
    pub fn counts(&self) -> (u32, u32) {
        (self.edits as u32, self.big as u32)
    }

    pub fn room(&self) -> usize {
        self.left
    }
}

fn gpu_stamp(body: u32, s: &Stamp, road: f32) -> crate::procgen::GpuStamp {
    crate::procgen::GpuStamp { ci: [s.center.i.x, s.center.i.y, s.center.i.z, body as i32], cf: [s.center.f.x, s.center.f.y, s.center.f.z, s.radius], p: [s.height, s.kind, s.falloff, road] }
}

impl GpuEdits {
    /// The places in `words` where further edits go.
    pub fn tail(&self) -> GpuTail {
        let (edits_at, roads_at, _, idx_at) = self.places();
        GpuTail { edits: self.edits.len(), edits_at, roads: self.roads.len(), roads_at, word_at: idx_at * 4 + self.grid.idx.len() + self.grid.big.len(), big: self.grid.big.len(), left: GPU_SPARE }
    }

    /// Where the edits, the far ends of roads, the table and the index words start.
    fn places(&self) -> (usize, usize, usize, usize) {
        let edits_at = GPU_HEAD + 3 * GPU_SPECIALS;
        let roads_at = edits_at + 3 * (self.edits.len() + GPU_SPARE);
        let table_at = roads_at + self.roads.len() + GPU_SPARE;
        (edits_at, roads_at, table_at, table_at + self.grid.table.len())
    }

    /// `bodies`: (GPU body index, its edits), in GPU body order. The GPU body index rides in each record and key.
    pub fn build(bodies: &[(u32, &Stamps)]) -> GpuEdits {
        let mut edits = vec![];
        let mut roads = vec![];
        for (gi, st) in bodies {
            for s in st.iter() {
                let road = s.road.map_or(0.0, |v| {
                    roads.push(v);
                    roads.len() as f32
                });
                edits.push(gpu_stamp(*gi, s, road));
            }
        }
        let mut k = 0u32;
        let items = bodies.iter().flat_map(|(gi, st)| st.iter().map(move |s| (*gi, s))).map(|(gi, s)| {
            k += 1;
            (gi, s, k - 1)
        });
        let grid = Grid::build(items);
        GpuEdits { edits, grid, roads }
    }

    /// `build`, leaving out the last edits (with a warning) until the buffer fits in `limit` bytes. Only edits far
    /// past any real use (tens of thousands each a hundred metres across) come near the 128 MB of a storage buffer.
    pub fn build_within(bodies: &[(u32, &Stamps)], limit: usize) -> GpuEdits {
        let mut g = GpuEdits::build(bodies);
        let total = g.edits.len();
        let mut keep = total;
        while g.bytes() > limit && keep > 0 {
            keep /= 2;
            let mut left = keep;
            let cut: Vec<(u32, Stamps)> = bodies.iter().map(|(gi, st)| {
                let n = st.len().min(left);
                left -= n;
                (*gi, Stamps::new(st[..n].to_vec()))
            }).collect();
            g = GpuEdits::build(&cut.iter().map(|(gi, s)| (*gi, s)).collect::<Vec<_>>());
        }
        if keep < total {
            log::warn!("terrain edits need more GPU buffer than one storage buffer may hold: only {keep} of {total} are drawn");
        }
        g
    }

    /// The whole buffer: header (lake and volcano counts 0), room for the specials, edits, table, index words.
    pub fn words(&self) -> Vec<[u32; 4]> {
        let n = self.edits.len();
        let (edits_at, roads_at, table_at, idx_at) = self.places();
        let words: Vec<u32> = self.grid.idx.iter().chain(self.grid.big.iter()).copied().collect();
        let mut out = vec![[0u32; 4]; idx_at + (words.len() + GPU_SPARE).div_ceil(4)];
        out[0] = [n as u32, 0, 0, (self.grid.table.len() as u32).saturating_sub(1)];
        out[1] = [table_at as u32, idx_at as u32, self.grid.idx.len() as u32, self.grid.big.len() as u32];
        out[2] = [self.grid.levels, roads_at as u32, 0, 0];
        out[roads_at..roads_at + self.roads.len()].copy_from_slice(bytemuck::cast_slice(&self.roads));
        for (k, e) in self.edits.iter().enumerate() {
            let b: &[[u32; 4]; 3] = bytemuck::cast_ref(e);
            out[edits_at + 3 * k..edits_at + 3 * k + 3].copy_from_slice(b);
        }
        out[table_at..idx_at].copy_from_slice(&self.grid.table);
        for (k, w) in words.iter().enumerate() {
            out[idx_at + k / 4][k % 4] = *w;
        }
        out
    }

    /// Bytes the buffer needs.
    pub fn bytes(&self) -> usize {
        (GPU_HEAD + 3 * (GPU_SPECIALS + self.edits.len() + GPU_SPARE) + self.roads.len() + GPU_SPARE + 1) * 16 + GPU_SPARE * 4 + self.grid.bytes()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use glam::DVec3;

    /// The loop every query made before the grid (procgen::apply_stamps as it was).
    pub fn apply_linear(p: WPos, mut h: f32, stamps: &[Stamp]) -> f32 {
        for st in stamps {
            let d = p.delta(st.center).length();
            let t = 1.0 - crate::procgen::smoothstep(st.radius, st.radius + st.falloff.max(0.01), d);
            if t <= 0.0 {
                continue;
            }
            if st.kind < 0.5 {
                h = h + (st.height - h) * t;
            } else if st.kind < 1.5 {
                h += st.height * t;
            }
        }
        h
    }

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Edits scattered over a patch of a 320 km planet: small plots and roads, some overlapping, a few big ones.
    pub fn scattered(n: usize, seed: u64, spread: f64) -> Vec<Stamp> {
        let mut r = Rng(seed);
        let radius = 320_000.0;
        let up = DVec3::new(0.3, 0.8, -0.5).normalize();
        let (t1, t2) = { let a = up.cross(DVec3::Z).normalize(); (a, up.cross(a)) };
        (0..n)
            .map(|k| {
                let d = (up * radius + t1 * (r.f() - 0.5) * spread + t2 * (r.f() - 0.5) * spread).normalize();
                let big = k % 97 == 13;
                let huge = k % 997 == 500;
                let giant = k % 2999 == 1500;
                let rad = if giant { 30_000.0 } else if huge { 2500.0 } else if big { 150.0 + 400.0 * r.f() } else { 3.0 + 30.0 * r.f() };
                Stamp { road: None, center: WPos::from_d(d * radius), radius: rad as f32, height: (40.0 + 80.0 * r.f()) as f32, kind: (k % 3) as f32, falloff: (rad * r.f()) as f32 }
            })
            .collect()
    }

    fn sample_points(n: usize, seed: u64, spread: f64) -> Vec<WPos> {
        let mut r = Rng(seed);
        let radius = 320_000.0;
        let up = DVec3::new(0.3, 0.8, -0.5).normalize();
        let (t1, t2) = { let a = up.cross(DVec3::Z).normalize(); (a, up.cross(a)) };
        (0..n).map(|_| WPos::from_d((up * radius + t1 * (r.f() - 0.5) * spread + t2 * (r.f() - 0.5) * spread).normalize() * radius)).collect()
    }

    #[test]
    fn grid_matches_the_plain_loop() {
        for &(n, spread) in &[(0usize, 500.0), (10, 300.0), (64, 400.0), (65, 400.0), (3000, 3000.0)] {
            let list = scattered(n, 7 + n as u64, spread);
            let st = Stamps::new(list.clone());
            for p in sample_points(4000, 99, spread * 1.2) {
                let h0 = 50.0;
                let want = apply_linear(p, h0, &list);
                let got = crate::procgen::apply_stamps(p, h0, &st);
                assert_eq!(want.to_bits(), got.to_bits(), "{n} edits: grid {got} vs loop {want}");
                let cl = list.iter().any(|s| (s.kind >= 1.5 || s.kind < 0.5) && p.delta(s.center).length() < s.radius + if s.kind >= 1.5 { 0.0 } else { s.falloff * 0.5 });
                assert_eq!(cl, crate::procgen::cleared(p, &st));
            }
        }
    }

    /// Edits added one by one (tail, rebuilds) and taken off again give the same ground as the list built at once.
    #[test]
    fn pushed_and_popped_match_a_fresh_build() {
        let list = scattered(300, 3, 800.0);
        let pts = sample_points(1500, 5, 900.0);
        let mut st = Stamps::default();
        for (k, s) in list.iter().enumerate() {
            st = st.pushed(*s);
            if k % 37 == 0 || k == list.len() - 1 {
                for p in &pts {
                    assert_eq!(crate::procgen::apply_stamps(*p, 10.0, &st).to_bits(), apply_linear(*p, 10.0, &list[..=k]).to_bits());
                }
                assert_eq!(st.content_hash(), Stamps::new(list[..=k].to_vec()).content_hash());
            }
        }
        for k in (200..300).rev() {
            st = st.popped();
            assert_eq!(st.len(), k);
        }
        for p in &pts {
            assert_eq!(crate::procgen::apply_stamps(*p, 10.0, &st).to_bits(), apply_linear(*p, 10.0, &list[..200]).to_bits());
        }
        let g = st.generation();
        assert_ne!(st.pushed(list[0]).generation(), g, "every change is a new generation");
    }

    /// A cell's run lists exactly the edits whose box covers it, in order, and every query finds its cell.
    #[test]
    fn table_lookup_finds_every_cell() {
        let list = scattered(2000, 11, 2500.0);
        let g = Grid::build(list.iter().enumerate().map(|(k, s)| (2, s, k as u32)));
        let used = g.table.iter().filter(|e| e[1] & OCCUPIED != 0).count();
        assert!(used * 2 <= g.table.len(), "the table stays at most half full");
        for (k, s) in list.iter().enumerate() {
            match cell_box(s) {
                None => assert!(g.big.contains(&(k as u32))),
                Some((level, a, _)) => {
                    let run = g.cell(a, level, 2);
                    assert!(run.contains(&(k as u32)));
                    assert!(run.windows(2).all(|w| w[0] < w[1]), "runs ascend");
                    assert!(!g.cell(a, level, 3).contains(&(k as u32)), "bodies have their own cells");
                    assert!(!g.cell(a, (level + 1) % 3, 2).contains(&(k as u32)), "an edit is in one grid only");
                }
            }
        }
    }

    /// Adding thousands of edits one at a time stays cheap (tail + occasional rebuild), and queries with
    /// thousands of edits cost about what they cost with a few.
    #[test]
    fn many_edits_stay_cheap() {
        let list = scattered(10_000, 21, 6000.0);
        let t = std::time::Instant::now();
        let mut st = Stamps::default();
        for s in &list[..5000] {
            st = st.pushed(*s);
        }
        let add = t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let full = Stamps::new(list.clone());
        let build = t.elapsed().as_secs_f64();
        // (best of several runs, taken in turn: the test suite runs on every core at once)
        let time = |s: &Stamps, pts: &[WPos]| {
            let t = std::time::Instant::now();
            let mut acc = 0.0f32;
            for p in pts {
                acc += crate::procgen::apply_stamps(*p, 0.0, s);
            }
            std::hint::black_box(acc);
            t.elapsed().as_secs_f64() / pts.len() as f64 * 1e9
        };
        // points round 10 edits, then the same with 9,990 more elsewhere (other towns): about the same cost
        let near = sample_points(20_000, 8, 600.0);
        let few_list = scattered(10, 5, 600.0);
        let mut more = few_list.clone();
        more.extend(list.iter().map(|s| Stamp { center: s.center.add(glam::Vec3::new(9000.0, 0.0, 0.0)), ..*s }).filter(|s| (s.center.to_d() - few_list[0].center.to_d()).length() > reach(s) + 1000.0));
        let (few, many) = (Stamps::new(few_list), Stamps::new(more));
        let wide = sample_points(20_000, 9, 6000.0);
        let (mut ns_few, mut ns_many, mut ns_dense) = (f64::MAX, f64::MAX, f64::MAX);
        for _ in 0..5 {
            ns_few = ns_few.min(time(&few, &near));
            ns_many = ns_many.min(time(&many, &near));
            ns_dense = ns_dense.min(time(&full, &wide));
        }
        eprintln!("5000 single adds {:.0} ms, build of 10,000 {:.1} ms; apply_stamps {ns_few:.0} ns round 10 edits, {ns_many:.0} ns with {} more elsewhere, {ns_dense:.0} ns inside a 6 km patch of 10,000", add * 1e3, build * 1e3, many.len() - 10);
        assert!(add < 5.0 && build < 2.0, "adding edits is slow: {add} s / {build} s");
        assert!(ns_many < 2.0 * ns_few + 50.0, "edits elsewhere cost: {ns_many} ns against {ns_few} ns");
    }

    #[test]
    fn gpu_words_lay_out_as_planet_wgsl_reads_them() {
        let list = scattered(1000, 4, 1500.0);
        let a = Stamps::new(list[..700].to_vec());
        let b = Stamps::new(list[700..].to_vec());
        let g = GpuEdits::build(&[(0, &a), (1, &b)]);
        let w = g.words();
        assert!(w.len() * 16 <= g.bytes() + 16, "bytes() is enough for words()");
        assert_eq!(w[0][0], 1000);
        let (table_at, idx_at, big_at, n_big) = (w[1][0] as usize, w[1][1] as usize, w[1][2] as usize, w[1][3] as usize);
        assert_eq!(table_at, GPU_HEAD + 3 * GPU_SPECIALS + 3 * (1000 + GPU_SPARE) + g.roads.len() + GPU_SPARE);
        let word = |k: usize| w[idx_at + k / 4][k % 4];
        // the second body's edits carry GPU body 1 and indices after the first's
        assert_eq!(w[GPU_HEAD + 3 * (GPU_SPECIALS + 699)][3], 0);
        assert_eq!(w[GPU_HEAD + 3 * (GPU_SPECIALS + 700)][3], 1);
        let big: Vec<u32> = (0..n_big).map(|k| word(big_at + k)).collect();
        assert_eq!(big, g.grid.big);
        assert!(g.grid.levels == 7, "all three grids are used");
    }

    /// planet.wgsl's stamp_height and vegetation_mask, ready to run on a GPU. One for a whole test: a device for each
    /// measurement came to dozens.
    struct GpuEval {
        pipe: wgpu::ComputePipeline,
        queue: wgpu::Queue,
        device: wgpu::Device,
        // (the last to go: the next test's turn comes when the device is gone)
        _turn: std::sync::MutexGuard<'static, ()>,
    }

    /// None without a GPU adapter.
    fn gpu_open() -> Option<GpuEval> {
        let turn = crate::robust::gpu_test();
        let instance = crate::robust::gpu_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: wgpu::Limits::default(), experimental_features: wgpu::ExperimentalFeatures::disabled(), memory_hints: wgpu::MemoryHints::Performance, trace: wgpu::Trace::Off })).ok()?;
        let entry = r#"
struct ParIn { i: vec4i, f: vec4f };
@group(1) @binding(0) var<storage, read> par_in: array<ParIn>;
@group(1) @binding(1) var<storage, read_write> par_out: array<vec2f>;
struct ParRep { n: u32 };
@group(1) @binding(2) var<uniform> par_rep: ParRep;
@compute @workgroup_size(64) fn parity(@builtin(global_invocation_id) id: vec3u) {
    let k = id.x;
    if (k >= arrayLength(&par_in)) { return; }
    let q = par_in[k];
    let b = u32(q.i.w);
    var o = vec2f(0.0);
    // (repeated, nudged by a nothing the compiler cannot see through, for the timing)
    for (var r = 0u; r < par_rep.n; r++) {
        let p = WPos(q.i.xyz, q.f.xyz + vec3f(o.x * 1e-30));
        o = vec2f(stamp_height(b, p, q.f.w), vegetation_mask(b, p));
    }
    par_out[k] = o;
}
"#;
        let src = format!("{}\n{}\n{}\n{entry}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("stamp parity"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &m, entry_point: Some("parity"), compilation_options: Default::default(), cache: None });
        Some(GpuEval { pipe, queue, device, _turn: turn })
    }

    /// Heights and vegetation masks for points (body, position, height before the edits), and the seconds it took.
    fn gpu_eval(gpu: &GpuEval, words: &[[u32; 4]], pts: &[(u32, WPos, f32)], repeat: u32) -> (Vec<[f32; 2]>, f64) {
        use wgpu::util::DeviceExt;
        let GpuEval { pipe, queue, device, .. } = gpu;
        let input: Vec<[u32; 8]> = pts.iter().map(|(b, p, h)| [p.i.x as u32, p.i.y as u32, p.i.z as u32, *b, p.f.x.to_bits(), p.f.y.to_bits(), p.f.z.to_bits(), h.to_bits()]).collect();
        let sb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(words), usage: wgpu::BufferUsages::STORAGE });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&input), usage: wgpu::BufferUsages::STORAGE });
        let rb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&[repeat, 0, 0, 0]), usage: wgpu::BufferUsages::UNIFORM });
        let size = (pts.len() * 8) as u64;
        let ob = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let g0 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 1, resource: sb.as_entire_binding() }] });
        let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(1), entries: &[wgpu::BindGroupEntry { binding: 0, resource: ib.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: ob.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: rb.as_entire_binding() }] });
        let run = || {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &g0, &[]);
                pass.set_bind_group(1, &g1, &[]);
                pass.dispatch_workgroups((pts.len() as u32).div_ceil(64), 1, 1);
            }
            enc.copy_buffer_to_buffer(&ob, 0, &read, 0, size);
            queue.submit(Some(enc.finish()));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        };
        run(); // (the first run compiles)
        let t = std::time::Instant::now();
        run();
        let secs = t.elapsed().as_secs_f64();
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let out: Vec<[f32; 2]> = bytemuck::cast_slice(&slice.get_mapped_range().expect("map")).to_vec();
        (out, secs)
    }

    /// What vegetation_mask in planet.wgsl gives, over every edit (no grid).
    fn veg_linear(p: WPos, stamps: &[Stamp]) -> f32 {
        let mut m = 1.0f32;
        for st in stamps {
            if st.kind > 0.5 && st.kind < 1.5 {
                continue;
            }
            let extra = if st.kind >= 1.5 { 0.0 } else { st.falloff * 0.5 };
            m = m.min(crate::procgen::smoothstep(st.radius + extra * 0.6, st.radius + extra + 2.0, p.delta(st.center).length()));
        }
        m
    }

    #[test]
    fn graded_segments_meet_across_cells_and_blend_cut_and_fill() {
        use crate::procgen::{apply_stamps, cleared};
        use glam::Vec3;
        let start = WPos::from_d(glam::DVec3::new(59.75, 6371000.0, 0.5));
        let a = Stamp { center: start, radius: 5.0, height: 60.0, kind: 3.0, falloff: 10.0, road: Some([8.0, 0.0, 0.0, 0.4]) };
        let b = Stamp { center: start.add(Vec3::X * 8.0), height: 60.4, ..a };
        let st = Stamps::new(vec![a, b]);
        let mut pts = vec![];
        for i in 0..=64 {
            let x = i as f32 * 0.25;
            for z in [0.0, 4.0, 10.0, 15.0] {
                let p = start.add(Vec3::new(x, 0.0, z));
                assert_eq!(cleared(p, &st), z < 5.0);
                for h in [55.0, 65.0] {
                    let bed = 60.0 + x * 0.05 - z * 0.02;
                    let expected = if z <= 5.0 { bed } else if z == 10.0 { (h + bed) * 0.5 } else { h };
                    assert!((apply_stamps(p, h, &st) - expected).abs() < 1e-5);
                    pts.push((0, p, h));
                }
            }
        }
        // The far bank must stop before the stream under a bridge.
        let beyond = start.add(Vec3::X * 22.0);
        assert_eq!(apply_stamps(beyond, 42.0, &st), 42.0);
        if let Some(gpu) = gpu_open() {
            let (out, _) = gpu_eval(&gpu, &GpuEdits::build(&[(0, &st)]).words(), &pts, 1);
            for ((_, p, h), v) in pts.into_iter().zip(out) {
                assert!((apply_stamps(p, h, &st) - v[0]).abs() < 1e-4);
                assert_eq!(cleared(p, &st), v[1] == 0.0);
            }
        }
    }

    /// A rectangular pad is level across, even along, square at its corners, and the same on the GPU.
    #[test]
    fn a_pad_is_a_level_rectangle() {
        use crate::procgen::{apply_stamps, cleared};
        use glam::Vec3;
        let o = WPos::from_d(glam::DVec3::new(59.75, 6371000.0, 0.5));
        let gpu = gpu_open();
        // (a field, CROP and up, is the same rectangle, but the ground in it stays as it is)
        for (kind, bare) in [(5.0, true), (6.0, false), (crate::procgen::CROP, true), (crate::procgen::CROP + 7.0, true)] {
            let st = Stamps::new(vec![Stamp { center: o, radius: 20.0, height: 60.0, kind, falloff: 4.0, road: Some([100.0, 0.0, 0.0, 1.0]) }]);
            let mut pts = vec![];
            for (x, z, want) in [(0.0, 0.0, 60.0), (50.0, 19.9, 60.5), (99.9, -19.9, 60.999), (50.0, 22.0, 57.75), (102.0, 0.0, 58.0), (50.0, 24.1, 55.0), (103.0, 23.0, 55.0), (-5.0, 0.0, 55.0)] {
                let p = o.add(Vec3::new(x, 0.0, z));
                let want = if kind > 6.5 { 55.0 } else { want };
                assert!((apply_stamps(p, 55.0, &st) - want).abs() < 5e-3, "{x} {z}: {}", apply_stamps(p, 55.0, &st));
                assert_eq!(cleared(p, &st), bare && (0.0..=100.0).contains(&x) && z.abs() < 20.0, "{x} {z}");
                pts.push((0, p, 55.0));
            }
            if let Some(gpu) = &gpu {
                let (out, _) = gpu_eval(gpu, &GpuEdits::build(&[(0, &st)]).words(), &pts, 1);
                for ((_, p, h), v) in pts.into_iter().zip(out) {
                    assert!((apply_stamps(p, h, &st) - v[0]).abs() < 1e-3);
                    assert_eq!(cleared(p, &st), v[1] == 0.0);
                }
            }
        }
    }

    /// The GPU's ground under 5,000 edits on two bodies (small plots and roads, some big ones) is the CPU's,
    /// point for point, and costs about what it costs under 10.
    #[test]
    fn gpu_heights_match_the_cpu_with_thousands_of_edits() {
        let list = scattered(5000, 77, 4000.0);
        let (sa, sb) = (Stamps::new(list[..4000].to_vec()), Stamps::new(list[4000..].to_vec()));
        let g = GpuEdits::build(&[(0, &sa), (1, &sb)]);
        let mut pts: Vec<(u32, WPos, f32)> = sample_points(6000, 31, 4500.0).into_iter().enumerate().map(|(k, p)| ((k % 4 == 3) as u32, p, 60.0 + (k % 7) as f32)).collect();
        // and the middles and rims of edits, where they change most
        for (k, s) in list.iter().enumerate().step_by(5) {
            let b = (k >= 4000) as u32;
            pts.push((b, s.center, 55.0));
            pts.push((b, s.center.add(glam::Vec3::new(s.radius + s.falloff * 0.5, 0.0, 0.0)), 55.0));
        }
        // (the last edits as they come in play: written into the buffer made before them)
        let (head, last) = list[4000..].split_at(1000 - GPU_SPARE);
        let old = Stamps::new(head.to_vec());
        let g_old = GpuEdits::build(&[(0, &sa), (1, &old)]);
        let (mut words, mut tail) = (g_old.words(), g_old.tail());
        for s in last {
            for (at, w) in tail.add(1, s).expect("room") {
                bytemuck::cast_slice_mut::<[u32; 4], u32>(&mut words)[at..at + w.len()].copy_from_slice(&w);
            }
        }
        assert!(tail.add(1, &last[0]).is_none());
        (words[0][0], words[1][3]) = tail.counts();
        let more = last.iter().fold(old.clone(), |a, s| a.pushed(*s));
        assert_eq!(more.added_since(old.root(), old.len()).map(|a| a.len()), Some(GPU_SPARE));
        assert!(more.popped().added_since(old.root(), old.len()).is_none());
        let Some(gpu) = gpu_open() else {
            eprintln!("no GPU adapter: GPU parity not checked");
            return;
        };
        let (added, _) = gpu_eval(&gpu, &words, &pts, 1);
        let (out, _) = gpu_eval(&gpu, &g.words(), &pts, 1);
        assert_eq!(added, out, "edits added to the buffer do what they do when it is made with them");
        let (mut worst_h, mut worst_m, mut touched) = (0.0f32, 0.0f32, 0);
        for ((b, p, h0), o) in pts.iter().zip(&out) {
            let st = if *b == 0 { &sa } else { &sb };
            let want = crate::procgen::apply_stamps(*p, *h0, st);
            touched += (want != *h0) as usize;
            worst_h = worst_h.max((want - o[0]).abs());
            worst_m = worst_m.max((veg_linear(*p, st) - o[1]).abs());
        }
        eprintln!("GPU vs CPU over {} points ({touched} under an edit): height within {worst_h} m, vegetation mask within {worst_m}", pts.len());
        assert!(touched > 1000, "the points should fall under edits");
        assert!(worst_h < 0.01 && worst_m < 0.01, "GPU and CPU disagree: {worst_h} m, mask {worst_m}");
        // The cost. A point's cost depends on the edits near it, not on how many there are: points round a group of
        // 10 edits cost about the same when 4,990 more lie elsewhere on the planet (another town). Each point is
        // evaluated 32 times.
        let t = |st: &[&Stamps], pts: &[(u32, WPos, f32)]| gpu_eval(&gpu, &GpuEdits::build(&st.iter().map(|s| (0, *s)).collect::<Vec<_>>()).words(), pts, 32).1;
        let near: Vec<(u32, WPos, f32)> = sample_points(65_536, 32, 600.0).into_iter().map(|p| (0, p, 50.0)).collect();
        let few = scattered(10, 5, 600.0);
        let mut more = few.clone();
        more.extend(scattered(4990, 6, 60_000.0).into_iter().filter(|s| (s.center.to_d() - few[0].center.to_d()).length() > reach(s) + 1000.0));
        let (fs, ms) = (Stamps::new(few), Stamps::new(more.clone()));
        let (mut t_none, mut t_few, mut t_many) = (f64::MAX, f64::MAX, f64::MAX);
        // (the best of each, taken in turn: the test suite runs on every core at once, and three rounds can all fall in
        // a busy moment. Edits that really cost show in every round)
        let dear = |few: f64, many: f64| many >= 2.0 * few + 0.02;
        for round in 0..15 {
            if round >= 3 && !dear(t_few, t_many) {
                break;
            }
            t_none = t_none.min(t(&[], &near));
            t_few = t_few.min(t(&[&fs], &near));
            t_many = t_many.min(t(&[&ms], &near));
        }
        // and for scale: points spread over a 4 km district under 5,000 edits (every point near several)
        let wide: Vec<(u32, WPos, f32)> = sample_points(65_536, 33, 4000.0).into_iter().map(|p| (0, p, 50.0)).collect();
        let t_dense = t(&[&Stamps::new(list.clone())], &wide);
        eprintln!("GPU, 2M height + mask evaluations: {:.1} ms with no edits, {:.1} ms with 10 near, {:.1} ms with the same 10 and {} more elsewhere; {:.1} ms all inside a district of 5,000", t_none * 1e3, t_few * 1e3, t_many * 1e3, more.len() - 10, t_dense * 1e3);
        assert!(!dear(t_few, t_many), "edits far away cost: {t_many} s against {t_few} s");
    }
}
