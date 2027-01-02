//! wgpu renderer: GPU-driven vegetation, CDLOD terrain, cascaded shadows,
//! physically based sky, water, MSAA + alpha-to-coverage, HDR post.

use crate::forest::{Instance, TileXf, Upload, TILE_CAP};
use crate::terrain::{Node, GRID};
use crate::treegen::{Archetype, Mesh, Vertex};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const MAX_ARCH: usize = 80; // must match cull.wgsl (64 archetypes, then the large animals' lists: beasts.rs)
/// Where the heights of the ground round the camera lie in the archetype table, behind the large animals' rigs, and
/// how many a side (common.wgsl HG_AT, HG_N; worked out by grass.wgsl `herd_ground`)
const HERD_AT: usize = MAX_ARCH + crate::beasts::KINDS * crate::beasts::RIG_VEC4 / 4;
const HERD_N: usize = 192;
/// The camera goes this far (m) before they are worked out anew
const HERD_STEP: f32 = 12.0;
/// The first of the large animals' lists, one to a kind (ARCH_BEAST in common.wgsl).
const ARCH_BEAST: usize = 64;
pub const NUM_VIEWS: usize = 5;
pub const NUM_SLOTS: usize = NUM_VIEWS * MAX_ARCH * 4;
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The stamps buffer starts with room for the header, the lakes and volcanoes, and a few hundred edits.
const STAMPS_BUF_MIN: u64 = 64 * 1024;
/// size of the `Planets` uniform block: 8 bodies, 96 recipe layers, the grass node and cell
/// Size of the `BiomeVary` uniform block of shaders/planet.wgsl: per body and biome table cell `VARY_VEC4` vec4s.
pub const VARY_SIZE: u64 = (8 * crate::biomes::LUT_CELLS * crate::biomes::VARY_VEC4 * 16) as u64;
pub const PLANETS_SIZE: u64 = 8 * 272 + 96 * 64 + 64 + 16 + 8 * (crate::biomes::LUT_CELLS * crate::biomes::LUT_VEC4 * 16) as u64 + (crate::biomes::GRID * crate::biomes::GRID * 16) as u64; // (ground agent) + climate fields per body, the biome table, the terrain shape fields and one per-biome shape table
const MAX_NODES: usize = 8192;
/// (vegetation) The gully bake (gully_bake.wgsl): nodes kept at a time, texels a node (its 33 x 33 grid), where the
/// texels start in the table (after a place for each of MAX_NODES terrain and MAX_NODES shadow nodes, four to an
/// entry), and the largest grid cell of a node that gets them: a node with wider cells is drawn too far off for any
/// gully to show (gully_fade in planet.wgsl: none from 8 km; a node 32 cells wide is drawn from 3 widths away).
const GULLY_SLOTS: usize = 1536;
/// The ground cache (terrain.wgsl): nodes kept at most, vertices a node, bytes a vertex (9 vec4f).
const VC_SLOTS: usize = 2048;
pub(crate) const VC_VERTS: usize = 33 * 33;
pub(crate) const VC_VERT_BYTES: usize = 9 * 16;
/// places in the water's bed cache, and the bytes of a vertex there (4 vec4f)
const WC_SLOTS: usize = 1024;
const WC_VERT_BYTES: usize = 64;
const VC_NO_SLOT: u32 = u32::MAX;
/// A node's kept vertices are worked out again when the camera has moved this share of the distance to it (the
/// noise detail a vertex drops with distance has then changed by as much) ...
const VC_MOVE_DIST: f32 = 0.03;
/// ... or this share of the width of the node's CDLOD morph band (the morph has then changed by as much).
const VC_MOVE_MORPH: f32 = 0.06;
/// ... a smaller node counting as one of this size (m): the smallest would else be worked out at every metre of a flight.
const VC_MOVE_SIZE: f32 = 30.0;
const GULLY_TEXELS: usize = 33 * 33;
const GULLY_TEXELS_AT: usize = 2 * MAX_NODES / 4;
const GULLY_NO_SLOT: u32 = u32::MAX;
const GULLY_MAX_CELL: f32 = 70.0;
const MAX_GLYPHS: usize = 16384;
/// side of the minimap texture: the most cells a minimap can have
pub const MINIMAP_TEX: u32 = 384;
const SKY_W: u32 = 256;
const SKY_H: u32 = 128;
const PASS_STRIDE: u64 = 256;
/// The pass uniforms of the local lights' shadow map faces start here (one per layer, local_shadows.rs).
const PASS_LOCAL: u64 = 8;
/// Top-down sky occlusion map: resolution and half extent in metres.
const SKY_MAP_RES: u32 = 1024;
const SKY_MAP_HALF: f32 = 160.0;
const SKY_MAP_TOP: f32 = 400.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cascade_vp: [[[f32; 4]; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub fog: [f32; 4],
    pub screen: [f32; 4],
    pub lod: [f32; 4],
    pub world: [f32; 4],
    pub cascade_splits: [f32; 4],
    pub misc: [f32; 4],
    pub frustum: [[f32; 4]; 6],
    // --- filled by the renderer (temporal reprojection)
    pub prev_view_proj: [[f32; 4]; 4],
    pub cam_delta: [f32; 4],
    pub jitter: [f32; 4],
    // --- filled by the engine (see shaders/common.wgsl for the meaning of each component)
    pub post: [f32; 4],
    pub light: [f32; 4],
    pub light2: [f32; 4],
    pub light3: [f32; 4],
    // --- filled by the renderer (sky occlusion map)
    pub sky_vp: [[f32; 4]; 4],
    pub sky_occ: [f32; 4],
    // planet additions (see shaders/common.wgsl)
    pub planet: [f32; 4],
    pub space: [f32; 4],
    pub inertial: [[f32; 4]; 3],
    /// x = art style id (see `settings::STYLES`), y = how dark the night is (0 day .. 1 deep night).
    pub style: [f32; 4],
    /// xyz = direction to the star even when it is below the horizon, w = its intensity for the sky.
    pub sun_true: [f32; 4],
    /// x = season 0..4 (0 spring, 1 summer, 2 autumn, 3 winter), y = spring freshness, z = grass gone to straw,
    /// w = grass height against summer (`settings::season_uniform`).
    pub season: [f32; 4],
    /// `season_uniform` of the northern and of the southern hemisphere (the terrain works out its own place's
    /// season from them, `settings::season_place`).
    pub season_n: [f32; 4],
    pub season_s: [f32; 4],
    /// at the camera: x tropical dry season (times the climate's share), y winter snow lying, z temper, w 0
    pub season_c: [f32; 4],
    /// `settings::season_hemisphere` of the north and of the south: dry phase north, south, winter north, south
    pub season_x: [f32; 4],
    /// the swell (`swell::phases`): how far each of its four waves has run, in cycles (0..1)
    pub swell: [f32; 4],
    /// x the surf's phase (cycles, 0..1), y the `wind` setting, zw 0
    /// (z: how much of a lit town lies round the camera at night, `architect::agent::city_light`)
    pub swell2: [f32; 4],
    /// Where the player has walked lately, oldest first, with the player's place now last while on foot, for the
    /// large animals' flight from the player (veg.wgsl gz_flight): xyz the place relative to the camera in the render
    /// frame, w seconds since (1e9 = unused, and so is every entry after it). The renderer fills it
    /// (`Renderer::scare`).
    pub scare: [[f32; 4]; SCARE_POINTS],
    /// Sky effects: x wet air, the rain now or lately (0..1: it fades over some minutes once the rain stops; the
    /// rainbow), y the weather clock (days, wrapped: `weather::clock`), z the angle the fronts have drifted, w 0
    pub sky_fx: [f32; 4],
    /// Weather by place: x 1 when each place has its own weather (`Settings::weather_regional`), 0 when the
    /// settings cover the planet; y the camera's climate moisture, z its coldness (`weather::coldness`)
    pub weather: [f32; 4],
    /// The sea stacks (and the piers of sea arches) nearest the camera, for the surf round them (water.wgsl
    /// stack_surf), two rows each: xyz the foot at the water line relative to the camera in the render frame, w its
    /// radius there; xyz the way out to sea (0 for none), w its height (0 ends the list).
    pub stacks: [[f32; 4]; 2 * STACK_SLOTS],
    /// Ray tracing (raytrace.rs, rt.wgsl): x 1 = sun shadows traced, y how far plants cast traced shadows (m),
    /// z tan of the sun's angular radius, w longest shadow ray (m). Filled in by the renderer.
    pub rt: [f32; 4],
    /// xyz: add to a render-frame point to get it in the acceleration structure's frame. Filled in by the renderer.
    pub rt_off: [f32; 4],
    /// Global illumination (rt.wgsl gi_ambient): x 1 = on, y bounce strength, z the finest probe spacing (m), w the
    /// first probe to refresh (filled in by the renderer). (rt_off w carries the probes to refresh a frame to the
    /// renderer, which puts the debug view there.)
    pub gi: [f32; 4],
    /// Ray-traced shadow denoiser (denoise.rs): x 1 = the shaders read last frame's denoised sun visibility, y the
    /// temporal blend floor, z 1 = the denoiser runs this frame, w 0. x and z are filled in by the renderer.
    pub denoise: [f32; 4],
    /// Wet weather (`weather::Wetness`, Settings::wetness / puddles / glass_refraction): x how wet open surfaces are,
    /// y how full the puddles are (0 with puddles off), z the rain falling now (drops ring the puddles), w 1 = clear
    /// glass is drawn in the glass pass (the renderer sets 0 where there is none this frame).
    pub wet: [f32; 4],
    /// HDR output (hdr.rs, shaders/hdr.wgsl): x 0 SDR, 1 scRGB, 2 HDR10; y headroom (peak / paper white); z paper white
    /// (nits). Filled in by the renderer, for frames drawn to an HDR window only.
    pub hdr: [f32; 4],
    /// Cloud shadows (cloudshadow.rs `uniform`): x half the map's side (m), y how dark (0 = off), z texels, w 0.
    pub cshadow: [f32; 4],
    /// Shading models of characters and props (lighting.wgsl): x 1 = skin subsurface scattering (`skin_sss`), y 1 =
    /// hair highlights (`hair_shading`), z 1 = clear coat and sheen layers (`material_layers`),
    /// w how far off lightning strikes (m, negative: inside the cloud, `Engine::strike`).
    pub shade: [f32; 4],
    /// Shadows of local lights (local_shadows.rs): x 0 off, 1 ray traced, 2 shadow maps (the engine puts 1 for on, the
    /// renderer what the GPU and this frame allow); y how many lights a pixel shadows (rays); z lights with maps; w 0.
    pub lshadow: [f32; 4],
    /// Ray-traced reflections (rt.wgsl): x 1 = on (`rt_reflections`), y the roughness limit
    /// (`rt_reflection_roughness`), z the distance (m, `rt_reflection_distance`), w 1 = plants in them
    /// (`rt_reflection_plants`).
    pub rtr: [f32; 4],
    /// Sunlight or moonlight at the height of the clouds and of the cirrus (rgb, colour times strength).
    pub cloud_sun: [f32; 4],
    pub cirrus_sun: [f32; 4],
    /// The roofed space round the camera (shelter.rs): no rain or snow is drawn inside it.
    pub dry: [[f32; 4]; 3],
    /// Rows that take a place relative to the camera to its x and z in the body's site frame (`Site::place_rows`).
    pub place: [[f32; 4]; 2],
    /// Fallen snow (`weather::Snowpack`): x metres of it on open ground, y how white it makes streets 0..1, z how far it
    /// is thawing 0..1, w 0.
    pub snowpack: [f32; 4],
}

impl Globals {
    /// What the kept ground, water bed and grass depend on in `world`: radius, water level and seed. Not how built up the
    /// place is (`world[3]`), which changes with every step in a town: with it in the key all of the ground was worked
    /// out again in each of those frames.
    fn world_key(&self) -> [u32; 3] {
        [self.world[0].to_bits(), self.world[1].to_bits(), self.world[2].to_bits()]
    }
}

/// How many sea stacks the water knows about at once.
pub const STACK_SLOTS: usize = 12;

/// Slots in Globals::scare (common.wgsl SCARE_N): the places of the player's recent path the animals remember, the
/// player's place now, and a sphere round them all. The places are a few steps apart (m); one is forgotten once it
/// is both old (s) and well behind the player (m), or when the record is full. (An animal works out its flight from
/// the record alone, so forgetting where it was startled while it is still off would send it home in one frame:
/// the places near the player are kept however old.)
pub const SCARE_POINTS: usize = 64;
const SCARE_PATH: usize = SCARE_POINTS - 2;
const SCARE_STEP: f32 = 10.0;
const SCARE_KEEP: f32 = 150.0;
const SCARE_NEAR: f32 = 150.0;

/// Globals::scare from the record of the player's path: oldest first, then `now` (the player's place this frame, if
/// on foot), relative to `cam`, the rest unused; the last slot a sphere holding them all (xyz its centre, w its
/// radius; w -1 when there are none), so animals well away from all of it skip the record.
fn fill_scare(out: &mut [[f32; 4]; SCARE_POINTS], path: &[(Vec3, f32)], now: Option<Vec3>, cam: Vec3, t: f32) {
    let pts: Vec<(Vec3, f32)> = path.iter().copied().chain(now.map(|p| (p, t))).take(SCARE_POINTS - 1).collect();
    *out = [[0.0, 0.0, 0.0, 1e9]; SCARE_POINTS];
    for (s, (p, t0)) in out.iter_mut().zip(&pts) {
        *s = [p.x - cam.x, p.y - cam.y, p.z - cam.z, (t - t0).max(0.0)];
    }
    out[SCARE_POINTS - 1] = if pts.is_empty() {
        [0.0, 0.0, 0.0, -1.0]
    } else {
        let (lo, hi) = pts.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), (p, _)| (lo.min(*p), hi.max(*p)));
        let c = (lo + hi) * 0.5;
        let r = pts.iter().map(|(p, _)| p.distance(c)).fold(0.0, f32::max);
        [c.x - cam.x, c.y - cam.y, c.z - cam.z, r]
    };
}

/// Forgets the places of the player's path (oldest first) that are both old and far behind, or that overflow it.
fn trim_scare(path: &mut Vec<(Vec3, f32)>, cam: Vec3, t: f32) {
    let drop = path.iter().take_while(|(p, t0)| t < *t0 || (t - t0 >= SCARE_KEEP && p.distance(cam) > SCARE_NEAR)).count();
    path.drain(..drop.max(path.len().saturating_sub(SCARE_PATH)));
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PassU {
    view_proj: [[f32; 4]; 4],
    params: [u32; 4],
    _pad: [u32; 44], // pad to 256 bytes
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ArchGpu {
    lod_d: [f32; 4],
    bound: [f32; 4],
    thin: [f32; 4],
    /// what the seasons do to this plant (`treegen::season_traits`)
    season: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CullParams {
    planes: [[f32; 4]; 30],
    counts: [u32; 4],
    view: [[f32; 4]; 5],
    lod: [f32; 4],
    sun: [f32; 4],
    reach: [[f32; 4]; 4],
    inner: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Glyph {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub ch: u32,
    pub color: u32,
    pub _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct EntGpu {
    pub model: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
    /// x the shading model of the entity's plain materials (0 standard, 1 skin, 2 hair, 3 cloth, 4 clear coat), y its
    /// dirt 0..1, z the model's strength, w 0 (`Entity::shade`; entity.wgsl Ent.shade);
    /// w below 0: a carried thing's stuff (`carry::Thing::stuff`)
    pub shade: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct MeshRange {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    /// Radius of a sphere round the mesh's origin that holds it (worked out when the mesh is added), for the
    /// entity selection and culling (src/ent_draw.rs). Infinite for meshes whose vertices are rewritten while
    /// they play (skinned and soft-body ones): those are always drawn.
    pub radius: f32,
}

/// One particle for the GPU (see shaders/particle.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ParticleGpu {
    /// camera-relative centre
    pub pos: [f32; 3],
    /// diameter in metres
    pub size: f32,
    /// rgb albedo, a opacity
    pub color: [f32; 4],
    /// x glow, y rotation (radians), z additive 0..1, w kind (`particles::Kind`)
    pub params: [f32; 4],
    /// velocity in the render frame (m/s), w seconds since birth
    pub vel: [f32; 4],
    /// x how much of its life has passed 0..1, y its own random number 0..1, z heat 0..1, w unused
    pub more: [f32; 4],
}

/// One local light for the GPU (see `LocalLight` in shaders/lighting.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightGpu {
    /// camera-relative position, range
    pub pos_range: [f32; 4],
    /// rgb times brightness, w = cos of the spot's outer edge (-2 = point light)
    pub color: [f32; 4],
    /// spot direction, w = cos of the spot's inner edge
    pub dir_inner: [f32; 4],
    /// shadows (lights.rs, local_shadows.rs): x the first layer of its shadow maps (-1 none), y the radius of its
    /// glowing part (m), z 1 = casts shadows, w 0 = six cube faces, else one map with this tan of half its field of view
    /// (a headlamp: y and w tell of the car in its beam, lights.rs `cars_in_beams`)
    pub shadow: [f32; 4],
}

/// Most local lights shading a frame (the nearest are kept; `max_lights` sets how many, lights.rs clusters them).
pub const MAX_LIGHTS: usize = 4096;

/// Most particles drawn in one frame.
pub const MAX_PARTICLES: usize = 32768;

/// Command encoders to command buffers, in the same order. wgpu checks and translates everything recorded only here,
/// milliseconds of work in a town, so the pieces of the frame do it at the same time on the frame's threads.
fn finish_parts(parts: Vec<wgpu::CommandEncoder>, perf: &mut crate::perf::Perf) -> Vec<wgpu::CommandBuffer> {
    use rayon::prelude::*;
    let done: Vec<(wgpu::CommandBuffer, f32)> = crate::engine::frame_pool().install(|| {
        parts.into_par_iter().with_max_len(1).map(|e| {
            let t = crate::perf::Stopwatch::new();
            (e.finish(), t.ms())
        }).collect()
    });
    let mut out = vec![];
    for (i, (cb, ms)) in done.into_iter().enumerate() {
        perf.cpu(["finish begin", "finish main", "finish glass", "finish post"][i.min(3)], ms);
        out.push(cb);
    }
    out
}

#[derive(Clone, Copy)]
pub struct EntityDraw {
    pub mesh: MeshRange,
    pub gpu: EntGpu,
}

/// The textured material of a vertex with id `M_PBR`: its layer byte and the nibble at bit 16.
fn pbr_index(flags: u32) -> usize {
    (((flags >> 20) & 255) | (((flags >> 16) & 15) << 8)) as usize
}

/// Whether a vertex belongs to see-through glass (entity.wgsl `clear_glass` and `pbr_blend`): car glass, the
/// building kit's glass with no room behind it, and textured materials with glTF alphaMode BLEND. `mats`: the
/// textured materials (pbr.rs).
pub fn clear_glass_vertex(flags: u32, mats: &[crate::pbr::GpuMaterial]) -> bool {
    let m = flags & 255;
    let layer = (flags >> 20) & 255;
    match m {
        60 | crate::architect::kit::M_FLAME => true,
        41 => layer == 255,
        crate::pbr::M_PBR => {
            mats.get(pbr_index(flags)).is_some_and(|g| g.tex2[1] & crate::pbr::F_BLEND != 0)
        }
        _ => false,
    }
}

/// Whether a vertex belongs to a person's stubble, brows or lashes (scene.rs `gltf_shading`): cards of single hairs.
pub fn bristle_vertex(flags: u32, mats: &[crate::pbr::GpuMaterial]) -> bool {
    flags & 255 == crate::pbr::M_PBR && mats.get(pbr_index(flags)).is_some_and(|g| g.tex2[3] & 15 == crate::pbr::SHADE_HAIR && g.sheen[3] > 0.5)
}

/// Whether a mesh holds see-through glass; None when it names a textured material that is not in `mats` yet.
pub fn mesh_has_glass(verts: &[Vertex], idx: &[u32], mats: &[crate::pbr::GpuMaterial]) -> Option<bool> {
    let (mut last, mut open) = (None, false);
    for i in idx {
        let Some(v) = verts.get(*i as usize) else { continue };
        // (neighbours are nearly always of one material: its id, layer and the rest of the index)
        let f = v.flags & 0x0fff_00ff;
        if last == Some(f) {
            continue;
        }
        last = Some(f);
        if clear_glass_vertex(v.flags, mats) {
            return Some(true);
        }
        open |= f & 255 == crate::pbr::M_PBR && pbr_index(v.flags) >= mats.len();
    }
    (!open).then_some(false)
}

/// `mesh_has_glass` for the glass pass, and whether the mesh carries shade cards (entity.wgsl `shade_card`), which are
/// blended over the floor before the glass and are no glass themselves.
fn glass_and_shade(verts: &[Vertex], idx: &[u32], mats: &[crate::pbr::GpuMaterial]) -> Option<(bool, bool)> {
    let card = |i: &u32| verts.get(*i as usize).is_some_and(|v| v.flags & 0x0fe0_00ff == 2 << 20 | crate::architect::kit::M_FLAME);
    if !idx.iter().any(card) {
        return mesh_has_glass(verts, idx, mats).map(|g| (g, false));
    }
    let rest: Vec<u32> = idx.iter().filter(|i| !card(i)).copied().collect();
    mesh_has_glass(verts, &rest, mats).map(|g| (g, true))
}

/// The order the plants' lists are drawn in and where each pass's run of draw arguments lies (cull.wgsl `finalize` lays
/// the arguments out in this order).
#[derive(Default, Clone, PartialEq, Debug)]
struct VegDraws {
    /// Slot of each place, NUM_SLOTS of them (u32::MAX: nothing).
    order: Vec<u32>,
    /// Per view (first place, count) of: the camera's near levels (depth pre-pass) and its others; a cascade's opaque
    /// lists and its cut-out ones.
    runs: [[(u32, u32); 2]; NUM_VIEWS],
}

impl VegDraws {
    /// `args`: the template of draw arguments, `cutout[a][l]`: that mesh has cut-out cards, `pre`: how many of the
    /// nearest levels the camera's depth pre-pass draws.
    fn new(args: &[u32], cutout: &[Vec<bool>], pre: usize) -> Self {
        let mut d = VegDraws { order: Vec::with_capacity(NUM_SLOTS), runs: [[(0, 0); 2]; NUM_VIEWS] };
        for v in 0..NUM_VIEWS {
            for part in 0..2 {
                let first = d.order.len() as u32;
                // (the nearest level of every kind first, then the next: roughly front to back, so the depth test
                // throws out most of what lies behind before its cut-out is read; the picture does not depend on the order)
                for l in 0..4 {
                    for (a, c) in cutout.iter().enumerate() {
                        let slot = (v * MAX_ARCH + a) * 4 + l;
                        let second = if v == 0 { l >= pre } else { c.get(l).copied().unwrap_or(false) };
                        if l < c.len() && args[slot * 5] != 0 && second == (part == 1) {
                            d.order.push(slot as u32);
                        }
                    }
                }
                d.runs[v][part] = (first, d.order.len() as u32 - first);
            }
        }
        d.order.resize(NUM_SLOTS, u32::MAX);
        d
    }
}

/// Draw arguments the CPU writes (DrawIndexedIndirect): every pass's entity draws of a frame go up in one buffer and
/// each pass draws its run of them with one call.
#[derive(Default)]
struct EntRuns {
    args: Vec<[u32; 5]>,
}

/// One pass's run in `EntRuns`: the first arguments, how many, the instances drawn and their triangles.
#[derive(Default, Clone, Copy)]
struct EntRun {
    first: u32,
    draws: u32,
    drawn: u32,
    tris: u64,
}

impl EntRuns {
    /// Entities `range` in runs of the same mesh, one instanced draw per run (instance i reads entity i). Only the
    /// entities marked in `seen` are drawn (a run with unseen ones in it is drawn in pieces).
    fn add(&mut self, ents: &[EntityDraw], seen: &[bool], range: std::ops::Range<usize>) -> EntRun {
        let mut r = EntRun { first: self.args.len() as u32, ..Default::default() };
        let mut i = range.start;
        let ents = &ents[..range.end];
        while i < ents.len() {
            if !seen[i] {
                i += 1;
                continue;
            }
            let m = ents[i].mesh;
            let mut j = i + 1;
            while j < ents.len() && seen[j] && ents[j].mesh.first_index == m.first_index && ents[j].mesh.base_vertex == m.base_vertex && ents[j].mesh.index_count == m.index_count {
                j += 1;
            }
            self.args.push([m.index_count, (j - i) as u32, m.first_index, m.base_vertex as u32, i as u32]);
            r.draws += 1;
            r.drawn += (j - i) as u32;
            r.tris += (j - i) as u64 * (m.index_count / 3) as u64;
            i = j;
        }
        r
    }

    /// Put the draws of a run in order of their nearest instance (its bounding sphere), so that what stands in front is
    /// there before what it hides: down a street most walls are behind others, and shading them was wasted.
    fn near_first(&mut self, run: EntRun, ents: &[EntityDraw], bounds: &[crate::ent_draw::EntBound]) {
        let draws = &mut self.args[run.first as usize..(run.first + run.draws) as usize];
        draws.sort_by_cached_key(|a| {
            let near = (a[4]..a[4] + a[1])
                .map(|i| {
                    let m = &ents[i as usize].gpu.model[3];
                    Vec3::new(m[0], m[1], m[2]).length() - bounds[i as usize].radius
                })
                .fold(f32::INFINITY, f32::min);
            // (centimetres; what the camera is inside of comes first, in the order of the meshes)
            (near.clamp(0.0, 1.0e7) * 100.0) as u32
        });
    }
}

fn draw_args(pass: &mut wgpu::RenderPass, args: &wgpu::Buffer, first: u32, count: u32) {
    if count > 0 {
        pass.multi_draw_indexed_indirect(args, first as u64 * 20, count);
    }
}

#[derive(Clone)]
pub struct FrameData<'a> {
    pub globals: Globals,
    pub main_vp: Mat4,
    pub cascade_vp: [Mat4; 4],
    pub cull_planes: [[Vec4; 6]; NUM_VIEWS],
    pub nodes: &'a [Node],
    pub shadow_nodes: &'a [Node],
    /// nodes that need the sea-level surface drawn
    pub water_nodes: &'a [Node],
    /// the `Planets` uniform block (see shaders/planet.wgsl)
    pub planets: &'a [u8],
    /// the `BiomeVary` uniform block (variants inside the biomes of the same bodies)
    pub biome_vary: &'a [u8],
    /// (ground agent) a body in `planets` has a terrain shape field: draw with the pipelines that have it compiled in
    pub shaped: bool,
    /// (ground agent) draw the terrain with its lean pipelines (camera near the ground), else with the full one
    pub lean_terrain: bool,
    /// the map a body in `planets` is drawn from: the Earth's (earth.rs) or a simulated planet's (geomap.rs)
    pub map: Option<&'a crate::geomap::MapSrc>,
    /// one transform per vegetation tile slot
    pub tile_xf: &'a [TileXf],
    /// per vegetation tile slot: climate the plants read (see TileAux in veg.wgsl); empty = unchanged
    pub tile_aux: &'a [[f32; 16]],
    /// Set on the frame the render frame's axes or origin changed (floating origin re-anchor):
    /// (rotation from the new axes to the old ones, camera position last frame in the new frame).
    pub rebase: Option<(Mat4, Vec3)>,
    /// the render frame has new axes: whatever is stored in them is worked out again
    pub reanchored: bool,
    /// the selected entities (src/ent_draw.rs): solid ones grouped by mesh, then the dissolving ones grouped by mesh
    pub entities: &'a [EntityDraw],
    /// each entity's bounds, projected size and shadow cascades, parallel to `entities`
    pub entity_bounds: &'a [crate::ent_draw::EntBound],
    pub entity_stats: crate::ent_draw::SelectStats,
    /// what moved by itself since the last frame, for the temporal smoothing
    pub movers: &'a [crate::movers::Mover],
    /// sorted far to near
    pub particles: &'a [ParticleGpu],
    /// nearest first
    pub lights: &'a [LightGpu],
    /// bin the lights into clusters on the GPU (light_clusters.wgsl); else every pixel loops over the first `FALLBACK_LIGHTS`
    pub lights_clustered: bool,
    /// the first of `lights` that are headers of rooms, and what they point at (roomlight.rs)
    pub rooms_lit: usize,
    pub room_data: &'a [LightGpu],
    pub glyphs: &'a [Glyph],
    /// the minimap image when it changed or exists: (version, cells across, RGBA8 pixels as 0xAABBGGRR,
    /// view: [shift u, shift v, scale, rotation] from the screen's minimap to the image, see text.wgsl)
    pub minimap: Option<(u64, u32, &'a [u32], [f32; 4])>,
    pub post: [f32; 4],
    pub grass_radius: f32,
    pub lod_d: [f32; 4],
    pub ground_d: f32,
    pub cull: crate::culling::CullFrame,
    /// How many `shadow_nodes` each cascade draws, starting at `shadow_node_first`
    /// (see `Terrain::cull_shadow_casters`).
    pub shadow_node_counts: [u32; 4],
    pub shadow_node_first: [u32; 4],
}

impl FrameData<'_> {
    /// The same moment drawn again: nothing has moved, and the axes are those of the last frame.
    fn once_more(&self) -> Self {
        Self { movers: &[], rebase: None, reanchored: false, ..self.clone() }
    }
}

/// What an HDR window needs (hdr.rs): its encoding, `Globals::hdr`, and the HUD pipeline for its format (the final
/// pass's is in PostFx).
pub struct HdrOut {
    pub mode: crate::hdr::HdrMode,
    pub uniform: [f32; 4],
    p_text: wgpu::RenderPipeline,
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The window is HDR (`set_hdr`): frames drawn with `render_window` go out in its encoding; every other render
    /// (screenshots, captures) stays SDR in `out_format`.
    pub hdr: Option<HdrOut>,
    /// what the window offers and the display says (set by the window, main.rs)
    pub hdr_status: crate::hdr::HdrStatus,
    /// this frame is drawn to the window (`render_window`)
    to_window: bool,
    /// cloud shadow map (cloudshadow.rs)
    cloud: crate::cloudshadow::CloudShadow,
    /// a white stand-in for the cloud shadow map, bound by the passes that never read it (shadow, culling, sky and
    /// cloud bakes), so the bake can write the real map
    cloud_white: wgpu::TextureView,
    m_text: wgpu::ShaderModule,
    l_text: wgpu::PipelineLayout,
    pub adapter_name: String,
    pub out_format: wgpu::TextureFormat,
    pub width: u32,
    pub height: u32,
    pub msaa: u32,
    /// Internal resolution = window size x render_scale (see `internal_size`).
    pub render_scale: f32,
    globals_buf: wgpu::Buffer,
    /// Terrain edits with their hash grid, cirque lakes and volcanoes (stamp_grid.rs, `stamp_buf` in planet.wgsl).
    /// Grows when the edits need more room (the scene bind groups are then made again).
    stamps_buf: wgpu::Buffer,
    /// its header words as last written: the edits' part from `write_stamp_edits`, the counts of lakes and
    /// volcanoes from `write_stamp_specials`
    stamp_head: std::cell::Cell<[[u32; 4]; crate::stamp_grid::GPU_HEAD]>,
    /// which edits the buffer holds (`Stamps::generation`s, summed by the caller); part of `vc_stamps`
    pub(crate) stamp_edits_ver: u64,
    planets_buf: wgpu::Buffer,
    vary_buf: wgpu::Buffer,
    /// the map of the planet drawn (`MapSrc`; one texel until there is one) and which it is
    earth_view: wgpu::TextureView,
    map_id: u64,
    pass_buf: wgpu::Buffer,
    shadow_tex: wgpu::Texture,
    shadow_layers: Vec<wgpu::TextureView>,
    pub shadow_res: u32,
    sky_view: wgpu::TextureView,
    bgl_globals: wgpu::BindGroupLayout,
    /// The globals without the TLASes (GLOBALS_TLAS_BINDINGS), for the passes that never trace.
    bgl_globals_lite: wgpu::BindGroupLayout,
    motion: crate::movers::MotionPass,
    /// Scene bind groups, one per feedback parity (see postfx.rs).
    bg_main: [wgpu::BindGroup; 2],
    /// As bg_main, with this frame's opaque scene in place of last frame's picture (the glass pass)
    bg_glass: [wgpu::BindGroup; 2],
    /// Shadow map and sky, but no screen-space feedback (post passes; no TLAS).
    bg_post: wgpu::BindGroup,
    /// As bg_post with the TLASes (the shadow denoiser traces).
    bg_denoise: wgpu::BindGroup,
    /// Culling, bakes and the shadow maps (no TLAS).
    bg_shadow: wgpu::BindGroup,
    /// As bg_shadow with the TLASes (the light probe refresh traces).
    bg_trace: wgpu::BindGroup,
    shadow_array_view: wgpu::TextureView,
    postfx: crate::postfx::PostFx,
    prev_vp: Mat4,
    prev_cam: Vec3,
    /// the player's recent path on foot: (place in the render frame, animation time), oldest first
    scare: Vec<(Vec3, f32)>,
    /// Accumulate this many frames for offscreen captures (TAA, AO and exposure converge). AUTBOT_CAPTURE_FRAMES sets it.
    pub capture_frames: u32,
    force_adapt: f32,
    /// frames in the temporal smoothing's history, since it began anew
    smoothed: u32,
    // top-down vegetation depth for sky occlusion
    sky_map_view: wgpu::TextureView,
    dummy_depth2d_view: wgpu::TextureView,
    sky_center: Vec3,
    sky_age: u32,
    bg_skybake: wgpu::BindGroup,
    skyatmo: crate::skyatmo::SkyAtmo,
    walls: crate::vegtex_gpu::Walls,
    /// the marched clouds at half size, read by the sky dome (sky_clouds.rs)
    sky_clouds: crate::sky_clouds::SkyClouds,
    bg_sky_out: wgpu::BindGroup,
    bg_pass: wgpu::BindGroup,
    shadow_sampler: wgpu::Sampler,
    lin_sampler: wgpu::Sampler,
    dummy_depth_view: wgpu::TextureView,
    dummy_sky_view: wgpu::TextureView,
    // vegetation
    veg_vbuf: wgpu::Buffer,
    veg_ibuf: wgpu::Buffer,
    lod_ranges: Vec<Vec<MeshRange>>,
    /// Per archetype and LOD: mesh has alpha-tested (cut-out) materials.
    lod_cutout: Vec<Vec<bool>>,
    arch_buf: wgpu::Buffer,
    arch_cpu: Vec<ArchGpu>,
    arch_dist: Vec<f32>,
    bg_vegtex: wgpu::BindGroup,
    bg_groundtex: wgpu::BindGroup,
    inst_buf: wgpu::Buffer,
    counts_buf: wgpu::Buffer,
    args_buf: wgpu::Buffer,
    /// the same in drawing order (VegDraws), with the buffer of that order
    veg_draws_buf: wgpu::Buffer,
    veg_order_buf: wgpu::Buffer,
    veg_draws: VegDraws,
    /// (low-poly meshes, pre-pass levels) `veg_draws` was made for
    veg_draws_key: Option<(bool, u32)>,
    /// draw arguments of the frame's entities (EntRuns)
    ent_args_buf: wgpu::Buffer,
    args_template: Vec<u32>,
    /// The same draw slots pointing at the meshes of the low-poly art style (`Archetype::lowpoly`);
    /// `args_live` is whichever of the two this frame draws from.
    args_template_lp: Vec<u32>,
    lod_cutout_lp: Vec<Vec<bool>>,
    lowpoly: bool,
    cull_buf: wgpu::Buffer,
    total_slots: u32,
    bg_cull: wgpu::BindGroup,
    bg_veg: wgpu::BindGroup,
    bgl_cull: wgpu::BindGroupLayout,
    bgl_veg: wgpu::BindGroupLayout,
    slots_buf: wgpu::Buffer,
    visible_buf: wgpu::Buffer,
    // cluster (tile) culling
    tile_bounds_buf: wgpu::Buffer,
    tile_list_buf: wgpu::Buffer,
    tile_dispatch_buf: wgpu::Buffer,
    bgl_tiles: wgpu::BindGroupLayout,
    bg_tiles: wgpu::BindGroup,
    p_cull_tiles: Lazy<wgpu::ComputePipeline>,
    p_finalize_tiles: Lazy<wgpu::ComputePipeline>,
    // terrain
    grid_ibuf: wgpu::Buffer,
    grid_index_count: u32,
    nodes_buf: wgpu::Buffer,
    shadow_nodes_buf: wgpu::Buffer,
    water_nodes_buf: wgpu::Buffer,
    bg_water: wgpu::BindGroup,
    tile_xf_buf: wgpu::Buffer,
    tile_aux_buf: wgpu::Buffer,
    bg_terrain: wgpu::BindGroup,
    bg_terrain_shadow: wgpu::BindGroup,
    // (ground agent) terrain shape multipliers baked per node, see shape::BakeSlots and shape_bake.wgsl;
    // the table itself is only made when a shaped body is first drawn
    bgl_nodes: wgpu::BindGroupLayout,
    bgl_shape_bake: wgpu::BindGroupLayout,
    p_shape_bake: Lazy<wgpu::ComputePipeline>,
    bake_nodes_buf: wgpu::Buffer,
    bg_shape_bake: Option<wgpu::BindGroup>,
    shape_slots: crate::shape::BakeSlots,
    // (vegetation) the gullies baked per node, see gully_bake.wgsl and Renderer::gully_slot_nodes
    gully_data: wgpu::Buffer,
    gbake_nodes_buf: wgpu::Buffer,
    gbake_slots_buf: wgpu::Buffer,
    bg_gully_bake: wgpu::BindGroup,
    p_gully_bake: Lazy<wgpu::ComputePipeline>,
    gully_slots: crate::shape::BakeSlots,
    // the ground cache: each node's vertices kept between frames (see terrain.wgsl)
    vc_buf: wgpu::Buffer,
    vc_index_buf: wgpu::Buffer,
    vc_jobs_buf: wgpu::Buffer,
    vc_job_nodes_buf: wgpu::Buffer,
    bgl_vbake: wgpu::BindGroupLayout,
    bg_vbake: wgpu::BindGroup,
    bg_terrain_vc: wgpu::BindGroup,
    bg_terrain_shadow_vc: wgpu::BindGroup,
    // The water's bed, kept the same way (water.wgsl, `wc_bake`): four vec4 per vertex per place.
    wc_index_buf: wgpu::Buffer,
    wc_jobs_buf: wgpu::Buffer,
    wc_job_nodes_buf: wgpu::Buffer,
    wc_buf: wgpu::Buffer,
    bg_wbake: wgpu::BindGroup,
    bg_water_vc: wgpu::BindGroup,
    /// [full, lean][plain, shaped]
    p_wbake: [[Lazy<wgpu::ComputePipeline>; 2]; 2],
    /// [depth, colour, depth lean, colour lean][plain, shaped]
    p_water_vc: [[Lazy<wgpu::RenderPipeline>; 2]; 4],
    wc_slots: crate::shape::BakeSlots,
    wc_meta: Vec<([f32; 3], u64)>,
    wc_frame: u64,
    /// by kind (0 the full pipeline, 1..=6 the lean ones as `Terrain::variant` numbers them, 7 karst), plain and shaped
    p_vbake: Vec<[Lazy<wgpu::ComputePipeline>; 2]>,
    p_terrain_vc: Vec<[Lazy<wgpu::RenderPipeline>; 2]>,
    p_terrain_shadow_vc: Lazy<wgpu::RenderPipeline>,
    /// The local lights' shadow maps (local_shadows.rs): as the cascades' depth pipelines but with depth clipping, so
    /// the bulb or lamp a light sits in, nearer than the near plane, is left out instead of clamped over the face.
    p_terrain_local_shadow: Lazy<wgpu::RenderPipeline>,
    p_ent_local_shadow: Lazy<wgpu::RenderPipeline>,
    /// global illumination: the light probe refresh (gi_update.wgsl) and its buffers, on GPUs that ray trace
    p_gi: Option<Lazy<wgpu::ComputePipeline>>,
    bg_gi: Option<wgpu::BindGroup>,
    /// bit per set of lazy pipelines whose rest is being made in the background (see `warm_pipelines`)
    warmed: std::cell::Cell<u8>,
    /// The threads that make the pipelines not needed yet, and the word that stops them: they are waited for when
    /// the renderer goes (see `Drop`).
    warm_threads: std::cell::RefCell<Vec<std::thread::JoinHandle<()>>>,
    /// the pipelines being made since the start (see `finish_pipelines`)
    makers: crate::pipecache::Makers,
    /// a processor plays the graphics card
    on_cpu: bool,
    /// `start_pipelines` has been here
    ground_started: std::cell::Cell<bool>,
    /// the pipelines of earlier runs, written back when new ones were made (pipecache.rs)
    pipe_cache: Option<std::sync::Arc<crate::pipecache::PipeCache>>,
    warm_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    vc_slots: crate::shape::BakeSlots,
    /// per place: the node's centre from the camera when it was baked (render frame), and the frame
    vc_meta: Vec<([f32; 3], u64)>,
    vc_frame: u64,
    /// bumped by whatever changes the ground under the nodes (terrain edits): everything is baked again
    vc_gen: std::cell::Cell<u64>,
    /// what the grass's tufts were last worked out for, the camera's cell then, and which rows were last redone
    /// (see the grass prep in `render`)
    grass_key: u64,
    grass_cell: [i32; 2],
    grass_age: u32,
    /// the terrain edits, cirque lakes and volcanoes handed to the shaders, as a sum of hashes
    vc_stamps: std::cell::Cell<u64>,
    // grass
    tuft_buf: wgpu::Buffer,
    bg_grass_r: wgpu::BindGroup,
    bg_grass_w: wgpu::BindGroup,
    /// the far sward: its tufts, and its lattice's cell the camera was in when they were last worked out
    tuft_far_buf: wgpu::Buffer,
    bg_grass_far_w: wgpu::BindGroup,
    grass_far_cell: Option<[i32; 2]>,
    /// the four draws' arguments, counted by `gather` in grass.wgsl
    grass_args: wgpu::Buffer,
    bg_gather: wgpu::BindGroup,
    /// the heights of the ground under running herds (HERD_AT): what they were last worked out for, and from where
    bg_herd_w: wgpu::BindGroup,
    herd_key: (u64, [f32; 2]),
    tuft_cap: u32,
    bgl_storage_r: wgpu::BindGroupLayout,
    bgl_storage_w: wgpu::BindGroupLayout,
    // entities
    /// every entity mesh, sub-allocated in one vertex and one index buffer (src/ent_draw.rs)
    ent_arena: crate::ent_draw::MeshArena,
    /// a mesh that goes to the graphics card in pieces (`post_entity_mesh`)
    posted: Option<(String, std::sync::Arc<Mesh>, crate::ent_draw::Unfinished)>,
    /// a piece of it went this frame
    posted_now: bool,
    /// hardware ray tracing (raytrace.rs), when the GPU has ray queries
    rt: Option<crate::raytrace::Rt>,
    /// the leaf colour array, bound with the globals for ray tracing (leaf cut-outs)
    rt_leaf_view: wgpu::TextureView,
    /// the ray-traced shadow denoiser (denoise.rs), on GPUs that ray trace
    denoise: Option<crate::denoise::Denoiser>,
    rt_vis_dummy: wgpu::TextureView,
    /// `Settings::upscaler` as asked for ("taau", "dlss" or "off"), and what is in effect
    upscaler: String,
    pub upscaler_active: &'static str,
    /// NVIDIA DLSS (dlss.rs): with the `dlss` feature, on Vulkan, where the GPU supports it
    dlss: Option<crate::dlss::Dlss>,
    /// the render resolution DLSS asked for (its quality mode's), while it is the upscaler
    dlss_size: Option<(u32, u32)>,
    /// re-make the screen targets after this frame (DLSS fell back to TAAU)
    pending_resize: bool,
    /// per entity mesh, by (first index, base vertex): the textured materials it uses and its radius (pbr.rs
    /// streaming priority). Worked out when first drawn; dropped when the mesh's arena range is freed (ranges are
    /// reused, so a stale key would describe another mesh).
    ent_pbr: HashMap<(u32, i32), (Vec<u32>, f32)>,
    /// Whether each entity mesh (by first index and base vertex) holds see-through glass, and shade cards
    /// (`glass_and_shade`).
    /// Dropped with `ent_pbr` when a range is freed, and cleared when the textured materials change.
    /// None: it names a textured material that is not registered yet.
    ent_glass: HashMap<(u32, i32), Option<(bool, bool)>>,
    /// how many textured materials there were when the open answers of `ent_glass` were worked out
    ent_glass_mats: usize,
    pub ent_meshes: rustc_hash::FxHashMap<String, MeshRange>,
    /// GPU skinning of animated entities (src/skin.rs), dispatched at the start of each frame into the entity
    /// mesh arena's vertex buffer (which has STORAGE usage for it)
    pub skin: crate::skin::Skinner,
    /// the instances of the frame's entities, `ent_cap` of them, grown (doubled) when a frame needs more, up to
    /// `ent_ceiling`
    ent_buf: wgpu::Buffer,
    ent_cap: usize,
    ent_ceiling: usize,
    bg_ent: wgpu::BindGroup,
    particle_buf: wgpu::Buffer,
    lights_buf: wgpu::Buffer,
    p_light_clusters: wgpu::ComputePipeline,
    bg_light_clusters: wgpu::BindGroup,
    /// the lights were binned into clusters this frame
    lights_binned: bool,
    /// The local lights' shadow maps (local_shadows.rs): the texture array, a view of all of it and one per layer;
    /// made the first frame that needs them.
    lshadow_tex: Option<(wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>)>,
    lshadow: crate::local_shadows::Planner,
    bg_particles: wgpu::BindGroup,
    p_particle: Lazy<wgpu::RenderPipeline>,
    /// lamps too far off for their own lens to show (particle.wgsl vs_glare)
    p_glare: Lazy<wgpu::RenderPipeline>,
    /// rain and snow (precip.rs)
    precip: crate::precip::Precip,
    // text
    glyph_buf: wgpu::Buffer,
    text_screen_buf: wgpu::Buffer,
    bg_text: wgpu::BindGroup,
    /// the minimap image (MINIMAP_TEX square; the minimap uses the top-left cells x cells)
    minimap_tex: wgpu::Texture,
    minimap_ver: u64,
    // pipelines
    p_cull: Lazy<wgpu::ComputePipeline>,
    p_finalize: Lazy<wgpu::ComputePipeline>,
    p_skybake: Lazy<wgpu::ComputePipeline>,
    // (ground agent) the five pipelines that read terrain heights exist twice: [without, with] the shape field
    p_grass_prep: [Lazy<wgpu::ComputePipeline>; 2],
    p_herd_ground: [Lazy<wgpu::ComputePipeline>; 2],
    p_grass_prep_far: [Lazy<wgpu::ComputePipeline>; 2],
    p_gather: [Lazy<wgpu::ComputePipeline>; 2],
    /// index: shaped | low-poly art style << 1 (the second pair has `LOWPOLY_CODE` compiled in, see terrain.wgsl)
    p_terrain: [Lazy<wgpu::RenderPipeline>; 4],
    /// (ground agent) the terrain without the tributaries, and without them and the waterfall steps, [plain, shaped]
    /// (vegetation) and three with the river deltas (without the tributaries and steps, with both, without the
    /// tributaries): Terrain::variant less one
    p_terrain_lean: [[Lazy<wgpu::RenderPipeline>; 2]; 6],
    /// [with the volcanoes, without (VOLC_CODE off: no node of the cascade near one)][plain, shaped]
    /// (vegetation) and without the volcanoes but with the river deltas
    p_terrain_shadow: [[Lazy<wgpu::RenderPipeline>; 2]; 3],
    /// (ground agent) the full terrain with the karst code (KARST_CODE) for the nodes karst can reach, [plain, shaped],
    /// and its shadow
    p_terrain_karst: [Lazy<wgpu::RenderPipeline>; 2],
    p_terrain_shadow_karst: [Lazy<wgpu::RenderPipeline>; 2],
    p_veg: Lazy<wgpu::RenderPipeline>,
    p_veg_shadow: Lazy<wgpu::RenderPipeline>,
    p_veg_pre: Lazy<wgpu::RenderPipeline>,
    p_veg_equal: Lazy<wgpu::RenderPipeline>,
    p_veg_shadow_opaque: Lazy<wgpu::RenderPipeline>,
    p_grass: [Lazy<wgpu::RenderPipeline>; 4],
    p_sky: Lazy<wgpu::RenderPipeline>,
    p_water_pre: [Lazy<wgpu::RenderPipeline>; 2],
    p_water: [Lazy<wgpu::RenderPipeline>; 2],
    /// (ground agent) the water without tributaries, waterfall steps and white water, [plain, shaped]
    p_water_pre_lean: [Lazy<wgpu::RenderPipeline>; 2],
    p_water_lean: [Lazy<wgpu::RenderPipeline>; 2],
    p_ent: Lazy<wgpu::RenderPipeline>,
    /// see-through glass over a copy of the opaque scene (entity.wgsl vs_glass / fs_glass)
    p_ent_glass: Lazy<wgpu::RenderPipeline>,
    /// the dark under cars and what ran out of them, before the glass (entity.wgsl fs_on_road)
    p_ent_on_road: Lazy<wgpu::RenderPipeline>,
    /// textured PBR materials (pbr.rs), where the GPU can draw them
    pbr: Option<crate::pbr::PbrGpu>,
    /// the entities in their dissolve band (shaders/entity.wgsl fs_fade): kept apart so the discard does not cost
    /// the solid ones their early depth test
    p_ent_fade: Lazy<wgpu::RenderPipeline>,
    p_ent_shadow: Lazy<wgpu::RenderPipeline>,
    /// the cluster (meshlet) path (meshlets.rs): culling on the GPU, then entity.wgsl vs_cluster for the camera's
    /// solid and dissolving entities and the shadow cascades
    meshlet: Option<crate::meshlets::MeshletGpu>,
    p_ent_cl: Lazy<wgpu::RenderPipeline>,
    p_ent_fade_cl: Lazy<wgpu::RenderPipeline>,
    p_ent_shadow_cl: Lazy<wgpu::RenderPipeline>,
    p_text: Lazy<wgpu::RenderPipeline>,
    pub stats: RenderStats,
    pub perf: crate::perf::Perf,
    args_peek: crate::perf::BufferPeek,
    pub hiz: crate::hiz::HiZ,
}

#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct RenderStats {
    pub terrain_nodes: u32,
    /// terrain nodes drawn in the main view, by quadtree level (level 0 = smallest)
    #[serde(skip)]
    pub terrain_levels: [u32; 28],
    /// (ground agent) terrain nodes per pipeline (full, no tributaries, no tributaries and steps, no volcano; vegetation: a
    /// delta without tributaries and steps, a delta, a delta without tributaries) and with no river layer
    pub terrain_pipelines: [u32; 8],
    /// terrain nodes submitted to the four shadow cascades
    #[serde(skip)]
    pub shadow_nodes: [u32; 4],
    pub resident_tiles: u32,
    pub resident_instances: u32,
    pub draw_calls: u32,
    pub tiles_uploaded: u32,
    /// terrain nodes whose kept vertices were worked out this frame (the ground cache)
    pub ground_baked: u32,
    /// Vegetation instances / triangles drawn per view (0 = camera, 1..=4 = shadow cascades),
    /// read back from the GPU a few frames late.
    pub veg_instances: [u32; NUM_VIEWS],
    pub veg_triangles: [u64; NUM_VIEWS],
    /// Camera-view tree instances per LOD.
    pub tree_lod_instances: [u32; 4],
    /// What the ray tracing structure holds this frame (all zero without ray tracing).
    pub rt: crate::raytrace::RtStats,
    /// The GPU can ray trace (raytrace.rs).
    pub rt_available: bool,
    /// Shadows of local lights this frame (local_shadows.rs).
    pub local_shadows: crate::local_shadows::Stats,
    /// textured materials (pbr.rs): whether the GPU draws them, and the textures (registered, on the GPU,
    /// MB, largest side loaded)
    pub textures_available: bool,
    pub textures: (usize, usize, u64, u32),
    /// how the textures are compressed and streamed (pbr.rs)
    pub texture_stream: crate::pbr::StreamStats,
    /// The entities: what the selection kept, what each view drew, the instance buffer and the mesh arena.
    pub entities: EntityStats,
    /// CPU time of the last call that added entity meshes, the most such a call took, and how many there were.
    pub mesh_add_ms: f32,
    pub mesh_add_max_ms: f32,
    pub mesh_adds: u32,
}

#[derive(Default, Clone, Copy, Debug, serde::Serialize)]
pub struct EntityStats {
    #[serde(flatten)]
    pub select: crate::ent_draw::SelectStats,
    /// instances drawn in the camera view (inside its frustum), and draw calls there
    pub drawn: u32,
    pub draws: u32,
    /// instances drawn into each shadow cascade (0 in a frame that reuses it), and draw calls for all four
    pub drawn_shadow: [u32; 4],
    pub draws_shadow: u32,
    /// instances the instance buffer holds now, and the most it may grow to
    pub instance_capacity: u32,
    pub instance_ceiling: u32,
    /// the mesh arena: bytes in use and allocated (vertices and indices), and how often it grew
    pub arena_bytes: [u64; 2],
    pub arena_grows: u32,
    /// triangles of the instanced draws in the camera view and in the shadow cascades (the cluster path's are in
    /// `meshlets`)
    pub triangles: u64,
    pub triangles_shadow: [u64; 4],
    /// the cluster (meshlet) path (meshlets.rs)
    pub meshlets: crate::meshlets::MeshletStats,
}

/// (ground agent) The override constants of the lean pipelines (planet.wgsl, water.wgsl): the terrain without the
/// tributaries, without them and the waterfall steps, and with both; all three are built from the modules without the
/// volcanoes (VOLC_OFF). The water without all of those and its white water.
/// A pipeline made the first time it is drawn with (see `Renderer::warm_pipelines`). Clones share the one pipeline.
pub struct Lazy<P>(std::sync::Arc<(std::sync::OnceLock<P>, Box<dyn Fn() -> P + Send + Sync>)>);

impl<P> Clone for Lazy<P> {
    fn clone(&self) -> Self {
        Lazy(self.0.clone())
    }
}

/// (made now if it is not there yet)
impl<P: Send + Sync + 'static> std::ops::Deref for Lazy<P> {
    type Target = P;
    fn deref(&self) -> &P {
        self.get()
    }
}

impl<P: Send + Sync + 'static> Lazy<P> {
    fn new(make: impl Fn() -> P + Send + Sync + 'static) -> Self {
        Lazy(std::sync::Arc::new((std::sync::OnceLock::new(), Box::new(make))))
    }
    pub fn get(&self) -> &P {
        self.0 .0.get_or_init(|| (self.0 .1)())
    }
    fn ready(&self) -> bool {
        self.0 .0.get().is_some()
    }
    /// Something that makes the pipeline when called, unless it exists already.
    fn maker(&self) -> Option<Box<dyn Fn() + Send + Sync>> {
        let l = self.clone();
        self.0 .0.get().is_none().then(|| Box::new(move || drop(l.get())) as Box<dyn Fn() + Send + Sync>)
    }
}

