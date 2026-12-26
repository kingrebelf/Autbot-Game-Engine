//! GPU skinning of animated glTF entities (shaders/skin.wgsl).
//!
//! Each model's bind-space vertices and bone influences are uploaded once. Every animated entity keeps its own
//! range of the entity vertex buffer (so drawing, shadows and culling are unchanged) and a slot of bone matrices
//! in one palette buffer. Per frame the CPU only writes the palettes of the entities that need a new pose
//! ([`Skinner::set_palette`]); one compute dispatch at the start of the frame then writes their skinned positions
//! and normals into their vertex ranges. When the entity vertex buffer is rebuilt (a mesh was added or removed)
//! every registered entity is skinned again from its last palette, so none falls back to its rest pose.
//! Morph targets (blend shapes) are applied in the same pass, in bind space before the bones move the vertex.
//! Cloth and hair simulation (src/cloth) adds its offsets in the same pass too, after the bones: each simulated
//! model has a map from its vertices to (up to) three proxy particles with weights, each entity a slot of the
//! proxies' position and normal offsets; both live in one buffer of words (`cloth`).

use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::collections::HashMap;
use std::sync::Arc;

/// A model's bind-space vertex as the skinning shader reads it (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub struct SrcVert {
    pub pos: [f32; 3],
    /// snorm8x3, the high byte is copied to the skinned vertex
    pub normal: u32,
    /// four bone indices, u16 each
    pub bones: [u32; 2],
    /// four weights, unorm16 each
    pub weights: [u32; 2],
}

impl SrcVert {
    pub fn new(pos: [f32; 3], normal: u32, bones: [u16; 4], weights: [f32; 4]) -> Self {
        let w = weights.map(|x| (x.clamp(0.0, 1.0) * 65535.0).round() as u32);
        SrcVert {
            pos,
            normal,
            bones: [bones[0] as u32 | (bones[1] as u32) << 16, bones[2] as u32 | (bones[3] as u32) << 16],
            weights: [w[0] | w[1] << 16, w[2] | w[3] << 16],
        }
    }
}

/// How one morph target moves one vertex in bind space (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub struct MorphGpu {
    pub target: u32,
    pub dp: [f32; 3],
    pub dn: [f32; 3],
    pub pad: u32,
}

/// What a model gives the skinner once: its bind-space vertices, and its morph targets (blend shapes): for vertex
/// v the morphs `morph_ofs[v]..morph_ofs[v + 1]` (empty `morph_ofs`: none), `targets` weights per entity.
#[derive(Default)]
pub struct Source {
    pub verts: Vec<SrcVert>,
    pub morph_ofs: Vec<u32>,
    pub morphs: Vec<MorphGpu>,
    pub targets: u32,
}

const NONE: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
struct Job {
    dst: u32,
    src: u32,
    count: u32,
    pal: u32,
    wg0: u32,
    /// first of the model's morph offsets, or NONE
    mofs: u32,
    /// first of the entity's morph weights
    mw: u32,
    /// first word of the model's cloth map (2 words a vertex), and of the entity's cloth offsets (8 words a proxy
    /// particle), or NONE
    cmap: u32,
    cofs: u32,
    pad: [u32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    /// first vertex of the entity's range in the entity vertex buffer, and its first index (the key ranges move by)
    dst: u32,
    first_index: u32,
    src: u32,
    count: u32,
    pal: u32,
    bones: u32,
    mofs: u32,
    mw: u32,
    targets: u32,
    cmap: u32,
    cofs: u32,
    csize: u32,
}

/// A model's place in the source buffers.
#[derive(Clone, Copy)]
struct ModelSlot {
    src: u32,
    count: u32,
    bones: u32,
    mofs: u32,
    targets: u32,
}

const WG: u32 = 64;
/// Workgroups per row of a dispatch (rows are added past this).
const WG_X: u32 = 32_768;

/// The engine's side of the skinner. The skinner is part of the renderer, which may be drawing the last frame while
/// the world moves on (render_ahead.rs): what the new poses change in it is noted here and done when the next frame
/// is made, and what the animation wants to know of it is kept here as it was then.
#[derive(Default)]
pub struct Desk {
    later: Vec<Box<dyn FnOnce(&mut Skinner) + Send>>,
    /// the entities it skins
    pub ids: std::collections::HashSet<u32>,
    /// `Skinner::seen`
    pub seen: Arc<HashMap<i32, (bool, f32)>>,
    /// it has looked at the skinner once
    pub looked: bool,
}

impl Desk {
    /// Do this to the skinner when the next frame is made, in the order asked for.
    pub fn later(&mut self, f: impl FnOnce(&mut Skinner) + Send + 'static) {
        self.later.push(Box::new(f));
    }

