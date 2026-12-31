//! Cluster (meshlet) culling for entity meshes: the GPU-driven path a dense city leans on.
//!
//! **Clusters.** When a mesh is added to the entity arena (ent_draw.rs `MeshArena::add`) it is also cut into clusters
//! of at most 64 vertices and 124 triangles (`meshopt::build_meshlets`), each with a bounding sphere and a normal cone
//! (`meshopt::compute_meshlet_bounds`). They live in one more growable buffer, the cluster buffer (`ClusterArena`), as
//! u32 words: per mesh its descriptors (`DESC_WORDS` each: centre, radius, cone axis and cut-off, where its vertices
//! and triangles are, how many), then each cluster's vertices (absolute vertex numbers in the arena's vertex buffer),
//! then its triangles (three 8-bit corners in a word). The arena's own index buffer is untouched: the instanced path
//! and the ray-tracing BLASes read it as before.
//!
//! **Each frame** (`MeshletGpu::prepare`, `dispatch`) the instances the CPU kept for a view (ent_draw.rs selection and
//! the renderer's per-instance frustum test) go to the GPU as one record per instance and draw list (camera solid,
//! camera dissolving, shadow cascades 0..2). A compute pass (shaders/meshlet_cull.wgsl) runs one thread per cluster of
//! every record and drops the clusters outside the view's frustum, those whose triangles all face away (normal cone,
//! camera only), those hidden behind last frame's depth pyramid (Hi-Z, camera only) and those whose screen box holds no
//! pixel centre (camera only). The survivors are written into one index buffer, each index being the cluster's slot
//! shifted by 6 bits plus the vertex within it, and each list is drawn with one `draw_indexed_indirect` through
//! entity.wgsl `vs_cluster`, which pulls the vertex from storage and shades it with the same code as the instanced path.
//! So a district of thousands of meshes is five draws, and the GPU only rasterises the clusters that can be seen.
//!
//! Animated (skinned) and soft-body meshes, whose vertices move, lose their clusters the first time their vertices are
//! written (`Renderer::entity_mesh_deforms`) and are drawn the instanced way, as is the glass pass.
//! The index buffer is sized each frame for every triangle the lists could draw; a list that would not fit in the
//! GPU's largest storage binding is drawn the instanced way that frame. The `meshlets` setting turns it all off.
//!
//! Mesh shaders: wgpu 30 has them only as an experimental feature (`EXPERIMENTAL_MESH_SHADER`, naga output on Vulkan
//! only, known failures on llvmpipe), so this path uses compute and an ordinary vertex shader that works on every GPU
//! the engine runs on. A mesh-shader variant is future work.

use crate::ent_draw::RangeAlloc;
use crate::treegen::Vertex;
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;

/// Most vertices and triangles of one cluster (the index packs the vertex in 6 bits).
pub const MAX_VERTS: usize = 64;
pub const MAX_TRIS: usize = 124;
/// How much cone culling may cost in cluster size (meshopt's trade-off, 0..1).
const CONE_WEIGHT: f32 = 0.25;
/// Words of one cluster descriptor: 0-2 centre, 3 radius, 4-6 cone axis, 7 cone cut-off (1 = no cone), 8 the word of
/// its first vertex, 9 the word of its first triangle, 10 vertices | triangles << 8, 11 unused.
pub const DESC_WORDS: u32 = 12;
/// Draw lists: the camera's solid instances, its dissolving ones, shadow cascades 0..2.
pub const LISTS: usize = 5;
/// cull flags per list (meshlet_cull.wgsl)
pub const CONE: u32 = 1;
pub const HIZ: u32 = 2;
pub const SMALL: u32 = 4;
/// words in the args buffer: 5 per list (an indexed indirect draw), the visible count, the expand dispatch
const ARGS_WORDS: usize = 32;
const VIS_COUNT: usize = 25;
/// clusters in all lists at once: the slot must fit in 26 bits
const MAX_CLUSTERS: u64 = 1 << 26;

/// A mesh's clusters in the cluster buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterRange {
    /// word of the first descriptor
    pub base: u32,
    pub count: u32,
    pub triangles: u32,
    pub words: u32,
}

/// Cut a mesh into clusters, laid out as words for the cluster buffer at word `at`; vertex numbers are offset by
/// `base_vertex` (the mesh's place in the arena). None for an empty mesh or one with indices past its vertices.
pub fn build(verts: &[Vertex], indices: &[u32], base_vertex: u32, at: u32) -> Option<(Vec<u32>, u32, u32)> {
    if indices.len() < 3 || indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= verts.len()) {
        return None;
    }
    let bytes: &[u8] = bytemuck::cast_slice(verts);
    let adapter = meshopt::VertexDataAdapter::new(bytes, std::mem::size_of::<Vertex>(), 0).ok()?;
    let m = meshopt::build_meshlets(indices, &adapter, MAX_VERTS, MAX_TRIS, CONE_WEIGHT);
    if m.is_empty() {
        return None;
    }
    let n = m.len() as u32;
    let nv: u32 = m.meshlets.iter().map(|l| l.vertex_count).sum();
    let nt: u32 = m.meshlets.iter().map(|l| l.triangle_count).sum();
    let mut out = vec![0u32; (n * DESC_WORDS + nv + nt) as usize];
    let (mut vw, mut tw) = (n * DESC_WORDS, n * DESC_WORDS + nv);
    for (k, l) in m.meshlets.iter().enumerate() {
        let ml = m.get(k);
        let b = meshopt::compute_meshlet_bounds(ml, &adapter);
        let d = k * DESC_WORDS as usize;
        let f = [b.center[0], b.center[1], b.center[2], b.radius, b.cone_axis[0], b.cone_axis[1], b.cone_axis[2], b.cone_cutoff];
        for (i, x) in f.iter().enumerate() {
            out[d + i] = x.to_bits();
        }
        out[d + 8] = at + vw;
        out[d + 9] = at + tw;
        out[d + 10] = l.vertex_count | l.triangle_count << 8;
        for &v in ml.vertices {
            out[vw as usize] = v + base_vertex;
            vw += 1;
        }
        for t in ml.triangles.chunks_exact(3).take(l.triangle_count as usize) {
            out[tw as usize] = t[0] as u32 | (t[1] as u32) << 8 | (t[2] as u32) << 16;
            tw += 1;
        }
    }
    Some((out, n, nt))
}

/// One cluster's bounds as the culling reads them (for the CPU reference and tests).
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub center: Vec3,
    pub radius: f32,
    pub axis: Vec3,
    pub cutoff: f32,
}

impl Bounds {
    pub fn from_words(w: &[u32]) -> Self {
        let f = |i: usize| f32::from_bits(w[i]);
        Bounds { center: Vec3::new(f(0), f(1), f(2)), radius: f(3), axis: Vec3::new(f(4), f(5), f(6)), cutoff: f(7) }
    }
}

