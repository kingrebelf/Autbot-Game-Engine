//! Entities at city scale: which instances are drawn each frame, and the GPU arena every entity mesh lives in.
//!
//! **Selection.** A city district is hundreds of thousands of placed meshes (walls, roofs, windows, kerbs, lamp
//! posts, props). Drawing "the nearest N" (what the renderer used to do, with N = 16,384) wastes the budget on
//! the bolts beside you and drops the cathedral across the river. Instead every instance gets its projected size:
//! the diameter in pixels of a sphere round it (the mesh's bounding radius times the instance's largest scale,
//! over its distance, against the camera's pixel size). Instances smaller than `entity_min_pixels` are not drawn;
//! just above that they dissolve with a screen-space dither (entity.wgsl), so a prop leaving the view as the
//! camera backs off thins out instead of popping. If what is left is still more than `entity_budget`, the largest
//! are kept. The list is then grouped by mesh for one instanced draw per run, as before.
//!
//! The selection does not look at the view direction, so a building behind the camera still casts its shadow
//! into the picture; the renderer culls each view (camera and shadow cascades) against its frustum afterwards.
//! Shadow casters are also thinned by size, per cascade: a caster must cover `shadow_min_texels` texels of that
//! cascade (the vegetation's rule, so far cascades with their big texels are stricter) and be at least
//! `entity_shadow_pixels` across on screen. A dense city then does not multiply its cost by four shadow views.
//!
//! The result (`Selection`) is the frame's visible list with the projected size of each instance: anything else
//! that needs "the entities worth drawing, most important first" (a ray-tracing TLAS with its own budget) takes
//! the first N of `largest_first`.
//!
//! **The mesh arena.** All entity meshes share one vertex and one index buffer, so instances of different meshes
//! draw without rebinding. The buffers used to be rebuilt from a CPU copy each time a mesh was added: a third of a
//! second with towns loaded, so nothing could be added while playing. `MeshArena` sub-allocates ranges in large
//! buffers instead and writes only the new mesh; when a buffer is full it grows (a new buffer and one GPU copy
//! of the old contents, no CPU upload). Freed ranges go to a free list and are reused best-fit; nothing ever
//! moves, so ranges handed out stay valid until freed. (No compaction: building-kit and imported meshes come and go
//! in similar sizes, so holes are refilled; `arena_bytes` in get_state shows the used share.)

use crate::renderer::{EntityDraw, MeshRange};
use crate::treegen::{Mesh, Vertex};
use std::collections::HashMap;

/// Most instances the entity buffer may ever hold, whatever `entity_budget` says (1,048,576 x 112 bytes = 112 MiB),
/// lowered on GPUs whose storage bindings are smaller.
pub const MAX_INSTANCES: usize = 1 << 20;
/// The instance buffer starts at this many and doubles when a frame needs more.
pub const FIRST_INSTANCES: usize = 16384;
/// The dissolve band: instances fade out between `min_pixels * (1 + FADE_BAND)` and `min_pixels` across.
pub const FADE_BAND: f32 = 1.0;

/// What to keep this frame.
#[derive(Clone, Copy, Debug)]
pub struct Select {
    /// Metres per pixel at one metre in front of the camera (`Globals.screen[3]`, at the internal resolution).
    pub mpp: f32,
    /// Instances smaller than this many pixels across are not drawn (0 = keep all).
    pub min_pixels: f32,
    /// Most instances drawn; the largest on screen are kept.
    pub budget: usize,
    /// Per shadow cascade: metres per shadow texel, LOD bias included ...
    pub shadow_texel: [f32; 4],
    /// ... and the fewest texels a caster must cover there.
    pub shadow_min_texels: [f32; 4],
    /// A caster must also be at least this many pixels across on screen.
    pub shadow_min_pixels: f32,
}

/// One selected instance's bounds and size, parallel to `Selection::ents`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntBound {
    /// Radius of a sphere round the instance's origin (the model translation, camera-relative), metres.
    pub radius: f32,
    /// Its projected diameter in pixels; infinite when the camera is inside the sphere or the radius is unknown.
    pub px: f32,
    /// Bit c set: drawn into shadow cascade c.
    pub shadow: u8,
}

/// What the selection did this frame (get_state `render.entities`).
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct SelectStats {
    /// instances offered
    pub submitted: u32,
    /// dropped as smaller than `entity_min_pixels`
    pub too_small: u32,
    /// dropped because the budget was full (the smallest of the rest)
    pub over_budget: u32,
    /// kept (drawn in the views whose frustum they touch)
    pub selected: u32,
    /// of those, dissolving (in the fade band)
    pub fading: u32,
    /// of those, casting into each shadow cascade
    pub shadow_casters: [u32; 4],
}

pub struct Selection {
    /// grouped by mesh (one instanced draw per run)
    pub ents: Vec<EntityDraw>,
    pub bounds: Vec<EntBound>,
    pub stats: SelectStats,
}

