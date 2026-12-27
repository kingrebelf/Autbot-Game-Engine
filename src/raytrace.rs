//! Hardware ray tracing (wgpu ray queries, Vulkan or DirectX 12).
//!
//! Two top-level acceleration structures (TLAS) hold what casts shadows and bounces light, one for the plants and one
//! for everything else:
//!
//! - **terrain**: one bottom-level structure (BLAS) per place of the ground cache (`vc_bake` in terrain.wgsl), built
//!   straight from the kept vertices whenever a place is baked, so the rays meet exactly the ground that is drawn;
//! - **plants**: one BLAS per vegetation archetype (its finest mesh), instanced for every plant of the tiles within
//!   `rt_distance` of the camera. Bark, rock and caps are opaque; the leaf cards are a second, non-opaque geometry
//!   that the shaders test against the leaf texture (rt.wgsl `rt_leaf_alpha`);
//! - **entities**: one BLAS per entity mesh, rebuilt when an animated or soft-body mesh writes new vertices. GPU-skinned
//!   characters (src/skin.rs) are rebuilt in the frame encoder right after the skinning dispatch that posed them,
//!   before the TLAS build, so their shadows follow the pose; moving meshes use fast-build BLASes and share a
//!   per-frame vertex budget (`DYNAMIC_BLAS_VERTICES`).
//!
//! Both live in the render frame of the frame the plants were last laid in, shifted by the camera's move since
//! (`Globals::rt_off`). The plants' TLAS is only laid and built again when tiles in reach stream in or out (or the
//! camera has moved RELAY_DIST); the main one whenever a terrain or entity BLAS was built or an instance moved.
//! They are kept apart because wgpu walks every instance of a TLAS on the CPU each time it is built (and the plants
//! are ~95% of them), while the ground cache rebuilds some terrain BLASes nearly every frame in flight. The shaders
//! (rt.wgsl) trace the main TLAS, then the plants' within what is left of the ray.

use crate::forest::{Instance, TileXf};
use crate::treegen::{Archetype, Vertex, MAT_BARK, MAT_CAP, MAT_LEAF, MAT_SOLID, MAT_TRIPLANAR};
use glam::{Mat3, Mat4, Vec3};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::HashSet;
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// What an instance is, in bits 22-23 of its custom data (rt.wgsl).
pub const KIND_PLANT: u32 = 0;
pub const KIND_TERRAIN: u32 = 1;
pub const KIND_ENTITY: u32 = 2;
/// Instance masks (rt.wgsl RT_MASK_*).
pub const MASK_TERRAIN: u8 = 1;
pub const MASK_PLANT: u8 = 2;
pub const MASK_ENTITY: u8 = 4;
/// Most instances in the TLAS.
pub const MAX_INSTANCES: u32 = 262_144;
/// Most entity instances in the TLAS (the largest on screen are kept, see renderer.rs): leaves room for the plants
/// and terrain however dense a city is.
pub const RT_ENTITY_BUDGET: usize = 65_536;
/// Most leaf triangles over all archetypes (22 bits of custom data).
const MAX_LEAF_TRIS: usize = 1 << 22;
/// Terrain nodes further than this are left out.
pub const TERRAIN_REACH: f32 = 40_000.0;
/// Lay the plants again after the camera has moved this far (keeps the TLAS frame near the camera).
const RELAY_DIST: f32 = 400.0;

/// The features a device needs for ray queries, if this adapter has them and they are not turned off
/// (`AUTBOT_RAYTRACING=0`).
pub fn device_features(adapter: &wgpu::Adapter) -> Option<wgpu::Features> {
    if std::env::var("AUTBOT_RAYTRACING").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off")) {
        return None;
    }
    if !adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
        return None;
    }
    let l = adapter.limits();
    if l.max_tlas_instance_count < 1024 || l.max_acceleration_structures_per_shader_stage < 2 {
        return None;
    }
    // (the corners of the triangle a ray hit, where the GPU can return them: see Code::Hits)
    Some(wgpu::Features::EXPERIMENTAL_RAY_QUERY | adapter.features() & HIT_FEATURE)
}

const HIT_FEATURE: wgpu::Features = wgpu::Features::EXPERIMENTAL_RAY_HIT_VERTEX_RETURN;

/// Which ray tracing code the scene modules of a device carry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    /// None: the stub at the end of lighting.wgsl stays.
    Off,
    /// Ray queries that tell how far and what a ray hit (DirectX 12).
    Rays,
    /// Ray queries that also return the triangle hit, so reflections and bounced light know which way it faces.
    Hits,
}

impl Code {
    pub fn of(device: &wgpu::Device) -> Self {
        let f = device.features();
        if !f.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
            Code::Off
        } else if f.contains(HIT_FEATURE) {
            Code::Hits
        } else {
            Code::Rays
        }
    }
}

/// The flags of the main TLAS and all it holds: with the triangles' corners kept where the shaders ask for them.
fn main_flags(device: &wgpu::Device, flags: wgpu::AccelerationStructureFlags) -> wgpu::AccelerationStructureFlags {
    if Code::of(device) == Code::Hits { flags | wgpu::AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN } else { flags }
}

/// Raise the acceleration structure limits of a device request to what the adapter offers.
pub fn raise_limits(limits: &mut wgpu::Limits, al: &wgpu::Limits) {
    limits.max_blas_primitive_count = al.max_blas_primitive_count;
    limits.max_blas_geometry_count = al.max_blas_geometry_count;
    limits.max_tlas_instance_count = al.max_tlas_instance_count;
    limits.max_acceleration_structures_per_shader_stage = al.max_acceleration_structures_per_shader_stage;
    limits.max_buffers_and_acceleration_structures_per_shader_stage = al.max_buffers_and_acceleration_structures_per_shader_stage;
}

/// A scene module's full source (common + planet + lighting + its own) for this device: on a GPU with ray queries
/// the stub at the end of lighting.wgsl is replaced by shaders/rt.wgsl and the module enables ray queries.
pub fn with_rt(device: &wgpu::Device, full: String) -> String {
    rt_source(&full, Code::of(device))
}

/// lighting.wgsl's switch for traced reflections in lit() (see `rt_source`).
pub const RT_REFLECT_ON: &str = "const RT_REFLECT: bool = true;";

/// The types of rt.wgsl that `with_hits` swaps for ones that return the triangle hit.
const PLAIN_SCENE: &str = "alias RtScene = acceleration_structure;";
const PLAIN_QUERY: &str = "alias RtQuery = ray_query;";

/// rt.wgsl or gi_update.wgsl for `Code::Hits`.
pub fn with_hits(src: &str) -> String {
    src.replace(PLAIN_SCENE, "alias RtScene = acceleration_structure<vertex_return>;").replace(PLAIN_QUERY, "alias RtQuery = ray_query<vertex_return>;").replace("//RT_HITS ", "")
}

/// `full` with the ray tracing code in place of the stub.
pub fn rt_source(full: &str, code: Code) -> String {
    if code == Code::Off {
        return full.to_string();
    }
    let (Some(a), Some(b)) = (full.find("// RT_STUB_BEGIN"), full.find("// RT_STUB_END")) else { return full.to_string() };
    let mut out = format!("enable wgpu_ray_query;\n{}{}{}", &full[..a], include_str!("../shaders/rt.wgsl"), &full[b..]);
    // (the plants and the grass trace no reflections: wet bark and rocks would, at a cost, for little)
    if out.contains("// RT_NO_REFLECTIONS") {
        out = out.replace(RT_REFLECT_ON, "const RT_REFLECT: bool = false;");
    }
    // (the terrain's modules also refresh the light probes, see gi_update.wgsl)
    if let Some(g) = out.find("// GI_UPDATE_HERE") {
        out.insert_str(g, include_str!("../shaders/gi_update.wgsl"));
    }
    if code == Code::Hits {
        out = with_hits(&out);
        out.insert_str(0, "enable wgpu_ray_query_vertex_return;\n");
    }
    out
}

/// The bind group layout entries rt.wgsl adds to group 0.
pub fn layout_entries(device: &wgpu::Device) -> [wgpu::BindGroupLayoutEntry; 6] {
    let vis = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
    [
        wgpu::BindGroupLayoutEntry { binding: 14, visibility: vis, ty: wgpu::BindingType::AccelerationStructure { vertex_return: Code::of(device) == Code::Hits }, count: None },
        // the plants' own TLAS
        wgpu::BindGroupLayoutEntry { binding: 20, visibility: vis, ty: wgpu::BindingType::AccelerationStructure { vertex_return: false }, count: None },
        wgpu::BindGroupLayoutEntry { binding: 15, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
        wgpu::BindGroupLayoutEntry {
            binding: 16,
            visibility: vis,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
            count: None,
        },
        wgpu::BindGroupLayoutEntry { binding: 17, visibility: vis, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
        // last frame's denoised sun visibility (denoise.rs)
        wgpu::BindGroupLayoutEntry {
            binding: 18,
            visibility: vis,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        },
    ]
}

/// IEEE half from f32 (uvs of leaf cards, 0..1).
pub fn f16_bits(x: f32) -> u32 {
    let b = x.to_bits();
    let sign = (b >> 16) & 0x8000;
    let e = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let m = b & 0x7f_ffff;
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (m | 0x80_0000) >> (1 - e) as u32;
        return sign | ((m + 0x1000) >> 13);
    }
    if e >= 31 {
        return sign | 0x7c00;
    }
    sign | ((e as u32) << 10) + ((m + 0x1000) >> 13)
}

/// One plant archetype's BLAS: which index ranges of `veg_index` are its opaque and leaf triangles.
struct PlantAs {
    blas: wgpu::Blas,
    sizes: Vec<wgpu::BlasTriangleGeometrySizeDescriptor>,
    /// first index in veg_index, per geometry
    ranges: Vec<u32>,
    first_vertex: u32,
    leaf_base: u32,
    /// lying props turn onto the ground's slope (FLAG_LIES in veg.wgsl)
    lies: bool,
    /// varies its build per tree (veg.wgsl: archetypes with three or more LODs)
    build: bool,
    built: bool,
}

/// How long a frame may prepare acceleration structures for meshes that are new to it, in milliseconds.
const NEW_BLAS_MS: f32 = 3.0;

/// An entity's mesh (first index, base vertex, index count) and that mesh's look, or None where nothing of the
/// mesh is solid.
type KnownEnt = ((u32, i32, u32), Option<MeshLook>);

/// Goes along last frame's meshes (each run of one mesh once) beside this frame's. Both are in the order of
/// `ent_draw::select`: by mesh, the solid ones and then those that dissolve, so the order starts again once.
struct Along<'a> {
    known: &'a [KnownEnt],
    at: usize,
    /// where the order starts again
    again: usize,
    last: (u32, i32, u32),
}

impl<'a> Along<'a> {
    fn new(known: &'a [KnownEnt]) -> Self {
        let again = known.windows(2).position(|w| w[1].0 < w[0].0).map_or(known.len(), |i| i + 1);
        Along { known, at: 0, again, last: (0, i32::MIN, 0) }
    }

    /// The entry of mesh `k`, which is then passed. Mostly it is the next one or a few on; where a crowd comes or goes
    /// it may be hundreds on, and nothing after it may be lost for that.
    fn find(&mut self, k: (u32, i32, u32)) -> Option<KnownEnt> {
        if k < self.last && self.at < self.again {
            self.at = self.again;
        }
        self.last = k;
        let end = if self.at < self.again { self.again } else { self.known.len() };
        let near = (self.at + 8).min(end);
        let j = match self.known[self.at..near].iter().position(|x| x.0 == k) {
            Some(j) => self.at + j,
            None => {
                let j = self.at + self.known[self.at..end].partition_point(|x| x.0 < k);
                // (what is past the end of this part is not for this mesh)
                if self.known[..end].get(j)?.0 != k {
                    return None;
                }
                j
            }
        };
        self.at = j + 1;
        Some(self.known[j])
    }
}