/// The bindings of the globals that hold the TLASes (raytrace::layout_entries). Only the bind groups of passes that
/// trace hold them (`bgl_globals`); every other pass binds `bgl_globals_lite`, which leaves them out.
pub const GLOBALS_TLAS_BINDINGS: [u32; 2] = [14, 20];

/// (ground agent) The plain ground (kind 2) and the one without the volcanoes only (kind 3), each for nodes that lie wholly
/// near and wholly far (`Terrain::reach`): kinds 8 to 11 of `p_terrain_vc`. They draw the same picture as their kind.
pub const TERRAIN_REACH: [&[(&str, f64)]; 4] = [
    &[("TRIB_CODE", 0.0), ("STEP_CODE", 0.0), ("FAR_CODE", 0.0)],
    &[("TRIB_CODE", 0.0), ("STEP_CODE", 0.0), ("NEAR_CODE", 0.0)],
    &[("FAR_CODE", 0.0)],
    &[("NEAR_CODE", 0.0)],
];
pub const TERRAIN_LEAN: [&[(&str, f64)]; 3] = [&[("TRIB_CODE", 0.0)], &[("TRIB_CODE", 0.0), ("STEP_CODE", 0.0)], &[]];
/// (ground agent) The terrain modules without the volcano code: VOLC_CODE made a constant. It also holds the ergs'
/// dunes (shape_extra). Nodes no volcano and no erg reaches draw with them (see Terrain::variant), above 15 m too, where all nodes take one pipeline: without the volcano code
/// unless one of them is near one (it cost about 0.9 ms in cruise).
pub const VOLC_ON: &str = "override VOLC_CODE: bool = true;";
pub const VOLC_OFF: &str = "const VOLC_CODE: bool = false;";
/// (ground agent) The karst modules' switch (KARST_CODE in planet.wgsl; a const that is off in every other module).
pub const KARST_OFF: &str = "const KARST_CODE: bool = false;";
pub const KARST_ON: &str = "const KARST_CODE: bool = true;";
/// (vegetation) The river deltas go with the volcanoes: the modules without the volcanoes have no delta code either.
/// The simulated planet's code (GEO_CODE in planet.wgsl) goes with the shape field's, but in the gully bake, which has
/// one pipeline for all.
pub const GEO_OFF: &str = "const GEO_CODE: bool = SHAPE_CODE;";
pub const GEO_ON: &str = "const GEO_CODE: bool = true;";
pub const DELTA_ON: &str = "override DELTA_CODE: bool = true;";
pub const DELTA_OFF: &str = "const DELTA_CODE: bool = false;";
pub const WATER_LEAN: &[(&str, f64)] = &[("TRIB_CODE", 0.0), ("STEP_CODE", 0.0), ("VOLC_CODE", 0.0), ("DELTA_CODE", 0.0), ("WATER_FX", 0.0)];

/// (vegetation) planet.wgsl for a module of `src`: the terrain's and the water's take no gullies inline (GULLY_INLINE
/// made a const false, which removes the code): the terrain reads them baked per node (gully_bake.wgsl), the water's
/// bed has none.
pub const GULLY_INLINE_ON: &str = "const GULLY_INLINE: bool = true;";
pub const GULLY_INLINE_OFF: &str = "const GULLY_INLINE: bool = false;";
fn planet_for(src: &str) -> String {
    let planet = include_str!("../shaders/planet.wgsl");
    assert!(planet.contains(GULLY_INLINE_ON), "planet.wgsl lost its GULLY_INLINE switch");
    if src.contains("var<storage, read> gbake_nodes") {
        assert!(planet.contains(GEO_OFF), "planet.wgsl lost its GEO_CODE switch");
        planet.replace(GEO_OFF, GEO_ON)
    } else if src.contains("var<storage, read> gully_data") || src.contains("fn water_vs(") {
        planet.replace(GULLY_INLINE_ON, GULLY_INLINE_OFF)
    } else {
        planet.to_string()
    }
}

fn module(device: &wgpu::Device, name: &str, src: &str, with_common: bool) -> wgpu::ShaderModule {
    make_module(device, name, module_source(src, with_common, crate::raytrace::Code::of(device)))
}

/// The full text of a module of `src`: with the shared prefix (common, planet, lighting) when `with_common`, and the
/// ray tracing code `rt` in place of its stub. It depends on nothing but its arguments and the shader files
/// (tests: `module_sources_are_the_same_every_time`), so a driver's cache of the compiled pipelines stays valid from
/// one run to the next.
pub fn module_source(src: &str, with_common: bool, rt: crate::raytrace::Code) -> String {
    let rt_on = |full: String| crate::raytrace::rt_source(&full, rt);
    crate::pbr::with_enable(if with_common { rt_on(format!("{}
{}
{}
{}", include_str!("../shaders/common.wgsl"), planet_for(src), include_str!("../shaders/lighting.wgsl"), src)) } else { src.to_string() })
}

/// The entity module's own source: the materials, then the surfaces of rooms.
pub const ENTITY_WGSL: &str = concat!(include_str!("../shaders/entity.wgsl"), "\n", include_str!("../shaders/rooms.wgsl"));

/// The grass's draws (grass.wgsl): entry point and vertices of an instance: 7 blades of 33 vertices with 30 short
/// ones of 15, 9 under-layer cards, 3 cards of the far sward, 7 blades of 9 vertices. Their runs in the list of what is in view are LIST_* there.
const GRASS_DRAWS: [(&str, u32); 4] = [("vs", 681), ("vs_card", 54), ("vs_far", 18), ("vs_mid", 63)];
/// The far sward's place among them.
const GRASS_FAR: usize = 2;
const GRASS_LIST_MID: u64 = 8192 + 65536 + 65536;
/// The far sward reaches this many times as far as the blades, up to a limit (m), on cells of FAR x 0.42 m, this many
/// a side at most.
const GRASS_FAR_REACH: (f32, f32) = (3.2, 200.0);
const GRASS_FAR_MAX: usize = 256;
fn grass_far(radius: f32) -> (f32, i32) {
    let reach = (radius * GRASS_FAR_REACH.0).min(GRASS_FAR_REACH.1).max(radius);
    (reach, ((2.0 * reach / (4.0 * 0.42)) as i32 + 2).min(GRASS_FAR_MAX as i32))
}

/// `PL.grass_cell.z` for the grass prep (`prep` in grass.wgsl): which cells of the lattice it works out. 0 is all of
/// them; otherwise the step the camera's cell took since the last frame (those the grid did not cover are due) and
/// which row in eight is redone.
fn grass_due(last: Option<[i32; 2]>, cell: [i32; 2], n_side: i32, row: u32) -> i32 {
    let Some(last) = last else { return 0 };
    let (dx, dy) = (cell[0] - last[0], cell[1] - last[1]);
    if dx.abs() >= n_side || dy.abs() >= n_side {
        return 0;
    }
    (dx + 32768) | (dy + 2048) << 16 | ((row & 7) as i32) << 28
}

/// Make a shader module from its full text. With `AUTBOT_DUMP_SHADERS=<folder>` the text is also written there, as
/// `<label>-<fingerprint>.wgsl`: two runs that made the same modules leave the same files.
/// With `AUTBOT_SHADER_DIR=<folder>` (for working on shaders) the shared shader files, the sky, the water and the
/// post-processing are read from that folder in place of the ones built in, so a change shows after a restart
/// without a compile (entity.wgsl but for its textured material, which pbr.wgsl replaces). Files that build.rs or a module edits heavily (planet.wgsl) are not looked up.
fn shader_dir_override(mut full: String) -> String {
    let Ok(dir) = std::env::var("AUTBOT_SHADER_DIR") else { return full };
    let hits = full.contains("ray_query<vertex_return>");
    for (name, built_in) in [
        ("common.wgsl", include_str!("../shaders/common.wgsl")),
        ("lighting.wgsl", include_str!("../shaders/lighting.wgsl")),
        ("sky.wgsl", include_str!("../shaders/sky.wgsl")),
        ("cloud_shadow.wgsl", include_str!("../shaders/cloud_shadow.wgsl")),
        ("water.wgsl", include_str!("../shaders/water.wgsl")),
        ("postfx.wgsl", include_str!("../shaders/postfx.wgsl")),
        ("motion.wgsl", include_str!("../shaders/motion.wgsl")),
        ("rt.wgsl", include_str!("../shaders/rt.wgsl")),
        ("gi_update.wgsl", include_str!("../shaders/gi_update.wgsl")),
        ("terrain.wgsl", include_str!("../shaders/terrain.wgsl")),
        ("veg.wgsl", include_str!("../shaders/veg.wgsl")),
        ("cull.wgsl", include_str!("../shaders/cull.wgsl")),
        ("grass.wgsl", include_str!("../shaders/grass.wgsl")),
        ("particle.wgsl", include_str!("../shaders/particle.wgsl")),
        ("precip.wgsl", include_str!("../shaders/precip.wgsl")),
        ("rooms.wgsl", include_str!("../shaders/rooms.wgsl")),
    ] {
        let Ok(disk) = std::fs::read_to_string(std::path::Path::new(&dir).join(name)) else { continue };
        // (lighting.wgsl is cut at its ray tracing stub, which rt.wgsl replaces)
        // (and the ray tracing files are changed where the GPU returns the triangles hit, raytrace.rs)
        let cut = |s: &str| {
            // (and terrain.wgsl at the place where the ray-traced modules get gi_update.wgsl)
            let s = s.split("// RT_STUB_BEGIN").next().unwrap_or("").split("// GI_UPDATE_HERE").next().unwrap_or("");
            if hits { crate::raytrace::with_hits(s) } else { s.to_string() }
        };
        let (a, b) = (cut(built_in), cut(&disk));
        if a != b && full.contains(&a) {
            full = full.replacen(&a, &b, 1);
        }
    }
    if let Ok(disk) = std::fs::read_to_string(std::path::Path::new(&dir).join("entity.wgsl")) {
        let built_in = include_str!("../shaders/entity.wgsl");
        for part in [0, 1] {
            let of = |s: &str| s.split("// PBR_STUB_BEGIN").flat_map(|x| x.split("// PBR_STUB_END")).nth(part * 2).unwrap_or("").to_string();
            let (a, b) = (of(built_in), of(&disk));
            if a != b && !b.is_empty() && full.contains(&a) {
                full = full.replacen(&a, &b, 1);
            }
        }
    }
    full
}

fn make_module(device: &wgpu::Device, name: &str, full: String) -> wgpu::ShaderModule {
    let full = shader_dir_override(full);
    if let Ok(dir) = std::env::var("AUTBOT_DUMP_SHADERS") {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in full.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::fs::write(std::path::Path::new(&dir).join(format!("{safe}-{h:016x}.wgsl")), &full) {
            log::warn!("AUTBOT_DUMP_SHADERS: {e}");
        }
    }
    let desc = wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(full.into()) };
    // wgpu gives every loop a counter that ends it after 2^64 turns, for shaders from strangers. The driver then
    // no longer unrolls the short ones, which cost 7% of the GPU's frame (V100, 1440p high). These shaders are the
    // engine's own, so the counters are left out; the other checks (reads outside a buffer, division by zero) stay.
    // (DirectX 12 keeps them: its compiler unrolls by itself, and has not been timed without them.)
    // AUTBOT_SHADER_CHECKS=1 puts the counters back, to find a shader that hangs.
    let mut checks = wgpu::ShaderRuntimeChecks::checked();
    checks.force_loop_bounding = device.adapter_info().backend == wgpu::Backend::Dx12 || std::env::var("AUTBOT_SHADER_CHECKS").is_ok_and(|v| v == "1");
    // SAFETY: every loop in shaders/ must end: a `for` counts up to a finite bound (NaN ends it too), a `while` halves
    // a range or walks a list of known length, and a ray query runs out of candidates.
    unsafe { device.create_shader_module_trusted(desc, checks) }
}

/// (ground agent) The same module with the terrain shape field compiled in (`SHAPE_CODE` in planet.wgsl).
/// Used for frames in which a body has a `shape` block that needs it; see `FrameData::shaped`.
fn module_shaped(device: &wgpu::Device, name: &str, src: &str) -> wgpu::ShaderModule {
    module_planet(device, name, src, true, true, true, false)
}

/// (ground agent) A module on planet.wgsl with the shape field compiled in or not, the volcano code or not (VOLC_OFF),
/// the river deltas' or not (DELTA_OFF), and the karst's or not (KARST_ON).
fn module_planet(device: &wgpu::Device, name: &str, src: &str, shaped: bool, volc: bool, delta: bool, karst: bool) -> wgpu::ShaderModule {
    make_module(device, name, module_planet_source(src, shaped, volc, delta, karst, crate::raytrace::Code::of(device)))
}

/// The full text of a `module_planet` module (see `module_source`).
pub fn module_planet_source(src: &str, shaped: bool, volc: bool, delta: bool, karst: bool, rt: crate::raytrace::Code) -> String {
    const OFF: &str = "const SHAPE_CODE: bool = false;";
    let mut planet = planet_for(src);
    assert!(planet.contains(VOLC_ON), "planet.wgsl lost its VOLC_CODE switch");
    if !volc {
        planet = planet.replace(VOLC_ON, VOLC_OFF);
    }
    if !delta {
        planet = planet.replace(DELTA_ON, DELTA_OFF);
    }
    assert!(planet.contains(KARST_OFF), "planet.wgsl lost its KARST_CODE switch");
    if karst {
        planet = planet.replace(KARST_OFF, KARST_ON);
    }
    if shaped {
        assert!(planet.contains(OFF), "planet.wgsl lost its SHAPE_CODE switch");
        planet = planet.replace(OFF, "const SHAPE_CODE: bool = true;");
    }
    let full = format!("{}
{}
{}
{}", include_str!("../shaders/common.wgsl"), planet, include_str!("../shaders/lighting.wgsl"), src);
    crate::raytrace::rt_source(&full, rt)
}

fn storage_entry(binding: u32, read_only: bool, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn uniform_entry(binding: u32, dynamic: bool, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: dynamic, min_binding_size: None },
        count: None,
    }
}

fn buf(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16), usage, mapped_at_creation: false })
}

/// Things that moved by themselves, into the motion texture (`keep`: over the camera's motion).
fn draw_movers(postfx: &crate::postfx::PostFx, motion: &crate::movers::MotionPass, arena: &crate::ent_draw::MeshArena, globals: &wgpu::BindGroup, enc: &mut wgpu::CommandEncoder, movers: &[crate::movers::Mover], keep: bool) {
    let mut pass = postfx.motion_pass(enc, keep);
    if !movers.is_empty() {
        pass.set_bind_group(0, globals, &[]);
        motion.draw(&mut pass, &arena.vbuf, &arena.ibuf, movers);
    }
}

fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4, 3 => Float32x2, 4 => Uint32];
    wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &ATTRS }
}

const ALL: wgpu::ShaderStages = wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE);