/// The instance's bounds and how far into the dissolve band it is (0 = solid, towards 1 = gone).
fn measure(e: &EntityDraw, s: &Select) -> (EntBound, f32) {
    let c = &e.gpu.model;
    let scale = (0..3).map(|k| c[k][0] * c[k][0] + c[k][1] * c[k][1] + c[k][2] * c[k][2]).fold(0.0f32, f32::max).sqrt();
    // (1 % and 1 cm of slack, as the frustum test always had: flat meshes have a radius of their half width)
    let radius = e.mesh.radius * scale * 1.01 + 0.01;
    let d = (c[3][0] * c[3][0] + c[3][1] * c[3][1] + c[3][2] * c[3][2]).sqrt();
    let px = if !radius.is_finite() || d <= radius { f32::INFINITY } else { 2.0 * radius / (d * s.mpp.max(1e-9)) };
    let mut shadow = 0u8;
    if px >= s.shadow_min_pixels {
        for k in 0..4 {
            if s.shadow_texel[k] <= 0.0 || 2.0 * radius >= s.shadow_min_texels[k] * s.shadow_texel[k] {
                shadow |= 1 << k;
            }
        }
    }
    let top = s.min_pixels * (1.0 + FADE_BAND);
    let dissolve = if s.min_pixels > 0.0 && px < top { ((top - px) / (top - s.min_pixels)).clamp(0.0, 1.0) } else { 0.0 };
    (EntBound { radius, px, shadow }, dissolve)
}

/// The entities to draw this frame and their bounds: big enough on screen, the largest first if over the
/// budget, grouped by mesh (and in the order given within a mesh, so the result does not flicker); the solid ones
/// first, then those in the dissolve band (the renderer finds the split from `model[0][3]`).
pub fn select(ents: Vec<EntityDraw>, s: &Select) -> Selection {
    let mut stats = SelectStats { submitted: ents.len() as u32, ..Default::default() };
    // measure every instance (on the frame pool when there are many: a town is 100,000 of them)
    let measured: Vec<(EntBound, f32)> = if ents.len() > 4096 {
        use rayon::prelude::*;
        crate::engine::frame_pool().install(|| ents.par_iter().with_min_len(1024).map(|e| measure(e, s)).collect())
    } else {
        ents.iter().map(|e| measure(e, s)).collect()
    };
    // keys of the survivors: (dissolving, mesh, original position) sorts the solid ones into mesh runs, then the
    // dissolving ones (drawn with their own pipeline, see entity.wgsl fs_fade), stable within a run
    let mut keep: Vec<u32> = (0..ents.len() as u32).filter(|&i| s.min_pixels <= 0.0 || measured[i as usize].0.px >= s.min_pixels).collect();
    stats.too_small = stats.submitted - keep.len() as u32;
    if keep.len() > s.budget {
        keep.select_nth_unstable_by(s.budget, |&a, &b| measured[b as usize].0.px.total_cmp(&measured[a as usize].0.px));
        keep.truncate(s.budget);
        stats.over_budget = stats.submitted - stats.too_small - keep.len() as u32;
    }
    let key = |i: u32| {
        let m = &ents[i as usize].mesh;
        ((measured[i as usize].1 > 0.0) as u32, m.first_index, m.base_vertex, m.index_count, i)
    };
    let mut keyed: Vec<(u32, u32, i32, u32, u32)> = keep.iter().map(|&i| key(i)).collect();
    if keyed.len() > 4096 {
        use rayon::prelude::*;
        crate::engine::frame_pool().install(|| keyed.par_sort_unstable());
    } else {
        keyed.sort_unstable();
    }
    // take the kept entities out in that order, the dissolve written into each (on the frame pool when many: the
    // reads jump about memory)
    let take = |&(_, _, _, _, i): &(u32, u32, i32, u32, u32)| {
        let mut e = ents[i as usize];
        let (b, dissolve) = measured[i as usize];
        // (the model matrix's w row is never used for an affine transform: column 0's w carries the dissolve)
        e.gpu.model[0][3] = dissolve;
        (e, b)
    };
    let (out, bounds): (Vec<EntityDraw>, Vec<EntBound>) = if keyed.len() > 4096 {
        use rayon::prelude::*;
        crate::engine::frame_pool().install(|| keyed.par_iter().with_min_len(1024).map(take).unzip())
    } else {
        keyed.iter().map(take).unzip()
    };
    for &(fading, _, _, _, i) in &keyed {
        stats.fading += fading;
        let b = measured[i as usize].0;
        for k in 0..4 {
            stats.shadow_casters[k] += ((b.shadow >> k) & 1) as u32;
        }
    }
    stats.selected = out.len() as u32;
    Selection { ents: out, bounds, stats }
}

