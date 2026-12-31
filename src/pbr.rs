//! Textured PBR materials (shaders/pbr.wgsl): base colour, normal, roughness/metal, occlusion and emissive
//! maps of glTF models and BeamNG vehicles drawn as textures, up to 8192 pixels across, instead of only being
//! sampled once per vertex.
//!
//! Loaders register materials and their textures here while they build a mesh (`material`, `texture`); the
//! mesh's vertices carry material `M_PBR` and the material's index (layer byte + LOD nibble, 12 bits).
//! Textures are loaded on the background "textures" thread (texcodec.rs has the formats, the encoder, the
//! disk cache and the plan): block-compressed where the GPU takes BC formats (DDS files as they are), their
//! levels of 256 px and below first, then larger levels a level at a time by the size on screen of the models
//! using them, within `texture_budget` (MB, compressed sizes). The renderer (`PbrGpu`) uploads what is ready
//! each frame. Until a texture is on the GPU the vertex colours, which loaders still bake, stand in for it, so
//! a model is never drawn blank: it sharpens as its levels stream in.
//!
//! On GPUs without texture binding arrays (`supported` false) everything is drawn from the vertex colours as
//! before.

use bytemuck::{Pod, Zeroable};
use crate::texcodec::{self, Chain, Fmt};
pub use crate::texcodec::Role;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Engine material id for textured PBR (entity.wgsl).
pub const M_PBR: u32 = 63;
pub const NO_TEX: u32 = u32::MAX;
/// Size of the texture binding array (pbr.wgsl) and most materials (12 bits in the vertex flags).
pub const MAX_TEXTURES: u32 = 1024;
pub const MAX_MATERIALS: usize = 4096;

/// Material flags (GpuMaterial::tex2[1]).
pub const F_BASE_FROM_VERTEX: u32 = 1; // the base colour is the vertex colour (painted car bodies)
pub const F_NORMAL_DX: u32 = 2; // normal map with green pointing down (DirectX, BeamNG)
pub const F_ROUGH_RED: u32 = 4; // the roughness map is one channel in red (BeamNG), not glTF's green
pub const F_BLEND: u32 = 8; // glTF alphaMode BLEND: see-through by its alpha, drawn in the glass pass (entity.wgsl fs_glass)

/// Shading models (GpuMaterial::tex2[3], lighting.wgsl Surface::shade): bits 0-3 the model, then layers on top.
/// The slots for roughness, occlusion, emission and metal hold the maps every generated skin shares (entity.wgsl
/// skin_close, through pbr_extra), not those.
pub const F_SKIN_MAPS: u32 = 16;
pub const SHADE_SKIN: u32 = 1;
pub const SHADE_HAIR: u32 = 2;
/// a generated person's eyeball: the iris behind its cornea (ext x: age 0..1)
pub const SHADE_EYE: u32 = 3;
pub const SHADE_COAT: u32 = 16;
pub const SHADE_SHEEN: u32 = 32;
/// The scattering lengths of skin (cm, red green blue: red goes furthest) and the strength.
pub const SKIN_SSS: [f32; 4] = [1.0, 0.37, 0.18, 1.0];
/// Hair: the primary and secondary highlights' shifts along the normal, their strength, the strand direction's
/// angle from the texture's v axis (radians; glTF anisotropy's direction is u: -pi/2).
pub const HAIR_SPEC: [f32; 4] = [-0.08, 0.12, 1.0, 0.0];

/// Light through thin skin against the sun, as lighting.wgsl `lit()` weighs it (before the sun's colour, the
/// albedo and the shadow): `ndl` the cosine to the sun, `gap` metres of matter the shadow map says lie towards the
/// sun, `curv` the surface's curvature (1/m), `mfp` the channel's scattering length (SKIN_SSS times a quarter) and
/// `strength` SKIN_SSS's w. Only faces turned away from the sun on thin, strongly curved parts (ears, nostrils,
/// fingers): a face towards the sun that lies in shadow is shaded by something else (the chin, a collar, hair a
/// few millimetres off the neck), and the gap is air. Kept in step with the shader by a test.
#[cfg_attr(not(test), allow(dead_code))]
pub fn skin_transmission(ndl: f32, gap: f32, curv: f32, mfp: f32, strength: f32) -> f32 {
    let ss = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    if ndl >= 0.3 || gap < 0.0 {
        return 0.0;
    }
    let through = (-(gap.max(0.005)) * 100.0 / mfp.max(0.01)).exp();
    // (entity.wgsl caps the screen-space curvature at 35/m)
    let k = (-ndl * 2.0).clamp(0.0, 1.0) * strength * ss(24.0, 40.0, curv.min(35.0));
    through * k
}

/// One material as the shader reads it (pbr.wgsl PbrMat).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct GpuMaterial {
    /// base colour factor (linear rgb, alpha)
    pub base: [f32; 4],
    /// emissive factor rgb, w alpha cut-off (0 = opaque)
    pub emissive: [f32; 4],
    /// metallic, roughness, normal scale, occlusion strength
    pub pbr: [f32; 4],
    /// textures: base colour, normal, roughness (and metal, glTF), occlusion
    pub tex: [u32; 4],
    /// emissive texture, flags, metal texture (BeamNG), shading model (SHADE_*)
    pub tex2: [u32; 4],
    /// the shading model's parameters: skin SKIN_SSS, hair HAIR_SPEC
    pub ext: [f32; 4],
    /// clear coat amount, clear coat roughness, sheen roughness, 0
    pub layer: [f32; 4],
    /// sheen colour (linear rgb), 0
    pub sheen: [f32; 4],
}

impl Default for GpuMaterial {
    fn default() -> Self {
        GpuMaterial { base: [1.0; 4], emissive: [0.0; 4], pbr: [0.0, 1.0, 1.0, 1.0], tex: [NO_TEX; 4], tex2: [NO_TEX, 0, NO_TEX, 0], ext: [0.0; 4], layer: [0.0; 4], sheen: [0.0; 4] }
    }
}

impl GpuMaterial {
    pub fn has_textures(&self) -> bool {
        self.tex.iter().chain([self.tex2[0], self.tex2[2]].iter()).any(|t| *t != NO_TEX)
    }
}

/// Where a texture's bytes come from.
#[derive(Clone)]
pub enum Source {
    /// a file's bytes (PNG, JPG, DDS...); the name helps tell DDS
    Encoded { bytes: Arc<Vec<u8>>, name: String },
    /// decoded pixels, RGBA8
    Rgba { w: u32, h: u32, px: Arc<Vec<u8>> },
    /// made on the loader's thread from what the program carries (Character Studio's shared pictures, by name)
    Made { key: Arc<Vec<u8>>, make: fn(&str) -> Option<image::RgbaImage> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// waiting for its first (small) levels
    Loading,
    /// its smallest levels are on the GPU or on their way; larger ones stream in
    Resident,
    Failed,
}

/// Where the levels of a texture's chain are kept between uploads, so larger levels can be fetched again
/// after they were dropped for the budget.
#[derive(Clone)]
enum Store {
    /// in memory (the disk cache is off)
    Mem(Arc<Vec<Vec<u8>>>),
    /// in the disk cache (texcodec::cache_write)
    File { path: Arc<std::path::PathBuf>, offsets: Arc<texcodec::Offsets> },
    /// slices of a DDS file's own bytes (its BC data goes up as it is)
    Dds { bytes: Arc<Vec<u8>>, ranges: Arc<Vec<std::ops::Range<usize>>> },
}

impl Store {
    fn read(&self, l: u32) -> Option<Vec<u8>> {
        match self {
            Store::Mem(v) => v.get(l as usize).cloned(),
            Store::File { path, offsets } => texcodec::cache_read(path, *offsets.get(l as usize)?),
            Store::Dds { bytes, ranges } => bytes.get(ranges.get(l as usize)?.clone()).map(|s| s.to_vec()),
        }
    }
}

struct TexEntry {
    source: Source,
    role: Role,
    state: State,
    /// the whole mip chain it has (known once its first levels are loaded)
    chain: Option<Chain>,
    /// where its levels are (None while the larger levels are still being encoded)
    store: Option<Store>,
    /// the first level on the GPU (or handed to the renderer)
    top: Option<u32>,
    /// a fetch or an upload of it is on its way: nothing else is planned for it meanwhile
    inflight: bool,
    /// its largest size on screen lately (pixels) and when that was (seconds since start)
    want: f32,
    seen: f64,
    seen_round: u64,
    /// The file changed on disk: read it again when the model asks for it next.
    outdated: bool,
    /// load generation: a reload (texture_size or compression changed) makes older results stale
    generation: u32,
    registered: f64,
}

impl TexEntry {
    /// Load it again, whatever it has now.
    fn reload(&mut self, id: u32, max: u32, bc: bool) {
        self.generation += 1;
        self.state = State::Loading;
        // (the renderer keeps drawing the old texture until the new one's first levels replace it)
        self.top = None;
        self.chain = None;
        self.store = None;
        self.inflight = false;
        push(Job::Load { id, generation: self.generation, source: self.source.clone(), role: self.role, max, bc });
    }
}

/// Levels of a texture for the renderer: `data` holds levels `top..top + data.len()` of `chain`; the levels
/// after those are copied from the texture already on the GPU. No data at all drops the levels above `top`.
pub struct Upload {
    pub id: u32,
    pub chain: Chain,
    pub top: u32,
    pub data: Vec<Vec<u8>>,
}

impl Upload {
    fn bytes(&self) -> u64 {
        self.data.iter().map(|d| d.len() as u64).sum()
    }
}

/// What the loader thread does, most urgent first: a new texture's smallest levels, larger levels of one
/// already loaded, the full encode of a new texture.
enum Job {
    Load { id: u32, generation: u32, source: Source, role: Role, max: u32, bc: bool },
    Fetch { id: u32, generation: u32, store: Store, chain: Chain, from: u32, to: u32 },
    Encode { id: u32, generation: u32, source: Source, role: Role, max: u32, bc: bool, key: u64, chain: Chain },
}

#[derive(Default)]
struct Jobs {
    loads: VecDeque<Job>,
    fetches: VecDeque<Job>,
    encodes: VecDeque<Job>,
}

struct Queue {
    jobs: Mutex<Jobs>,
    cv: Condvar,
}

static QUEUE: OnceLock<Queue> = OnceLock::new();

fn queue() -> &'static Queue {
    QUEUE.get_or_init(|| {
        std::thread::Builder::new().name("textures".into()).spawn(|| {
            crate::robust::step_back();
            worker()
        }).ok();
        Queue { jobs: Mutex::new(Jobs::default()), cv: Condvar::new() }
    })
}