pub struct GpuInit {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

pub async fn init_gpu(surface: Option<&wgpu::Surface<'_>>, instance: wgpu::Instance) -> anyhow::Result<GpuInit> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await?;
    let rt = crate::raytrace::device_features(&adapter);
    let features = adapter.features() & (wgpu::Features::INDIRECT_FIRST_INSTANCE | wgpu::Features::DEPTH_CLIP_CONTROL | crate::perf::GPU_FEATURES) | rt.unwrap_or(wgpu::Features::empty());
    if !features.contains(wgpu::Features::INDIRECT_FIRST_INSTANCE) {
        anyhow::bail!("GPU does not support INDIRECT_FIRST_INSTANCE (needed for GPU-driven rendering)");
    }
    let mut limits = wgpu::Limits::default().using_resolution(adapter.limits());
    let al = adapter.limits();
    limits.max_storage_buffer_binding_size = al.max_storage_buffer_binding_size;
    limits.max_buffer_size = al.max_buffer_size;
    limits.max_storage_buffers_per_shader_stage = al.max_storage_buffers_per_shader_stage.min(16);
    limits.max_compute_workgroups_per_dimension = al.max_compute_workgroups_per_dimension;
    // (the terrain's fragment stage samples 17 textures with ray tracing and the cloud shadow map: past WebGPU's 16, within
    // what every desktop GPU has, 128 and up on DirectX 12 and Vulkan)
    limits.max_sampled_textures_per_shader_stage = al.max_sampled_textures_per_shader_stage.min(32).max(limits.max_sampled_textures_per_shader_stage);
    if rt.is_some() {
        crate::raytrace::raise_limits(&mut limits, &al);
    }
    log::info!("ray tracing: {}", if rt.is_some() { "available (ray queries)" } else { "not available on this GPU or turned off" });
    let pbr = crate::pbr::device_features(&adapter);
    if !pbr.is_empty() {
        crate::pbr::raise_limits(&mut limits, &al);
    }
    // (a pipeline cache kept between runs where the backend has one, pipecache.rs)
    let features = features | pbr | crate::pipecache::features(&adapter);
    log::info!(
        "textured materials: {}",
        if pbr.is_empty() {
            "not available (vertex colours)"
        } else if pbr.contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            "available, BC compressed"
        } else {
            "available, RGBA8 (no BC formats on this GPU)"
        }
    );
    let desc = wgpu::DeviceDescriptor {
        label: Some("autbot"),
        required_features: features,
        required_limits: limits.clone(),
        // SAFETY: ray queries are an experimental wgpu feature; they are only requested when the adapter has them
        // (raytrace::device_features), and AUTBOT_RAYTRACING=0 turns them off
        experimental_features: if rt.is_some() { unsafe { wgpu::ExperimentalFeatures::enabled() } } else { wgpu::ExperimentalFeatures::disabled() },
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    };
    // (with the `dlss` feature on Vulkan the device carries the extensions DLSS needs, see dlss.rs)
    let (device, queue) = match crate::dlss::request_device(&adapter, &desc, limits) {
        Some(r) => r.map_err(anyhow::Error::msg)?,
        None => adapter.request_device(&desc).await?,
    };
    Ok(GpuInit { instance, adapter, device, queue })
}

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &GpuInit,
        out_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        msaa: u32,
        shadow_res: u32,
        archs: &[Archetype],
        total_slots: u32,
    ) -> Self {
        let device = gpu.device.clone();
        // the pipelines of earlier runs (pipecache.rs); every pipeline below is made through it
        let pipe_cache = crate::pipecache::PipeCache::open(&device, &gpu.adapter.get_info()).map(std::sync::Arc::new);
        let pcache: Option<wgpu::PipelineCache> = pipe_cache.as_ref().map(|c| c.cache.clone());
        let queue = gpu.queue.clone();
        let adapter_name = format!("{} ({:?})", gpu.adapter.get_info().name, gpu.adapter.get_info().backend);
        // Anti-aliasing is temporal (see postfx.rs); the scene is rendered single-sample.
        let _ = msaa;
        let msaa = 1;
        let copy_dst = wgpu::BufferUsages::COPY_DST;

        // --- shared resources
        let globals_buf = buf(&device, "globals", std::mem::size_of::<Globals>() as u64, wgpu::BufferUsages::UNIFORM | copy_dst);
        let stamps_buf = buf(&device, "stamps", STAMPS_BUF_MIN, wgpu::BufferUsages::STORAGE | copy_dst);
        let planets_buf = buf(&device, "planets", PLANETS_SIZE, wgpu::BufferUsages::UNIFORM | copy_dst);
        let vary_buf = buf(&device, "biome variants", VARY_SIZE, wgpu::BufferUsages::UNIFORM | copy_dst);
        let earth_view = Self::map_tex(&device, 1, 1).create_view(&Default::default());
        let pass_buf = buf(&device, "pass", PASS_STRIDE * (PASS_LOCAL + 6 * crate::local_shadows::MAX_LIGHTS as u64), wgpu::BufferUsages::UNIFORM | copy_dst);
        let (shadow_tex, shadow_layers) = Self::make_shadow(&device, shadow_res);
        let sky_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky lut"),
            size: wgpu::Extent3d { width: SKY_W, height: SKY_H, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let sky_view = sky_tex.create_view(&Default::default());
        let dummy_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dummy depth"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 4 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy_depth_view = dummy_depth.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let dummy_sky = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dummy sky"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy_sky_view = dummy_sky.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let lin_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let rt_on = device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        // textured PBR materials (pbr.rs): where the GPU has texture binding arrays
        let pbr_on = device.features().contains(wgpu::Features::TEXTURE_BINDING_ARRAY | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING);
        crate::pbr::set_supported(pbr_on);
        crate::pbr::set_bc(pbr_on && device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC));
        let mut globals_entries = vec![
                uniform_entry(0, false, ALL),
                storage_entry(1, true, ALL),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: ALL, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: ALL, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                uniform_entry(9, false, ALL),
                // the Earth map (earth.rs)
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                // variants inside the biomes (biomes.rs `vary_rows`)
                uniform_entry(12, false, ALL),
                // local lights and their clusters (lights.rs)
                storage_entry(11, true, ALL),
                // last frame's finished colour (for reflections in water)
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                // the clouds' shadow round the camera (cloudshadow.rs)
                wgpu::BindGroupLayoutEntry {
                    binding: 19,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                // the local lights' shadow maps (local_shadows.rs)
                wgpu::BindGroupLayoutEntry {
                    binding: 23,
                    visibility: ALL,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
        ];
        // the clouds' noise and the finished sky (skyatmo.rs, 24 to 28)
        globals_entries.extend(crate::skyatmo::layout_entries(ALL));
        // what buildings are made of (surftex.rs, 30 to 32)
        globals_entries.extend(crate::vegtex_gpu::Walls::layout_entries());
        if rt_on {
            globals_entries.extend(crate::raytrace::layout_entries(&device));
        }
        let bgl_globals = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("globals"), entries: &globals_entries });
        // The same without the two TLASes, for the passes that never trace (culling, bakes, shadow maps, post).
        // wgpu walks every instance of a TLAS at submit once for each time a bind group holding it was bound
        // (wgpu-core 30 `validate_acceleration_structure_actions`); binding the TLASes only where rays are shot
        // took `render submit` from about 6 ms to under 1 on a 4090 (see docs/RENDERING.md). The engine's copy of
        // wgpu-core (vendor/wgpu-core) walks them only after something was built.
        let globals_lite_entries: Vec<wgpu::BindGroupLayoutEntry> = globals_entries.iter().filter(|e| !GLOBALS_TLAS_BINDINGS.contains(&e.binding)).cloned().collect();
        let bgl_globals_lite = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("globals (no TLAS)"), entries: &globals_lite_entries });
        let shadow_array_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let m_postfx = module(&device, "postfx", &crate::hdr::with_hdr(include_str!("../shaders/postfx.wgsl")), true);
        // cloud shadows (cloudshadow.rs): baked in the compute pass, sampled through binding 19
        // the air's tables, the cloud noise and the maps of the finished sky (skyatmo.rs)
        let m_sky_lite = module(&device, "sky", include_str!("../shaders/sky.wgsl"), true);
        let skyatmo = crate::skyatmo::SkyAtmo::new(&device, &queue, &m_sky_lite, &bgl_globals_lite);
        let cloud = crate::cloudshadow::CloudShadow::new(&device, &queue, &module(&device, "cloud shadow", include_str!("../shaders/cloud_shadow.wgsl"), true), &bgl_globals_lite);
        let cloud_white = crate::cloudshadow::white(&device, &queue);
        let postfx = crate::postfx::PostFx::new(&device, &m_postfx, &bgl_globals_lite, out_format, width, height);
        let motion = crate::movers::MotionPass::new(&device, &module(&device, "motion", include_str!("../shaders/motion.wgsl"), true), &bgl_globals_lite, vertex_layout(), postfx.depth());
        let depth2d = |label: &str, size: u32| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let sky_map_view = depth2d("sky occlusion map", SKY_MAP_RES);
        let dummy_depth2d_view = depth2d("dummy depth 2d", 1);
        let lights_buf = buf(&device, "lights", crate::lights::LIGHTS_BUFFER as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        // clustered lights (lights.rs): a compute pass sorts the lights into the clusters of the view
        let (p_light_clusters, bg_light_clusters) = {
            let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("light clusters"), entries: &[storage_entry(0, false, wgpu::ShaderStages::COMPUTE)] });
            let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("light clusters"), source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/light_clusters.wgsl").into()) });
            let l = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("light clusters"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
            let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("light clusters"), layout: Some(&l), module: &m, entry_point: Some("bin"), compilation_options: Default::default(), cache: None });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("light clusters bg"), layout: &bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: lights_buf.as_entire_binding() }] });
            (p, bg)
        };
        // --- procedural vegetation + ground textures (generated on the CPU, see vegtex.rs)
        let (bgl_vegtex, bg_vegtex, bgl_groundtex, bg_groundtex, leaf_view, walls) = crate::vegtex_gpu::build(&device, &queue, archs);
        // ray tracing (raytrace.rs): the acceleration structures are bound with the globals
        let rt_usage = if rt_on { wgpu::BufferUsages::BLAS_INPUT } else { wgpu::BufferUsages::empty() };
        let rt = rt_on.then(|| crate::raytrace::Rt::new(&device, archs, crate::terrain::GRID * crate::terrain::GRID * 6));
        // the ray-traced shadow denoiser (denoise.rs) and the stand-in for its output outside the main pass
        let rt_vis_dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("rt visibility dummy"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let mut denoise = rt_on.then(|| crate::denoise::Denoiser::new(&device, &module(&device, "denoise", include_str!("../shaders/denoise.wgsl"), true), &bgl_globals, width, height));
        if let Some(d) = denoise.as_mut() {
            d.bind(&device, postfx.depth());
        }
        let vis_main = denoise.as_ref().map_or(&rt_vis_dummy, |d| d.output());
        let make_gvc = |tlas: bool, shadow: &wgpu::TextureView, sky: &wgpu::TextureView, fb: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView), occ: &wgpu::TextureView, vis: &wgpu::TextureView, cl: &wgpu::TextureView| {
            Self::make_globals_bg(&device, if tlas { &bgl_globals } else { &bgl_globals_lite }, tlas, &globals_buf, &stamps_buf, shadow, &shadow_sampler, sky, &lin_sampler, fb, occ, &planets_buf, &lights_buf, &vary_buf, &earth_view, cl, &dummy_depth_view, &skyatmo.views, !tlas && std::ptr::eq(cl, &cloud_white), &walls, rt.as_ref().map(|r| (r, &leaf_view, vis)))
        };
        let make_gv = |tlas: bool, shadow: &wgpu::TextureView, sky: &wgpu::TextureView, fb: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView), occ: &wgpu::TextureView, vis: &wgpu::TextureView| make_gvc(tlas, shadow, sky, fb, occ, vis, cloud.view());
        let make_g = |tlas: bool, shadow: &wgpu::TextureView, sky: &wgpu::TextureView, fb: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView), occ: &wgpu::TextureView| make_gv(tlas, shadow, sky, fb, occ, &rt_vis_dummy);
        // (the shadow, culling and sky / cloud bake passes never read the cloud map: they hold a white stand-in, so
        // the bake can write the map)
        let make_gw = |tlas: bool, shadow: &wgpu::TextureView, sky: &wgpu::TextureView, fb: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView), occ: &wgpu::TextureView| make_gvc(tlas, shadow, sky, fb, occ, &rt_vis_dummy, &cloud_white);
        let bg_main = [make_gv(true, &shadow_array_view, &sky_view, postfx.feedback(0), &sky_map_view, vis_main), make_gv(true, &shadow_array_view, &sky_view, postfx.feedback(1), &sky_map_view, vis_main)];
        let bg_glass = [make_gv(true, &shadow_array_view, &sky_view, postfx.glass_feedback(0), &sky_map_view, vis_main), make_gv(true, &shadow_array_view, &sky_view, postfx.glass_feedback(1), &sky_map_view, vis_main)];
        let bg_post = make_g(false, &shadow_array_view, &sky_view, postfx.dummy_feedback(), &dummy_depth2d_view);
        let bg_denoise = make_g(true, &shadow_array_view, &sky_view, postfx.dummy_feedback(), &dummy_depth2d_view);
        let bg_shadow = make_gw(false, &dummy_depth_view, &sky_view, postfx.dummy_feedback(), &dummy_depth2d_view);
        let bg_trace = make_gw(true, &dummy_depth_view, &sky_view, postfx.dummy_feedback(), &dummy_depth2d_view);
        let bg_skybake = make_gw(false, &dummy_depth_view, &dummy_sky_view, postfx.dummy_feedback(), &dummy_depth2d_view);

        let bgl_pass = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("pass"), entries: &[uniform_entry(0, true, ALL)] });
        let bg_pass = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pass bg"),
            layout: &bgl_pass,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &pass_buf, offset: 0, size: std::num::NonZeroU64::new(PASS_STRIDE) }),
            }],
        });
        let bgl_sky_out = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky out"),
            entries: &crate::skyatmo::bake_entries(),
        });
        let bg_sky_out = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky out bg"),
            layout: &bgl_sky_out,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&sky_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&skyatmo.trans) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&skyatmo.multi) },
            ],
        });

        // --- vegetation meshes
        let mut all = Mesh::default();
        let mut lod_ranges = vec![];
        let mut lod_cutout = vec![];
        let mut arch_cpu = vec![];
        for a in archs {
            let mut ranges = vec![];
            for m in &a.lods {
                ranges.push(MeshRange { first_index: all.indices.len() as u32, index_count: m.indices.len() as u32, base_vertex: all.vertices.len() as i32, radius: 0.0 });
                all.vertices.extend_from_slice(&m.vertices);
                all.indices.extend_from_slice(&m.indices);
            }
            lod_ranges.push(ranges);
            // leaf cards and impostors are cut out in veg.wgsl
            lod_cutout.push(a.lods.iter().map(|m| m.vertices.iter().any(|v| matches!(v.flags & 0xff, 1 | 2 | 3))).collect::<Vec<bool>>());
            let tree = a.class == crate::treegen::Class::Tree;
            let shadow = if !a.casts_shadow { 0.0 } else if tree { 1.0 } else { 0.5 };
            arch_cpu.push(ArchGpu { lod_d: [0.0; 4], bound: [a.bound_center_y, a.bound_radius, a.lods.len() as f32, shadow], thin: [0.0; 4], season: crate::treegen::season_traits(&a.species) });
        }
        // the low-poly art style's meshes share the buffers; only the draw arguments differ
        let mut lp_ranges = vec![];
        for a in archs {
            let mut ranges = vec![];
            for m in &a.lowpoly {
                ranges.push(MeshRange { first_index: all.indices.len() as u32, index_count: m.indices.len() as u32, base_vertex: all.vertices.len() as i32, radius: 0.0 });
                all.vertices.extend_from_slice(&m.vertices);
                all.indices.extend_from_slice(&m.indices);
            }
            lp_ranges.push(ranges);
        }
        // the large animals come after them, each kind under a list of its own (the low-poly style draws the same meshes)
        for list in [&mut lod_ranges, &mut lp_ranges] {
            list.resize(ARCH_BEAST, vec![]);
        }
        lod_cutout.resize(ARCH_BEAST, vec![]);
        for lods in crate::beasts::all() {
            let mut ranges = vec![];
            for m in &lods {
                ranges.push(MeshRange { first_index: all.indices.len() as u32, index_count: m.indices.len() as u32, base_vertex: all.vertices.len() as i32, radius: 0.0 });
                all.vertices.extend_from_slice(&m.vertices);
                all.indices.extend_from_slice(&m.indices);
            }
            lod_cutout.push(vec![false; lods.len()]);
            lp_ranges.push(ranges.clone());
            lod_ranges.push(ranges);
        }
        let lod_cutout_lp: Vec<Vec<bool>> = lod_cutout.iter().map(|c| vec![false; c.len()]).collect();
        let arch_dist: Vec<f32> = archs.iter().map(|a| if a.class == crate::treegen::Class::Tree { 0.0 } else { a.draw_dist }).collect();
        log::info!("vegetation meshes: {} vertices, {} triangles", all.vertices.len(), all.indices.len() / 3);
        let veg_vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("veg vb"), contents: bytemuck::cast_slice(&all.vertices), usage: wgpu::BufferUsages::VERTEX | rt_usage });
        let veg_ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("veg ib"), contents: bytemuck::cast_slice(&all.indices), usage: wgpu::BufferUsages::INDEX });
        let arch_buf = buf(&device, "arch", ((HERD_AT + 1) * std::mem::size_of::<ArchGpu>() + HERD_N * HERD_N * 4) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        // (the large animals' rigs ride behind the archetypes: BZ_RIG in veg.wgsl)
        let rigs: Vec<[f32; 4]> = (0..crate::beasts::KINDS).flat_map(crate::beasts::rig).collect();
        queue.write_buffer(&arch_buf, (MAX_ARCH * std::mem::size_of::<ArchGpu>()) as u64, bytemuck::cast_slice(&rigs));

        // slot capacities
        let mut slots = vec![[0u32; 2]; NUM_SLOTS];
        let mut args_template = vec![0u32; NUM_SLOTS * 5];
        let mut args_template_lp = vec![0u32; NUM_SLOTS * 5];
        let mut offset = 0u32;
        let full_cap = |v: usize, a: usize, l: usize| -> u32 {
            let is_tree = a < archs.len() && archs[a].class == crate::treegen::Class::Tree;
            // A LOD that has at least as many triangles as the finer one before it only
            // pays off for the camera (less overdraw / aliasing); shadows skip it and the
            // culling pass falls through to the next coarser LOD.
            let dominated = |a: usize, l: usize| l > 0 && l + 1 < archs[a].lods.len() && archs[a].lods[l].triangles() >= archs[a].lods[l - 1].triangles();
            if a >= ARCH_BEAST {
                // (the nearest level carries the fur and casts its shadow from the next)
                return match (a - ARCH_BEAST < crate::beasts::KINDS, v, l) {
                    (false, _, _) | (_, 1.., 0) => 0,
                    (_, _, 0) => 256,
                    (_, _, 1) => 1_024,
                    (_, _, 2) => 3_000,
                    _ => 8_000,
                };
            }
            match (v, is_tree, l) {
                _ if a >= archs.len() || l >= archs[a].lods.len() => 0,
                _ if v > 0 && !archs[a].casts_shadow => 0,
                _ if v > 0 && dominated(a, l) => 0,
                (0, true, 0) => 8_000,
                (0, true, 1) => 60_000,
                (0, true, 2) => 200_000,
                (0, true, 3) => 1_500_000,
                (0, false, 0) => 24_000,
                (0, false, _) => 40_000,
                (1, true, 0) => 6_000,
                (_, true, 0) => 0,
                (_, true, 1) => 40_000,
                (_, true, 2) => 60_000,
                (_, true, 3) => 200_000,
                (1 | 2, false, _) => 12_000,
                _ => 0,
            }
        };
        // the lists share one storage binding: a device that allows less than they need (128 MB on old GPUs and
        // software renderers) gets shorter ones. AUTBOT_VIS_CAP_DIV shrinks them further.
        let vis_cap_div: u32 = {
            let asked = std::env::var("AUTBOT_VIS_CAP_DIV").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
            let entries: u64 = (0..NUM_VIEWS).flat_map(|v| (0..MAX_ARCH).flat_map(move |a| (0..4).map(move |l| (v, a, l)))).map(|(v, a, l)| full_cap(v, a, l) as u64).sum();
            let limits = device.limits();
            let most = (limits.max_storage_buffer_binding_size as u64).min(limits.max_buffer_size) / 4;
            asked.max(entries.div_ceil(most.max(1)) as u32)
        };
        for v in 0..NUM_VIEWS {
            for a in 0..MAX_ARCH {
                for l in 0..4 {
                    let slot = (v * MAX_ARCH + a) * 4 + l;
                    let cap = full_cap(v, a, l) / vis_cap_div;
                    slots[slot] = [offset, cap];
                    if cap > 0 {
                        let r = lod_ranges[a][l];
                        args_template[slot * 5] = r.index_count;
                        args_template[slot * 5 + 2] = r.first_index;
                        args_template[slot * 5 + 3] = r.base_vertex as u32;
                        args_template[slot * 5 + 4] = offset;
                        if let Some(r) = lp_ranges[a].get(l) {
                            args_template_lp[slot * 5] = r.index_count;
                            args_template_lp[slot * 5 + 2] = r.first_index;
                            args_template_lp[slot * 5 + 3] = r.base_vertex as u32;
                            args_template_lp[slot * 5 + 4] = offset;
                        }
                    }
                    offset += cap;
                }
            }
        }
        log::info!("visible list capacity: {} entries ({} MB)", offset, offset as u64 * 4 / 1_000_000);
        let slots_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("slots"), contents: bytemuck::cast_slice(&slots), usage: wgpu::BufferUsages::STORAGE });
        let visible_buf = buf(&device, "visible", offset as u64 * 4, wgpu::BufferUsages::STORAGE);
        let args_buf = buf(&device, "args", (NUM_SLOTS * 20) as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_SRC | copy_dst);
        let veg_draws_buf = buf(&device, "veg draws", (NUM_SLOTS * 20) as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT);
        let veg_order_buf = buf(&device, "veg draw order", (NUM_SLOTS * 4) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let ent_args_buf = buf(&device, "entity draws", 1024 * 20, wgpu::BufferUsages::INDIRECT | copy_dst);
        let cull_buf = buf(&device, "cull params", std::mem::size_of::<CullParams>() as u64, wgpu::BufferUsages::UNIFORM | copy_dst);
        let inst_bytes = total_slots as u64 * TILE_CAP as u64 * 16;
        let inst_buf = buf(&device, "instances", inst_bytes, wgpu::BufferUsages::STORAGE | copy_dst);
        let counts_buf = buf(&device, "tile counts", total_slots as u64 * 4, wgpu::BufferUsages::STORAGE | copy_dst);
        let tile_xf_buf = buf(&device, "tile xf", total_slots as u64 * 48, wgpu::BufferUsages::STORAGE | copy_dst);
        let tile_aux_buf = buf(&device, "tile aux", total_slots as u64 * 64, wgpu::BufferUsages::STORAGE | copy_dst);
        log::info!("instance pool: {} tile slots, {} MB", total_slots, inst_bytes / 1_000_000);

        let cs = wgpu::ShaderStages::COMPUTE;
        let bgl_cull = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cull"),
            entries: &[
                storage_entry(0, true, cs),
                storage_entry(1, true, cs),
                storage_entry(2, true, cs),
                storage_entry(3, true, cs),
                storage_entry(4, false, cs),
                storage_entry(5, false, cs),
                uniform_entry(6, false, cs),
                storage_entry(7, true, cs),
                storage_entry(8, true, cs),
                storage_entry(9, false, cs),
                storage_entry(10, true, cs),
            ],
        });
        let bgl_tiles = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cull tiles"),
            entries: &[storage_entry(0, true, cs), storage_entry(1, true, cs), storage_entry(2, false, cs), storage_entry(3, false, cs), storage_entry(4, true, cs), uniform_entry(6, false, cs)],
        });
        let tile_dispatch_buf = buf(&device, "tile dispatch", 16, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT);
        let (tile_bounds_buf, tile_list_buf) = Self::make_tile_buffers(&device, total_slots);
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let bgl_veg = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("veg"),
            entries: &[storage_entry(0, true, vf), storage_entry(1, true, vf), storage_entry(2, true, vf), storage_entry(3, true, vf), storage_entry(4, true, vf)],
        });
        let (bg_cull, bg_veg) = Self::make_veg_groups(&device, &bgl_cull, &bgl_veg, &inst_buf, &counts_buf, &arch_buf, &slots_buf, &args_buf, &visible_buf, &cull_buf, &tile_list_buf, &tile_xf_buf, &tile_aux_buf, &veg_draws_buf, &veg_order_buf);
        let bg_tiles = Self::make_tile_group(&device, &bgl_tiles, &counts_buf, &tile_bounds_buf, &tile_list_buf, &tile_dispatch_buf, &cull_buf, &tile_xf_buf);

        // --- terrain
        let mut grid_idx = vec![];
        let row = GRID + 1;
        // Quads are emitted in small square blocks, not in rows of 32: the GPU only reuses
        // a shaded vertex if it was used a few triangles ago, and every vertex here runs the
        // whole terrain recipe. The triangles themselves are the same as in row order.
        const BLOCK: u32 = 4;
        for bz in (0..GRID).step_by(BLOCK as usize) {
            for bx in (0..GRID).step_by(BLOCK as usize) {
                for z in bz..(bz + BLOCK).min(GRID) {
                    for x in bx..(bx + BLOCK).min(GRID) {
                        let i = z * row + x;
                        // alternate diagonals for nicer shading
                        if (x + z) % 2 == 0 {
                            grid_idx.extend_from_slice(&[i, i + row, i + 1, i + 1, i + row, i + row + 1]);
                        } else {
                            grid_idx.extend_from_slice(&[i, i + row + 1, i + 1, i, i + row, i + row + 1]);
                        }
                    }
                }
            }
        }
        let grid_ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("grid ib"), contents: bytemuck::cast_slice(&grid_idx), usage: wgpu::BufferUsages::INDEX | rt_usage | if rt_on { wgpu::BufferUsages::STORAGE } else { wgpu::BufferUsages::empty() } });
        let nodes_buf = buf(&device, "nodes", (MAX_NODES * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let shadow_nodes_buf = buf(&device, "shadow nodes", (MAX_NODES * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let water_nodes_buf = buf(&device, "water nodes", (MAX_NODES * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bgl_storage_r = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("storage r"), entries: &[storage_entry(0, true, vf)] });
        let bgl_storage_w = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("storage w"), entries: &[storage_entry(0, false, cs)] });
        let one = |b: &wgpu::Buffer, l: &wgpu::BindGroupLayout| device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: l, entries: &[wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() }] });
        // (ground agent) terrain and water nodes come with the table of baked shape multipliers (a stand-in until a shaped body is drawn)
        let bgl_nodes = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("nodes"), entries: &[storage_entry(0, true, vf), storage_entry(1, true, wgpu::ShaderStages::VERTEX), storage_entry(2, true, wgpu::ShaderStages::VERTEX)] });
        // the ground cache: as many places as one binding may hold (a software renderer allows 128 MB)
        let vc_n = VC_SLOTS.min((device.limits().max_storage_buffer_binding_size as usize / (VC_VERTS * VC_VERT_BYTES)).saturating_sub(1));
        let vc_buf = buf(&device, "ground cache", (vc_n.max(1) * VC_VERTS * VC_VERT_BYTES) as u64, wgpu::BufferUsages::STORAGE | rt_usage);
        let vc_index_buf = buf(&device, "ground cache index", (2 * MAX_NODES * 4) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let vc_jobs_buf = buf(&device, "ground cache jobs", ((VC_SLOTS + 1) * 16) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let vc_job_nodes_buf = buf(&device, "ground cache job nodes", ((VC_SLOTS + 1) * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bgl_nodes_vc = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("nodes cached"), entries: &[storage_entry(0, true, vf), storage_entry(3, true, wgpu::ShaderStages::VERTEX), storage_entry(4, true, wgpu::ShaderStages::VERTEX)] });
        let bgl_vbake = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ground cache bake"), entries: &[storage_entry(0, true, cs), storage_entry(1, true, cs), storage_entry(2, true, cs), storage_entry(5, false, cs), storage_entry(6, true, cs)] });
        let vc_bg = |nodes: &wgpu::Buffer| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("nodes cached bg"), layout: &bgl_nodes_vc, entries: &[wgpu::BindGroupEntry { binding: 0, resource: nodes.as_entire_binding() }, wgpu::BindGroupEntry { binding: 3, resource: vc_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 4, resource: vc_index_buf.as_entire_binding() }] });
        let bg_terrain_vc = vc_bg(&nodes_buf);
        let bg_terrain_shadow_vc = vc_bg(&shadow_nodes_buf);
        let wc_n = WC_SLOTS.min((device.limits().max_storage_buffer_binding_size as usize / (VC_VERTS * WC_VERT_BYTES)).saturating_sub(1));
        let wc_buf = buf(&device, "water bed cache", (wc_n.max(1) * VC_VERTS * WC_VERT_BYTES) as u64, wgpu::BufferUsages::STORAGE);
        let wc_index_buf = buf(&device, "water bed cache index", (MAX_NODES * 4) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let wc_jobs_buf = buf(&device, "water bed cache jobs", ((WC_SLOTS + 1) * 16) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let wc_job_nodes_buf = buf(&device, "water bed cache job nodes", ((WC_SLOTS + 1) * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bg_water_vc = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("water cached bg"), layout: &bgl_nodes_vc, entries: &[wgpu::BindGroupEntry { binding: 0, resource: water_nodes_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 3, resource: wc_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 4, resource: wc_index_buf.as_entire_binding() }] });
        // (vegetation) the gullies baked per node (gully_at in terrain.wgsl): the drawn nodes' places, then the texels
        let gully_data = buf(&device, "gully bake", ((GULLY_TEXELS_AT + GULLY_SLOTS * GULLY_TEXELS) * 16) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bgl_gully_bake = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("gully bake"), entries: &[storage_entry(0, true, cs), storage_entry(1, true, cs), storage_entry(2, false, cs)] });
        let gbake_nodes_buf = buf(&device, "gully bake nodes", ((GULLY_SLOTS + 1) * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let gbake_slots_buf = buf(&device, "gully bake slots", ((GULLY_SLOTS + 1) * 4) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bg_gully_bake = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("gully bake bg"), layout: &bgl_gully_bake, entries: &[wgpu::BindGroupEntry { binding: 0, resource: gbake_nodes_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: gbake_slots_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: gully_data.as_entire_binding() }] });
        let bgl_shape_bake = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("shape bake"), entries: &[storage_entry(0, true, cs), storage_entry(1, false, cs)] });
        let bake_nodes_buf = buf(&device, "bake nodes", ((crate::shape::BAKE_SLOTS + 1) * 64) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let shape_stand_in = buf(&device, "shape bake (none)", 64, wgpu::BufferUsages::STORAGE);
        let bg_terrain = Self::nodes_bg(&device, &bgl_nodes, &nodes_buf, &shape_stand_in, &gully_data);
        let bg_terrain_shadow = Self::nodes_bg(&device, &bgl_nodes, &shadow_nodes_buf, &shape_stand_in, &gully_data);
        let bg_water = Self::nodes_bg(&device, &bgl_nodes, &water_nodes_buf, &shape_stand_in, &gully_data);
        let bg_vbake = Self::vbake_bg(&device, &bgl_vbake, &vc_job_nodes_buf, &shape_stand_in, &gully_data, &vc_buf, &vc_jobs_buf);
        let bg_wbake = Self::vbake_bg(&device, &bgl_vbake, &wc_job_nodes_buf, &shape_stand_in, &gully_data, &wc_buf, &wc_jobs_buf);

        // --- grass
        let tuft_cap = 600 * 600;
        let tuft_buf = buf(&device, "tufts", tuft_cap as u64 * 32, wgpu::BufferUsages::STORAGE);
        // (the far sward's tufts, behind a head of one: grass.wgsl FarHead)
        let tuft_far_buf = buf(&device, "far tufts", (GRASS_FAR_MAX * GRASS_FAR_MAX + 1) as u64 * 32, wgpu::BufferUsages::STORAGE | copy_dst);
        // what is in view, a run for each draw (grass.wgsl LIST_*), and the draws' arguments
        let grass_list = buf(&device, "grass in view", (GRASS_LIST_MID + tuft_cap as u64) * 4, wgpu::BufferUsages::STORAGE);
        let grass_args = buf(&device, "grass draws", 64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT | copy_dst);
        let bgl_grass = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("grass"), entries: &[0, 1, 2].map(|b| storage_entry(b, true, wgpu::ShaderStages::VERTEX)) });
        let bgl_gather = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("grass gather"), entries: &[0, 1, 2, 3].map(|b| storage_entry(b, b < 2, cs)) });
        let bind = |label, layout: &wgpu::BindGroupLayout, bufs: &[&wgpu::Buffer]| {
            let entries: Vec<_> = bufs.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let bg_grass_r = bind("grass", &bgl_grass, &[&tuft_buf, &tuft_far_buf, &grass_list]);
        let bg_gather = bind("grass gather", &bgl_gather, &[&tuft_buf, &tuft_far_buf, &grass_list, &grass_args]);
        let bg_grass_far_w = one(&tuft_far_buf, &bgl_storage_w);
        let bg_grass_w = one(&tuft_buf, &bgl_storage_w);
        let bg_herd_w = one(&arch_buf, &bgl_storage_w);

        // --- entities
        let ent_size = std::mem::size_of::<EntGpu>();
        let ent_ceiling = crate::ent_draw::MAX_INSTANCES.min(device.limits().max_storage_buffer_binding_size as usize / ent_size).min(device.limits().max_buffer_size as usize / ent_size);
        let ent_cap = crate::ent_draw::FIRST_INSTANCES.min(ent_ceiling);
        let ent_buf = buf(&device, "ents", (ent_cap * ent_size) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bg_ent = one(&ent_buf, &bgl_storage_r);
        let particle_buf = buf(&device, "particles", (MAX_PARTICLES * std::mem::size_of::<ParticleGpu>()) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let bg_particles = one(&particle_buf, &bgl_storage_r);
        // (room for the primitives and a town's building kit before the first growth: 8 MiB of vertices, 4 of indices)
        let mut ent_arena = crate::ent_draw::MeshArena::new(&device, 1 << 18, 1 << 20, rt_usage | wgpu::BufferUsages::STORAGE);
        let mut ent_meshes = rustc_hash::FxHashMap::default();
        for (name, m) in crate::scene::primitive_meshes() {
            if let Some(r) = ent_arena.add(&device, &queue, &m) {
                ent_meshes.insert(name.to_string(), r);
            }
        }

        // --- text
        let fs = wgpu::ShaderStages::FRAGMENT;
        let atlas = Self::font_atlas(&device, &queue);
        let glyph_buf = buf(&device, "glyphs", (MAX_GLYPHS * 32) as u64, wgpu::BufferUsages::STORAGE | copy_dst);
        let text_screen_buf = buf(&device, "text screen", 48, wgpu::BufferUsages::UNIFORM | copy_dst);
        let minimap_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("minimap"),
            size: wgpu::Extent3d { width: MINIMAP_TEX, height: MINIMAP_TEX, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let minimap_view = minimap_tex.create_view(&Default::default());
        let minimap_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("minimap"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let bgl_text = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("text"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                storage_entry(1, true, wgpu::ShaderStages::VERTEX),
                uniform_entry(2, false, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: fs, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let bg_text = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("text bg"),
            layout: &bgl_text,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&atlas) },
                wgpu::BindGroupEntry { binding: 1, resource: glyph_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: text_screen_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&minimap_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&minimap_sampler) },
            ],
        });

        // --- pipelines
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, immediate_size: 0 });
        let cull_shared = include_str!("../shaders/cull_shared.wgsl");
        // (the shader modules are parsed and checked on all cores: the terrain's alone is 300 KB of WGSL, ten times over)
        use rayon::prelude::*;
        let terrain_src = include_str!("../shaders/terrain.wgsl");
        // the low-poly art style's flat ground: the same shader with its `LOWPOLY_CODE` switched on
        const LP_OFF: &str = "const LOWPOLY_CODE: bool = false;";
        assert!(terrain_src.contains(LP_OFF), "terrain.wgsl lost its LOWPOLY_CODE switch");
        let terrain_lp = terrain_src.replace(LP_OFF, "const LOWPOLY_CODE: bool = true;");
        let dev = &device;
        let cull_src = format!("{cull_shared}\n{}", include_str!("../shaders/cull.wgsl"));
        let ent_src = if pbr_on { crate::pbr::pbr_source(ENTITY_WGSL) } else { ENTITY_WGSL.to_string() };
        let cull_tiles_src = format!("{cull_shared}\n{}", include_str!("../shaders/cull_tiles.wgsl"));
        type ModJob<'a> = Box<dyn Fn() -> wgpu::ShaderModule + Send + Sync + 'a>;
        let mods: Vec<wgpu::ShaderModule> = {
        let mod_jobs: Vec<ModJob> = vec![
            Box::new(|| module(dev, "cull", &cull_src, true)),
            Box::new(|| module(dev, "cull tiles", &cull_tiles_src, true)),
            Box::new(|| module(dev, "sky", include_str!("../shaders/sky.wgsl"), true)),
            Box::new(|| module(dev, "terrain", terrain_src, true)),
            Box::new(|| module(dev, "veg", include_str!("../shaders/veg.wgsl"), true)),
            Box::new(|| module(dev, "grass", include_str!("../shaders/grass.wgsl"), true)),
            Box::new(|| module(dev, "water", include_str!("../shaders/water.wgsl"), true)),
            Box::new(|| module_shaped(dev, "terrain shaped", terrain_src)),
            Box::new(|| module_planet(dev, "terrain without volcanoes", terrain_src, false, false, false, false)),
            Box::new(|| module_planet(dev, "terrain without volcanoes", terrain_src, true, false, false, false)),
            // (vegetation) and without the volcanoes but with the river deltas, for the nodes a delta reaches (Terrain::variant 4 and 5)
            Box::new(|| module_planet(dev, "terrain with deltas", terrain_src, false, false, true, false)),
            Box::new(|| module_planet(dev, "terrain with deltas", terrain_src, true, false, true, false)),
            Box::new(|| module_planet(dev, "terrain karst", terrain_src, false, true, true, true)),
            Box::new(|| module_planet(dev, "terrain karst", terrain_src, true, true, true, true)),
            Box::new(|| module(dev, "terrain low-poly", &terrain_lp, true)),
            Box::new(|| module_shaped(dev, "terrain low-poly shaped", &terrain_lp)),
            Box::new(|| module_shaped(dev, "grass shaped", include_str!("../shaders/grass.wgsl"))),
            Box::new(|| module_shaped(dev, "water shaped", include_str!("../shaders/water.wgsl"))),
            Box::new(|| module(dev, "entity", &ent_src, true)),
            Box::new(|| module(dev, "particle", include_str!("../shaders/particle.wgsl"), true)),
            Box::new(|| module(dev, "text", &crate::hdr::with_hdr(include_str!("../shaders/text.wgsl")), false)),
            Box::new(|| module(dev, "gully bake", include_str!("../shaders/gully_bake.wgsl"), true)),
            Box::new(|| module(dev, "precip", include_str!("../shaders/precip.wgsl"), true)),
        ];
        mod_jobs.par_iter().map(|j| j()).collect()
        };
        let mut mods = mods.into_iter();
        let mut next = || mods.next().unwrap();
        let (m_cull, m_cull_tiles, m_sky, m_terrain, m_veg, m_grass, m_water, m_terrain_s) = (next(), next(), next(), next(), next(), next(), next(), next());
        let m_terrain_nv = [next(), next()];
        let m_terrain_dl = [next(), next()];
        let m_terrain_k = [next(), next()];
        let (m_terrain_lp, m_terrain_lp_s, m_grass_s, m_water_s, m_ent, m_particle, m_text, m_gully_bake, m_precip) = (next(), next(), next(), next(), next(), next(), next(), next(), next());

        // (what these two describe is made further down, all together: `make_together!`)
        let compute = |l: &wgpu::PipelineLayout, m: &wgpu::ShaderModule, entry: &'static str| {
            let (device, l, m, pc) = (device.clone(), l.clone(), m.clone(), pcache.clone());
            Lazy::new(move || crate::pipecache::timed(entry, || device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: Some(&l), module: &m, entry_point: Some(entry), compilation_options: Default::default(), cache: pc.as_ref() })))
        };
        let hiz = crate::hiz::HiZ::new(&device, postfx.depth(), width, height, 1);
        let sky_clouds = crate::sky_clouds::SkyClouds::new(&device, &m_sky_lite, &bgl_globals_lite, &hiz.bgl_cull, width, height);
        let l_cull = layout(&[Some(&bgl_globals_lite), Some(&bgl_cull), Some(&hiz.bgl_cull)]);
        let p_cull = compute(&l_cull, &m_cull, "cull");
        let p_finalize = compute(&l_cull, &m_cull, "finalize");
        let l_tiles = layout(&[Some(&bgl_globals_lite), Some(&bgl_tiles), Some(&hiz.bgl_cull)]);
        let p_cull_tiles = compute(&l_tiles, &m_cull_tiles, "cull_tiles");
        let p_finalize_tiles = compute(&l_tiles, &m_cull_tiles, "finalize_tiles");
        let p_skybake = compute(&layout(&[Some(&bgl_globals_lite), Some(&bgl_sky_out)]), &m_sky, "bake");
        let m_shape_bake = {
            let planet = include_str!("../shaders/planet.wgsl").replace("const SHAPE_CODE: bool = false;", "const SHAPE_CODE: bool = true;");
            let full = crate::raytrace::with_rt(&device, format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), planet, include_str!("../shaders/lighting.wgsl"), include_str!("../shaders/shape_bake.wgsl")));
            make_module(&device, "shape bake", full)
        };
        let p_shape_bake = compute(&layout(&[Some(&bgl_globals_lite), Some(&bgl_shape_bake)]), &m_shape_bake, "bake");
        let p_gully_bake = compute(&layout(&[Some(&bgl_globals_lite), Some(&bgl_gully_bake)]), &m_gully_bake, "bake");

        let l_storage = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_storage_r)]);
        let l_nodes = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_nodes)]);
        let l_veg = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_veg), Some(&bgl_vegtex)]);
        let l_terrain = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_nodes), Some(&bgl_groundtex)]);
        let l_simple = layout(&[Some(&bgl_globals), Some(&bgl_pass)]);
        // (the shadow map passes bind the globals without the TLASes)
        let l_storage_sh = layout(&[Some(&bgl_globals_lite), Some(&bgl_pass), Some(&bgl_storage_r)]);
        let l_nodes_sh = layout(&[Some(&bgl_globals_lite), Some(&bgl_pass), Some(&bgl_nodes)]);
        let l_veg_sh = layout(&[Some(&bgl_globals_lite), Some(&bgl_pass), Some(&bgl_veg), Some(&bgl_vegtex)]);
        let msaa_state = |a2c: bool| wgpu::MultisampleState { count: msaa, mask: !0, alpha_to_coverage_enabled: a2c && msaa > 1 };
        let depth_main = |write: bool, cmp: wgpu::CompareFunction| {
            Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(write), depth_compare: Some(cmp), stencil: Default::default(), bias: Default::default() })
        };
        let depth_shadow = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
        });
        let unclipped = device.features().contains(wgpu::Features::DEPTH_CLIP_CONTROL);
        let prim = |cull: Option<wgpu::Face>| wgpu::PrimitiveState { cull_mode: cull, ..Default::default() };
        let prim_shadow = |cull: Option<wgpu::Face>| wgpu::PrimitiveState { cull_mode: cull, unclipped_depth: unclipped, ..Default::default() };
        let hdr_target = [Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })];
        let hdr_blend = [Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })];
        let vl = [Some(vertex_layout())];

        let render = |label: &'static str,
                      l: &wgpu::PipelineLayout,
                      m: &wgpu::ShaderModule,
                      vs: &'static str,
                      fs_entry: Option<&'static str>,
                      buffers: &[Option<wgpu::VertexBufferLayout<'static>>],
                      targets: &[Option<wgpu::ColorTargetState>],
                      primitive: wgpu::PrimitiveState,
                      depth: Option<wgpu::DepthStencilState>,
                      ms: wgpu::MultisampleState,
                      constants: &[(&'static str, f64)]| {
            let (device, l, m, buffers, targets, constants, pc) = (device.clone(), l.clone(), m.clone(), buffers.to_vec(), targets.to_vec(), constants.to_vec(), pcache.clone());
            Lazy::new(move || {
                let co = || wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
                crate::pipecache::timed(label, || device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&l),
                    vertex: wgpu::VertexState { module: &m, entry_point: Some(vs), compilation_options: co(), buffers: &buffers },
                    primitive,
                    depth_stencil: depth.clone(),
                    multisample: ms,
                    fragment: fs_entry.map(|e| wgpu::FragmentState { module: &m, entry_point: Some(e), compilation_options: co(), targets: &targets }),
                    multiview_mask: None,
                    cache: pc.as_ref(),
                }))
            })
        };
        let ms1 = wgpu::MultisampleState::default();
        let ge = wgpu::CompareFunction::GreaterEqual;
        let hdr_nowrite = [Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::empty() })];
        // (ground agent) lean pipelines for the nodes that need no tributaries, no waterfall steps or no white water
        // (TRIB_CODE in planet.wgsl, Terrain::variant): the same modules with switches off
        let lean = [(&m_terrain_nv, TERRAIN_LEAN[0]), (&m_terrain_nv, TERRAIN_LEAN[1]), (&m_terrain_nv, TERRAIN_LEAN[2]), (&m_terrain_dl, TERRAIN_LEAN[1]), (&m_terrain_dl, TERRAIN_LEAN[2]), (&m_terrain_dl, TERRAIN_LEAN[0])];
        // the ground cache: per kind of node the pipeline that bakes its vertices and the one that draws from them
        // (the same fragment shaders as the uncached ones), and one for all the shadows
        let l_terrain_vc = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_nodes_vc), Some(&bgl_groundtex)]);
        let l_nodes_vc = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_nodes_vc)]);
        let l_nodes_vc_sh = layout(&[Some(&bgl_globals_lite), Some(&bgl_pass), Some(&bgl_nodes_vc)]);
        let l_vbake = layout(&[Some(&bgl_globals_lite), None, Some(&bgl_vbake)]);
        let mut vc_kinds: Vec<(usize, [&wgpu::ShaderModule; 2], Vec<(&str, f64)>)> = vec![(0, [&m_terrain, &m_terrain_s], vec![])];
        for (ms, c) in &lean {
            vc_kinds.push((vc_kinds.len(), [&ms[0], &ms[1]], c.to_vec()));
        }
        vc_kinds.push((vc_kinds.len(), [&m_terrain_k[0], &m_terrain_k[1]], vec![]));
        let back = wgpu::Face::Back;
        let eq = wgpu::CompareFunction::Equal;
        // The terrain's, the water's and the grass's pipelines are made when first drawn with (`Lazy`), and those a
        // frame needs are made together on all cores (`warm_pipelines`). There are some eighty of them on the two
        // largest shaders, and a world uses under half: either with the shape field or without it, and either from
        // the ground cache or without it. Making them all cost most of the start and some gigabytes of memory.
        let lazy = |label: &'static str,
                    l: &wgpu::PipelineLayout,
                    m: &wgpu::ShaderModule,
                    vs: &'static str,
                    fs_entry: Option<&'static str>,
                    targets: &[Option<wgpu::ColorTargetState>],
                    primitive: wgpu::PrimitiveState,
                    depth: Option<wgpu::DepthStencilState>,
                    ms: wgpu::MultisampleState,
                    constants: &[(&'static str, f64)]| {
            let (device, l, m, targets, constants, pc) = (device.clone(), l.clone(), m.clone(), targets.to_vec(), constants.to_vec(), pcache.clone());
            Lazy::new(move || {
                let co = || wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
                crate::pipecache::timed(label, || device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&l),
                    vertex: wgpu::VertexState { module: &m, entry_point: Some(vs), compilation_options: co(), buffers: &[] },
                    primitive,
                    depth_stencil: depth.clone(),
                    multisample: ms,
                    fragment: fs_entry.map(|e| wgpu::FragmentState { module: &m, entry_point: Some(e), compilation_options: co(), targets: &targets }),
                    multiview_mask: None,
                    cache: pc.as_ref(),
                }))
            })
        };
        let lazy_compute = |l: &wgpu::PipelineLayout, m: &wgpu::ShaderModule, entry: &'static str, constants: &[(&'static str, f64)]| {
            let (device, l, m, constants, pc) = (device.clone(), l.clone(), m.clone(), constants.to_vec(), pcache.clone());
            Lazy::new(move || crate::pipecache::timed(entry, || device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: Some(&l), module: &m, entry_point: Some(entry), compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() }, cache: pc.as_ref() })))
        };
        let p_terrain = [&m_terrain, &m_terrain_s, &m_terrain_lp, &m_terrain_lp_s].map(|m| lazy("terrain", &l_terrain, m, "vs", Some("fs"), &hdr_target, prim(Some(back)), depth_main(true, ge), msaa_state(false), &[]));
        let p_terrain_karst = [&m_terrain_k[0], &m_terrain_k[1]].map(|m| lazy("terrain karst", &l_terrain, m, "vs", Some("fs"), &hdr_target, prim(Some(back)), depth_main(true, ge), msaa_state(false), &[]));
        let p_terrain_shadow_karst = [&m_terrain_k[0], &m_terrain_k[1]].map(|m| lazy("terrain shadow karst", &l_nodes_sh, m, "vs", None, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[]));
        let p_terrain_shadow = [[&m_terrain, &m_terrain_s], [&m_terrain_nv[0], &m_terrain_nv[1]], [&m_terrain_dl[0], &m_terrain_dl[1]]].map(|ms| ms.map(|m| lazy("terrain shadow", &l_nodes_sh, m, "vs", None, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[])));
        let p_terrain_lean = lean.map(|(ms, c)| [&ms[0], &ms[1]].map(|m| lazy("terrain lean", &l_terrain, m, "vs", Some("fs"), &hdr_target, prim(Some(back)), depth_main(true, ge), msaa_state(false), c)));
        let p_vbake: Vec<_> = vc_kinds
            .iter()
            .map(|(kind, ms, c)| {
                let mut cb = c.clone();
                cb.push(("VC_KIND", *kind as f64));
                ms.map(|m| lazy_compute(&l_vbake, m, "vc_bake", &cb))
            })
            .collect();
        // (and after the kinds of node the near and the far ones, which take their vertices from the same bakes)
        vc_kinds.extend(TERRAIN_REACH.iter().enumerate().map(|(i, c)| (8 + i, [&m_terrain_nv[0], &m_terrain_nv[1]], c.to_vec())));
        let p_terrain_vc: Vec<_> = vc_kinds.iter().map(|(_, ms, c)| ms.map(|m| lazy("terrain cached", &l_terrain_vc, m, "vs_cached", Some("fs"), &hdr_target, prim(Some(back)), depth_main(true, ge), msaa_state(false), c))).collect();
        let (p_gi, bg_gi) = match rt.as_ref() {
            Some(rt) => {
                let bgl_gi = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("gi update"), entries: &[storage_entry(3, true, cs), storage_entry(9, true, cs), storage_entry(10, false, cs)] });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("gi update bg"),
                    layout: &bgl_gi,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 3, resource: vc_buf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 9, resource: grid_ibuf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 10, resource: rt.gi_out.as_entire_binding() },
                    ],
                });
                let l_gi = layout(&[Some(&bgl_globals), None, Some(&bgl_gi)]);
                (Some(lazy_compute(&l_gi, &m_terrain, "gi_update", &[])), Some(bg))
            }
            None => (None, None),
        };
        let p_terrain_shadow_vc = lazy("terrain shadow cached", &l_nodes_vc_sh, &m_terrain, "vs_cached_shadow", None, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[]);
        let prim_local = wgpu::PrimitiveState { cull_mode: None, ..Default::default() };
        let p_terrain_local_shadow = lazy("terrain local light shadow", &l_nodes_vc_sh, &m_terrain, "vs_cached_shadow", None, &[], prim_local, depth_shadow.clone(), ms1, &[]);
        // water: depth first, then colour at depth-equal, so every pixel is blended exactly once
        // although neighbouring nodes overlap a little at their edges
        let p_water_pre = [&m_water, &m_water_s].map(|m| lazy("water depth", &l_nodes, m, "vs_depth", Some("fs_depth"), &hdr_nowrite, prim(None), depth_main(true, ge), msaa_state(false), &[]));
        let p_water = [&m_water, &m_water_s].map(|m| lazy("water", &l_nodes, m, "vs", Some("fs"), &hdr_blend, prim(None), depth_main(false, eq), msaa_state(false), &[]));
        let p_water_pre_lean = [&m_water, &m_water_s].map(|m| lazy("water depth lean", &l_nodes, m, "vs_depth", Some("fs_depth"), &hdr_nowrite, prim(None), depth_main(true, ge), msaa_state(false), WATER_LEAN));
        let p_water_lean = [&m_water, &m_water_s].map(|m| lazy("water lean", &l_nodes, m, "vs", Some("fs"), &hdr_blend, prim(None), depth_main(false, eq), msaa_state(false), WATER_LEAN));
        let lean_k: Vec<(&'static str, f64)> = WATER_LEAN.iter().copied().chain([("WC_KIND", 1.0)]).collect();
        let p_wbake = [[&m_water, &m_water_s].map(|m| lazy_compute(&l_vbake, m, "wc_bake", &[("WC_KIND", 0.0)])), [&m_water, &m_water_s].map(|m| lazy_compute(&l_vbake, m, "wc_bake", &lean_k))];
        let p_water_vc = [
            [&m_water, &m_water_s].map(|m| lazy("water depth cached", &l_nodes_vc, m, "vs_depth_cached", Some("fs_depth"), &hdr_nowrite, prim(None), depth_main(true, ge), msaa_state(false), &[])),
            [&m_water, &m_water_s].map(|m| lazy("water cached", &l_nodes_vc, m, "vs_cached", Some("fs"), &hdr_blend, prim(None), depth_main(false, eq), msaa_state(false), &[])),
            [&m_water, &m_water_s].map(|m| lazy("water depth lean cached", &l_nodes_vc, m, "vs_depth_cached", Some("fs_depth"), &hdr_nowrite, prim(None), depth_main(true, ge), msaa_state(false), WATER_LEAN)),
            [&m_water, &m_water_s].map(|m| lazy("water lean cached", &l_nodes_vc, m, "vs_cached", Some("fs"), &hdr_blend, prim(None), depth_main(false, eq), msaa_state(false), WATER_LEAN)),
        ];
        let l_grass_prep = layout(&[Some(&bgl_globals_lite), None, None, Some(&bgl_storage_w)]);
        let p_grass_prep = [&m_grass, &m_grass_s].map(|m| lazy_compute(&l_grass_prep, m, "prep", &[]));
        let p_herd_ground = [&m_grass, &m_grass_s].map(|m| lazy_compute(&l_grass_prep, m, "herd_ground", &[]));
        let p_grass_prep_far = [&m_grass, &m_grass_s].map(|m| lazy_compute(&l_grass_prep, m, "prep_far", &[]));
        let l_gather = layout(&[Some(&bgl_globals_lite), None, None, Some(&bgl_gather)]);
        let p_gather = ["gather", "gather_far"].map(|e| compute(&l_gather, &m_grass, e));
        let p_veg = render("veg", &l_veg, &m_veg, "vs", Some("fs"), &vl, &hdr_target, prim(None), depth_main(true, ge), msaa_state(true), &[]);
        let p_veg_shadow = render("veg shadow", &l_veg_sh, &m_veg, "vs", Some("fs_shadow"), &vl, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[]);
        // depth pre-pass for the nearest LODs (inside the main pass: colour writes masked), then colour at depth-equal
        let p_veg_pre = render("veg depth", &l_veg, &m_veg, "vs", Some("fs_depth"), &vl, &hdr_nowrite, prim(None), depth_main(true, ge), msaa_state(true), &[]);
        let p_veg_equal = render("veg equal", &l_veg, &m_veg, "vs", Some("fs_equal"), &vl, &hdr_target, prim(None), depth_main(false, wgpu::CompareFunction::Equal), msaa_state(false), &[]);
        let p_veg_shadow_opaque = render("veg shadow opaque", &l_veg_sh, &m_veg, "vs", None, &vl, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[]);
        // (in the order of grass.wgsl's lists)
        let l_grass = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_grass)]);
        let p_grass = GRASS_DRAWS.map(|(e, _)| render("grass", &l_grass, &m_grass, e, Some("fs"), &[], &hdr_target, prim(None), depth_main(true, ge), msaa_state(false), &[]));
        let l_sky = layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&sky_clouds.bgl_read)]);
        let p_sky = render("sky", &l_sky, &m_sky, "vs", Some("fs"), &[], &hdr_target, prim(None), depth_main(false, ge), msaa_state(false), &[]);
        let pbr = pbr_on.then(|| crate::pbr::PbrGpu::new(&device));
        let l_ent = match pbr.as_ref() {
            Some(p) => layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&bgl_storage_r), Some(&p.bgl)]),
            None => l_storage.clone(),
        };
        let p_ent = render("entity", &l_ent, &m_ent, "vs", Some("fs"), &vl, &hdr_target, prim(Some(wgpu::Face::Back)), depth_main(true, ge), msaa_state(false), &[]);
        let p_ent_fade = render("entity fade", &l_ent, &m_ent, "vs", Some("fs_fade"), &vl, &hdr_target, prim(Some(wgpu::Face::Back)), depth_main(true, ge), msaa_state(false), &[]);
        // (both faces: a car's far windows are seen through its near ones; it writes depth so the nearest wins)
        let p_ent_glass = render("entity glass", &l_ent, &m_ent, "vs_glass", Some("fs_glass"), &vl, &hdr_target, prim(None), depth_main(true, ge), msaa_state(false), &[]);
        let p_ent_on_road = render("on the road", &l_ent, &m_ent, "vs_on_road", Some("fs_on_road"), &vl, &hdr_blend, prim(None), depth_main(false, ge), msaa_state(false), &[]);
        // particles: premultiplied alpha, tested against the depth buffer but not written to it
        let premul = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let hdr_premul = [Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(wgpu::BlendState { color: premul, alpha: premul }), write_mask: wgpu::ColorWrites::ALL })];
        let p_particle = render("particle", &l_storage, &m_particle, "vs", Some("fs"), &[], &hdr_premul, prim(None), depth_main(false, ge), msaa_state(false), &[]);
        let p_glare = render("glare", &l_storage, &m_particle, "vs_glare", Some("fs_glare"), &[], &hdr_premul, prim(None), depth_main(false, ge), msaa_state(false), &[]);
        let precip = crate::precip::Precip::new(&device, &m_precip, [&bgl_globals, &bgl_pass], depth_main(false, ge), msaa_state(false), pcache.as_ref());
        let p_ent_shadow = render("entity shadow", &l_storage_sh, &m_ent, "vs", None, &vl, &[], prim_shadow(None), depth_shadow.clone(), ms1, &[]);
        let p_ent_local_shadow = render("entity local light shadow", &l_storage_sh, &m_ent, "vs", None, &vl, &[], wgpu::PrimitiveState { cull_mode: None, ..Default::default() }, depth_shadow.clone(), ms1, &[]);
        let meshlet = crate::meshlets::MeshletGpu::new(&device, &hiz.bgl_cull, pcache.as_ref());
        let l_ent_cl = match pbr.as_ref() {
            Some(p) => layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&meshlet.bgl_draw), Some(&p.bgl)]),
            None => layout(&[Some(&bgl_globals), Some(&bgl_pass), Some(&meshlet.bgl_draw)]),
        };
        let l_sh_cl = layout(&[Some(&bgl_globals_lite), Some(&bgl_pass), Some(&meshlet.bgl_draw)]);
        let chunk: &[(&'static str, f64)] = &[("CL_CHUNK_VERTS", crate::meshlets::MeshletGpu::chunk_verts(&device) as f64)];
        let p_ent_cl = lazy("entity clusters", &l_ent_cl, &m_ent, "vs_cluster", Some("fs"), &hdr_target, prim(Some(wgpu::Face::Back)), depth_main(true, ge), msaa_state(false), chunk);
        let p_ent_fade_cl = lazy("entity fade clusters", &l_ent_cl, &m_ent, "vs_cluster", Some("fs_fade"), &hdr_target, prim(Some(wgpu::Face::Back)), depth_main(true, ge), msaa_state(false), chunk);
        let p_ent_shadow_cl = lazy("entity shadow clusters", &l_sh_cl, &m_ent, "vs_cluster", None, &[], prim_shadow(None), depth_shadow, ms1, chunk);
        let meshlet = Some(meshlet);
        let text_target = [Some(wgpu::ColorTargetState { format: out_format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })];
        let l_text = layout(&[Some(&bgl_text)]);
        let p_text = render("text", &l_text, &m_text, "vs", Some("fs"), &[], &text_target, prim(None), None, ms1, &[]);
        // Every frame draws with these: they are made side by side from here on, the ones that take longest first, while
        // the world loads (see `Renderer::finish_pipelines`). Waiting for them here cost an update that changed their
        // shaders one to two minutes. (A processor that plays the graphics card needs its cores for the loading: there
        // they are made at once.)
        let every_frame: Vec<crate::pipecache::Job> = [&p_ent, &p_ent_fade, &p_ent_on_road, &p_ent_glass, &p_veg, &p_veg_equal, &p_sky, &p_particle, &p_glare, &p_veg_pre, &p_veg_shadow, &p_veg_shadow_opaque, &p_ent_shadow, &p_ent_local_shadow, &p_text]
            .into_iter()
            .chain(&p_grass)
            .filter_map(|p| p.maker())
            .chain([&p_shape_bake, &p_gully_bake, &p_skybake, &p_cull, &p_finalize, &p_cull_tiles, &p_finalize_tiles].into_iter().chain(&p_gather).filter_map(|p| p.maker()))
            .collect();
        let makers = crate::pipecache::Makers::default();
        let on_cpu = gpu.adapter.get_info().device_type == wgpu::DeviceType::Cpu;
        if on_cpu {
            rayon::iter::ParallelIterator::for_each(rayon::iter::IntoParallelRefIterator::par_iter(&every_frame), |make| make());
        } else {
            makers.add(every_frame, pipe_cache.as_ref());
        }

        let perf = crate::perf::Perf::new(&device, &queue);
        let args_peek = crate::perf::BufferPeek::new(&device, (NUM_SLOTS * 20) as u64);
        let mut r = Renderer {
            perf,
            args_peek,
            hiz,
            device,
            queue,
            adapter_name,
            out_format,
            width,
            height,
            msaa,
            render_scale: 1.0,
            globals_buf,
            stamps_buf,
            stamp_head: std::cell::Cell::new([[0; 4]; crate::stamp_grid::GPU_HEAD]),
            stamp_edits_ver: 0,
            planets_buf,
            vary_buf,
            earth_view,
            map_id: 0,
            pass_buf,
            shadow_tex,
            shadow_layers,
            shadow_res,
            sky_view,
            bgl_globals,
            bgl_globals_lite,
            bg_main,
            bg_glass,
            motion,
            bg_post,
            bg_denoise,
            bg_shadow,
            bg_trace,
            shadow_array_view,
            postfx,
            prev_vp: Mat4::IDENTITY,
            prev_cam: Vec3::ZERO,
            scare: Vec::new(),
            capture_frames: std::env::var("AUTBOT_CAPTURE_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(48),
            force_adapt: 0.0,
            smoothed: 0,
            sky_map_view,
            dummy_depth2d_view,
            sky_center: Vec3::splat(1e9),
            sky_age: 0,
            bg_skybake,
            skyatmo,
            walls,
            sky_clouds,
            bg_sky_out,
            bg_pass,
            shadow_sampler,
            lin_sampler,
            dummy_depth_view,
            dummy_sky_view,
            veg_vbuf,
            veg_ibuf,
            lod_ranges,
            lod_cutout,
            arch_buf,
            arch_cpu,
            arch_dist,
            bg_vegtex,
            bg_groundtex,
            inst_buf,
            counts_buf,
            args_buf,
            veg_draws_buf,
            veg_order_buf,
            veg_draws: VegDraws::default(),
            veg_draws_key: None,
            ent_args_buf,
            args_template,
            args_template_lp,
            lod_cutout_lp,
            lowpoly: false,
            cull_buf,
            total_slots,
            bg_cull,
            bg_veg,
            bgl_cull,
            bgl_veg,
            slots_buf,
            visible_buf,
            tile_bounds_buf,
            tile_list_buf,
            tile_dispatch_buf,
            bgl_tiles,
            bg_tiles,
            p_cull_tiles,
            p_finalize_tiles,
            grid_ibuf,
            grid_index_count: grid_idx.len() as u32,
            nodes_buf,
            shadow_nodes_buf,
            water_nodes_buf,
            bg_water,
            tile_xf_buf,
            tile_aux_buf,
            bg_terrain,
            bg_terrain_shadow,
            bgl_nodes,
            bgl_shape_bake,
            p_shape_bake,
            bake_nodes_buf,
            bg_shape_bake: None,
            shape_slots: crate::shape::BakeSlots::new(crate::shape::BAKE_SLOTS),
            gully_data,
            gbake_nodes_buf,
            gbake_slots_buf,
            bg_gully_bake,
            p_gully_bake,
            gully_slots: crate::shape::BakeSlots::new(GULLY_SLOTS),
            vc_buf,
            vc_index_buf,
            vc_jobs_buf,
            vc_job_nodes_buf,
            bgl_vbake,
            bg_vbake,
            bg_terrain_vc,
            bg_terrain_shadow_vc,
            wc_index_buf,
            wc_jobs_buf,
            wc_job_nodes_buf,
            wc_buf,
            bg_wbake,
            bg_water_vc,
            p_wbake,
            p_water_vc,
            wc_slots: crate::shape::BakeSlots::new(wc_n),
            wc_meta: vec![([0.0; 3], 0); wc_n],
            wc_frame: 0,
            p_vbake,
            p_terrain_vc,
            p_terrain_shadow_vc,
            p_terrain_local_shadow,
            p_ent_local_shadow,
            p_gi,
            bg_gi,
            warmed: std::cell::Cell::new(0),
            warm_threads: Default::default(),
            makers,
            on_cpu,
            ground_started: Default::default(),
            pipe_cache,
            warm_stop: Default::default(),
            vc_slots: crate::shape::BakeSlots::new(vc_n),
            vc_meta: vec![([0.0; 3], 0); vc_n],
            vc_frame: 0,
            vc_gen: std::cell::Cell::new(1),
            grass_key: 0,
            grass_cell: [0; 2],
            grass_age: 0,
            vc_stamps: std::cell::Cell::new(0),
            tuft_buf,
            bg_grass_r,
            bg_grass_w,
            tuft_far_buf,
            bg_grass_far_w,
            grass_args,
            bg_gather,
            grass_far_cell: None,
            bg_herd_w,
            herd_key: (0, [0.0; 2]),
            tuft_cap,
            bgl_storage_r,
            bgl_storage_w,
            ent_arena,
            rt,
            rt_leaf_view: leaf_view,
            denoise,
            rt_vis_dummy,
            upscaler: "taau".into(),
            upscaler_active: "taau",
            dlss: crate::dlss::Dlss::new(&gpu.device, &gpu.adapter),
            dlss_size: None,
            pending_resize: false,
            posted: None,
            posted_now: false,
            ent_pbr: HashMap::new(),
            ent_glass: HashMap::new(),
            ent_glass_mats: 0,
            ent_meshes,
            skin: crate::skin::Skinner::new(&gpu.device),
            ent_buf,
            ent_cap,
            ent_ceiling,
            bg_ent,
            particle_buf,
            lights_buf,
            p_light_clusters,
            bg_light_clusters,
            lights_binned: false,
            lshadow_tex: None,
            lshadow: Default::default(),
            bg_particles,
            p_particle,
            p_glare,
            precip,
            glyph_buf,
            text_screen_buf,
            bg_text,
            minimap_tex,
            minimap_ver: 0,
            p_cull,
            p_finalize,
            p_skybake,
            p_grass_prep,
            p_herd_ground,
            p_grass_prep_far,
            p_gather,
            p_terrain,
            p_terrain_lean,
            p_terrain_shadow,
            p_terrain_karst,
            p_terrain_shadow_karst,
            p_veg,
            p_veg_shadow,
            p_veg_pre,
            p_veg_equal,
            p_veg_shadow_opaque,
            p_grass,
            p_sky,
            p_water_pre,
            p_water,
            p_water_pre_lean,
            p_water_lean,
            p_ent,
            p_ent_glass,
            p_ent_on_road,
            pbr,
            p_ent_fade,
            p_ent_shadow,
            meshlet,
            p_ent_cl,
            p_ent_fade_cl,
            p_ent_shadow_cl,
            p_text,
            m_text,
            l_text,
            hdr: None,
            hdr_status: Default::default(),
            to_window: false,
            cloud,
            cloud_white,
            stats: RenderStats::default(),
        };
        r.write_zero_counts();
        if let Some(rt) = r.rt.as_mut() {
            rt.init(&r.device, &r.queue);
        }
        r
    }

    fn make_shadow(device: &wgpu::Device, res: u32) -> (wgpu::Texture, Vec<wgpu::TextureView>) {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow map"),
            size: wgpu::Extent3d { width: res, height: res, depth_or_array_layers: 4 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layers = (0..4)
            .map(|i| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        (tex, layers)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_veg_groups(
        device: &wgpu::Device,
        bgl_cull: &wgpu::BindGroupLayout,
        bgl_veg: &wgpu::BindGroupLayout,
        inst: &wgpu::Buffer,
        counts: &wgpu::Buffer,
        arch: &wgpu::Buffer,
        slots: &wgpu::Buffer,
        args: &wgpu::Buffer,
        visible: &wgpu::Buffer,
        cull: &wgpu::Buffer,
        tile_list: &wgpu::Buffer,
        tile_xf: &wgpu::Buffer,
        tile_aux: &wgpu::Buffer,
        veg_draws: &wgpu::Buffer,
        veg_order: &wgpu::Buffer,
    ) -> (wgpu::BindGroup, wgpu::BindGroup) {
        fn e(b: u32, buf: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: buf.as_entire_binding() }
        }
        let bg_cull = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cull bg"),
            layout: bgl_cull,
            entries: &[e(0, inst), e(1, counts), e(2, arch), e(3, slots), e(4, args), e(5, visible), e(6, cull), e(7, tile_list), e(8, tile_xf), e(9, veg_draws), e(10, veg_order)],
        });
        let bg_veg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("veg bg"), layout: bgl_veg, entries: &[e(0, inst), e(1, visible), e(2, arch), e(3, tile_xf), e(4, tile_aux)] });
        (bg_cull, bg_veg)
    }

    fn make_tile_buffers(device: &wgpu::Device, total_slots: u32) -> (wgpu::Buffer, wgpu::Buffer) {
        let bounds = buf(device, "tile bounds", total_slots as u64 * 16, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let list = buf(device, "tile list", (total_slots as u64 + 1) * 4, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        (bounds, list)
    }

    fn make_tile_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, counts: &wgpu::Buffer, bounds: &wgpu::Buffer, list: &wgpu::Buffer, dispatch: &wgpu::Buffer, cull: &wgpu::Buffer, tile_xf: &wgpu::Buffer) -> wgpu::BindGroup {
        fn e(b: u32, buf: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: buf.as_entire_binding() }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("cull tiles bg"), layout, entries: &[e(0, counts), e(1, bounds), e(2, list), e(3, dispatch), e(4, tile_xf), e(6, cull)] })
    }

    #[allow(clippy::too_many_arguments)]
    fn make_globals_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        tlas: bool,
        globals: &wgpu::Buffer,
        stamps: &wgpu::Buffer,
        shadow: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
        sky: &wgpu::TextureView,
        lin_sampler: &wgpu::Sampler,
        feedback: (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
        sky_map: &wgpu::TextureView,
        planets: &wgpu::Buffer,
        lights: &wgpu::Buffer,
        vary: &wgpu::Buffer,
        earth: &wgpu::TextureView,
        cloud: &wgpu::TextureView,
        local_shadows: &wgpu::TextureView,
        // (`sky_baking`: the passes that make the sky's two maps, see SkyViews::entries)
        sky_views: &crate::skyatmo::SkyViews,
        sky_baking: bool,
        walls: &crate::vegtex_gpu::Walls,
        rt: Option<(&crate::raytrace::Rt, &wgpu::TextureView, &wgpu::TextureView)>,
    ) -> wgpu::BindGroup {
        let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: stamps.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(shadow) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(shadow_sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(sky) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(lin_sampler) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(feedback.0) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(feedback.1) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(sky_map) },
                wgpu::BindGroupEntry { binding: 9, resource: planets.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(feedback.2) },
                wgpu::BindGroupEntry { binding: 11, resource: lights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 12, resource: vary.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::TextureView(earth) },
                wgpu::BindGroupEntry { binding: 19, resource: wgpu::BindingResource::TextureView(cloud) },
                wgpu::BindGroupEntry { binding: 23, resource: wgpu::BindingResource::TextureView(local_shadows) },
        ];
        entries.extend(sky_views.entries(sky_baking));
        entries.extend(walls.entries());
        if let Some((rt, leaf, vis)) = rt {
            if tlas {
                entries.push(wgpu::BindGroupEntry { binding: 14, resource: rt.tlas.as_binding() });
                entries.push(wgpu::BindGroupEntry { binding: 20, resource: rt.tlas_plants.as_binding() });
            }
            entries.push(wgpu::BindGroupEntry { binding: 15, resource: rt.leaf_tris.as_entire_binding() });
            entries.push(wgpu::BindGroupEntry { binding: 16, resource: wgpu::BindingResource::TextureView(leaf) });
            entries.push(wgpu::BindGroupEntry { binding: 17, resource: rt.gi_probes.as_entire_binding() });
            entries.push(wgpu::BindGroupEntry { binding: 18, resource: wgpu::BindingResource::TextureView(vis) });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("globals bg"), layout, entries: &entries })
    }

    fn map_tex(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("planet map"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    /// A planet's map as a texture: the land, and under it (a simulated planet's) the rivers and lakes.
    pub fn map_texture(device: &wgpu::Device, queue: &wgpu::Queue, map: &crate::geomap::MapSrc) -> wgpu::Texture {
        use crate::geomap::MapSrc;
        let (w, h) = (crate::earth::W as u32, crate::earth::H as u32);
        let earth;
        let parts: Vec<&[u8]> = match map {
            MapSrc::Earth => {
                earth = crate::earth::gpu_texels();
                vec![bytemuck::cast_slice(&earth)]
            }
            MapSrc::Simulated(m) => m.gpu_texels().to_vec(),
        };
        let tex = Self::map_tex(device, w, h * parts.len() as u32);
        for (i, px) in parts.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: h * i as u32, z: 0 }, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
        tex
    }

    /// Put a planet's map on the GPU in place of the one there.
    fn set_map(&mut self, map: &crate::geomap::MapSrc) {
        if self.map_id == map.id() {
            return;
        }
        self.map_id = map.id();
        self.earth_view = Self::map_texture(&self.device, &self.queue, map).create_view(&Default::default());
        self.rebuild_globals_groups();
        // (nothing baked from the map before is good any more)
        self.vc_gen.set(self.vc_gen.get() + 1);
    }

    fn vbake_bg(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, nodes: &wgpu::Buffer, shape: &wgpu::Buffer, gully: &wgpu::Buffer, vc: &wgpu::Buffer, jobs: &wgpu::Buffer) -> wgpu::BindGroup {
        fn e(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ground cache bake bg"), layout, entries: &[e(0, nodes), e(1, shape), e(2, gully), e(5, vc), e(6, jobs)] })
    }

    fn nodes_bg(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, nodes: &wgpu::Buffer, shape: &wgpu::Buffer, gully: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("nodes bg"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: nodes.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: shape.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: gully.as_entire_binding() }] })
    }

    /// (vegetation) Everything a node's bake depends on: the bodies without the parts that follow the camera (centre,
    /// rotation, camera position), the layers, the biome and shape tables (as the shape bake keys them).
    fn bake_state(planets: &[u8]) -> u64 {
        let mut hs = xxhash_rust::xxh3::Xxh3::new();
        for b in 0..8 {
            let body = &planets[b * 272..(b + 1) * 272];
            for o in [12, 28, 44, 60, 76, 92] {
                std::hash::Hash::hash(&body[o..o + 4], &mut hs);
            }
            std::hash::Hash::hash(&body[96..], &mut hs);
        }
        let after_bodies = 8 * 272;
        let layers_end = after_bodies + 96 * 64;
        std::hash::Hash::hash(&planets[after_bodies..layers_end], &mut hs);
        std::hash::Hash::hash(&planets[layers_end + 64 + 16..], &mut hs);
        std::hash::Hasher::finish(&hs) | 1
    }

    /// (vegetation) The places of `nodes` in the gully bake (gully_at in terrain.wgsl): the near nodes, where a gully
    /// can show, get one; the new ones go to `bake`.
    fn gully_slot_nodes(slots: &mut crate::shape::BakeSlots, nodes: &[Node], bake: &mut Vec<(Node, u32)>) -> Vec<u32> {
        nodes
            .iter()
            .map(|n| {
                if n.cell > GULLY_MAX_CELL {
                    return GULLY_NO_SLOT;
                }
                let key = [n.info & 0xffff, n.uv0[0].to_bits(), n.uv0[1].to_bits(), n.half.to_bits()];
                match slots.slot(key) {
                    Some((slot, new)) => {
                        if new {
                            bake.push((*n, slot));
                        }
                        slot
                    }
                    None => GULLY_NO_SLOT,
                }
            })
            .collect()
    }

    /// (ground agent) Give every node of a shaped body its place in the table of baked shape multipliers
    /// (bits 17..29 of `info`; bit 16 is the river deltas', bit 30 karst's, see Terrain::node_bounds) and collect the nodes that have to be baked this frame.
    fn slot_nodes(slots: &mut crate::shape::BakeSlots, planets: &[u8], nodes: &[Node], bake: &mut Vec<Node>) -> Vec<Node> {
        let mut out = nodes.to_vec();
        for n in &mut out {
            let b = ((n.info >> 4) & 7) as usize;
            // Body::shape0.x (see planet.wgsl): the shape field of this body is on
            let on = planets.get(b * 272 + 240..b * 272 + 244).is_some_and(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]) != 0.0);
            if !on {
                continue;
            }
            let key = [n.info & 0xffff, n.uv0[0].to_bits(), n.uv0[1].to_bits(), n.half.to_bits()];
            let (slot, new) = slots.slot(key).unwrap_or((crate::shape::BAKE_NO_SLOT, false));
            n.info = (n.info & 0xc001_ffff) | slot << 17;
            if new {
                bake.push(*n);
            }
        }
        out
    }

    /// Every bind group made from the globals layouts: [shadow, sky bake, main 0, main 1, post, glass 0, glass 1,
    /// denoise, trace]. Only main, glass, denoise and trace hold the TLASes (`bgl_globals`); the others are made
    /// from `bgl_globals_lite`, see GLOBALS_TLAS_BINDINGS.
    fn globals_groups(&self) -> [wgpu::BindGroup; 9] {
        // (the main pass reads last frame's denoised shadows; every other pass a stand-in, for the denoiser
        // writes them in its own compute pass with the post bind group)
        let vis_main = self.denoise.as_ref().map_or(&self.rt_vis_dummy, |d| d.output());
        // (local lights' shadow maps, local_shadows.rs: a stand-in until they are first needed, and in the shadow
        // passes, which draw them)
        let ls = self.lshadow_tex.as_ref().map_or(&self.dummy_depth_view, |t| &t.1);
        let gl = |tlas: bool, shadow, sky, fb, occ, vis, cloud, local| Self::make_globals_bg(&self.device, if tlas { &self.bgl_globals } else { &self.bgl_globals_lite }, tlas, &self.globals_buf, &self.stamps_buf, shadow, &self.shadow_sampler, sky, &self.lin_sampler, fb, occ, &self.planets_buf, &self.lights_buf, &self.vary_buf, &self.earth_view, cloud, local, &self.skyatmo.views, !tlas && std::ptr::eq(cloud, &self.cloud_white), &self.walls, self.rt.as_ref().map(|r| (r, &self.rt_leaf_view, vis)));
        let gc = |tlas: bool, shadow, sky, fb, occ, vis, cloud| gl(tlas, shadow, sky, fb, occ, vis, cloud, ls);
        let g = |tlas, shadow, sky, fb, occ, vis| gc(tlas, shadow, sky, fb, occ, vis, self.cloud.view());
        let main = |fb| g(true, &self.shadow_array_view, &self.sky_view, fb, &self.sky_map_view, vis_main);
        let dummy = self.postfx.dummy_feedback();
        [
            // (shadow and sky / cloud bake: the white stand-in, for the bake writes the cloud map)
            gl(false, &self.dummy_depth_view, &self.sky_view, dummy, &self.dummy_depth2d_view, &self.rt_vis_dummy, &self.cloud_white, &self.dummy_depth_view),
            gc(false, &self.dummy_depth_view, &self.dummy_sky_view, dummy, &self.dummy_depth2d_view, &self.rt_vis_dummy, &self.cloud_white),
            main(self.postfx.feedback(0)),
            main(self.postfx.feedback(1)),
            g(false, &self.shadow_array_view, &self.sky_view, dummy, &self.dummy_depth2d_view, &self.rt_vis_dummy),
            main(self.postfx.glass_feedback(0)),
            main(self.postfx.glass_feedback(1)),
            g(true, &self.shadow_array_view, &self.sky_view, dummy, &self.dummy_depth2d_view, &self.rt_vis_dummy),
            gc(true, &self.dummy_depth_view, &self.sky_view, dummy, &self.dummy_depth2d_view, &self.rt_vis_dummy, &self.cloud_white),
        ]
    }

    /// Re-create the scene bind groups after the shadow map or the screen targets change, or a TLAS was made again.
    fn rebuild_scene_groups(&mut self) {
        let [s, k, m0, m1, p, g0, g1, d, t] = self.globals_groups();
        self.bg_shadow = s;
        self.bg_skybake = k;
        self.bg_main = [m0, m1];
        self.bg_post = p;
        self.bg_glass = [g0, g1];
        self.bg_denoise = d;
        self.bg_trace = t;
    }

    /// Re-create every bind group holding the globals (after the stamps buffer grew).
    fn rebuild_globals_groups(&mut self) {
        self.rebuild_scene_groups();
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.width = w;
        self.height = h;
        // DLSS picks the render resolution for its quality mode (from render_scale)
        self.dlss_size = None;
        if self.upscaler_active == "dlss"
            && let Some(d) = self.dlss.as_mut() {
                match d.configure(&self.device, &self.queue, (w, h), self.render_scale) {
                    Ok(s) => self.dlss_size = Some(s),
                    Err(e) => {
                        log::warn!("DLSS could not start at {w}x{h} ({e}); the temporal upscaler stands in");
                        self.upscaler_active = "taau";
                    }
                }
            }
        let (rw, rh) = self.internal_size();
        let resolve = crate::postfx::resolve_size((rw, rh), (w, h), self.upscaler_active != "off");
        self.postfx.resize(&self.device, (rw, rh), resolve);
        if let Some(d) = self.denoise.as_mut() {
            d.resize(&self.device, rw, rh);
            d.bind(&self.device, self.postfx.depth());
        }
        self.rebuild_scene_groups();
        self.hiz.resize(&self.device, self.postfx.depth(), rw, rh);
        self.motion.resize(&self.device, self.postfx.depth());
        self.sky_clouds.resize(&self.device, rw, rh);
    }

    /// Size of the scene render targets: the output size times `render_scale`.
    /// The post pass resamples to the output size; text and HUD stay at output resolution.
    pub fn internal_size(&self) -> (u32, u32) {
        let max = self.device.limits().max_texture_dimension_2d.min(8192);
        if let Some((w, h)) = self.dlss_size {
            return (w.clamp(16, max), h.clamp(16, max));
        }
        let f = |v: u32| ((v as f32 * self.render_scale).round() as u32).clamp(16, max);
        (f(self.width), f(self.height))
    }

    /// Decouple the internal resolution from the window: below 1 renders fewer pixels and
    /// upscales, above 1 supersamples.
    pub fn set_render_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() { scale.clamp(0.25, 2.0) } else { 1.0 };
        if (scale - self.render_scale).abs() > 1e-4 {
            self.render_scale = scale;
            self.resize(self.width, self.height);
        }
    }

    /// Choose how frames rendered below the window's size are brought up to it (`Settings::upscaler`):
    /// "taau" (temporal upscaling in the TAA pass), "dlss" (NVIDIA DLSS where built in and supported, else
    /// TAAU), "off" (TAA at the internal size, stretched by the final pass).
    pub fn set_upscaler(&mut self, name: &str) {
        if name == self.upscaler {
            return;
        }
        self.upscaler = name.to_string();
        let active = match name {
            "off" => "off",
            "dlss" if self.dlss_available() => "dlss",
            _ => "taau",
        };
        if active != self.upscaler_active {
            self.upscaler_active = active;
            self.resize(self.width, self.height);
        }
    }

    /// Whether NVIDIA DLSS can run here (built with the `dlss` feature, Vulkan, a GPU and driver that support it).
    pub fn dlss_available(&self) -> bool {
        self.dlss.is_some()
    }

    /// What DLSS can do here, for get_state.
    pub fn dlss_status(&self) -> &'static str {
        crate::dlss::status()
    }

    pub fn set_shadow_resolution(&mut self, res: u32) {
        let res = res.clamp(512, 8192);
        if res == self.shadow_res {
            return;
        }
        let (tex, layers) = Self::make_shadow(&self.device, res);
        let view = tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        self.shadow_array_view = view;
        self.rebuild_scene_groups();
        self.shadow_tex = tex;
        self.shadow_layers = layers;
        self.shadow_res = res;
    }

    /// Re-create the instance pool (when view distances change).
    pub fn resize_pool(&mut self, total_slots: u32) {
        self.total_slots = total_slots;
        self.inst_buf = buf(&self.device, "instances", total_slots as u64 * TILE_CAP as u64 * 16, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        self.counts_buf = buf(&self.device, "tile counts", total_slots as u64 * 4, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        self.tile_xf_buf = buf(&self.device, "tile xf", total_slots as u64 * 48, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        self.tile_aux_buf = buf(&self.device, "tile aux", total_slots as u64 * 64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let (tb, tl) = Self::make_tile_buffers(&self.device, total_slots);
        self.tile_bounds_buf = tb;
        self.tile_list_buf = tl;
        self.bg_tiles = Self::make_tile_group(&self.device, &self.bgl_tiles, &self.counts_buf, &self.tile_bounds_buf, &self.tile_list_buf, &self.tile_dispatch_buf, &self.cull_buf, &self.tile_xf_buf);
        let (a, b) = Self::make_veg_groups(&self.device, &self.bgl_cull, &self.bgl_veg, &self.inst_buf, &self.counts_buf, &self.arch_buf, &self.slots_buf, &self.args_buf, &self.visible_buf, &self.cull_buf, &self.tile_list_buf, &self.tile_xf_buf, &self.tile_aux_buf, &self.veg_draws_buf, &self.veg_order_buf);
        self.bg_cull = a;
        self.bg_veg = b;
        self.write_zero_counts();
    }

    fn write_zero_counts(&mut self) {
        let zeros = vec![0u32; self.total_slots as usize];
        self.queue.write_buffer(&self.counts_buf, 0, bytemuck::cast_slice(&zeros));
        if let Some(rt) = self.rt.as_mut() {
            rt.clear_tiles();
        }
    }

    pub fn upload_tiles(&mut self, uploads: &[Upload], cleared: &[u32]) {
        if let Some(rt) = self.rt.as_mut() {
            rt.upload_tiles(uploads, cleared);
        }
        for &slot in cleared {
            if slot < self.total_slots {
                self.queue.write_buffer(&self.counts_buf, slot as u64 * 4, bytemuck::bytes_of(&0u32));
            }
        }
        for u in uploads {
            if u.slot >= self.total_slots {
                continue;
            }
            let n = u.instances.len().min(TILE_CAP);
            if n > 0 {
                self.queue.write_buffer(&self.inst_buf, u.slot as u64 * TILE_CAP as u64 * 16, bytemuck::cast_slice::<Instance, u8>(&u.instances[..n]));
            }
            self.queue.write_buffer(&self.counts_buf, u.slot as u64 * 4, bytemuck::bytes_of(&(n as u32)));
            // bounding sphere of the tile's instances (each with its archetype's own sphere) for cluster culling
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for i in &u.instances[..n] {
                let a = self.arch_cpu.get(i.arch() as usize).map(|a| a.bound).unwrap_or([0.0, 30.0, 0.0, 0.0]);
                let c = Vec3::from(i.pos) + Vec3::Y * a[0] * i.scale();
                let r = Vec3::splat(a[1] * i.scale());
                lo = lo.min(c - r);
                hi = hi.max(c + r);
            }
            let sphere = if n > 0 { ((lo + hi) * 0.5).extend((hi - lo).length() * 0.5) } else { Vec4::ZERO };
            self.queue.write_buffer(&self.tile_bounds_buf, u.slot as u64 * 16, bytemuck::bytes_of(&sphere.to_array()));
        }
    }

    /// Hand the shaders the terrain edits of the bodies drawn and their hash grid (stamp_grid.rs). Only when they
    /// change: `version` names them. The buffer grows (to a power of two) when they need more room; build `edits`
    /// within `stamp_bytes_limit` (`GpuEdits::build_within`).
    pub fn write_stamp_edits(&mut self, edits: &crate::stamp_grid::GpuEdits, version: u64) {
        let words = edits.words();
        let limit = self.stamp_bytes_limit();
        let need = (words.len() * 16) as u64;
        if need > self.stamps_buf.size() {
            let size = need.next_power_of_two().max(STAMPS_BUF_MIN).min(limit as u64);
            self.stamps_buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("stamps"), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.rebuild_globals_groups();
        }
        // (the lakes and volcanoes keep their counts and records: written each frame by write_stamp_specials)
        let mut head = self.stamp_head.get();
        head[0] = [words[0][0], head[0][1], head[0][2], words[0][3]];
        head[1] = words[1];
        head[2] = words[2];
        self.stamp_head.set(head);
        let first = crate::stamp_grid::GPU_HEAD + 3 * crate::stamp_grid::GPU_SPECIALS;
        self.queue.write_buffer(&self.stamps_buf, (first * 16) as u64, bytemuck::cast_slice(&words[first..]));
        self.queue.write_buffer(&self.stamps_buf, 0, bytemuck::cast_slice(&head));
        self.stamp_edits_ver = version;
    }

    /// Add one edit to those the buffer holds (`stamp_grid::GpuTail`); `version` as for `write_stamp_edits`.
    pub fn add_stamp_edit(&mut self, writes: &[(usize, Vec<u32>)], counts: (u32, u32), version: u64) {
        for (at, words) in writes {
            self.queue.write_buffer(&self.stamps_buf, (at * 4) as u64, bytemuck::cast_slice(words));
        }
        let mut head = self.stamp_head.get();
        (head[0][0], head[1][3]) = counts;
        self.stamp_head.set(head);
        self.queue.write_buffer(&self.stamps_buf, 0, bytemuck::cast_slice(&head));
        self.stamp_edits_ver = version;
    }

    /// The most bytes the stamps buffer may have (what one storage buffer binding may hold).
    pub fn stamp_bytes_limit(&self) -> usize {
        let l = self.device.limits();
        (l.max_storage_buffer_binding_size as u64).min(l.max_buffer_size) as usize
    }

    /// Hand the shaders the cirque lakes and volcanoes near the camera (at most 256 of each), every frame.
    pub fn write_stamp_specials(&self, tarns: &[crate::procgen::GpuStamp], volcanoes: &[crate::procgen::GpuStamp]) {
        use crate::stamp_grid::{GPU_HEAD, GPU_VOLC0};
        let (tarns, volcanoes) = (&tarns[..tarns.len().min(GPU_VOLC0)], &volcanoes[..volcanoes.len().min(GPU_VOLC0)]);
        if !tarns.is_empty() {
            self.queue.write_buffer(&self.stamps_buf, (GPU_HEAD * 16) as u64, bytemuck::cast_slice(tarns));
        }
        if !volcanoes.is_empty() {
            self.queue.write_buffer(&self.stamps_buf, ((GPU_HEAD + 3 * GPU_VOLC0) * 16) as u64, bytemuck::cast_slice(volcanoes));
        }
        let mut head = self.stamp_head.get();
        head[0][1] = tarns.len() as u32;
        head[0][2] = volcanoes.len() as u32;
        self.stamp_head.set(head);
        self.queue.write_buffer(&self.stamps_buf, 0, bytemuck::cast_slice(&head));
        // (when the set of them changes the ground under them may: the kept vertices are worked out again. The set, not
        // the order: the cirque lakes come nearest first and change places as the camera moves. The edits by version:
        // hashing thousands of them every frame would cost more than it saves.)
        let mut sum = self.stamp_edits_ver.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (tarns.len() as u64) << 8 ^ volcanoes.len() as u64;
        for st in tarns.iter().chain(volcanoes) {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(bytemuck::bytes_of(st), &mut hs);
            sum = sum.wrapping_add(std::hash::Hasher::finish(&hs));
        }
        self.vc_stamps.set(sum);
    }

    /// Register a mesh for entities (glTF import or generated). Only the new mesh is written to the GPU (the
    /// arena, src/ent_draw.rs), so this is cheap enough to do while playing. An empty mesh gets an empty range.
    pub fn add_entity_mesh(&mut self, name: &str, mesh: &Mesh) -> MeshRange {
        let t = crate::perf::Stopwatch::new();
        let r = self.put_entity_mesh(name, mesh).unwrap_or(MeshRange { first_index: 0, index_count: 0, base_vertex: 0, radius: 0.0 });
        self.note_mesh_add(t.ms());
        self.perf.cpu("mesh sent", t.ms());
        r
    }

    fn put_entity_mesh(&mut self, name: &str, mesh: &Mesh) -> Option<MeshRange> {
        let grows = self.ent_arena.grows;
        let t = crate::perf::Stopwatch::new();
        let added = self.ent_arena.add(&self.device, &self.queue, mesh);
        if self.ent_arena.grows != grows {
            self.arena_moved();
            self.perf.cpu("mesh room grown", t.ms());
        }
        let Some(r) = added else {
            if !mesh.indices.is_empty() {
                log::warn!("entity mesh '{name}' not added: the GPU's largest buffer is full");
            }
            return None;
        };
        Some(self.name_mesh(name, r))
    }

    /// Send a big mesh to the graphics card in pieces, one a frame: 100,000 triangles at once hold a frame up for 5 to
    /// 17 ms. Its range once all of it is there; ask again until then. One mesh is on its way at a time, and it is
    /// finished first whoever asks: later calls find it in `ent_meshes`.
    pub fn post_entity_mesh(&mut self, name: &str, mesh: &std::sync::Arc<Mesh>) -> Option<MeshRange> {
        const PIECE: usize = 512 << 10;
        if let Some(r) = self.ent_meshes.get(name) {
            return Some(*r);
        }
        if std::mem::replace(&mut self.posted_now, true) {
            return None;
        }
        let t = crate::perf::Stopwatch::new();
        let (n, m, mut p) = match self.posted.take() {
            Some(p) => p,
            None => {
                let grows = self.ent_arena.grows;
                let p = self.ent_arena.begin(&self.device, &self.queue, mesh);
                if self.ent_arena.grows != grows {
                    self.arena_moved();
                    self.perf.cpu("mesh room grown", t.ms());
                }
                (name.to_string(), mesh.clone(), p?)
            }
        };
        let done = self.ent_arena.go_on(&self.queue, &mut p, &m, PIECE);
        self.perf.cpu("mesh sent", t.ms());
        let Some(r) = done else {
            self.posted = Some((n, m, p));
            return None;
        };
        if self.ent_meshes.contains_key(&n) {
            // (a picture could not wait and sent it whole meanwhile)
            self.ent_arena.free(r);
            return None;
        }
        let r = self.name_mesh(&n, r);
        self.note_mesh_add(t.ms());
        (n == name).then_some(r)
    }

    fn name_mesh(&mut self, name: &str, mut r: MeshRange) -> MeshRange {
        // Skinned (anim.rs, "<mesh>#anim<id>") and soft-body (vehicle:<id>) meshes are rewritten every frame and can
        // reach past their first pose: no bound, so they are always drawn and never culled.
        if name.contains("#anim") || name.starts_with("vehicle:") {
            r.radius = f32::INFINITY;
        }
        // (a reused range: nothing worked out for the mesh that held it before may be read for this one)
        self.ent_pbr.remove(&(r.first_index, r.base_vertex));
        self.ent_glass.remove(&(r.first_index, r.base_vertex));
        self.ent_meshes.insert(name.to_string(), r);
        r
    }

    /// Bounds (min, max) of an entity mesh in its own frame, from the arena's CPU copy (Studio picking).
    pub fn entity_mesh_bounds(&self, name: &str) -> Option<([f32; 3], [f32; 3])> {
        let r = self.ent_meshes.get(name)?;
        let (verts, idx) = self.ent_arena.mesh(*r)?;
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for i in idx {
            let v = verts.get(*i as usize)?;
            for k in 0..3 {
                lo[k] = lo[k].min(v.pos[k]);
                hi[k] = hi[k].max(v.pos[k]);
            }
        }
        lo[0].is_finite().then_some((lo, hi))
    }

    /// The vertices and indices (relative to the first vertex) of a named entity mesh, from the arena's CPU copy.
    pub fn entity_mesh_data(&self, name: &str) -> Option<(&[crate::treegen::Vertex], &[u32])> {
        self.ent_arena.mesh(*self.ent_meshes.get(name)?)
    }

    /// The arena's buffers were replaced by larger ones: free the old ones now, in a big town they are hundreds of MB.
    /// (Ray tracing keeps its shapes: a BLAS does not refer to the buffers it was built from.)
    fn arena_moved(&mut self) {
        self.flush_gpu();
    }

    fn note_mesh_add(&mut self, ms: f32) {
        self.stats.mesh_add_ms = ms;
        self.stats.mesh_add_max_ms = self.stats.mesh_add_max_ms.max(ms);
        self.stats.mesh_adds += 1;
    }

    /// Submit queued buffer writes and let wgpu free what was dropped, for loops that update without rendering
    /// (headless idle, the step tool).
    pub fn flush_gpu(&self) {
        self.queue.submit(std::iter::empty());
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// Room for the bodies of a crowd to come, `vertices` of them: made in one go when people move in. Growing under way
    /// (a buffer of hundreds of MB and its copy in memory) stops a frame for 30 to 40 ms.
    pub fn make_room_for_bodies(&mut self, vertices: usize) {
        let (nv, ni) = (vertices.min(1 << 23) as u32, vertices.min(1 << 23) as u32 * 4);
        let size = (self.ent_arena.vertices_in_use() + nv as u64) * std::mem::size_of::<crate::treegen::Vertex>() as u64;
        if size + (160 << 20) > self.device.limits().max_buffer_size {
            return;
        }
        let grows = self.ent_arena.grows;
        self.ent_arena.reserve(&self.device, &self.queue, nv, ni);
        self.ent_arena.reserve_copies(nv as usize, ni as usize);
        if self.ent_arena.grows != grows {
            self.arena_moved();
        }
    }

    /// Whether the arena holds these meshes as it is, without growing.
    pub fn has_mesh_room(&self, list: &[(String, Mesh)]) -> bool {
        let (nv, ni) = list.iter().fold((0u64, 0u64), |a, (_, m)| (a.0 + m.vertices.len() as u64, a.1 + m.indices.len() as u64));
        self.ent_arena.has_room(nv, ni)
    }

    /// Add many meshes (the building kit makes hundreds at once), growing the arena at most once. Names already
    /// present are skipped.
    pub fn add_entity_meshes(&mut self, list: &[(String, Mesh)]) {
        let t = crate::perf::Stopwatch::new();
        let new: Vec<&(String, Mesh)> = list.iter().filter(|(name, mesh)| !self.ent_meshes.contains_key(name) && !mesh.indices.is_empty()).collect();
        if new.is_empty() {
            return;
        }
        let (nv, ni) = new.iter().fold((0u64, 0u64), |a, (_, m)| (a.0 + m.vertices.len() as u64, a.1 + m.indices.len() as u64));
        let grows = self.ent_arena.grows;
        self.ent_arena.reserve(&self.device, &self.queue, nv.min(u32::MAX as u64) as u32, ni.min(u32::MAX as u64) as u32);
        if self.ent_arena.grows != grows {
            self.arena_moved();
        }
        // (what is written waits in upload memory for the next submission: a city's worth goes in portions)
        let mut waiting = 0;
        for (name, mesh) in new {
            self.put_entity_mesh(name, mesh);
            waiting += std::mem::size_of_val(&mesh.vertices[..]) + std::mem::size_of_val(&mesh.indices[..]);
            if waiting > 64 << 20 {
                self.flush_gpu();
                waiting = 0;
            }
        }
        self.note_mesh_add(t.ms());
    }

    /// Drop the named meshes: their ranges go back to the arena's free lists and are reused by later meshes.
    /// Nothing else moves, so the returned map (old first index -> new range, for callers holding ranges) is
    /// empty; it is kept so callers need not change if compaction is ever added.
    pub fn remove_entity_meshes(&mut self, gone: &std::collections::HashSet<String>) -> HashMap<u32, MeshRange> {
        let mut freed: Vec<MeshRange> = self.ent_meshes.iter().filter(|(n, _)| gone.contains(*n)).map(|(_, r)| *r).collect();
        if freed.is_empty() {
            return HashMap::new();
        }
        self.ent_meshes.retain(|n, _| !gone.contains(n));
        // (animated entities share one range under several names: free a range only when no name keeps it)
        freed.sort_by_key(|r| r.first_index);
        freed.dedup_by_key(|r| r.first_index);
        let kept: std::collections::HashSet<u32> = self.ent_meshes.values().filter(|k| k.index_count > 0).map(|k| k.first_index).collect();
        freed.retain(|r| !kept.contains(&r.first_index));
        if let Some(rt) = self.rt.as_mut() {
            rt.entity_meshes_gone(&freed.iter().map(|r| (r.first_index, r.index_count)).collect::<Vec<_>>());
        }
        for r in freed {
            self.ent_arena.free(r);
            // (the range will hold another mesh: what was worked out for this one must not be read for it)
            self.ent_pbr.remove(&(r.first_index, r.base_vertex));
            self.ent_glass.remove(&(r.first_index, r.base_vertex));
        }
        self.flush_gpu();
        HashMap::new()
    }

    /// A mesh whose vertices move in place (skinned on the CPU or GPU, soft bodies) leaves the cluster path: its
    /// clusters' bounds are those of the rest pose (meshlets.rs). It is drawn the instanced way from then on.
    pub fn entity_mesh_deforms(&mut self, r: MeshRange) {
        self.ent_arena.clusters.free(r.first_index);
    }

    /// Overwrite the vertices of a mesh range in place (animated entities, skinned every frame), on the GPU and in
    /// the arena's CPU copy (ray tracing and picking read the latest pose; when the arena grows its contents are
    /// copied on the GPU, so the latest pose is kept there too).
    pub fn write_entity_vertices(&mut self, r: MeshRange, verts: &[crate::treegen::Vertex]) {
        let start = r.base_vertex.max(0) as u32;
        if verts.is_empty() || !self.ent_arena.holds_vertices(start, verts.len() as u32) {
            return;
        }
        self.ent_arena.write_vertices(&self.queue, start, verts);
        self.entity_mesh_deforms(r);
        if let Some(rt) = self.rt.as_mut() {
            rt.entity_vertices_changed(r.first_index, r.base_vertex);
        }
    }

    /// Tell the texture streamer (pbr.rs) which textured materials the entities in view use, with the size of
    /// each entity on screen in pixels: the larger, the sooner and the sharper its textures load.
    fn note_textured_views(ent_pbr: &mut HashMap<(u32, i32), (Vec<u32>, f32)>, arena: &crate::ent_draw::MeshArena, height: u32, f: &FrameData, n_ents: usize, seen: &[bool]) {
        let vp = f.main_vp;
        // the projection's vertical scale (the view part of the matrix is a rotation)
        let proj_y = Vec3::new(vp.x_axis.y, vp.y_axis.y, vp.z_axis.y).length();
        let focal = proj_y * height as f32 * 0.5;
        let mut out: Vec<(u32, f32)> = vec![];
        for (i, e) in f.entities[..n_ents].iter().enumerate() {
            if !seen.get(i).copied().unwrap_or(false) {
                continue;
            }
            let key = (e.mesh.first_index, e.mesh.base_vertex);
            let m = e.mesh;
            let (mats, radius) = ent_pbr.entry(key).or_insert_with(|| {
                let (verts, idx) = arena.mesh(m).unwrap_or((&[], &[]));
                let mut mats: Vec<u32> = vec![];
                let mut r2 = 0f32;
                for i in idx {
                    if let Some(v) = verts.get(*i as usize) {
                        r2 = r2.max(Vec3::from(v.pos).length_squared());
                        if v.flags & 255 == crate::pbr::M_PBR {
                            let mi = ((v.flags >> 20) & 255) | (((v.flags >> 16) & 15) << 8);
                            if !mats.contains(&mi) {
                                mats.push(mi);
                            }
                        }
                    }
                }
                (mats, r2.sqrt())
            });
            if mats.is_empty() {
                continue;
            }
            let c = &e.gpu.model;
            let scale = (0..3).map(|k| Vec3::new(c[k][0], c[k][1], c[k][2]).length_squared()).fold(0.0, f32::max).sqrt();
            let r = *radius * scale;
            let d = Vec3::new(c[3][0], c[3][1], c[3][2]).length();
            let px = if d <= r { focal * 4.0 } else { 2.0 * r / d * focal };
            out.extend(mats.iter().map(|&mi| (mi, px)));
        }
        crate::pbr::lib().note_views(&out);
    }

    /// The distance-field font atlas (src/uikit.rs).
    fn font_atlas(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("font"),
                size: wgpu::Extent3d { width: crate::uikit::ATLAS_W as u32, height: crate::uikit::ATLAS_H as u32, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            crate::uikit::atlas(),
        );
        tex.create_view(&Default::default())
    }

    /// The kind of ground pipeline to use for a node of kind `k` (Terrain::variant) from `list` this frame: its own, or
    /// the full one, which draws every node but the karst ones the same and only costs more, while the lean one is
    /// still being made in the background. (Making one can take many seconds after an update, and the world would stand still.)
    fn ground_kind<P: Send + Sync + 'static>(&self, list: &[[Lazy<P>; 2]], k: usize, shaped: bool) -> usize {
        let sh = shaped as usize;
        let warming = self.warmed.get() & (1u8 << (sh | 2)) != 0;
        if warming && (1..=6).contains(&k) && !list[k][sh].ready() && list[0][sh].ready() { 0 } else { k }
    }

    /// Start making the pipelines the first frame on the ground will want, while the world is still being loaded: on a new
    /// driver or after an update they take half a minute, and that frame waited for them. Called as soon as the ground's
    /// shape is known (`shaped`); only the first call counts. `warm_pipelines` makes what is missing. (Not on a processor
    /// that plays the graphics card: there the loading needs the cores.)
    pub fn start_pipelines(&self, shaped: bool, ground_cache: bool) {
        if self.lowpoly || !ground_cache || self.on_cpu || self.ground_started.replace(true) {
            return;
        }
        let sh = shaped as usize;
        let mut jobs: Vec<Option<crate::pipecache::Job>> = vec![];
        // (kinds of ground: the full one and karst, which every first frame makes, and the plain one most land is)
        for k in [0, 2, 7] {
            jobs.push(self.p_terrain_vc[k][sh].maker());
            jobs.push(self.p_vbake[k][sh].maker());
        }
        jobs.extend(self.p_water_vc.iter().map(|l| l[sh].maker()));
        jobs.extend(self.p_wbake.iter().map(|l| l[sh].maker()));
        jobs.extend([&self.p_grass_prep, &self.p_herd_ground, &self.p_grass_prep_far].map(|l| l[sh].maker()));
        jobs.push(self.p_terrain_shadow_vc.maker());
        self.makers.add(jobs.into_iter().flatten().collect(), self.pipe_cache.as_ref());
    }

    /// How many of the pipelines started with the engine are still being made: a picture would wait for them.
    pub fn pipelines_left(&self) -> usize {
        self.makers.left()
    }

    /// The first picture waits here for the pipelines still in the making, and helps with them.
    fn finish_pipelines(&self) {
        let left = self.makers.left();
        if left > 0 {
            let t0 = std::time::Instant::now();
            self.makers.finish(self.pipe_cache.as_deref());
            log::info!("the first picture waited {:.2}s for {left} pipeline(s)", t0.elapsed().as_secs_f32());
        }
    }

    /// Make the lazy pipelines this frame draws with, together on all cores, and the first time a set is used
    /// (with or without the shape field, from the ground cache or not) start making the rest of that set on a
    /// thread of its own, so that a kind of ground met later (a delta, karst) does not stop a frame to compile.
    /// `draw` and `bake`: bit per kind of terrain node drawn and baked this frame.
    fn warm_pipelines(&self, shaped: bool, vc_on: bool, draw: u32, bake: u32, wc_on: bool, wbake: u32) {
        use rayon::prelude::*;
        let sh = shaped as usize;
        let mut now: Vec<Option<Box<dyn Fn() + Send + Sync>>> = vec![];
        let mut later: Vec<Option<Box<dyn Fn() + Send + Sync>>> = vec![];
        if wc_on {
            for l in &self.p_water_vc {
                now.push(l[sh].maker());
            }
            for (k, l) in self.p_wbake.iter().enumerate() {
                if wbake >> k & 1 != 0 { &mut now } else { &mut later }.push(l[sh].maker());
            }
        } else {
            for l in [&self.p_water_pre[sh], &self.p_water[sh], &self.p_water_pre_lean[sh], &self.p_water_lean[sh]] {
                now.push(l.maker());
            }
        }
        now.push(self.p_grass_prep[sh].maker());
        now.push(self.p_herd_ground[sh].maker());
        now.push(self.p_grass_prep_far[sh].maker());
        if vc_on {
            now.push(self.p_terrain_shadow_vc.maker());
            // (the full ones first of all: they stand in for the others, see `ground_kind`)
            // (karst has no stand-in, so with the first set it is made too, or the first flight over it would stop
            // the world until it is there)
            let first = if self.warmed.get() & (1u8 << (sh | 2)) == 0 { 1 | 1 << 7 } else { 1 };
            let (draw, bake) = (draw | first, bake | first);
            for k in 0..self.p_vbake.len() {
                if draw >> k & 1 != 0 { &mut now } else { &mut later }.push(self.p_terrain_vc[k][sh].maker());
                if bake >> k & 1 != 0 { &mut now } else { &mut later }.push(self.p_vbake[k][sh].maker());
            }
            // (the near and far ones always in the background: their own kind draws the same until they are there)
            later.extend(self.p_terrain_vc[self.p_vbake.len()..].iter().map(|l| l[sh].maker()));
        } else {
            now.push(self.p_terrain[sh | (self.lowpoly as usize) << 1].maker());
            now.push(self.p_terrain_karst[sh].maker());
            now.push(self.p_terrain_shadow_karst[sh].maker());
            for p in &self.p_terrain_shadow {
                now.push(p[sh].maker());
            }
            for p in &self.p_terrain_lean {
                now.push(p[sh].maker());
            }
        }
        let now: Vec<_> = now.into_iter().flatten().collect();
        if !now.is_empty() {
            let t0 = std::time::Instant::now();
            now.par_iter().for_each(|m| m());
            log::info!("made {} pipeline(s) in {:.2}s{}", now.len(), t0.elapsed().as_secs_f32(), if self.pipe_cache.is_some() { " (pipeline cache on)" } else { "" });
            if let Some(c) = &self.pipe_cache {
                c.save();
            }
        }
        let set = 1u8 << (sh | (vc_on as usize) << 1);
        if self.warmed.get() & set == 0 {
            self.warmed.set(self.warmed.get() | set);
            let later: Vec<_> = later.into_iter().flatten().collect();
            if !later.is_empty() {
                let stop = self.warm_stop.clone();
                let pc = self.pipe_cache.clone();
                let made = std::thread::Builder::new().name("pipelines".into()).spawn(move || {
                    crate::robust::step_back();
                    for m in &later {
                        if stop.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                        m();
                    }
                    if let Some(c) = pc {
                        c.save();
                    }
                });
                if let Ok(h) = made {
                    self.warm_threads.borrow_mut().push(h);
                }
            }
        }
    }

    /// Use an HDR window (`hdr::choose`) of the given encoding with the peak and paper white (nits), or none.
    pub fn set_hdr(&mut self, mode: Option<crate::hdr::HdrMode>, peak: f32, paper: f32) {
        let same = self.hdr.as_ref().map(|h| h.mode) == mode;
        if same {
            if let Some(h) = self.hdr.as_mut() {
                h.uniform = crate::hdr::uniform(mode, peak, paper);
            }
            return;
        }
        self.postfx.set_hdr_format(&self.device, mode.map(|m| m.format()));
        self.hdr = mode.map(|m| {
            let p_text = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("text hdr"),
                layout: Some(&self.l_text),
                vertex: wgpu::VertexState { module: &self.m_text, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &self.m_text, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: m.format(), blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            });
            HdrOut { mode: m, uniform: crate::hdr::uniform(Some(m), peak, paper), p_text }
        });
    }

    /// Texels on a side of the cloud shadow map (0: off).
    pub fn cloud_shadow_resolution(&self) -> u32 {
        self.cloud.resolution()
    }

    /// Render a frame into the window's surface texture: in its HDR encoding when the window is HDR (`set_hdr`).
    pub fn render_window(&mut self, f: &FrameData, out: &wgpu::TextureView) {
        self.to_window = true;
        self.render(f, out);
        self.to_window = false;
    }

    /// Render a frame into `out`, a texture of `out_format` (SDR; see `render_window`).
    pub fn render(&mut self, f: &FrameData, out: &wgpu::TextureView) {
        self.finish_pipelines();
        self.posted_now = false;
        // the cloud shadow map at the size this frame asks for (0: off)
        if self.cloud.ensure(&self.device, &self.queue, f.globals.cshadow[2] as u32) {
            self.rebuild_scene_groups();
        }
        // the local lights' shadow maps, the first time a frame may want them (no ray tracing: local_shadows.rs)
        if self.lshadow_tex.is_none() && f.globals.lshadow[0] > 0.5 && f.globals.lshadow[2] > 0.0 && (self.rt.is_none() || f.globals.rt[0] < 0.5) && !f.lights.is_empty() {
            let layers = 6 * crate::local_shadows::MAX_LIGHTS as u32;
            let res = crate::local_shadows::RES;
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("local light shadows"),
                size: wgpu::Extent3d { width: res, height: res, depth_or_array_layers: layers },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let all = tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
            let one: Vec<wgpu::TextureView> = (0..layers).map(|l| tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: l, array_layer_count: Some(1), ..Default::default() })).collect();
            self.lshadow_tex = Some((tex, all, one));
            self.lshadow.reset();
            self.rebuild_scene_groups();
        }
        let hdr_now = if self.to_window { self.hdr.as_ref().map(|h| h.uniform) } else { None };
        // textures that finished loading go up, a slice a frame (pbr.rs)
        if let Some(p) = self.pbr.as_mut() {
            p.sync(&self.device, &self.queue, 96 << 20);
            let (n, res, b, big) = crate::pbr::lib().report();
            self.stats.textures_available = true;
            self.stats.textures = (n, res, b >> 20, big);
            self.stats.texture_stream = crate::pbr::lib().stream_stats();
        }
        if let Some(m) = f.map {
            self.set_map(m);
        }
        let q = &self.queue;
        // Temporal state: sub-pixel jitter, last frame's camera, history validity.
        // the scene is rendered at the internal resolution: pixel sizes in the globals follow it
        let (rw, rh) = self.internal_size();
        let mut globals = f.globals;
        globals.screen = [rw as f32, rh as f32, 1.0 / rw as f32, f.globals.screen[3] * self.height as f32 / rh as f32];
        let cam = Vec3::new(globals.cam_pos[0], globals.cam_pos[1], globals.cam_pos[2]);
        let frame = self.postfx.frame;
        let taa = globals.light3[2] > 0.5;
        // (more phases when the temporal upscaler has more output pixels to cover per sample)
        let phases = crate::postfx::jitter_phases(if self.upscaler_active == "off" { 1.0 } else { rw as f32 / self.width.max(1) as f32 });
        let jit = |n: u32| if taa { crate::postfx::jitter_ndc(n, phases, rw, rh) } else { [0.0, 0.0] };
        let (j, pj) = (jit(frame), jit(frame.wrapping_sub(1)));
        if let Some((rot, prev_cam)) = f.rebase {
            // the render frame was re-anchored: carry last frame's camera over into the new axes
            self.prev_vp *= rot;
            self.prev_cam = prev_cam;
            self.hiz.rebase(rot, prev_cam);
            self.sky_center = Vec3::splat(1e9);
            // (the ground cache measures how far the camera has moved in the old axes)
            self.vc_gen.set(self.vc_gen.get() + 1);
            // (the animals forget: a re-anchor only happens far from where they were scared)
            self.scare.clear();
        }
        let delta = cam - self.prev_cam;
        // the player's path on foot, a place every few steps, for the animals to remember (Globals::scare)
        let t = globals.cam_pos[3];
        trim_scare(&mut self.scare, cam, t);
        let on_foot = cam.y - globals.light3[0] < 8.0;
        if on_foot && self.scare.last().is_none_or(|(p, t0)| p.distance(cam) > SCARE_STEP || (t - t0 > 6.0 && p.distance(cam) > 2.0)) {
            self.scare.push((cam, t));
            trim_scare(&mut self.scare, cam, t);
        }
        fill_scare(&mut globals.scare, &self.scare, on_foot.then_some(cam), cam, t);
        let valid = frame > 0 && delta.length() < 60.0;
        globals.prev_view_proj = if valid { self.prev_vp } else { f.main_vp }.to_cols_array_2d();
        globals.cam_delta = [if valid { delta.x } else { 0.0 }, if valid { delta.y } else { 0.0 }, if valid { delta.z } else { 0.0 }, frame as f32];
        globals.jitter = [j[0], j[1], pj[0], pj[1]];
        // (and, over 1, what this frame counts for in the smoothing at least: the first few are averaged evenly, or a
        // still, four dozen frames, would be mostly its first one, with all the dots that hair and leaves are cut out by)
        self.smoothed = if valid { (self.smoothed + 1).min(1000) } else { 1 };
        globals.light[3] = if valid { 1.0 + 1.0 / self.smoothed as f32 } else { 0.0 };
        if !valid {
            globals.light2[3] = 1.0; // snap the exposure after a cut
        }
        globals.light2[3] = globals.light2[3].max(self.force_adapt);
        self.prev_vp = f.main_vp;
        self.prev_cam = cam;
        let jitter_m = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::Z, Vec4::new(j[0], j[1], 0.0, 1.0));
        // Sky occlusion map: anchored in the world, re-rendered when the camera has moved
        // away from its centre or the trees have swayed for a while.
        let sky_on = globals.sky_occ[3] > 0.0;
        let texel = 2.0 * SKY_MAP_HALF / SKY_MAP_RES as f32;
        self.sky_age += 1;
        // (It is drawn from the far cascade's plant lists. In a frame that does not draw that cascade they are filled for
        // the map alone, with the plants in its box: a small part of the 700 m the cascade has. So it waits, a few
        // frames at most, for one that draws neither the far cascade nor the costly second one.)
        let far = f.cull.views[4].active;
        let moved = (cam - self.sky_center).length();
        let due = moved > SKY_MAP_HALF * 0.3 || self.sky_age >= 20;
        let late = moved > SKY_MAP_HALF * 0.45 || self.sky_age >= 24;
        let sky_redraw = sky_on && (frame == 0 || late || (due && !far && !f.cull.views[2].active));
        let sky_alone = sky_redraw && !far;
        if sky_redraw {
            self.sky_center = Vec3::new((cam.x / texel).round() * texel, cam.y, (cam.z / texel).round() * texel);
            self.sky_age = 0;
        }
        let c = self.sky_center - cam;
        let depth_range = 2.0 * SKY_MAP_TOP;
        let sky_vp = Mat4::from_cols(
            Vec4::new(1.0 / SKY_MAP_HALF, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 0.0, -1.0 / depth_range, 0.0),
            Vec4::new(0.0, 1.0 / SKY_MAP_HALF, 0.0, 0.0),
            Vec4::new(-c.x / SKY_MAP_HALF, -c.z / SKY_MAP_HALF, (c.y + SKY_MAP_TOP) / depth_range, 1.0),
        );
        globals.sky_vp = sky_vp.to_cols_array_2d();
        globals.sky_occ = [SKY_MAP_HALF, if sky_on { 1.0 } else { 0.0 }, texel, globals.sky_occ[3]];
        // an HDR window: no sRGB step in the final pass, the HDR curve instead (hdr.wgsl)
        globals.hdr = hdr_now.unwrap_or([0.0; 4]);
        if hdr_now.is_some() {
            globals.post[3] = 0.0;
        }
        q.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        self.precip.prepare(q, &globals);
        // pass uniforms: 0 = main, 1..4 = cascades
        let mut passes = vec![0u8; (PASS_STRIDE * 6) as usize];
        for i in 0..6 {
            let vp = match i {
                0 => jitter_m * f.main_vp,
                5 => sky_vp,
                _ => f.cascade_vp[i - 1],
            };
            let pu = PassU { view_proj: vp.to_cols_array_2d(), params: [i.min(4) as u32, (i > 0) as u32, (i == 5) as u32, 0], _pad: [0; 44] };
            passes[i * PASS_STRIDE as usize..(i + 1) * PASS_STRIDE as usize].copy_from_slice(bytemuck::bytes_of(&pu));
        }
        q.write_buffer(&self.pass_buf, 0, &passes);
        // archetype LOD distances
        for (i, a) in self.arch_cpu.iter_mut().enumerate() {
            let k = self.arch_dist[i];
            a.lod_d = if k <= 0.0 { f.lod_d } else { [f.ground_d * 0.22 * k.sqrt(), f.ground_d * k, f.ground_d * k, f.ground_d * k] };
            // only trees are thinned; ground cover simply ends at its view distance
            let lodp = [1.0 / crate::culling::REF_PIXEL_ANGLE, f.cull.lod_jitter];
            a.thin = if k <= 0.0 { [f.cull.thin_pixels, f.cull.thin_min_keep, lodp[0], lodp[1]] } else { [0.0, 0.0, lodp[0], lodp[1]] };
        }
        q.write_buffer(&self.arch_buf, 0, bytemuck::cast_slice(&self.arch_cpu));
        // art style 2 (low-poly) draws every vegetation slot from its purpose-built mesh
        self.lowpoly = f.globals.style[0] > 1.5 && f.globals.style[0] < 2.5;
        q.write_buffer(&self.args_buf, 0, bytemuck::cast_slice(if self.lowpoly { &self.args_template_lp } else { &self.args_template }));
        let key = (self.lowpoly, f.cull.prepass_lods);
        if self.veg_draws_key != Some(key) {
            self.veg_draws_key = Some(key);
            let (args, cutout) = if self.lowpoly { (&self.args_template_lp, &self.lod_cutout_lp) } else { (&self.args_template, &self.lod_cutout) };
            self.veg_draws = VegDraws::new(args, cutout, f.cull.prepass_lods as usize);
            q.write_buffer(&self.veg_order_buf, 0, bytemuck::cast_slice(&self.veg_draws.order));
        }
        let total_threads = self.total_slots * TILE_CAP as u32;
        // thinned instances are drawn larger: tiles need that much slack; and the farthest any archetype is drawn
        let max_r = self.arch_cpu.iter().map(|a| a.bound[1]).fold(0.0, f32::max) * 2.0;
        let tile_slack = if f.cull.thin_pixels > 0.0 { max_r * (1.0 / f.cull.thin_min_keep.clamp(0.01, 1.0).sqrt() - 1.0) } else { 0.0 };
        let max_dist = self.arch_cpu.iter().map(|a| a.lod_d[3]).fold(0.0, f32::max);
        let mut cp = CullParams { planes: [[0.0; 4]; 30], counts: [total_threads, NUM_VIEWS as u32, TILE_CAP as u32, 1024 * 64], view: [[0.0; 4]; 5], lod: [1.0 / crate::culling::REF_PIXEL_ANGLE, f.cull.lod_jitter, tile_slack, max_dist], sun: [0.0; 4], reach: [[0.0; 4]; 4], inner: [[0.0; 4]; 4] };
        // shadow casters whose shadow nobody sees are left out (shadows.rs); not from the far cascade in a frame whose
        // sky occlusion map is drawn from its lists, for that map covers all sides of the camera
        let casters = &f.cull.casters;
        if casters.on {
            cp.sun = casters.sun.extend(if sky_redraw { 7.0 } else { 15.0 }).to_array();
            cp.reach = casters.reach;
            cp.inner = casters.inner.map(|[r, low]| [r, low, 0.0, 0.0]);
        }
        q.write_buffer(&self.tile_list_buf, 0, bytemuck::bytes_of(&0u32));
        for v in 0..NUM_VIEWS {
            let c = f.cull.views[v];
            // the main view's pixel size comes from the globals (already at internal resolution)
            let per_m = if v == 0 { globals.screen[3] } else { c.mpp_per_metre };
            cp.view[v] = [per_m, c.mpp_const, c.min_pixels, if c.active || (v == 4 && sky_alone) { 1.0 } else { 0.0 }];
        }
        for v in 0..NUM_VIEWS {
            for p in 0..6 {
                cp.planes[v * 6 + p] = f.cull_planes[v][p].to_array();
            }
        }
        if sky_alone {
            for (to, p) in cp.planes[4 * 6..].iter_mut().zip(frustum_planes(&sky_vp, true, false)) {
                *to = p.to_array();
            }
        }
        q.write_buffer(&self.cull_buf, 0, bytemuck::bytes_of(&cp));
        self.hiz.write_params(q, Vec3::from_slice(&f.globals.cam_pos[..3]), f.cull.occlusion);
        let n_nodes = f.nodes.len().min(MAX_NODES);
        let n_wnodes = f.water_nodes.len().min(MAX_NODES);
        let n_snodes = f.shadow_nodes.len().min(MAX_NODES);
        // (ground agent) the lean pipelines (TRIB_CODE in planet.wgsl): the water's nodes for the full one first,
        // and the terrain's grouped by pipeline, each group nearest first
        let (water_sorted, n_wfull) = crate::terrain::Terrain::group_water(&f.water_nodes[..n_wnodes], f.globals.fog[3]);
        // (one pipeline above 15 m: the full one, or, when no node is near a volcano, the full one without the volcanoes)
        // (and with the deltas when one of them is near one: variant 5)
        // (ground agent: the nodes that need the full one, near a volcano, an erg or karst, are drawn with it and the rest
        // with the one without the volcanoes, in runs that keep the nodes' order: karst is common, and one karst node put
        // the whole frame on the full pipeline. Moving the full nodes to the front cost about 1 ms in lost early-z.)
        // (the karst code is in a pipeline of its own, KARST_CODE, for the nodes karst can reach (bit 30, see
        // Terrain::node_bounds): run kind 7. In the full one it cost about 1 ms even where no karst was drawn.)
        let karst_of = |n: &Node| n.info & 0x4000_0000 != 0;
        let (terrain_sorted, mut terrain_runs) = if self.lowpoly {
            (f.nodes[..n_nodes].to_vec(), vec![(0, 0, n_nodes as u32)])
        } else if !f.lean_terrain {
            let nodes = &f.nodes[..n_nodes];
            let one = if nodes.iter().any(|n| crate::terrain::Terrain::variant(n) >= 4) { 5 } else { 3 };
            let mut runs: Vec<(usize, u32, u32)> = vec![];
            for (i, n) in nodes.iter().enumerate() {
                let v = if crate::terrain::Terrain::variant(n) == 0 { if karst_of(n) { 7 } else { 0 } } else { one };
                match runs.last_mut() {
                    Some(r) if r.0 == v => r.2 += 1,
                    _ => runs.push((v, i as u32, 1)),
                }
            }
            (nodes.to_vec(), runs)
        } else {
            let (sorted, runs) = crate::terrain::Terrain::group_by_variant(&f.nodes[..n_nodes]);
            // (the full pipeline's group split by karst, keeping its order)
            let mut out: Vec<(usize, u32, u32)> = vec![];
            for (v, first, count) in runs {
                if v != 0 {
                    out.push((v, first, count));
                    continue;
                }
                for i in first..first + count {
                    let k = if karst_of(&sorted[i as usize]) { 7 } else { 0 };
                    match out.last_mut() {
                        Some(r) if r.0 == k && r.1 + r.2 == i => r.2 += 1,
                        _ => out.push((k, i, 1)),
                    }
                }
            }
            (sorted, out)
        };
        // (ground agent: within a run of the two common kinds the nodes that lie wholly near first, those wholly far last)
        let (mut terrain_sorted, mut whole_runs) = (terrain_sorted, std::mem::take(&mut terrain_runs));
        for (v, first, count) in whole_runs.drain(..) {
            if self.lowpoly || !(2..=3).contains(&v) {
                terrain_runs.push((v, first, count));
                continue;
            }
            let run = &mut terrain_sorted[first as usize..(first + count) as usize];
            let of = |n: &Node| crate::terrain::Terrain::reach(n, f.globals.lod[3]);
            run.sort_by_key(|n| of(n));
            let mut at = first;
            for (k, kind) in [(0, 8 + (v - 2) * 2), (1, v), (2, 9 + (v - 2) * 2)] {
                let c = run.iter().filter(|n| of(n) == k).count() as u32;
                if c > 0 {
                    terrain_runs.push((kind, at, c));
                    at += c;
                }
            }
        }
        // (and the same in each shadow cascade: its nodes that need the full pipeline first, `shadow_full` of them, those
        // karst can reach first among them, `shadow_karst` of them)
        let mut shadow_full = [0usize; 4];
        let mut shadow_karst = [0usize; 4];
        let shadow_sorted: Vec<Node> = {
            let mut v = f.shadow_nodes[..n_snodes].to_vec();
            for c in 0..4 {
                let a = (f.shadow_node_first[c] as usize).min(n_snodes);
                let e = (a + f.shadow_node_counts[c] as usize).min(n_snodes);
                let (full, rest): (Vec<Node>, Vec<Node>) = v[a..e].iter().partition(|n| crate::terrain::Terrain::variant(n) == 0);
                let (kf, plain): (Vec<Node>, Vec<Node>) = full.into_iter().partition(|n| karst_of(n));
                shadow_karst[c] = kf.len();
                let full = [kf, plain].concat();
                shadow_full[c] = full.len();
                v[a..a + full.len()].copy_from_slice(&full);
                v[a + full.len()..e].copy_from_slice(&rest);
            }
            v
        };
        // (ground agent) on a shaped planet the nodes carry their place in the table of baked shape multipliers
        let mut bake: Vec<Node> = vec![];
        let mut slotted: Option<[Vec<Node>; 3]> = None;
        if f.shaped && f.planets.len() as u64 == PLANETS_SIZE {
            if self.bg_shape_bake.is_none() {
                let table = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("shape bake"), size: (crate::shape::BAKE_SLOTS * crate::shape::BAKE_ROW * crate::shape::BAKE_ROW * 16) as u64, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
                self.bg_terrain = Self::nodes_bg(&self.device, &self.bgl_nodes, &self.nodes_buf, &table, &self.gully_data);
                self.bg_terrain_shadow = Self::nodes_bg(&self.device, &self.bgl_nodes, &self.shadow_nodes_buf, &table, &self.gully_data);
                self.bg_water = Self::nodes_bg(&self.device, &self.bgl_nodes, &self.water_nodes_buf, &table, &self.gully_data);
                self.bg_vbake = Self::vbake_bg(&self.device, &self.bgl_vbake, &self.vc_job_nodes_buf, &table, &self.gully_data, &self.vc_buf, &self.vc_jobs_buf);
                self.bg_wbake = Self::vbake_bg(&self.device, &self.bgl_vbake, &self.wc_job_nodes_buf, &table, &self.gully_data, &self.wc_buf, &self.wc_jobs_buf);
                self.bg_shape_bake = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("shape bake bg"), layout: &self.bgl_shape_bake, entries: &[wgpu::BindGroupEntry { binding: 0, resource: self.bake_nodes_buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: table.as_entire_binding() }] }));
            }
            // everything the multipliers depend on: the bodies without the parts that follow the camera
            // (centre, rotation, camera position), the layers, the biome and shape tables
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            for b in 0..8 {
                let body = &f.planets[b * 272..(b + 1) * 272];
                for o in [12, 28, 44, 60, 76, 92] {
                    std::hash::Hash::hash(&body[o..o + 4], &mut hs);
                }
                std::hash::Hash::hash(&body[96..], &mut hs);
            }
            let after_bodies = 8 * 272;
            let layers_end = after_bodies + 96 * 64;
            std::hash::Hash::hash(&f.planets[after_bodies..layers_end], &mut hs);
            std::hash::Hash::hash(&f.planets[layers_end + 64 + 16..], &mut hs);
            self.shape_slots.begin_frame(std::hash::Hasher::finish(&hs) | 1);
            let s = &mut self.shape_slots;
            slotted = Some([
                Self::slot_nodes(s, f.planets, &terrain_sorted, &mut bake),
                Self::slot_nodes(s, f.planets, &water_sorted, &mut bake),
                Self::slot_nodes(s, f.planets, &shadow_sorted, &mut bake),
            ]);
            if !bake.is_empty() {
                // the list ends with a node without a place (see shape_bake.wgsl)
                let mut end = bake[0];
                end.info = crate::shape::BAKE_NO_SLOT << 17;
                bake.push(end);
                q.write_buffer(&self.bake_nodes_buf, 0, bytemuck::cast_slice(&bake));
                bake.pop();
            }
        }
        let (nodes_up, wnodes_up, snodes_up): (&[Node], &[Node], &[Node]) = match &slotted {
            Some(s) => (&s[0], &s[1], &s[2]),
            None => (&terrain_sorted, &water_sorted, &shadow_sorted),
        };
        if n_nodes > 0 {
            q.write_buffer(&self.nodes_buf, 0, bytemuck::cast_slice(nodes_up));
        }
        if n_wnodes > 0 {
            q.write_buffer(&self.water_nodes_buf, 0, bytemuck::cast_slice(wnodes_up));
        }
        // (vegetation) the near nodes' places in the gully bake (terrain's, then shadows'), and those to bake this frame
        let mut gbake: Vec<(Node, u32)> = vec![];
        let mut vc_gully: (Vec<u32>, Vec<u32>) = (vec![], vec![]);
        if f.planets.len() as u64 == PLANETS_SIZE {
            self.gully_slots.begin_frame(Self::bake_state(f.planets));
            let t = Self::gully_slot_nodes(&mut self.gully_slots, &nodes_up[..n_nodes], &mut gbake);
            let sh = Self::gully_slot_nodes(&mut self.gully_slots, &snodes_up[..n_snodes], &mut gbake);
            vc_gully = (t.clone(), sh.clone());
            if !t.is_empty() {
                q.write_buffer(&self.gully_data, 0, bytemuck::cast_slice(&t));
            }
            if !sh.is_empty() {
                q.write_buffer(&self.gully_data, (MAX_NODES * 4) as u64, bytemuck::cast_slice(&sh));
            }
            if !gbake.is_empty() {
                // (the list ends with a node without a place, see gully_bake.wgsl)
                let mut nodes: Vec<Node> = gbake.iter().map(|b| b.0).collect();
                let mut slots: Vec<u32> = gbake.iter().map(|b| b.1).collect();
                nodes.push(nodes[0]);
                slots.push(GULLY_NO_SLOT);
                q.write_buffer(&self.gbake_nodes_buf, 0, bytemuck::cast_slice(&nodes));
                q.write_buffer(&self.gbake_slots_buf, 0, bytemuck::cast_slice(&slots));
            }
        }
        // The ground cache: every drawn node's place among the kept vertices, and the nodes to work out this frame
        // (new ones, and those the camera has moved against: see VC_MOVE_DIST). `vc_kinds`: which bake pipelines run.
        let mut vc_on = f.cull.ground_cache && !self.lowpoly && !self.vc_meta.is_empty() && f.planets.len() as u64 == PLANETS_SIZE;
        let mut vc_jobs: Vec<[u32; 4]> = vec![];
        let mut vc_kinds = 0u32;
        // (ray tracing: every node with a place, once, for the terrain's acceleration structures)
        let mut rt_nodes: Vec<(u32, Node)> = vec![];
        if vc_on {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&Self::bake_state(f.planets), &mut hs);
            std::hash::Hash::hash(&self.vc_gen.get(), &mut hs);
            std::hash::Hash::hash(&self.vc_stamps.get(), &mut hs);
            // (what else the vertex reads of the globals: tree distance, canopy height, art style)
            std::hash::Hash::hash(&f.globals.world_key(), &mut hs);
            for v in [f.globals.lod[3], f.globals.misc[0], f.globals.style[0]] {
                std::hash::Hash::hash(&v.to_bits(), &mut hs);
            }
            std::hash::Hash::hash(&f.shaped, &mut hs);
            self.vc_slots.begin_frame(std::hash::Hasher::finish(&hs) | 1);
            self.vc_frame += 1;
            let frame = self.vc_frame;
            let bake_kind: [usize; 8] = std::array::from_fn(|k| self.ground_kind(&self.p_vbake, k, f.shaped));
            let mut index = vec![VC_NO_SLOT; MAX_NODES + n_snodes];
            let mut job_nodes: Vec<Node> = vec![];
            let lists: [(&[Node], usize); 2] = [(&nodes_up[..n_nodes], 0), (&snodes_up[..n_snodes], MAX_NODES)];
            'lists: for (list, at) in lists {
                for (i, n) in list.iter().enumerate() {
                    let key = [n.info & 0xffff, n.uv0[0].to_bits(), n.uv0[1].to_bits(), n.half.to_bits()];
                    let Some((slot, new)) = self.vc_slots.slot(key) else {
                        // more nodes this frame than places: this frame is drawn the old way
                        vc_on = false;
                        break 'lists;
                    };
                    index[at + i] = slot;
                    let m = &mut self.vc_meta[slot as usize];
                    if m.1 == frame {
                        continue; // in both lists: baked (or checked) once
                    }
                    let c = Vec3::from(n.center_rel);
                    let stale = new || m.1 == 0 || {
                        let size = (n.cell * crate::terrain::GRID as f32).max(VC_MOVE_SIZE);
                        let tol = (VC_MOVE_DIST * c.length().max(2.0 * size)).min(VC_MOVE_MORPH * (n.morph_end - n.morph_start).max(size));
                        c.distance_squared(Vec3::from(m.0)) > tol * tol
                    };
                    if stale {
                        m.0 = n.center_rel;
                        let v = crate::terrain::Terrain::variant(n);
                        let kind = bake_kind[if v == 0 { if karst_of(n) { 7 } else { 0 } } else { v }] as u32;
                        vc_kinds |= 1 << kind;
                        // (the node's place in the gully bake, as its vertex shader reads it)
                        let gslot = if at == 0 { vc_gully.0.get(i) } else { vc_gully.1.get(i) }.copied().unwrap_or(GULLY_NO_SLOT);
                        vc_jobs.push([slot, gslot, kind, 0]);
                        job_nodes.push(*n);
                    }
                    // (kept as "seen this frame"; 0 means never baked)
                    m.1 = frame;
                    rt_nodes.push((slot, *n));
                }
            }
            if vc_on {
                q.write_buffer(&self.vc_index_buf, 0, bytemuck::cast_slice(&index[..n_nodes.max(1)]));
                if n_snodes > 0 {
                    q.write_buffer(&self.vc_index_buf, (MAX_NODES * 4) as u64, bytemuck::cast_slice(&index[MAX_NODES..]));
                }
                if !vc_jobs.is_empty() {
                    // (the list ends with a job without a place, see vc_bake)
                    job_nodes.push(job_nodes[0]);
                    vc_jobs.push([VC_NO_SLOT, 0, 0, 0]);
                    q.write_buffer(&self.vc_job_nodes_buf, 0, bytemuck::cast_slice(&job_nodes));
                    q.write_buffer(&self.vc_jobs_buf, 0, bytemuck::cast_slice(&vc_jobs));
                    vc_jobs.pop();
                }
            } else {
                // (what was marked for baking was not baked)
                for j in &vc_jobs {
                    self.vc_meta[j[0] as usize].1 = 0;
                }
                vc_jobs.clear();
            }
        }
        self.stats.ground_baked = vc_jobs.len() as u32;
        // The water's bed, kept the same way (water.wgsl, wc_bake): each water node's place, and the nodes to work out
        // this frame. The full pipeline's nodes come first (group_water); a node that changes kind is another node.
        // (`wc_want`: which of the water's pipelines to have ready, also in a frame without water or one drawn the old way)
        let wc_want = f.cull.ground_cache && !self.wc_meta.is_empty() && f.planets.len() as u64 == PLANETS_SIZE;
        let mut wc_on = wc_want && n_wnodes > 0;
        let mut wc_jobs: Vec<[u32; 4]> = vec![];
        let mut wc_kinds = 0u32;
        if wc_on {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&(Self::bake_state(f.planets), self.vc_gen.get(), self.vc_stamps.get(), f.shaped), &mut hs);
            std::hash::Hash::hash(&f.globals.world_key(), &mut hs);
            self.wc_slots.begin_frame(std::hash::Hasher::finish(&hs) | 1);
            self.wc_frame += 1;
            let frame = self.wc_frame;
            let n_full = (n_wfull as usize).min(n_wnodes);
            let mut index = vec![VC_NO_SLOT; n_wnodes];
            let mut job_nodes: Vec<Node> = vec![];
            for (i, n) in wnodes_up[..n_wnodes].iter().enumerate() {
                let kind = (i >= n_full) as u32;
                let key = [n.info & 0xffff | kind << 16, n.uv0[0].to_bits(), n.uv0[1].to_bits(), n.half.to_bits()];
                let Some((slot, new)) = self.wc_slots.slot(key) else {
                    // more water nodes this frame than places: this frame's water is drawn the old way
                    wc_on = false;
                    break;
                };
                index[i] = slot;
                let m = &mut self.wc_meta[slot as usize];
                if m.1 == frame {
                    continue;
                }
                let c = Vec3::from(n.center_rel);
                let stale = new || m.1 == 0 || {
                    let size = (n.cell * crate::terrain::GRID as f32).max(VC_MOVE_SIZE);
                    let tol = (VC_MOVE_DIST * c.length().max(2.0 * size)).min(VC_MOVE_MORPH * (n.morph_end - n.morph_start).max(size));
                    c.distance_squared(Vec3::from(m.0)) > tol * tol
                };
                if stale {
                    m.0 = n.center_rel;
                    wc_kinds |= 1 << kind;
                    wc_jobs.push([slot, kind, 0, 0]);
                    job_nodes.push(*n);
                }
                m.1 = frame;
            }
            if wc_on {
                q.write_buffer(&self.wc_index_buf, 0, bytemuck::cast_slice(&index));
                if !wc_jobs.is_empty() {
                    job_nodes.push(job_nodes[0]);
                    wc_jobs.push([VC_NO_SLOT, 0, 0, 0]);
                    q.write_buffer(&self.wc_job_nodes_buf, 0, bytemuck::cast_slice(&job_nodes));
                    q.write_buffer(&self.wc_jobs_buf, 0, bytemuck::cast_slice(&wc_jobs));
                    wc_jobs.pop();
                }
            } else {
                for j in &wc_jobs {
                    self.wc_meta[j[0] as usize].1 = 0;
                }
                wc_jobs.clear();
            }
        }
        if vc_on {
            for r in &mut terrain_runs {
                // (a near or far one that is not made yet is drawn by its own kind)
                if r.0 >= 8 && !self.p_terrain_vc[r.0][f.shaped as usize].ready() {
                    r.0 = 2 + (r.0 - 8) / 2;
                }
                r.0 = self.ground_kind(&self.p_terrain_vc, r.0, f.shaped);
            }
        } else {
            for r in terrain_runs.iter_mut().filter(|r| r.0 >= 8) {
                r.0 = 2 + (r.0 - 8) / 2;
            }
        }
        self.warm_pipelines(f.shaped, vc_on, terrain_runs.iter().fold(0, |m, r| m | 1 << r.0), vc_kinds, wc_want, wc_kinds);
        if f.planets.len() as u64 == PLANETS_SIZE {
            q.write_buffer(&self.planets_buf, 0, f.planets);
        }
        if f.biome_vary.len() as u64 == VARY_SIZE {
            q.write_buffer(&self.vary_buf, 0, f.biome_vary);
        }
        let n_xf = f.tile_xf.len().min(self.total_slots as usize);
        if n_xf > 0 {
            q.write_buffer(&self.tile_xf_buf, 0, bytemuck::cast_slice(&f.tile_xf[..n_xf]));
        }
        let n_aux = f.tile_aux.len().min(self.total_slots as usize);
        if n_aux > 0 {
            q.write_buffer(&self.tile_aux_buf, 0, bytemuck::cast_slice(&f.tile_aux[..n_aux]));
        }
        if n_snodes > 0 {
            q.write_buffer(&self.shadow_nodes_buf, 0, bytemuck::cast_slice(snodes_up));
        }
        let mut part = crate::perf::Stopwatch::new(); // (the parts of "render encode" that grow with the entities)
        // the instance buffer grows (doubling) when the selection hands over more than it holds
        if let Some(cap) = crate::ent_draw::instance_capacity(self.ent_cap, f.entities.len(), self.ent_ceiling) {
            self.ent_buf = buf(&self.device, "ents", (cap * std::mem::size_of::<EntGpu>()) as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            self.bg_ent = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.bgl_storage_r, entries: &[wgpu::BindGroupEntry { binding: 0, resource: self.ent_buf.as_entire_binding() }] });
            self.ent_cap = cap;
        }
        let n_ents = f.entities.len().min(self.ent_cap).min(f.entity_bounds.len());
        if n_ents > 0 {
            let data: Vec<EntGpu> = f.entities[..n_ents].iter().map(|e| e.gpu).collect();
            q.write_buffer(&self.ent_buf, 0, bytemuck::cast_slice(&data));
        }
        // the solid entities come first, then the dissolving ones (drawn with the pipeline that can leave pixels out)
        let n_solid = f.entities[..n_ents].partition_point(|e| e.gpu.model[0][3] <= 0.0);
        self.perf.cpu("re ent upload", part.ms());
        part = crate::perf::Stopwatch::new();
        // Which entities each view can see: the sphere round each (from the selection) against the view's planes;
        // into a shadow cascade only the casters the selection chose for it. A town is thousands of meshes, each a
        // draw call in the main view and the cascades; most are behind the camera or outside a cascade.
        let mut ents_seen: [Vec<bool>; NUM_VIEWS] = Default::default();
        if n_ents > 0 {
            let bounds = &f.entity_bounds[..n_ents];
            let views: Vec<(usize, &mut Vec<bool>)> = ents_seen.iter_mut().enumerate().collect();
            let test = |(v, seen): (usize, &mut Vec<bool>)| {
                let planes = &f.cull_planes[v];
                let bit = if v == 0 { 0 } else { 1u8 << (v - 1) };
                *seen = f.entities[..n_ents].iter().zip(bounds).map(|(e, b)| {
                    let c = Vec3::new(e.gpu.model[3][0], e.gpu.model[3][1], e.gpu.model[3][2]);
                    (v == 0 || b.shadow & bit != 0) && (!b.radius.is_finite() || (planes.iter().all(|p| p.truncate().dot(c) + p.w >= -b.radius) && (v == 0 || f.cull.casters.matters(v - 1, c, b.radius))))
                }).collect();
            };
            if n_ents > 4096 {
                use rayon::prelude::*;
                crate::engine::frame_pool().install(|| views.into_par_iter().for_each(test));
            } else {
                views.into_iter().for_each(test);
            }
            // which textured materials are on screen and how large (pbr.rs streams their textures by it)
            if self.pbr.is_some() && self.postfx.frame % 4 == 0 {
                let h = self.internal_size().1;
                Self::note_textured_views(&mut self.ent_pbr, &self.ent_arena, h, f, n_ents, &ents_seen[0]);
            }
        }
        self.perf.cpu("re ent cull", part.ms());
        part = crate::perf::Stopwatch::new();
        // See-through glass in view (Settings::glass_refraction): drawn in the glass pass over a copy of the opaque
        // scene. Without any in view there is no pass, and the opaque pass draws nothing as glass either way.
        // `on_road`: what is blended over the ground before it.
        let (mut glass_seen, mut on_road): (Vec<bool>, Vec<bool>) = (vec![], vec![]);
        if f.globals.wet[3] > 0.5 && n_ents > 0 {
            // (A registered material never changes and a mesh comes after its own, so an answer holds as long as the
            // mesh does; only a mesh that names a material not known yet is looked at again when more are.)
            let n_mats = crate::pbr::lib().materials().len();
            if n_mats != self.ent_glass_mats {
                self.ent_glass.retain(|_, a| a.is_some());
                self.ent_glass_mats = n_mats;
            }
            let mut mats = vec![];
            let (arena, cache) = (&self.ent_arena, &mut self.ent_glass);
            (glass_seen, on_road) = f.entities[..n_ents]
                .iter()
                .zip(&ents_seen[0])
                .map(|(e, &seen)| {
                    let m = e.mesh;
                    if !seen {
                        return (false, false);
                    }
                    let known = cache.entry((m.first_index, m.base_vertex)).or_insert_with(|| {
                        if mats.is_empty() {
                            mats = crate::pbr::lib().materials().to_vec();
                        }
                        let (verts, idx) = arena.mesh(m).unwrap_or((&[], &[]));
                        glass_and_shade(verts, idx, &mats)
                    });
                    known.unwrap_or((false, false))
                })
                .unzip();
        }
        let glass_on = glass_seen.iter().chain(&on_road).any(|b| *b);
        // (and what lies on the road, which is drawn with the shade cards)
        if glass_on {
            let lying = crate::vehicle::procedural::ON_ROAD.map(|n| self.ent_meshes.get(n).map(|m| (m.first_index, m.base_vertex)));
            if lying.iter().any(|m| m.is_some()) {
                for (i, g) in glass_seen.iter_mut().enumerate().filter(|(_, g)| **g) {
                    let m = f.entities[i].mesh;
                    if lying.contains(&Some((m.first_index, m.base_vertex))) {
                        (*g, on_road[i]) = (false, true);
                    }
                }
            }
        }
        if f.globals.wet[3] > 0.5 && !glass_on {
            q.write_buffer(&self.globals_buf, std::mem::offset_of!(Globals, wet) as u64 + 12, &0f32.to_le_bytes());
        }
        // what the main view sees of animated entities, for their level of detail next frame
        self.skin.observe(f.entities[..n_ents].iter().map(|e| (e.mesh.base_vertex, &e.gpu.model)), &f.cull_planes[0]);
        self.perf.cpu("re ent glass", part.ms());
        let mut ent_stats = EntityStats { select: f.entity_stats, instance_capacity: self.ent_cap as u32, instance_ceiling: self.ent_ceiling as u32, arena_grows: self.ent_arena.grows, ..Default::default() };
        let (used, cap) = self.ent_arena.bytes();
        ent_stats.arena_bytes = [used, cap];
        // The cluster path (meshlets.rs): the instances each list keeps go to the GPU, which culls their clusters and
        // writes the survivors' triangles; those instances are then left out of the instanced draws below. Meshes
        // whose vertices move (skinned, soft bodies: no bound) and meshes without clusters stay instanced.
        let storage_max = self.device.limits().max_storage_buffer_binding_size as u64;
        if f.cull.meshlets && self.meshlet.is_some() {
            self.ent_arena.make_clusters(&self.device, &self.queue);
        }
        let ml_on = f.cull.meshlets
            && n_ents > 0
            && self.meshlet.as_ref().is_some_and(|m| m.fits_vertices(self.ent_arena.vbuf.size()))
            && self.ent_buf.size() <= storage_max
            && self.ent_arena.clusters.buf.size() <= storage_max;
        let (iw, ih) = self.internal_size();
        if let Some(ml) = self.meshlet.as_mut() {
            if ml_on {
                let arena = &self.ent_arena;
                let mut clusters: Vec<Option<crate::meshlets::ClusterRange>> = Vec::with_capacity(n_ents);
                let mut last: (u32, i32, Option<crate::meshlets::ClusterRange>) = (u32::MAX, i32::MIN, None);
                for e in &f.entities[..n_ents] {
                    let m = e.mesh;
                    if (m.first_index, m.base_vertex) != (last.0, last.1) {
                        last = (m.first_index, m.base_vertex, arena.clusters.get(m.first_index));
                    }
                    clusters.push(if m.radius.is_finite() && m.index_count > 0 { last.2 } else { None });
                }
                use crate::meshlets::{ListIn, ListView, CONE, HIZ, SMALL};
                let main_flags = CONE | SMALL | if f.cull.occlusion { HIZ } else { 0 };
                let main_view = ListView { planes: f.cull_planes[0], flags: main_flags, pad: 0.0 };
                // (shadow casters: the frustum only, both faces are drawn; decals move 0.15 m from the sun there)
                let sh = |c: usize| ListView { planes: f.cull_planes[c + 1], flags: 0, pad: 0.16 };
                let sh_range = |c: usize| if f.cull.views[c + 1].active { 0..n_ents } else { 0..0 };
                let lists: [ListIn; crate::meshlets::LISTS] = [
                    ListIn { seen: &ents_seen[0], range: 0..n_solid, view: main_view },
                    ListIn { seen: &ents_seen[0], range: n_solid..n_ents, view: main_view },
                    ListIn { seen: &ents_seen[1], range: sh_range(0), view: sh(0) },
                    ListIn { seen: &ents_seen[2], range: sh_range(1), view: sh(1) },
                    ListIn { seen: &ents_seen[3], range: sh_range(2), view: sh(2) },
                ];
                let main = crate::meshlets::MainView { view_proj: jitter_m * f.main_vp, screen: [iw as f32, ih as f32] };
                let on = ml.prepare(&self.device, q, &lists, &clusters, &main, &self.ent_buf, &self.ent_arena.vbuf, &self.ent_arena.clusters);
                let ranges = [(0usize, 0..n_solid), (0, n_solid..n_ents), (1, sh_range(0)), (2, sh_range(1)), (3, sh_range(2))];
                for (l, (v, r)) in ranges.into_iter().enumerate() {
                    if on[l] {
                        for i in r {
                            if clusters[i].is_some() {
                                ents_seen[v][i] = false;
                            }
                        }
                    }
                }
            } else {
                ml.idle();
            }
        }
        part = crate::perf::Stopwatch::new();
        let mut ls_faces: Vec<(crate::local_shadows::Face, Vec<bool>)> = vec![];
        {
            // local lights: counts, the view-projection the clusters are cut with, then the lights (always written, so
            // last frame's never linger); the compute pass below fills the clusters
            let n = f.lights.len().min(MAX_LIGHTS);
            self.lights_binned = f.lights_clustered && n > 0;
            let mut lights: Vec<LightGpu> = f.lights[..n].to_vec();
            // Shadows of local lights (local_shadows.rs): rays where this frame traces, else shadow maps for the
            // nearest few, whose faces to draw this frame are planned here (and drawn after the sun's cascades)
            let want = f.globals.lshadow[0] > 0.5 && n > 0;
            let rays_ok = self.rt.is_some() && f.globals.rt[0] > 0.5 && vc_on;
            let mode = if !want {
                0
            } else if rays_ok {
                if f.globals.lshadow[1] > 0.0 { 1 } else { 0 }
            } else if f.globals.lshadow[2] > 0.0 && self.lshadow_tex.is_some() {
                2
            } else {
                0
            };
            if mode == 2 {
                let casters: Vec<crate::local_shadows::Caster> = (0..n_ents)
                    .map(|i| {
                        let e = &f.entities[i];
                        let m = &e.gpu.model;
                        crate::local_shadows::Caster { center: Vec3::new(m[3][0], m[3][1], m[3][2]), radius: f.entity_bounds[i].radius }
                    })
                    .collect();
                let key = |i: usize| {
                    let e = &f.entities[i];
                    let rot: [[i32; 3]; 3] = std::array::from_fn(|c| std::array::from_fn(|r| (e.gpu.model[c][r] * 1000.0).round() as i32));
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&(e.mesh.first_index, e.mesh.base_vertex, e.mesh.index_count, rot), &mut h);
                    std::hash::Hasher::finish(&h)
                };
                let faces = self.lshadow.plan(&mut lights, &f.cull_planes[0], f.globals.lshadow[2] as usize, cam, &casters, key);
                for face in faces {
                    let l = &lights[face.light];
                    let lp = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]);
                    let seen: Vec<bool> = casters.iter().map(|c| c.center.distance(lp) - c.radius.min(1e6) < l.pos_range[3] && crate::local_shadows::sphere_in(&face.planes, c.center, c.radius)).collect();
                    let pu = PassU { view_proj: face.view_proj.to_cols_array_2d(), params: [1, 1, 0, 1], _pad: [0; 44] };
                    q.write_buffer(&self.pass_buf, (PASS_LOCAL + face.layer as u64) * PASS_STRIDE, bytemuck::bytes_of(&pu));
                    ls_faces.push((face, seen));
                }
            } else {
                self.lshadow.reset();
            }
            self.stats.local_shadows = crate::local_shadows::Stats { mode: ["off", "rays", "maps"][mode], maps: lights.iter().filter(|l| l.shadow[0] >= 0.0).count() as u32, faces: ls_faces.len() as u32 };
            // (its fourth number is the engine's: how much of the night's light the eye misses)
            let ls = [mode as f32, f.globals.lshadow[1], f.globals.lshadow[2]];
            q.write_buffer(&self.globals_buf, std::mem::offset_of!(Globals, lshadow) as u64, bytemuck::cast_slice(&ls));
            let h = crate::lights::LIGHTS_HEADER;
            // (what the rooms' headers point at follows the lights, out of reach of every loop over them)
            let rd = &f.room_data[..f.room_data.len().min(MAX_LIGHTS - n)];
            let first = h + n * std::mem::size_of::<LightGpu>();
            let mut data = vec![0u8; first + std::mem::size_of_val(rd)];
            data[..16].copy_from_slice(bytemuck::cast_slice(&[n as u32, self.lights_binned as u32, 0, f.rooms_lit as u32]));
            data[16..h].copy_from_slice(bytemuck::cast_slice(&f.globals.view_proj));
            data[h..first].copy_from_slice(bytemuck::cast_slice(&lights));
            data[first..].copy_from_slice(bytemuck::cast_slice(rd));
            q.write_buffer(&self.lights_buf, 0, &data);
        }
        self.perf.cpu("re lights", part.ms());
        let n_parts = f.particles.len().min(MAX_PARTICLES);
        if n_parts > 0 {
            q.write_buffer(&self.particle_buf, 0, bytemuck::cast_slice(&f.particles[f.particles.len() - n_parts..]));
        }
        let n_glyphs = f.glyphs.len().min(MAX_GLYPHS);
        if n_glyphs > 0 {
            q.write_buffer(&self.glyph_buf, 0, bytemuck::cast_slice(&f.glyphs[..n_glyphs]));
        }
        let srgb = if self.out_format.is_srgb() && hdr_now.is_none() { 1.0f32 } else { 0.0 };
        let mv = f.minimap.map(|m| m.3).unwrap_or([0.0, 0.0, 1.0, 0.0]);
        let hu = hdr_now.unwrap_or([0.0; 4]);
        q.write_buffer(&self.text_screen_buf, 0, bytemuck::cast_slice(&[self.width as f32, self.height as f32, 1.0 / self.width as f32, 1.0 / self.height as f32, srgb, hu[0], hu[2], 0.0, mv[0], mv[1], mv[2], mv[3]]));
        if let Some((ver, n, px, _)) = f.minimap {
            let n = n.min(MINIMAP_TEX);
            if ver != self.minimap_ver && px.len() >= (n * n) as usize {
                self.minimap_ver = ver;
                q.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &self.minimap_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(&px[..(n * n) as usize]),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: Some(n) },
                    wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
                );
            }
        }

        let n_side = ((2.0 * f.grass_radius / 0.42) as u32).min(600);
        let n_tufts = (n_side * n_side).min(self.tuft_cap);
        // The tufts are stored against the anchor, not the camera, and a lattice cell keeps its place in the buffer
        // for as long as the grid covers it: a frame works out the cells the camera's last step brought in and one
        // row in eight of the rest. All of them when something they read has changed (and every frame with `ground_cache` off).
        if n_tufts > 0 && f.planets.len() as u64 == PLANETS_SIZE {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&(Self::bake_state(f.planets), self.vc_gen.get(), self.vc_stamps.get(), f.shaped, n_tufts), &mut hs);
            let g = &f.globals;
            std::hash::Hash::hash(&g.world_key(), &mut hs);
            for v in [g.misc[1], g.style[0]] {
                std::hash::Hash::hash(&v.to_bits(), &mut hs);
            }
            // the lattice's node (its `info` and the cell the camera is in) and origin cell, see Engine::build_frame
            let at = 8 * 272 + 96 * 64;
            let int = |o: usize| i32::from_le_bytes(f.planets[at + o..at + o + 4].try_into().unwrap());
            let morph = |o: usize| f32::from_bits(int(o) as u32) as i32;
            std::hash::Hash::hash(&(int(44), int(76)), &mut hs);
            let cell = [int(64) + morph(24), int(68) + morph(28)];
            let key = std::hash::Hasher::finish(&hs) | 1;
            let held = key == self.grass_key && !f.reanchored && f.cull.ground_cache;
            self.grass_age = (self.grass_age + 1) % 8;
            let due = grass_due(held.then_some(self.grass_cell), cell, n_side as i32, self.grass_age);
            (self.grass_key, self.grass_cell) = (key, cell);
            let (reach, far_n) = grass_far(f.grass_radius);
            let cell = cell.map(|c| c >> 2);
            let far_due = grass_due(if held { self.grass_far_cell } else { None }, cell, far_n, self.grass_age);
            self.grass_far_cell = Some(cell);
            q.write_buffer(&self.tuft_far_buf, 0, bytemuck::cast_slice(&[far_due, far_n, reach.to_bits() as i32, 0]));
            let args: Vec<u32> = GRASS_DRAWS.iter().flat_map(|d| [d.1, 0, 0, 0]).collect();
            q.write_buffer(&self.grass_args, 0, bytemuck::cast_slice(&args));
            q.write_buffer(&self.planets_buf, at as u64 + 72, &due.to_le_bytes());
        }
        let herd = f.planets.len() as u64 == PLANETS_SIZE && {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&(Self::bake_state(f.planets), self.vc_gen.get(), self.vc_stamps.get(), f.shaped), &mut hs);
            let key = std::hash::Hasher::finish(&hs) | 1;
            let at = [f.globals.cam_pos[0], f.globals.cam_pos[2]];
            let went = (at[0] - self.herd_key.1[0]).hypot(at[1] - self.herd_key.1[1]);
            let due = key != self.herd_key.0 || f.reanchored || went > HERD_STEP;
            if due {
                self.herd_key = (key, at);
            }
            due
        };
        let mut draws = 0u32;
        part = crate::perf::Stopwatch::new();
        // every pass's entity draws, in one buffer
        let mut runs = EntRuns::default();
        let ents = &f.entities[..n_ents];
        let (mut run_shadow, mut run_main, mut run_fade, mut run_glass, mut run_road) = ([EntRun::default(); 4], EntRun::default(), EntRun::default(), EntRun::default(), EntRun::default());
        let mut run_local = vec![];
        if n_ents > 0 {
            for c in 0..4 {
                if f.cull.views[c + 1].active {
                    run_shadow[c] = runs.add(ents, &ents_seen[c + 1], 0..n_ents);
                }
            }
            run_main = runs.add(ents, &ents_seen[0], 0..n_solid);
            runs.near_first(run_main, &f.entities, &f.entity_bounds);
            run_fade = runs.add(ents, &ents_seen[0], n_solid..n_ents);
            if glass_on {
                run_glass = runs.add(ents, &glass_seen, 0..n_ents);
                run_road = runs.add(ents, &on_road, 0..n_ents);
            }
            run_local = ls_faces.iter().map(|(_, seen)| runs.add(ents, seen, 0..n_ents)).collect();
        }
        if !runs.args.is_empty() {
            let need = runs.args.len() as u64 * 20;
            if self.ent_args_buf.size() < need {
                self.ent_args_buf = buf(&self.device, "entity draws", need.next_power_of_two(), wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST);
            }
            q.write_buffer(&self.ent_args_buf, 0, bytemuck::cast_slice(&runs.args));
        }

        self.perf.cpu("re ent runs", part.ms());
        part = crate::perf::Stopwatch::new();
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        // animated entities: their new poses into the entity vertex buffer, before anything draws it
        self.skin.dispatch(&self.device, &self.queue, &mut enc, &self.ent_arena.vbuf, self.ent_arena.grows as u64);
        // skinned characters cast ray-traced shadows in their new pose: their BLASes are rebuilt below
        // (Rt::prepare), after this dispatch and before the TLAS build, in this same encoder
        if let Some(rt) = self.rt.as_mut() {
            for &(fi, bv) in &self.skin.last_ranges {
                rt.entity_vertices_changed(fi, bv);
            }
        }
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("compute"), timestamp_writes: None });
            if self.lights_binned {
                self.perf.gpu_mark_cp(&mut cpass, "light clusters");
                cpass.set_pipeline(&self.p_light_clusters);
                cpass.set_bind_group(0, &self.bg_light_clusters, &[]);
                cpass.dispatch_workgroups((crate::lights::CLUSTER_X * crate::lights::CLUSTER_Y) as u32, 1, 1);
            }
            self.perf.gpu_mark_cp(&mut cpass, "sky bake");
            cpass.set_pipeline(&self.p_skybake);
            cpass.set_bind_group(0, &self.bg_skybake, &[]);
            cpass.set_bind_group(1, &self.bg_sky_out, &[]);
            cpass.dispatch_workgroups(SKY_W / 8, SKY_H / 8, 1);
            self.perf.gpu_mark_cp(&mut cpass, "sky env");
            self.skyatmo.bake(&mut cpass, &self.bg_shadow);
            if self.cloud.resolution() > 0 {
                self.perf.gpu_mark_cp(&mut cpass, "cloud shadow");
                self.cloud.bake(&mut cpass, &self.bg_skybake);
            }
            self.perf.gpu_mark_cp(&mut cpass, "sky clouds");
            self.sky_clouds.march(&mut cpass, &self.bg_shadow, &self.hiz.bg_cull);

            self.perf.gpu_mark_cp(&mut cpass, "cull");
            // clusters first: tiles that survive get one thread per instance
            cpass.set_pipeline(&self.p_cull_tiles);
            cpass.set_bind_group(0, &self.bg_shadow, &[]);
            cpass.set_bind_group(1, &self.bg_tiles, &[]);
            cpass.set_bind_group(2, &self.hiz.bg_cull, &[]);
            cpass.dispatch_workgroups(self.total_slots.div_ceil(64), 1, 1);
            cpass.set_pipeline(&self.p_finalize_tiles);
            cpass.dispatch_workgroups(1, 1, 1);
            cpass.set_pipeline(&self.p_cull);
            cpass.set_bind_group(1, &self.bg_cull, &[]);
            cpass.dispatch_workgroups_indirect(&self.tile_dispatch_buf, 0);
            cpass.set_pipeline(&self.p_finalize);
            cpass.dispatch_workgroups((NUM_SLOTS as u32).div_ceil(64), 1, 1);

            // entity clusters: culled against each list's view, the survivors' triangles into the index buffer
            if let Some(ml) = self.meshlet.as_ref().filter(|m| m.on.iter().any(|&o| o)) {
                self.perf.gpu_mark_cp(&mut cpass, "meshlet cull");
                ml.dispatch(&mut cpass, &self.hiz.bg_cull);
            }
            self.perf.gpu_mark_cp(&mut cpass, "grass prep");
            if n_tufts > 0 {
                cpass.set_pipeline(self.p_grass_prep[f.shaped as usize].get());
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(3, &self.bg_grass_w, &[]);
                cpass.dispatch_workgroups(n_tufts.div_ceil(64).min(65535), n_tufts.div_ceil(64 * 65535).max(1), 1);
                let far = (grass_far(f.grass_radius).1.pow(2) as u32).div_ceil(64);
                cpass.set_pipeline(self.p_grass_prep_far[f.shaped as usize].get());
                cpass.set_bind_group(3, &self.bg_grass_far_w, &[]);
                cpass.dispatch_workgroups(far, 1, 1);
                cpass.set_bind_group(3, &self.bg_gather, &[]);
                cpass.set_pipeline(&self.p_gather[0]);
                cpass.dispatch_workgroups(n_tufts.div_ceil(64).min(65535), n_tufts.div_ceil(64 * 65535).max(1), 1);
                cpass.set_pipeline(&self.p_gather[1]);
                cpass.dispatch_workgroups(far, 1, 1);
            }
            if herd {
                cpass.set_pipeline(self.p_herd_ground[f.shaped as usize].get());
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(3, &self.bg_herd_w, &[]);
                cpass.dispatch_workgroups((HERD_N * HERD_N).div_ceil(64) as u32, 1, 1);
            }
            // (ground agent) the shape multipliers of the terrain nodes that are new this frame (counted with "grass prep")
            if let (false, Some(bg)) = (bake.is_empty(), &self.bg_shape_bake) {
                cpass.set_pipeline(&self.p_shape_bake);
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(1, bg, &[]);
                cpass.dispatch_workgroups((bake.len() * crate::shape::BAKE_ROW * crate::shape::BAKE_ROW).div_ceil(64) as u32, 1, 1);
            }
            // (vegetation) the gullies of the near nodes that are new this frame (counted with "grass prep" too)
            if !gbake.is_empty() {
                cpass.set_pipeline(&self.p_gully_bake);
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(1, &self.bg_gully_bake, &[]);
                cpass.dispatch_workgroups((gbake.len() * GULLY_TEXELS).div_ceil(64) as u32, 1, 1);
            }
            // the ground cache: the vertices of the nodes that are new or that the camera has moved against
            self.perf.gpu_mark_cp(&mut cpass, "ground bake");
            if !vc_jobs.is_empty() {
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(2, &self.bg_vbake, &[]);
                for kind in 0..self.p_vbake.len() {
                    if vc_kinds & (1 << kind) != 0 {
                        cpass.set_pipeline(self.p_vbake[kind][f.shaped as usize].get());
                        cpass.dispatch_workgroups((vc_jobs.len() * VC_VERTS).div_ceil(64) as u32, 1, 1);
                    }
                }
            }
            // and the water's bed under the water nodes that are new or that the camera has moved against
            if !wc_jobs.is_empty() {
                cpass.set_bind_group(0, &self.bg_shadow, &[]);
                cpass.set_bind_group(2, &self.bg_wbake, &[]);
                for kind in 0..2 {
                    if wc_kinds & (1 << kind) != 0 {
                        cpass.set_pipeline(self.p_wbake[kind][f.shaped as usize].get());
                        cpass.dispatch_workgroups((wc_jobs.len() * VC_VERTS).div_ceil(64) as u32, 1, 1);
                    }
                }
            }
        }
        // ray tracing: build what changed, lay out the instances, and tell the shaders where the structure is
        let mut denoise_run = false;
        if let Some(mut rt_own) = self.rt.take() {
            let t_rt = crate::perf::Stopwatch::new();
            let on = f.globals.rt[0] > 0.5 && vc_on;
            let terrain: Vec<crate::raytrace::TerrainInst> = if on {
                rt_nodes
                    .iter()
                    .filter(|(_, n)| Vec3::from(n.center_rel).length() < crate::raytrace::TERRAIN_REACH)
                    .map(|(slot, n)| {
                        let b = ((n.info >> 4) & 7) as usize;
                        let fl = |o: usize| f32::from_le_bytes(f.planets[o..o + 4].try_into().unwrap());
                        let at = b * 272;
                        let col = |k: usize| Vec3::new(fl(at + 16 * k), fl(at + 16 * k + 4), fl(at + 16 * k + 8));
                        crate::raytrace::TerrainInst { slot: *slot, body: b as u32, center_rel: Vec3::from(n.center_rel), rot: glam::Mat3::from_cols(col(1), col(2), col(3)) }
                    })
                    .collect()
            } else {
                vec![]
            };
            let baked: std::collections::HashSet<u32> = vc_jobs.iter().map(|j| j[0]).collect();
            // Entities in the TLAS: those that cast a cascade shadow (big enough on screen and in their cascade, see
            // ent_draw::select) or stand within the plants' reach, the largest on screen first and at most
            // RT_ENTITY_BUDGET, so a dense city cannot crowd the plants and terrain out of the TLAS.
            let ents: Vec<crate::raytrace::EntInst> = if on {
                let reach = f.globals.rt[1];
                let n = f.entities.len().min(f.entity_bounds.len());
                let near: Vec<usize> = (0..n).filter(|&i| f.entity_bounds[i].shadow != 0 || Vec3::new(f.entities[i].gpu.model[3][0], f.entities[i].gpu.model[3][1], f.entities[i].gpu.model[3][2]).length() - f.entity_bounds[i].radius.min(1e6) < reach).collect();
                let cand: Vec<crate::ent_draw::EntBound> = near.iter().map(|&i| f.entity_bounds[i]).collect();
                crate::ent_draw::largest_first(&cand, crate::raytrace::RT_ENTITY_BUDGET)
                    .into_iter()
                    .map(|k| {
                        let e = &f.entities[near[k]];
                        crate::raytrace::EntInst { first_index: e.mesh.first_index, index_count: e.mesh.index_count, base_vertex: e.mesh.base_vertex, model: Mat4::from_cols_array_2d(&e.gpu.model), color: [e.gpu.color[0], e.gpu.color[1], e.gpu.color[2], e.gpu.params[0]] }
                    })
                    .collect()
            } else {
                vec![]
            };
            if f.rebase.is_some() {
                rt_own.rebase();
            }
            let bufs = crate::raytrace::RtBuffers { veg_vb: &self.veg_vbuf, ground: &self.vc_buf, grid_ib: &self.grid_ibuf, ent_vb: &self.ent_arena.vbuf, ent_vertices: &self.ent_arena.cpu_vertices, ent_indices: &self.ent_arena.cpu_indices };
            let t_prep = crate::perf::Stopwatch::new();
            rt_own.prepare(&self.device, &mut enc, cam, f.tile_xf, if on { f.globals.rt[1] } else { 0.0 }, &terrain, &baked, &ents, bufs);
            // (a TLAS made again at another size: the bind groups that hold it, before anything traced is recorded)
            if rt_own.take_regroup() {
                self.rt = Some(rt_own);
                let [s, k, m0, m1, p, g0, g1, d, t] = self.globals_groups();
                (self.bg_shadow, self.bg_skybake, self.bg_main, self.bg_post, self.bg_glass, self.bg_denoise, self.bg_trace) = (s, k, [m0, m1], p, [g0, g1], d, t);
                rt_own = self.rt.take().expect("rt");
            }
            let rt = &mut rt_own;
            self.perf.cpu("rt prepare", t_prep.ms());
            self.perf.cpu("rt blas setup", rt.cpu_ms[0]);
            self.perf.cpu("rt instances", rt.cpu_ms[1]);
            self.perf.cpu("rt build record", rt.cpu_ms[2]);
            let off = rt.offset(cam);
            // global illumination: refresh a share of the light probes, then hand the result to the shaders
            let gi_on = on && f.globals.gi[0] > 0.5;
            let gi_n = (f.globals.gi[3] as u32).clamp(64, crate::raytrace::GI_PROBES);
            let first = rt.gi_frame(&mut enc, gi_on, gi_n);
            let g = [
                [if on && f.globals.misc[2] > 0.0 { 1.0 } else { 0.0 }, f.globals.rt[1], f.globals.rt[2], f.globals.rt[3]],
                [off.x, off.y, off.z, std::env::var("AUTBOT_GI_DEBUG").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0)],
                [if gi_on { 1.0 } else { 0.0 }, f.globals.gi[1], f.globals.gi[2], first as f32],
            ];
            q.write_buffer(&self.globals_buf, std::mem::offset_of!(Globals, rt) as u64, bytemuck::cast_slice(&g));
            // the shadow denoiser (denoise.rs): runs after the main pass when the sun is traced; the main pass reads
            // what it made last frame
            denoise_run = on && f.globals.misc[2] > 0.0 && f.globals.denoise[2] > 0.5 && self.denoise.is_some();
            let read = denoise_run && valid && self.denoise.as_ref().is_some_and(|d| d.ready);
            let dn = [if read { 1.0f32 } else { 0.0 }, f.globals.denoise[1], if denoise_run { 1.0 } else { 0.0 }, 0.0];
            q.write_buffer(&self.globals_buf, std::mem::offset_of!(Globals, denoise) as u64, bytemuck::cast_slice(&dn));
            if gi_on && let (Some(p), Some(bg)) = (self.p_gi.as_ref(), self.bg_gi.as_ref()) {
                self.perf.gpu_mark(&mut enc, "gi probes");
                {
                    let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("gi probes"), timestamp_writes: None });
                    cpass.set_pipeline(p.get());
                    cpass.set_bind_group(0, &self.bg_trace, &[]);
                    cpass.set_bind_group(2, bg, &[]);
                    cpass.dispatch_workgroups(gi_n, 1, 1);
                }
                enc.copy_buffer_to_buffer(&rt.gi_out, 0, &rt.gi_probes, 0, None);
            }
            self.stats.rt = rt.stats;
            self.stats.rt_available = true;
            self.perf.cpu("rt total", t_rt.ms());
            self.rt = Some(rt_own);
        }
        self.perf.cpu("re compute, rt", part.ms());
        part = crate::perf::Stopwatch::new();
        // shadow cascades
        for c in 0..4 {
            if !f.cull.views[c + 1].active {
                continue; // throttled cascade: last render is reused
            }
            self.perf.gpu_mark(&mut enc, ["shadow 0", "shadow 1", "shadow 2", "shadow 3"][c]);
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_layers[c],
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bg_shadow, &[]);
            pass.set_bind_group(1, &self.bg_pass, &[((c + 1) as u64 * PASS_STRIDE) as u32]);
            let first_cnode = (f.shadow_node_first[c] as usize).min(n_snodes);
            let n_cnodes = (f.shadow_node_counts[c] as usize).min(n_snodes - first_cnode);
            if n_cnodes > 0 && vc_on {
                // from the kept vertices: one small pipeline for every node
                pass.set_bind_group(2, &self.bg_terrain_shadow_vc, &[]);
                pass.set_index_buffer(self.grid_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_pipeline(self.p_terrain_shadow_vc.get());
                pass.draw_indexed(0..self.grid_index_count, 0, first_cnode as u32..(first_cnode + n_cnodes) as u32);
                draws += 1;
            } else if n_cnodes > 0 {
                // (ground agent) without the volcano code when no node of the cascade is near one (see Terrain::variant)
                // (vegetation: and without the river deltas' code when none is near one either, see Terrain::variant)
                // (ground agent: the nodes that need the full pipeline come first in each cascade, drawn with it, see above)
                let nf = shadow_full[c].min(n_cnodes);
                let nk = shadow_karst[c].min(nf);
                pass.set_bind_group(2, &self.bg_terrain_shadow, &[]);
                pass.set_index_buffer(self.grid_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                if nk > 0 {
                    pass.set_pipeline(self.p_terrain_shadow_karst[f.shaped as usize].get());
                    pass.draw_indexed(0..self.grid_index_count, 0, first_cnode as u32..(first_cnode + nk) as u32);
                    draws += 1;
                }
                if nf > nk {
                    pass.set_pipeline(self.p_terrain_shadow[0][f.shaped as usize].get());
                    pass.draw_indexed(0..self.grid_index_count, 0, (first_cnode + nk) as u32..(first_cnode + nf) as u32);
                    draws += 1;
                }
                if nf < n_cnodes {
                    let cn = &shadow_sorted[first_cnode + nf..first_cnode + n_cnodes];
                    let novolc = if cn.iter().all(|n| matches!(crate::terrain::Terrain::variant(n), 1..=3)) { 1 } else { 2 };
                    pass.set_pipeline(self.p_terrain_shadow[novolc][f.shaped as usize].get());
                    pass.draw_indexed(0..self.grid_index_count, 0, (first_cnode + nf) as u32..(first_cnode + n_cnodes) as u32);
                    draws += 1;
                }
            }
            pass.set_bind_group(2, &self.bg_veg, &[]);
            pass.set_bind_group(3, &self.bg_vegtex, &[]);
            pass.set_vertex_buffer(0, self.veg_vbuf.slice(..));
            pass.set_index_buffer(self.veg_ibuf.slice(..), wgpu::IndexFormat::Uint32);
            // opaque meshes first, without a fragment shader; cut-out foliage after
            for (part, p) in [&self.p_veg_shadow_opaque, &self.p_veg_shadow].into_iter().enumerate() {
                let (first, n) = self.veg_draws.runs[c + 1][part];
                pass.set_pipeline(p);
                draw_args(&mut pass, &self.veg_draws_buf, first, n);
                draws += n;
            }
            if n_ents > 0 {
                pass.set_pipeline(&self.p_ent_shadow);
                pass.set_bind_group(2, &self.bg_ent, &[]);
                pass.set_vertex_buffer(0, self.ent_arena.vbuf.slice(..));
                pass.set_index_buffer(self.ent_arena.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                let r = run_shadow[c];
                draw_args(&mut pass, &self.ent_args_buf, r.first, r.draws);
                draws += r.draws;
                ent_stats.draws_shadow += r.draws;
                ent_stats.drawn_shadow[c] = r.drawn;
                ent_stats.triangles_shadow[c] = r.tris;
                if let Some(ml) = self.meshlet.as_ref().filter(|m| c < 3 && m.on[2 + c]) {
                    pass.set_pipeline(self.p_ent_shadow_cl.get());
                    ml.draw(&mut pass, 2 + c);
                    draws += 1;
                    ent_stats.draws_shadow += 1;
                }
            }
        }
        // the local lights' shadow map faces planned above (local_shadows.rs): the near ground and the entities in reach
        if let (false, Some(tex)) = (ls_faces.is_empty(), self.lshadow_tex.as_ref()) {
            self.perf.gpu_mark(&mut enc, "local shadows");
            let first_cnode = (f.shadow_node_first[0] as usize).min(n_snodes);
            let n_cnodes = (f.shadow_node_counts[0] as usize).min(n_snodes - first_cnode);
            for (i, (face, _)) in ls_faces.iter().enumerate() {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("local light shadow"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &tex.2[face.layer as usize],
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &self.bg_shadow, &[]);
                pass.set_bind_group(1, &self.bg_pass, &[((PASS_LOCAL + face.layer as u64) * PASS_STRIDE) as u32]);
                // (the ground from the ground cache only: the cascade's nearest nodes)
                if face.ground && vc_on && n_cnodes > 0 {
                    pass.set_bind_group(2, &self.bg_terrain_shadow_vc, &[]);
                    pass.set_index_buffer(self.grid_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    pass.set_pipeline(self.p_terrain_local_shadow.get());
                    pass.draw_indexed(0..self.grid_index_count, 0, first_cnode as u32..(first_cnode + n_cnodes) as u32);
                    draws += 1;
                }
                if let Some(r) = run_local.get(i).filter(|r| r.draws > 0) {
                    pass.set_pipeline(&self.p_ent_local_shadow);
                    pass.set_bind_group(2, &self.bg_ent, &[]);
                    pass.set_vertex_buffer(0, self.ent_arena.vbuf.slice(..));
                    pass.set_index_buffer(self.ent_arena.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    draw_args(&mut pass, &self.ent_args_buf, r.first, r.draws);
                    draws += r.draws;
                }
            }
        }
        // sky occlusion map: the far cascade's vegetation lists, drawn from straight above
        if sky_redraw {
            self.perf.gpu_mark(&mut enc, "canopy map");
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sky occlusion"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.sky_map_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bg_shadow, &[]);
            pass.set_bind_group(1, &self.bg_pass, &[(5 * PASS_STRIDE) as u32]);
            pass.set_pipeline(&self.p_veg_shadow);
            pass.set_bind_group(2, &self.bg_veg, &[]);
            pass.set_bind_group(3, &self.bg_vegtex, &[]);
            pass.set_vertex_buffer(0, self.veg_vbuf.slice(..));
            pass.set_index_buffer(self.veg_ibuf.slice(..), wgpu::IndexFormat::Uint32);
            let [(first, n0), (_, n1)] = self.veg_draws.runs[4];
            draw_args(&mut pass, &self.veg_draws_buf, first, n0 + n1);
            draws += n0 + n1;
        }
        // (the frame is recorded in four pieces, which finish_parts turns into commands side by side)
        let mut parts = vec![std::mem::replace(&mut enc, self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame main") }))];
        // main pass
        self.perf.gpu_mark(&mut enc, "main begin");
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.postfx.hdr(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.postfx.depth(),
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // read the feedback written last frame
            pass.set_bind_group(0, &self.bg_main[1 - self.postfx.parity()], &[]);
            pass.set_bind_group(1, &self.bg_pass, &[0]);
            // vegetation first (big occluders)
            self.perf.gpu_mark_rp(&mut pass, if f.cull.prepass_lods > 0 { "veg near depth" } else { "vegetation" });
            pass.set_bind_group(3, &self.bg_vegtex, &[]);
            pass.set_bind_group(2, &self.bg_veg, &[]);
            pass.set_vertex_buffer(0, self.veg_vbuf.slice(..));
            pass.set_index_buffer(self.veg_ibuf.slice(..), wgpu::IndexFormat::Uint32);
            // The nearest LODs cover most of the screen in many overlapping layers: lay down
            // their depth first, then shade each pixel once (depth-equal). Farther LODs are
            // drawn normally afterwards and are rejected early behind the near ones.
            let pre = f.cull.prepass_lods as usize;
            for stage in 0..3 {
                if stage < 2 && pre == 0 {
                    continue;
                }
                if stage == 1 {
                    self.perf.gpu_mark_rp(&mut pass, "veg near colour");
                } else if stage == 2 {
                    self.perf.gpu_mark_rp(&mut pass, "veg far");
                }
                pass.set_pipeline([&self.p_veg_pre, &self.p_veg_equal, &self.p_veg][stage]);
                let (first, n) = self.veg_draws.runs[0][(stage == 2) as usize];
                draw_args(&mut pass, &self.veg_draws_buf, first, n);
                draws += n;
            }
            self.perf.gpu_mark_rp(&mut pass, "entities");
            if n_ents > 0 {
                pass.set_pipeline(&self.p_ent);
                pass.set_bind_group(2, &self.bg_ent, &[]);
                if let Some(p) = self.pbr.as_ref() {
                    pass.set_bind_group(3, &p.bg, &[]);
                }
                pass.set_vertex_buffer(0, self.ent_arena.vbuf.slice(..));
                pass.set_index_buffer(self.ent_arena.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                draw_args(&mut pass, &self.ent_args_buf, run_main.first, run_main.draws);
                let mut dc = 0;
                if let Some(ml) = self.meshlet.as_ref().filter(|m| m.on[0]) {
                    pass.set_pipeline(self.p_ent_cl.get());
                    ml.draw(&mut pass, 0);
                    dc += 1;
                }
                if n_solid < n_ents {
                    pass.set_pipeline(&self.p_ent_fade);
                    pass.set_bind_group(2, &self.bg_ent, &[]);
                    draw_args(&mut pass, &self.ent_args_buf, run_fade.first, run_fade.draws);
                    if let Some(ml) = self.meshlet.as_ref().filter(|m| m.on[1]) {
                        pass.set_pipeline(self.p_ent_fade_cl.get());
                        ml.draw(&mut pass, 1);
                        dc += 1;
                    }
                }
                let d = run_main.draws + run_fade.draws + dc;
                draws += d;
                (ent_stats.draws, ent_stats.drawn, ent_stats.triangles) = (d, run_main.drawn + run_fade.drawn, run_main.tris + run_fade.tris);
            }
            // Near grass before the ground it stands on: a pixel of ground is the dearest there is, and in a meadow most of
            // them lie behind blades. The far sward comes after it, as hills hide much of that.
            self.perf.gpu_mark_rp(&mut pass, "grass");
            if n_tufts > 0 {
                pass.set_bind_group(2, &self.bg_grass_r, &[]);
                for (k, p) in self.p_grass.iter().enumerate().filter(|(k, _)| *k != GRASS_FAR) {
                    pass.set_pipeline(p);
                    pass.draw_indirect(&self.grass_args, k as u64 * 16);
                }
            }
            self.perf.gpu_mark_rp(&mut pass, "terrain");
            if n_nodes > 0 {
                pass.set_bind_group(2, if vc_on { &self.bg_terrain_vc } else { &self.bg_terrain }, &[]);
                pass.set_bind_group(3, &self.bg_groundtex, &[]);
                pass.set_index_buffer(self.grid_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                let mut bound = usize::MAX;
                for &(v, first, count) in &terrain_runs {
                    if v != bound {
                        let p = (if vc_on { &self.p_terrain_vc[v][f.shaped as usize] } else if v == 0 { &self.p_terrain[f.shaped as usize | (self.lowpoly as usize) << 1] } else if v == 7 { &self.p_terrain_karst[f.shaped as usize] } else { &self.p_terrain_lean[v - 1][f.shaped as usize] }).get();
                        pass.set_pipeline(p);
                        bound = v;
                    }
                    pass.draw_indexed(0..self.grid_index_count, 0, first..first + count);
                    draws += 1;
                }
            }
            self.perf.gpu_mark_rp(&mut pass, "far grass");
            if n_tufts > 0 {
                pass.set_bind_group(2, &self.bg_grass_r, &[]);
                pass.set_pipeline(&self.p_grass[GRASS_FAR]);
                pass.draw_indirect(&self.grass_args, GRASS_FAR as u64 * 16);
            }
            self.perf.gpu_mark_rp(&mut pass, "sky");
            pass.set_pipeline(&self.p_sky);
            pass.set_bind_group(2, &self.sky_clouds.bg_read, &[]);
            pass.draw(0..3, 0..1);
            self.perf.gpu_mark_rp(&mut pass, "water");
            if n_wnodes > 0 {
                pass.set_bind_group(2, if wc_on { &self.bg_water_vc } else { &self.bg_water }, &[]);
                pass.set_index_buffer(self.grid_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                // (the full pipeline's nodes first, then the lean one's: see group_water. Both passes of a node must
                // come from the same pipeline, for the colour pass draws at depth-equal.)
                let sh = f.shaped as usize;
                let n_full = n_wfull.min(n_wnodes as u32);
                let wp = &self.p_water_vc;
                let passes = if wc_on { [(wp[0][sh].get(), wp[2][sh].get()), (wp[1][sh].get(), wp[3][sh].get())] } else { [(self.p_water_pre[sh].get(), self.p_water_pre_lean[sh].get()), (self.p_water[sh].get(), self.p_water_lean[sh].get())] };
                for (full, lean) in passes {
                    if n_full > 0 {
                        pass.set_pipeline(full);
                        pass.draw_indexed(0..self.grid_index_count, 0, 0..n_full);
                    }
                    if n_full < n_wnodes as u32 {
                        pass.set_pipeline(lean);
                        pass.draw_indexed(0..self.grid_index_count, 0, n_full..n_wnodes as u32);
                    }
                }
            }
            self.perf.gpu_mark_rp(&mut pass, "glare");
            if f.lights.len() > 0 {
                pass.set_pipeline(&self.p_glare);
                pass.set_bind_group(2, &self.bg_particles, &[]);
                pass.draw(0..6, 0..f.lights.len().min(MAX_LIGHTS) as u32);
                draws += 1;
            }
            draws += 5;
            self.perf.gpu_mark_rp(&mut pass, "main end");
        }
        parts.push(std::mem::replace(&mut enc, self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame glass") })));
        // depth pyramid for next frame's occlusion culling, from the opaque scene: before the glass pass, whose
        // see-through panes write depth but hide nothing (built after it, the pyramid culled what stands behind a
        // window, and the next frame's glass showed the sky in its place)
        if f.cull.occlusion {
            self.perf.gpu_mark(&mut enc, "hi-z");
            self.hiz.build(&mut enc, f.main_vp, Vec3::from_slice(&f.globals.cam_pos[..3]), 0.1);
        } else {
            self.hiz.invalidate();
        }
        // denoise the ray-traced sun shadows for the next frame's shading (denoise.rs)
        if let Some(d) = self.denoise.as_mut() {
            if denoise_run {
                self.perf.gpu_mark(&mut enc, "rt denoise");
                d.run(&mut enc, &self.bg_denoise);
            } else {
                d.skip();
            }
        }
        // the glass pass: see-through glass over a copy of the opaque scene
        if glass_on {
            self.perf.gpu_mark(&mut enc, "glass");
            // First the shade cards and what lies on the road, then the copy the glass is drawn over: a pane shows the copy,
            // and what is missing in it is missing behind the pane.
            for (road, run) in [(true, &run_road), (false, &run_glass)] {
                if !road {
                    self.postfx.copy_scene(&mut enc);
                }
                if run.draws == 0 {
                    continue;
                }
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if road { "on the road" } else { "glass" }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: self.postfx.hdr(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: self.postfx.depth(),
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &self.bg_glass[1 - self.postfx.parity()], &[]);
                pass.set_bind_group(1, &self.bg_pass, &[0]);
                pass.set_pipeline(if road { &self.p_ent_on_road } else { &self.p_ent_glass });
                pass.set_bind_group(2, &self.bg_ent, &[]);
                if let Some(p) = self.pbr.as_ref() {
                    pass.set_bind_group(3, &p.bg, &[]);
                }
                pass.set_vertex_buffer(0, self.ent_arena.vbuf.slice(..));
                pass.set_index_buffer(self.ent_arena.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                draw_args(&mut pass, &self.ent_args_buf, run.first, run.draws);
            }
            draws += run_glass.draws + run_road.draws;
        }
        // post
        parts.push(std::mem::replace(&mut enc, self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame post") })));
        self.perf.gpu_mark(&mut enc, "post");
        self.postfx.run_pre(&mut enc, &self.bg_post);
        // Smoke, sparks, rain and snow, after the mist: that is laid over the picture by the depth of the solid scene,
        // so smoke drawn before it wore the mist of the hills behind it, with a line where it crossed the skyline.
        if n_parts > 0 || self.precip.counts.any() {
            self.perf.gpu_mark(&mut enc, "particles");
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("particles"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.postfx.hdr(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.postfx.depth(),
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bg_main[1 - self.postfx.parity()], &[]);
            pass.set_bind_group(1, &self.bg_pass, &[0]);
            if n_parts > 0 {
                pass.set_pipeline(&self.p_particle);
                pass.set_bind_group(2, &self.bg_particles, &[]);
                pass.draw(0..6, 0..n_parts as u32);
                draws += 1;
            }
            self.perf.gpu_mark_rp(&mut pass, "rain and snow");
            draws += self.precip.draw(&mut pass);
            self.perf.gpu_mark_rp(&mut pass, "particles end");
        }
        self.perf.gpu_mark(&mut enc, "resolve");
        // the temporal resolve: DLSS where it is the upscaler (its command buffer goes in the same submit, right
        // after everything recorded so far), else the TAA / TAAU pass
        let mut before: Vec<wgpu::CommandBuffer> = vec![];
        let mut resolved = false;
        let movers = if valid { f.movers } else { &[] };
        self.motion.upload(&self.queue, movers);
        if self.upscaler_active == "dlss"
            && let Some(d) = self.dlss.as_mut() {
                self.postfx.run_motion(&mut enc, &self.bg_post);
                draw_movers(&self.postfx, &self.motion, &self.ent_arena, &self.bg_post, &mut enc, movers, true);
                let size = self.postfx.size();
                let jp = crate::dlss::jitter_pixels(j, size);
                match d.render(&mut enc, self.postfx.hdr(), self.postfx.depth(), self.postfx.motion(), self.postfx.history_target(), size, jp, !valid) {
                    Ok(cb) => {
                        let first = std::mem::replace(&mut enc, self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame after dlss") }));
                        parts.push(first);
                        before = finish_parts(std::mem::take(&mut parts), &mut self.perf);
                        before.push(cb);
                        resolved = true;
                    }
                    Err(e) => {
                        log::warn!("DLSS failed ({e}); the temporal upscaler stands in");
                        self.upscaler_active = "taau";
                        self.dlss_size = None;
                        self.pending_resize = true;
                    }
                }
            }
        if !resolved && taa {
            draw_movers(&self.postfx, &self.motion, &self.ent_arena, &self.bg_post, &mut enc, movers, false);
        }
        self.postfx.run_post(&mut enc, &self.bg_post, !resolved);
        // tonemap to the output, then HUD text
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.postfx.draw_final(&mut pass, &self.bg_post, hdr_now.is_some());
            if n_glyphs > 0 {
                pass.set_pipeline(match (&self.hdr, hdr_now) {
                    (Some(h), Some(_)) => &h.p_text,
                    _ => &self.p_text,
                });
                pass.set_bind_group(0, &self.bg_text, &[]);
                pass.draw(0..6, 0..n_glyphs as u32);
            }
        }
        self.perf.gpu_end(&mut enc);
        self.args_peek.copy(&mut enc, &self.args_buf, (0..NUM_VIEWS).fold(0, |m, v| m | ((f.cull.views[v].active as u32) << v)));
        if let Some(ml) = self.meshlet.as_mut() {
            ml.copy_counts(&mut enc);
        }
        self.perf.cpu("re passes", part.ms());
        let tf = crate::perf::Stopwatch::new();
        parts.push(enc);
        before.extend(finish_parts(parts, &mut self.perf));
        self.perf.cpu("render finish", tf.ms());
        let ts = crate::perf::Stopwatch::new();
        self.queue.submit(before);
        self.perf.cpu("render submit", ts.ms());
        self.postfx.end_frame();
        if std::mem::take(&mut self.pending_resize) {
            self.resize(self.width, self.height);
        }
        self.perf.gpu_after_submit(&self.device);
        self.args_peek.after_submit();
        if let Some(ml) = self.meshlet.as_mut() {
            ml.after_submit();
            ent_stats.meshlets = ml.stats;
        }
        self.update_draw_stats();
        self.stats.terrain_nodes = n_nodes as u32;
        self.stats.terrain_levels = [0; 28];
        self.stats.terrain_pipelines = [0; 8];
        for n in &f.nodes[..n_nodes] {
            self.stats.terrain_levels[((n.info >> 8) & 31).min(27) as usize] += 1;
            self.stats.terrain_pipelines[crate::terrain::Terrain::variant(n)] += 1;
            self.stats.terrain_pipelines[7] += (n.info & 0x4000 != 0) as u32;
        }
        self.stats.shadow_nodes = f.shadow_node_counts;
        self.stats.draw_calls = draws;
        self.stats.entities = ent_stats;
    }

    /// Turn the read-back indirect arguments into instance / triangle counts.
    fn update_draw_stats(&mut self) {
        let args = &self.args_peek.latest;
        if args.len() < NUM_SLOTS * 5 {
            return;
        }
        let st = &mut self.stats;
        st.tree_lod_instances = [0; 4];
        for v in 0..NUM_VIEWS {
            // a throttled cascade keeps the numbers of its last render
            if self.args_peek.latest_tag & (1 << v) == 0 {
                continue;
            }
            st.veg_instances[v] = 0;
            st.veg_triangles[v] = 0;
            for a in 0..MAX_ARCH {
                for l in 0..4 {
                    let slot = (v * MAX_ARCH + a) * 4 + l;
                    let n = args[slot * 5 + 1];
                    st.veg_instances[v] += n;
                    st.veg_triangles[v] += n as u64 * (args[slot * 5] / 3) as u64;
                    if v == 0 && a < self.arch_dist.len() && self.arch_dist[a] <= 0.0 {
                        st.tree_lod_instances[l] += n;
                    }
                }
            }
        }
    }

    /// Render into an offscreen texture and read it back as RGBA8.
    pub fn render_to_image(&mut self, f: &FrameData) -> image::RgbaImage {
        let (w, h) = (self.width, self.height);
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.out_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        // Converge the temporal passes on a still frame.
        self.force_adapt = 0.4;
        self.smoothed = 0;
        if let Some(rt) = self.rt.as_mut() {
            rt.whole = true;
        }
        self.render(f, &view);
        // (from the second time on nothing has moved since the last one. Told again and again that a car has just driven
        // a metre, the smoothing looks for it a metre away each time and the car comes out ragged)
        let still = f.once_more();
        for _ in 1..self.capture_frames {
            self.render(&still, &view);
        }
        self.force_adapt = 0.0;
        if let Some(rt) = self.rt.as_mut() {
            rt.whole = false;
        }
        self.read_texture(&tex)
    }

    /// Ray tracing: how many times the plants were laid again and the main TLAS built since start (bench).
    pub fn rt_counts(&self) -> Option<(u64, u64)> {
        self.rt.as_ref().map(|r| (r.plant_lays, r.main_builds))
    }

    pub fn read_texture(&self, tex: &wgpu::Texture) -> image::RgbaImage {
        let (w, h) = (tex.width(), tex.height());
        let bpr = (w * 4).div_ceil(256) * 256;
        let rb = buf(&self.device, "readback", (bpr * h) as u64, wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &rb, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit(Some(enc.finish()));
        let slice = rb.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("map readback");
        let bgra = matches!(self.out_format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            let row = &data[(y * bpr) as usize..(y * bpr + w * 4) as usize];
            for x in 0..w {
                let p = &row[(x * 4) as usize..(x * 4 + 4) as usize];
                let px = if bgra { [p[2], p[1], p[0], 255] } else { [p[0], p[1], p[2], 255] };
                img.put_pixel(x, y, image::Rgba(px));
            }
        }
        drop(data);
        rb.unmap();
        img
    }
}

/// Extract 6 normalised planes (Gribb-Hartmann, wgpu [0,1] depth).
pub fn frustum_planes(m: &Mat4, skip_near: bool, skip_far: bool) -> [Vec4; 6] {
    let r0 = m.row(0);
    let r1 = m.row(1);
    let r2 = m.row(2);
    let r3 = m.row(3);
    let mut p = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
    if skip_near {
        p[4] = Vec4::new(0.0, 0.0, 0.0, 1.0);
    }
    if skip_far {
        p[5] = Vec4::new(0.0, 0.0, 0.0, 1.0);
    }
    for pl in p.iter_mut() {
        let l = pl.truncate().length();
        if l > 1e-6 {
            *pl /= l;
        } else {
            *pl = Vec4::new(0.0, 0.0, 0.0, 1.0);
        }
    }
    p
}

/// Draws HUD glyphs (and a minimap image) with the real HUD shader on a headless GPU, over a
/// background picture, into an sRGB target like the game window. For previews in tests.
#[cfg(test)]
pub fn hud_preview(bg: &image::RgbaImage, glyphs: &[Glyph], minimap: Option<(u32, &[u32])>, view: [f32; 4]) -> image::RgbaImage {
    let _gpu = crate::robust::gpu_test();
    let instance = crate::robust::gpu_instance();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).expect("adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: None,
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .expect("device");
    let (w, h) = bg.dimensions();
    let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = device.create_texture_with_data(
        &queue,
        &wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: fmt, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] },
        wgpu::util::TextureDataOrder::LayerMajor,
        bg.as_raw(),
    );
    let atlas = Renderer::font_atlas(&device, &queue);
    let mm = device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: MINIMAP_TEX, height: MINIMAP_TEX, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
    if let Some((n, px)) = minimap {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &mm, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(&px[..(n * n) as usize]),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: Some(n) },
            wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        );
    }
    let gb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(glyphs), usage: wgpu::BufferUsages::STORAGE });
    let sb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&[w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32, 1.0, 0.0, 0.0, 0.0, view[0], view[1], view[2], view[3]]), usage: wgpu::BufferUsages::UNIFORM });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
    let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("text"), source: wgpu::ShaderSource::Wgsl(crate::hdr::with_hdr(include_str!("../shaders/text.wgsl")).into()) });
    let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState { module: &m, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: fmt, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
        multiview_mask: None,
        cache: None,
    });
    let mv = mm.create_view(&Default::default());
    let bg_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipe.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&atlas) },
            wgpu::BindGroupEntry { binding: 1, resource: gb.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: sb.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&mv) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
        ],
    });
    let view = target.create_view(&Default::default());
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipe);
        pass.set_bind_group(0, &bg_group, &[]);
        pass.draw(0..6, 0..glyphs.len() as u32);
    }
    let bpr = (w * 4).div_ceil(256) * 256;
    let rb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &rb, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit(Some(enc.finish()));
    let slice = rb.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = slice.get_mapped_range().expect("map");
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let o = (y * bpr + x * 4) as usize;
            img.put_pixel(x, y, image::Rgba([data[o], data[o + 1], data[o + 2], 255]));
        }
    }
    img
}

