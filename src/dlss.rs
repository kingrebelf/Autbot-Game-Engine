//! NVIDIA DLSS Super Resolution, through the `dlss_wgpu` crate (the one Bevy uses), behind the cargo feature
//! `dlss`. Without the feature (the default: CI, macOS, other GPUs) this module is a stub that says DLSS is not
//! available, and `upscaler = "dlss"` falls back to the built-in temporal upscaler (TAAU, postfx.rs).
//!
//! With the feature:
//! - the wgpu instance and device are made by `dlss_wgpu` so that they carry the Vulkan extensions NGX needs
//!   (Vulkan only: `dlss_wgpu` has no DirectX 12 path; setting WGPU_BACKEND to something else, or
//!   AUTBOT_DLSS=0, skips it and the engine starts as usual);
//! - the SDK is opened once; a Super Resolution context is made per output size and quality mode (the quality
//!   mode follows `render_scale`: 1 = DLAA, 0.67 = Quality, 0.58 = Balanced, 0.5 = Performance, 0.33 = Ultra
//!   Performance), and the scene is rendered at the context's render resolution;
//! - each frame it gets the HDR scene colour (before tone mapping), the reverse-Z depth, camera motion vectors
//!   (postfx.wgsl `fs_motion`) and the jitter, and writes the TAA history target at the window's size, after
//!   which bloom, exposure and tone mapping run as usual.
//!
//! Building: see docs/RENDERING.md#dlss (DLSS SDK v310.9.1 for dlss_wgpu 6, `DLSS_SDK`, `VULKAN_SDK`, clang;
//! ship `nvngx_dlss.dll` beside the executable).

/// What DLSS can do on this machine, for get_state and the docs.
pub fn status() -> &'static str {
    imp::status()
}

pub use imp::*;

