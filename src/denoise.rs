//! Spatiotemporal denoiser for the ray-traced sun shadows (shaders/denoise.wgsl).
//!
//! The renderer is forward: every material shades itself in the main pass and calls `lit()`, so there is no
//! visibility buffer to filter before shading. Instead the denoiser runs after the main pass on what the depth
//! buffer saw: it traces one shadow ray a pixel (the normal comes from the depth), accumulates it over frames
//! (reprojected with last frame's camera, clamped to the neighbourhood, with first and second moments for a
//! variance estimate), and filters it three times with an edge-aware a-trous kernel (depth, normal and
//! variance-scaled visibility weights, as in SVGF). The next frame's `lit()` reads the result where it
//! reprojects onto the surface being shaded (rt.wgsl `rt_sun_visibility`) and traces its own ray only where it
//! does not. So the shadows are one frame late on moving things, and newly uncovered surfaces start noisy and
//! settle within a few frames.
//!
//! Only on GPUs that ray trace (the shader uses rt.wgsl). All images are at the internal resolution.

const FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The a-trous passes: steps in pixels.
pub const ATROUS_STEPS: [u32; 3] = [1, 2, 4];

struct Images {
    gbuf: wgpu::TextureView,
    moments: [wgpu::TextureView; 2],
    fa: wgpu::TextureView,
    fb: wgpu::TextureView,
    out: wgpu::TextureView,
    size: (u32, u32),
}

pub struct Denoiser {
    bgl: wgpu::BindGroupLayout,
    p_trace: wgpu::ComputePipeline,
    p_temporal: wgpu::ComputePipeline,
    p_atrous: wgpu::ComputePipeline,
    steps: Vec<wgpu::Buffer>,
    /// 1 x 1 stand-ins for the unused bindings of a pass
    dummy_tex: wgpu::TextureView,
    dummy_store: wgpu::TextureView,
    img: Images,
    /// bind groups: trace, temporal (per parity), the a-trous passes; rebuilt with the images
    bg_trace: Option<wgpu::BindGroup>,
    bg_temporal: Vec<wgpu::BindGroup>,
    bg_atrous: Vec<wgpu::BindGroup>,
    /// whether `out` holds the result of the last frame (false after a resize or a frame without the denoiser)
    pub ready: bool,
    frame: u32,
}