fn push(job: Job) {
    let q = queue();
    {
        let mut j = q.jobs.lock().unwrap_or_else(|e| e.into_inner());
        match job {
            Job::Load { .. } => j.loads.push_back(job),
            Job::Fetch { .. } => j.fetches.push_back(job),
            Job::Encode { .. } => j.encodes.push_back(job),
        }
    }
    q.cv.notify_one();
}

/// How the textures stream (`get_state` render.texture_stream).
#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct StreamStats {
    /// textures are block-compressed (the GPU has BC formats and `texture_compression` is on)
    pub compression: bool,
    /// small levels first, larger ones by priority (`texture_streaming`)
    pub streaming: bool,
    /// MB on the GPU, and what the same levels would take as RGBA8
    pub mb: f64,
    pub mb_uncompressed: f64,
    /// textures on the GPU by format
    pub formats: BTreeMap<String, u32>,
    /// textures at the largest size the plan allows them
    pub at_target: usize,
    /// textures whose larger levels are still to come or being encoded
    pub streaming_in: usize,
    pub encoding: usize,
    /// first levels read from the disk cache, DDS files uploaded as they are, textures encoded (and the
    /// seconds the encoder took in all)
    pub cache_hits: u32,
    pub dds_direct: u32,
    pub encoded: u32,
    pub encode_seconds: f64,
    /// seconds from the first texture's registration until the first texture, then every texture, had its
    /// first levels handed to the GPU; and until the last level so far went up
    pub first_textured_s: Option<f64>,
    pub all_textured_s: Option<f64>,
    pub last_upload_s: Option<f64>,
    /// the same, on the loader's side (with no frames drawn, as in a headless engine, nothing is handed over
    /// until a screenshot): first levels of the first and of every texture ready, and every full chain ready
    pub first_ready_s: Option<f64>,
    pub all_ready_s: Option<f64>,
    pub full_ready_s: Option<f64>,
}

pub struct Lib {
    mats: Vec<GpuMaterial>,
    mat_keys: HashMap<String, u32>,
    /// the place of each material by its bytes: files with the same material share one
    mat_same: HashMap<Vec<u8>, u32>,
    /// how many keys name each material, and those that none names any more, longest first: a place is only given to
    /// another material once the table is full
    mat_refs: Vec<u32>,
    mat_idle: VecDeque<u32>,
    /// the table, or the texture array, was found full (said once)
    full: [bool; 2],
    texs: Vec<TexEntry>,
    tex_keys: HashMap<(String, Role), u32>,
    uploads: VecDeque<Upload>,
    /// bumped when a material is added
    pub mat_version: u64,
    max_size: u32,
    budget: u64,
    compress: bool,
    streaming: bool,
    round: u64,
    start: std::time::Instant,
    first_reg: Option<f64>,
    stats: StreamStats,
}

static LIB: OnceLock<Mutex<Lib>> = OnceLock::new();
static SUPPORTED: AtomicBool = AtomicBool::new(false);
static BC: AtomicBool = AtomicBool::new(false);

pub fn lib() -> std::sync::MutexGuard<'static, Lib> {
    LIB.get_or_init(|| Mutex::new(Lib::new())).lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the GPU draws textured materials (set by the renderer at start-up). Loaders skip registering
/// textures where it does not.
pub fn supported() -> bool {
    SUPPORTED.load(Ordering::Relaxed)
}

pub fn set_supported(on: bool) {
    SUPPORTED.store(on, Ordering::Relaxed);
}

/// Whether the GPU takes BC (block-compressed) textures (set by the renderer at start-up).
pub fn bc_supported() -> bool {
    BC.load(Ordering::Relaxed)
}

pub fn set_bc(on: bool) {
    BC.store(on, Ordering::Relaxed);
}

/// The features texture arrays need, and BC compression where the adapter has it.
pub fn device_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    let want = wgpu::Features::TEXTURE_BINDING_ARRAY | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    if adapter.features().contains(want) && adapter.limits().max_binding_array_elements_per_shader_stage >= MAX_TEXTURES && std::env::var("AUTBOT_PBR").map_or(true, |v| v != "0" && v != "off") {
        want | (adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC)
    } else {
        wgpu::Features::empty()
    }
}

pub fn raise_limits(limits: &mut wgpu::Limits, al: &wgpu::Limits) {
    limits.max_binding_array_elements_per_shader_stage = al.max_binding_array_elements_per_shader_stage.max(MAX_TEXTURES).min(al.max_binding_array_elements_per_shader_stage);
    limits.max_texture_dimension_2d = limits.max_texture_dimension_2d.max(al.max_texture_dimension_2d.min(16384));
}

/// A whole module's source with the binding array extension enabled when it holds the textured material code.
pub fn with_enable(full: String) -> String {
    if full.contains("pbr_tex: binding_array") { format!("enable wgpu_binding_array;\n{full}") } else { full }
}

/// A module's source with the textured material code in place of the stub (entity.wgsl).
pub fn pbr_source(full: &str) -> String {
    let (Some(a), Some(b)) = (full.find("// PBR_STUB_BEGIN"), full.find("// PBR_STUB_END")) else { return full.to_string() };
    format!("{}{}{}", &full[..a], include_str!("../shaders/pbr.wgsl"), &full[b..])
}

/// Seconds a texture counts as seen after its model was last on screen.
const SEEN_FOR: f64 = 3.0;
/// Fetches of larger levels on their way at once.
const MAX_FETCHES: usize = 4;