#[cfg(feature = "dlss")]
mod imp {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex};

    use dlss_wgpu::super_resolution::{DlssSuperResolution, DlssSuperResolutionExposure, DlssSuperResolutionRenderParameters};
    use dlss_wgpu::{DlssFeatureFlags, DlssPerfQualityMode, DlssSdk, FeatureSupport};

    /// Autbot's NGX project id (any fixed UUID identifies a custom engine to NGX).
    const PROJECT_ID: &str = "6f1c2a4e-9b7d-4c35-8e21-5a0d3f7b9c42";

    /// 0 = not tried, 1 = DLSS instance made and Super Resolution supported, 2 = instance made, not supported,
    /// 3 = skipped (other backend, AUTBOT_DLSS=0, or the instance could not be made)
    static STATE: AtomicU8 = AtomicU8::new(0);

    fn project_id() -> uuid::Uuid {
        uuid::Uuid::parse_str(PROJECT_ID).expect("project id")
    }

    pub(super) fn status() -> &'static str {
        match STATE.load(Ordering::Relaxed) {
            1 => "available (DLSS Super Resolution, Vulkan)",
            2 => "built in, but this GPU or driver does not support DLSS Super Resolution",
            3 => "built in, but not used (not on Vulkan, or AUTBOT_DLSS=0)",
            _ => "built in, not initialised",
        }
    }

    /// A wgpu instance with the extensions DLSS needs, or None to make an ordinary one.
    pub fn new_instance(desc: &wgpu::InstanceDescriptor) -> Option<wgpu::Instance> {
        let off = std::env::var("AUTBOT_DLSS").is_ok_and(|v| v == "0");
        let other_backend = std::env::var("WGPU_BACKEND").is_ok_and(|v| !v.to_ascii_lowercase().contains("vulkan"));
        if off || other_backend {
            STATE.store(3, Ordering::Relaxed);
            return None;
        }
        let mut fs = FeatureSupport { super_resolution_supported: true, ray_reconstruction_supported: true };
        match dlss_wgpu::create_instance(project_id(), desc, &mut fs) {
            Ok(i) => {
                STATE.store(if fs.super_resolution_supported { 1 } else { 2 }, Ordering::Relaxed);
                Some(i)
            }
            Err(e) => {
                log::warn!("DLSS: could not make a Vulkan instance for it ({e}); starting without DLSS");
                STATE.store(3, Ordering::Relaxed);
                None
            }
        }
    }

    /// The device, through dlss_wgpu when the instance was made by `new_instance` (None: make it as usual).
    pub fn request_device(adapter: &wgpu::Adapter, desc: &wgpu::DeviceDescriptor, limits: wgpu::Limits) -> Option<Result<(wgpu::Device, wgpu::Queue), String>> {
        if STATE.load(Ordering::Relaxed) == 3 || STATE.load(Ordering::Relaxed) == 0 || adapter.get_info().backend != wgpu::Backend::Vulkan {
            return None;
        }
        let mut fs = FeatureSupport { super_resolution_supported: true, ray_reconstruction_supported: true };
        let r = dlss_wgpu::request_device(project_id(), adapter, desc, &mut fs, Some(limits)).map_err(|e| e.to_string());
        if r.is_ok() && !fs.super_resolution_supported {
            STATE.store(2, Ordering::Relaxed);
        }
        Some(r)
    }

    /// The DLSS SDK and its Super Resolution context for the current output size and quality.
    pub struct Dlss {
        sdk: Arc<Mutex<DlssSdk>>,
        adapter: wgpu::Adapter,
        ctx: Option<DlssSuperResolution>,
        key: ((u32, u32), DlssPerfQualityMode),
    }

    impl Dlss {
        /// Open the SDK, where DLSS Super Resolution is supported.
        pub fn new(device: &wgpu::Device, adapter: &wgpu::Adapter) -> Option<Self> {
            if STATE.load(Ordering::Relaxed) != 1 {
                return None;
            }
            match DlssSdk::new(project_id(), device.clone()) {
                Ok(sdk) => {
                    log::info!("DLSS Super Resolution: available");
                    Some(Dlss { sdk, adapter: adapter.clone(), ctx: None, key: ((0, 0), DlssPerfQualityMode::Auto) })
                }
                Err(e) => {
                    log::warn!("DLSS: the SDK did not start ({e:?}); the temporal upscaler stands in");
                    STATE.store(2, Ordering::Relaxed);
                    None
                }
            }
        }

        /// Make (or keep) the context for this output size and render scale. Returns the render resolution.
        pub fn configure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, out: (u32, u32), render_scale: f32) -> Result<(u32, u32), String> {
            let mode = match super::quality_mode(render_scale) {
                "dlaa" => DlssPerfQualityMode::Dlaa,
                "quality" => DlssPerfQualityMode::Quality,
                "balanced" => DlssPerfQualityMode::Balanced,
                "performance" => DlssPerfQualityMode::Performance,
                _ => DlssPerfQualityMode::UltraPerformance,
            };
            if self.ctx.is_none() || self.key != (out, mode) {
                // (drop the old context first: its destructor waits for the GPU)
                self.ctx = None;
                let flags = DlssFeatureFlags::LowResolutionMotionVectors | DlssFeatureFlags::InvertedDepth | DlssFeatureFlags::HighDynamicRange | DlssFeatureFlags::AutoExposure;
                let ctx = DlssSuperResolution::new([out.0, out.1], mode, flags, Arc::clone(&self.sdk), device, queue).map_err(|e| format!("{e:?}"))?;
                self.ctx = Some(ctx);
                self.key = (out, mode);
            }
            let r = self.ctx.as_ref().map(|c| c.render_resolution()).unwrap_or([out.0, out.1]);
            Ok((r[0].max(16), r[1].max(16)))
        }

        /// Encode DLSS for this frame. The returned command buffer must be submitted right after `enc` is
        /// finished, in the same submit (dlss_wgpu's rule).
        #[allow(clippy::too_many_arguments)]
        pub fn render(
            &mut self,
            enc: &mut wgpu::CommandEncoder,
            color: &wgpu::TextureView,
            depth: &wgpu::TextureView,
            motion: &wgpu::TextureView,
            output: &wgpu::TextureView,
            render_size: (u32, u32),
            jitter_px: [f32; 2],
            reset: bool,
        ) -> Result<wgpu::CommandBuffer, String> {
            let ctx = self.ctx.as_mut().ok_or("DLSS is not configured")?;
            let params = DlssSuperResolutionRenderParameters {
                color,
                depth,
                motion_vectors: motion,
                exposure: DlssSuperResolutionExposure::Automatic,
                bias: None,
                dlss_output: output,
                reset,
                jitter_offset: jitter_px,
                partial_texture_size: Some([render_size.0, render_size.1]),
                motion_vector_scale: Some([-(render_size.0 as f32), -(render_size.1 as f32)]),
            };
            ctx.render(params, enc, &self.adapter).map_err(|e| format!("{e:?}"))
        }
    }
}

