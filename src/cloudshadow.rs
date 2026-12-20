//! Cloud shadows (`Settings::cloud_shadows`, `cloud_shadow_resolution`).
//!
//! A compute pass (shaders/cloud_shadow.wgsl) marches the sky's clouds towards the sun over a square of
//! `HALF_SIDE` * 2 metres round the camera every frame, into an Rgba16Float map (r = the sunlight that gets through).
//! `lit()` (lighting.wgsl `cloud_shadow`), the water and the volumetric mist read it, so the shadows of the clouds
//! drift over the ground, plants, entities and water, and the mist's shafts fall through the gaps between clouds.
//! Off, or with no atmosphere, nothing is baked and the shaders read 1 (`Globals::cshadow.y` = 0).

/// Half the side of the map (m): 24 km across, a texel of 47 m at 512.
pub const HALF_SIDE: f32 = 12_000.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub struct CloudShadow {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
    /// the map, or a 1 x 1 white stand-in while cloud shadows are off
    view: wgpu::TextureView,
    bg: Option<wgpu::BindGroup>,
    res: u32,
}

/// `Globals::cshadow`: [half side (m), how dark the shadows may get (0 = off), texels on a side, 0]. They fade as an
/// overcast sky closes over (the engine already dims the sun everywhere then: `overcast`, 0..1), and with the air.
pub fn uniform(on: bool, res: u32, overcast: f32, atmosphere: f32) -> [f32; 4] {
    let k = if on { (1.0 - overcast.clamp(0.0, 1.0)) * atmosphere.clamp(0.0, 1.0) } else { 0.0 };
    [HALF_SIDE, k, if k > 0.0 { res.clamp(64, 2048) as f32 } else { 0.0 }, 0.0]
}

pub fn white(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cloud shadow (off)"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // four halves of 1.0
    let one: [u16; 4] = [0x3c00; 4];
    queue.write_texture(tex.as_image_copy(), bytemuck::cast_slice(&one), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8), rows_per_image: Some(1) }, wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 });
    tex.create_view(&Default::default())
}

impl CloudShadow {
    /// `module`: cloud_shadow.wgsl with the shared prefix; group 0 is the globals.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud shadow out"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: FORMAT, view_dimension: wgpu::TextureViewDimension::D2 },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("cloud shadow"), bind_group_layouts: &[Some(bgl_globals), Some(&bgl)], immediate_size: 0 });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("cloud shadow bake"), layout: Some(&layout), module, entry_point: Some("bake"), compilation_options: Default::default(), cache: None });
        CloudShadow { pipeline, bgl, view: white(device, queue), bg: None, res: 0 }
    }

    /// What the scene passes sample (binding 19 of the globals).
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Make the map `res` texels on a side (0: off, the white stand-in). True when the view changed, so the globals
    /// bind groups that hold it must be made again.
    pub fn ensure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, res: u32) -> bool {
        if res == self.res {
            return false;
        }
        self.res = res;
        if res == 0 {
            self.view = white(device, queue);
            self.bg = None;
            return true;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cloud shadow"),
            size: wgpu::Extent3d { width: res, height: res, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        self.view = tex.create_view(&Default::default());
        self.bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("cloud shadow out"), layout: &self.bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.view) }] }));
        true
    }

    /// Texels on a side (0 = off).
    pub fn resolution(&self) -> u32 {
        self.res
    }

    /// Bake this frame's map in an open compute pass. `globals`: a globals bind group that does not hold the map.
    pub fn bake(&self, pass: &mut wgpu::ComputePass, globals: &wgpu::BindGroup) {
        let Some(bg) = &self.bg else { return };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, bg, &[]);
        let n = self.res.div_ceil(8);
        pass.dispatch_workgroups(n, n, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_turns_off_cleanly() {
        assert_eq!(uniform(false, 512, 0.0, 1.0), [HALF_SIDE, 0.0, 0.0, 0.0]);
        assert_eq!(uniform(true, 512, 0.0, 1.0), [HALF_SIDE, 1.0, 512.0, 0.0]);
        // airless: no clouds, no map
        assert_eq!(uniform(true, 512, 0.0, 0.0)[2], 0.0);
        // fully overcast: the sun is already dimmed everywhere
        assert_eq!(uniform(true, 512, 1.0, 1.0)[1], 0.0);
        assert_eq!(uniform(true, 512, 0.5, 1.0)[1], 0.5);
        assert_eq!(uniform(true, 9999, 0.0, 1.0)[2], 2048.0);
    }

    /// The bake shader and every scene module that reads the map parse and validate (CPU only).
    #[test]
    fn cloud_shadow_shaders_validate() {
        use wgpu::naga;
        let planet = include_str!("../shaders/planet.wgsl");
        for (name, src) in [
            ("cloud_shadow", include_str!("../shaders/cloud_shadow.wgsl").to_string()),
            ("postfx", crate::hdr::with_hdr(include_str!("../shaders/postfx.wgsl"))),
            ("terrain", include_str!("../shaders/terrain.wgsl").to_string()),
            ("veg", include_str!("../shaders/veg.wgsl").to_string()),
            ("entity", include_str!("../shaders/entity.wgsl").to_string()),
            ("water", include_str!("../shaders/water.wgsl").to_string()),
        ] {
            let planet = if src.contains("var<storage, read> gully_data") || src.contains("fn water_vs(") { planet.replace(crate::renderer::GULLY_INLINE_ON, crate::renderer::GULLY_INLINE_OFF) } else { planet.to_string() };
            let full = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), planet, include_str!("../shaders/lighting.wgsl"), src);
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            v.validate(&module).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
        }
    }
}