/// Whether index `i` lies in one of these (start, length) ranges, which are sorted and apart from each other.
fn in_ranges(ranges: &[(u32, u32)], i: u32) -> bool {
    let k = ranges.partition_point(|r| r.0 <= i);
    k > 0 && i - ranges[k - 1].0 < ranges[k - 1].1
}

struct EntAs {
    blas: wgpu::Blas,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    index: wgpu::Buffer,
    first_vertex: u32,
    built: bool,
    /// its vertices move (skinned characters, soft-body vehicles): made again with PREFER_FAST_BUILD the first time
    /// they do, since it is rebuilt every time they move
    dynamic: bool,
    /// what it looks like in a reflection and to bounced light
    /// (entity.wgsl vs_ent), for what a ray-traced reflection shows of it (`ent_custom`)
    look: MeshLook,
}

/// Vertices of moving entity meshes (skinned characters, soft-body vehicles) whose BLASes may be rebuilt in one
/// frame. wgpu 30 can only rebuild a BLAS, not refit it (AccelerationStructureUpdateMode::PreferUpdate falls back to
/// a rebuild), so each new pose costs a full build; past this budget the rest wait for the next frame, nearest-first
/// order being the renderer's entity order. Animation level of detail (`anim::due`) already re-skins far and unseen
/// characters only every 2nd to 16th frame, so a crowd rarely reaches it.
pub const DYNAMIC_BLAS_VERTICES: u32 = 600_000;

/// Whether a moving mesh this many metres away is rebuilt in this frame. Rays see somebody across the street in every
/// second pose and further off in every third: between two poses a limb moves by less than a pixel or two there, and
/// what the camera sees of them has every pose. A crowd's builds halve.
fn turn_of(distance: f32, mesh: u32, frame: u32) -> bool {
    let every = if distance < 15.0 { 1 } else if distance < 40.0 { 2 } else { 3 };
    // (meshes lie at round places in the buffers: spread them over the frames)
    ((mesh.wrapping_mul(0x9E37_79B9) >> 16).wrapping_add(frame)).is_multiple_of(every)
}

/// What ray tracing has in it this frame (HUD, `get_state`).
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct RtStats {
    pub instances: u32,
    pub terrain: u32,
    pub plants: u32,
    pub entities: u32,
    pub blas_builds: u32,
    /// BLASes of moving entity meshes (skinned characters, soft-body vehicles) rebuilt this frame
    pub dynamic_builds: u32,
    /// moving entity meshes whose rebuild waits for the next frame (over DYNAMIC_BLAS_VERTICES)
    pub dynamic_deferred: u32,
}

/// The node of the ground cache a terrain instance is made from (Renderer::render).
pub struct TerrainInst {
    pub slot: u32,
    /// the body it belongs to (custom data bits 19-21, for gi_update)
    pub body: u32,
    /// node centre, camera-relative, render frame
    pub center_rel: Vec3,
    /// body -> render rotation
    pub rot: Mat3,
}

/// An entity this frame (Renderer::render).
pub struct EntInst {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    /// camera-relative model matrix
    pub model: Mat4,
    /// the entity's colour (EntGpu color rgb) and glow (params x)
    pub color: [f32; 4],
}

/// The renderer's buffers the BLASes are built from.
pub struct RtBuffers<'a> {
    pub veg_vb: &'a wgpu::Buffer,
    pub ground: &'a wgpu::Buffer,
    pub grid_ib: &'a wgpu::Buffer,
    pub ent_vb: &'a wgpu::Buffer,
    pub ent_vertices: &'a [Vertex],
    pub ent_indices: &'a [u32],
}

pub struct Rt {
    /// The terrain and the entities (and a far-away dummy triangle): built again whenever one of their BLASes was
    /// built or an instance moved, which while flying is nearly every frame, so it is kept small.
    pub tlas: wgpu::Tlas,
    /// The plants (after the same dummy): built again only when they are laid again (tiles in reach changed, or
    /// the camera moved RELAY_DIST). wgpu walks every instance of a TLAS on the CPU whenever it is built, so the
    /// ~15,000 plants no longer cost that every frame.
    pub tlas_plants: wgpu::Tlas,
    /// most instances each TLAS may grow to (MAX_MAIN_INSTANCES, MAX_INSTANCES, or what the device allows)
    max_main: usize,
    max_plants: usize,
    /// a TLAS was made again (grown or shrunk): the bind groups that hold it must be made again
    regroup: bool,
    pub leaf_tris: wgpu::Buffer,
    dummy: wgpu::Blas,
    dummy_vb: wgpu::Buffer,
    dummy_size: wgpu::BlasTriangleGeometrySizeDescriptor,
    dummy_built: bool,
    // plants
    veg_index: wgpu::Buffer,
    plants: Vec<Option<PlantAs>>,
    /// every tile slot's instances (Renderer::upload_tiles)
    tiles: Vec<Option<Arc<Vec<Instance>>>>,
    /// per tile slot: a number that changes whenever the slot's instances do (from `tile_counter`)
    tile_ver: Vec<u64>,
    tile_counter: u64,
    // terrain
    terrain_size: wgpu::BlasTriangleGeometrySizeDescriptor,
    terrain: Vec<Option<wgpu::Blas>>,
    // entities
    ents: FxHashMap<(u32, i32, u32), EntAs>,
    ent_dirty: FxHashSet<(u32, i32)>,
    /// camera position (Globals::cam_pos) when the plants were last laid
    anchor: Vec3,
    laid: bool,
    /// what the plants were laid from: the tiles in reach, the rebase count and the reach
    laid_tiles: LaidTiles,
    laid_key: (u64, u32),
    /// counts the frames, for the moving meshes that take turns (`turn_of`)
    frame: u32,
    /// what the main TLAS was last built from
    main_list: MainList,
    /// main TLAS instance list scratch (kept for its allocation)
    main_scratch: Vec<MainInst>,
    /// last frame's entities, in their order
    known_ents: Vec<KnownEnt>,
    /// make the BLASes of all new meshes in this frame, however long it takes (stills)
    pub whole: bool,
    /// one past the last plant in tlas_plants (1: none, only the dummy)
    plants_end: usize,
    n_total: usize,
    rebases: u64,
    /// plants being laid again on the frame threads (see `PendingLay`)
    pending: Option<PendingLay>,
    /// how many times the plants were laid again, and the main TLAS built (since start; bench)
    pub plant_lays: u64,
    pub main_builds: u64,
    pub stats: RtStats,
    /// CPU time of the last `prepare` (ms): bottom-level setup, laying the instances, recording the builds
    pub cpu_ms: [f32; 3],
    // global illumination (rt.wgsl, gi_update.wgsl): the probes the shaders read, and the copy gi_update writes
    pub gi_probes: wgpu::Buffer,
    pub gi_out: wgpu::Buffer,
    gi_cursor: u32,
    /// the probes must be emptied before the next refresh (start, rebase, GI switched back on)
    gi_stale: bool,
}

/// What a mesh looks like to a ray that cannot see it drawn (rt.wgsl rt_entity_look).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshLook {
    /// rgb, and in w how much of it the entity's own colour tints (1 for plain materials, the vertex alpha for the
    /// building kit's, see entity.wgsl vs_ent)
    pub mean: [f32; 4],
    /// a building with rows of windows: `mean` is then that of its solid parts, and the shader draws the panes
    pub windows: bool,
}

/// The look of a mesh's triangles `idx` (into `verts`): their mean colour, weighted by their area.
pub fn mesh_look(verts: &[Vertex], idx: &[u32]) -> MeshLook {
    // (the area of all, of tower wall, and of windows; how high it stands)
    let (mut area, mut wall, mut glass) = (0.0f64, 0.0f64, 0.0f64);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for t in idx.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (verts.get(t[0] as usize), verts.get(t[1] as usize), verts.get(t[2] as usize)) else { continue };
        let k = (Vec3::from(b.pos) - Vec3::from(a.pos)).cross(Vec3::from(c.pos) - Vec3::from(a.pos)).length() as f64;
        area += k;
        match a.flags & 0xff {
            crate::architect::kit::M_FACADE => wall += k,
            MAT_GLASS => glass += k,
            _ => {}
        }
        for v in [a, b, c] {
            lo = lo.min(v.pos[1]);
            hi = hi.max(v.pos[1]);
        }
    }
    let windows = hi - lo > 5.0 && (wall > 0.25 * area || glass > 0.15 * area);
    MeshLook { mean: mean_color(verts, idx, windows), windows }
}

/// The mean colour of `mesh_look`; `solid`: leaving windows out.
fn mean_color(verts: &[Vertex], idx: &[u32], solid: bool) -> [f32; 4] {
    let mut acc = [0.0f64; 4];
    let mut wsum = 0.0f64;
    for t in idx.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (verts.get(t[0] as usize), verts.get(t[1] as usize), verts.get(t[2] as usize)) else { continue };
        let area = (Vec3::from(b.pos) - Vec3::from(a.pos)).cross(Vec3::from(c.pos) - Vec3::from(a.pos)).length() as f64 * 0.5;
        if !(area > 0.0) || (solid && a.flags & 0xff == MAT_GLASS) {
            continue;
        }
        for v in [a, b, c] {
            let col = v.color.to_le_bytes();
            let mat = v.flags & 0xff;
            let tint = if mat >= 32 { col[3] as f64 / 255.0 } else { 1.0 };
            // (glass: its vertex colour is the pane's tint, not a colour it shows. Seen from outside a window is the
            // dim room behind and a faint reflection, dark: counted as a fraction of the tint, or a reflected curtain
            // wall that the shaders shade as a plain lit surface glowed a flat pale blue)
            // (a tower's wall: its colour is that of the solid parts, about a third of it; the rest is glass)
            let facade = mat == crate::architect::kit::M_FACADE;
            let tint = if facade { 0.0 } else { tint };
            let k = if mat == MAT_GLASS || mat == MAT_CAR_GLASS { GLASS_SEEN } else if facade && !solid { 0.4 } else { 1.0 };
            for j in 0..3 {
                acc[j] += area * (k * col[j] as f64 / 255.0 + if facade && !solid { 0.03 } else { 0.0 });
            }
            acc[3] += area * tint;
        }
        wsum += area * 3.0;
    }
    if wsum <= 0.0 {
        return [0.5, 0.5, 0.5, 1.0];
    }
    acc.map(|a| (a / wsum) as f32)
}

/// The building kit's window glass and vehicles' glass (entity.wgsl M_GLASS, material 60).
const MAT_GLASS: u32 = 41;
const MAT_CAR_GLASS: u32 = 60;
/// How bright glass looks, as a share of its tint, in the plain colour a reflection ray gives an entity (mesh_look).
const GLASS_SEEN: f64 = 0.15;

/// How much of a wet surface's reflection its film of water makes (CPU mirror of lighting.wgsl rt_refl_film, kept in
/// step with it): `film` how far the rain has smoothed it, `hold` how well its material holds a film (g_film),
/// `face_up` the cosine of its tilt from level, `snowy` snow lying on it.
pub fn refl_film(film: f32, hold: f32, face_up: f32, snowy: f32) -> f32 {
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    (film * hold).clamp(0.0, 1.0) * smooth(0.55, 0.9, face_up) * (1.0 - snowy)
}

/// An entity instance's custom data bits 0-21 (rt.wgsl rt_entity_albedo, rt_entity_look): its mean colour (the mesh's
/// tinted by the entity's colour) as 5, 6 and 6 bits of the square root, whether it has rows of windows (bit 17), and
/// its glow (EntGpu params x) as 4 bits of 2 x its square root.
pub fn ent_custom(look: MeshLook, color: [f32; 4]) -> u32 {
    let mean = look.mean;
    // (x + 0.5 cut off, not `round`: that is a library call each, and a city asks for 10,000 of these a frame)
    let ch = |j: usize, most: f32| {
        let c = mean[j] * (1.0 + (color[j] - 1.0) * mean[3]);
        (c.clamp(0.0, 1.0).sqrt() * most + 0.5) as u32
    };
    let glow = ((color[3].max(0.0).sqrt() * 2.0 + 0.5) as u32).min(15);
    ch(0, 31.0) | ch(1, 63.0) << 5 | ch(2, 63.0) << 11 | (look.windows as u32) << 17 | glow << 18
}

