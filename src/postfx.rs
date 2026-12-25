//! Post-processing chain and the screen-space feedback targets it owns.
//!
//! Frame order (all single-sample, HDR until the last pass):
//!   scene -> volumetric mist + crepuscular rays (half res) -> composite -> TAA resolve ->
//!   screen-space AO + bounce light (read by NEXT frame's shading) ->
//!   bloom pyramid -> auto exposure -> tonemap / grade / sharpen.
//!
//! History and feedback targets ping-pong on frame parity: frame N writes
//! index `N % 2` and reads index `(N + 1) % 2`.
//!
//! Sizes: the scene, its depth, the mist and the AO / bounce feedback are at the internal resolution
//! (window x `render_scale`). The TAA history, bloom and everything after are at the *resolve* size
//! (`resolve_size`): the window's when the upscaler is "taau" and the scene is smaller than the window,
//! so the TAA pass is a temporal upscaler; otherwise the internal size, stretched by the final pass.

pub const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const DIST: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
pub const MOTION: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// What the motion texture holds where nothing moves by itself (postfx.wgsl fs_taa).
const NO_MOTION: f64 = 8.0;
const BLOOM_MIPS: u32 = 6;

struct Sized {
    /// the internal size (the resolve size is the history's)
    size: (u32, u32),
    hdr: wgpu::TextureView,
    hdr_tex: wgpu::Texture,
    /// The opaque scene copied before the glass pass (Renderer::render), which the glass reads behind itself.
    scene: wgpu::TextureView,
    scene_tex: wgpu::Texture,
    depth: wgpu::TextureView,
    vol: wgpu::TextureView,
    hist: [wgpu::TextureView; 2],
    gi: [wgpu::TextureView; 2],
    gid: [wgpu::TextureView; 2],
    bloom: Vec<wgpu::TextureView>,
    /// where things were on screen in the last frame: of the movers for the TAA pass, of everything for DLSS
    motion: wgpu::TextureView,
    bg_motion: wgpu::BindGroup,
    bg_vol: wgpu::BindGroup,
    bg_vol_apply: wgpu::BindGroup,
    bg_taa: [wgpu::BindGroup; 2],
    bg_gi: [wgpu::BindGroup; 2],
    bg_bloom_first: [wgpu::BindGroup; 2],
    bg_bloom_mip: Vec<wgpu::BindGroup>,
    bg_final: [wgpu::BindGroup; 2],
}

pub struct PostFx {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    dummy: wgpu::TextureView,
    dummy_dist: wgpu::TextureView,
    dummy_depth: wgpu::TextureView,
    exposure: wgpu::TextureView,
    p_vol: wgpu::RenderPipeline,
    p_vol_apply: wgpu::RenderPipeline,
    p_taa: wgpu::RenderPipeline,
    p_motion: wgpu::RenderPipeline,
    p_gi: wgpu::RenderPipeline,
    p_bloom_first: wgpu::RenderPipeline,
    p_bloom_down: wgpu::RenderPipeline,
    p_bloom_up: wgpu::RenderPipeline,
    p_exposure: wgpu::RenderPipeline,
    p_final: wgpu::RenderPipeline,
    /// the final pass for an HDR window's format (hdr.rs), when there is one
    p_final_hdr: Option<wgpu::RenderPipeline>,
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    t: Sized,
    /// Frames rendered since the targets were (re)created.
    pub frame: u32,
}