fn image(device: &wgpu::Device, label: &str, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FMT,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

impl Images {
    fn new(device: &wgpu::Device, w: u32, h: u32) -> Self {
        Images {
            gbuf: image(device, "denoise gbuf", w, h),
            moments: [image(device, "denoise moments 0", w, h), image(device, "denoise moments 1", w, h)],
            fa: image(device, "denoise a", w, h),
            fb: image(device, "denoise b", w, h),
            out: image(device, "rt visibility", w, h),
            size: (w, h),
        }
    }
}

impl Denoiser {
    /// `module`: denoise.wgsl built with the shared prefix and rt.wgsl; `bgl_globals`: group 0.
    pub fn new(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout, w: u32, h: u32) -> Self {
        let cs = wgpu::ShaderStages::COMPUTE;
        let tex = |binding: u32, ty: wgpu::TextureSampleType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: cs,
            ty: wgpu::BindingType::Texture { sample_type: ty, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let store = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: cs,
            ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: FMT, view_dimension: wgpu::TextureViewDimension::D2 },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("denoise"),
            entries: &[
                tex(0, wgpu::TextureSampleType::Depth),
                tex(1, float),
                tex(2, float),
                store(3),
                store(4),
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: cs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("denoise"), bind_group_layouts: &[Some(bgl_globals), Some(&bgl)], immediate_size: 0 });
        let pipe = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: Some(&layout), module, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
        };
        let steps = (0..ATROUS_STEPS.len().max(1))
            .map(|i| {
                use wgpu::util::DeviceExt;
                let s = ATROUS_STEPS.get(i).copied().unwrap_or(1);
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("denoise step"), contents: bytemuck::cast_slice(&[s, i as u32, 0, 0]), usage: wgpu::BufferUsages::UNIFORM })
            })
            .collect();
        Denoiser {
            p_trace: pipe("cs_trace"),
            p_temporal: pipe("cs_temporal"),
            p_atrous: pipe("cs_atrous"),
            bgl,
            steps,
            dummy_tex: image(device, "denoise dummy", 1, 1),
            dummy_store: image(device, "denoise dummy store", 1, 1),
            img: Images::new(device, w, h),
            bg_trace: None,
            bg_temporal: vec![],
            bg_atrous: vec![],
            ready: false,
            frame: 0,
        }
    }

    /// New images for a new internal resolution (the bind groups follow with the depth view in `bind`).
    pub fn resize(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.img.size != (w, h) {
            self.img = Images::new(device, w, h);
        }
        self.bg_trace = None;
        self.ready = false;
    }

    /// The denoised visibility, for group 0 binding 18 of the main pass.
    pub fn output(&self) -> &wgpu::TextureView {
        &self.img.out
    }

    /// Make the bind groups for this depth view (after `resize`, or when the depth target changes).
    pub fn bind(&mut self, device: &wgpu::Device, depth: &wgpu::TextureView) {
        let step0 = &self.steps[0];
        let bg = |a: &wgpu::TextureView, b: &wgpu::TextureView, out: &wgpu::TextureView, out2: &wgpu::TextureView, step: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("denoise bg"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(b) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(out) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(out2) },
                    wgpu::BindGroupEntry { binding: 5, resource: step.as_entire_binding() },
                ],
            })
        };
        let i = &self.img;
        self.bg_trace = Some(bg(&self.dummy_tex, &self.dummy_tex, &i.gbuf, &self.dummy_store, step0));
        // parity p writes moments[p] and reads moments[1 - p]
        self.bg_temporal = (0..2).map(|p| bg(&i.gbuf, &i.moments[1 - p], &i.moments[p], &i.fa, step0)).collect();
        // fa -> fb -> fa -> out (odd counts end in out; see `atrous_chain`)
        self.bg_atrous = atrous_chain(ATROUS_STEPS.len())
            .into_iter()
            .enumerate()
            .map(|(k, (src, dst))| {
                let pick = |n: u8| match n {
                    0 => &i.fa,
                    1 => &i.fb,
                    _ => &i.out,
                };
                bg(pick(src), &i.gbuf, pick(dst), &self.dummy_store, &self.steps[k])
            })
            .collect();
        self.ready = false;
    }

    /// Record the passes (after the main pass, which wrote `depth`). `globals` is a group-0 bind group whose
    /// binding 18 is NOT `output()` (the post bind group).
    pub fn run(&mut self, enc: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup) {
        let Some(bg_trace) = self.bg_trace.as_ref() else { return };
        let (w, h) = self.img.size;
        let (gx, gy) = (w.div_ceil(8), h.div_ceil(8));
        let p = (self.frame % 2) as usize;
        let mut c = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("rt denoise"), timestamp_writes: None });
        c.set_bind_group(0, globals, &[]);
        c.set_pipeline(&self.p_trace);
        c.set_bind_group(1, bg_trace, &[]);
        c.dispatch_workgroups(gx, gy, 1);
        c.set_pipeline(&self.p_temporal);
        c.set_bind_group(1, &self.bg_temporal[p], &[]);
        c.dispatch_workgroups(gx, gy, 1);
        c.set_pipeline(&self.p_atrous);
        for bg in &self.bg_atrous {
            c.set_bind_group(1, bg, &[]);
            c.dispatch_workgroups(gx, gy, 1);
        }
        drop(c);
        self.frame = self.frame.wrapping_add(1);
        self.ready = true;
    }

    /// A frame without the denoiser: the next one cannot use the result.
    pub fn skip(&mut self) {
        self.ready = false;
    }
}

/// Source and destination of each a-trous pass for `n` passes: 0 = image a, 1 = image b, 2 = the output.
/// The temporal pass leaves its result in a; the last pass writes the output.
pub fn atrous_chain(n: usize) -> Vec<(u8, u8)> {
    let mut v = Vec::with_capacity(n);
    let mut src = 0u8;
    for k in 0..n {
        let dst = if k + 1 == n { 2 } else { 1 - src };
        v.push((src, dst));
        src = dst;
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn atrous_chain_ping_pongs_into_the_output() {
        assert_eq!(super::atrous_chain(1), vec![(0, 2)]);
        assert_eq!(super::atrous_chain(3), vec![(0, 1), (1, 0), (0, 2)]);
        assert_eq!(super::atrous_chain(4), vec![(0, 1), (1, 0), (0, 1), (1, 2)]);
        // every pass reads what the one before wrote, and none reads and writes the same image
        for n in 1..6 {
            let c = super::atrous_chain(n);
            assert_eq!(c[0].0, 0);
            assert_eq!(c[n - 1].1, 2);
            for k in 0..n {
                assert_ne!(c[k].0, c[k].1);
                if k > 0 {
                    assert_eq!(c[k].0, c[k - 1].1);
                }
            }
        }
        // the steps double
        assert_eq!(super::ATROUS_STEPS, [1, 2, 4]);
    }

    /// The denoiser's shader parses and validates with the ray tracing code in front (CPU only).
    #[test]
    fn denoise_shader_validates() {
        use wgpu::naga;
        let src = include_str!("../shaders/denoise.wgsl");
        let full = crate::raytrace::rt_source(&format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"), src), crate::raytrace::Code::Hits);
        let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        let info = v.validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        let _ = info;
        for e in ["cs_trace", "cs_temporal", "cs_atrous"] {
            assert!(module.entry_points.iter().any(|p| p.name == e && p.stage == naga::ShaderStage::Compute), "{e}");
        }
    }
}