/// A screenshot is done seconds after the engine starts, while the thread that makes the pipelines for later is
/// still inside the graphics driver. A process that exits under it crashes there (exit code 139 after `autbot
/// shot`, the picture already saved). The renderer waits for that thread: it is told to stop and finishes the one
/// pipeline it is making.
impl Drop for Renderer {
    fn drop(&mut self) {
        self.warm_stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.makers.stop();
        for h in self.warm_threads.borrow_mut().drain(..) {
            let _ = h.join();
        }
        if let Some(c) = &self.pipe_cache {
            c.save();
        }
    }
}

#[cfg(test)]
mod kept_ground_tests {
    use super::*;

    /// Walking at the edge of a town changes how built up the place is in every frame: the ground must stay kept.
    #[test]
    fn a_walk_out_of_town_keeps_the_ground() {
        let mut g: Globals = Zeroable::zeroed();
        g.world = [320000.0, 40.0, 3.0, 1.0];
        let key = g.world_key();
        g.world[3] = 0.9974;
        assert_eq!(g.world_key(), key);
        for i in 0..3 {
            let mut h = g;
            h.world[i] += 1.0;
            assert_ne!(h.world_key(), key);
        }
    }
}

#[cfg(test)]
mod scare_tests {
    use super::*;

    /// The record keeps where the player was near, however old, and drops what is both old and far behind.
    #[test]
    fn every_plant_list_is_drawn_once_in_its_pass() {
        // three kinds: opaque + cut-out levels, cut-out only, and one with a level that has no list
        let cutout = vec![vec![false, true, true, true], vec![true], vec![false, true]];
        let mut args = vec![0u32; NUM_SLOTS * 5];
        let mut live = vec![];
        for v in 0..NUM_VIEWS {
            for (a, c) in cutout.iter().enumerate() {
                for l in 0..c.len() {
                    if !(v > 0 && a == 2 && l == 1) {
                        let slot = (v * MAX_ARCH + a) * 4 + l;
                        args[slot * 5] = 3;
                        live.push(slot as u32);
                    }
                }
            }
        }
        let d = VegDraws::new(&args, &cutout, 2);
        assert_eq!(d.order.len(), NUM_SLOTS);
        let mut drawn: Vec<u32> = d.order.iter().copied().filter(|&s| s != u32::MAX).collect();
        // the camera: near levels first (each level of every kind together), then the others
        let of = |v: usize, p: usize| d.order[d.runs[v][p].0 as usize..][..d.runs[v][p].1 as usize].to_vec();
        assert_eq!(of(0, 0), vec![0, 4, 8, 1, 9]);
        assert_eq!(of(0, 1), vec![2, 3]);
        // a cascade: opaque, then cut-out
        let c1 = (MAX_ARCH * 4) as u32;
        assert_eq!(of(1, 0), vec![c1, c1 + 8]);
        assert_eq!(of(1, 1), vec![c1 + 4, c1 + 1, c1 + 2, c1 + 3]);
        drawn.sort();
        assert_eq!(drawn, live);
    }

