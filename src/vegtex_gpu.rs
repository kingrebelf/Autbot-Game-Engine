//! Uploads the procedural vegetation and ground texture arrays and builds the
//! two bind groups that expose them:
//!
//!   vegetation (veg.wgsl group 3): surface A/B, leaf A/B, impostor A/B, sampler
//!   terrain (terrain.wgsl group 3): ground A/B, sampler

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

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
        count: None,
    }
}

pub fn build(device: &wgpu::Device, queue: &wgpu::Queue, archs: &[Archetype]) -> (wgpu::BindGroupLayout, wgpu::BindGroup, wgpu::BindGroupLayout, wgpu::BindGroup) {
    let t0 = std::time::Instant::now();
    let ((surf_layers, leaf_layers), ground_layers) = rayon::join(|| rayon::join(|| vegtex::build_surfaces(vegtex::SURF_SIZE), || vegtex::build_leaves(vegtex::LEAF_SIZE)), || crate::groundtex::build_ground(1024));
    let t1 = t0.elapsed().as_secs_f32();
    let (imp_layers, imp_depth) = crate::impostor::bake_all(archs, &surf_layers, &leaf_layers);
    let t2 = t0.elapsed().as_secs_f32();
    if let Ok(dir) = std::env::var("AUTBOT_DUMP_TEXTURES") {
        dump(&dir, "surf", &surf_layers);
        dump(&dir, "leaf", &leaf_layers);
        dump(&dir, "ground", &ground_layers);
        dump(&dir, "impostor", &imp_layers);
    }
    let ((surf, leaf), (ground, (imp, impc))) = rayon::join(|| rayon::join(|| vegtex::pack(&surf_layers, 16), || vegtex::pack_cutout(&leaf_layers, 16)), || rayon::join(|| vegtex::pack(&ground_layers, 16), || rayon::join(|| vegtex::pack_impostor(&imp_layers, 6), || vegtex::pack(&imp_depth, 6))));
    log::info!(
        "procedural textures: {} surface, {} leaf, {} ground, {} impostor layers; generated in {:.2}s, impostors baked in {:.2}s, packed in {:.2}s",
        surf.layers,
        leaf.layers,
        ground.layers,
        imp.layers,
        t1,
        t2 - t1,
        t0.elapsed().as_secs_f32() - t2
    );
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

    let bgl_ground = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ground textures"), entries: &[tex_entry(0), tex_entry(1), samp_entry(2)] });
    let ga = upload(device, queue, "ground a", &ground, &ground.a, true);
    let gb = upload(device, queue, "ground b", &ground, &ground.b, false);
    let bg_ground = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ground textures bg"),
        layout: &bgl_ground,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&ga) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&gb) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
        ],
    });
    (bgl_veg, bg_veg, bgl_ground, bg_ground)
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