fn tex(device: &wgpu::Device, label: &str, w: u32, h: u32, mips: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn view(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::TextureView {
    tex(device, label, w, h, 1, format).create_view(&Default::default())
}

impl PostFx {
    /// `module` is postfx.wgsl compiled with the shared prefix; `bgl_globals` is group 0.
    pub fn new(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout, out_format: wgpu::TextureFormat, w: u32, h: u32) -> Self {
        let fs = wgpu::ShaderStages::FRAGMENT;
        let tex_entry = |binding: u32, filterable: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: fs,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("postfx"),
            entries: &[
                tex_entry(0, true),
                tex_entry(1, true),
                tex_entry(2, true),
                tex_entry(3, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("postfx clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let dummy = view(device, "postfx dummy", 1, 1, HDR);
        let dummy_dist = view(device, "postfx dummy dist", 1, 1, DIST);
        let dummy_depth = view(device, "postfx dummy depth", 1, 1, DEPTH);
        let exposure = view(device, "exposure", 1, 1, HDR);

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("postfx"), bind_group_layouts: &[Some(bgl_globals), Some(&bgl)], immediate_size: 0 });
        let pipe = |label: &str, entry: &str, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets }),
                multiview_mask: None,
                cache: None,
            })
        };
        let plain = |format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
        let blended = |format, blend| Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL });
        // scene * transmittance + in-scatter
        let fog_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let p_vol = pipe("vol", "fs_vol", &[plain(HDR)]);
        let p_vol_apply = pipe("vol apply", "fs_vol_apply", &[blended(HDR, fog_blend)]);
        let p_taa = pipe("taa", "fs_taa", &[plain(HDR)]);
        let p_motion = pipe("motion", "fs_motion", &[plain(MOTION)]);
        let p_gi = pipe("ssgi", "fs_gi", &[plain(HDR), plain(DIST)]);
        let p_bloom_first = pipe("bloom first", "fs_bloom_first", &[plain(HDR)]);
        let p_bloom_down = pipe("bloom down", "fs_bloom_down", &[plain(HDR)]);
        let p_bloom_up = pipe("bloom up", "fs_bloom_up", &[blended(HDR, wgpu::BlendState::ALPHA_BLENDING)]);
        let p_exposure = pipe("exposure", "fs_exposure", &[blended(HDR, wgpu::BlendState::ALPHA_BLENDING)]);
        let p_final = pipe("final", "fs_final", &[plain(out_format)]);

        let t = Self::make_sized(device, &bgl, &sampler, &dummy, &dummy_dist, &dummy_depth, &exposure, (w, h), (w, h));
        PostFx { bgl, sampler, dummy, dummy_dist, dummy_depth, exposure, p_vol, p_vol_apply, p_taa, p_motion, p_gi, p_bloom_first, p_bloom_down, p_bloom_up, p_exposure, p_final, p_final_hdr: None, module: module.clone(), layout: layout.clone(), t, frame: 0 }
    }

    /// The final pass for an HDR window of `format` (None: no HDR window).
    pub fn set_hdr_format(&mut self, device: &wgpu::Device, format: Option<wgpu::TextureFormat>) {
        self.p_final_hdr = format.map(|f| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("final hdr"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &self.module, entry_point: Some("fs_final"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: f, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn make_sized(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        dummy: &wgpu::TextureView,
        dummy_dist: &wgpu::TextureView,
        dummy_depth: &wgpu::TextureView,
        exposure: &wgpu::TextureView,
        size: (u32, u32),
        resolve: (u32, u32),
    ) -> Sized {
        let (w, h) = size;
        let (ow, oh) = resolve;
        let hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let hdr = hdr_tex.create_view(&Default::default());
        let scene_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene behind the glass"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let scene = scene_tex.create_view(&Default::default());
        let depth = view(device, "depth", w, h, DEPTH);
        let vol = view(device, "vol", w.div_ceil(2), h.div_ceil(2), HDR);
        // (the history can also be written by an external upscaler as a storage image: DLSS, dlss.rs)
        let hist_view = |label: &str| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: ow.max(1), height: oh.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let hist = [hist_view("history 0"), hist_view("history 1")];
        let gi = [view(device, "gi 0", w, h, HDR), view(device, "gi 1", w, h, HDR)];
        let gid = [view(device, "gi dist 0", w, h, DIST), view(device, "gi dist 1", w, h, DIST)];
        let bloom_tex = tex(device, "bloom", ow.div_ceil(2), oh.div_ceil(2), BLOOM_MIPS, HDR);
        let bloom: Vec<wgpu::TextureView> = (0..BLOOM_MIPS)
            .map(|m| bloom_tex.create_view(&wgpu::TextureViewDescriptor { base_mip_level: m, mip_level_count: Some(1), ..Default::default() }))
            .collect();
        let bg = |label: &str, a: &wgpu::TextureView, b: &wgpu::TextureView, c: &wgpu::TextureView, d: &wgpu::TextureView, z: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(c) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(d) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(z) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        // (the vol pass reads the scene and the exposure for the crepuscular rays)
        let bg_vol = bg("vol", &hdr, dummy, exposure, dummy_dist, &depth);
        let bg_vol_apply = bg("vol apply", &vol, dummy, dummy, dummy_dist, dummy_depth);
        let motion = view(device, "motion", w, h, MOTION);
        let bg_motion = bg("motion", dummy, dummy, dummy, dummy_dist, &depth);
        let bg_taa = [0, 1].map(|p: usize| bg("taa", &hdr, &hist[1 - p], &motion, dummy_dist, &depth));
        let bg_gi = [0, 1].map(|p: usize| bg("ssgi", &hist[p], &gi[1 - p], dummy, &gid[1 - p], &depth));
        let bg_bloom_first = [0, 1].map(|p: usize| bg("bloom first", &hist[p], dummy, dummy, dummy_dist, dummy_depth));
        let bg_bloom_mip = bloom.iter().map(|m| bg("bloom mip", m, dummy, dummy, dummy_dist, dummy_depth)).collect();
        let bg_final = [0, 1].map(|p: usize| bg("final", &hist[p], &bloom[0], exposure, dummy_dist, &depth));
        Sized { size, hdr, hdr_tex, scene, scene_tex, depth, vol, hist, gi, gid, bloom, motion, bg_motion, bg_vol, bg_vol_apply, bg_taa, bg_gi, bg_bloom_first, bg_bloom_mip, bg_final }
    }

    /// `size`: the internal resolution; `resolve`: the size of the TAA history and what follows (`resolve_size`).
    pub fn resize(&mut self, device: &wgpu::Device, size: (u32, u32), resolve: (u32, u32)) {
        self.t = Self::make_sized(device, &self.bgl, &self.sampler, &self.dummy, &self.dummy_dist, &self.dummy_depth, &self.exposure, size, resolve);
        self.frame = 0;
    }

    /// The internal (scene) resolution.
    pub fn size(&self) -> (u32, u32) {
        self.t.size
    }

    /// This frame's history target (written by the TAA pass, or by an external upscaler instead).
    pub fn history_target(&self) -> &wgpu::TextureView {
        &self.t.hist[self.parity()]
    }

    /// Motion vectors (`run_motion`, `clear_motion`, movers.rs).
    pub fn motion(&self) -> &wgpu::TextureView {
        &self.t.motion
    }

    /// A pass over the motion texture. `keep`: over what is there, else where nothing is drawn stays NO_MOTION.
    pub fn motion_pass<'a>(&self, enc: &'a mut wgpu::CommandEncoder, keep: bool) -> wgpu::RenderPass<'a> {
        let none = wgpu::Color { r: NO_MOTION, g: NO_MOTION, b: 0.0, a: 0.0 };
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.t.motion, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(none) }, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// Write the camera's motion for every pixel (for DLSS).
    pub fn run_motion(&mut self, enc: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup) {
        Self::fullscreen(enc, globals, "motion", &self.p_motion, &self.t.bg_motion, &[&self.t.motion], true);
    }

    pub fn hdr(&self) -> &wgpu::TextureView {
        &self.t.hdr
    }

    pub fn depth(&self) -> &wgpu::TextureView {
        &self.t.depth
    }

    /// Feedback pair (bounce light + AO, view distance) written on frames of the given parity.
    pub fn feedback(&self, parity: usize) -> (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView) {
        (&self.t.gi[parity], &self.t.gid[parity], &self.t.hist[parity])
    }

    /// The feedback of the given parity with this frame's opaque scene (copy_scene) in place of last frame's
    /// picture: what the glass pass binds (entity.wgsl fs_glass reads it as fb_color).
    pub fn glass_feedback(&self, parity: usize) -> (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView) {
        (&self.t.gi[parity], &self.t.gid[parity], &self.t.scene)
    }

    /// Copy the scene drawn so far (the opaque pass) for the glass to see through.
    pub fn copy_scene(&self, enc: &mut wgpu::CommandEncoder) {
        let size = self.t.hdr_tex.size();
        enc.copy_texture_to_texture(self.t.hdr_tex.as_image_copy(), self.t.scene_tex.as_image_copy(), size);
    }

    /// Views bound where no feedback is available (shadow and compute passes).
    pub fn dummy_feedback(&self) -> (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView) {
        (&self.dummy, &self.dummy_dist, &self.dummy)
    }

    /// Index written this frame.
    pub fn parity(&self) -> usize {
        (self.frame % 2) as usize
    }

    fn pass<'a>(enc: &'a mut wgpu::CommandEncoder, label: &str, targets: &[&wgpu::TextureView], clear: bool) -> wgpu::RenderPass<'a> {
        let atts: Vec<Option<wgpu::RenderPassColorAttachment>> = targets
            .iter()
            .map(|v| {
                Some(wgpu::RenderPassColorAttachment {
                    view: v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
                })
            })
            .collect();
        enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(label), color_attachments: &atts, depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None })
    }

    fn fullscreen(enc: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup, label: &str, pipeline: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, targets: &[&wgpu::TextureView], clear: bool) {
        let mut pass = Self::pass(enc, label, targets, clear);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The passes before the temporal resolve: mist and crepuscular rays over the scene.
    pub fn run_pre(&mut self, enc: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup) {
        let t = &self.t;
        Self::fullscreen(enc, globals, "vol", &self.p_vol, &t.bg_vol, &[&t.vol], true);
        Self::fullscreen(enc, globals, "vol apply", &self.p_vol_apply, &t.bg_vol_apply, &[&t.hdr], false);
    }

    /// The temporal resolve (unless `taa` is false: an external upscaler has written `history_target`), then
    /// AO / bounce feedback, bloom and exposure.
    pub fn run_post(&mut self, enc: &mut wgpu::CommandEncoder, globals: &wgpu::BindGroup, taa: bool) {
        let p = self.parity();
        let t = &self.t;
        let mut fullscreen = |label: &str, pipeline: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, targets: &[&wgpu::TextureView], clear: bool| {
            Self::fullscreen(enc, globals, label, pipeline, bg, targets, clear);
        };
        if taa {
            fullscreen("taa", &self.p_taa, &t.bg_taa[p], &[&t.hist[p]], true);
        }
        fullscreen("ssgi", &self.p_gi, &t.bg_gi[p], &[&t.gi[p], &t.gid[p]], true);
        fullscreen("bloom first", &self.p_bloom_first, &t.bg_bloom_first[p], &[&t.bloom[0]], true);
        let n = t.bloom.len();
        for m in 1..n {
            fullscreen("bloom down", &self.p_bloom_down, &t.bg_bloom_mip[m - 1], &[&t.bloom[m]], true);
        }
        // meter before the pyramid is blended back up; the smallest mip is never written again
        fullscreen("exposure", &self.p_exposure, &t.bg_bloom_mip[n - 1], &[&self.exposure], false);
        for m in (0..n - 1).rev() {
            fullscreen("bloom up", &self.p_bloom_up, &t.bg_bloom_mip[m + 1], &[&t.bloom[m]], false);
        }
    }

    /// Draw the tonemapped image into an already-open output pass.
    /// `hdr`: into the HDR window (set_hdr_format), else the SDR output format.
    pub fn draw_final(&self, pass: &mut wgpu::RenderPass, globals: &wgpu::BindGroup, hdr: bool) {
        pass.set_pipeline(if hdr { self.p_final_hdr.as_ref().unwrap_or(&self.p_final) } else { &self.p_final });
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, &self.t.bg_final[self.parity()], &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn end_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1).max(1);
    }
}