    #[test]
    fn entity_runs_skip_the_unseen_and_split_by_mesh() {
        let mesh = |first_index| MeshRange { first_index, index_count: 6, base_vertex: 7, radius: 1.0 };
        let e = |m| EntityDraw { mesh: mesh(m), gpu: EntGpu::zeroed() };
        let ents = [e(0), e(0), e(0), e(12), e(12)];
        let mut runs = EntRuns::default();
        let a = runs.add(&ents, &[true, false, true, true, true], 0..5);
        assert_eq!((a.first, a.draws, a.drawn, a.tris), (0, 3, 4, 8));
        assert_eq!(runs.args, vec![[6, 1, 0, 7, 0], [6, 1, 0, 7, 2], [6, 2, 12, 7, 3]]);
        let b = runs.add(&ents, &[true; 5], 0..3);
        assert_eq!((b.first, b.draws, b.drawn), (3, 1, 3));
    }

    #[test]
    fn the_path_keeps_near_places_and_forgets_far_old_ones() {
        let mut path: Vec<(Vec3, f32)> = (0..10).map(|k| (Vec3::new(k as f32 * 10.0, 0.0, 0.0), k as f32)).collect();
        // standing still at the end of it, long after: all within reach, all kept
        trim_scare(&mut path, Vec3::new(90.0, 0.0, 0.0), 1000.0);
        assert_eq!(path.len(), 10);
        // walked on 200 m: the old places now behind by more than SCARE_NEAR go
        trim_scare(&mut path, Vec3::new(290.0, 0.0, 0.0), 1000.0);
        assert!(path.iter().all(|(p, _)| p.x >= 290.0 - SCARE_NEAR), "{path:?}");
        // never over its size
        let mut long: Vec<(Vec3, f32)> = (0..200).map(|k| (Vec3::X * k as f32, k as f32)).collect();
        trim_scare(&mut long, Vec3::ZERO, 200.0);
        assert_eq!(long.len(), SCARE_PATH);
        assert_eq!(long.last().unwrap().1, 199.0);
    }