impl Lib {
    fn new() -> Lib {
        Lib {
            mats: vec![],
            mat_keys: HashMap::new(),
            mat_same: HashMap::new(),
            mat_refs: vec![],
            mat_idle: VecDeque::new(),
            full: [false; 2],
            texs: vec![],
            tex_keys: HashMap::new(),
            uploads: VecDeque::new(),
            mat_version: 0,
            max_size: 4096,
            budget: 2048 << 20,
            compress: true,
            streaming: true,
            round: 0,
            start: std::time::Instant::now(),
            first_reg: None,
            stats: StreamStats::default(),
        }
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn bc(&self) -> bool {
        self.compress && bc_supported()
    }

    /// Register a material (deduplicated by `key` and by what it is); its index for the vertex flags, or None when the table is
    /// full or the GPU cannot draw textures.
    pub fn material(&mut self, key: &str, m: GpuMaterial) -> Option<u32> {
        // (a see-through material is registered without textures too: the glass pass needs to know it; so is one
        // with a shading model of its own, skin, hair, a clear coat or a sheen)
        if !supported() || !m.has_textures() && m.tex2[1] & F_BLEND == 0 && m.tex2[3] == 0 {
            return None;
        }
        if let Some(&i) = self.mat_keys.get(key) {
            if self.mats[i as usize] == m {
                return Some(i);
            }
        }
        let bytes = bytemuck::bytes_of(&m).to_vec();
        let i = if let Some(&i) = self.mat_same.get(&bytes) {
            i
        } else if self.mats.len() < MAX_MATERIALS {
            self.mats.push(m);
            self.mat_refs.push(0);
            self.mats.len() as u32 - 1
        } else if let Some(i) = self.idle_material() {
            self.mat_same.remove(bytemuck::bytes_of(&self.mats[i as usize]));
            self.mats[i as usize] = m;
            i
        } else {
            if !std::mem::replace(&mut self.full[0], true) {
                log::warn!("textures: all {MAX_MATERIALS} materials are in use; '{key}' and others are drawn from their vertex colours");
            }
            return None;
        };
        self.mat_same.insert(bytes, i);
        self.mat_refs[i as usize] += 1;
        self.mat_keys.insert(key.to_string(), i);
        self.mat_version += 1;
        Some(i)
    }

    /// The material that has been without a user for longest.
    fn idle_material(&mut self) -> Option<u32> {
        while let Some(i) = self.mat_idle.pop_front() {
            // (one that was taken up again meanwhile is not idle)
            if self.mat_refs[i as usize] == 0 {
                return Some(i);
            }
        }
        None
    }

    /// The materials of a mesh that was copied out of a model and outlives it stay for good.
    pub fn keep(&mut self, vertices: &[crate::treegen::Vertex]) {
        let named: std::collections::HashSet<u32> = vertices.iter().filter(|v| v.flags & 255 == M_PBR).map(|v| ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8)).collect();
        for i in named {
            if let Some(n) = self.mat_refs.get_mut(i as usize) {
                *n += 1;
            }
        }
    }

    /// The meshes of a model file are gone (`Engine::drop_model`): its materials are free for others, unless another
    /// file has the same ones. They stay as they are until the table is full.
    pub fn release(&mut self, file: &str) {
        let prefix = format!("{file}#material");
        let (refs, idle) = (&mut self.mat_refs, &mut self.mat_idle);
        self.mat_keys.retain(|key, i| {
            let gone = key.starts_with(&prefix);
            if gone {
                refs[*i as usize] -= 1;
                if refs[*i as usize] == 0 {
                    idle.retain(|k| k != i);
                    idle.push_back(*i);
                }
            }
            !gone
        });
    }

    /// Register a texture (deduplicated by `key` and role) and start loading it; its slot, or NO_TEX when the
    /// array is full or textures are not supported.
    pub fn texture(&mut self, key: &str, role: Role, source: impl FnOnce() -> Option<Source>) -> u32 {
        if !supported() {
            return NO_TEX;
        }
        if let Some(&i) = self.tex_keys.get(&(key.to_string(), role)) {
            if self.texs[i as usize].outdated
                && let Some(source) = source()
            {
                let bc = self.bc();
                let t = &mut self.texs[i as usize];
                (t.source, t.outdated) = (source, false);
                t.reload(i, self.max_size, bc);
            }
            return i;
        }
        if self.texs.len() as u32 >= MAX_TEXTURES {
            if !std::mem::replace(&mut self.full[1], true) {
                log::warn!("textures: all {MAX_TEXTURES} places are taken; '{key}' and others are drawn from their vertex colours");
            }
            return NO_TEX;
        }
        let Some(source) = source() else { return NO_TEX };
        let id = self.texs.len() as u32;
        let now = self.now();
        if self.first_reg.is_none() || self.texs.iter().all(|t| t.top.is_some() || t.state == State::Failed) && self.uploads.is_empty() {
            // a new batch (a model loading): the times count from here
            self.first_reg = Some(now);
            self.stats.first_textured_s = None;
            self.stats.all_textured_s = None;
            self.stats.first_ready_s = None;
            self.stats.all_ready_s = None;
            self.stats.full_ready_s = None;
        }
        self.texs.push(TexEntry { source: source.clone(), role, state: State::Loading, chain: None, store: None, top: None, inflight: false, want: 0.0, seen: f64::NEG_INFINITY, seen_round: 0, generation: 0, outdated: false, registered: now });
        self.tex_keys.insert((key.to_string(), role), id);
        push(Job::Load { id, generation: 0, source, role, max: self.max_size, bc: self.bc() });
        id
    }

    /// Settings: largest texture side, the memory budget (MB), block compression and mip streaming. A new size
    /// or compression reloads every texture.
    pub fn configure(&mut self, max_size: u32, budget_mb: u32, compress: bool, streaming: bool) {
        let max_size = max_size.clamp(256, 8192).next_power_of_two().min(8192);
        self.budget = (budget_mb.max(64) as u64) << 20;
        self.streaming = streaming;
        if max_size != self.max_size || compress != self.compress {
            self.max_size = max_size;
            self.compress = compress;
            self.uploads.clear();
            let bc = self.bc();
            for id in 0..self.texs.len() {
                self.texs[id].reload(id as u32, max_size, bc);
            }
        }
    }

    /// A model file or one of its textures changed: its textures are read again when it is loaded next.
    pub fn outdate(&mut self, file: &str) {
        let prefix = format!("{file}#");
        for ((key, _), id) in &self.tex_keys {
            if key.starts_with(&prefix) {
                self.texs[*id as usize].outdated = true;
            }
        }
    }

    pub fn materials(&self) -> &[GpuMaterial] {
        &self.mats
    }

    /// The renderer's note of what is on screen: (material, its model's size on screen in pixels).
    pub fn note_views(&mut self, seen: &[(u32, f32)]) {
        let now = self.now();
        self.round += 1;
        for &(mi, px) in seen {
            let Some(m) = self.mats.get(mi as usize) else { continue };
            for t in [m.tex[0], m.tex[1], m.tex[2], m.tex[3], m.tex2[0], m.tex2[2]] {
                if let Some(e) = self.texs.get_mut(t as usize) {
                    if e.seen_round != self.round {
                        e.seen_round = self.round;
                        e.want = 0.0;
                    }
                    e.want = e.want.max(px);
                    e.seen = now;
                }
            }
        }
    }

    /// Once a frame: plan each texture's level within the budget, ask the loader for larger levels where
    /// there is room, and drop the top levels of textures that must make room.
    pub fn stream(&mut self) {
        let now = self.now();
        let idx: Vec<usize> = (0..self.texs.len()).filter(|&i| self.texs[i].chain.is_some() && self.texs[i].top.is_some()).collect();
        if idx.is_empty() {
            return;
        }
        let plans: Vec<texcodec::PlanTex> = idx
            .iter()
            .map(|&i| {
                let t = &self.texs[i];
                let c = t.chain.unwrap();
                let cap = c.top_for(self.max_size);
                let seen = now - t.seen < SEEN_FOR && t.want > 0.0;
                // the texture's texels per screen pixel are unknown: twice the model's size is a fair guess
                let need = if !self.streaming { cap } else if seen { c.top_at_least(t.want * 2.0, cap) } else { c.tail() };
                texcodec::PlanTex { chain: c, cap, need, priority: if seen { t.want } else { 0.0 } }
            })
            .collect();
        let targets = texcodec::plan_targets(&plans, self.budget);
        let mut fetching = self.texs.iter().filter(|t| t.inflight).count();
        let mut order: Vec<usize> = (0..idx.len()).collect();
        order.sort_by(|&a, &b| plans[b].priority.total_cmp(&plans[a].priority).then(a.cmp(&b)));
        for k in order {
            let i = idx[k];
            let target = targets[k];
            let t = &mut self.texs[i];
            let (c, top) = (t.chain.unwrap(), t.top.unwrap());
            if t.inflight || target == top {
                continue;
            }
            if target > top {
                // over the budget: drop the levels above the target (the renderer keeps the rest)
                t.inflight = true;
                self.uploads.push_back(Upload { id: i as u32, chain: c, top: target, data: vec![] });
            } else if let Some(store) = t.store.clone() {
                if fetching >= MAX_FETCHES {
                    continue;
                }
                // a level at a time (the largest comes last), or all at once without streaming
                let from = if self.streaming { c.up(top, target).unwrap_or(target) } else { target };
                t.inflight = true;
                fetching += 1;
                push(Job::Fetch { id: i as u32, generation: t.generation, store, chain: c, from, to: top });
            }
        }
    }