/// Most instances in the main TLAS (terrain places and entities).
pub const MAX_MAIN_INSTANCES: u32 = 65_536;
/// The smallest each TLAS is made. A TLAS is made as large as it needs (a power of two) rather than at its most:
/// wgpu walks every slot of a TLAS on the CPU each time it is built, used or not (~20 ns a slot).
const MIN_MAIN: usize = 1024;
const MIN_PLANTS: usize = 4096;

/// The size a TLAS should be made again at for `need` instances, or None to keep its size `cap`: grown to the
/// next power of two when too small, shrunk when a quarter or less is used, within `min..=max`.
fn tlas_cap(need: usize, cap: usize, min: usize, max: usize) -> Option<usize> {
    let need = need.max(1);
    let new = if need > cap {
        need.next_power_of_two()
    } else if cap > min && need * 4 <= cap {
        (need * 2).next_power_of_two()
    } else {
        return None;
    };
    let new = new.clamp(min.min(max), max);
    (new != cap).then_some(new)
}

fn make_tlas(device: &wgpu::Device, label: &str, max_instances: usize, flags: wgpu::AccelerationStructureFlags) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor { label: Some(label), max_instances: max_instances as u32, flags, update_mode: wgpu::AccelerationStructureUpdateMode::Build })
}
/// How far a tile in reach may drift against the TLAS frame (float noise as the camera moves) before its plants
/// are laid again (m); and how much its rotation may change.
const LAID_POS_TOL: f32 = 0.005;
const LAID_ROT_TOL: f32 = 1e-5;

/// One tile whose plants are in the plants TLAS: its slot, the version of its instances, where it stands against
/// the TLAS frame and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LaidTile {
    slot: u32,
    ver: u64,
    pos: Vec3,
    rot: [f32; 9],
}

/// The tiles the plants were laid from. The plants are laid again when this set changes: a tile in reach comes,
/// goes or gets new instances, or one moves (a felled tree's slot turns while it falls). Tiles that change out of
/// reach do not count, and nor does float noise in where the tiles stand.
#[derive(Clone, Debug, Default, PartialEq)]
struct LaidTiles(Vec<LaidTile>);

impl LaidTiles {
    fn same_as(&self, o: &LaidTiles) -> bool {
        self.0.len() == o.0.len()
            && self.0.iter().zip(&o.0).all(|(a, b)| {
                a.slot == b.slot && a.ver == b.ver && (a.pos - b.pos).abs().max_element() <= LAID_POS_TOL && a.rot.iter().zip(&b.rot).all(|(x, y)| (x - y).abs() <= LAID_ROT_TOL)
            })
    }
}

/// The plants laid again in the background (on `engine::frame_pool`, never rayon's global pool) while the frames
/// go on with the plants TLAS as it is: laying them walks every instance of every tile in reach, which took up to
/// 30 ms in one frame. When it is done (`Rt::prepare` looks each frame) the TLAS frame moves to `anchor`, the
/// plants TLAS is filled from `insts` and built, and the main TLAS is built again in the same new frame.
struct PendingLay {
    rx: std::sync::mpsc::Receiver<Vec<(u16, [f32; 12])>>,
    /// the camera (Globals::cam_pos) when the lay began: the TLAS frame of the new plants
    anchor: Vec3,
    /// what the plants are laid from, in that frame
    laid: LaidTiles,
    key: (u64, u32),
}

/// Lay the plants of `laid` (tiles whose transforms are `xf`, in the same order, and whose instances are `lists`),
/// all tiles one after another as (archetype, TLAS transform) pairs, on the frame threads.
fn lay_all(xf: &[TileXf], lists: &[Arc<Vec<Instance>>], kinds: &[Option<(bool, bool)>], plant_reach: f32, off: Vec3) -> Vec<(u16, [f32; 12])> {
    use rayon::prelude::*;
    let per_tile: Vec<Vec<(u16, [f32; 12])>> = crate::engine::frame_pool().install(|| xf.par_iter().zip(lists.par_iter()).map(|(x, l)| lay_tile(x, l, kinds, plant_reach, off)).collect());
    let mut out = Vec::with_capacity(per_tile.iter().map(|l| l.len()).sum());
    for l in per_tile {
        out.extend(l);
    }
    out
}

/// What `lay_all` needs of the tiles of `laid`: their transforms and their instances.
fn lay_inputs(tiles: &[Option<Arc<Vec<Instance>>>], tile_xf: &[TileXf], laid: &LaidTiles) -> (Vec<TileXf>, Vec<Arc<Vec<Instance>>>) {
    let empty = Arc::new(vec![]);
    laid.0.iter().map(|lt| (tile_xf[lt.slot as usize], tiles.get(lt.slot as usize).and_then(|t| t.clone()).unwrap_or_else(|| empty.clone()))).unzip()
}

/// Per archetype: (lies, varies its build), or None when it is not traced.
fn plant_kinds(plants: &[Option<PlantAs>]) -> Vec<Option<(bool, bool)>> {
    plants.iter().map(|p| p.as_ref().map(|p| (p.lies, p.build))).collect()
}

/// Which BLAS a main TLAS instance uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MainBlas {
    Dummy,
    Terrain(u32),
    Entity((u32, i32, u32)),
}

/// One instance of the main TLAS.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MainInst {
    blas: MainBlas,
    xf: [f32; 12],
    data: u32,
    mask: u8,
}

impl MainInst {
    /// The same but for the rounding of where it stands (the camera moved): a millimetre does not count.
    fn is_still(&self, o: &MainInst) -> bool {
        let (a, b) = (&self.xf, &o.xf);
        self.blas == o.blas && self.data == o.data && self.mask == o.mask && (0..12).all(|i| a[i] == b[i] || (i % 4 == 3 && (a[i] - b[i]).abs() < 1e-3))
    }
}

/// Where an instance comes in the main TLAS's list: the ground in the order given, then the entities by mesh, as often
/// as their order starts again (see `Along`).
type Rank = (u32, u32, i32, u32);

/// The main TLAS's instances as they were last built. Each keeps its place in the TLAS for as long as it is there: people,
/// umbrellas and cars come and go in the middle of the list all the time, and to move up everything after them meant
/// writing thousands of places in a frame. Only the places that differ are written, and the TLAS is built again only
/// when there are any, or when a BLAS it uses was built this frame.
#[derive(Default)]
struct MainList {
    /// by place in the TLAS
    built: Vec<Option<MainInst>>,
    /// last frame's list: each one's rank and place
    order: Vec<(Rank, u32)>,
    /// the next list, kept for its room
    next: Vec<(Rank, u32)>,
    /// places with nothing in them
    holes: Vec<u32>,
    valid: bool,
}

impl MainList {
    /// How many places of the TLAS are in use, with the holes among them.
    fn places(&self) -> usize {
        self.built.len()
    }

    /// Whether the TLAS must be built from `new`. `put` gets each place whose instance is another one now (None: it is
    /// empty), or uses a BLAS made this frame (`fresh`); `new` is empty afterwards.
    fn update(&mut self, new: &mut Vec<MainInst>, fresh: &FxHashSet<MainBlas>, blas_built: bool, mut put: impl FnMut(usize, Option<&MainInst>)) -> bool {
        const NONE: u32 = u32::MAX;
        // (every place is walked whenever the TLAS is built: closed up when too many are empty)
        if !self.valid || self.holes.len() > 256 + new.len() / 8 {
            self.built.clear();
            self.order.clear();
            self.holes.clear();
            self.valid = false;
        }
        let mut build = blas_built || !self.valid;
        // 1. who was there last frame stays where they were
        self.next.clear();
        self.next.reserve(new.len());
        let (mut part, mut last) = (1, (0, i32::MIN, 0));
        let mut old = 0;
        let had = self.holes.len();
        for (i, m) in new.iter().enumerate() {
            let rank = match m.blas {
                MainBlas::Entity(k) => {
                    part += (k < last) as u32;
                    last = k;
                    (part, k.0, k.1, k.2)
                }
                _ => (0, i as u32, 0, 0),
            };
            while let Some(o) = self.order.get(old).filter(|o| o.0 < rank) {
                self.holes.push(o.1);
                old += 1;
            }
            let place = match self.order.get(old) {
                Some(o) if o.0 == rank => {
                    old += 1;
                    o.1
                }
                _ => NONE,
            };
            self.next.push((rank, place));
        }
        self.holes.extend(self.order[old..].iter().map(|o| o.1));
        let left: Vec<u32> = self.holes[had..].to_vec();
        // 2. the others take what is free
        for (m, n) in new.iter().zip(&mut self.next) {
            if n.1 == NONE {
                n.1 = self.holes.pop().unwrap_or_else(|| {
                    self.built.push(None);
                    self.built.len() as u32 - 1
                });
                self.built[n.1 as usize] = None;
            }
            let b = &mut self.built[n.1 as usize];
            if b.as_ref().is_some_and(|b| b.is_still(m)) && (fresh.is_empty() || !fresh.contains(&m.blas)) {
                continue;
            }
            *b = Some(*m);
            put(n.1 as usize, Some(m));
            build = true;
        }
        // 3. what nobody took is empty now (`holes` was taken from its end: what is left of it is its beginning)
        for p in left.iter().take(self.holes.len().saturating_sub(had)) {
            self.built[*p as usize] = None;
            put(*p as usize, None);
            build = true;
        }
        std::mem::swap(&mut self.order, &mut self.next);
        new.clear();
        self.valid = true;
        build
    }
}

/// Probes in all (rt.wgsl GI_PER * GI_CASC), bytes each.
pub const GI_PROBES: u32 = 16384 * 3;
const GI_PROBE_BYTES: u64 = 64;

fn mat3x4(m: Mat3, t: Vec3) -> [f32; 12] {
    // row-major 3x4
    [m.x_axis.x, m.y_axis.x, m.z_axis.x, t.x, m.x_axis.y, m.y_axis.y, m.z_axis.y, t.y, m.x_axis.z, m.y_axis.z, m.z_axis.z, t.z]
}

/// veg_seed in common.wgsl: a plant's own seed.
pub fn veg_seed(pos: [f32; 3], packed: u32) -> u32 {
    let mut h = pos[0].to_bits().wrapping_mul(2654435761) ^ (pos[2].to_bits().wrapping_mul(2246822519).wrapping_add(374761393)) ^ packed.wrapping_mul(3266489917);
    h = (h ^ (h >> 15)).wrapping_mul(2246822519);
    (h ^ (h >> 13)) & 0xffffff
}

/// rand_u in common.wgsl.
pub fn rand_u(x: u32) -> f32 {
    let mut h = x.wrapping_mul(747796405).wrapping_add(2891336453);
    h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277803737);
    h = (h >> 22) ^ h;
    (h >> 8) as f32 * (1.0 / 16777216.0)
}

/// tilt_rot in veg.wgsl as a matrix: the shortest rotation taking +Y to the unit vector g.
fn tilt_mat(g: Vec3) -> Mat3 {
    let k = 1.0 / (1.0 + g.y);
    let f = |v: Vec3| Vec3::new(v.x * (1.0 - g.x * g.x * k) + v.y * g.x - v.z * g.x * g.z * k, -v.x * g.x + v.y * g.y - v.z * g.z, -v.x * g.x * g.z * k + v.y * g.z + v.z * (1.0 - g.z * g.z * k));
    Mat3::from_cols(f(Vec3::X), f(Vec3::Y), f(Vec3::Z))
}