    /// The uniform holds the places oldest first, the player's place now after them, then the bounding sphere.
    #[test]
    fn the_uniform_lists_the_path_then_now_then_a_sphere() {
        let mut out = [[0.0; 4]; SCARE_POINTS];
        let cam = Vec3::new(5.0, 1.0, 0.0);
        fill_scare(&mut out, &[(Vec3::ZERO, 10.0), (Vec3::new(10.0, 0.0, 0.0), 12.0)], Some(cam), cam, 15.0);
        assert_eq!(out[0], [-5.0, -1.0, 0.0, 5.0]);
        assert_eq!(out[1], [5.0, -1.0, 0.0, 3.0]);
        assert_eq!(out[2], [0.0, 0.0, 0.0, 0.0]);
        assert!(out[3][3] > 1e5);
        let ball = out[SCARE_POINTS - 1];
        assert!((ball[3] - 5.0).abs() < 0.2, "{ball:?}");
        // flying: no place now, and nothing at all is a sphere of radius -1
        fill_scare(&mut out, &[], None, cam, 15.0);
        assert!(out[0][3] > 1e5);
        assert_eq!(out[SCARE_POINTS - 1][3], -1.0);
    }
}

#[cfg(test)]
mod grass_tests {
    /// The arithmetic of `tuft_cell` and `prep` in grass.wgsl, over a walk with steps, jumps and negative cells: every
    /// slot holds the cell it should on every frame, and only a small part of the grid is worked out in a step.
    #[test]
    fn a_step_works_out_the_cells_it_brings_in() {
        let n = 40i32;
        let mut held = vec![[i32::MIN; 2]; (n * n) as usize];
        let (mut last, mut at) = (None, [-7, 3]);
        for (f, step) in [[0, 0], [1, 0], [0, -1], [3, 2], [-9, 4], [39, 0], [40, 0], [-5000, 9], [0, 0], [1, 1]].into_iter().enumerate() {
            at = [at[0] + step[0], at[1] + step[1]];
            let due = super::grass_due(last, at, n, f as u32);
            last = Some(at);
            let low = [at[0] - n / 2, at[1] - n / 2];
            let old = [low[0] - ((due & 0xffff) - 32768), low[1] - (((due >> 16) & 0xfff) - 2048)];
            let mut work = 0;
            for ii in 0..n * n {
                let slot = [ii % n, ii / n];
                let c = [0, 1].map(|k| low[k] + (slot[k] - low[k]).rem_euclid(n));
                let kept = due != 0 && (0..2).all(|k| c[k] >= old[k] && c[k] < old[k] + n) && slot[1] & 7 != (due >> 28) & 7;
                if !kept {
                    held[ii as usize] = c;
                    work += 1;
                }
                assert_eq!(held[ii as usize], c, "frame {f} slot {ii}");
            }
            if step[0].abs() + step[1].abs() <= 1 && f > 0 {
                assert!(work <= n * n / 8 + n, "frame {f}: {work} cells for one step");
            }
        }
        let src = include_str!("../shaders/grass.wgsl");
        assert!(src.contains("(due & 0xffff) - 32768, ((due >> 16u) & 0xfff) - 2048") && src.contains("(due >> 28u) & 7"));
    }
}