    /// Levels ready for the GPU, up to `max_bytes` of data (at least one upload).
    pub fn take_uploads(&mut self, max_bytes: u64) -> Vec<Upload> {
        let mut out = vec![];
        let mut sum = 0u64;
        let now = self.now();
        while let Some(u) = self.uploads.front() {
            let b = u.bytes();
            if !out.is_empty() && sum + b > max_bytes {
                break;
            }
            sum += b;
            let u = self.uploads.pop_front().unwrap();
            if let Some(t) = self.texs.get_mut(u.id as usize) {
                t.top = Some(u.top);
                t.inflight = false;
            }
            if b > 0 {
                let since = now - self.first_reg.unwrap_or(0.0);
                self.stats.first_textured_s.get_or_insert(since);
                self.stats.last_upload_s = Some(since);
            }
            out.push(u);
        }
        if !out.is_empty() && self.stats.all_textured_s.is_none() && self.texs.iter().all(|t| t.top.is_some() || t.state == State::Failed) {
            self.stats.all_textured_s = Some(now - self.first_reg.unwrap_or(0.0));
        }
        out
    }

    /// Textures registered, textures on the GPU, bytes they take and the largest side on the GPU.
    pub fn report(&self) -> (usize, usize, u64, u32) {
        let mut resident = 0;
        let mut used = 0;
        let mut largest = 0;
        for t in &self.texs {
            if let (Some(c), Some(top)) = (t.chain, t.top) {
                resident += 1;
                used += c.bytes_from(top);
                largest = largest.max(c.dim(top).0.max(c.dim(top).1));
            }
        }
        (self.texs.len(), resident, used, largest)
    }

    pub fn stream_stats(&self) -> StreamStats {
        let mut s = self.stats.clone();
        s.compression = self.bc();
        s.streaming = self.streaming;
        let (mut b, mut raw) = (0u64, 0u64);
        for t in &self.texs {
            if let (Some(c), Some(top)) = (t.chain, t.top) {
                b += c.bytes_from(top);
                raw += c.rgba_bytes_from(top);
                *s.formats.entry(format!("{:?}", c.fmt).to_lowercase()).or_default() += 1;
                if top == c.top_for(self.max_size) {
                    s.at_target += 1;
                } else {
                    s.streaming_in += 1;
                }
            }
            if t.state == State::Resident && t.store.is_none() {
                s.encoding += 1;
            }
        }
        s.mb = b as f64 / (1 << 20) as f64;
        s.mb_uncompressed = raw as f64 / (1 << 20) as f64;
        s
    }

    fn current(&self, id: u32, generation: u32) -> bool {
        self.texs.get(id as usize).is_some_and(|t| t.generation == generation)
    }

    fn finish_load(&mut self, id: u32, generation: u32, out: Option<Loaded>) {
        if !self.current(id, generation) {
            return; // reloaded meanwhile
        }
        let Some(out) = out else {
            self.texs[id as usize].state = State::Failed;
            return;
        };
        match out.how {
            How::Cache => self.stats.cache_hits += 1,
            How::Dds => self.stats.dds_direct += 1,
            How::Encoded => {}
        }
        let t = &mut self.texs[id as usize];
        t.state = State::Resident;
        t.chain = Some(out.chain);
        t.store = out.store;
        t.inflight = true;
        let (role, source) = (t.role, t.source.clone());
        let since = self.now() - self.first_reg.unwrap_or(0.0);
        self.stats.first_ready_s.get_or_insert(since);
        if self.texs.iter().all(|t| t.chain.is_some() || t.state == State::Failed) {
            self.stats.all_ready_s = Some(since);
        }
        if self.texs.iter().all(|t| t.store.is_some() || t.state == State::Failed) {
            self.stats.full_ready_s = Some(since);
        }
        self.uploads.push_back(Upload { id, chain: out.chain, top: out.top, data: out.data });
        if let Some(key) = out.encode {
            push(Job::Encode { id, generation, source, role, max: self.max_size, bc: out.chain.fmt.compressed(), key, chain: out.chain });
        }
    }

    fn finish_encode(&mut self, id: u32, generation: u32, store: Option<Store>, secs: f64) {
        self.stats.encoded += 1;
        self.stats.encode_seconds += secs;
        if self.current(id, generation) {
            let t = &mut self.texs[id as usize];
            match store {
                Some(s) => t.store = Some(s),
                None => t.state = State::Failed,
            }
            if self.texs.iter().all(|t| t.store.is_some() || t.state == State::Failed) {
                self.stats.full_ready_s = Some(self.now() - self.first_reg.unwrap_or(0.0));
            }
        }
    }

    fn finish_fetch(&mut self, id: u32, generation: u32, chain: Chain, from: u32, data: Option<Vec<Vec<u8>>>) {
        if !self.current(id, generation) {
            return;
        }
        match data {
            Some(data) => self.uploads.push_back(Upload { id, chain, top: from, data }),
            None => {
                // the cache file went away: load it again from the source
                let t = &mut self.texs[id as usize];
                t.inflight = false;
                t.store = None;
                t.state = State::Loading;
                t.top = None;
                t.generation += 1;
                push(Job::Load { id, generation: t.generation, source: t.source.clone(), role: t.role, max: self.max_size, bc: self.bc() });
            }
        }
    }
}

enum How {
    Cache,
    Dds,
    Encoded,
}

/// A texture's first levels, from the loader.
struct Loaded {
    chain: Chain,
    store: Option<Store>,
    top: u32,
    data: Vec<Vec<u8>>,
    /// the larger levels still have to be encoded (the cache key)
    encode: Option<u64>,
    how: How,
}

fn worker() {
    let q = queue();
    loop {
        let job = {
            let mut j = q.jobs.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(x) = j.loads.pop_front().or_else(|| j.fetches.pop_front()).or_else(|| j.encodes.pop_front()) {
                    break x;
                }
                j = q.cv.wait(j).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Load { id, generation, source, role, max, bc } => {
                // (a decoder that panics must not end the only thread that loads textures)
                let out = crate::robust::guard("a texture decoder", || load(&source, role, max, bc)).unwrap_or(None);
                lib().finish_load(id, generation, out);
            }
            Job::Fetch { id, generation, store, chain, from, to } => {
                let data: Option<Vec<Vec<u8>>> = (from..to).map(|l| store.read(l).filter(|d| d.len() as u64 == chain.level_bytes(l))).collect();
                lib().finish_fetch(id, generation, chain, from, data);
            }
            Job::Encode { id, generation, source, role, max, bc, key, chain } => {
                let t = std::time::Instant::now();
                let store = encode_all(&source, role, max, bc, key, chain);
                lib().finish_encode(id, generation, store, t.elapsed().as_secs_f64());
            }
        }
    }
}

fn source_bytes(source: &Source) -> (&[u8], u64) {
    match source {
        Source::Encoded { bytes, .. } => (bytes, 0),
        Source::Rgba { w, h, px } => (px, (*w as u64) << 32 | *h as u64),
        Source::Made { key, .. } => (key, 1),
    }
}

fn is_dds(bytes: &[u8], name: &str) -> bool {
    name.to_lowercase().ends_with(".dds") || bytes.starts_with(b"DDS ")
}

/// A DDS file whose BC data the GPU can take as it is: its chain from the first level no wider than `max`,
/// and where each level is in the file.
fn dds_chain(bytes: &[u8], role: Role, max: u32) -> Option<(Chain, Vec<std::ops::Range<usize>>)> {
    let dds = image_dds::ddsfile::Dds::read(std::io::Cursor::new(bytes)).ok()?;
    let surf = image_dds::Surface::from_dds(&dds).ok()?;
    let fmt = Fmt::from_dds(surf.image_format)?;
    if !texcodec::dds_direct(fmt, role) || surf.layers != 1 || surf.depth != 1 {
        return None;
    }
    let mut m = 0;
    while m + 1 < surf.mipmaps && (surf.width >> m).max(surf.height >> m) > max {
        m += 1;
    }
    let chain = Chain { fmt, srgb: role.srgb(), w: (surf.width >> m).max(1), h: (surf.height >> m).max(1), levels: surf.mipmaps - m };
    // the GPU needs whole blocks, and a chain down to a block or less (else the decoded path makes one)
    let (lw, lh) = chain.dim(chain.levels - 1);
    if !chain.valid_top(0) || lw.max(lh) > 4 {
        return None;
    }
    // the data follows the header: each level's place in the file
    let head = bytes.len().checked_sub(dds.data.len())?;
    let base = dds.data.as_ptr() as usize;
    let mut ranges = vec![];
    for l in 0..chain.levels {
        let s = surf.get(0, 0, m + l)?;
        if s.len() as u64 != chain.level_bytes(l) {
            return None;
        }
        let at = head + (s.as_ptr() as usize - base);
        if bytes.get(at..at + s.len())? != s {
            return None;
        }
        ranges.push(at..at + s.len());
    }
    Some((chain, ranges))
}

