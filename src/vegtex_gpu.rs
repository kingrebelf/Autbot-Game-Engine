//! Uploads the procedural vegetation and ground texture arrays and builds the
//! two bind groups that expose them:
//!
//!   vegetation (veg.wgsl group 3): surface A/B, leaf A/B, impostor A/B, sampler
//!   terrain (terrain.wgsl group 3): ground A/B, sampler, noise volume and its sampler
//!
//! and the surfaces of buildings (surftex.rs), which are bound with the globals (group 0, bindings 30 to 32).

use crate::treegen::Archetype;
use crate::vegtex::{self, TexArray};
use wgpu::util::DeviceExt;

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, t: &TexArray, data: &[u8], srgb: bool) -> wgpu::TextureView {
    upload_as(device, queue, label, t, data, if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm })
}

fn upload_as(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, t: &TexArray, data: &[u8], format: wgpu::TextureFormat) -> wgpu::TextureView {
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: t.size, height: t.size, depth_or_array_layers: t.layers },
            mip_level_count: t.mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        data,
    );
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

/// Picture `k` of every ground layer as one texture array.
fn upload_ground(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, layers: &[[crate::groundtex::GroundImage; 2]], k: usize) -> wgpu::TextureView {
    let c = layers[0][k].chain;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: c.w, height: c.h, depth_or_array_layers: layers.len() as u32 },
        mip_level_count: c.levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: c.fmt.wgpu(c.srgb),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (z, l) in layers.iter().enumerate() {
        for (i, px) in l[k].levels.iter().enumerate() {
            let (w, h) = c.physical(i as u32);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: i as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: z as u32 }, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w / c.fmt.block() * c.fmt.block_bytes()), rows_per_image: Some(h / c.fmt.block()) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
    }
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

/// The noise volume of groundtex.rs (16 MB).
fn upload_noise(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let side = (crate::groundtex::NOISE_CELLS * crate::groundtex::NOISE_FINE) as u32;
    let tex = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("ground noise"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: side },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&crate::groundtex::noise_volume()),
    );
    tex.create_view(&Default::default())
}

fn volume_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    let ty = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D3, multisampled: false };
    wgpu::BindGroupLayoutEntry { ty, ..tex_entry(binding) }
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
        count: None,
    }
}

/// The packed texture arrays: bark and other plant surfaces, leaves, impostors, impostor depth, buildings.
type Packed = [TexArray; 5];

/// Generate every procedural texture and pack it for upload (some 300 core-seconds).
fn generate(archs: &[Archetype]) -> Packed {
    let t0 = std::time::Instant::now();
    let ((surf_layers, leaf_layers), wall_layers) = rayon::join(|| rayon::join(|| vegtex::build_surfaces(vegtex::SURF_SIZE), || vegtex::build_leaves(vegtex::LEAF_SIZE)), || crate::surftex::build(crate::surftex::SIZE));
    let t1 = t0.elapsed().as_secs_f32();
    let (imp_layers, imp_depth) = crate::impostor::bake_all(archs, &surf_layers, &leaf_layers);
    let t2 = t0.elapsed().as_secs_f32();
    if let Ok(dir) = std::env::var("AUTBOT_DUMP_TEXTURES") {
        dump(&dir, "surf", &surf_layers);
        dump(&dir, "leaf", &leaf_layers);
        dump(&dir, "wall", &wall_layers);
        dump(&dir, "impostor", &imp_layers);
    }
    let ((surf, leaf), (imp, impc)) = rayon::join(|| rayon::join(|| vegtex::pack(&surf_layers, 16), || vegtex::pack_cutout(&leaf_layers, 16)), || rayon::join(|| vegtex::pack_impostor(&imp_layers, 6), || vegtex::pack(&imp_depth, 6)));
    let wall = vegtex::pack(&wall_layers, 16);
    log::info!(
        "procedural textures: {} surface, {} leaf, {} impostor, {} building layers; generated in {:.2}s, impostors baked in {:.2}s, packed in {:.2}s",
        surf.layers,
        leaf.layers,
        imp.layers,
        wall.layers,
        t1,
        t2 - t1,
        t0.elapsed().as_secs_f32() - t2
    );
    [surf, leaf, imp, impc, wall]
}

/// The packed textures on disk. They depend on the engine's source alone (no setting, no seed), and generating
/// them is most of the engine's start-up (12 s on 36 busy cores), so they are kept in `cache/` beside the
/// executable under a name that carries a fingerprint of the source (build.rs): a new build makes new ones and
/// removes the old file. `AUTBOT_TEXTURE_CACHE=0` turns it off, `AUTBOT_CACHE_DIR` moves it.
mod cache {
    use super::{Packed, TexArray};
    use std::io::{Read, Write};
    use std::path::PathBuf;