#[cfg(test)]
mod module_source_tests {
    use crate::raytrace::Code;

    /// The scene modules' full texts, as Renderer::new builds them, with and without ray tracing.
    fn sources(rt: Code) -> Vec<(String, String)> {
        let mut out = vec![];
        let postfx = crate::hdr::with_hdr(include_str!("../shaders/postfx.wgsl"));
        for (name, src) in [
            ("terrain", include_str!("../shaders/terrain.wgsl")),
            ("veg", include_str!("../shaders/veg.wgsl")),
            ("grass", include_str!("../shaders/grass.wgsl")),
            ("water", include_str!("../shaders/water.wgsl")),
            ("entity", super::ENTITY_WGSL),
            ("sky", include_str!("../shaders/sky.wgsl")),
            ("postfx", postfx.as_str()),
            ("cloud_shadow", include_str!("../shaders/cloud_shadow.wgsl")),
            ("particle", include_str!("../shaders/particle.wgsl")),
            ("precip", include_str!("../shaders/precip.wgsl")),
            ("denoise", include_str!("../shaders/denoise.wgsl")),
            ("cull", include_str!("../shaders/cull.wgsl")),
        ] {
            out.push((name.to_string(), super::module_source(src, true, rt)));
        }
        for (name, src) in [("terrain", include_str!("../shaders/terrain.wgsl")), ("water", include_str!("../shaders/water.wgsl"))] {
            for bits in 0..16u32 {
                let b = |i: u32| bits >> i & 1 != 0;
                out.push((format!("{name} planet {bits:04b}"), super::module_planet_source(src, b(0), b(1), b(2), b(3), rt)));
            }
        }
        out
    }