/// What a list culls against (meshlet_cull.wgsl ListP).
#[derive(Clone, Copy, Debug)]
pub struct ListView {
    pub planes: [Vec4; 6],
    pub flags: u32,
    /// metres added to each radius
    pub pad: f32,
}

/// The camera data the camera-only tests need.
#[derive(Clone, Copy, Debug)]
pub struct MainView {
    pub view_proj: Mat4,
    pub screen: [f32; 2],
}

/// The CPU twin of meshlet_cull.wgsl `cluster_visible` without the Hi-Z test (which needs last frame's pyramid).
pub fn cluster_visible(l: &ListView, main: &MainView, model: &Mat4, b: &Bounds) -> bool {
    let c = model.transform_point3(b.center);
    let (sx, sy, sz) = (model.x_axis.truncate().length(), model.y_axis.truncate().length(), model.z_axis.truncate().length());
    let s = sx.max(sy).max(sz);
    let r = b.radius * s * 1.001 + 0.001 + l.pad;
    if l.planes.iter().any(|p| p.truncate().dot(c) + p.w < -r) {
        return false;
    }
    let m3 = glam::Mat3::from_mat4(*model);
    if l.flags & CONE != 0 && b.cutoff < 1.0 && m3.determinant() > 0.0 && sx.min(sy).min(sz) > s * 0.999 {
        let axis = (m3 * b.axis).normalize();
        if c.dot(axis) >= b.cutoff * c.length() + r {
            return false;
        }
    }
    if l.flags & SMALL != 0 && misses_samples(main, c, r) {
        return false;
    }
    true
}

/// True when the sphere's screen box holds no pixel centre (meshlet_cull.wgsl `misses_samples`).
pub fn misses_samples(main: &MainView, c: Vec3, r: f32) -> bool {
    let (mut lo, mut hi) = (glam::Vec2::splat(1e30), glam::Vec2::splat(-1e30));
    for k in 0..8 {
        let o = Vec3::new(if k & 1 != 0 { r } else { -r }, if k & 2 != 0 { r } else { -r }, if k & 4 != 0 { r } else { -r });
        let p = main.view_proj * (c + o).extend(1.0);
        if p.w <= 1e-3 {
            return false;
        }
        let s = (glam::Vec2::new(p.x, p.y) / p.w * glam::Vec2::new(0.5, -0.5) + 0.5) * glam::Vec2::from(main.screen);
        lo = lo.min(s);
        hi = hi.max(s);
    }
    let a = (lo - 0.5 - 1e-3).ceil();
    let b = (hi - 0.5 + 1e-3).floor();
    a.x > b.x || a.y > b.y
}

/// Last frame's depth pyramid as the culling reads it (the CPU twin of meshlet_cull.wgsl `occluded`, for tests):
/// reverse-Z depth per level, finest first, and the camera it was drawn with (camera-relative, no move since).
pub struct Pyramid {
    pub levels: Vec<(u32, u32, Vec<f32>)>,
    pub view_proj: Mat4,
    pub near: f32,
}

impl Pyramid {
    /// A pyramid from a base level (each next level the farthest, i.e. smallest, of 2x2).
    pub fn from_base(w: u32, h: u32, base: Vec<f32>, view_proj: Mat4, near: f32) -> Self {
        let mut levels = vec![(w, h, base)];
        while levels.last().is_some_and(|l| l.0 > 1 || l.1 > 1) {
            let (pw, ph, p) = levels.last().unwrap();
            let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
            let at = |x: u32, y: u32| p[(y.min(ph - 1) * pw + x.min(pw - 1)) as usize];
            let n = (0..nh).flat_map(|y| (0..nw).map(move |x| (x, y))).map(|(x, y)| at(2 * x, 2 * y).min(at(2 * x + 1, 2 * y)).min(at(2 * x, 2 * y + 1)).min(at(2 * x + 1, 2 * y + 1))).collect();
            let (pw, ph) = (*pw, *ph);
            let _ = (pw, ph);
            levels.push((nw, nh, n));
        }
        Pyramid { levels, view_proj, near }
    }

    /// meshlet_cull.wgsl `occluded` (with the camera where it was)
    pub fn occluded(&self, c: Vec3, r: f32) -> bool {
        let clip = self.view_proj * c.extend(1.0);
        let near_w = clip.w - r;
        if near_w <= self.near * 2.0 {
            return false;
        }
        let (mut uv0, mut uv1) = (glam::Vec2::splat(1e30), glam::Vec2::splat(-1e30));
        for k in 0..8 {
            let o = Vec3::new(if k & 1 != 0 { r } else { -r }, if k & 2 != 0 { r } else { -r }, if k & 4 != 0 { r } else { -r });
            let p = self.view_proj * (c + o).extend(1.0);
            if p.w <= 1e-4 {
                return false;
            }
            let uv = glam::Vec2::new(p.x, p.y) / p.w * glam::Vec2::new(0.5, -0.5) + 0.5;
            uv0 = uv0.min(uv);
            uv1 = uv1.max(uv);
        }
        if uv0.x < 0.0 || uv0.y < 0.0 || uv1.x > 1.0 || uv1.y > 1.0 {
            return false;
        }
        let (bw, bh, _) = &self.levels[0];
        let ext = (uv1 - uv0) * glam::Vec2::new(*bw as f32, *bh as f32);
        let level = (ext.x.max(ext.y).max(1.0).log2().ceil()).clamp(0.0, (self.levels.len() - 1) as f32) as usize;
        let (w, h, d) = &self.levels[level];
        let dims = glam::Vec2::new(*w as f32, *h as f32);
        let t0 = (uv0 * dims).as_ivec2();
        let t1 = (uv1 * dims).as_ivec2().min(glam::IVec2::new(*w as i32 - 1, *h as i32 - 1));
        let at = |x: i32, y: i32| d[(y as u32 * w + x as u32) as usize];
        let far = at(t0.x, t0.y).min(at(t1.x, t0.y)).min(at(t0.x, t1.y)).min(at(t1.x, t1.y));
        self.near / near_w < far
    }
}

/// `cluster_visible` with the Hi-Z test too, when the list has it and a pyramid is given (radius widened for decals
/// as in meshlet_cull.wgsl).
pub fn cluster_visible_hiz(l: &ListView, main: &MainView, model: &Mat4, b: &Bounds, hiz: &Pyramid) -> bool {
    if !cluster_visible(l, main, model, b) {
        return false;
    }
    if l.flags & HIZ == 0 {
        return true;
    }
    let c = model.transform_point3(b.center);
    let s = model.x_axis.truncate().length().max(model.y_axis.truncate().length()).max(model.z_axis.truncate().length());
    let r = b.radius * s * 1.001 + 0.001 + l.pad;
    !hiz.occluded(c, r + 0.3 + 0.006 * (c.length() + r))
}

const WORD: u64 = 4;