/// A plant's transform in its tile's frame, as veg.wgsl `vs` places it (wind, the foot shear of upright plants on
/// slopes and the per-instance shape of loose stones are left out).
pub fn plant_local(i: &Instance, lies: bool, build: bool) -> (Mat3, Vec3) {
    let scale = i.scale();
    let mut b = Vec3::ONE;
    if build {
        let sid = veg_seed(i.pos, i.packed);
        let s = |e0: f32, e1: f32, x: f32| {
            let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let wide = (0.96 + 0.22 * rand_u(sid.wrapping_mul(13).wrapping_add(9))) * (1.20 + (1.0 - 1.20) * s(0.55, 1.0, scale));
        b = Vec3::new(wide, 0.92 + 0.16 * rand_u(sid.wrapping_mul(17).wrapping_add(4)), wide);
    }
    let (sn, cs) = i.yaw().sin_cos();
    // veg.wgsl: rp = (x cs - z sn, y, x sn + z cs)
    let yaw = Mat3::from_cols(Vec3::new(cs, 0.0, sn), Vec3::Y, Vec3::new(-sn, 0.0, cs));
    let mut m = yaw * Mat3::from_diagonal(b * scale);
    let t = i.tilt();
    if lies && (t.x != 0.0 || t.y != 0.0) {
        m = tilt_mat(Vec3::new(t.x, 1.0, t.y).normalize()) * m;
    }
    (m, Vec3::from(i.pos))
}

fn geo<'a>(size: &'a wgpu::BlasTriangleGeometrySizeDescriptor, vertex_buffer: &'a wgpu::Buffer, first_vertex: u32, vertex_stride: u64, ib: Option<(&'a wgpu::Buffer, u32)>) -> wgpu::BlasTriangleGeometry<'a> {
    wgpu::BlasTriangleGeometry { size, vertex_buffer, first_vertex, vertex_stride, index_buffer: ib.map(|x| x.0), first_index: ib.map(|x| x.1), transform_buffer: None, transform_buffer_offset: None }
}

fn new_blas(device: &wgpu::Device, label: &str, sizes: Vec<wgpu::BlasTriangleGeometrySizeDescriptor>) -> wgpu::Blas {
    new_blas_flags(device, label, sizes, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE)
}

fn new_blas_flags(device: &wgpu::Device, label: &str, sizes: Vec<wgpu::BlasTriangleGeometrySizeDescriptor>, flags: wgpu::AccelerationStructureFlags) -> wgpu::Blas {
    device.create_blas(
        &wgpu::CreateBlasDescriptor { label: Some(label), flags, update_mode: wgpu::AccelerationStructureUpdateMode::Build },
        wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: sizes },
    )
}

#[derive(Clone, Copy)]
enum Which {
    Dummy,
    Plant(usize),
    Terrain(usize),
    Entity((u32, i32, u32)),
}