/// Indices into a selection of its `n` largest instances on screen, in list order (so still grouped by mesh).
/// For consumers with a smaller budget of their own, such as a ray-tracing TLAS (branch rt-shadows: one instance
/// per entity, 24,576 of them): `largest_first(frame.entity_bounds, 24576)`.
#[allow(dead_code)]
pub fn largest_first(bounds: &[EntBound], n: usize) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..bounds.len()).collect();
    if idx.len() > n {
        idx.select_nth_unstable_by(n, |&a, &b| bounds[b].px.total_cmp(&bounds[a].px));
        idx.truncate(n);
        idx.sort_unstable();
    }
    idx
}

/// Radius of a sphere round a mesh's origin that holds all its vertices.
pub fn bound_radius(mesh: &Mesh) -> f32 {
    mesh.vertices.iter().map(|v| v.pos[0] * v.pos[0] + v.pos[1] * v.pos[1] + v.pos[2] * v.pos[2]).fold(0.0f32, f32::max).sqrt()
}

/// Sub-allocation of element ranges in a buffer of `cap` elements: a bump pointer, and a free list (sorted,
/// neighbours merged) that is searched best-fit before the pointer moves.
#[derive(Clone, Debug)]
pub struct RangeAlloc {
    cap: u32,
    top: u32,
    free: Vec<(u32, u32)>,
}

impl RangeAlloc {
    pub fn new(cap: u32) -> Self {
        RangeAlloc { cap, top: 0, free: vec![] }
    }
    pub fn cap(&self) -> u32 {
        self.cap
    }
    /// One past the highest element in use: what must be copied when the buffer grows.
    pub fn top(&self) -> u32 {
        self.top
    }
    /// Elements in use.
    pub fn used(&self) -> u32 {
        self.top - self.free.iter().map(|f| f.1).sum::<u32>()
    }
    /// The start of `n` free elements, or None when the buffer must grow first.
    pub fn alloc(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return None;
        }
        if let Some(k) = (0..self.free.len()).filter(|&k| self.free[k].1 >= n).min_by_key(|&k| self.free[k].1) {
            let (s, l) = self.free[k];
            if l == n {
                self.free.remove(k);
            } else {
                self.free[k] = (s + n, l - n);
            }
            return Some(s);
        }
        if self.cap - self.top >= n {
            self.top += n;
            return Some(self.top - n);
        }
        None
    }
    /// Give back a range handed out by `alloc`.
    pub fn free(&mut self, start: u32, n: u32) {
        if n == 0 {
            return;
        }
        let k = self.free.partition_point(|f| f.0 < start);
        self.free.insert(k, (start, n));
        // merge with the next, then the previous
        if k + 1 < self.free.len() && self.free[k].0 + self.free[k].1 == self.free[k + 1].0 {
            self.free[k].1 += self.free[k + 1].1;
            self.free.remove(k + 1);
        }
        let k = if k > 0 && self.free[k - 1].0 + self.free[k - 1].1 == self.free[k].0 {
            self.free[k - 1].1 += self.free[k].1;
            self.free.remove(k);
            k - 1
        } else {
            k
        };
        // a hole at the very end lowers the pointer instead
        if self.free[k].0 + self.free[k].1 == self.top {
            self.top = self.free[k].0;
            self.free.remove(k);
        }
    }
    /// The capacity to grow to so `n` more elements fit: at least double, a power of two.
    pub fn grown(&self, n: u32) -> u32 {
        (self.top as u64 + n as u64).max(self.cap as u64 * 2).next_power_of_two().min(u32::MAX as u64 / 2) as u32
    }
    /// The same for big buffers: past `step` elements they grow by `step` at a time and no longer double. While one
    /// grows the old and the new are both in video memory, and half of a doubled one may never be used.
    pub fn grown_by(&self, n: u32, step: u32) -> u32 {
        if self.cap < step {
            return self.grown(n).min((self.top as u64 + n as u64).max(self.cap as u64 + step as u64).min(u32::MAX as u64 / 2) as u32);
        }
        let need = (self.top as u64 + n as u64).max(self.cap as u64 + step as u64);
        need.next_multiple_of(step as u64).min(u32::MAX as u64 / 2) as u32
    }
    pub fn set_cap(&mut self, cap: u32) {
        debug_assert!(cap >= self.top);
        self.cap = cap;
    }
}

const VERT_BYTES: u64 = std::mem::size_of::<Vertex>() as u64;

/// The mesh buffers double up to this many vertices (151 MB) and indices (134 MB) and then grow by as many at a time.
const VERTEX_STEP: u32 = 1 << 22;
const INDEX_STEP: u32 = 1 << 25;

