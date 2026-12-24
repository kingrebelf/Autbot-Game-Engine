//! HDR display output (`Settings::hdr_output`, `hdr_peak_nits`, `hdr_paper_white`).
//!
//! wgpu 30 reports, per surface format, the colour spaces the surface can present it in
//! (`SurfaceCapabilities::format_capabilities`), and the display's state through `Surface::display_hdr_info`
//! (on Windows from DXGI, for DX12 and for Vulkan alike: whether the output is in HDR mode, its peak and its SDR white
//! level). The window uses, in this order:
//!   1. `Rgba16Float` + `ExtendedSrgbLinear` (scRGB: what the Windows compositor works in; 1.0 = 80 nits)
//!   2. `Rgb10a2Unorm` + `Bt2100Pq` (HDR10)
//! and SDR otherwise. "auto" also needs the display not to say it is SDR: DX12 offers both colour spaces whether or
//! not Windows HDR is on (`display_hdr_info().coarse.high_dynamic_range` is what tells).
//!
//! The final pass (postfx.wgsl fs_final) makes the SDR picture as always and then, for an HDR surface, continues the
//! tone curve above paper white up to the peak (shaders/hdr.wgsl). Screenshots, the splash and Autbot Studio stay
//! SDR. The CPU twins of the shader's curves below are what the tests check, with the shader itself run on the GPU.

/// How the window's picture is encoded (the `mode` in hdr.wgsl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrMode {
    /// scRGB: Rgba16Float, extended linear sRGB
    ScRgb = 1,
    /// HDR10: Rgb10a2Unorm, BT.2100 PQ
    Pq = 2,
}

impl HdrMode {
    pub fn name(self) -> &'static str {
        match self {
            HdrMode::ScRgb => "scrgb",
            HdrMode::Pq => "hdr10",
        }
    }
    pub fn format(self) -> wgpu::TextureFormat {
        match self {
            HdrMode::ScRgb => wgpu::TextureFormat::Rgba16Float,
            HdrMode::Pq => wgpu::TextureFormat::Rgb10a2Unorm,
        }
    }
    pub fn color_space(self) -> wgpu::SurfaceColorSpace {
        match self {
            HdrMode::ScRgb => wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
            HdrMode::Pq => wgpu::SurfaceColorSpace::Bt2100Pq,
        }
    }
}

/// The HDR encoding the surface offers, best first.
pub fn offered(caps: &[wgpu::SurfaceFormatCapabilities]) -> Option<HdrMode> {
    [HdrMode::ScRgb, HdrMode::Pq].into_iter().find(|m| {
        let want = m.color_space().to_color_spaces().unwrap_or(wgpu::SurfaceColorSpaces::empty());
        caps.iter().any(|c| c.format == m.format() && c.color_spaces.contains(want))
    })
}

/// What the window should present: the setting ("auto" | "on" | "off"), what the surface offers, and whether the
/// display says it is in HDR mode (None: it does not say, as on Vulkan outside Windows; then what the surface offers
/// decides, since drivers there list HDR colour spaces only for HDR outputs).
pub fn choose(setting: &str, offer: Option<HdrMode>, display_hdr: Option<bool>) -> Option<HdrMode> {
    match setting {
        "off" => None,
        "on" => offer,
        _ => offer.filter(|_| display_hdr != Some(false)),
    }
}

/// Peak and paper white (nits) from the settings, 0 meaning what the display reports (else 1000 and 200). The peak is
/// never below paper white.
pub fn levels(peak_setting: f32, paper_setting: f32, info: &wgpu::DisplayHdrInfo) -> (f32, f32) {
    let lum = info.luminance.unwrap_or_default();
    let ok = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.0);
    let paper = if paper_setting > 0.0 { paper_setting } else { ok(lum.sdr_white_nits).unwrap_or(200.0) };
    let peak = if peak_setting > 0.0 { peak_setting } else { ok(lum.max_nits).unwrap_or(1000.0) };
    (peak.max(paper), paper)
}

/// What the final pass and the HUD need: `Globals::hdr` = [mode (0 SDR), headroom (peak / paper), paper nits, 0].
pub fn uniform(mode: Option<HdrMode>, peak: f32, paper: f32) -> [f32; 4] {
    match mode {
        None => [0.0; 4],
        Some(m) => [m as u32 as f32, (peak / paper.max(1.0)).max(1.0), paper.max(1.0), 0.0],
    }
}