impl Rt {
    /// `archs`: the vegetation archetypes, whose LOD meshes fill the shared vegetation vertex buffer one after the
    /// other in this order (Renderer::new); `grid_index_count`: indices of a terrain node.
    pub fn new(device: &wgpu::Device, archs: &[Archetype], grid_index_count: u32) -> Self {
        let mut first_vertex = vec![];
        let mut fv = 0u32;
        for a in archs {
            first_vertex.push(fv);
            fv += a.lods.iter().map(|m| m.vertices.len() as u32).sum::<u32>();
        }
        let dev_max = device.limits().max_tlas_instance_count as usize;
        let tlas = make_tlas(device, "rt tlas", MIN_MAIN.min(dev_max), main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE));
        let tlas_plants = make_tlas(device, "rt tlas plants", MIN_PLANTS.min(dev_max), wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE);
        // a triangle far below everything, so the TLAS is never empty
        let dummy_v: [f32; 9] = [0.0, -1e7, 0.0, 1.0, -1e7, 0.0, 0.0, -1e7, 1.0];
        let dummy_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rt dummy"), contents: bytemuck::cast_slice(&dummy_v), usage: wgpu::BufferUsages::BLAS_INPUT });
        let dummy_size = wgpu::BlasTriangleGeometrySizeDescriptor { vertex_format: wgpu::VertexFormat::Float32x3, vertex_count: 3, index_format: None, index_count: None, flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE };
        let dummy = new_blas_flags(device, "rt dummy", vec![dummy_size.clone()], main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE));
        // plants: the finest mesh of each archetype, its triangles regrouped into opaque ones and leaf cards
        let mut veg_index: Vec<u32> = vec![];
        let mut leaf: Vec<[u32; 4]> = vec![];
        let mut plants = vec![];
        let mut tris = 0usize;
        for (ai, a) in archs.iter().enumerate() {
            let Some(m) = a.lods.first().filter(|m| a.casts_shadow && !m.indices.is_empty()) else {
                plants.push(None);
                continue;
            };
            let mut opaque = vec![];
            let mut cards = vec![];
            let mut cards_tri = vec![];
            for t in m.indices.chunks_exact(3) {
                let vs = [&m.vertices[t[0] as usize], &m.vertices[t[1] as usize], &m.vertices[t[2] as usize]];
                match vs[0].flags & 0xff {
                    MAT_BARK | MAT_TRIPLANAR | MAT_CAP | MAT_SOLID => opaque.extend_from_slice(t),
                    MAT_LEAF => {
                        cards.extend_from_slice(t);
                        let uv = |v: &Vertex| f16_bits(v.uv[0]) | f16_bits(v.uv[1]) << 16;
                        cards_tri.push([uv(vs[0]), uv(vs[1]), uv(vs[2]), (vs[0].flags >> 20) & 0xff]);
                    }
                    // impostors, animals: not traced
                    _ => {}
                }
            }
            if opaque.is_empty() && cards.is_empty() || leaf.len() + cards_tri.len() > MAX_LEAF_TRIS {
                plants.push(None);
                continue;
            }
            let lies = m.vertices.iter().any(|v| v.flags & 0x1000_0000 != 0);
            let mut sizes = vec![];
            let mut ranges = vec![];
            let leaf_base = leaf.len() as u32;
            for (list, is_leaf) in [(&opaque, false), (&cards, true)] {
                if list.is_empty() {
                    continue;
                }
                ranges.push(veg_index.len() as u32);
                veg_index.extend_from_slice(list);
                sizes.push(wgpu::BlasTriangleGeometrySizeDescriptor {
                    vertex_format: wgpu::VertexFormat::Float32x3,
                    vertex_count: m.vertices.len() as u32,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(list.len() as u32),
                    flags: if is_leaf { wgpu::AccelerationStructureGeometryFlags::empty() } else { wgpu::AccelerationStructureGeometryFlags::OPAQUE },
                });
            }
            leaf.extend_from_slice(&cards_tri);
            tris += (opaque.len() + cards.len()) / 3;
            let blas = new_blas(device, "rt plant", sizes.clone());
            plants.push(Some(PlantAs { blas, sizes, ranges, first_vertex: first_vertex.get(ai).copied().unwrap_or(0), leaf_base, lies, build: a.lods.len() >= 3, built: false }));
        }
        log::info!("ray tracing: {} plant archetypes, {} triangles ({} leaf cards)", plants.iter().flatten().count(), tris, leaf.len());
        if leaf.is_empty() {
            leaf.push([0; 4]);
        }
        if veg_index.is_empty() {
            veg_index.extend_from_slice(&[0, 0, 0]);
        }
        let veg_index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rt plant indices"), contents: bytemuck::cast_slice(&veg_index), usage: wgpu::BufferUsages::BLAS_INPUT });
        let leaf_tris = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rt leaf triangles"), contents: bytemuck::cast_slice(&leaf), usage: wgpu::BufferUsages::STORAGE });
        let terrain_size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: crate::renderer::VC_VERTS as u32,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(grid_index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        Rt {
            tlas,
            tlas_plants,
            max_main: (MAX_MAIN_INSTANCES as usize).min(dev_max),
            max_plants: (MAX_INSTANCES as usize).min(dev_max),
            regroup: false,
            leaf_tris,
            dummy,
            dummy_vb,
            dummy_size,
            dummy_built: false,
            veg_index,
            plants,
            tiles: vec![],
            tile_ver: vec![],
            tile_counter: 0,
            terrain_size,
            terrain: vec![],
            ents: Default::default(),
            ent_dirty: Default::default(),
            anchor: Vec3::ZERO,
            laid: false,
            laid_tiles: LaidTiles::default(),
            laid_key: (u64::MAX, 0),
            frame: 0,
            main_list: MainList::default(),
            main_scratch: vec![],
            known_ents: vec![],
            whole: false,
            plants_end: 1,
            n_total: 0,
            rebases: 0,
            pending: None,
            plant_lays: 0,
            main_builds: 0,
            stats: RtStats::default(),
            cpu_ms: [0.0; 3],
            gi_probes: device.create_buffer(&wgpu::BufferDescriptor { label: Some("gi probes"), size: GI_PROBES as u64 * GI_PROBE_BYTES, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
            gi_out: device.create_buffer(&wgpu::BufferDescriptor { label: Some("gi probes out"), size: GI_PROBES as u64 * GI_PROBE_BYTES, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
            gi_cursor: 0,
            gi_stale: true,
        }
    }

    /// The light probes this frame: empties them when they are stale, returns the first probe to refresh and
    /// moves the cursor on by `count`. `on` false marks them stale for when GI comes back.
    pub fn gi_frame(&mut self, enc: &mut wgpu::CommandEncoder, on: bool, count: u32) -> u32 {
        if !on {
            self.gi_stale = true;
            return 0;
        }
        if self.gi_stale {
            enc.clear_buffer(&self.gi_probes, 0, None);
            enc.clear_buffer(&self.gi_out, 0, None);
            self.gi_stale = false;
        }
        let c = self.gi_cursor;
        self.gi_cursor = (self.gi_cursor + count) % GI_PROBES;
        c
    }

    /// Build the empty structure (one far-away triangle) so it can be bound before the first frame.
    pub fn init(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rt init") });
        self.tlas[0] = Some(wgpu::TlasInstance::new(&self.dummy, mat3x4(Mat3::IDENTITY, Vec3::ZERO), KIND_TERRAIN << 22, MASK_TERRAIN));
        self.tlas_plants[0] = Some(wgpu::TlasInstance::new(&self.dummy, mat3x4(Mat3::IDENTITY, Vec3::ZERO), KIND_TERRAIN << 22, MASK_TERRAIN));
        self.n_total = 1;
        self.plants_end = 1;
        let entry = wgpu::BlasBuildEntry { blas: &self.dummy, geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geo(&self.dummy_size, &self.dummy_vb, 0, 12, None)]) };
        enc.build_acceleration_structures([&entry], [&self.tlas, &self.tlas_plants]);
        queue.submit([enc.finish()]);
        self.dummy_built = true;
    }

    /// Mirror of Renderer::upload_tiles: the instances of every tile slot.
    pub fn upload_tiles(&mut self, uploads: &[crate::forest::Upload], cleared: &[u32]) {
        for &slot in cleared {
            if let Some(t) = self.tiles.get_mut(slot as usize) {
                *t = None;
                self.tile_counter += 1;
                self.tile_ver[slot as usize] = self.tile_counter;
            }
        }
        for u in uploads {
            let s = u.slot as usize;
            if self.tiles.len() <= s {
                self.tiles.resize(s + 1, None);
                self.tile_ver.resize(s + 1, 0);
            }
            self.tiles[s] = Some(u.instances.clone());
            self.tile_counter += 1;
            self.tile_ver[s] = self.tile_counter;
        }
    }

    pub fn clear_tiles(&mut self) {
        self.tiles.clear();
        self.tile_ver.clear();
        // (the laid set no longer matches anything: lay again)
        self.laid = false;
    }

    /// The render frame was re-anchored: lay the plants again.
    pub fn rebase(&mut self) {
        self.rebases += 1;
        self.gi_stale = true;
    }

    /// These meshes are gone, `freed` their (first index, index count): their BLASes go with them, before another mesh
    /// takes their place. All others stay: a BLAS holds its own copy of the shape, so neither this nor larger buffers
    /// (their contents are copied over) are a reason to make it again. A big city has 16,000 of them, which takes most of
    /// a second, and in its traffic a car gets or loses its body in many a frame.
    pub fn entity_meshes_gone(&mut self, freed: &[(u32, u32)]) {
        let mut freed = freed.to_vec();
        freed.sort_unstable();
        self.ents.retain(|k, _| !in_ranges(&freed, k.0));
        self.known_ents.retain(|(k, _)| !in_ranges(&freed, k.0));
        self.ent_dirty.retain(|k| !in_ranges(&freed, k.0));
    }

    /// An entity mesh got new vertices (animation, soft-body vehicles).
    pub fn entity_vertices_changed(&mut self, first_index: u32, base_vertex: i32) {
        self.ent_dirty.insert((first_index, base_vertex));
    }

    /// Whether a TLAS was made again since the last call: the bind groups that hold the TLASes must be made again
    /// (before anything traced after `prepare` is recorded).
    pub fn take_regroup(&mut self) -> bool {
        std::mem::take(&mut self.regroup)
    }

    /// Add to a render-frame point to get it in the TLAS frame.
    pub fn offset(&self, cam: Vec3) -> Vec3 {
        cam - self.anchor
    }

    /// Build what changed and lay out this frame's instances, then record the builds. `cam`: Globals::cam_pos;
    /// `tile_xf`: this frame's tile transforms; `plant_reach`: how far plants are put in (m); `baked`: the ground
    /// cache places baked this frame.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, cam: Vec3, tile_xf: &[TileXf], plant_reach: f32, terrain: &[TerrainInst], baked: &HashSet<u32>, ents: &[EntInst], bufs: RtBuffers) {
        let mut st = RtStats::default();
        let t0 = std::time::Instant::now();
        // the tiles with plants in reach (tiles are a few hundred metres across), and where they stand against the
        // TLAS frame
        let off_now = cam - self.anchor;
        let mut laid = LaidTiles(Vec::with_capacity(self.laid_tiles.0.len() + 8));
        if plant_reach > 0.0 {
            for (slot, x) in tile_xf.iter().enumerate() {
                if x.r == [[0.0; 4]; 3] || self.tiles.get(slot).is_none_or(|t| t.is_none()) {
                    continue;
                }
                let o = Vec3::new(x.r[0][3], x.r[1][3], x.r[2][3]);
                if o.length() < plant_reach + 600.0 {
                    let r = &x.r;
                    laid.0.push(LaidTile { slot: slot as u32, ver: self.tile_ver.get(slot).copied().unwrap_or(0), pos: o + off_now, rot: [r[0][0], r[0][1], r[0][2], r[1][0], r[1][1], r[1][2], r[2][0], r[2][1], r[2][2]] });
                }
            }
        }
        let key = (self.rebases, plant_reach.to_bits());
        // plants laid in the background are put in when they are done, unless the render frame was re-anchored or
        // the reach changed meanwhile (then they are laid again at once, below)
        let mut ready: Option<Vec<(u16, [f32; 12])>> = None;
        if let Some(p) = self.pending.as_ref() {
            match p.rx.try_recv() {
                Ok(list) if p.key == key && self.laid => ready = Some(list),
                Err(std::sync::mpsc::TryRecvError::Empty) if p.key == key && self.laid => {}
                _ => self.pending = None,
            }
        }
        let off_now = match (ready.is_some(), self.pending.take()) {
            (true, Some(p)) => {
                // the TLAS frame moves to where the camera was when the lay began
                self.anchor = p.anchor;
                self.laid_tiles = p.laid;
                self.laid_key = p.key;
                for t in &mut laid.0 {
                    t.pos -= p.anchor - (cam - off_now);
                }
                cam - self.anchor
            }
            (_, p) => {
                self.pending = p;
                off_now
            }
        };
        let changed = !laid.same_as(&self.laid_tiles) || off_now.length() > RELAY_DIST;
        // laid at once: the first time, after a re-anchoring or a change of reach (the TLAS as it is no longer
        // fits the frame); otherwise in the background, the frames tracing the plants TLAS as it is meanwhile
        let mut relay = !self.laid || key != self.laid_key;
        let lay_later = !relay && changed && self.pending.is_none() && ready.is_none();

        // --- bottom level: what must be (re)built this frame
        let mut builds: Vec<Which> = vec![];
        // the BLASes that are new objects this frame: the TLAS holds the old ones until their places are written again
        let mut fresh: FxHashSet<MainBlas> = Default::default();
        if !self.dummy_built {
            builds.push(Which::Dummy);
        }
        for (ai, p) in self.plants.iter().enumerate() {
            if p.as_ref().is_some_and(|p| !p.built) {
                builds.push(Which::Plant(ai));
            }
        }
        // terrain: a BLAS per ground cache place, built from its vertices when they were baked
        let need = terrain.iter().map(|t| t.slot as usize + 1).max().unwrap_or(0);
        if self.terrain.len() < need {
            self.terrain.resize_with(need, || None);
        }
        for t in terrain {
            let s = t.slot as usize;
            let new = self.terrain[s].is_none();
            if new {
                self.terrain[s] = Some(new_blas_flags(device, "rt ground", vec![self.terrain_size.clone()], main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE)));
            }
            if new {
                fresh.insert(MainBlas::Terrain(t.slot));
            }
            if new || baked.contains(&t.slot) {
                builds.push(Which::Terrain(s));
            }
        }
        // entities: a BLAS per mesh, built when new, after the buffers were rebuilt or when its vertices moved
        let mut dyn_verts = 0u32;
        // (see-through glass is left out: light goes through it, and a puddle's reflection sees past it)
        let mut mats: Option<Vec<crate::pbr::GpuMaterial>> = None;
        // (a city is thousands of entities, nearly each of a mesh of its own, and from frame to frame they are the same
        // but for a few, in the same order: what was found for them last frame is taken along the two lists)
        let mut looked: FxHashSet<(u32, i32, u32)> = Default::default();
        let known = std::mem::take(&mut self.known_ents);
        let mut now_known: Vec<KnownEnt> = Vec::with_capacity(ents.len());
        let mut along = Along::new(&known);
        // New meshes come by the hundred when a town streams in, and one BLAS takes some 50 us to prepare: past
        // `NEW_BLAS_MS` the others wait for the next frames (`later`). The largest on screen come first in `ents`.
        let whole = self.whole || !self.laid;
        self.frame = self.frame.wrapping_add(1);
        let mut later: FxHashSet<(u32, i32, u32)> = Default::default();
        for e in ents {
            let k = (e.first_index, e.base_vertex, e.index_count);
            // (one more of the mesh before it: an umbrella, a bag, a lamp post)
            if let Some(same) = now_known.last().filter(|x: &&KnownEnt| x.0 == k).copied() {
                now_known.push(same);
                continue;
            }
            if let Some(old) = along.find(k)
                && (old.1.is_none() || self.ent_dirty.is_empty() || !self.ent_dirty.contains(&(k.0, k.1)))
            {
                now_known.push(old);
                continue;
            }
            'mesh: {
                if !looked.insert(k) {
                    break 'mesh;
                }
                if !self.ents.contains_key(&k) {
                    if !whole && t0.elapsed().as_secs_f32() * 1000.0 > NEW_BLAS_MS {
                        later.insert(k);
                        break 'mesh;
                    }
                    // (leaf cards and impostors of entity meshes are left out: they would cast solid shadows)
                    let end = ((e.first_index + e.index_count) as usize).min(bufs.ent_indices.len());
                    let src = &bufs.ent_indices[(e.first_index as usize).min(end)..end];
                    let base = e.base_vertex.max(0) as usize;
                    let mats = mats.get_or_insert_with(|| crate::pbr::lib().materials().to_vec());
                    let idx: Vec<u32> = src.chunks_exact(3).filter(|t| t.iter().all(|&i| bufs.ent_vertices.get(base + i as usize).is_some_and(|v| !matches!(v.flags & 0xff, 1..=3) && !crate::renderer::clear_glass_vertex(v.flags, mats)))).flatten().copied().collect();
                    if idx.is_empty() {
                        break 'mesh;
                    }
                    let vmax = idx.iter().copied().max().unwrap_or(0) + 1;
                    let size = wgpu::BlasTriangleGeometrySizeDescriptor { vertex_format: wgpu::VertexFormat::Float32x3, vertex_count: vmax, index_format: Some(wgpu::IndexFormat::Uint32), index_count: Some(idx.len() as u32), flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE };
                    let blas = new_blas_flags(device, "rt entity", vec![size.clone()], main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE));
                    let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rt entity indices"), contents: bytemuck::cast_slice(&idx), usage: wgpu::BufferUsages::BLAS_INPUT });
                    let look = mesh_look(&bufs.ent_vertices[base.min(bufs.ent_vertices.len())..], &idx);
                    fresh.insert(MainBlas::Entity(k));
                    self.ents.insert(k, EntAs { blas, size, index, first_vertex: base as u32, built: false, dynamic: false, look });
                }
                let dirty = self.ent_dirty.contains(&(e.first_index, e.base_vertex));
                if let Some(a) = self.ents.get_mut(&k) {
                    if !a.built {
                        builds.push(Which::Entity(k));
                        self.ent_dirty.remove(&(e.first_index, e.base_vertex));
                    } else if dirty {
                        if !whole && !turn_of(e.model.w_axis.truncate().length(), e.first_index ^ e.base_vertex as u32, self.frame) {
                            break 'mesh;
                        }
                        // moved vertices (a new skinned pose): rebuild within the frame's budget, the rest next frame
                        if dyn_verts > 0 && dyn_verts + a.size.vertex_count > DYNAMIC_BLAS_VERTICES {
                            st.dynamic_deferred += 1;
                            break 'mesh;
                        }
                        dyn_verts += a.size.vertex_count;
                        if !a.dynamic {
                            a.dynamic = true;
                            fresh.insert(MainBlas::Entity(k));
                            a.blas = new_blas_flags(device, "rt entity (moving)", vec![a.size.clone()], main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD));
                        }
                        builds.push(Which::Entity(k));
                        st.dynamic_builds += 1;
                        self.ent_dirty.remove(&(e.first_index, e.base_vertex));
                    }
                }
            }
            // (its BLAS stands after this frame's builds, or it stays dirty; None: nothing of it is solid)
            now_known.push((k, self.ents.get(&k).map(|a| a.look)));
        }
        // (dirty meshes not drawn this frame stay dirty: they are rebuilt when they are drawn again)
        st.blas_builds = builds.len() as u32;
        // (a TLAS must be built after every BLAS it uses: the plants' after a plant BLAS, the main one after any other)
        relay |= builds.iter().any(|b| matches!(b, Which::Plant(_) | Which::Dummy));
        if relay {
            self.pending = None;
            ready = None;
        }
        let main_blas_built = builds.iter().any(|b| !matches!(b, Which::Plant(_)));

        // --- top level
        let t1 = std::time::Instant::now();
        if relay {
            self.anchor = cam;
        }
        let off = cam - self.anchor;
        // the main TLAS: [dummy, terrain, entities], built only when its list changed
        let mut list = std::mem::take(&mut self.main_scratch);
        list.clear();
        list.push(MainInst { blas: MainBlas::Dummy, xf: mat3x4(Mat3::IDENTITY, Vec3::ZERO), data: KIND_TERRAIN << 22, mask: MASK_TERRAIN });
        for t in terrain {
            if let Some(Some(_)) = self.terrain.get(t.slot as usize) {
                list.push(MainInst { blas: MainBlas::Terrain(t.slot), xf: mat3x4(t.rot, t.center_rel + off), data: KIND_TERRAIN << 22 | (t.body & 7) << 19 | (t.slot & 0x7ffff), mask: MASK_TERRAIN });
                st.terrain += 1;
            }
        }
        for (e, &(k, look)) in ents.iter().zip(&now_known) {
            if let Some(look) = look {
                list.push(MainInst { blas: MainBlas::Entity(k), xf: mat3x4(Mat3::from_mat4(e.model), e.model.w_axis.truncate() + off), data: KIND_ENTITY << 22 | ent_custom(look, e.color), mask: MASK_ENTITY });
                st.entities += 1;
            }
        }
        // (those that wait are looked at again in the next frame)
        if !later.is_empty() {
            now_known.retain(|e| !later.contains(&e.0));
        }
        now_known.dedup_by_key(|e| e.0);
        self.known_ents = now_known;
        list.truncate(self.max_main);
        if let Some(c) = tlas_cap(list.len(), self.tlas.get().len(), MIN_MAIN, self.max_main) {
            self.tlas = make_tlas(device, "rt tlas", c, main_flags(device, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE));
            self.n_total = 0;
            self.main_list.valid = false;
            self.regroup = true;
        }
        let (dummy, ground, meshes, tlas) = (&self.dummy, &self.terrain, &self.ents, &mut self.tlas);
        let build_main = self.main_list.update(&mut list, &fresh, main_blas_built, |i, m| {
            let Some(m) = m else {
                tlas[i] = None;
                return;
            };
            let blas = match m.blas {
                MainBlas::Dummy => Some(dummy),
                MainBlas::Terrain(s) => ground.get(s as usize).and_then(|b| b.as_ref()),
                MainBlas::Entity(k) => meshes.get(&k).map(|a| &a.blas),
            };
            tlas[i] = blas.map(|b| wgpu::TlasInstance::new(b, m.xf, m.data, m.mask));
        });
        self.main_scratch = list;
        let n = self.main_list.places();
        for i in n..self.n_total {
            self.tlas[i] = None;
        }
        self.n_total = n;
        self.main_builds += build_main as u64;
        // the plants TLAS: [dummy, plants], laid again only when the tiles in reach changed
        if lay_later && !relay {
            // in the frame of the camera now (offset 0), put in when done
            for t in &mut laid.0 {
                t.pos -= off_now;
            }
            let (xf, lists) = lay_inputs(&self.tiles, tile_xf, &laid);
            let kinds = plant_kinds(&self.plants);
            let (tx, rx) = std::sync::mpsc::channel();
            crate::engine::frame_pool().spawn(move || {
                let _ = tx.send(lay_all(&xf, &lists, &kinds, plant_reach, Vec3::ZERO));
            });
            self.pending = Some(PendingLay { rx, anchor: cam, laid: std::mem::take(&mut laid), key });
        }
        let fill = if relay {
            for t in &mut laid.0 {
                t.pos -= off_now;
            }
            let (xf, lists) = lay_inputs(&self.tiles, tile_xf, &laid);
            // (on the frame's own threads: a few microseconds a plant, ~15,000 plants)
            let list = lay_all(&xf, &lists, &plant_kinds(&self.plants), plant_reach, off);
            self.laid = true;
            self.laid_key = key;
            self.laid_tiles = laid;
            Some(list)
        } else {
            ready
        };
        if let Some(list) = fill {
            relay = true;
            let need = 1 + list.len();
            if let Some(c) = tlas_cap(need.min(self.max_plants), self.tlas_plants.get().len(), MIN_PLANTS, self.max_plants) {
                self.tlas_plants = make_tlas(device, "rt tlas plants", c, wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE);
                self.plants_end = 1;
                self.regroup = true;
            }
            let cap = self.tlas_plants.get().len();
            self.tlas_plants[0] = Some(wgpu::TlasInstance::new(&self.dummy, mat3x4(Mat3::IDENTITY, Vec3::ZERO), KIND_TERRAIN << 22, MASK_TERRAIN));
            let mut n = 1usize;
            for &(ai, xf) in &list {
                if n >= cap {
                    break;
                }
                let Some(Some(p)) = self.plants.get(ai as usize) else { continue };
                self.tlas_plants[n] = Some(wgpu::TlasInstance::new(&p.blas, xf, KIND_PLANT << 22 | p.leaf_base, MASK_PLANT));
                n += 1;
            }
            for i in n..self.plants_end {
                self.tlas_plants[i] = None;
            }
            self.plants_end = n;
            log::debug!("ray tracing: plants laid again: {} in {} tiles", n - 1, self.laid_tiles.0.len());
            self.plant_lays += 1;
        }
        st.plants = (self.plants_end - 1) as u32;
        st.instances = (self.n_total + self.plants_end - 1) as u32;

        // --- record the builds
        let t2 = std::time::Instant::now();
        let vstride = std::mem::size_of::<Vertex>() as u64;
        let mut entries: Vec<wgpu::BlasBuildEntry> = vec![];
        for w in &builds {
            let (blas, tri) = match *w {
                Which::Dummy => (&self.dummy, vec![geo(&self.dummy_size, &self.dummy_vb, 0, 12, None)]),
                Which::Plant(ai) => {
                    let Some(p) = self.plants[ai].as_ref() else { continue };
                    (&p.blas, p.sizes.iter().zip(&p.ranges).map(|(s, r)| geo(s, bufs.veg_vb, p.first_vertex, vstride, Some((&self.veg_index, *r)))).collect())
                }
                Which::Terrain(s) => {
                    let Some(b) = self.terrain[s].as_ref() else { continue };
                    (b, vec![geo(&self.terrain_size, bufs.ground, s as u32 * crate::renderer::VC_VERTS as u32, crate::renderer::VC_VERT_BYTES as u64, Some((bufs.grid_ib, 0)))])
                }
                Which::Entity(k) => {
                    let Some(a) = self.ents.get(&k) else { continue };
                    (&a.blas, vec![geo(&a.size, bufs.ent_vb, a.first_vertex, vstride, Some((&a.index, 0)))])
                }
            };
            entries.push(wgpu::BlasBuildEntry { blas, geometry: wgpu::BlasGeometries::TriangleGeometries(tri) });
        }
        let mut tl: Vec<&wgpu::Tlas> = Vec::with_capacity(2);
        if build_main {
            tl.push(&self.tlas);
        }
        if relay {
            tl.push(&self.tlas_plants);
        }
        if !entries.is_empty() || !tl.is_empty() {
            enc.build_acceleration_structures(entries.iter(), tl);
        }
        drop(entries);
        for w in &builds {
            match *w {
                Which::Dummy => self.dummy_built = true,
                Which::Plant(ai) => {
                    if let Some(p) = self.plants[ai].as_mut() {
                        p.built = true;
                    }
                }
                Which::Terrain(_) => {}
                Which::Entity(k) => {
                    if let Some(a) = self.ents.get_mut(&k) {
                        a.built = true;
                    }
                }
            }
        }
        self.stats = st;
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f32() * 1000.0;
        let t3 = std::time::Instant::now();
        self.cpu_ms = [ms(t0, t1), ms(t1, t2), ms(t2, t3)];
    }
}