    pub fn unregister(&mut self, id: u32) {
        if self.ids.remove(&id) {
            self.later(move |s| s.unregister(id));
        }
    }

    /// Whether something waits to be done: then no frame was made since it was noted.
    pub fn waiting(&self) -> bool {
        !self.later.is_empty()
    }

    /// Do what waits, now.
    pub fn catch_up(&mut self, s: &mut Skinner) {
        for f in self.later.drain(..) {
            f(s);
        }
    }

    /// Look at the skinner again.
    pub fn look(&mut self, r: &crate::renderer::Renderer) {
        self.seen = Arc::new(r.skin.seen.clone());
        self.looked = true;
    }
}

pub struct Skinner {
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    src_buf: wgpu::Buffer,
    src_cpu: Vec<SrcVert>,
    models: HashMap<String, ModelSlot>,
    src_dirty: bool,
    /// bytes of `src_cpu`, `mofs_cpu` and `morph_cpu` that are on the GPU
    sent: [usize; 3],
    mofs_buf: wgpu::Buffer,
    mofs_cpu: Vec<u32>,
    morph_buf: wgpu::Buffer,
    morph_cpu: Vec<MorphGpu>,
    mw_buf: wgpu::Buffer,
    mw_cpu: Vec<f32>,
    mw_free: HashMap<u32, Vec<u32>>,
    mw_dirty: Option<(usize, usize)>,
    mw_grown: bool,
    pal_buf: wgpu::Buffer,
    pal_cpu: Vec<[[f32; 4]; 4]>,
    /// free palette slots by bone count
    pal_free: HashMap<u32, Vec<u32>>,
    pal_dirty: Option<(usize, usize)>,
    pal_grown: bool,
    job_buf: wgpu::Buffer,
    cloth_buf: wgpu::Buffer,
    cloth_cpu: Vec<u32>,
    /// model key -> first word of its cloth map
    cloth_maps: HashMap<String, u32>,
    /// free cloth offset slots by size (words)
    cloth_free: HashMap<u32, Vec<u32>>,
    cloth_dirty: Option<(usize, usize)>,
    cloth_grown: bool,
    slots: HashMap<u32, Slot>,
    pending: Vec<u32>,
    /// a bind group for each window of the vertex buffer, and the buffer's generation
    bind: Option<(Vec<wgpu::BindGroup>, u64)>,
    vbuf_gen: u64,
    /// animated ranges to watch (base vertex -> reach in model units), set by the animation tick
    pub watch: HashMap<i32, f32>,
    /// what the last rendered frame saw of them: base vertex -> (inside the main view, distance from the camera)
    pub seen: HashMap<i32, (bool, f32)>,
    /// entities skinned by the last dispatch, and their vertices
    pub last_jobs: usize,
    pub last_vertices: usize,
    /// the mesh ranges (first index, base vertex) the last dispatch wrote: their ray tracing BLASes are rebuilt
    /// after it, in the same encoder (Renderer::render, Rt::entity_vertices_changed)
    pub last_ranges: Vec<(u32, i32)>,
    /// the largest storage buffer one binding may cover (buffers grow to at most this)
    pub(crate) max_bytes: u64,
}

/// A buffer size for `len` bytes with room to grow, within the binding limit.
fn grown(len: u64, max: u64) -> u64 {
    (len * 2).min(max.max(len))
}

fn storage(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes.max(256).next_multiple_of(256), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

fn params(device: &wgpu::Device, windows: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some("skin params"), size: windows as u64 * PARAMS, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

/// One binding covers 2 GB at the most, and the entity meshes of a big city are more than that. So the shader sees the
/// vertex buffer through windows that overlap by half: a range starting in the first half of one lies wholly in it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Windows {
    /// bytes of the vertex buffer
    size: u64,
    /// from one window to the next
    step: u64,
}

/// The parameters of each window's dispatch lie this far apart (the largest offset alignment a device may ask for).
const PARAMS: u64 = 256;

impl Windows {
    fn new(size: u64, max: u64) -> Windows {
        Windows { size, step: if size <= max { size.max(1) } else { max / 2 / PARAMS * PARAMS } }
    }

    fn count(&self) -> usize {
        self.size.div_ceil(self.step) as usize
    }

    /// Offset and length of a window.
    fn at(&self, k: usize) -> (u64, u64) {
        let o = k as u64 * self.step;
        (o, (self.step * 2).min(self.size - o))
    }

    /// The window that holds these vertices, and the first of them counted from its start. None: past the end of the
    /// buffer, or more than half a window.
    fn holding(&self, first: u32, count: u32) -> Option<(usize, u32)> {
        let (a, n) = (first as u64 * 32, count as u64 * 32);
        let k = a / self.step;
        (a + n <= self.size && n <= self.step).then(|| (k as usize, ((a - k * self.step) / 32) as u32))
    }
}

impl Skinner {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("skin"), source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skin.wgsl").into()) });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("skin"), layout: None, module: &module, entry_point: Some("skin"), compilation_options: Default::default(), cache: None });
        let params = params(device, 1);
        Skinner {
            pipeline,
            params,
            src_buf: storage(device, "skin src", 0),
            src_cpu: vec![],
            models: HashMap::new(),
            src_dirty: false,
            sent: [0; 3],
            mofs_buf: storage(device, "skin morph offsets", 0),
            mofs_cpu: vec![],
            morph_buf: storage(device, "skin morphs", 0),
            morph_cpu: vec![],
            mw_buf: storage(device, "skin morph weights", 0),
            mw_cpu: vec![],
            mw_free: HashMap::new(),
            mw_dirty: None,
            mw_grown: false,
            max_bytes: device.limits().max_storage_buffer_binding_size,
            pal_buf: storage(device, "skin palette", 0),
            pal_cpu: vec![],
            pal_free: HashMap::new(),
            pal_dirty: None,
            pal_grown: false,
            job_buf: storage(device, "skin jobs", 0),
            cloth_buf: storage(device, "skin cloth", 0),
            cloth_cpu: vec![],
            cloth_maps: HashMap::new(),
            cloth_free: HashMap::new(),
            cloth_dirty: None,
            cloth_grown: false,
            slots: HashMap::new(),
            pending: vec![],
            bind: None,
            vbuf_gen: 0,
            watch: HashMap::new(),
            seen: HashMap::new(),
            last_jobs: 0,
            last_vertices: 0,
            last_ranges: vec![],
        }
    }

    pub fn has(&self, id: u32) -> bool {
        self.slots.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Forget every entity (switching to CPU skinning). Model data stays uploaded.
    pub fn clear(&mut self) {
        let ids: Vec<u32> = self.slots.keys().copied().collect();
        for id in ids {
            self.unregister(id);
        }
    }

    /// Start skinning an entity: `model` names the model (its source vertices are uploaded the first time),
    /// `src` makes them, `range` is the entity's own range of the entity vertex buffer.
    pub fn register(&mut self, id: u32, model: &str, bones: u32, src: impl FnOnce() -> Source, range: crate::renderer::MeshRange) {
        self.unregister(id);
        let m = *self.models.entry(model.to_string()).or_insert_with(|| {
            let v = src();
            let base = self.src_cpu.len() as u32;
            self.src_cpu.extend_from_slice(&v.verts);
            self.src_dirty = true;
            // (morphs that would take the morph buffer past what one binding may hold are left out: the model
            // still skins, without its blend shapes)
            let room = (self.morph_cpu.len() + v.morphs.len()) as u64 * std::mem::size_of::<MorphGpu>() as u64 <= self.max_bytes;
            if !room {
                log::warn!("{model}: its {} blend shape deltas do not fit the GPU morph buffer; drawn without blend shapes", v.morphs.len());
            }
            let mofs = if room && v.morph_ofs.len() == v.verts.len() + 1 && !v.morphs.is_empty() {
                let at = self.mofs_cpu.len() as u32;
                let first = self.morph_cpu.len() as u32;
                self.mofs_cpu.extend(v.morph_ofs.iter().map(|o| o + first));
                self.morph_cpu.extend_from_slice(&v.morphs);
                at
            } else {
                NONE
            };
            ModelSlot { src: base, count: v.verts.len() as u32, bones, mofs, targets: if mofs == NONE { 0 } else { v.targets } }
        });
        let (sbase, count, bones) = (m.src, m.count, m.bones);
        let mw = if m.targets == 0 {
            0
        } else {
            match self.mw_free.get_mut(&m.targets).and_then(|v| v.pop()) {
                Some(p) => p,
                None => {
                    let p = self.mw_cpu.len() as u32;
                    self.mw_cpu.resize(self.mw_cpu.len() + m.targets as usize, 0.0);
                    self.mw_grown = true;
                    p
                }
            }
        };
        let pal = match self.pal_free.get_mut(&bones).and_then(|v| v.pop()) {
            Some(p) => p,
            None => {
                let p = self.pal_cpu.len() as u32;
                self.pal_cpu.resize(self.pal_cpu.len() + bones as usize, Mat4::IDENTITY.to_cols_array_2d());
                self.pal_grown = true;
                p
            }
        };
        self.slots.insert(id, Slot { dst: range.base_vertex.max(0) as u32, first_index: range.first_index, src: sbase, count, pal, bones, mofs: m.mofs, mw, targets: m.targets, cmap: NONE, cofs: NONE, csize: 0 });
    }

    pub fn unregister(&mut self, id: u32) {
        if let Some(s) = self.slots.remove(&id) {
            self.pal_free.entry(s.bones).or_default().push(s.pal);
            if s.targets > 0 {
                self.mw_free.entry(s.targets).or_default().push(s.mw);
            }
            if s.cofs != NONE {
                self.cloth_free.entry(s.csize).or_default().push(s.cofs);
            }
            self.pending.retain(|p| *p != id);
        }
    }

    /// Follow entity ranges that moved when the renderer closed gaps in its buffer (old first index -> new range).
    pub fn remap(&mut self, moved: &HashMap<u32, crate::renderer::MeshRange>) {
        for s in self.slots.values_mut() {
            if let Some(r) = moved.get(&s.first_index) {
                s.first_index = r.first_index;
                s.dst = r.base_vertex.max(0) as u32;
            }
        }
    }

    /// The bone matrices (world * inverse bind) of an entity's new pose; it is skinned at the next dispatch.
    pub fn set_palette(&mut self, id: u32, mats: &[Mat4]) {
        let Some(s) = self.slots.get(&id) else { return };
        let (a, n) = (s.pal as usize, (s.bones as usize).min(mats.len()));
        for (k, m) in mats[..n].iter().enumerate() {
            self.pal_cpu[a + k] = m.to_cols_array_2d();
        }
        self.pal_dirty = Some(match self.pal_dirty {
            Some((lo, hi)) => (lo.min(a), hi.max(a + n)),
            None => (a, a + n),
        });
        self.pending.push(id);
    }

    /// An entity's morph target weights (one per target of its model); it is skinned at the next dispatch.
    pub fn set_morph(&mut self, id: u32, weights: &[f32]) {
        let Some(s) = self.slots.get(&id) else { return };
        let (a, n) = (s.mw as usize, (s.targets as usize).min(weights.len()));
        if n == 0 {
            return;
        }
        self.mw_cpu[a..a + n].copy_from_slice(&weights[..n]);
        self.mw_dirty = Some(match self.mw_dirty {
            Some((lo, hi)) => (lo.min(a), hi.max(a + n)),
            None => (a, a + n),
        });
        self.pending.push(id);
    }

    /// An entity's cloth offsets: for each proxy particle (position offset, 0, normal offset, 0) in model space,
    /// added after skinning through the model's map (`key` names it; `map` makes it the first time: per vertex of
    /// the model, `[a | b << 16, c | wa << 16 | wb << 24]` with 8-bit weights, or `[NONE, 0]` for a vertex the
    /// cloth does not move). None stops it (plain skinning again). It is skinned at the next dispatch.
    pub fn set_cloth(&mut self, id: u32, key: &str, map: impl FnOnce() -> Vec<[u32; 2]>, deltas: Option<&[[f32; 8]]>) {
        let Some(s) = self.slots.get(&id).copied() else { return };
        let Some(d) = deltas else {
            if s.cofs != NONE {
                self.cloth_free.entry(s.csize).or_default().push(s.cofs);
                let sl = self.slots.get_mut(&id).unwrap();
                sl.cofs = NONE;
                sl.csize = 0;
                if !self.pending.contains(&id) {
                    self.pending.push(id);
                }
            }
            return;
        };
        let cmap = *self.cloth_maps.entry(key.to_string()).or_insert_with(|| {
            let m = map();
            let at = self.cloth_cpu.len() as u32;
            self.cloth_cpu.extend(m.iter().flatten());
            // (a model whose vertex count does not match is padded: its extra vertices stay unmoved)
            let want = at as usize + s.count as usize * 2;
            while self.cloth_cpu.len() < want {
                self.cloth_cpu.extend_from_slice(&[NONE, 0]);
            }
            self.cloth_cpu.truncate(want);
            self.cloth_grown = true;
            self.cloth_dirty = Some(match self.cloth_dirty {
                Some((lo, hi)) => (lo.min(at as usize), hi.max(want)),
                None => (at as usize, want),
            });
            at
        });
        let size = (d.len() * 8) as u32;
        let mut sl = s;
        if sl.cofs == NONE || sl.csize != size {
            if sl.cofs != NONE {
                self.cloth_free.entry(sl.csize).or_default().push(sl.cofs);
            }
            sl.cofs = match self.cloth_free.get_mut(&size).and_then(|v| v.pop()) {
                Some(o) => o,
                None => {
                    let o = self.cloth_cpu.len() as u32;
                    self.cloth_cpu.resize(self.cloth_cpu.len() + size as usize, 0);
                    self.cloth_grown = true;
                    o
                }
            };
            sl.csize = size;
        }
        sl.cmap = cmap;
        let a = sl.cofs as usize;
        for (k, v) in d.iter().enumerate() {
            for (c, x) in v.iter().enumerate() {
                self.cloth_cpu[a + k * 8 + c] = x.to_bits();
            }
        }
        self.cloth_dirty = Some(match self.cloth_dirty {
            Some((lo, hi)) => (lo.min(a), hi.max(a + size as usize)),
            None => (a, a + size as usize),
        });
        self.slots.insert(id, sl);
        self.pending.push(id);
    }

    /// Skin every entity with a new palette (or all of them when the vertex buffer is new: `vbuf_gen` changed).
    /// `vbuf` is the entity vertex buffer, which needs STORAGE usage.
    pub fn dispatch(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, vbuf: &wgpu::Buffer, vbuf_gen: u64) {
        self.last_jobs = 0;
        self.last_vertices = 0;
        self.last_ranges.clear();
        if vbuf_gen != self.vbuf_gen {
            self.vbuf_gen = vbuf_gen;
            self.pending = self.slots.keys().copied().collect();
        }
        if self.pending.is_empty() || self.slots.is_empty() {
            return;
        }
        let mut rebind = false;
        if self.src_dirty {
            self.src_dirty = false;
            let bytes = std::mem::size_of_val(&self.src_cpu[..]) as u64;
            if self.src_buf.size() < bytes {
                self.src_buf = storage(device, "skin src", grown(bytes, self.max_bytes));
                rebind = true;
            }
            if rebind {
                self.sent = [0; 3];
            }
            // (only the new model's part: all of them together are tens of MB)
            let data: &[u8] = bytemuck::cast_slice(&self.src_cpu);
            queue.write_buffer(&self.src_buf, self.sent[0] as u64, &data[self.sent[0]..]);
            self.sent[0] = data.len();
            let max = self.max_bytes;
            let [_, mofs_sent, morph_sent] = &mut self.sent;
            for (buf, data, label, sent) in [(&mut self.mofs_buf, bytemuck::cast_slice::<u32, u8>(&self.mofs_cpu), "skin morph offsets", mofs_sent), (&mut self.morph_buf, bytemuck::cast_slice::<MorphGpu, u8>(&self.morph_cpu), "skin morphs", morph_sent)] {
                if data.is_empty() {
                    continue;
                }
                if buf.size() < data.len() as u64 {
                    *buf = storage(device, label, grown(data.len() as u64, max));
                    rebind = true;
                    *sent = 0;
                }
                queue.write_buffer(buf, *sent as u64, &data[*sent..]);
                *sent = data.len();
            }
        }
        if self.mw_grown {
            self.mw_grown = false;
            let bytes = std::mem::size_of_val(&self.mw_cpu[..]) as u64;
            if self.mw_buf.size() < bytes {
                self.mw_buf = storage(device, "skin morph weights", bytes * 2);
                rebind = true;
                self.mw_dirty = Some((0, self.mw_cpu.len()));
            }
        }
        if let Some((lo, hi)) = self.mw_dirty.take() {
            queue.write_buffer(&self.mw_buf, (lo * 4) as u64, bytemuck::cast_slice(&self.mw_cpu[lo..hi]));
        }
        if self.pal_grown {
            self.pal_grown = false;
            let bytes = std::mem::size_of_val(&self.pal_cpu[..]) as u64;
            if self.pal_buf.size() < bytes {
                self.pal_buf = storage(device, "skin palette", bytes * 2);
                rebind = true;
                self.pal_dirty = Some((0, self.pal_cpu.len()));
            }
        }
        if let Some((lo, hi)) = self.pal_dirty.take() {
            queue.write_buffer(&self.pal_buf, (lo * 64) as u64, bytemuck::cast_slice(&self.pal_cpu[lo..hi]));
        }
        if self.cloth_grown {
            self.cloth_grown = false;
            let bytes = std::mem::size_of_val(&self.cloth_cpu[..]) as u64;
            if self.cloth_buf.size() < bytes {
                self.cloth_buf = storage(device, "skin cloth", grown(bytes, self.max_bytes));
                rebind = true;
                self.cloth_dirty = Some((0, self.cloth_cpu.len()));
            }
        }
        if let Some((lo, hi)) = self.cloth_dirty.take() {
            let hi = hi.min(self.cloth_cpu.len());
            if lo < hi && (hi * 4) as u64 <= self.cloth_buf.size() {
                queue.write_buffer(&self.cloth_buf, (lo * 4) as u64, bytemuck::cast_slice(&self.cloth_cpu[lo..hi]));
            }
        }
        // jobs, window by window, each with its first workgroup; ranges past the end of the vertex buffer are skipped
        let windows = Windows::new(vbuf.size(), self.max_bytes);
        let mut ids = std::mem::take(&mut self.pending);
        ids.sort_unstable();
        ids.dedup();
        let mut of: Vec<Vec<Job>> = vec![vec![]; windows.count()];
        let mut totals = vec![0u32; of.len()];
        for id in ids {
            let Some(s) = self.slots.get(&id) else { continue };
            if s.count == 0 {
                continue;
            }
            let Some((k, dst)) = windows.holding(s.dst, s.count) else { continue };
            let (cmap, cofs) = if s.cofs != NONE && s.cmap != NONE { (s.cmap, s.cofs) } else { (NONE, NONE) };
            of[k].push(Job { dst, src: s.src, count: s.count, pal: s.pal, wg0: totals[k], mofs: s.mofs, mw: s.mw, cmap, cofs, pad: [0; 3] });
            totals[k] += s.count.div_ceil(WG);
            self.last_vertices += s.count as usize;
            self.last_ranges.push((s.first_index, s.dst as i32));
        }
        let jobs = of.concat();
        if jobs.is_empty() {
            return;
        }
        self.last_jobs = jobs.len();
        let bytes = std::mem::size_of_val(&jobs[..]) as u64;
        if self.job_buf.size() < bytes {
            self.job_buf = storage(device, "skin jobs", bytes * 2);
            rebind = true;
        }
        queue.write_buffer(&self.job_buf, 0, bytemuck::cast_slice(&jobs));
        if self.params.size() < of.len() as u64 * PARAMS {
            self.params = params(device, of.len());
            rebind = true;
        }
        let mut first = 0;
        for (k, (l, total)) in of.iter().zip(&totals).enumerate().filter(|x| !x.1.0.is_empty()) {
            queue.write_buffer(&self.params, k as u64 * PARAMS, bytemuck::cast_slice(&[l.len() as u32, WG_X.min(*total), *total, first]));
            first += l.len() as u32;
        }
        let vb_key = self.vbuf_gen;
        if rebind || self.bind.as_ref().is_none_or(|(_, k)| *k != vb_key) {
            let part = |buffer, (offset, size)| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset, size: std::num::NonZeroU64::new(size) });
            let group = |k: usize| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("skin"),
                    layout: &self.pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.src_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: self.pal_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: self.job_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: part(vbuf, windows.at(k)) },
                        wgpu::BindGroupEntry { binding: 4, resource: part(&self.params, (k as u64 * PARAMS, 16)) },
                        wgpu::BindGroupEntry { binding: 5, resource: self.mofs_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 6, resource: self.morph_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 7, resource: self.mw_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 8, resource: self.cloth_buf.as_entire_binding() },
                    ],
                })
            };
            let groups = (0..windows.count()).map(group).collect();
            self.bind = Some((groups, vb_key));
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("skin"), timestamp_writes: None });
        pass.set_pipeline(&self.pipeline);
        for (group, total) in self.bind.as_ref().unwrap().0.iter().zip(&totals).filter(|x| *x.1 > 0) {
            let wg_x = WG_X.min(*total);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(wg_x, total.div_ceil(wg_x), 1);
        }
    }

    /// Record what the main view saw of the watched animated ranges this frame (for animation level of detail).
    /// `draws` are (base vertex, camera-relative model matrix); `planes` the main view's cull planes.
    pub fn observe<'a>(&mut self, draws: impl Iterator<Item = (i32, &'a [[f32; 4]; 4])>, planes: &[glam::Vec4]) {
        self.seen.clear();
        if self.watch.is_empty() {
            return;
        }
        for (base, m) in draws {
            let Some(reach) = self.watch.get(&base) else { continue };
            let c = glam::Vec3::new(m[3][0], m[3][1], m[3][2]);
            let scale = (0..3).map(|k| glam::Vec3::new(m[k][0], m[k][1], m[k][2]).length()).fold(0.0, f32::max);
            // (a pose can reach further than the rest pose: half as much again)
            let r = reach * scale * 1.5 + 0.5;
            let inside = planes.iter().all(|p| p.truncate().dot(c) + p.w >= -r);
            self.seen.insert(base, (inside, c.length()));
        }
        // watched but not drawn at all (too far, or past the nearest entities the renderer draws): out of view
        for base in self.watch.keys() {
            self.seen.entry(*base).or_insert((false, f32::INFINITY));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Windows;

    /// Whatever the size of the vertex buffer, every range of it lies wholly in the window it is given.
    #[test]
    fn every_range_lies_in_one_window() {
        let max = (1u64 << 31) - 4;
        for size in [32u64, 1 << 20, 1 << 30, 1 << 31, (5 << 30) + 32 * 7] {
            let w = Windows::new(size, max);
            assert_eq!(w.count() == 1, size <= max, "{size}: {w:?}");
            let all = (size / 32) as u32;
            for count in [1u32, 75_000, 1 << 20] {
                for first in (0..40).map(|k| (all as u64 * k / 40) as u32).chain([all.saturating_sub(count)]).filter(|f| f + count <= all) {
                    let (k, dst) = w.holding(first, count).unwrap();
                    let (offset, len) = w.at(k);
                    assert!(k < w.count() && len <= max && offset % 256 == 0 && offset + len <= size);
                    assert_eq!(offset + dst as u64 * 32, first as u64 * 32);
                    assert!((dst + count) as u64 * 32 <= len, "{count} at {first} of {all}");
                }
            }
            assert_eq!(w.holding(all, 1), None);
        }
    }

    /// Buffers grow with room to spare, but never past what one binding may cover (a crowd of people with
    /// blend shapes once asked lavapipe for a 164 MB binding over its 128 MB limit).
    #[test]
    fn buffers_grow_within_the_binding_limit() {
        assert_eq!(super::grown(100, 1000), 200);
        assert_eq!(super::grown(100, 150), 150);
        assert_eq!(super::grown(200, 150), 200);
    }

    /// The skinning shader parses and validates on the CPU (the same front end the renderer uses at start-up), and
    /// its structs are laid out like the Rust ones.
    #[test]
    fn skin_shader_validates() {
        use wgpu::naga;
        let src = include_str!("../shaders/skin.wgsl");
        let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("skin.wgsl: {}", e.emit_to_string(src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("skin.wgsl: {}", e.emit_to_string(src)));
        let size = |name: &str| module.types.iter().find(|(_, t)| t.name.as_deref() == Some(name)).map(|(_, t)| t.inner.size(module.to_ctx())).unwrap();
        assert_eq!(size("Src") as usize, std::mem::size_of::<super::SrcVert>());
        assert_eq!(size("Job") as usize, std::mem::size_of::<super::Job>());
        assert_eq!(size("Morph") as usize, std::mem::size_of::<super::MorphGpu>());
    }
}