/// All entity meshes in one vertex and one index buffer, sub-allocated (see the module notes).
pub struct MeshArena {
    pub vbuf: wgpu::Buffer,
    pub ibuf: wgpu::Buffer,
    v: RangeAlloc,
    i: RangeAlloc,
    /// the vertices of each allocation, by its first index (ranges are freed by MeshRange, which has no vertex count)
    owned: HashMap<u32, (u32, u32)>,
    /// how many times a buffer grew
    pub grows: u32,
    max_bytes: u64,
    /// extra buffer usage (BLAS_INPUT when ray tracing builds entity BLASes from these buffers)
    usage: wgpu::BufferUsages,
    /// CPU copies of the buffers, always kept: ray tracing (raytrace.rs reads the triangles and vertex flags to
    /// leave cut-out leaves out of an entity's BLAS), glass detection, the textured-material lists for texture
    /// streaming, Studio picking and placement all read a mesh's vertices back
    pub cpu_vertices: Vec<Vertex>,
    pub cpu_indices: Vec<u32>,
    /// each mesh cut into clusters for the cluster (meshlet) path (meshlets.rs)
    pub clusters: crate::meshlets::ClusterArena,
}

/// A mesh on its way into the arena: where it goes and how much of it is there.
pub struct Unfinished {
    base: u32,
    first: u32,
    vertices: usize,
    indices: usize,
}

impl MeshArena {
    /// `usage`: extra buffer usage (BLAS_INPUT for ray tracing).
    pub fn new(device: &wgpu::Device, vertices: u32, indices: u32, usage: wgpu::BufferUsages) -> Self {
        let max_bytes = device.limits().max_buffer_size;
        let v = RangeAlloc::new(vertices.max(1024));
        let i = RangeAlloc::new(indices.max(4096));
        MeshArena { vbuf: Self::vertex_buffer(device, v.cap(), usage), ibuf: Self::index_buffer(device, i.cap(), usage), v, i, owned: HashMap::new(), grows: 0, max_bytes, usage, cpu_vertices: vec![], cpu_indices: vec![], clusters: crate::meshlets::ClusterArena::new(device, indices.max(4096)) }
    }