/// The cluster buffer: sub-allocated in words like the mesh arena's buffers, doubling when full.
pub struct ClusterArena {
    pub buf: wgpu::Buffer,
    alloc: RangeAlloc,
    /// by the mesh's first index in the arena
    meshes: HashMap<u32, ClusterRange>,
    max_bytes: u64,
    pub grows: u32,
    /// meshes left without clusters (empty, malformed or no room)
    pub skipped: u32,
    /// Meshes not cut into clusters yet, by first index (index count, base vertex, vertex count): cutting is slow (a
    /// fifth of the time to build a town), so it waits until the cluster path is first used (`MeshArena::make_clusters`).
    pub(crate) waiting: HashMap<u32, [u32; 3]>,
}

impl ClusterArena {
    pub fn new(device: &wgpu::Device, words: u32) -> Self {
        let alloc = RangeAlloc::new(words.max(4096));
        let max_bytes = device.limits().max_buffer_size.min(device.limits().max_storage_buffer_binding_size as u64);
        ClusterArena { buf: Self::buffer(device, alloc.cap()), alloc, meshes: HashMap::new(), max_bytes, grows: 0, skipped: 0, waiting: HashMap::new() }
    }

    fn buffer(device: &wgpu::Device, cap: u32) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("ent clusters"), size: cap as u64 * WORD, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false })
    }

    /// Upload the clusters of the mesh at `first_index` of the arena, as `build` cut it (None: it could not).
    pub fn add(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, first_index: u32, built: Option<(Vec<u32>, u32, u32)>) {
        // (made for word 0, then moved to where they go: the descriptors hold absolute word offsets)
        let Some((mut words, count, triangles)) = built else {
            self.skipped += 1;
            return;
        };
        let n = words.len() as u32;
        let at = match self.alloc.alloc(n) {
            Some(a) => a,
            None => {
                let cap = self.alloc.grown(n);
                if cap as u64 * WORD > self.max_bytes {
                    self.skipped += 1;
                    return;
                }
                let new = Self::buffer(device, cap);
                if self.alloc.top() > 0 {
                    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ent clusters grow") });
                    enc.copy_buffer_to_buffer(&self.buf, 0, &new, 0, self.alloc.top() as u64 * WORD);
                    queue.submit([enc.finish()]);
                }
                self.buf = new;
                self.alloc.set_cap(cap);
                self.grows += 1;
                match self.alloc.alloc(n) {
                    Some(a) => a,
                    None => {
                        self.skipped += 1;
                        return;
                    }
                }
            }
        };
        for k in 0..count as usize {
            words[k * DESC_WORDS as usize + 8] += at;
            words[k * DESC_WORDS as usize + 9] += at;
        }
        queue.write_buffer(&self.buf, at as u64 * WORD, bytemuck::cast_slice(&words));
        self.meshes.insert(first_index, ClusterRange { base: at, count, triangles, words: n });
    }

    pub fn free(&mut self, first_index: u32) {
        self.waiting.remove(&first_index);
        if let Some(r) = self.meshes.remove(&first_index) {
            self.alloc.free(r.base, r.words);
        }
    }

    pub fn get(&self, first_index: u32) -> Option<ClusterRange> {
        self.meshes.get(&first_index).copied()
    }

    /// (used, capacity) in bytes
    pub fn bytes(&self) -> (u64, u64) {
        (self.alloc.used() as u64 * WORD, self.alloc.cap() as u64 * WORD)
    }
}

/// What the cluster path did this frame (get_state `render.entities.meshlets`).
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct MeshletStats {
    /// the setting is on and the GPU can run it
    pub on: bool,
    /// bit l: list l (0 camera, 1 camera dissolving, 2..4 the first three shadow cascades) drew through clusters this frame
    pub lists: u32,
    /// instance records and clusters tested this frame
    pub records: u32,
    pub clusters_tested: u32,
    /// triangles of the instances handed to the cluster path, per list, before cluster culling
    pub triangles_offered: [u64; LISTS],
    /// triangles drawn per list after cluster culling, and clusters that survived (read back a few frames late)
    pub triangles_drawn: [u64; LISTS],
    pub clusters_visible: u32,
    /// the cluster buffer: bytes used and allocated, meshes without clusters
    pub cluster_bytes: [u64; 2],
    pub meshes_without_clusters: u32,
    /// the frame's index buffer, bytes
    pub index_bytes: u64,
}

/// One list's input: which entities, and what to cull against.
pub struct ListIn<'a> {
    pub seen: &'a [bool],
    pub range: std::ops::Range<usize>,
    pub view: ListView,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ListU {
    planes: [[f32; 4]; 6],
    info: [u32; 4],
    pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullU {
    lists: [ListU; LISTS],
    main_vp: [[f32; 4]; 4],
    screen: [f32; 4],
    counts: [u32; 4],
}

/// The GPU side: pipelines, the frame's buffers and bind groups.
pub struct MeshletGpu {
    p_cull: wgpu::ComputePipeline,
    p_finalize: wgpu::ComputePipeline,
    p_expand: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
    /// finalize's group: the args and the expand dispatch
    bg_fin: wgpu::BindGroup,
    disp: wgpu::Buffer,
    /// group 2 of the cluster draws: ents, vertices, clusters, visible slots
    pub bgl_draw: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    pub args: wgpu::Buffer,
    recs: (wgpu::Buffer, u64),
    vis: (wgpu::Buffer, u64),
    pub idx: (wgpu::Buffer, u64),
    bg: Option<wgpu::BindGroup>,
    pub bg_draw: Option<wgpu::BindGroup>,
    /// this frame: total cluster threads and whether each list draws through clusters
    threads: u32,
    pub on: [bool; LISTS],
    peek: crate::perf::BufferPeek,
    pub stats: MeshletStats,
    ceiling: u64,
    /// bytes of one window of the vertex buffer (entity.wgsl CL_CHUNK_VERTS x 32)
    window: u64,
}

fn grow(device: &wgpu::Device, b: &mut (wgpu::Buffer, u64), need: u64, label: &str, usage: wgpu::BufferUsages) {
    if need > b.1 {
        let cap = need.next_power_of_two().max(4096);
        *b = (device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: cap, usage, mapped_at_creation: false }), cap);
    }
}