/// Size of the TAA history for a frame rendered at `internal` and shown at `output`: with the temporal upscaler
/// (`taau`) the larger of the two on each axis, so a frame rendered smaller is resolved at the window's
/// resolution (and a supersampled one keeps its detail until the final pass shrinks it); else the internal size.
pub fn resolve_size(internal: (u32, u32), output: (u32, u32), taau: bool) -> (u32, u32) {
    if taau { (internal.0.max(output.0), internal.1.max(output.1)) } else { internal }
}

/// How many frames the sub-pixel jitter takes to come round. Upscaling needs more phases so that every
/// output pixel is hit squarely now and then: about 8 per output pixel covered by an input pixel
/// (8 / scale^2), at least the 16 of plain TAA, at most 64.
pub fn jitter_phases(render_scale: f32) -> u32 {
    if !(render_scale > 0.0) || render_scale >= 1.0 {
        return 16;
    }
    ((8.0 / (render_scale * render_scale)).ceil() as u32).clamp(16, 64)
}

/// Element `i` of the Halton low-discrepancy sequence in base `b` (0..1; element 0 is 0).
pub fn halton(mut i: u32, b: u32) -> f32 {
    let (mut f, mut r) = (1.0f32, 0.0f32);
    while i > 0 {
        f /= b as f32;
        r += f * (i % b) as f32;
        i /= b;
    }
    r
}