/// Decode a source to RGBA8 at no more than `max` across; for block compression, sides that are not whole
/// blocks become powers of two.
fn decoded(source: &Source, max: u32, bc: bool) -> Option<image::RgbaImage> {
    let img = match source {
        Source::Encoded { bytes, name } => decode(bytes, name, max),
        Source::Rgba { w, h, px } => image::RgbaImage::from_raw(*w, *h, px.as_ref().clone()),
        Source::Made { key, make } => make(std::str::from_utf8(key).ok()?.split('\0').next()?),
    }?;
    let img = fit(img, max);
    if bc && (img.width() % 4 != 0 || img.height() % 4 != 0) {
        let p2 = |x: u32| {
            let up = x.next_power_of_two();
            (if up - x <= x - up / 2 { up } else { up / 2 }).clamp(4, max)
        };
        let (w, h) = (p2(img.width()), p2(img.height()));
        return Some(image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle));
    }
    Some(img)
}

fn has_alpha(img: &image::RgbaImage) -> bool {
    img.as_raw().chunks_exact(4).any(|p| p[3] < 255)
}

/// Encode RGBA8 mip levels into the chain's format.
fn encode_levels(chain: &Chain, mips: Vec<Vec<u8>>, from: u32, alpha: bool) -> Vec<Vec<u8>> {
    let threads = texcodec::encoder_threads();
    mips.into_iter()
        .enumerate()
        .map(|(i, px)| {
            let (w, h) = chain.dim(from + i as u32);
            texcodec::encode_level(chain.fmt, &px, w, h, alpha, threads)
        })
        .collect()
}

/// A new texture's first levels: from the DDS file as they are, from the disk cache, or decoded and
/// encoded from a small copy (the larger levels are then encoded by an `Encode` job).
fn load(source: &Source, role: Role, max: u32, bc: bool) -> Option<Loaded> {
    let (bytes, extra) = source_bytes(source);
    if bc
        && let Source::Encoded { bytes, name } = source
        && is_dds(bytes, name)
        && let Some((chain, ranges)) = dds_chain(bytes, role, max)
    {
        let store = Store::Dds { bytes: bytes.clone(), ranges: Arc::new(ranges) };
        let top = chain.tail();
        let data = (top..chain.levels).map(|l| store.read(l)).collect::<Option<Vec<_>>>()?;
        return Some(Loaded { chain, store: Some(store), top, data, encode: None, how: How::Dds });
    }
    let key = texcodec::cache_key(bytes, role, max, bc) ^ extra.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    if let Some(dir) = texcodec::cache_dir() {
        let path = texcodec::cache_path(&dir, key);
        if let Some((chain, offsets)) = texcodec::cache_header(&path)
            && chain.fmt.compressed() == bc
            && chain.srgb == role.srgb()
        {
            let store = Store::File { path: Arc::new(path), offsets: Arc::new(offsets) };
            let top = chain.tail();
            if let Some(data) = (top..chain.levels).map(|l| store.read(l)).collect::<Option<Vec<_>>>() {
                return Some(Loaded { chain, store: Some(store), top, data, encode: None, how: How::Cache });
            }
        }
    }
    let img = decoded(source, max, bc)?;
    let alpha = matches!(role, Role::Color | Role::Data) && has_alpha(&img);
    let (w, h) = (img.width(), img.height());
    let chain = Chain { fmt: texcodec::choose_format(role, bc, w, h, alpha), srgb: role.srgb(), w, h, levels: texcodec::full_levels(w, h) };
    let top = chain.tail();
    if top == 0 {
        // small: the whole chain now
        let levels = encode_levels(&chain, mip_chain(img, role.srgb()), 0, alpha);
        let store = keep(&chain, key, levels.clone());
        return Some(Loaded { chain, store: Some(store), top: 0, data: levels, encode: None, how: How::Encoded });
    }
    let (tw, th) = chain.dim(top);
    let small = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
    drop(img);
    let data = encode_levels(&chain, mip_chain(small, role.srgb()), top, alpha);
    Some(Loaded { chain, store: None, top, data, encode: Some(key), how: How::Encoded })
}

/// The whole chain encoded (the `Encode` job), kept in the cache or in memory.
fn encode_all(source: &Source, role: Role, max: u32, bc: bool, key: u64, chain: Chain) -> Option<Store> {
    let img = decoded(source, max, bc)?;
    if (img.width(), img.height()) != (chain.w, chain.h) {
        return None;
    }
    let alpha = matches!(role, Role::Color | Role::Data) && has_alpha(&img);
    let levels = encode_levels(&chain, mip_chain(img, role.srgb()), 0, alpha);
    Some(keep(&chain, key, levels))
}

/// Cache size kept on disk (MB; `AUTBOT_TEXTURE_CACHE_MB`).
fn cache_limit() -> u64 {
    std::env::var("AUTBOT_TEXTURE_CACHE_MB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(8192) << 20
}

fn keep(chain: &Chain, key: u64, levels: Vec<Vec<u8>>) -> Store {
    if let Some(dir) = texcodec::cache_dir() {
        let path = texcodec::cache_path(&dir, key);
        match texcodec::cache_write(&path, chain, &levels) {
            Ok(offsets) => {
                texcodec::cache_prune(&dir, cache_limit());
                return Store::File { path: Arc::new(path), offsets: Arc::new(offsets) };
            }
            Err(e) => log::warn!("texture cache: cannot write {}: {e}", path.display()),
        }
    }
    Store::Mem(Arc::new(levels))
}

/// Decode a PNG, JPG, DDS (any BC format; the first mip level no wider than `max`) or other image.
pub fn decode(bytes: &[u8], name: &str, max: u32) -> Option<image::RgbaImage> {
    if is_dds(bytes, name) {
        let dds = image_dds::ddsfile::Dds::read(std::io::Cursor::new(bytes)).ok()?;
        let (w, levels) = (dds.get_width().max(1), dds.get_num_mipmap_levels().max(1));
        let mut mip = 0;
        while mip + 1 < levels && (w >> mip) > max {
            mip += 1;
        }
        return image_dds::image_from_dds(&dds, mip).ok().or_else(|| image_dds::image_from_dds(&dds, 0).ok());
    }
    image::load_from_memory(bytes).ok().map(|i| i.to_rgba8())
}

/// At most `max` pixels on the longer side.
fn fit(img: image::RgbaImage, max: u32) -> image::RgbaImage {
    let m = img.width().max(img.height());
    if m <= max {
        return img;
    }
    let s = max as f64 / m as f64;
    image::imageops::resize(&img, ((img.width() as f64 * s).round() as u32).max(1), ((img.height() as f64 * s).round() as u32).max(1), image::imageops::FilterType::Triangle)
}

/// Every mip level down to 1x1, box-filtered (in linear light for colour textures).
pub fn mip_chain(img: image::RgbaImage, srgb: bool) -> Vec<Vec<u8>> {
    let lut: Vec<f32> = (0..256).map(|i| if srgb { crate::vehicle::materials::srgb_to_linear(i as f32 / 255.0) } else { i as f32 / 255.0 }).collect();
    // linear to 8-bit through a table (4096 steps) instead of a power per pixel
    let enc_lut: Vec<u8> = (0..4096)
        .map(|i| {
            let x = i as f32 / 4095.0;
            let v = if srgb { if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 } } else { x };
            (v * 255.0 + 0.5) as u8
        })
        .collect();
    let enc = |x: f32| -> u8 {
        if !srgb {
            return (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        enc_lut[(x.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]
    };
    let (mut w, mut h) = (img.width() as usize, img.height() as usize);
    let mut levels = vec![img.into_raw()];
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let src = levels.last().unwrap();
        let mut dst = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((x * 2).min(w - 1), (y * 2).min(h - 1));
                let (x1, y1) = ((x * 2 + 1).min(w - 1), (y * 2 + 1).min(h - 1));
                for c in 0..4 {
                    let at = |xx: usize, yy: usize| src[(yy * w + xx) * 4 + c];
                    let o = (y * nw + x) * 4 + c;
                    if c == 3 {
                        dst[o] = ((at(x0, y0) as u32 + at(x1, y0) as u32 + at(x0, y1) as u32 + at(x1, y1) as u32 + 2) / 4) as u8;
                    } else {
                        dst[o] = enc((lut[at(x0, y0) as usize] + lut[at(x1, y0) as usize] + lut[at(x0, y1) as usize] + lut[at(x1, y1) as usize]) * 0.25);
                    }
                }
            }
        }
        levels.push(dst);
        w = nw;
        h = nh;
    }
    levels
}

