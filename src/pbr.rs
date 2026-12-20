//! Textured PBR materials (shaders/pbr.wgsl): base colour, normal, roughness/metal, occlusion and emissive
//! maps of glTF models and BeamNG vehicles drawn as textures, up to 8192 pixels across, instead of only being
//! sampled once per vertex.
//!
//! Loaders register materials and their textures here while they build a mesh (`material`, `texture`); the
//! mesh's vertices carry material `M_PBR` and the material's index (layer byte + LOD nibble, 12 bits). Textures
//! are decoded on a background thread at no more than `texture_size` pixels across, with their mip chains, and
//! kept within `texture_budget` (MB): when a new one would not fit it is loaded at half the size, and again,
//! until it does. The renderer (`PbrGpu`) uploads what is ready a slice per frame. Until a texture is on the GPU
//! the vertex colours, which loaders still bake, stand in for it, so a model is never drawn blank: it sharpens
//! as its textures stream in.
//!
//! On GPUs without texture binding arrays (`supported` false) everything is drawn from the vertex colours as
//! before.

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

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
    /// emissive texture, flags, metal texture (BeamNG), 0
    pub tex2: [u32; 4],
}

impl Default for GpuMaterial {
    fn default() -> Self {
        GpuMaterial { base: [1.0; 4], emissive: [0.0; 4], pbr: [0.0, 1.0, 1.0, 1.0], tex: [NO_TEX; 4], tex2: [NO_TEX, 0, NO_TEX, 0] }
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Loading,
    Ready,
    Resident,
    Failed,
}

struct TexEntry {
    source: Source,
    srgb: bool,
    state: State,
    /// bytes on the GPU (with mips) once loaded
    bytes: u64,
    /// size it was loaded at
    size: (u32, u32),
    /// load generation: a reload (texture_size changed) makes older results stale
    generation: u32,
}

/// A texture decoded and mip-mapped, waiting for the renderer.
pub struct Ready {
    pub id: u32,
    pub srgb: bool,
    pub w: u32,
    pub h: u32,
    /// RGBA8 per mip level
    pub mips: Vec<Vec<u8>>,
}

struct Job {
    id: u32,
    generation: u32,
    source: Source,
    max: u32,
}

pub struct Lib {
    mats: Vec<GpuMaterial>,
    mat_keys: HashMap<String, u32>,
    texs: Vec<TexEntry>,
    tex_keys: HashMap<(String, bool), u32>,
    ready: Vec<Ready>,
    /// bumped when a material is added
    pub mat_version: u64,
    max_size: u32,
    budget: u64,
    used: u64,
    tx: Option<Sender<Job>>,
}

static LIB: OnceLock<Mutex<Lib>> = OnceLock::new();
static SUPPORTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn lib() -> std::sync::MutexGuard<'static, Lib> {
    LIB.get_or_init(|| {
        Mutex::new(Lib { mats: vec![], mat_keys: HashMap::new(), texs: vec![], tex_keys: HashMap::new(), ready: vec![], mat_version: 0, max_size: 4096, budget: 2048 << 20, used: 0, tx: None })
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

/// Whether the GPU draws textured materials (set by the renderer at start-up). Loaders skip registering
/// textures where it does not.
pub fn supported() -> bool {
    SUPPORTED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_supported(on: bool) {
    SUPPORTED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The features texture arrays need.
pub fn device_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    let want = wgpu::Features::TEXTURE_BINDING_ARRAY | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    if adapter.features().contains(want) && adapter.limits().max_binding_array_elements_per_shader_stage >= MAX_TEXTURES && std::env::var("AUTBOT_PBR").map_or(true, |v| v != "0" && v != "off") {
        want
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

impl Lib {
    /// Register a material (deduplicated by `key`); its index for the vertex flags, or None when the table is
    /// full or the GPU cannot draw textures.
    pub fn material(&mut self, key: &str, m: GpuMaterial) -> Option<u32> {
        // (a see-through material is registered without textures too: the glass pass needs to know it)
        if !supported() || !m.has_textures() && m.tex2[1] & F_BLEND == 0 {
            return None;
        }
        if let Some(&i) = self.mat_keys.get(key) {
            if self.mats[i as usize] == m {
                return Some(i);
            }
        }
        if self.mats.len() >= MAX_MATERIALS {
            return None;
        }
        let i = self.mats.len() as u32;
        self.mats.push(m);
        self.mat_keys.insert(key.to_string(), i);
        self.mat_version += 1;
        Some(i)
    }

    /// Register a texture (deduplicated by `key` and colour space) and start loading it; its slot, or NO_TEX
    /// when the array is full or textures are not supported.
    pub fn texture(&mut self, key: &str, srgb: bool, source: impl FnOnce() -> Option<Source>) -> u32 {
        if !supported() {
            return NO_TEX;
        }
        if let Some(&i) = self.tex_keys.get(&(key.to_string(), srgb)) {
            return i;
        }
        if self.texs.len() as u32 >= MAX_TEXTURES {
            return NO_TEX;
        }
        let Some(source) = source() else { return NO_TEX };
        let id = self.texs.len() as u32;
        self.texs.push(TexEntry { source: source.clone(), srgb, state: State::Loading, bytes: 0, size: (0, 0), generation: 0 });
        self.tex_keys.insert((key.to_string(), srgb), id);
        self.send(Job { id, generation: 0, source, max: self.max_size });
        id
    }

    fn send(&mut self, job: Job) {
        if self.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<Job>();
            std::thread::Builder::new().name("textures".into()).spawn(move || worker(rx)).ok();
            self.tx = Some(tx);
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }

    /// Settings: largest texture side and the memory budget (MB). A new size reloads every texture.
    pub fn configure(&mut self, max_size: u32, budget_mb: u32) {
        let max_size = max_size.clamp(256, 8192).next_power_of_two().min(8192);
        self.budget = (budget_mb.max(64) as u64) << 20;
        if max_size != self.max_size {
            self.max_size = max_size;
            self.used = 0;
            self.ready.clear();
            for id in 0..self.texs.len() {
                let t = &mut self.texs[id];
                t.generation += 1;
                t.state = State::Loading;
                t.bytes = 0;
                let job = Job { id: id as u32, generation: t.generation, source: t.source.clone(), max: max_size };
                self.send(job);
            }
        }
    }

    pub fn materials(&self) -> &[GpuMaterial] {
        &self.mats
    }

    /// Textures decoded and waiting for upload (the renderer takes them).
    pub fn take_ready(&mut self, max_bytes: u64) -> Vec<Ready> {
        let mut out = vec![];
        let mut sum = 0u64;
        while let Some(r) = self.ready.last() {
            let b: u64 = r.mips.iter().map(|m| m.len() as u64).sum();
            if !out.is_empty() && sum + b > max_bytes {
                break;
            }
            sum += b;
            let r = self.ready.pop().unwrap();
            if let Some(t) = self.texs.get_mut(r.id as usize) {
                t.state = State::Resident;
            }
            out.push(r);
        }
        out
    }

    /// Textures registered, textures on the GPU, bytes they take and the largest side loaded (the shot's report).
    pub fn report(&self) -> (usize, usize, u64, u32) {
        let resident = self.texs.iter().filter(|t| t.state == State::Resident).count();
        (self.texs.len(), resident, self.used, self.texs.iter().map(|t| t.size.0.max(t.size.1)).max().unwrap_or(0))
    }

    fn finish(&mut self, job: &Job, decoded: Option<image::RgbaImage>) {
        let Some(t) = self.texs.get(job.id as usize) else { return };
        if t.generation != job.generation {
            return; // reloaded meanwhile
        }
        let srgb = t.srgb;
        let Some(mut img) = decoded else {
            self.texs[job.id as usize].state = State::Failed;
            return;
        };
        // within the budget: half the size until it fits (no smaller than 256)
        let bytes_of = |w: u32, h: u32| (w as u64 * h as u64 * 4) * 4 / 3;
        while self.used + bytes_of(img.width(), img.height()) > self.budget && img.width().max(img.height()) > 256 {
            img = image::imageops::resize(&img, (img.width() / 2).max(1), (img.height() / 2).max(1), image::imageops::FilterType::Triangle);
        }
        let (w, h) = (img.width(), img.height());
        let b = bytes_of(w, h);
        self.used += b;
        let e = &mut self.texs[job.id as usize];
        e.bytes = b;
        e.size = (w, h);
        e.state = State::Ready;
        let mips = mip_chain(img, srgb);
        self.ready.push(Ready { id: job.id, srgb, w, h, mips });
    }
}

fn worker(rx: Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        let img = match &job.source {
            Source::Encoded { bytes, name } => decode(bytes, name, job.max),
            Source::Rgba { w, h, px } => image::RgbaImage::from_raw(*w, *h, px.as_ref().clone()),
        };
        let img = img.map(|i| fit(i, job.max));
        lib().finish(&job, img);
    }
}

/// Decode a PNG, JPG, DDS (any BC format; the first mip level no wider than `max`) or other image.
pub fn decode(bytes: &[u8], name: &str, max: u32) -> Option<image::RgbaImage> {
    if name.to_lowercase().ends_with(".dds") || bytes.starts_with(b"DDS ") {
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
    let enc = |x: f32| -> u8 {
        let x = x.clamp(0.0, 1.0);
        let v = if srgb { if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 } } else { x };
        (v * 255.0 + 0.5) as u8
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

/// The renderer's side: textures, material table and the bind group the entity pipelines read (group 3).
pub struct PbrGpu {
    pub bgl: wgpu::BindGroupLayout,
    pub bg: wgpu::BindGroup,
    mat_buf: wgpu::Buffer,
    resident_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    dummy: wgpu::TextureView,
    views: Vec<Option<wgpu::TextureView>>,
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
        PbrGpu { bgl, bg, mat_buf, resident_buf, sampler, dummy, views, mat_version: u64::MAX }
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

    /// Once a frame: new materials to the table, and up to `max_bytes` of decoded textures to the GPU.
    pub fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, max_bytes: u64) {
        let (mats, ready) = {
            let mut l = lib();
            let mats = if l.mat_version != self.mat_version {
                self.mat_version = l.mat_version;
                Some(l.materials().to_vec())
            } else {
                None
            };
            (mats, l.take_ready(max_bytes))
        };
        if let Some(m) = mats
            && !m.is_empty()
        {
            queue.write_buffer(&self.mat_buf, 0, bytemuck::cast_slice(&m));
        }
        if ready.is_empty() {
            return;
        }
        for r in ready {
            let levels = r.mips.len() as u32;
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pbr texture"),
                size: wgpu::Extent3d { width: r.w, height: r.h, depth_or_array_layers: 1 },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if r.srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (lv, data) in r.mips.iter().enumerate() {
                let (w, h) = ((r.w >> lv).max(1), (r.h >> lv).max(1));
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: lv as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
            if let Some(v) = self.views.get_mut(r.id as usize) {
                *v = Some(tex.create_view(&Default::default()));
            }
            queue.write_buffer(&self.resident_buf, r.id as u64 * 4, bytemuck::bytes_of(&1u32));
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
        let ent = pbr_source(include_str!("../shaders/entity.wgsl"));
        assert!(ent.contains("pbr_tex"), "stub not replaced");
        let base = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"), ent);
        for full in [with_enable(base.clone()), with_enable(crate::raytrace::rt_source(&base))] {
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
            let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            v.validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        }
    }

    /// A glTF with a base colour texture: registered as a textured material whose index is in the flags.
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
        // the texture decodes and gets its mips on the loader thread
        for _ in 0..200 {
            if lib().report().1 > 0 || lib().ready.iter().any(|r| r.id == m.tex[0]) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(lib().ready.iter().any(|r| r.id == m.tex[0] && r.mips.len() == 2));
    }

    /// The glass pass and the puddles: the entity module validates in every build (stub or textured materials,
    /// with or without ray tracing), with the glass pass's entry points and the traced puddle reflection in place.
    #[test]
    fn glass_and_puddle_shaders_validate() {
        use wgpu::naga;
        let pre = format!("{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let ent = include_str!("../shaders/entity.wgsl");
        let plain = format!("{pre}\n{ent}");
        let pbr = format!("{pre}\n{}", pbr_source(ent));
        for (name, full) in [
            ("plain", plain.clone()),
            ("pbr", with_enable(pbr.clone())),
            ("rt", crate::raytrace::rt_source(&plain)),
            ("pbr+rt", with_enable(crate::raytrace::rt_source(&pbr))),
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
}