/// The plants of one tile in reach, as (archetype, TLAS transform) pairs: `kinds` per archetype (lies, varies its
/// build) or None when it is not traced; `off` the camera's offset against the TLAS frame.
fn lay_tile(x: &TileXf, list: &[Instance], kinds: &[Option<(bool, bool)>], plant_reach: f32, off: Vec3) -> Vec<(u16, [f32; 12])> {
    let trot = Mat3::from_cols(Vec3::new(x.r[0][0], x.r[0][1], x.r[0][2]), Vec3::new(x.r[1][0], x.r[1][1], x.r[1][2]), Vec3::new(x.r[2][0], x.r[2][1], x.r[2][2]));
    let o = Vec3::new(x.r[0][3], x.r[1][3], x.r[2][3]);
    let cam_l = trot.transpose() * (-o);
    let mut out = Vec::new();
    for i in list {
        let Some(Some((lies, build))) = kinds.get(i.arch() as usize) else { continue };
        if Vec3::from(i.pos).distance_squared(cam_l) > plant_reach * plant_reach {
            continue;
        }
        let (m, t) = plant_local(i, *lies, *build);
        out.push((i.arch() as u16, mat3x4(trot * m, trot * t + o + off)));
    }
    out
}

#[cfg(test)]
mod tests {
    use wgpu::util::DeviceExt;

    /// Moving meshes take turns with their rebuilds: near ones have every frame, none waits longer than three, and a crowd
    /// is spread evenly.
    #[test]
    fn moving_meshes_take_turns() {
        let mesh = |k: u32| k * 61_440;
        for f in 0..9 {
            assert!((0..50).all(|k| super::turn_of(8.0, mesh(k), f)));
            let (mid, far) = ((0..300).filter(|k| super::turn_of(30.0, mesh(*k), f)).count(), (0..300).filter(|k| super::turn_of(80.0, mesh(*k), f)).count());
            assert!((100..200).contains(&mid) && (60..140).contains(&far), "frame {f}: {mid} and {far} of 300");
        }
        for d in [30.0, 80.0] {
            assert!((0..300).all(|k| (5..8).any(|f| super::turn_of(d, mesh(k), f))));
        }
    }

    #[test]
    fn tlas_is_sized_to_what_it_holds() {
        use super::tlas_cap;
        // fits: kept
        assert_eq!(tlas_cap(600, 1024, 1024, 65536), None);
        assert_eq!(tlas_cap(1024, 1024, 1024, 65536), None);
        // too small: the next power of two
        assert_eq!(tlas_cap(1025, 1024, 1024, 65536), Some(2048));
        assert_eq!(tlas_cap(14_500, 4096, 4096, 262_144), Some(16_384));
        // never past the most, never below the least
        assert_eq!(tlas_cap(70_000, 65536, 1024, 65536), None);
        assert_eq!(tlas_cap(70_000, 32768, 1024, 65536), Some(65536));
        assert_eq!(tlas_cap(0, 1024, 1024, 65536), None);
        // mostly empty: shrunk, with room to grow again
        assert_eq!(tlas_cap(3000, 65536, 1024, 65536), Some(8192));
        assert_eq!(tlas_cap(100, 16384, 4096, 262_144), Some(4096));
        // a quarter used is not yet shrunk the next time round (no flip-flopping)
        let c = tlas_cap(3000, 65536, 1024, 65536).unwrap();
        assert_eq!(tlas_cap(3000, c, 1024, 65536), None);
        // a device that allows fewer than the least
        assert_eq!(tlas_cap(600, 512, 4096, 512), None);
    }

    #[test]
    fn only_what_was_freed_is_forgotten() {
        let freed = [(10, 6), (16, 3), (40, 9)];
        let gone: Vec<u32> = (0..60).filter(|&i| super::in_ranges(&freed, i)).collect();
        assert_eq!(gone, (10..19).chain(40..49).collect::<Vec<u32>>());
        assert!(!super::in_ranges(&[], 0));
    }

