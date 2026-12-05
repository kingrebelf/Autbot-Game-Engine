//! Hi-Z depth pyramid and the data the culling pass needs to test against it.
//!
//! The pyramid is built from the depth buffer at the end of a frame and used
//! by the next frame's culling pass (`occluded()` in cull.wgsl), together with
//! the view-projection and camera position it was rendered with. Everything
//! is camera-relative: the only world-space input is how far the camera moved
//! between the two frames.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HizU {
    prev_view_proj: [[f32; 4]; 4], // relative to the previous camera position
    delta: [f32; 4],               // xyz: camera now - camera then, w: 1 = pyramid usable
    size: [f32; 4],                // base width, base height, mip count, near plane
    proj: [f32; 4],                // projection scale x, y (clip.xy = view.xy * scale)
}

pub struct HiZ {
    mips: Vec<wgpu::TextureView>,
    first_bg: wgpu::BindGroup,
    down_bgs: Vec<wgpu::BindGroup>,
    p_first: wgpu::RenderPipeline,
    p_down: wgpu::RenderPipeline,
    bgl_build: wgpu::BindGroupLayout,
    /// Bound as group 2 of the culling pipeline.
    pub bgl_cull: wgpu::BindGroupLayout,
    pub bg_cull: wgpu::BindGroup,
    ubuf: wgpu::Buffer,
    width: u32,
    height: u32,
    msaa: u32,
    prev: Option<(Mat4, Vec3, f32, f32, f32)>,
}

fn pyramid(device: &wgpu::Device, w: u32, h: u32) -> Vec<wgpu::TextureView> {
    let count = 32 - w.max(h).leading_zeros();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hi-z"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let mut v: Vec<wgpu::TextureView> = (0..count).map(|m| tex.create_view(&wgpu::TextureViewDescriptor { base_mip_level: m, mip_level_count: Some(1), ..Default::default() })).collect();
    v.push(tex.create_view(&Default::default())); // last entry: all mips
    v
}