    fn vertex_buffer(device: &wgpu::Device, cap: u32, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("ent vb"), size: cap as u64 * VERT_BYTES, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | usage, mapped_at_creation: false })
    }

    fn index_buffer(device: &wgpu::Device, cap: u32, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("ent ib"), size: cap as u64 * 4, usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | usage, mapped_at_creation: false })
    }

    /// Overwrite vertices in place (CPU skinning, soft bodies), on the GPU and in the CPU copy.
    pub fn write_vertices(&mut self, queue: &wgpu::Queue, start: u32, verts: &[Vertex]) {
        queue.write_buffer(&self.vbuf, start as u64 * VERT_BYTES, bytemuck::cast_slice(verts));
        let (a, b) = (start as usize, start as usize + verts.len());
        if self.cpu_vertices.len() < b {
            self.cpu_vertices.resize(b, bytemuck::Zeroable::zeroed());
        }
        self.cpu_vertices[a..b].copy_from_slice(verts);
    }

    /// The vertices and indices of a mesh in the arena, from the CPU copy (indices are relative to `base_vertex`).
    /// None when the range is not (or no longer) in the arena.
    pub fn mesh(&self, r: MeshRange) -> Option<(&[Vertex], &[u32])> {
        let &(base, nv) = self.owned.get(&r.first_index)?;
        let idx = self.cpu_indices.get(r.first_index as usize..(r.first_index + r.index_count) as usize)?;
        let verts = self.cpu_vertices.get(base as usize..(base + nv) as usize)?;
        Some((verts, idx))
    }

    /// A bigger buffer with the old one's contents copied over on the GPU. Writes queued to the old buffer before
    /// this run before the copy (queue writes go ahead of the next submission), so nothing written is lost.
    fn grow(device: &wgpu::Device, queue: &wgpu::Queue, old: &wgpu::Buffer, used_bytes: u64, new: wgpu::Buffer) -> wgpu::Buffer {
        if used_bytes > 0 {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ent mesh arena grow") });
            enc.copy_buffer_to_buffer(old, 0, &new, 0, used_bytes);
            queue.submit([enc.finish()]);
        }
        new
    }

    /// Room for `nv` vertices and `ni` indices behind what is there, without growing.
    pub fn has_room(&self, nv: u64, ni: u64) -> bool {
        (self.v.cap() - self.v.top()) as u64 >= nv && (self.i.cap() - self.i.top()) as u64 >= ni
    }

    pub fn vertices_in_use(&self) -> u64 {
        self.v.top() as u64
    }

    /// The copies in memory get the same room.
    pub fn reserve_copies(&mut self, nv: usize, ni: usize) {
        let (v, i) = (self.v.top() as usize + nv, self.i.top() as usize + ni);
        self.cpu_vertices.reserve(v.saturating_sub(self.cpu_vertices.len()));
        self.cpu_indices.reserve(i.saturating_sub(self.cpu_indices.len()));
    }

    /// Make room for `nv` vertices and `ni` indices more (one growth for a whole batch). False when the GPU's
    /// largest buffer would not hold them.
    pub fn reserve(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, nv: u32, ni: u32) -> bool {
        if self.v.cap() - self.v.top() < nv {
            let cap = self.v.grown_by(nv, VERTEX_STEP);
            if cap as u64 * VERT_BYTES > self.max_bytes {
                return false;
            }
            self.vbuf = Self::grow(device, queue, &self.vbuf, self.v.top() as u64 * VERT_BYTES, Self::vertex_buffer(device, cap, self.usage));
            self.v.set_cap(cap);
            self.grows += 1;
        }
        if self.i.cap() - self.i.top() < ni {
            let cap = self.i.grown_by(ni, INDEX_STEP);
            if cap as u64 * 4 > self.max_bytes {
                return false;
            }
            self.ibuf = Self::grow(device, queue, &self.ibuf, self.i.top() as u64 * 4, Self::index_buffer(device, cap, self.usage));
            self.i.set_cap(cap);
            self.grows += 1;
        }
        true
    }

    /// Put a mesh in the arena and write it (only it) to the GPU. None for an empty mesh or when the GPU's
    /// largest buffer is full.
    pub fn add(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &Mesh) -> Option<MeshRange> {
        let mut p = self.begin(device, queue, mesh)?;
        self.go_on(queue, &mut p, mesh, usize::MAX)
    }

    /// Room for a mesh that is written in pieces (`go_on`).
    pub fn begin(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &Mesh) -> Option<Unfinished> {
        let (nv, ni) = (mesh.vertices.len() as u32, mesh.indices.len() as u32);
        if nv == 0 || ni == 0 {
            return None;
        }
        let base = match self.v.alloc(nv) {
            Some(b) => b,
            None => {
                if !self.reserve(device, queue, nv, 0) {
                    return None;
                }
                self.v.alloc(nv)?
            }
        };
        let first = match self.i.alloc(ni) {
            Some(f) => f,
            None => match self.reserve(device, queue, 0, ni).then(|| self.i.alloc(ni)).flatten() {
                Some(f) => f,
                None => {
                    self.v.free(base, nv);
                    return None;
                }
            },
        };
        Some(Unfinished { base, first, vertices: 0, indices: 0 })
    }

    /// Write the next `bytes` or so of a mesh; its range once all of it is there.
    pub fn go_on(&mut self, queue: &wgpu::Queue, p: &mut Unfinished, mesh: &Mesh, bytes: usize) -> Option<MeshRange> {
        let (nv, ni) = (mesh.vertices.len(), mesh.indices.len());
        let to = nv.min(p.vertices.saturating_add((bytes / VERT_BYTES as usize).max(1)));
        if to > p.vertices {
            self.write_vertices(queue, p.base + p.vertices as u32, &mesh.vertices[p.vertices..to]);
        }
        let left = bytes.saturating_sub((to - p.vertices) * VERT_BYTES as usize);
        p.vertices = to;
        let to = ni.min(p.indices.saturating_add(left / 4));
        if to > p.indices {
            let piece = &mesh.indices[p.indices..to];
            let (a, b) = (p.first as usize + p.indices, p.first as usize + to);
            queue.write_buffer(&self.ibuf, a as u64 * 4, bytemuck::cast_slice(piece));
            if self.cpu_indices.len() < b {
                self.cpu_indices.resize(b, 0);
            }
            self.cpu_indices[a..b].copy_from_slice(piece);
            p.indices = to;
        }
        if p.vertices < nv || p.indices < ni {
            return None;
        }
        self.owned.insert(p.first, (p.base, nv as u32));
        self.clusters.waiting.insert(p.first, [ni as u32, p.base, nv as u32]);
        Some(MeshRange { first_index: p.first, index_count: ni as u32, base_vertex: p.base as i32, radius: bound_radius(mesh) })
    }

    /// Cut the meshes added since the last call into clusters (meshlets.rs), on all cores.
    pub fn make_clusters(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        use rayon::prelude::*;
        if self.clusters.waiting.is_empty() {
            return;
        }
        let waiting: Vec<(u32, [u32; 3])> = std::mem::take(&mut self.clusters.waiting).into_iter().collect();
        let (verts, indices) = (&self.cpu_vertices, &self.cpu_indices);
        let built: Vec<_> = crate::engine::frame_pool().install(|| waiting.par_iter().map(|&(first, [ni, base, nv])| crate::meshlets::build(&verts[base as usize..(base + nv) as usize], &indices[first as usize..(first + ni) as usize], base, 0)).collect());
        for (w, b) in waiting.iter().zip(built) {
            self.clusters.add(device, queue, w.0, b);
        }
    }

    /// Give a mesh's ranges back (they are reused by later meshes).
    pub fn free(&mut self, r: MeshRange) {
        if let Some((base, nv)) = self.owned.remove(&r.first_index) {
            self.clusters.free(r.first_index);
            self.v.free(base, nv);
            self.i.free(r.first_index, r.index_count);
        }
    }

    /// True when `n` vertices from `start` lie inside one allocation (CPU skinning writes stay in their mesh).
    pub fn holds_vertices(&self, start: u32, n: u32) -> bool {
        start as u64 + n as u64 <= self.v.top() as u64
    }

    /// (used, capacity) in bytes, vertices and indices together.
    pub fn bytes(&self) -> (u64, u64) {
        (self.v.used() as u64 * VERT_BYTES + self.i.used() as u64 * 4, self.v.cap() as u64 * VERT_BYTES + self.i.cap() as u64 * 4)
    }
}