/// One texture on the GPU: the levels from `top` of its chain.
struct GpuTex {
    tex: wgpu::Texture,
    chain: Chain,
    top: u32,
}

/// The renderer's side: textures, material table and the bind group the entity pipelines read (group 3).
pub struct PbrGpu {
    pub bgl: wgpu::BindGroupLayout,
    pub bg: wgpu::BindGroup,
    mat_buf: wgpu::Buffer,
    resident_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    dummy: wgpu::TextureView,
    views: Vec<Option<wgpu::TextureView>>,
    texs: Vec<Option<GpuTex>>,
    mat_version: u64,
}

impl PbrGpu {
    pub fn new(device: &wgpu::Device) -> Self {
        let vis = wgpu::ShaderStages::FRAGMENT;
        let st = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pbr"),
            entries: &[
                st(0),
                st(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: vis,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: std::num::NonZeroU32::new(MAX_TEXTURES),
                },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: vis, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let mat_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("pbr materials"), size: (MAX_MATERIALS * std::mem::size_of::<GpuMaterial>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let resident_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("pbr resident"), size: MAX_TEXTURES as u64 * 4, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pbr"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("pbr dummy"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let views = vec![None; MAX_TEXTURES as usize];
        let bg = Self::make_bg(device, &bgl, &mat_buf, &resident_buf, &sampler, &dummy, &views);
        let texs = (0..MAX_TEXTURES).map(|_| None).collect();
        PbrGpu { bgl, bg, mat_buf, resident_buf, sampler, dummy, views, texs, mat_version: u64::MAX }
    }

    fn make_bg(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, mats: &wgpu::Buffer, res: &wgpu::Buffer, samp: &wgpu::Sampler, dummy: &wgpu::TextureView, views: &[Option<wgpu::TextureView>]) -> wgpu::BindGroup {
        let list: Vec<&wgpu::TextureView> = views.iter().map(|v| v.as_ref().unwrap_or(dummy)).collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: mats.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: res.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureViewArray(&list) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(samp) },
            ],
        })
    }

    /// Once a frame: new materials to the table, the streaming plan, and up to `max_bytes` of texture levels
    /// to the GPU. A texture that gains or loses levels is made again at its new size, the levels it keeps
    /// copied over on the GPU, and its view swapped in the bind group.
    pub fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, max_bytes: u64) {
        let (mats, ups) = {
            let mut l = lib();
            let mats = if l.mat_version != self.mat_version {
                self.mat_version = l.mat_version;
                Some(l.materials().to_vec())
            } else {
                None
            };
            l.stream();
            (mats, l.take_uploads(max_bytes))
        };
        if let Some(m) = mats
            && !m.is_empty()
        {
            queue.write_buffer(&self.mat_buf, 0, bytemuck::cast_slice(&m));
        }
        if ups.is_empty() {
            return;
        }
        let mut enc: Option<wgpu::CommandEncoder> = None;
        for u in ups {
            let id = u.id as usize;
            let c = u.chain;
            let fresh = u.top + u.data.len() as u32 >= c.levels;
            let old = self.texs.get_mut(id).and_then(|t| t.take()).filter(|o| o.chain == c);
            if !fresh && old.as_ref().is_none_or(|o| o.top > u.top + u.data.len() as u32) {
                log::warn!("textures: levels of texture {id} arrived without the ones below them");
                continue;
            }
            let (w, h) = c.dim(u.top);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pbr texture"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: c.levels - u.top,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: c.fmt.wgpu(c.srgb),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let b = c.fmt.block();
            for l in u.top..c.levels {
                let (pw, ph) = c.physical(l);
                let extent = wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 };
                let dst = wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: l - u.top, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All };
                if let Some(data) = u.data.get((l - u.top) as usize) {
                    queue.write_texture(dst, data, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pw / b * c.fmt.block_bytes()), rows_per_image: Some(ph / b) }, extent);
                } else if let Some(o) = &old {
                    let e = enc.get_or_insert_with(|| device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("pbr mips") }));
                    e.copy_texture_to_texture(wgpu::TexelCopyTextureInfo { texture: &o.tex, mip_level: l - o.top, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }, dst, extent);
                }
            }
            self.views[id] = Some(tex.create_view(&Default::default()));
            self.texs[id] = Some(GpuTex { tex, chain: c, top: u.top });
            queue.write_buffer(&self.resident_buf, u.id as u64 * 4, bytemuck::bytes_of(&1u32));
        }
        if let Some(e) = enc {
            queue.submit([e.finish()]);
        }
        self.bg = Self::make_bg(device, &self.bgl, &self.mat_buf, &self.resident_buf, &self.sampler, &self.dummy, &self.views);
    }
}