impl HiZ {
    pub fn new(device: &wgpu::Device, depth: &wgpu::TextureView, render_w: u32, render_h: u32, msaa: u32) -> Self {
        let fs = wgpu::ShaderStages::FRAGMENT;
        let tex_entry = |binding: u32, vis: wgpu::ShaderStages, sample_type: wgpu::TextureSampleType, multisampled: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled },
            count: None,
        };
        let unfilterable = wgpu::TextureSampleType::Float { filterable: false };
        let bgl_build = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hi-z build"),
            entries: &[tex_entry(0, fs, wgpu::TextureSampleType::Depth, msaa > 1), tex_entry(1, fs, unfilterable, false)],
        });
        let cs = wgpu::ShaderStages::COMPUTE;
        let bgl_cull = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hi-z cull"),
            entries: &[
                tex_entry(0, cs, unfilterable, false),
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: cs, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let src = include_str!("../shaders/hiz.wgsl")
            .replace("DEPTH_TEX", if msaa > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" })
            .replace("SAMPLES", &msaa.max(1).to_string());
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("hi-z"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl_build)], immediate_size: 0 });
        let pipe = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        };
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("hi-z params"), size: std::mem::size_of::<HizU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let (p_first, p_down) = (pipe("fs_first"), pipe("fs_down"));
        let (mips, first_bg, down_bgs, bg_cull, width, height) = Self::build_targets(device, &bgl_build, &bgl_cull, &ubuf, depth, render_w, render_h);
        HiZ { mips, first_bg, down_bgs, p_first, p_down, bgl_build, bgl_cull, bg_cull, ubuf, width, height, msaa, prev: None }
    }

    #[allow(clippy::type_complexity)]
    fn build_targets(
        device: &wgpu::Device,
        bgl_build: &wgpu::BindGroupLayout,
        bgl_cull: &wgpu::BindGroupLayout,
        ubuf: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        render_w: u32,
        render_h: u32,
    ) -> (Vec<wgpu::TextureView>, wgpu::BindGroup, Vec<wgpu::BindGroup>, wgpu::BindGroup, u32, u32) {
        // base level: largest power of two not above half the render size
        let p2 = |v: u32| (1u32 << (31 - (v / 2).max(2).leading_zeros())).clamp(2, 4096);
        let (w, h) = (p2(render_w), p2(render_h));
        let mips = pyramid(device, w, h);
        let n = mips.len() - 1;
        let bg = |a: &wgpu::TextureView, b: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: bgl_build,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) }],
            })
        };
        // first pass reads the depth buffer (and level 1 only for its size); later passes read level n-1
        let first_bg = bg(depth, &mips[1.min(n - 1)]);
        let down_bgs = (1..n).map(|m| bg(depth, &mips[m - 1])).collect();
        let bg_cull = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hi-z cull"),
            layout: bgl_cull,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&mips[n]) }, wgpu::BindGroupEntry { binding: 1, resource: ubuf.as_entire_binding() }],
        });
        (mips, first_bg, down_bgs, bg_cull, w, h)
    }

    /// Call when the depth buffer was re-created.
    pub fn resize(&mut self, device: &wgpu::Device, depth: &wgpu::TextureView, render_w: u32, render_h: u32) {
        let (mips, first_bg, down_bgs, bg_cull, w, h) = Self::build_targets(device, &self.bgl_build, &self.bgl_cull, &self.ubuf, depth, render_w, render_h);
        self.mips = mips;
        self.first_bg = first_bg;
        self.down_bgs = down_bgs;
        self.bg_cull = bg_cull;
        self.width = w;
        self.height = h;
        self.prev = None;
    }

    /// The pyramid no longer matches what the camera will see (teleport, world edit).
    pub fn invalidate(&mut self) {
        self.prev = None;
    }

    /// The camera-relative frame changed its axes (planet floating origin): `rot` takes the
    /// new axes to the old ones, `prev_cam` is last frame's camera position in the new frame.
    pub fn rebase(&mut self, rot: Mat4, prev_cam: Vec3) {
        if let Some(p) = &mut self.prev {
            p.0 *= rot;
            p.1 = prev_cam;
        }
    }

    pub fn msaa(&self) -> u32 {
        self.msaa
    }

    /// Before culling: publish last frame's pyramid parameters. `enabled` false switches the test off.
    pub fn write_params(&self, queue: &wgpu::Queue, cam_now: Vec3, enabled: bool) {
        let n = (self.mips.len() - 1) as f32;
        let u = match self.prev {
            // a camera cut makes last frame's depth meaningless for this view
            Some((vp, cam, near, sx, sy)) if enabled && cam.distance(cam_now) < 100.0 => {
                let d = cam_now - cam;
                HizU { prev_view_proj: vp.to_cols_array_2d(), delta: [d.x, d.y, d.z, 1.0], size: [self.width as f32, self.height as f32, n, near], proj: [sx, sy, 0.0, 0.0] }
            }
            _ => HizU { prev_view_proj: Mat4::IDENTITY.to_cols_array_2d(), delta: [0.0; 4], size: [self.width as f32, self.height as f32, n, 0.1], proj: [1.0, 1.0, 0.0, 0.0] },
        };
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&u));
    }

    /// After the main pass: reduce this frame's depth into the pyramid and remember its camera.
    /// `view_proj` is camera-relative; `near` is the reverse-Z near plane distance.
    pub fn build(&mut self, enc: &mut wgpu::CommandEncoder, view_proj: Mat4, cam: Vec3, near: f32) {
        let n = self.mips.len() - 1;
        for m in 0..n {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hi-z"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.mips[m], depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(if m == 0 { &self.p_first } else { &self.p_down });
            pass.set_bind_group(0, if m == 0 { &self.first_bg } else { &self.down_bgs[m - 1] }, &[]);
            pass.draw(0..3, 0..1);
        }
        // projection scales: clip.x = view.x * sx, clip.y = view.y * sy (perspective, any orientation)
        let sx = view_proj.row(0).truncate().length();
        let sy = view_proj.row(1).truncate().length();
        self.prev = Some((view_proj, cam, near, sx, sy));
    }
}