    const MAGIC: &[u8; 8] = b"AUTBTEX3";

    fn dir() -> Option<PathBuf> {
        if std::env::var("AUTBOT_TEXTURE_CACHE").is_ok_and(|v| v == "0") || std::env::var("AUTBOT_DUMP_TEXTURES").is_ok() || cfg!(test) {
            return None;
        }
        if let Ok(d) = std::env::var("AUTBOT_CACHE_DIR") {
            return Some(PathBuf::from(d));
        }
        Some(std::env::current_exe().ok()?.parent()?.join("cache"))
    }

    fn file(dir: &std::path::Path) -> PathBuf {
        dir.join(format!("textures-{}.bin", env!("AUTBOT_SRC_HASH")))
    }

    pub fn load() -> Option<std::sync::Arc<Packed>> {
        let mut f = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(file(&dir()?)).ok()?);
        let mut head = [0u8; 8];
        f.read_exact(&mut head).ok()?;
        if &head != MAGIC {
            return None;
        }
        let u32s = |f: &mut dyn Read| -> Option<u32> {
            let mut b = [0u8; 4];
            f.read_exact(&mut b).ok()?;
            Some(u32::from_le_bytes(b))
        };
        let mut out = vec![];
        for _ in 0..std::mem::size_of::<Packed>() / std::mem::size_of::<TexArray>() {
            let (size, layers, mips, la, lb) = (u32s(&mut f)?, u32s(&mut f)?, u32s(&mut f)?, u32s(&mut f)? as usize, u32s(&mut f)? as usize);
            // (a damaged file must not ask for the machine's memory)
            if la > 1 << 30 || lb > 1 << 30 {
                return None;
            }
            let (mut a, mut b) = (vec![0u8; la], vec![0u8; lb]);
            f.read_exact(&mut a).ok()?;
            f.read_exact(&mut b).ok()?;
            out.push(TexArray { size, layers, mips, a, b });
        }
        // (the end mark: a file cut short by a full disk or a killed engine is not used)
        let mut tail = [0u8; 8];
        f.read_exact(&mut tail).ok()?;
        if &tail != MAGIC {
            return None;
        }
        Some(std::sync::Arc::new(out.try_into().ok()?))
    }

    /// Written on a thread of its own, to a temporary name first: the engine does not wait for the disk.
    pub fn save(t: std::sync::Arc<Packed>) {
        let Some(dir) = dir() else { return };
        std::thread::spawn(move || {
            let write = || -> std::io::Result<()> {
                std::fs::create_dir_all(&dir)?;
                // older builds' textures, and what a killed engine left behind
                for e in std::fs::read_dir(&dir)?.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with("textures-") && (name.ends_with(".bin") || name.ends_with(".tmp")) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
                let dst = file(&dir);
                let tmp = dst.with_extension(format!("{}.tmp", std::process::id()));
                let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?);
                f.write_all(MAGIC)?;
                for x in t.iter() {
                    for v in [x.size, x.layers, x.mips, x.a.len() as u32, x.b.len() as u32] {
                        f.write_all(&v.to_le_bytes())?;
                    }
                    f.write_all(&x.a)?;
                    f.write_all(&x.b)?;
                }
                f.write_all(MAGIC)?;
                f.flush()?;
                drop(f);
                std::fs::rename(&tmp, &dst)
            };
            match write() {
                Ok(()) => log::info!("procedural textures kept in {}", file(&dir).display()),
                Err(e) => log::info!("procedural textures not kept ({e}); they will be generated again next time"),
            }
        });
    }
}

/// The surfaces of buildings (surftex.rs) as they are bound with the globals: colour and height, normal and
/// roughness, and a sampler that repeats.
pub struct Walls {
    a: wgpu::TextureView,
    b: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl Walls {
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
        [tex_entry(30), tex_entry(31), wgpu::BindGroupLayoutEntry { binding: 32, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }]
    }

    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry { binding: 30, resource: wgpu::BindingResource::TextureView(&self.a) },
            wgpu::BindGroupEntry { binding: 31, resource: wgpu::BindingResource::TextureView(&self.b) },
            wgpu::BindGroupEntry { binding: 32, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ]
    }
}