/// Instances the entity buffer should hold for a frame that draws `n`: a power of two, at least `FIRST_INSTANCES`,
/// at most `ceiling`; None while the current capacity `cap` is enough.
pub fn instance_capacity(cap: usize, n: usize, ceiling: usize) -> Option<usize> {
    if n <= cap || cap >= ceiling {
        return None;
    }
    Some(n.next_power_of_two().max(FIRST_INSTANCES).min(ceiling))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::EntGpu;

    fn ent(mesh: u32, radius: f32, pos: [f32; 3], scale: f32) -> EntityDraw {
        let model = glam::Mat4::from_scale_rotation_translation(glam::Vec3::splat(scale), glam::Quat::IDENTITY, glam::Vec3::from(pos));
        EntityDraw { mesh: MeshRange { first_index: mesh * 36, index_count: 36, base_vertex: mesh as i32 * 24, radius }, gpu: EntGpu { model: model.to_cols_array_2d(), color: [1.0; 4], params: [mesh as f32, 0.0, 0.0, 0.0], shade: [0.0; 4] } }
    }

    fn sel(min_pixels: f32, budget: usize) -> Select {
        // 1000 px per radian: a 1 m sphere (radius 0.5) at 100 m is 10 px across
        Select { mpp: 0.001, min_pixels, budget, shadow_texel: [0.1, 0.4, 1.6, 6.4], shadow_min_texels: [2.0; 4], shadow_min_pixels: 3.0 }
    }

    /// A mesh that arrives in pieces is the same as one that is added whole, also when the arena grows on the way.
    #[test]
    fn a_mesh_arrives_in_pieces() {
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("a_mesh_arrives_in_pieces: no GPU adapter here, skipped");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
        let grid = |n: u32| Mesh {
            vertices: (0..n).map(|i| Vertex { pos: [i as f32, 0.0, 1.0], normal: i, color: n, uv: [0.0; 2], flags: i }).collect(),
            indices: (0..n * 3).map(|i| i % n).collect(),
        };
        let mut a = MeshArena::new(&device, 1024, 4096, wgpu::BufferUsages::empty());
        let big = grid(3000);
        let mut p = a.begin(&device, &queue, &big).unwrap();
        let (mut calls, mut other) = (0, None);
        let r = loop {
            calls += 1;
            if let Some(r) = a.go_on(&queue, &mut p, &big, 10_000) {
                break r;
            }
            if calls == 5 {
                other = a.add(&device, &queue, &grid(5000));
            }
            assert!(calls < 100);
        };
        assert!((14..=16).contains(&calls), "144 KB in pieces of 10 KB: {calls} calls");
        for (r, m) in [(r, &big), (other.unwrap(), &grid(5000))] {
            let (v, i) = a.mesh(r).unwrap();
            assert_eq!(bytemuck::cast_slice::<_, u8>(v), bytemuck::cast_slice::<_, u8>(&m.vertices));
            assert_eq!(i, &m.indices[..]);
        }
        assert_eq!(a.clusters.waiting.len(), 2, "clusters are cut from whole meshes only");
    }

    #[test]
    fn projected_size_and_threshold() {
        // radius 0.5 (a unit cube's would be 0.87; this keeps the numbers round) at 100 m and at 2 km
        let s = select(vec![ent(0, 0.5, [0.0, 0.0, -100.0], 1.0), ent(0, 0.5, [0.0, 0.0, -2000.0], 1.0)], &sel(1.5, 1000));
        assert_eq!(s.ents.len(), 1, "the far one is under 1.5 px");
        let px = s.bounds[0].px;
        assert!((px - 10.3).abs() < 0.2, "about 10 px across, got {px}");
        assert_eq!(s.stats.too_small, 1);
        // scale counts: ten times bigger at 2 km is the same 5 px
        let s = select(vec![ent(0, 0.5, [0.0, 0.0, -2000.0], 10.0)], &sel(1.5, 1000));
        assert_eq!(s.ents.len(), 1);
        assert!((s.bounds[0].px - 5.15).abs() < 0.1);
        // the camera inside the sphere: infinitely big, always kept
        let s = select(vec![ent(0, 2.0, [0.0, 1.0, 0.0], 1.0)], &sel(1.5, 1000));
        assert!(s.bounds[0].px.is_infinite());
        // min_pixels 0 keeps everything
        assert_eq!(select(vec![ent(0, 0.5, [0.0, 0.0, -1e6], 1.0)], &sel(0.0, 1000)).ents.len(), 1);
    }

    #[test]
    fn budget_keeps_the_largest() {
        // the same mesh at 1..=100 m and a huge one far away: a budget of 10 keeps the 9 nearest small ones and the
        // big one (larger on screen than all but the nearest few), not simply the 10 nearest
        let mut v: Vec<EntityDraw> = (1..=100).map(|d| ent(1, 0.5, [0.0, 0.0, -(d as f32)], 1.0)).collect();
        v.push(ent(2, 0.5, [0.0, 0.0, -500.0], 200.0));
        let s = select(v, &sel(0.0, 10));
        assert_eq!(s.ents.len(), 10);
        assert_eq!(s.stats.over_budget, 91);
        assert!(s.ents.iter().any(|e| e.mesh.first_index == 72), "the big far mesh is kept");
        let near: Vec<f32> = s.ents.iter().filter(|e| e.mesh.first_index == 36).map(|e| -e.gpu.model[3][2]).collect();
        assert_eq!(near, (1..=9).map(|d| d as f32).collect::<Vec<_>>(), "the nearest nine small ones, in the order given");
    }

    #[test]
    fn grouped_by_mesh_and_stable() {
        let v: Vec<EntityDraw> = (0..60).map(|i| ent([3, 1, 2][i % 3], 0.5, [i as f32, 0.0, -10.0], 1.0)).collect();
        let s = select(v, &sel(1.5, 1000));
        let meshes: Vec<u32> = s.ents.iter().map(|e| e.mesh.first_index / 36).collect();
        let mut sorted = meshes.clone();
        sorted.sort();
        assert_eq!(meshes, sorted, "one run per mesh");
        // within a mesh, the order they came in
        for m in 1..=3 {
            let xs: Vec<f32> = s.ents.iter().filter(|e| e.mesh.first_index / 36 == m).map(|e| e.gpu.model[3][0]).collect();
            assert!(xs.windows(2).all(|w| w[0] < w[1]));
        }
        // and the bounds follow their entities
        for (e, b) in s.ents.iter().zip(&s.bounds) {
            assert!((b.radius - (0.5 * 1.01 + 0.01)).abs() < 1e-5 && b.px > 0.0, "{:?} {b:?}", e.mesh);
        }
    }

    #[test]
    fn dissolve_band() {
        // 1.5 px threshold, band to 3 px: 1.5 px is fully dissolved, 2.25 px half, 3 px and up solid
        let at = |px: f32| {
            let d = 2.0 * (0.5 * 1.01 + 0.01) / (px * 0.001);
            let s = select(vec![ent(0, 0.5, [0.0, 0.0, -d], 1.0)], &sel(1.5, 10));
            s.ents.first().map(|e| e.gpu.model[0][3])
        };
        assert!((at(1.51).unwrap() - 1.0).abs() < 0.02);
        assert!((at(2.25).unwrap() - 0.5).abs() < 0.02);
        assert_eq!(at(3.0), Some(0.0));
        assert_eq!(at(10.0), Some(0.0));
        assert_eq!(at(1.4), None);
    }

    #[test]
    fn dissolving_ones_come_last() {
        // mesh 2 solid near, mesh 1 dissolving far, mesh 1 solid near: solid runs (1, 2) first, then the fading 1
        let v = vec![ent(2, 0.5, [0.0, 0.0, -10.0], 1.0), ent(1, 0.5, [0.0, 0.0, -500.0], 1.0), ent(1, 0.5, [0.0, 0.0, -20.0], 1.0)];
        let s = select(v, &sel(1.5, 10));
        let order: Vec<(u32, bool)> = s.ents.iter().map(|e| (e.mesh.first_index / 36, e.gpu.model[0][3] > 0.0)).collect();
        assert_eq!(order, vec![(1, false), (2, false), (1, true)]);
        assert_eq!(s.stats.fading, 1);
    }

    #[test]
    fn shadow_casters_by_cascade() {
        // texels of 0.1, 0.4, 1.6 and 6.4 m and at least 2 of them: a 1 m sphere casts into cascades 0 and 1 only
        let s = select(vec![ent(0, 0.5, [0.0, 0.0, -50.0], 1.0)], &sel(1.5, 10));
        assert_eq!(s.bounds[0].shadow, 0b011);
        // a house (radius 5 m) into all but the last, a block (radius 20 m) into all four
        let s = select(vec![ent(0, 5.0, [0.0, 0.0, -50.0], 1.0)], &sel(1.5, 10));
        assert_eq!(s.bounds[0].shadow, 0b111);
        let s = select(vec![ent(0, 20.0, [0.0, 0.0, -50.0], 1.0)], &sel(1.5, 10));
        assert_eq!(s.bounds[0].shadow, 0b1111);
        // drawn but under 3 px on screen: no shadow at all
        let s = select(vec![ent(0, 0.5, [0.0, 0.0, -500.0], 1.0)], &sel(1.5, 10));
        assert_eq!((s.ents.len(), s.bounds[0].shadow), (1, 0));
        assert_eq!(s.stats.shadow_casters, [0; 4]);
    }

    #[test]
    fn largest_first_for_a_smaller_budget() {
        let b: Vec<EntBound> = [5.0, 1.0, 9.0, 3.0, f32::INFINITY].iter().map(|&px| EntBound { radius: 1.0, px, shadow: 0 }).collect();
        assert_eq!(largest_first(&b, 3), vec![0, 2, 4]);
        assert_eq!(largest_first(&b, 10), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn range_alloc_bump_free_reuse() {
        let mut a = RangeAlloc::new(100);
        assert_eq!(a.alloc(40), Some(0));
        assert_eq!(a.alloc(40), Some(40));
        assert_eq!(a.alloc(30), None, "full: the caller grows");
        a.free(0, 40);
        assert_eq!((a.top(), a.used()), (80, 40));
        // best fit: a 10 goes in the 40 hole (the only one), then the rest of it is reused
        assert_eq!(a.alloc(10), Some(0));
        assert_eq!(a.alloc(30), Some(10));
        assert_eq!(a.used(), 80);
        // freeing the last range lowers the pointer, and holes next to it merge into that
        a.free(10, 30);
        a.free(40, 40);
        assert_eq!((a.top(), a.used()), (10, 10));
        a.free(0, 10);
        assert_eq!((a.top(), a.used()), (0, 0));
    }

    #[test]
    fn range_alloc_best_fit_and_merge() {
        let mut a = RangeAlloc::new(1000);
        let r: Vec<u32> = [100, 10, 100, 30, 100].iter().map(|&n| a.alloc(n).unwrap()).collect();
        a.free(r[1], 10);
        a.free(r[3], 30);
        // 25 fits the 30 hole better than the 10 (too small) or the bump pointer
        assert_eq!(a.alloc(25), Some(r[3]));
        // neighbours merge: free the first two 100s around the 10 hole into one 210 range
        a.free(r[0], 100);
        a.free(r[2], 100);
        assert_eq!(a.alloc(210), Some(0));
    }

    #[test]
    fn range_alloc_grows_by_doubling() {
        let mut a = RangeAlloc::new(64);
        a.alloc(60).unwrap();
        assert_eq!(a.grown(10), 128);
        assert_eq!(a.grown(500), 1024, "enough for the request, a power of two");
        assert_eq!(a.grown_by(10, 1 << 20), 128, "small ones double");
        a.set_cap(128);
        assert_eq!(a.alloc(10), Some(60));
        a.set_cap(256);
        assert_eq!(a.grown_by(200, 256), 512);
        a.set_cap(512);
        assert_eq!(a.grown_by(500, 256), 768, "big ones grow by a step");
        assert_eq!(a.grown_by(2000, 256), 2304, "or by as many as the request needs");
    }

    #[test]
    fn instance_buffer_growth() {
        assert_eq!(instance_capacity(16384, 16000, MAX_INSTANCES), None);
        assert_eq!(instance_capacity(16384, 16385, MAX_INSTANCES), Some(32768));
        assert_eq!(instance_capacity(16384, 100_000, MAX_INSTANCES), Some(131072));
        assert_eq!(instance_capacity(16384, 5_000_000, MAX_INSTANCES), Some(MAX_INSTANCES));
        assert_eq!(instance_capacity(MAX_INSTANCES, 5_000_000, MAX_INSTANCES), None, "at the ceiling the rest are not drawn");
    }

    /// How long the selection takes for a city's worth of instances (run with --ignored --nocapture).
    #[test]
    #[ignore]
    fn select_timing_100k() {
        let v: Vec<EntityDraw> = (0..100_000).map(|i| ent(i % 40, 0.87, [(i % 316) as f32 * 6.3 - 1000.0, -100.0, (i / 316) as f32 * 6.3 - 1000.0], 1.0)).collect();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let s = select(v.clone(), &sel(1.5, 131_072));
            println!("select 100k: {:.2} ms, kept {}", t.elapsed().as_secs_f64() * 1000.0, s.ents.len());
        }
    }

    #[test]
    fn mesh_bound_radius() {
        let m = crate::scene::primitive_meshes().into_iter().find(|(n, _)| *n == "cube").unwrap().1;
        assert!((bound_radius(&m) - 0.75f32.sqrt()).abs() < 1e-3, "a unit cube's corner is 0.87 m out");
    }
}