/// The sub-pixel jitter of frame `frame` in normalized device coordinates for a `w` x `h` render: within
/// half a pixel of the centre on each axis, Halton (2, 3) over `phases` frames.
pub fn jitter_ndc(frame: u32, phases: u32, w: u32, h: u32) -> [f32; 2] {
    let n = frame % phases.max(1) + 1;
    [(halton(n, 2) - 0.5) * 2.0 / w.max(1) as f32, (halton(n, 3) - 0.5) * 2.0 / h.max(1) as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_size_follows_the_upscaler() {
        assert_eq!(resolve_size((960, 540), (1920, 1080), true), (1920, 1080));
        assert_eq!(resolve_size((960, 540), (1920, 1080), false), (960, 540));
        // supersampling keeps the larger internal size until the final pass
        assert_eq!(resolve_size((3840, 2160), (1920, 1080), true), (3840, 2160));
        assert_eq!(resolve_size((1920, 1080), (1920, 1080), true), (1920, 1080));
    }

    #[test]
    fn jitter_phases_grow_as_the_scale_falls() {
        assert_eq!(jitter_phases(1.0), 16);
        assert_eq!(jitter_phases(2.0), 16);
        assert_eq!(jitter_phases(0.75), 16);
        assert_eq!(jitter_phases(0.67), 18);
        assert_eq!(jitter_phases(0.5), 32);
        assert_eq!(jitter_phases(0.33), 64);
        assert_eq!(jitter_phases(0.25), 64);
        assert_eq!(jitter_phases(f32::NAN), 16);
    }

    #[test]
    fn halton_is_the_radical_inverse() {
        assert_eq!(halton(0, 2), 0.0);
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        assert_eq!(halton(3, 2), 0.75);
        assert!((halton(1, 3) - 1.0 / 3.0).abs() < 1e-6);
        assert!((halton(5, 3) - 7.0 / 9.0).abs() < 1e-6);
    }

    #[test]
    fn jitter_stays_within_half_a_pixel_and_covers_the_pixel() {
        let (w, h) = (960u32, 540u32);
        for phases in [16u32, 32, 64] {
            let mut cells = std::collections::HashSet::new();
            let mut mean = [0.0f64; 2];
            for f in 0..phases {
                let j = jitter_ndc(f, phases, w, h);
                // in pixels
                let (px, py) = (j[0] * w as f32 / 2.0, j[1] * h as f32 / 2.0);
                assert!(px.abs() <= 0.5 && py.abs() <= 0.5, "{px} {py}");
                mean[0] += px as f64 / phases as f64;
                mean[1] += py as f64 / phases as f64;
                // which quarter of a 4 x 4 sub-pixel grid it falls in
                cells.insert((((px + 0.5) * 4.0) as i32, ((py + 0.5) * 4.0) as i32));
            }
            // centred on the pixel, and spread over it
            assert!(mean[0].abs() < 0.05 && mean[1].abs() < 0.05, "{mean:?}");
            assert!(cells.len() >= 12, "phases {phases}: {} of 16 sub-cells", cells.len());
            // the cycle repeats
            assert_eq!(jitter_ndc(3, phases, w, h), jitter_ndc(3 + phases, phases, w, h));
        }
    }
}