    #[test]
    fn last_frames_list_is_followed_past_changes() {
        use super::*;
        let known: Vec<KnownEnt> = (0..10u32).map(|i| ((i, 0, 3), Some(MeshLook { mean: [i as f32; 4], windows: false }))).collect();
        let mut along = Along::new(&known);
        // two that left (3 and 4), and then 7 and 8
        let found: Vec<Option<f32>> = [0, 1, 2, 5, 6, 9].iter().map(|&i| along.find((i, 0, 3)).map(|f| f.1.unwrap().mean[0])).collect();
        assert_eq!(found, [Some(0.0), Some(1.0), Some(2.0), Some(5.0), Some(6.0), Some(9.0)]);
        // the same mesh with another number of indices is another one
        assert!(Along::new(&known).find((0, 0, 6)).is_none());
        // hundreds that left at once, new ones between, and the dissolving ones, whose order starts again
        let all = |l: &[u32]| -> Vec<KnownEnt> { l.iter().map(|&i| ((i, 0, 3), None)).collect() };
        let known = all(&(0..500).chain(100..300).collect::<Vec<u32>>());
        let mut along = Along::new(&known);
        for (i, there) in [(3, true), (400, true), (499, true), (900, false), (50, false), (101, true), (290, true), (299, true), (300, false)] {
            assert_eq!(along.find((i, 0, 3)).is_some(), there, "{i}");
        }
        // one that is new among the solid ones and dissolved last frame does not lead astray
        let known = all(&[1, 2, 5, 6, 3, 4]);
        let mut along = Along::new(&known);
        for (i, there) in [(1, true), (3, false), (5, true), (6, true), (3, true), (4, true)] {
            assert_eq!(along.find((i, 0, 3)).is_some(), there, "{i}");
        }
    }

    /// How long the list of a big city takes when nothing moves: `cargo test --release main_list_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn main_list_speed() {
        use super::*;
        let ents: Vec<EntInst> = (0..10_400u32).map(|i| EntInst { first_index: i / 12 * 300, index_count: 300, base_vertex: (i / 12 * 200) as i32, model: Mat4::from_translation(Vec3::new(i as f32, 0.0, 1.0)), color: [0.5, 0.6, 0.7, 0.0] }).collect();
        let (mut ml, none) = (MainList::default(), FxHashSet::default());
        let mut best = f32::MAX;
        for _ in 0..200 {
            let t = std::time::Instant::now();
            let mut list: Vec<MainInst> = ents.iter().map(|e| MainInst { blas: MainBlas::Entity((e.first_index, e.base_vertex, e.index_count)), xf: mat3x4(Mat3::from_mat4(e.model), e.model.w_axis.truncate()), data: ent_custom(MeshLook { mean: [0.4, 0.5, 0.6, 1.0], windows: false }, e.color), mask: MASK_ENTITY }).collect();
            ml.update(&mut list, &none, false, |_, _| {});
            best = best.min(t.elapsed().as_secs_f32() * 1000.0);
        }
        println!("main list of {} entities: {best:.3} ms", ents.len());
    }

    #[test]
    fn main_tlas_is_built_only_when_its_list_changes() {
        use super::{MainBlas, MainInst, MainList};
        let inst = |slot: u32, x: f32| MainInst { blas: MainBlas::Terrain(slot), xf: [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], data: slot, mask: 1 };
        let mut m = MainList::default();
        let none = Default::default();
        // the places written for a list, None when nothing has to be built
        let mut run = |m: &mut MainList, l: &[MainInst], fresh: &rustc_hash::FxHashSet<MainBlas>, built: bool| {
            let (mut l, mut put) = (l.to_vec(), vec![]);
            let build = m.update(&mut l, fresh, built, |i, m| put.push(if m.is_some() { i as i32 } else { -(i as i32) }));
            assert!(l.is_empty());
            build.then_some(put)
        };
        // the first list is always built, and is kept
        let two = [inst(0, 1.0), inst(1, 2.0)];
        assert_eq!(run(&mut m, &two, &none, false), Some(vec![0, 1]));
        assert_eq!(m.built.len(), 2);
        // the same list again, or one that differs by rounding: nothing to build
        assert_eq!(run(&mut m, &two, &none, false), None);
        assert_eq!(run(&mut m, &[inst(0, 1.0004), inst(1, 2.0)], &none, false), None);
        // (rounding does not add up: what is compared with is what was built)
        assert_eq!(run(&mut m, &[inst(0, 1.0012), inst(1, 2.0)], &none, false), Some(vec![0]));
        // one of its BLASes was built this frame, or is a new object
        assert_eq!(run(&mut m, &two, &none, true).map(|p| p.len()), Some(1));
        assert_eq!(run(&mut m, &two, &[MainBlas::Terrain(1)].into_iter().collect(), true), Some(vec![1]));
        // an instance that moves, one more, one fewer, another BLAS: built, and only what differs is written
        for (new, put) in [
            (vec![inst(0, 1.0), inst(1, 2.5)], vec![1]),
            (vec![inst(0, 1.0), inst(1, 2.5), inst(2, 0.0)], vec![2]),
            (vec![inst(0, 1.0)], vec![-1, -2]),
            (vec![MainInst { blas: MainBlas::Dummy, ..inst(0, 1.0) }], vec![0]),
        ] {
            assert_eq!(run(&mut m, &new, &none, false), Some(put));
            assert_eq!(m.built.iter().flatten().copied().collect::<Vec<_>>(), new);
        }
        // a TLAS made again: everything
        m.valid = false;
        assert_eq!(run(&mut m, &two, &none, false), Some(vec![0, 1]));
    }

    /// Entities in the order of `ent_draw::select`; the same ones wherever they stand in the TLAS.
    #[test]
    fn a_crowd_that_comes_and_goes_moves_nobody_else() {
        use super::*;
        let inst = |mesh: u32, x: f32| MainInst { blas: MainBlas::Entity((mesh, 0, 3)), xf: [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], data: mesh, mask: 1 };
        let (mut m, none) = (MainList::default(), FxHashSet::default());
        let mut tlas: Vec<Option<MainInst>> = vec![None; 4096];
        let mut seed = 7u32;
        let mut roll = |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % n
        };
        for frame in 0..400 {
            let mut list = vec![MainInst { blas: MainBlas::Dummy, ..inst(0, 0.0) }];
            list.extend((0..5 + roll(3)).map(|i| MainInst { blas: MainBlas::Terrain(roll(40)), ..inst(i, 1.0) }));
            // houses, umbrellas (one mesh, more or fewer in every frame), houses again, and some that dissolve
            let crowd = if frame % 50 == 49 { 0 } else { 100 + roll(60) };
            list.extend((0..500).map(|i| inst(i, i as f32)));
            list.extend((0..crowd).map(|i| inst(500, i as f32)));
            list.extend((501..1000).map(|i| inst(i, i as f32)));
            list.extend((0..roll(30)).map(|i| inst(i * 7, 0.5)));
            let (mut l, mut writes) = (list.clone(), 0);
            m.update(&mut l, &none, false, |i, x| {
                tlas[i] = x.copied();
                writes += 1;
            });
            assert!(frame == 0 || writes < 240, "frame {frame}: {writes} places written");
            let there = |l: &mut dyn Iterator<Item = MainInst>| {
                let mut v: Vec<String> = l.map(|x| format!("{x:?}")).collect();
                v.sort();
                v
            };
            assert_eq!(there(&mut tlas.iter().flatten().copied()), there(&mut list.into_iter()), "frame {frame}");
            assert!(tlas[m.places()..].iter().all(|x| x.is_none()));
            assert_eq!(m.built.iter().filter(|x| x.is_none()).count(), m.holes.len());
        }
        // closed up when most of it has gone: what is past its end is the caller's to clear
        let mut few = vec![inst(1, 0.0), inst(2, 0.0)];
        m.update(&mut few.clone(), &none, false, |_, _| {});
        assert!(m.update(&mut few, &none, false, |i, x| assert!(i < 2 && x.is_some())));
        assert_eq!(m.places(), 2);
    }

    #[test]
    fn plants_are_laid_again_only_when_tiles_in_reach_change() {
        use super::{LaidTile, LaidTiles};
        use glam::Vec3;
        let t = |slot: u32, ver: u64, x: f32| LaidTile { slot, ver, pos: Vec3::new(x, 10.0, -5.0), rot: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
        let a = LaidTiles(vec![t(3, 7, 100.0), t(9, 2, -40.0)]);
        // float noise in where a tile stands (the camera moved) does not count
        assert!(a.same_as(&LaidTiles(vec![t(3, 7, 100.0 + 1e-3), t(9, 2, -40.0 - 2e-3)])));
        // a tile that really moved, got new instances, came or went does
        assert!(!a.same_as(&LaidTiles(vec![t(3, 7, 100.02), t(9, 2, -40.0)])));
        assert!(!a.same_as(&LaidTiles(vec![t(3, 8, 100.0), t(9, 2, -40.0)])));
        assert!(!a.same_as(&LaidTiles(vec![t(3, 7, 100.0)])));
        assert!(!a.same_as(&LaidTiles(vec![t(3, 7, 100.0), t(9, 2, -40.0), t(11, 1, 0.0)])));
        assert!(!a.same_as(&LaidTiles(vec![t(3, 7, 100.0), t(10, 2, -40.0)])));
        // or turned (a felled tree's slot while it falls)
        let mut r = t(9, 2, -40.0);
        r.rot[1] = 0.01;
        assert!(!a.same_as(&LaidTiles(vec![t(3, 7, 100.0), r])));
        assert!(LaidTiles::default().same_as(&LaidTiles(vec![])));
    }

    #[test]
    fn lay_tile_keeps_plants_in_reach() {
        use glam::{DMat3, DVec3, Vec3};
        // a tile 50 m east of the camera, unturned; a traced plant at its origin, one 300 m out, one untraced
        let x = crate::forest::TileXf::new(DMat3::IDENTITY, DVec3::new(50.0, 0.0, 0.0));
        let near = crate::forest::Instance::new(Vec3::ZERO, 0, 0.0, 1.0);
        let far = crate::forest::Instance::new(Vec3::new(300.0, 0.0, 0.0), 0, 0.0, 1.0);
        let other = crate::forest::Instance::new(Vec3::new(1.0, 0.0, 0.0), 1, 0.0, 1.0);
        let kinds = [Some((false, false)), None];
        let out = super::lay_tile(&x, &[near, far, other], &kinds, 100.0, Vec3::new(0.0, 0.0, 2.0));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, 0);
        // translation: tile origin plus the offset against the TLAS frame
        let o = Vec3::new(out[0].1[3], out[0].1[7], out[0].1[11]);
        assert!((o - Vec3::new(50.0, 0.0, 2.0)).length() < 1e-3, "{o}");
    }

    #[test]
    fn plant_transform_matches_the_shader() {
        // yaw a quarter turn: +X goes to +Z (veg.wgsl: rp.z = x sn + z cs)
        let i = crate::forest::Instance::new(glam::Vec3::new(1.0, 2.0, 3.0), 0, 0.25, 1.0);
        let (m, t) = super::plant_local(&i, false, false);
        let p = m * glam::Vec3::X * (1.0 / i.scale()) + t;
        assert!((p - glam::Vec3::new(1.0, 2.0, 4.0)).length() < 1e-3, "{p}");
        // tilt_rot takes +Y to g
        let g = glam::Vec3::new(0.3, 1.0, -0.2).normalize();
        assert!((super::tilt_mat(g) * glam::Vec3::Y - g).length() < 1e-5);
        // halves
        assert_eq!(super::f16_bits(1.0), 0x3c00);
        assert_eq!(super::f16_bits(0.5), 0x3800);
        assert_eq!(super::f16_bits(0.0), 0);
    }

    /// What a reflection ray shows of an entity: its mesh's mean colour tinted by its own, and its glow, packed into
    /// the 22 free bits of its instance's custom data (decoded as rt.wgsl rt_entity_albedo does).
    #[test]
    fn entity_reflection_colour_packs() {
        use crate::treegen::Vertex;
        let v = |p: [f32; 3], c: [u8; 4], m: u32| Vertex { pos: p, normal: 0, color: u32::from_le_bytes(c), uv: [0.0; 2], flags: m };
        // a red triangle of area 2 and a white one of area 0.5 (plain materials: the entity colour tints all of it)
        let verts = [v([0.0, 0.0, 0.0], [255, 0, 0, 255], 0), v([2.0, 0.0, 0.0], [255, 0, 0, 255], 0), v([0.0, 2.0, 0.0], [255, 0, 0, 255], 0), v([0.0, 0.0, 1.0], [255, 255, 255, 255], 0), v([1.0, 0.0, 1.0], [255, 255, 255, 255], 0), v([0.0, 1.0, 1.0], [255, 255, 255, 255], 0)];
        let look = super::mesh_look(&verts, &[0, 1, 2, 3, 4, 5]);
        let m = look.mean;
        assert!((m[0] - 1.0).abs() < 1e-5 && (m[1] - 0.2).abs() < 1e-5 && (m[3] - 1.0).abs() < 1e-5, "{m:?}");
        let c = super::ent_custom(look, [0.5, 1.0, 1.0, 4.0]);
        assert!(c < 1 << 22);
        assert_eq!((c >> 17) & 1, 0, "no windows");
        let rgb = [((c & 31) as f32 / 31.0).powi(2), (((c >> 5) & 63) as f32 / 63.0).powi(2), (((c >> 11) & 63) as f32 / 63.0).powi(2)];
        assert!((rgb[0] - 0.5).abs() < 0.03 && (rgb[1] - 0.2).abs() < 0.03 && (rgb[2] - 0.2).abs() < 0.03, "{rgb:?}");
        let glow = (((c >> 18) & 15) as f32 * 0.5).powi(2);
        assert!((glow - 4.0).abs() < 0.01, "{glow}");
        // the building kit's materials (32 and up) are tinted by the vertex alpha only
        let kit = [v([0.0, 0.0, 0.0], [200, 200, 200, 0], 40), v([1.0, 0.0, 0.0], [200, 200, 200, 0], 40), v([0.0, 1.0, 0.0], [200, 200, 200, 0], 40)];
        let look = super::mesh_look(&kit, &[0, 1, 2]);
        assert!(look.mean[3].abs() < 1e-5 && !look.windows);
        let c = super::ent_custom(look, [0.0, 0.0, 0.0, 0.0]);
        assert!(((c & 31) as f32 / 31.0).powi(2) > 0.55, "untinted kit colour lost");
        // a mesh with no area falls back to grey
        assert_eq!(super::mesh_look(&kit, &[0, 0, 1]).mean, [0.5, 0.5, 0.5, 1.0]);
        // glass (a curtain wall's pale tint) counts dark: a reflected glass tower is not a pale blue wall
        let glass = [v([0.0, 0.0, 0.0], [140, 158, 168, 0], 41), v([1.0, 0.0, 0.0], [140, 158, 168, 0], 41), v([0.0, 1.0, 0.0], [140, 158, 168, 0], 41)];
        let m = super::mesh_look(&glass, &[0, 1, 2]).mean;
        assert!(m[0] < 0.1 && m[1] < 0.1 && m[2] < 0.12, "{m:?}");
        // a tower's wall 20 m high: rows of windows, and the colour is that of the wall between them
        let f = crate::architect::kit::M_FACADE;
        let tower = [v([0.0, 0.0, 0.0], [180, 160, 140, 0], f), v([9.0, 0.0, 0.0], [180, 160, 140, 0], f), v([0.0, 20.0, 0.0], [180, 160, 140, 0], f)];
        let look = super::mesh_look(&tower, &[0, 1, 2]);
        assert!(look.windows && (look.mean[0] - 180.0 / 255.0).abs() < 1e-3 && look.mean[3] == 0.0, "{look:?}");
        assert_eq!((super::ent_custom(look, [1.0, 1.0, 1.0, 0.0]) >> 17) & 1, 1);
        // the shader reads the bits where this puts them
        let rt = include_str!("../shaders/rt.wgsl");
        assert!(rt.contains("vec3f(f32(c & 31u) / 31.0, f32((c >> 5u) & 63u) / 63.0, f32((c >> 11u) & 63u) / 63.0)") && rt.contains("((c >> 17u) & 1u)"), "rt_entity_look out of step with ent_custom");
    }

    /// The share of a wet surface's reflection that its film of water traces (lighting.wgsl rt_refl_film): a wet
    /// road a lot, wet turf a little, walls and window frames (upright, the rain runs off) nothing, snow nothing.
    #[test]
    fn wet_film_reflection_weight() {
        use super::refl_film;
        // a soaked level road (film 1, holds a film well)
        let road = refl_film(1.0, 1.0, 1.0, 0.0);
        assert!(road > 0.99, "{road}");
        // soaked turf: a sheen at most
        let turf = refl_film(1.0, 0.1, 1.0, 0.0);
        assert!(turf <= 0.1 && turf > 0.0, "{turf}");
        // brick paving: some
        let brick = refl_film(1.0, 0.35, 1.0, 0.0);
        assert!(brick < 0.4, "{brick}");
        // a wall, a window frame's face, a grass embankment at 45 degrees
        assert_eq!(refl_film(1.0, 1.0, 0.0, 0.0), 0.0);
        assert_eq!(refl_film(1.0, 1.0, 0.5, 0.0), 0.0);
        assert!(refl_film(1.0, 0.1, 0.7071, 0.0) < 0.05);
        // dry, or under snow
        assert_eq!(refl_film(0.0, 1.0, 1.0, 0.0), 0.0);
        assert_eq!(refl_film(1.0, 1.0, 1.0, 1.0), 0.0);
        // the shader's function is this one, and lit() judges glossiness by the dry roughness (rain alone traces
        // only through the film)
        let l = include_str!("../shaders/lighting.wgsl");
        assert!(l.contains("return clamp(film * hold, 0.0, 1.0) * smoothstep(0.55, 0.9, face_up) * (1.0 - snowy);"), "rt_refl_film out of step with refl_film");
        assert!(l.contains("let w_dry = rt_refl_weight(rough_dry, dist);"), "lit traces by the wet roughness again");
        // it never exceeds 1 or the film itself
        for f in [0.0, 0.3, 0.7, 1.0] {
            for h in [0.0, 0.5, 1.0, 1.5] {
                let w = refl_film(f, h, 1.0, 0.0);
                assert!((0.0..=1.0).contains(&w) && w <= f.max(0.0) * h.max(1.0) + 1e-6);
            }
        }
    }

    /// Every scene module must still parse and validate with the ray tracing code in place of the stub (CPU only).
    #[test]
    fn rt_shaders_validate() {
        use wgpu::naga;
        let postfx = crate::hdr::with_hdr(include_str!("../shaders/postfx.wgsl"));
        for (name, src) in [
            ("terrain", include_str!("../shaders/terrain.wgsl")),
            ("veg", include_str!("../shaders/veg.wgsl")),
            ("grass", include_str!("../shaders/grass.wgsl")),
            ("water", include_str!("../shaders/water.wgsl")),
            ("entity", crate::renderer::ENTITY_WGSL),
            ("sky", include_str!("../shaders/sky.wgsl")),
            ("postfx", postfx.as_str()),
            ("cloud_shadow", include_str!("../shaders/cloud_shadow.wgsl")),
            ("particle", include_str!("../shaders/particle.wgsl")),
            ("precip", include_str!("../shaders/precip.wgsl")),
            ("denoise", include_str!("../shaders/denoise.wgsl")),
        ] {
            let planet = include_str!("../shaders/planet.wgsl");
            let planet = if src.contains("var<storage, read> gully_data") || src.contains("fn water_vs(") { planet.replace(crate::renderer::GULLY_INLINE_ON, crate::renderer::GULLY_INLINE_OFF) } else { planet.to_string() };
            let plain = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), planet, include_str!("../shaders/lighting.wgsl"), src);
            for code in [super::Code::Rays, super::Code::Hits] {
                let full = super::rt_source(&plain, code);
                assert!(full.contains("enable wgpu_ray_query;") && full.contains("rt_tlas"), "{name}: stub not replaced");
                assert!(full.contains("fn rt_reflection(") && !full.contains("ground_gap: f32) -> vec4f { return"), "{name}: reflection stub left in");
                // (the plants' and the grass's modules leave reflections out; the rest keep them)
                assert_eq!(full.contains(super::RT_REFLECT_ON), !matches!(name, "veg" | "grass"), "{name}: RT_REFLECT");
                assert_eq!(full.contains("getCommittedHitVertexPositions") && full.contains("ray_query<vertex_return>"), code == super::Code::Hits, "{name}: triangles returned");
                let module = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name} {code:?}: {}", e.emit_to_string(&full)));
                let mut v = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
                v.validate(&module).unwrap_or_else(|e| panic!("{name} {code:?}: {}", e.emit_to_string(&full)));
            }
        }
    }

    /// One triangle in a BLAS, one TLAS instance, a compute shader that shoots rays at it.
    #[test]
    #[ignore]
    fn ray_query_smoke() {
        let _gpu = crate::robust::gpu_test();
        let instance = crate::robust::gpu_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).expect("adapter");
        assert!(adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY), "no ray query on {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
            required_limits: wgpu::Limits::default().using_minimum_supported_acceleration_structure_values(),
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .expect("device");
        let verts: [f32; 9] = [-1.0, 0.0, -1.0, 1.0, 0.0, -1.0, 0.0, 0.0, 1.0];
        let idx: [u32; 3] = [0, 1, 2];
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::BLAS_INPUT });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&idx), usage: wgpu::BufferUsages::BLAS_INPUT });
        let size = wgpu::BlasTriangleGeometrySizeDescriptor { vertex_format: wgpu::VertexFormat::Float32x3, vertex_count: 3, index_format: Some(wgpu::IndexFormat::Uint32), index_count: Some(3), flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE };
        let blas = super::new_blas(&device, "t", vec![size.clone()]);
        let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor { label: None, max_instances: 4, flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE, update_mode: wgpu::AccelerationStructureUpdateMode::Build });
        // raised 2 m, custom data 7
        tlas[0] = Some(wgpu::TlasInstance::new(&blas, super::mat3x4(glam::Mat3::IDENTITY, glam::Vec3::new(0.0, 2.0, 0.0)), 7, 0xff));
        let out = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let src = r#"
