//! Per-frame inputs for GPU vegetation culling and LOD selection
//! (`shaders/cull.wgsl`). Everything is expressed in camera-relative space and
//! in projected size (pixels or shadow texels), so it does not depend on the
//! shape of the world or on a particular set of meshes.

use crate::settings::Settings;
use crate::shadows::{CasterCull, ShadowPlan};

/// Pixel angle (radians per pixel) that the `lod0/lod1/lod2` distances are
/// authored for: 2560x1440 at 70 degrees vertical field of view.
pub const REF_PIXEL_ANGLE: f32 = 9.724_6e-4;

#[derive(Clone, Copy)]
pub struct ViewCull {
    /// Metres per pixel at one metre distance (perspective views), else 0.
    pub mpp_per_metre: f32,
    /// Metres per pixel/texel everywhere (orthographic views), else 0.
    pub mpp_const: f32,
    /// Skip instances smaller than this many pixels/texels across.
    pub min_pixels: f32,
    /// False = this view is not drawn this frame (throttled shadow cascade).
    pub active: bool,
}

#[derive(Clone, Copy)]
pub struct CullFrame {
    /// View 0 is the main camera, 1..=4 the shadow cascades.
    pub views: [ViewCull; 5],
    /// Random spread of the LOD switch distance per instance (fraction), so
    /// LOD changes do not sweep through the forest as one visible ring.
    pub lod_jitter: f32,
    /// Hi-Z occlusion test on/off (needs a valid depth pyramid).
    pub occlusion: bool,
    /// Trees smaller than this many pixels are thinned out (survivors grow to
    /// keep the covered area); 0 = off.
    pub thin_pixels: f32,
    /// Never thin below this fraction of the instances.
    pub thin_min_keep: f32,
    /// Number of nearest vegetation LODs that get a depth pre-pass (0 = none).
    pub prepass_lods: u32,
    /// Entities within this many metres are drawn to depth first (0 = none).
    pub ent_depth_first: f32,
    /// Draw the ground from the kept vertices (Renderer::vc_slots), see the ground cache in terrain.wgsl.
    pub ground_cache: bool,
    /// Draw entities through GPU cluster culling (meshlets.rs).
    pub meshlets: bool,
    /// Which shadow casters can be left out of the cascades.
    pub casters: CasterCull,
}

impl CullFrame {
    pub fn new(s: &Settings, shadows: &ShadowPlan, casters: CasterCull) -> Self {
        let mut views = [ViewCull { mpp_per_metre: 0.0, mpp_const: 0.0, min_pixels: 0.0, active: true }; 5];
        // the renderer fills in the main view's pixel size (it knows the render scale)
        for c in 0..4 {
            // the last cascade only ever shows up small on screen
            let bias = (s.shadow_lod_bias * if c == 3 { s.shadow_far_lod_bias } else { 1.0 }).max(0.05);
            views[c + 1] = ViewCull { mpp_per_metre: 0.0, mpp_const: shadows.texel[c] * bias, min_pixels: s.shadow_min_texels / bias, active: shadows.render[c] };
        }
        CullFrame { views, lod_jitter: s.lod_jitter, occlusion: s.occlusion_culling, thin_pixels: s.tree_thin_pixels, thin_min_keep: s.tree_thin_min_keep, prepass_lods: s.depth_prepass_lods.min(4), ent_depth_first: s.entity_depth_first, ground_cache: s.ground_cache, meshlets: s.meshlets, casters: if s.shadow_caster_culling { casters } else { CasterCull::OFF } }
    }
}