    /// Building every module's text twice gives the same text: nothing in it changes from one run to the next (a
    /// time, a hash map's order, a size), which would make every driver compile every pipeline again at each start.
    #[test]
    fn module_sources_are_the_same_every_time() {
        for rt in [Code::Off, Code::Rays, Code::Hits] {
            let (a, b) = (sources(rt), sources(rt));
            assert_eq!(a.len(), b.len());
            for ((na, sa), (_, sb)) in a.iter().zip(&b) {
                assert!(sa == sb, "{na} (rt {rt:?}): the source differs between two builds");
            }
        }
    }

    /// The SPIR-V naga makes of them is the same twice as well (wgpu hands the driver naga's output: what its cache
    /// is keyed on). Prints a fingerprint per module, to compare across two runs of the test.
    #[test]
    fn module_spirv_is_the_same_every_time() {
        use wgpu::naga;
        let spv = |src: &str| -> Vec<u32> {
            let m = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).expect("valid");
            let (m, info) = naga::back::pipeline_constants::process_overrides(&m, &info, None, &Default::default()).expect("overrides");
            naga::back::spv::write_vec(&m, &info, &naga::back::spv::Options::default(), None).expect("spir-v")
        };
        for (name, src) in sources(Code::Hits).into_iter().filter(|(n, _)| ["terrain", "water", "entity", "postfx"].contains(&n.as_str()) || n.ends_with("0111")) {
            let (a, b) = (spv(&src), spv(&src));
            assert!(a == b, "{name}: SPIR-V differs between two compiles");
            let h = a.iter().fold(0xcbf29ce484222325u64, |h, w| (h ^ *w as u64).wrapping_mul(0x100000001b3));
            println!("spirv {name}: {} words, {h:016x}", a.len());
        }
    }
}