impl MeshletGpu {
    pub fn new(device: &wgpu::Device, hiz_bgl: &wgpu::BindGroupLayout, pcache: Option<&wgpu::PipelineCache>) -> Self {
        let cs = wgpu::ShaderStages::COMPUTE;
        let st = |binding: u32, read_only: bool, vis: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry { binding, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("meshlet cull"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: cs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                st(1, true, cs),
                st(2, true, cs),
                st(3, true, cs),
                st(4, false, cs),
                st(5, false, cs),
                st(6, false, cs),
            ],
        });
        let bgl_fin = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("meshlet finalize"), entries: &[st(4, false, cs), st(7, false, cs)] });
        let (vf, vs) = (wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::ShaderStages::VERTEX);
        let bgl_draw = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("meshlet draw"),
            entries: &[st(0, true, vf), st(1, true, vs), st(2, true, vs), st(3, true, vs), st(4, true, vs), st(5, true, vs), st(6, true, vs)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("meshlet cull"), bind_group_layouts: &[Some(&bgl), Some(hiz_bgl)], immediate_size: 0 });
        let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("meshlet cull"), source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/meshlet_cull.wgsl").into()) });
        let layout_fin = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("meshlet finalize"), bind_group_layouts: &[Some(&bgl_fin)], immediate_size: 0 });
        let pl = |e: &str, layout: &wgpu::PipelineLayout| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: Some(layout), module: &m, entry_point: Some(e), compilation_options: Default::default(), cache: pcache });
        let p = |e: &str| pl(e, &layout);
        let args = device.create_buffer(&wgpu::BufferDescriptor { label: Some("meshlet args"), size: ARGS_WORDS as u64 * 4, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let disp = device.create_buffer(&wgpu::BufferDescriptor { label: Some("meshlet dispatch"), size: 16, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT, mapped_at_creation: false });
        let bg_fin = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("meshlet finalize"), layout: &bgl_fin, entries: &[wgpu::BindGroupEntry { binding: 4, resource: args.as_entire_binding() }, wgpu::BindGroupEntry { binding: 7, resource: disp.as_entire_binding() }] });
        let su = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let b = |label: &str, size: u64, usage: wgpu::BufferUsages| (device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false }), size);
        let l = device.limits();
        MeshletGpu {
            p_cull: p("cull"),
            p_finalize: pl("finalize", &layout_fin),
            p_expand: p("expand"),
            bgl,
            bg_fin,
            disp,
            bgl_draw,
            ubuf: device.create_buffer(&wgpu::BufferDescriptor { label: Some("meshlet params"), size: std::mem::size_of::<CullU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
            args,
            recs: b("meshlet records", 4096, su),
            vis: b("meshlet visible", 4096, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC),
            idx: b("meshlet indices", 4096, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_SRC),
            bg: None,
            bg_draw: None,
            threads: 0,
            on: [false; LISTS],
            peek: crate::perf::BufferPeek::new(device, ARGS_WORDS as u64 * 4),
            stats: MeshletStats::default(),
            ceiling: (l.max_storage_buffer_binding_size as u64).min(l.max_buffer_size),
            window: Self::window_of(device),
        }
    }

    fn window_of(device: &wgpu::Device) -> u64 {
        let l = device.limits();
        // (a multiple of the vertex size and of the binding offset alignment)
        let a = (l.min_storage_buffer_offset_alignment as u64).max(32);
        ((l.max_storage_buffer_binding_size as u64).min(l.max_buffer_size).min(1 << 31) / a * a / 32) * 32
    }

    /// Vertices in one window of the vertex buffer: entity.wgsl's `CL_CHUNK_VERTS` for this device.
    pub fn chunk_verts(device: &wgpu::Device) -> u32 {
        (Self::window_of(device) / 32) as u32
    }

    /// Whether a vertex buffer of `bytes` can be read by the cluster draws (four windows).
    pub fn fits_vertices(&self, bytes: u64) -> bool {
        bytes <= 4 * self.window
    }

    /// Lay out this frame's lists: records, params, args, buffers and bind groups. `clusters[i]` is entity i's mesh's
    /// clusters (None: the instanced path). Returns which lists draw through clusters (`self.on`).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lists: &[ListIn; LISTS], clusters: &[Option<ClusterRange>], main: &MainView, ent_buf: &wgpu::Buffer, vbuf: &wgpu::Buffer, cl: &ClusterArena) -> [bool; LISTS] {
        let mut recs: Vec<[u32; 4]> = vec![];
        let mut on = [false; LISTS];
        let (mut threads, mut idx_words, mut vis_n) = (0u64, 0u64, 0u64);
        let mut cu: CullU = bytemuck::Zeroable::zeroed();
        let mut offered = [0u64; LISTS];
        for (l, li) in lists.iter().enumerate() {
            let start = recs.len();
            let (mut t, mut tris) = (0u64, 0u64);
            for i in li.range.clone() {
                if !li.seen[i] {
                    continue;
                }
                if let Some(c) = clusters[i] {
                    recs.push([i as u32, c.base, c.count | (l as u32) << 24, (threads + t) as u32]);
                    t += c.count as u64;
                    tris += c.triangles as u64;
                }
            }
            if t == 0 {
                continue;
            }
            // (it must fit with the lists before it; else this list draws the instanced way)
            let fits = (idx_words + tris * 3) * 4 <= self.ceiling && (vis_n + t) * 16 <= self.ceiling && vis_n + t <= MAX_CLUSTERS && recs.len() as u64 * 16 <= self.ceiling;
            if !fits {
                recs.truncate(start);
                continue;
            }
            on[l] = true;
            offered[l] = tris;
            cu.lists[l] = ListU { planes: li.view.planes.map(|p| p.to_array()), info: [li.view.flags, idx_words as u32, 0, 0], pad: [li.view.pad, 0.0, 0.0, 0.0] };
            idx_words += tris * 3;
            vis_n += t;
            threads += t;
        }
        self.on = on;
        self.threads = threads as u32;
        self.stats.on = true;
        self.stats.lists = on.iter().enumerate().fold(0, |m, (l, &o)| m | (o as u32) << l);
        self.stats.records = recs.len() as u32;
        self.stats.clusters_tested = threads as u32;
        self.stats.triangles_offered = offered;
        (self.stats.cluster_bytes, self.stats.meshes_without_clusters) = ({ let (a, b) = cl.bytes(); [a, b] }, cl.skipped);
        self.stats.index_bytes = idx_words * 4;
        if threads == 0 {
            self.bg = None;
            self.bg_draw = None;
            return on;
        }
        grow(device, &mut self.recs, recs.len() as u64 * 16, "meshlet records", wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        grow(device, &mut self.vis, vis_n * 16, "meshlet visible", wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        grow(device, &mut self.idx, idx_words * 4, "meshlet indices", wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_SRC);
        queue.write_buffer(&self.recs.0, 0, bytemuck::cast_slice(&recs));
        let width = 65535u32 * 64;
        cu.main_vp = main.view_proj.to_cols_array_2d();
        cu.screen = [main.screen[0], main.screen[1], 0.0, 0.0];
        cu.counts = [threads as u32, recs.len() as u32, width, 0];
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&cu));
        let mut args = [0u32; ARGS_WORDS];
        for l in 0..LISTS {
            args[l * 5 + 1] = 1;
            args[l * 5 + 2] = cu.lists[l].info[1];
        }
        queue.write_buffer(&self.args, 0, bytemuck::cast_slice(&args));
        fn e(b: u32, buf: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: buf.as_entire_binding() }
        }
        self.bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("meshlet cull"),
            layout: &self.bgl,
            entries: &[e(0, &self.ubuf), e(1, &self.recs.0), e(2, ent_buf), e(3, &cl.buf), e(4, &self.args), e(5, &self.vis.0), e(6, &self.idx.0)],
        }));
        // the vertex buffer in windows (a window past its end binds the first one again)
        let win = |k: u64| {
            let (off, size) = if k * self.window < vbuf.size() { (k * self.window, (vbuf.size() - k * self.window).min(self.window)) } else { (0, vbuf.size().min(self.window)) };
            wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: vbuf, offset: off, size: std::num::NonZeroU64::new(size) })
        };
        self.bg_draw = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("meshlet draw"),
            layout: &self.bgl_draw,
            entries: &[
                e(0, ent_buf),
                wgpu::BindGroupEntry { binding: 1, resource: win(0) },
                e(2, &cl.buf),
                e(3, &self.vis.0),
                wgpu::BindGroupEntry { binding: 4, resource: win(1) },
                wgpu::BindGroupEntry { binding: 5, resource: win(2) },
                wgpu::BindGroupEntry { binding: 6, resource: win(3) },
            ],
        }));
        on
    }

    /// The culling and expansion passes (in the frame's compute pass, before anything draws entities).
    pub fn dispatch(&self, cpass: &mut wgpu::ComputePass, hiz: &wgpu::BindGroup) {
        let Some(bg) = self.bg.as_ref() else { return };
        cpass.set_bind_group(0, bg, &[]);
        cpass.set_bind_group(1, hiz, &[]);
        cpass.set_pipeline(&self.p_cull);
        let groups = self.threads.div_ceil(64);
        cpass.dispatch_workgroups(groups.min(65535), groups.div_ceil(65535), 1);
        cpass.set_pipeline(&self.p_finalize);
        cpass.set_bind_group(0, &self.bg_fin, &[]);
        cpass.dispatch_workgroups(1, 1, 1);
        cpass.set_pipeline(&self.p_expand);
        cpass.set_bind_group(0, bg, &[]);
        cpass.set_bind_group(1, hiz, &[]);
        cpass.dispatch_workgroups_indirect(&self.disp, 0);
    }

    /// Draw list `l` (its pipeline and the other groups already set).
    pub fn draw(&self, pass: &mut wgpu::RenderPass, l: usize) -> bool {
        let Some(bg) = self.bg_draw.as_ref() else { return false };
        if !self.on[l] {
            return false;
        }
        pass.set_bind_group(2, bg, &[]);
        pass.set_index_buffer(self.idx.0.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed_indirect(&self.args, l as u64 * 20);
        true
    }

    /// Queue the read-back of the counts (before submit) ...
    pub fn copy_counts(&mut self, enc: &mut wgpu::CommandEncoder) {
        if self.bg.is_some() {
            self.peek.copy(enc, &self.args, self.stats.lists);
        }
    }

    /// ... and take any that arrived (after submit).
    pub fn after_submit(&mut self) {
        self.peek.after_submit();
        let a = &self.peek.latest;
        // (a read-back that arrives after the path was switched off belongs to an earlier frame)
        if self.stats.on && a.len() >= ARGS_WORDS {
            for l in 0..LISTS {
                self.stats.triangles_drawn[l] = if self.peek.latest_tag & (1 << l) != 0 { a[l * 5] as u64 / 3 } else { 0 };
            }
            self.stats.clusters_visible = a[VIS_COUNT];
        }
    }

    /// The setting is off or the GPU cannot run it this frame.
    pub fn idle(&mut self) {
        self.on = [false; LISTS];
        self.bg = None;
        self.bg_draw = None;
        self.stats = MeshletStats::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treegen::Mesh;

    /// The cull shader parses and validates on the CPU, and its structs are laid out like the Rust ones.
    #[test]
    fn cull_shader_validates() {
        use wgpu::naga;
        let src = include_str!("../shaders/meshlet_cull.wgsl");
        let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("meshlet_cull.wgsl: {}", e.emit_to_string(src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("meshlet_cull.wgsl: {}", e.emit_to_string(src)));
        let size = |name: &str| module.types.iter().find(|(_, t)| t.name.as_deref() == Some(name)).map(|(_, t)| t.inner.size(module.to_ctx())).unwrap();
        assert_eq!(size("ListP") as usize, std::mem::size_of::<ListU>());
        assert_eq!(size("CullU") as usize, std::mem::size_of::<CullU>());
        assert_eq!(size("Ent") as usize, std::mem::size_of::<crate::renderer::EntGpu>());
    }

    /// A grid of `n` x `n` quads in the XZ plane facing +Y (two triangles each), counter-clockwise from above.
    fn grid(n: u32) -> Mesh {
        let mut m = Mesh::default();
        for z in 0..=n {
            for x in 0..=n {
                m.vertices.push(Vertex { pos: [x as f32, 0.0, z as f32], normal: crate::treegen::pack_snorm(Vec3::Y), color: 0, uv: [0.0; 2], flags: 6 });
            }
        }
        let w = n + 1;
        for z in 0..n {
            for x in 0..n {
                let (a, b, c, d) = (z * w + x, z * w + x + 1, (z + 1) * w + x, (z + 1) * w + x + 1);
                // (seen from above, +Y, with x east and z south: a, c, b is counter-clockwise)
                m.indices.extend([a, c, b, b, c, d]);
            }
        }
        m
    }

    fn words(m: &Mesh, base: u32, at: u32) -> (Vec<u32>, u32, u32) {
        build(&m.vertices, &m.indices, base, at).expect("clusters")
    }

    #[test]
    fn clusters_cover_every_triangle_once() {
        let m = grid(40); // 3200 triangles, 1681 vertices
        let (w, n, tris) = words(&m, 1000, 500);
        assert_eq!(tris, 3200);
        assert!(n >= 3200 / MAX_TRIS as u32 && n < 3200 / 40, "{n} clusters");
        let mut seen: Vec<[u32; 3]> = vec![];
        for k in 0..n as usize {
            let d = &w[k * DESC_WORDS as usize..];
            let (nv, nt) = (d[10] & 255, d[10] >> 8);
            assert!(nv as usize <= MAX_VERTS && nt as usize <= MAX_TRIS && nt > 0);
            let (v0, t0) = (d[8] - 500, d[9] - 500);
            for t in 0..nt {
                let p = w[(t0 + t) as usize];
                let corner = |s: u32| {
                    let lv = (p >> s) & 255;
                    assert!(lv < nv);
                    w[(v0 + lv) as usize] - 1000
                };
                let mut tri = [corner(0), corner(8), corner(16)];
                // (the winding is kept: rotate the smallest first)
                let r = (0..3).min_by_key(|&i| tri[i]).unwrap();
                tri.rotate_left(r);
                seen.push(tri);
            }
            // the sphere holds the cluster's vertices
            let b = Bounds::from_words(d);
            for lv in 0..nv {
                let p = Vec3::from(m.vertices[(w[(v0 + lv) as usize] - 1000) as usize].pos);
                assert!(p.distance(b.center) <= b.radius * 1.0001 + 1e-4);
            }
            // a flat patch facing up: a tight cone round +Y
            assert!(b.axis.dot(Vec3::Y) > 0.99 && b.cutoff < 0.2, "{b:?}");
        }
        let mut want: Vec<[u32; 3]> = m.indices.chunks(3).map(|t| {
            let mut tri = [t[0], t[1], t[2]];
            let r = (0..3).min_by_key(|&i| tri[i]).unwrap();
            tri.rotate_left(r);
            tri
        }).collect();
        seen.sort();
        want.sort();
        assert_eq!(seen, want, "every triangle exactly once, same winding");
    }

    #[test]
    fn malformed_meshes_have_no_clusters() {
        let mut m = grid(2);
        assert!(build(&m.vertices, &[], 0, 0).is_none());
        m.indices.push(9999);
        m.indices.extend([0, 1]);
        assert!(build(&m.vertices, &m.indices, 0, 0).is_none());
    }

    fn view(yaw: f32) -> (Mat4, [Vec4; 6]) {
        let proj = glam::camera::rh::proj::directx::perspective_infinite_reverse(1.0, 16.0 / 9.0, 0.1);
        let v = Mat4::from_rotation_y(yaw).inverse();
        let vp = proj * v;
        (vp, crate::meshlets::tests::planes(vp))
    }

    pub(crate) fn planes(vp: Mat4) -> [Vec4; 6] {
        let r = [vp.row(0), vp.row(1), vp.row(2), vp.row(3)];
        let n = |p: Vec4| p / p.truncate().length();
        // left, right, bottom, top, near (reverse-Z: z <= w), and a far plane that keeps everything
        [n(r[3] + r[0]), n(r[3] - r[0]), n(r[3] + r[1]), n(r[3] - r[1]), n(r[3] - r[2]), Vec4::new(0.0, 0.0, 0.0, 1.0)]
    }

    #[test]
    fn cpu_culling_rules() {
        let (vp, pl) = view(0.0);
        let main = MainView { view_proj: vp, screen: [1280.0, 720.0] };
        let lv = ListView { planes: pl, flags: CONE | SMALL, pad: 0.0 };
        let up = Bounds { center: Vec3::ZERO, radius: 1.0, axis: Vec3::Y, cutoff: 0.1 };
        let at = |p: Vec3| Mat4::from_translation(p);
        // in front, below the camera, facing up at it: drawn
        assert!(cluster_visible(&lv, &main, &at(Vec3::new(0.0, -5.0, -20.0)), &up));
        // behind the camera: frustum
        assert!(!cluster_visible(&lv, &main, &at(Vec3::new(0.0, -5.0, 20.0)), &up));
        // above the camera facing up: every triangle faces away (cone)
        assert!(!cluster_visible(&lv, &main, &at(Vec3::new(0.0, 5.0, -20.0)), &up));
        // ... but not when the instance is stretched or mirrored (the cone no longer holds), nor for shadows
        let stretched = Mat4::from_scale_rotation_translation(Vec3::new(1.0, 3.0, 1.0), glam::Quat::IDENTITY, Vec3::new(0.0, 5.0, -20.0));
        assert!(cluster_visible(&lv, &main, &stretched, &up));
        let mirrored = Mat4::from_scale_rotation_translation(Vec3::new(-1.0, 1.0, 1.0), glam::Quat::IDENTITY, Vec3::new(0.0, 5.0, -20.0));
        assert!(cluster_visible(&lv, &main, &mirrored, &up));
        assert!(cluster_visible(&ListView { flags: 0, ..lv }, &main, &at(Vec3::new(0.0, 5.0, -20.0)), &up));
        // turned upside down by a rotation, the same cluster faces the camera again
        let flipped = Mat4::from_rotation_translation(glam::Quat::from_rotation_x(std::f32::consts::PI), Vec3::new(0.0, 5.0, -20.0));
        assert!(cluster_visible(&lv, &main, &flipped, &up));
        // tiny and far between pixel centres: no sample, culled; bigger: kept
        let speck = Bounds { radius: 0.0005, cutoff: 1.0, ..up };
        let mut culled = 0;
        for k in 0..100 {
            if !cluster_visible(&lv, &main, &at(Vec3::new(k as f32 * 0.37, 0.0, -300.0)), &speck) {
                culled += 1;
            }
        }
        assert!(culled > 90, "specks culled {culled} of 100");
        assert!(cluster_visible(&lv, &main, &at(Vec3::new(0.0, 0.0, -300.0)), &Bounds { radius: 2.0, cutoff: 1.0, ..up }));
        // shadow slack widens the frustum test
        let edge = at(Vec3::new(0.0, 0.0, 1.05));
        assert!(!cluster_visible(&ListView { flags: 0, ..lv }, &main, &edge, &Bounds { radius: 1.0, cutoff: 1.0, ..up }));
        assert!(cluster_visible(&ListView { flags: 0, pad: 0.2, ..lv }, &main, &edge, &Bounds { radius: 1.0, cutoff: 1.0, ..up }));
    }

    /// The small-primitive test never drops a cluster that actually covers a pixel centre: rasterise its sphere's
    /// silhouette by brute force at random places.
    #[test]
    fn small_culling_is_conservative() {
        let (vp, _) = view(0.3);
        let main = MainView { view_proj: vp, screen: [320.0, 180.0] };
        let mut s = 12345u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32
        };
        let inv = vp.inverse();
        let mut kept_specks = 0;
        for _ in 0..3000 {
            // a point through a random spot on the screen, at a random distance, with a radius of a few pixels or less
            let (px, py, d) = (rnd() * 320.0, rnd() * 180.0, 5.0 + rnd() * 500.0);
            let ndc = Vec3::new(px / 160.0 - 1.0, 1.0 - py / 90.0, 0.5);
            let dir = (inv.project_point3(ndc)).normalize();
            let c = dir * d;
            let r = d * 0.0015 * rnd() * 3.0;
            if misses_samples(&main, c, r) {
                // no pixel centre may fall inside the sphere's projection: check the 3x3 centres round it
                let q = vp * c.extend(1.0);
                let sp = (glam::Vec2::new(q.x, q.y) / q.w * glam::Vec2::new(0.5, -0.5) + 0.5) * glam::Vec2::new(320.0, 180.0);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let pc = (sp + glam::Vec2::new(dx as f32, dy as f32)).floor() + 0.5;
                        let n = Vec3::new(pc.x / 160.0 - 1.0, 1.0 - pc.y / 90.0, 0.5);
                        let ray = inv.project_point3(n).normalize();
                        // distance from the sphere's centre to the ray through that pixel centre
                        let off = (c - ray * c.dot(ray)).length();
                        assert!(off > r, "a pixel centre at {pc} is inside a culled sphere ({c}, r {r})");
                    }
                }
            } else if r < d * 0.0005 {
                kept_specks += 1;
            }
        }
        // (and it does cull: most specks under a third of a pixel are kept only when they straddle a centre)
        assert!(kept_specks < 600, "{kept_specks}");
    }

    fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = crate::robust::gpu_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .ok()
    }

    /// A scene for the GPU tests: a grid patch and a sphere, instanced `n` times in front of and round the camera
    /// (turned, some stretched). Returns the cluster arena, every cluster word, models, GPU entities, clusters per entity.
    #[allow(clippy::type_complexity)]
    fn scene(device: &wgpu::Device, queue: &wgpu::Queue, n: usize) -> (ClusterArena, Vec<u32>, Vec<Mat4>, Vec<crate::renderer::EntGpu>, Vec<Option<ClusterRange>>) {
        let a = grid(24);
        // (its own sphere, not the built-in one: with more triangles the lists outgrow the index buffer's ceiling, and then
        // `prepare` rightly leaves one of them to the instanced path)
        let b = crate::scene::sphere(24, 16);
        let mut cl = ClusterArena::new(device, 1024);
        cl.add(device, queue, 0, build(&a.vertices, &a.indices, 0, 0));
        cl.add(device, queue, 100_000, build(&b.vertices, &b.indices, a.vertices.len() as u32, 0));
        let (ca, cb) = (cl.get(0).unwrap(), cl.get(100_000).unwrap());
        let mut all = vec![0u32; (cb.base + cb.words) as usize];
        let wa = build(&a.vertices, &a.indices, 0, ca.base).unwrap().0;
        let wb = build(&b.vertices, &b.indices, a.vertices.len() as u32, cb.base).unwrap().0;
        all[ca.base as usize..(ca.base + ca.words) as usize].copy_from_slice(&wa);
        all[cb.base as usize..(cb.base + cb.words) as usize].copy_from_slice(&wb);
        let mut s = 99u32;
        let mut rnd = || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 8) as f32 / (1u32 << 24) as f32
        };
        let (mut models, mut ents, mut clusters) = (vec![], vec![], vec![]);
        for i in 0..n {
            let p = Vec3::new(rnd() * 400.0 - 200.0, rnd() * 60.0 - 30.0, rnd() * 400.0 - 300.0);
            let q = glam::Quat::from_euler(glam::EulerRot::YXZ, rnd() * 6.3, rnd() * 6.3, 0.0);
            let sc = if i % 7 == 0 { Vec3::new(1.0, 2.5, 1.0) } else { Vec3::splat(0.2 + rnd() * 3.0) };
            let m = Mat4::from_scale_rotation_translation(sc, q, p);
            models.push(m);
            ents.push(crate::renderer::EntGpu { model: m.to_cols_array_2d(), color: [1.0; 4], params: [0.0; 4], shade: [0.0; 4] });
            clusters.push(Some(if i % 2 == 0 { ca } else { cb }));
        }
        (cl, all, models, ents, clusters)
    }

    /// Run the culling on the GPU with a Hi-Z pyramid (None: unusable). Returns (args, visible records, indices) and
    /// the clusters tested.
    #[allow(clippy::too_many_arguments)]
    fn run(device: &wgpu::Device, queue: &wgpu::Queue, lists: &[ListIn; LISTS], clusters: &[Option<ClusterRange>], main: &MainView, ents: &[crate::renderer::EntGpu], cl: &ClusterArena, hiz: Option<&Pyramid>) -> (Vec<u32>, Vec<u32>, Vec<u32>, u32) {
        use wgpu::util::DeviceExt;
        let ent_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(ents), usage: wgpu::BufferUsages::STORAGE });
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 1024, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let cs = wgpu::ShaderStages::COMPUTE;
        let hiz_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: cs, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: cs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        // the pyramid as hiz.rs lays it out, and its uniform (hiz.rs HizU)
        let (w, h, mips) = hiz.map(|p| (p.levels[0].0, p.levels[0].1, p.levels.len() as u32)).unwrap_or((1, 1, 1));
        let tex = device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: mips, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R32Float, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        let mut hu = [0f32; 28];
        if let Some(p) = hiz {
            for (m, (lw, lh, d)) in p.levels.iter().enumerate() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: m as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(d),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(*lh) },
                    wgpu::Extent3d { width: *lw, height: *lh, depth_or_array_layers: 1 },
                );
            }
            hu[..16].copy_from_slice(&p.view_proj.to_cols_array());
            hu[16..20].copy_from_slice(&[0.0, 0.0, 0.0, 1.0]);
            hu[20..24].copy_from_slice(&[w as f32, h as f32, mips as f32, p.near]);
        }
        let hub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&hu), usage: wgpu::BufferUsages::UNIFORM });
        let hiz_bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &hiz_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())) }, wgpu::BindGroupEntry { binding: 1, resource: hub.as_entire_binding() }] });
        let mut g = MeshletGpu::new(device, &hiz_bgl, None);
        g.prepare(device, queue, lists, clusters, main, &ent_buf, &vbuf, cl);
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut c = enc.begin_compute_pass(&Default::default());
            g.dispatch(&mut c, &hiz_bg);
        }
        let read = |enc: &mut wgpu::CommandEncoder, src: &wgpu::Buffer, size: u64| {
            let r = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            enc.copy_buffer_to_buffer(src, 0, &r, 0, size);
            r
        };
        let ra = read(&mut enc, &g.args, ARGS_WORDS as u64 * 4);
        let rv = read(&mut enc, &g.vis.0, g.vis.1);
        let ri = read(&mut enc, &g.idx.0, g.idx.1);
        queue.submit([enc.finish()]);
        for r in [&ra, &rv, &ri] {
            r.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let get = |r: &wgpu::Buffer| -> Vec<u32> { bytemuck::cast_slice(&r.slice(..).get_mapped_range().unwrap()).to_vec() };
        (get(&ra), get(&rv), get(&ri), g.stats.clusters_tested)
    }

    /// (list, entity, descriptor) of the clusters the GPU kept, and of those the CPU rules keep, with triangles per list.
    #[allow(clippy::type_complexity)]
    fn compare(lists: &[ListIn; LISTS], clusters: &[Option<ClusterRange>], models: &[Mat4], all: &[u32], main: &MainView, hiz: &Pyramid, args: &[u32], vis: &[u32]) -> (Vec<(u32, u32, u32)>, Vec<(u32, u32, u32)>, [u32; LISTS]) {
        let mut cpu = vec![];
        let mut tris = [0u32; LISTS];
        for (l, li) in lists.iter().enumerate() {
            for i in li.range.clone() {
                let c = clusters[i].unwrap();
                for k in 0..c.count {
                    let d = c.base + k * DESC_WORDS;
                    if cluster_visible_hiz(&li.view, main, &models[i], &Bounds::from_words(&all[d as usize..]), hiz) {
                        cpu.push((l as u32, i as u32, d));
                        tris[l] += all[d as usize + 10] >> 8;
                    }
                }
            }
        }
        let nv = args[VIS_COUNT] as usize;
        let list_of = |first: u32| (0..LISTS).rev().find(|&l| !lists[l].range.is_empty() && first >= args[l * 5 + 2]).unwrap() as u32;
        let mut gpu: Vec<(u32, u32, u32)> = (0..nv).map(|s| (list_of(vis[s * 4 + 2]), vis[s * 4], vis[s * 4 + 1])).collect();
        gpu.sort();
        cpu.sort();
        (gpu, cpu, tris)
    }

    fn differ(a: &[(u32, u32, u32)], b: &[(u32, u32, u32)]) -> usize {
        a.iter().filter(|x| b.binary_search(x).is_err()).count() + b.iter().filter(|x| a.binary_search(x).is_err()).count()
    }

    /// The GPU pass keeps exactly the clusters the CPU rules keep (Hi-Z unusable here), and its index buffer holds
    /// their triangles. Skipped where there is no GPU adapter.
    #[test]
    fn gpu_culling_matches_cpu() {
        let _gpu = crate::robust::gpu_test();
        let Some((device, queue)) = gpu() else {
            eprintln!("gpu_culling_matches_cpu: no GPU adapter here, skipped");
            return;
        };
        let n = 3000;
        let (cl, all, models, ents, clusters) = scene(&device, &queue, n);
        let (vp, pl) = view(0.2);
        let main = MainView { view_proj: vp, screen: [640.0, 360.0] };
        let (_, pl2) = view(1.4);
        let seen = vec![true; n];
        let lists: [ListIn; LISTS] = [
            ListIn { seen: &seen, range: 0..n / 2, view: ListView { planes: pl, flags: CONE | SMALL | HIZ, pad: 0.0 } },
            ListIn { seen: &seen, range: n / 2..n, view: ListView { planes: pl, flags: CONE | SMALL, pad: 0.0 } },
            ListIn { seen: &seen, range: 0..n, view: ListView { planes: pl2, flags: 0, pad: 0.16 } },
            ListIn { seen: &seen, range: 0..0, view: ListView { planes: pl2, flags: 0, pad: 0.0 } },
            ListIn { seen: &seen, range: 0..0, view: ListView { planes: pl2, flags: 0, pad: 0.0 } },
        ];
        let (args, vis, idx, tested) = run(&device, &queue, &lists, &clusters, &main, &ents, &cl, None);
        // (an all-sky pyramid hides nothing: the CPU's Hi-Z test answers as the unusable one does)
        let sky = Pyramid::from_base(1, 1, vec![0.0], vp, 0.1);
        let (gpu, cpu, cpu_tris) = compare(&lists, &clusters, &models, &all, &main, &sky, &args, &vis);
        let nv = gpu.len();
        let d = differ(&gpu, &cpu);
        eprintln!("gpu clusters: {nv} visible of {tested} tested, {d} differ from the CPU");
        assert!(nv > 1000 && nv < tested as usize, "{nv} of {tested}");
        // (float rounding may put a cluster grazing a plane or the cone on one side or the other)
        assert!(d * 500 <= cpu.len(), "{d} of {} differ", cpu.len());
        for l in 0..3 {
            let gt = args[l * 5] / 3;
            assert!((gt as i64 - cpu_tris[l] as i64).unsigned_abs() as u32 <= cpu_tris[l] / 200 + 124, "list {l}: {gt} vs {}", cpu_tris[l]);
        }
        // the indices: each visible cluster's triangles at its place, vertex within the cluster, slot in the high bits
        for s in 0..nv {
            let (d, first, nt) = (vis[s * 4 + 1], vis[s * 4 + 2], vis[s * 4 + 3]);
            let nverts = all[d as usize + 10] & 255;
            assert_eq!(nt, all[d as usize + 10] >> 8);
            for t in 0..nt * 3 {
                let x = idx[(first + t) as usize];
                assert_eq!(x >> 6, s as u32);
                assert!(x & 63 < nverts);
            }
            let p = all[all[d as usize + 9] as usize];
            assert_eq!(idx[first as usize] & 63, p & 255);
        }
    }

    /// Hi-Z occlusion on the GPU agrees with the CPU twin: a wall at 60 m over the left half of last frame's picture
    /// hides the clusters behind it, and nothing on the open right half is dropped. (On lavapipe this caught the
    /// shader reading a level's size with `textureDimensions(hiz, level)`, which gave the size of the level above.)
    #[test]
    fn gpu_hiz_matches_cpu() {
        let _gpu = crate::robust::gpu_test();
        let Some((device, queue)) = gpu() else {
            eprintln!("gpu_hiz_matches_cpu: no GPU adapter here, skipped");
            return;
        };
        let n = 3000;
        let (cl, all, models, ents, clusters) = scene(&device, &queue, n);
        let (vp, pl) = view(0.2);
        let main = MainView { view_proj: vp, screen: [640.0, 360.0] };
        // the base level: 128 x 64, a wall (reverse-Z depth 0.1 / 60) on the left 70 columns, a ragged edge, sky beyond
        let (w, h) = (128u32, 64u32);
        let base: Vec<f32> = (0..w * h).map(|i| { let (x, y) = (i % w, i / w); if x < 60 + (y * 7 % 11) { 0.1 / 60.0 } else { 0.0 } }).collect();
        let pyr = Pyramid::from_base(w, h, base, vp, 0.1);
        let seen = vec![true; n];
        let lv = ListView { planes: pl, flags: HIZ, pad: 0.0 };
        let lists: [ListIn; LISTS] = [
            ListIn { seen: &seen, range: 0..n, view: lv },
            ListIn { seen: &seen, range: 0..0, view: lv },
            ListIn { seen: &seen, range: 0..0, view: lv },
            ListIn { seen: &seen, range: 0..0, view: lv },
            ListIn { seen: &seen, range: 0..0, view: lv },
        ];
        let (args, vis, _, _) = run(&device, &queue, &lists, &clusters, &main, &ents, &cl, Some(&pyr));
        let (gpu, cpu, _) = compare(&lists, &clusters, &models, &all, &main, &pyr, &args, &vis);
        // what the frustum alone keeps, to see that the wall hid a good share
        let sky = Pyramid::from_base(1, 1, vec![0.0], vp, 0.1);
        let (_, frustum, _) = compare(&lists, &clusters, &models, &all, &main, &sky, &args, &vis);
        let d = differ(&gpu, &cpu);
        eprintln!("gpu hi-z: {} kept of {} in the frustum, CPU {}, {d} differ", gpu.len(), frustum.len(), cpu.len());
        assert!(cpu.len() * 10 < frustum.len() * 9, "the wall hid little: {} of {}", cpu.len(), frustum.len());
        assert!(d * 500 <= cpu.len(), "{d} of {} differ", cpu.len());
        // never culled by the GPU while the CPU twin keeps it (a hole)
        let holes = cpu.iter().filter(|x| gpu.binary_search(x).is_err()).count();
        assert!(holes * 1000 <= cpu.len(), "{holes} clusters culled on the GPU that the CPU keeps");
    }
}