#[cfg(not(feature = "dlss"))]
mod imp {
    pub(super) fn status() -> &'static str {
        "not built in (build with --features dlss on Windows or Linux, see docs/RENDERING.md#dlss)"
    }

    /// Without the `dlss` feature there is never a DLSS instance.
    pub fn new_instance(_desc: &wgpu::InstanceDescriptor) -> Option<wgpu::Instance> {
        None
    }

    /// Without the `dlss` feature the device is always made as usual.
    pub fn request_device(_adapter: &wgpu::Adapter, _desc: &wgpu::DeviceDescriptor, _limits: wgpu::Limits) -> Option<Result<(wgpu::Device, wgpu::Queue), String>> {
        None
    }

    /// Stand-in: never made.
    pub struct Dlss;

    impl Dlss {
        pub fn new(_device: &wgpu::Device, _adapter: &wgpu::Adapter) -> Option<Self> {
            None
        }

        pub fn configure(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, out: (u32, u32), _render_scale: f32) -> Result<(u32, u32), String> {
            Ok(out)
        }

        #[allow(clippy::too_many_arguments)]
        pub fn render(
            &mut self,
            _enc: &mut wgpu::CommandEncoder,
            _color: &wgpu::TextureView,
            _depth: &wgpu::TextureView,
            _motion: &wgpu::TextureView,
            _output: &wgpu::TextureView,
            _render_size: (u32, u32),
            _jitter_px: [f32; 2],
            _reset: bool,
        ) -> Result<wgpu::CommandBuffer, String> {
            Err("DLSS is not built in".into())
        }
    }
}

/// The DLSS quality mode for a render scale (the nearest of NVIDIA's ratios, from above).
#[cfg_attr(not(feature = "dlss"), allow(dead_code))]
pub fn quality_mode(render_scale: f32) -> &'static str {
    if !(render_scale > 0.0) || render_scale >= 0.9 {
        "dlaa"
    } else if render_scale >= 0.62 {
        "quality"
    } else if render_scale >= 0.54 {
        "balanced"
    } else if render_scale >= 0.42 {
        "performance"
    } else {
        "ultra_performance"
    }
}

/// The jitter DLSS is told about, in render pixels (+x right, +y down): how far the scene was shifted on
/// screen, from the NDC offset added to the projection (+y up). Matches Bevy's use of dlss_wgpu.
pub fn jitter_pixels(ndc: [f32; 2], render_size: (u32, u32)) -> [f32; 2] {
    [ndc[0] * render_size.0 as f32 * 0.5, -ndc[1] * render_size.1 as f32 * 0.5]
}

#[cfg(test)]
mod tests {
    #[test]
    fn quality_modes_follow_the_render_scale() {
        assert_eq!(super::quality_mode(1.0), "dlaa");
        assert_eq!(super::quality_mode(0.67), "quality");
        assert_eq!(super::quality_mode(0.58), "balanced");
        assert_eq!(super::quality_mode(0.5), "performance");
        assert_eq!(super::quality_mode(0.33), "ultra_performance");
        assert_eq!(super::quality_mode(f32::NAN), "dlaa");
        // every named render scale lands on the mode of the same name
        for (name, s) in crate::settings::RENDER_SCALE_PRESETS {
            let m = super::quality_mode(*s);
            match *name {
                "native" | "ultra_quality" => assert!(m == "dlaa" || m == "quality", "{name} {m}"),
                n => assert_eq!(m, n),
            }
        }
    }

    #[test]
    fn jitter_in_pixels_points_down_the_screen() {
        // half a pixel right and up in NDC terms of a 100 x 50 frame
        let j = super::jitter_pixels([1.0 / 100.0, 1.0 / 50.0], (100, 50));
        assert!((j[0] - 0.5).abs() < 1e-6 && (j[1] + 0.5).abs() < 1e-6, "{j:?}");
        // the same convention as the shader's taa_jitter_px (postfx.wgsl)
        let jn = crate::postfx::jitter_ndc(5, 16, 960, 540);
        let p = super::jitter_pixels(jn, (960, 540));
        assert!(p[0].abs() <= 0.5 && p[1].abs() <= 0.5);
    }
}