/// Material index (12 bits) into the vertex flags' layer byte and LOD nibble (treegen::Mesh::vert_ex).
pub fn split_index(i: u32) -> (u32, u32) {
    (i & 255, (i >> 8) & 15)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_go_down_to_one_pixel() {
        let img = image::RgbaImage::from_pixel(8, 2, image::Rgba([255, 0, 0, 255]));
        let m = mip_chain(img, true);
        assert_eq!(m.len(), 4); // 8x2, 4x1, 2x1, 1x1
        assert_eq!(m[3].len(), 4);
        assert_eq!(&m[3][..], &[255, 0, 0, 255]);
    }

    /// The entity shader with the textured material code in, with and without ray tracing.
    #[test]
    fn pbr_shader_validates() {
        use wgpu::naga;
        let ent = pbr_source(crate::renderer::ENTITY_WGSL);
        assert!(ent.contains("pbr_tex"), "stub not replaced");
        let base = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"), ent);
        for full in [with_enable(base.clone()), with_enable(crate::raytrace::rt_source(&base, crate::raytrace::Code::Hits))] {
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
            let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            v.validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        }
    }

    /// A glTF with a base colour texture: registered as a textured material whose index is in the flags.
    /// Hundreds of residents come and go: every one of them gets their materials, however many there were before.
    #[test]
    fn materials_of_dropped_models_make_room() {
        set_supported(true);
        // (a table of its own: the other tests read the shared one meanwhile)
        let mut l = Lib::new();
        let of = |r: usize| GpuMaterial { base: [r as f32, 0.5, 0.5, 1.0], tex2: [NO_TEX, 0, NO_TEX, SHADE_SKIN], ..Default::default() };
        let eye = GpuMaterial { tex2: [NO_TEX, 0, NO_TEX, SHADE_COAT], ..Default::default() };
        let mut worn: VecDeque<(String, Vec<(u32, GpuMaterial)>)> = VecDeque::new();
        // (a driver made of a body that is dropped at once)
        let coat = GpuMaterial { base: [-1.0; 4], ..of(0) };
        let driver = l.material("people/driver.glb#material0", coat).unwrap();
        let (layer, lod) = split_index(driver);
        l.keep(&[crate::treegen::Vertex { flags: M_PBR | lod << 16 | layer << 20, ..bytemuck::Zeroable::zeroed() }]);
        l.release("people/driver.glb");
        for person in 0..1500usize {
            let file = format!("people/{person}.glb");
            let mut own = vec![];
            for k in 0..12usize {
                let m = if k == 0 { eye } else { of(person * 12 + k) };
                let i = l.material(&format!("{file}#material{k}"), m).unwrap_or_else(|| panic!("person {person} has no place for material {k}"));
                own.push((i, m));
            }
            worn.push_back((file, own));
            if worn.len() > 64 {
                let (gone, _) = worn.pop_front().unwrap();
                l.release(&gone);
            }
            assert!(worn.iter().flat_map(|w| &w.1).all(|(i, m)| l.mats[*i as usize] == *m), "someone's material was given away at person {person}");
        }
        assert_eq!(l.mats.len(), MAX_MATERIALS);
        assert!(l.mats[driver as usize] == coat, "the driver lost a material");
        assert!(worn.iter().all(|w| w.1[0].0 == worn[0].1[0].0), "the same material takes one place");
        // somebody who comes back finds theirs
        let (file, own) = worn.pop_front().unwrap();
        l.release(&file);
        assert_eq!(l.material(&format!("{file}#material3"), own[3].1), Some(own[3].0));
        assert!(!l.full[0]);
    }

    #[test]
    fn gltf_texture_becomes_a_material() {
        set_supported(true);
        // 2x2 PNG, red
        let mut png = vec![];
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let dir = std::env::temp_dir().join(format!("pbr_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.png"), &png).unwrap();
        // one triangle: positions, uvs, indices in one buffer
        let mut buf: Vec<u8> = vec![];
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in p {
                buf.extend(c.to_le_bytes());
            }
        }
        for t in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0]] {
            for c in t {
                buf.extend(c.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2] {
            buf.extend(i.to_le_bytes());
        }
        std::fs::write(dir.join("t.bin"), &buf).unwrap();
        let gltf = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"roughnessFactor":0.4}}}}],
            "textures":[{{"source":0}}],"images":[{{"uri":"t.png"}}],
            "buffers":[{{"byteLength":{},"uri":"t.bin"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":24}},{{"buffer":0,"byteOffset":60,"byteLength":6}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
              {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}},{{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            buf.len()
        );
        let path = dir.join("t.gltf");
        std::fs::write(&path, gltf).unwrap();
        let mesh = crate::scene::load_gltf(path.to_str().unwrap()).unwrap();
        let v = mesh.vertices[1];
        assert_eq!(v.flags & 255, M_PBR);
        assert_eq!(v.uv, [1.0, 0.0]);
        let mi = ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8);
        let m = lib().materials()[mi as usize];
        assert_ne!(m.tex[0], NO_TEX);
        assert!((m.pbr[1] - 0.4).abs() < 1e-6);
        // the texture decodes and gets its mips on the loader thread (2x2: the whole chain at once)
        for _ in 0..300 {
            if lib().uploads.iter().any(|r| r.id == m.tex[0]) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(lib().uploads.iter().any(|r| r.id == m.tex[0] && r.data.len() == 2 && r.top == 0));
    }

    fn test_png(side: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(side, side, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x ^ y) % 256) as u8, 255]));
        let mut png = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png
    }

    /// A new PNG: its levels of 256 px and below come first, BC7, and the full chain is encoded after.
    #[test]
    fn small_levels_first_then_the_full_chain() {
        let src = Source::Encoded { bytes: Arc::new(test_png(1024)), name: "t.png".into() };
        let out = load(&src, Role::Color, 4096, true).unwrap();
        assert_eq!(out.chain.fmt, Fmt::Bc7);
        assert!(out.chain.srgb);
        assert_eq!((out.chain.w, out.chain.levels), (1024, 11));
        assert_eq!(out.top, 2);
        assert_eq!(out.data.len(), 9);
        assert_eq!(out.data[0].len() as u64, out.chain.level_bytes(2));
        let key = out.encode.expect("the large levels are encoded later");
        let store = encode_all(&src, Role::Color, 4096, true, key, out.chain).unwrap();
        for l in 0..11 {
            assert_eq!(store.read(l).unwrap().len() as u64, out.chain.level_bytes(l));
        }
        // a normal map is BC5, a mask BC4, and without BC everything is RGBA8 with its whole chain at once
        assert_eq!(load(&src, Role::Normal, 4096, true).unwrap().chain.fmt, Fmt::Bc5);
        assert_eq!(load(&src, Role::Mask, 4096, true).unwrap().chain.fmt, Fmt::Bc4);
        let raw = load(&src, Role::Color, 4096, false).unwrap();
        assert_eq!(raw.chain.fmt, Fmt::Rgba8);
        assert_eq!(raw.data[0].len(), 256 * 256 * 4);
        // texture_size caps the chain
        assert_eq!(load(&src, Role::Color, 512, true).unwrap().chain.w, 512);
    }

    /// A DDS in BC5 goes to the GPU as it is: its own levels, sliced from the file, from the first one no
    /// wider than texture_size.
    #[test]
    fn dds_goes_up_as_it_is() {
        use image_dds::ddsfile::{AlphaMode, D3D10ResourceDimension, Dds, DxgiFormat, NewDxgiParams};
        let chain = Chain { fmt: Fmt::Bc5, srgb: false, w: 512, h: 512, levels: 10 };
        let mut dds = Dds::new_dxgi(NewDxgiParams { height: 512, width: 512, depth: None, format: DxgiFormat::BC5_UNorm, mipmap_levels: Some(10), array_layers: None, caps2: None, is_cubemap: false, resource_dimension: D3D10ResourceDimension::Texture2D, alpha_mode: AlphaMode::Unknown }).unwrap();
        dds.data = (0..10).flat_map(|l| vec![l as u8 + 1; chain.level_bytes(l) as usize]).collect();
        let mut bytes = vec![];
        dds.write(&mut bytes).unwrap();
        let (c, ranges) = dds_chain(&bytes, Role::Normal, 256).unwrap();
        assert_eq!((c.fmt, c.w, c.levels), (Fmt::Bc5, 256, 9));
        assert!(bytes[ranges[0].clone()].iter().all(|&b| b == 2));
        assert!(bytes[ranges[8].clone()].iter().all(|&b| b == 10));
        // a BC5 file is not a colour map: decoded and encoded again instead
        assert!(dds_chain(&bytes, Role::Color, 4096).is_none());
        let src = Source::Encoded { bytes: Arc::new(bytes), name: "n.dds".into() };
        let out = load(&src, Role::Normal, 4096, true).unwrap();
        assert!(matches!(out.how, How::Dds));
        assert_eq!((out.top, out.data.len()), (1, 9));
    }

    /// The glass pass and the puddles: the entity module validates in every build (stub or textured materials,
    /// with or without ray tracing), with the glass pass's entry points and the traced puddle reflection in place.
    #[test]
    fn glass_and_puddle_shaders_validate() {
        use wgpu::naga;
        let pre = format!("{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let ent = crate::renderer::ENTITY_WGSL;
        let plain = format!("{pre}\n{ent}");
        let pbr = format!("{pre}\n{}", pbr_source(ent));
        for (name, full) in [
            ("plain", plain.clone()),
            ("pbr", with_enable(pbr.clone())),
            ("rt", crate::raytrace::rt_source(&plain, crate::raytrace::Code::Hits)),
            ("pbr+rt", with_enable(crate::raytrace::rt_source(&pbr, crate::raytrace::Code::Hits))),
        ] {
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            for ep in ["vs", "vs_glass", "fs", "fs_glass", "fs_shadow"] {
                assert!(module.entry_points.iter().any(|e| e.name == ep), "{name}: no entry point {ep}");
            }
            // the traced reflection replaces the stub where the GPU ray traces; the blend lookup where it has textures
            assert_eq!(full.contains("RAY_FLAG_FORCE_OPAQUE, RT_MASK_TERRAIN | RT_MASK_ENTITY"), name.contains("rt"), "{name}: rt_reflect");
            assert_eq!(full.contains("pbr_mats[mi].tex2.y & 8u"), name.contains("pbr"), "{name}: pbr_blend");
        }
        // the shader's blend bit is pbr.rs's
        assert_eq!(F_BLEND, 8);
    }

    /// Which vertices are see-through glass: car glass, the kit's glass without a room, BLEND materials.
    #[test]
    fn clear_glass_vertices() {
        let mut mats = vec![GpuMaterial::default(); 300];
        mats[290].tex2[1] = F_BLEND;
        let (l, lod) = split_index(290);
        let pbr = |layer: u32, lod: u32| M_PBR | lod << 16 | layer << 20;
        use crate::renderer::clear_glass_vertex as cg;
        assert!(cg(60, &mats));
        assert!(cg(41 | 255 << 20, &mats));
        assert!(!cg(41 | 12 << 20, &mats), "a window with a room behind it");
        assert!(cg(pbr(l, lod), &mats));
        assert!(!cg(pbr(5, 0), &mats));
        assert!(!cg(43, &mats));
        // a whole mesh: an answer is final unless it names a material that is not registered yet
        let mesh = |flags: &[u32]| flags.iter().map(|&flags| crate::treegen::Vertex { flags, ..bytemuck::Zeroable::zeroed() }).collect::<Vec<_>>();
        use crate::renderer::mesh_has_glass as has;
        assert_eq!(has(&mesh(&[43, 43, 60]), &[0, 1, 2], &mats), Some(true));
        assert_eq!(has(&mesh(&[43, 43, 60]), &[0, 1, 1], &mats), Some(false), "a vertex no triangle uses");
        assert_eq!(has(&mesh(&[pbr(5, 0), pbr(l, lod)]), &[0, 1], &mats), Some(true));
        assert_eq!(has(&mesh(&[43, pbr(l, lod)]), &[0, 1], &mats[..290]), None);
    }

    /// A glTF material with alphaMode BLEND and no texture is still registered, marked see-through, with its alpha.
    #[test]
    fn gltf_blend_is_marked() {
        set_supported(true);
        let dir = std::env::temp_dir().join(format!("pbr_blend_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut buf: Vec<u8> = vec![];
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in p {
                buf.extend(c.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2] {
            buf.extend(i.to_le_bytes());
        }
        std::fs::write(dir.join("b.bin"), &buf).unwrap();
        let gltf = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
            "materials":[{{"alphaMode":"BLEND","pbrMetallicRoughness":{{"baseColorFactor":[0.8,0.9,1.0,0.25],"roughnessFactor":0.05}}}}],
            "buffers":[{{"byteLength":{},"uri":"b.bin"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
              {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            buf.len()
        );
        let path = dir.join("b.gltf");
        std::fs::write(&path, gltf).unwrap();
        let mesh = crate::scene::load_gltf(path.to_str().unwrap()).unwrap();
        let v = mesh.vertices[0];
        assert_eq!(v.flags & 255, M_PBR, "a BLEND material is registered without textures");
        let mi = ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8);
        let m = lib().materials()[mi as usize];
        assert_eq!(m.tex2[1] & F_BLEND, F_BLEND);
        assert!((m.base[3] - 0.25).abs() < 1e-6);
        assert!(crate::renderer::clear_glass_vertex(v.flags, lib().materials()));
    }

    #[test]
    fn index_fits_the_flags() {
        assert_eq!(split_index(4095), (255, 15));
        assert_eq!(split_index(300), (44, 1));
        assert!(MAX_MATERIALS <= 4096);
    }

    /// The entity shader with the skin, hair, clear coat, sheen and dirt code, with and without the textured material
    /// code and ray tracing (the stub path is what GPUs without texture arrays compile).
    #[test]
    fn shading_models_validate() {
        use wgpu::naga;
        let ent = crate::renderer::ENTITY_WGSL;
        assert!(ent.contains("strand_dir") && ent.contains("dirt_layer"));
        let light = include_str!("../shaders/lighting.wgsl");
        assert!(light.contains("fn skin_diffuse") && light.contains("fn hair_spec") && light.contains("fn lit_layers") && light.contains("fn shadow_gap"));
        for src in [ent.to_string(), pbr_source(ent)] {
            let base = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), light, src);
            let plain = if src.contains("pbr_tex") { with_enable(base.clone()) } else { base.clone() };
            for full in [plain, with_enable(crate::raytrace::rt_source(&base, crate::raytrace::Code::Hits))] {
                let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
                let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
                v.validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
            }
        }
    }

    /// The material struct the shader reads keeps the layout of pbr.wgsl's PbrMat (8 vec4s).
    #[test]
    fn material_layout_matches_the_shader() {
        assert_eq!(std::mem::size_of::<GpuMaterial>(), 8 * 16);
        let w = include_str!("../shaders/pbr.wgsl");
        for f in ["ext: vec4f", "layer: vec4f", "sheen: vec4f"] {
            assert!(w.contains(f), "{f}");
        }
    }

    fn shading_of(file: &str) -> Vec<GpuMaterial> {
        set_supported(true);
        let path = format!("{}/assets/shading/{file}", env!("CARGO_MANIFEST_DIR"));
        let mesh = crate::scene::load_gltf(&path).unwrap();
        let mut mis: Vec<u32> = mesh.vertices.iter().filter(|v| v.flags & 255 == M_PBR).map(|v| ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8)).collect();
        mis.sort();
        mis.dedup();
        assert!(!mis.is_empty(), "{file}: no material with a shading model was registered");
        let l = lib();
        mis.iter().map(|&i| l.materials()[i as usize]).collect()
    }

    /// The demonstration models (tools/make_shading_assets.py) import with their shading models.
    #[test]
    fn gltf_shading_models_import() {
        // skin from KHR_materials_diffuse_transmission (and the name), untextured: still registered
        let head = shading_of("head.gltf");
        assert_eq!(head[0].tex2[3], SHADE_SKIN);
        assert!(head[0].ext[0] > head[0].ext[1] && head[0].ext[1] > head[0].ext[2], "red scatters furthest: {:?}", head[0].ext);
        assert!((head[0].ext[3] - 1.0).abs() < 1e-6);
        // hair: the untextured cap and the alpha-tested cards
        let hair = shading_of("hair.gltf");
        assert_eq!(hair.len(), 2);
        assert!(hair.iter().all(|m| m.tex2[3] == SHADE_HAIR && m.ext == HAIR_SPEC));
        assert!(hair.iter().any(|m| m.tex[0] != NO_TEX && (m.emissive[3] - 0.4).abs() < 1e-6 && m.tex2[1] & F_BLEND == 0));
        // a clear coat from KHR_materials_clearcoat
        let paint = shading_of("carpaint.gltf");
        assert_eq!(paint[0].tex2[3], SHADE_COAT);
        assert_eq!(paint[0].layer[0], 1.0);
        assert!((paint[0].layer[1] - 0.03).abs() < 1e-6);
        // a sheen from KHR_materials_sheen
        let cloth = shading_of("cloth.gltf");
        assert_eq!(cloth[0].tex2[3], SHADE_SHEEN);
        assert!((cloth[0].sheen[0] - 0.95).abs() < 1e-6 && (cloth[0].layer[2] - 0.4).abs() < 1e-6);
    }

    /// Shading models from names and extensions, without a file: a BLEND hair material is cut out by a dither, not
    /// sorted; brushed metal with anisotropy keeps the standard model; volume sets skin's scattering lengths.
    #[test]
    fn gltf_shading_rules() {
        let doc = |mats: &str| gltf::Gltf::from_slice(format!(r#"{{"asset":{{"version":"2.0"}},"materials":[{mats}]}}"#).as_bytes()).unwrap();
        let g = doc(r#"{"name":"Beard_mat","alphaMode":"BLEND"},
            {"name":"Steel","pbrMetallicRoughness":{"metallicFactor":1.0},"extensions":{"KHR_materials_anisotropy":{"anisotropyStrength":0.8}}},
            {"name":"Strands","pbrMetallicRoughness":{"metallicFactor":0.0},"extensions":{"KHR_materials_anisotropy":{"anisotropyStrength":0.5,"anisotropyRotation":1.0}}},
            {"name":"face_skin","extensions":{"KHR_materials_volume":{"attenuationColor":[0.9,0.4,0.2]}}},
            {"name":"jacket_FABRIC","pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,0.6,1]}},
            {"name":"body_carpaint"},
            {"name":"plain"},
            {"name":"beetle","extensions":{"KHR_materials_iridescence":{"iridescenceFactor":0.5,"iridescenceThicknessMaximum":320.0}}}"#);
        let m: Vec<_> = g.materials().map(|m| crate::scene::gltf_shading(&m)).collect();
        assert_eq!(m[0].shade, SHADE_HAIR);
        assert_eq!(m[1].shade, 0, "brushed metal is not hair");
        assert_eq!(m[2].shade, SHADE_HAIR);
        assert!((m[2].ext[3] - (1.0 - std::f32::consts::FRAC_PI_2)).abs() < 1e-6 && (m[2].ext[2] - 0.5).abs() < 1e-6);
        assert_eq!(m[3].shade, SHADE_SKIN);
        assert!((m[3].ext[0] - 1.0).abs() < 1e-6 && m[3].ext[0] > m[3].ext[1] && m[3].ext[1] > m[3].ext[2]);
        assert_eq!(m[4].shade, SHADE_SHEEN);
        assert!((m[4].sheen[2] - 0.55).abs() < 1e-6);
        assert_eq!(m[5].shade, SHADE_COAT);
        assert_eq!(m[6], crate::scene::Shading::default());
        assert!((m[7].layer[3] - 320.495).abs() < 1e-3, "film and strength in one number: {:?}", m[7].layer);
    }

    /// An entity's data picks the shading of its plain materials and its dirt.
    #[test]
    fn entity_data_shading() {
        let mut e = crate::scene::Entity::default();
        assert_eq!(e.shade(), [0.0, 0.0, 1.0, 0.0]);
        e.data = serde_json::json!({"shading": "Skin", "dirt": 2.0});
        assert_eq!(e.shade(), [1.0, 1.0, 1.0, 0.0]);
        e.data = serde_json::json!({"shading": "car_paint", "shading_strength": 0.5});
        assert_eq!(e.shade(), [4.0, 0.0, 0.5, 0.0]);
        e.data = serde_json::json!({"shading": "fur"});
        assert_eq!(e.shade()[0], 2.0);
        e.data = serde_json::json!({"shading": "velvet", "dirt": "lots"});
        assert_eq!(e.shade(), [3.0, 0.0, 1.0, 0.0]);
        e.data = serde_json::json!({"shading": "chrome", "shading_strength": 2.0});
        assert_eq!(e.shade(), [5.0, 0.0, 2.0, 0.0]);
        e.data = serde_json::json!({"shading": "pearl"});
        assert_eq!(e.shade()[0], 6.0);
    }
}