/// Also returns the leaf colour array (alpha = the card's cut-out), which ray tracing tests leaves against.
pub fn build(device: &wgpu::Device, queue: &wgpu::Queue, archs: &[Archetype]) -> (wgpu::BindGroupLayout, wgpu::BindGroup, wgpu::BindGroupLayout, wgpu::BindGroup, wgpu::TextureView, Walls) {
    let t0 = std::time::Instant::now();
    let packed: std::sync::Arc<Packed> = match cache::load() {
        Some(t) => {
            log::info!("procedural textures: {} surface, {} leaf, {} impostor layers; read from the cache in {:.2}s", t[0].layers, t[1].layers, t[2].layers, t0.elapsed().as_secs_f32());
            t
        }
        None => {
            let t = std::sync::Arc::new(generate(archs));
            cache::save(t.clone());
            t
        }
    };
    let [surf, leaf, imp, impc, wall] = &*packed;
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("veg aniso"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    });
    let samp_entry = |binding: u32| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
    let bgl_veg = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("veg textures"),
        entries: &[tex_entry(0), tex_entry(1), tex_entry(2), tex_entry(3), tex_entry(4), tex_entry(5), samp_entry(6), tex_entry(7)],
    });
    let views = [
        upload(device, queue, "surface a", &surf, &surf.a, true),
        upload(device, queue, "surface b", &surf, &surf.b, false),
        upload(device, queue, "leaf a", &leaf, &leaf.a, true),
        upload(device, queue, "leaf b", &leaf, &leaf.b, false),
        upload(device, queue, "impostor a", &imp, &imp.a, true),
        upload(device, queue, "impostor b", &imp, &imp.b, false),
    ];
    // impostor depth in front of the card plane (red channel; see impostor.rs)
    let depth: Vec<u8> = impc.b.iter().step_by(4).copied().collect();
    let imp_c = upload_as(device, queue, "impostor c", &impc, &depth, wgpu::TextureFormat::R8Unorm);
    let mut entries: Vec<wgpu::BindGroupEntry> = views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::TextureView(v) }).collect();
    entries.push(wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&sampler) });
    entries.push(wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&imp_c) });
    let bg_veg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("veg textures bg"), layout: &bgl_veg, entries: &entries });

    let bgl_ground = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ground textures"), entries: &[tex_entry(0), tex_entry(1), samp_entry(2), volume_entry(3), samp_entry(4)] });
    let noise = upload_noise(device, queue);
    let noise_samp = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("ground noise"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let t1 = std::time::Instant::now();
    let bc = device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    let ground = crate::groundtex::build_ground(if bc { 2048 } else { 1024 }, bc);
    log::info!("ground textures: {} layers of {} pixels in {:.2}s", ground.len(), ground[0][0].chain.w, t1.elapsed().as_secs_f32());
    let [ga, gb] = [0, 1].map(|k| upload_ground(device, queue, ["ground a", "ground b"][k], &ground, k));
    let bg_ground = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ground textures bg"),
        layout: &bgl_ground,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&ga) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&gb) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&noise) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&noise_samp) },
        ],
    });
    let leaf_a = views[2].clone();
    let walls = Walls { a: upload(device, queue, "wall a", wall, &wall.a, true), b: upload(device, queue, "wall b", wall, &wall.b, false), sampler };
    (bgl_veg, bg_veg, bgl_ground, bg_ground, leaf_a, walls)
}

/// Debug aid: write every layer as PNG (set AUTBOT_DUMP_TEXTURES=<dir>).
fn dump(dir: &str, name: &str, layers: &[vegtex::Layer]) {
    let _ = std::fs::create_dir_all(dir);
    for (i, l) in layers.iter().enumerate() {
        let enc = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        let mut a = image::RgbaImage::new(l.n as u32, l.n as u32);
        let mut b = image::RgbaImage::new(l.n as u32, l.n as u32);
        for y in 0..l.n {
            for x in 0..l.n {
                let p = l.a[y * l.n + x];
                let q = l.b[y * l.n + x];
                // flip vertically so "up" in the texture is up in the image
                let yy = (l.n - 1 - y) as u32;
                a.put_pixel(x as u32, yy, image::Rgba([enc(p[0]), enc(p[1]), enc(p[2]), if p[3] > 0.5 || name == "surf" || name == "ground" { 255 } else { 40 }]));
                b.put_pixel(x as u32, yy, image::Rgba([(q[0] * 255.0) as u8, (q[1] * 255.0) as u8, (q[2] * 255.0) as u8, 255]));
            }
        }
        let _ = a.save(format!("{dir}/{name}_{i}_a.png"));
        let _ = b.save(format!("{dir}/{name}_{i}_b.png"));
    }
}

#[cfg(test)]
mod tests {
    /// The vegetation and culling shaders must parse and validate (assembled as renderer.rs does).
    #[test]
    fn vegetation_shaders_validate() {
        use wgpu::naga;
        let common = format!("{}
{}
{}
", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let shared = include_str!("../shaders/cull_shared.wgsl");
        for (name, src) in [("veg", format!("{common}{}", include_str!("../shaders/veg.wgsl"))), ("cull", format!("{common}{shared}
{}", include_str!("../shaders/cull.wgsl")))] {
            let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(&src)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{name}.wgsl: {e:?}"));
        }
    }
}