/// What get_state reports under `display`: what the window's surface offers, what the display says, what is in use.
#[derive(Clone, Debug, Default)]
pub struct HdrStatus {
    /// there is a window (headless engines have none, and no HDR)
    pub window: bool,
    pub offered: Option<HdrMode>,
    /// the display says it is in HDR mode (Some(false): SDR; None: it does not say)
    pub display_hdr: Option<bool>,
    pub max_nits: Option<f32>,
    pub sdr_white_nits: Option<f32>,
}

impl HdrStatus {
    pub fn from_info(window: bool, offered: Option<HdrMode>, info: &wgpu::DisplayHdrInfo) -> Self {
        let lum = info.luminance.unwrap_or_default();
        HdrStatus { window, offered, display_hdr: info.coarse.and_then(|c| c.high_dynamic_range), max_nits: lum.max_nits, sdr_white_nits: lum.sdr_white_nits }
    }

    /// `in_use`: the window's encoding now and `Globals::hdr` (headroom, paper white).
    pub fn json(&self, setting: &str, in_use: Option<(HdrMode, [f32; 4])>) -> serde_json::Value {
        serde_json::json!({
            "hdr": in_use.map(|(m, _)| m.name()).unwrap_or("off"),
            "hdr_output": setting,
            "window": self.window,
            "surface_offers": self.offered.map(|m| m.name()),
            "display_in_hdr_mode": self.display_hdr,
            "display_peak_nits": self.max_nits,
            "display_sdr_white_nits": self.sdr_white_nits,
            "peak_nits": in_use.map(|(_, u)| u[1] * u[2]),
            "paper_white_nits": in_use.map(|(_, u)| u[2]),
            "note": "screenshots are always SDR; HDR applies to the window only",
        })
    }
}

/// `src` (postfx.wgsl, text.wgsl) with the HDR output functions (shaders/hdr.wgsl) in front.
pub fn with_hdr(src: &str) -> String {
    format!("{}\n{}", include_str!("../shaders/hdr.wgsl"), src)
}

// ---------------------------------------------------------------- CPU twins of shaders/hdr.wgsl

#[cfg_attr(not(test), allow(dead_code))]
pub const KNEE: f32 = 0.6;

/// `hdr_expand` in hdr.wgsl.
#[cfg_attr(not(test), allow(dead_code))]
pub fn expand(y: f32, headroom: f32) -> f32 {
    let h = headroom.max(1.0);
    if y <= KNEE || h <= 1.0 {
        return y;
    }
    let u = ((y - KNEE) / (1.0 - KNEE)).min(1.0);
    let q = (1.0 - KNEE) / (h - KNEE);
    KNEE + (y.min(1.0) - KNEE) / (1.0 - u * (1.0 - q))
}

/// The PQ (SMPTE ST 2084) encoding of `nits`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn pq(nits: f32) -> f32 {
    let (m1, m2, c1, c2, c3) = (0.159_301_76, 78.843_75, 0.835_937_5, 18.851_563, 18.6875);
    let y = (nits / 10000.0).clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// `hdr_from_display` for a grey level `c` (display-encoded, 0..1): the nits it is shown at.