enable wgpu_ray_query;
@group(0) @binding(0) var acc: acceleration_structure;
@group(0) @binding(1) var<storage, read_write> out: array<vec4f, 4>;
@compute @workgroup_size(1)
fn main() {
    var rq: ray_query;
    rayQueryInitialize(&rq, acc, RayDesc(0u, 0xffu, 0.01, 100.0, vec3f(0.0, 10.0, 0.0), vec3f(0.0, -1.0, 0.0)));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    out[0] = vec4f(f32(h.kind), h.t, f32(h.instance_custom_data), f32(h.primitive_index));
    var rq2: ray_query;
    rayQueryInitialize(&rq2, acc, RayDesc(0u, 0xffu, 0.01, 100.0, vec3f(5.0, 10.0, 0.0), vec3f(0.0, -1.0, 0.0)));
    rayQueryProceed(&rq2);
    let h2 = rayQueryGetCommittedIntersection(&rq2);
    out[1] = vec4f(f32(h2.kind), h2.t, 0.0, 0.0);
}
"#;
        let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &m, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() }, wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() }],
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.build_acceleration_structures(
            &[wgpu::BlasBuildEntry { blas: &blas, geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry { size: &size, vertex_buffer: &vb, first_vertex: 0, vertex_stride: 12, index_buffer: Some(&ib), first_index: Some(0), transform_buffer: None, transform_buffer_offset: None }]) }],
            [&tlas],
        );
        {
            let mut p = enc.begin_compute_pass(&Default::default());
            p.set_pipeline(&pipe);
            p.set_bind_group(0, &bg, &[]);
            p.dispatch_workgroups(1, 1, 1);
        }
        enc.copy_buffer_to_buffer(&out, 0, &read, 0, 64);
        queue.submit([enc.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let v: Vec<f32> = bytemuck::cast_slice(&read.slice(..).get_mapped_range().unwrap()).to_vec();
        assert_eq!(v[0], 1.0, "hit kind");
        assert!((v[1] - 8.0).abs() < 1e-3, "t {}", v[1]);
        assert_eq!(v[2], 7.0);
        assert_eq!(v[4], 0.0, "miss");
    }
}