#[cfg_attr(not(test), allow(dead_code))]
pub fn grey_nits(c: f32, headroom: f32, paper: f32) -> f32 {
    expand(c.clamp(0.0, 1.0).powf(2.2), headroom).min(headroom.max(1.0)) * paper
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(list: &[(wgpu::TextureFormat, wgpu::SurfaceColorSpaces)]) -> Vec<wgpu::SurfaceFormatCapabilities> {
        list.iter().map(|&(format, color_spaces)| wgpu::SurfaceFormatCapabilities { format, color_spaces }).collect()
    }

    #[test]
    fn the_surface_decides_what_hdr_is_possible() {
        use wgpu::{SurfaceColorSpaces as S, TextureFormat as F};
        // an SDR surface
        assert_eq!(offered(&caps(&[(F::Bgra8UnormSrgb, S::SRGB), (F::Bgra8Unorm, S::SRGB)])), None);
        // Rgba16Float only in sRGB is not HDR
        assert_eq!(offered(&caps(&[(F::Rgba16Float, S::SRGB)])), None);
        // what DX12 and NVIDIA's Vulkan driver list with Windows HDR on: scRGB is preferred
        let both = caps(&[(F::Bgra8UnormSrgb, S::SRGB), (F::Rgb10a2Unorm, S::SRGB | S::BT2100_PQ), (F::Rgba16Float, S::EXTENDED_SRGB_LINEAR)]);
        assert_eq!(offered(&both), Some(HdrMode::ScRgb));
        assert_eq!(offered(&caps(&[(F::Rgb10a2Unorm, S::BT2100_PQ)])), Some(HdrMode::Pq));
        // auto: on only where the display does not say it is SDR
        assert_eq!(choose("auto", Some(HdrMode::ScRgb), Some(true)), Some(HdrMode::ScRgb));
        assert_eq!(choose("auto", Some(HdrMode::ScRgb), Some(false)), None);
        assert_eq!(choose("auto", Some(HdrMode::Pq), None), Some(HdrMode::Pq));
        assert_eq!(choose("auto", None, Some(true)), None);
        assert_eq!(choose("on", Some(HdrMode::ScRgb), Some(false)), Some(HdrMode::ScRgb));
        assert_eq!(choose("on", None, Some(true)), None);
        assert_eq!(choose("off", Some(HdrMode::ScRgb), Some(true)), None);
    }

    #[test]
    fn levels_fall_back_to_the_display_then_defaults() {
        let none = wgpu::DisplayHdrInfo::default();
        assert_eq!(levels(1000.0, 200.0, &none), (1000.0, 200.0));
        assert_eq!(levels(0.0, 0.0, &none), (1000.0, 200.0));
        let win = wgpu::DisplayHdrInfo {
            luminance: Some(wgpu::DisplayLuminance { max_nits: Some(1499.0), max_full_frame_nits: Some(600.0), min_nits: Some(0.0), sdr_white_nits: Some(240.0) }),
            ..Default::default()
        };
        assert_eq!(levels(0.0, 0.0, &win), (1499.0, 240.0));
        assert_eq!(levels(800.0, 0.0, &win), (800.0, 240.0));
        // the peak never under paper white
        assert_eq!(levels(100.0, 300.0, &none), (300.0, 300.0));
        assert_eq!(uniform(None, 1000.0, 200.0), [0.0; 4]);
        assert_eq!(uniform(Some(HdrMode::Pq), 1000.0, 200.0), [2.0, 5.0, 200.0, 0.0]);
    }

    #[test]
    fn the_curve_keeps_sdr_below_the_knee_and_reaches_the_peak() {
        for h in [1.0f32, 2.0, 5.0, 10.0, 50.0] {
            let mut last = -1.0;
            for i in 0..=1000 {
                let y = i as f32 / 1000.0;
                let v = expand(y, h);
                assert!(v >= last - 1e-6, "monotonic: h {h} y {y}: {v} < {last}");
                assert!(v <= h + 1e-4);
                if y <= KNEE || h == 1.0 {
                    assert_eq!(v, y, "identity below the knee and at headroom 1");
                }
                last = v;
            }
            assert!((expand(1.0, h) - h).abs() < 1e-4, "peak at white: h {h}");
            // slope 1 at the knee: no kink
            let d = (expand(KNEE + 1e-3, h) - expand(KNEE, h)) / 1e-3;
            assert!((d - 1.0).abs() < 0.03, "slope at the knee {d}");
        }
        // 1000 nits peak, 200 paper: black 0, mid grey as SDR, white paper at the peak
        assert_eq!(grey_nits(0.0, 5.0, 200.0), 0.0);
        assert!((grey_nits(0.5, 5.0, 200.0) - 0.5f32.powf(2.2) * 200.0).abs() < 1e-3);
        assert!((grey_nits(1.0, 5.0, 200.0) - 1000.0).abs() < 0.1);
        // PQ reference points: 0, 100 nits ~0.508, 1000 nits ~0.752, 10000 nits 1
        assert!(pq(0.0) < 1e-6);
        assert!((pq(100.0) - 0.5081).abs() < 2e-3);
        assert!((pq(1000.0) - 0.7518).abs() < 2e-3);
        assert!((pq(10000.0) - 1.0).abs() < 1e-5);
    }

    /// text.wgsl with the HDR functions parses and validates (postfx.wgsl is checked in cloudshadow.rs).
    #[test]
    fn hdr_shaders_validate() {
        use wgpu::naga;
        for (name, full) in [("hdr", include_str!("../shaders/hdr.wgsl").to_string()), ("text", with_hdr(include_str!("../shaders/text.wgsl")))] {
            let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            v.validate(&module).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
        }
    }

    fn f16_to_f32(h: u16) -> f32 {
        let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
        let e = ((h >> 10) & 0x1f) as i32;
        let m = (h & 0x3ff) as f32;
        match e {
            0 => s * m * 2f32.powi(-24),
            31 => s * f32::INFINITY,
            _ => s * (1.0 + m / 1024.0) * 2f32.powi(e - 15),
        }
    }

    /// The real shader, run on the GPU: a grey ramp (display-encoded SDR 0..1, 256 steps) rendered through
    /// hdr_from_display into an Rgba16Float target as an HDR window would get it, read back and checked: black at 0,
    /// below the knee exactly the SDR level at paper white, rising monotonically to the peak at white; for scRGB
    /// (1.0 = 80 nits), HDR10 (PQ) and the HUD at paper white. Skips where there is no GPU.
    #[test]
    fn hdr_curve_on_the_gpu() {
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })) else {
            eprintln!("no GPU: hdr_curve_on_the_gpu skipped");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
        let src = with_hdr(
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
                return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
            }
            @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
                let c = vec3f(floor(p.x) / 255.0);
                let row = i32(p.y);
                if (row == 0) { return vec4f(hdr_from_display(c, 1.0, 5.0, 200.0), 1.0); }
                if (row == 1) { return vec4f(hdr_from_display(c, 2.0, 5.0, 200.0), 1.0); }
                if (row == 2) { return vec4f(hdr_ui(c, 1.0, 200.0), 1.0); }
                // a saturated colour near white: luminance-led, so the hue is kept
                return vec4f(hdr_from_display(c * vec3f(1.0, 0.8, 0.5), 1.0, 5.0, 200.0), 1.0);
            }",
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        let fmt = wgpu::TextureFormat::Rgba16Float;
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(fmt.into())] }),
            multiview_mask: None,
            cache: None,
        });
        let (w, h) = (256u32, 4u32);
        let tex = device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: fmt, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let view = tex.create_view(&Default::default());
        let bpr = w * 8;
        let rb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipe);
            pass.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &rb, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit(Some(enc.finish()));
        rb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let data = rb.slice(..).get_mapped_range().expect("map").to_vec();
        let px = |x: u32, y: u32| -> [f32; 3] {
            let o = (y * bpr + x * 8) as usize;
            let c = |k: usize| f32_from(&data[o + 2 * k..o + 2 * k + 2]);
            [c(0), c(1), c(2)]
        };
        fn f32_from(b: &[u8]) -> f32 {
            f16_to_f32(u16::from_le_bytes([b[0], b[1]]))
        }
        let (headroom, paper) = (5.0, 200.0);
        let mut last = -1.0;
        for x in 0..w {
            let c = x as f32 / 255.0;
            let nits = px(x, 0)[1] * 80.0;
            let want = grey_nits(c, headroom, paper);
            // (f16 keeps 11 bits)
            assert!((nits - want).abs() <= want * 2e-3 + 0.05, "scRGB x {x}: {nits} nits, CPU {want}");
            assert!(nits >= last, "monotonic at {x}: {nits} < {last}");
            last = nits;
            // HDR10: the PQ code of the same nits (BT.2020 leaves grey grey)
            let p = px(x, 1)[1];
            assert!((p - pq(want)).abs() < 2e-3, "PQ x {x}: {p} vs {}", pq(want));
            // the HUD: the plain SDR level at paper white, never stretched
            let ui = px(x, 2)[1] * 80.0;
            assert!((ui - c.powf(2.2) * paper).abs() <= 0.15 + ui * 2e-3, "HUD x {x}: {ui}");
        }
        assert_eq!(px(0, 0), [0.0, 0.0, 0.0], "black is black");
        assert!((px(255, 0)[1] * 80.0 - 1000.0).abs() < 2.0, "white reaches the peak: {}", px(255, 0)[1] * 80.0);
        assert!((px(255, 2)[1] * 80.0 - 200.0).abs() < 0.5, "white text at paper white");
        // below the knee, exactly the SDR picture at paper white
        let mid = px(128, 0);
        assert!((mid[0] * 80.0 - (128.0f32 / 255.0).powf(2.2) * 200.0).abs() < 0.1);
        // the coloured ramp keeps its hue (channel ratios) while it brightens
        let o = px(255, 3);
        let lin = [1.0f32, 0.8f32.powf(2.2), 0.5f32.powf(2.2)];
        assert!((o[1] / o[0] - lin[1]).abs() < 0.01 && (o[2] / o[0] - lin[2]).abs() < 0.01, "hue kept: {o:?}");
        assert!(o[0] * 80.0 > 200.0, "and it goes above paper white: {o:?}");
        eprintln!("HDR on the GPU ({}): grey 0.5 -> {:.1} nits, 0.9 -> {:.1}, 0.98 -> {:.1}, 1.0 -> {:.1}; PQ(1.0) = {:.4}", adapter.get_info().name, px(128, 0)[1] * 80.0, px(230, 0)[1] * 80.0, px(250, 0)[1] * 80.0, px(255, 0)[1] * 80.0, px(255, 1)[1]);
    }
}
