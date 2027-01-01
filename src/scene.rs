//! Scene entities, primitive meshes, glTF import and Rhai scripting.

use crate::treegen::{Mesh, MAT_SOLID};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Entity {
    pub id: u32,
    pub name: String,
    /// Primitive name (cube, sphere, cylinder, cone, plane, capsule) or a glTF path.
    pub mesh: String,
    pub position: [f32; 3],
    /// Euler rotation in degrees (yaw around Y, pitch around X, roll around Z).
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub color: [f32; 3],
    pub emissive: f32,
    /// If true, the entity's Y is placed on the terrain surface (+ position[1] as offset).
    pub snap_to_ground: bool,
    /// Rhai source; may define `fn update(dt)` and `fn init()`. `this` is the entity id.
    pub script: String,
    pub tags: Vec<String>,
    /// Arbitrary agent-defined data (health, dialogue, quest state...).
    pub data: serde_json::Value,
    pub collider: bool,
    /// Name of the body the entity is on ("" = the home planet). `position` is in that body's local site frame.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// Simulated as a rigid body: it falls, lands, bounces, slides, floats or sinks (see physics.rs).
    /// Static entities (the default) cost nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub dynamic: bool,
    /// Name from the materials table (wood, stone, iron...): gives density, bounce and friction.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// kg/m^3; 0 = from the material.
    #[serde(skip_serializing_if = "is_zero")]
    pub density: f32,
    /// kg; 0 = density times the volume of the shape.
    #[serde(skip_serializing_if = "is_zero")]
    pub mass: f32,
    /// m/s in the site frame (dynamic entities).
    #[serde(skip_serializing_if = "is_zero3")]
    pub velocity: [f32; 3],
    /// 0 to 1; default from the material.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restitution: Option<f32>,
    /// sliding friction coefficient; default from the material.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friction: Option<f32>,
    /// A dynamic entity that never tips over (crates on a ship, characters): it slides but does not tumble.
    #[serde(skip_serializing_if = "is_false")]
    pub upright: bool,
    /// Clip of a glTF model to play ("" = none: the model stands in its rest pose). See anim.rs.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub animation: String,
    /// Playback speed of the clip (1 = as authored, negative plays backwards).
    #[serde(skip_serializing_if = "is_one")]
    pub animation_speed: f32,
    /// Play the clip once and hold its last pose (event animation_finished) instead of looping.
    #[serde(skip_serializing_if = "is_false")]
    pub animation_once: bool,
    /// Animation graph driving the glTF model instead of `animation`: a graph object, or the name of
    /// one made with define_anim_graph (replaced by the graph itself when first used). See animgraph.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub anim_graph: serde_json::Value,
    /// Parameter values of the animation graph ({name: number | bool}).
    #[serde(skip_serializing_if = "serde_json::Map::is_empty")]
    pub anim_params: serde_json::Map<String, serde_json::Value>,
    /// Inverse kinematics plants the feet of a humanoid model on the ground under them (ik.rs).
    #[serde(skip_serializing_if = "is_false")]
    pub foot_ik: bool,
    /// Play the clips of another glTF model, retargeted onto this one by humanoid bone map (retarget.rs).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub animation_source: String,
    /// A lamp, torch or other light carried by the entity (see lights.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<crate::lights::EntityLight>,
    /// World streaming (see world/mod.rs): None = by the default policy (static entities and resting dynamic ones
    /// without a script are unloaded with their cell when the camera is far away), false = always live,
    /// true = streams even with a script or while moving.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    /// What happens to it over game days (damaged -> boarded -> repaired, towed, swept up, grown): a state, when
    /// it was entered and the rules, evaluated as a pure function of time (see world/lifecycle.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Box<crate::world::lifecycle::Lifecycle>>,
    /// The building (name or id) whose interior this is part of: world streaming keeps it in the interior layer
    /// (layer 1 cells), live only within `interior_radius` of the camera (see world/mod.rs).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub interior: String,
    /// Not drawn this frame (runtime only, never saved): the architect's distance tiers swap far buildings for
    /// merged block proxies and open a building's shell when the player walks in.
    #[serde(skip)]
    pub hidden: bool,
    /// Not drawn this frame, though its light shines (runtime only): lamps of rooms seen from the street, where a shell
    /// smaller than the rooms would leave them hanging in the open.
    #[serde(skip)]
    pub unseen: bool,
    /// Id of the parent entity (0 = none). Position, rotation and scale stay world values; the child keeps its
    /// offset from the parent and follows it (see sceneedit/xform.rs).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub parent: u32,
}

fn is_zero_u32(x: &u32) -> bool {
    *x == 0
}

fn is_one(x: &f32) -> bool {
    *x == 1.0
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}
fn is_zero3(v: &[f32; 3]) -> bool {
    *v == [0.0; 3]
}

impl Default for Entity {
    fn default() -> Self {
        Entity {
            id: 0,
            name: String::new(),
            mesh: "cube".into(),
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            color: [0.8, 0.8, 0.8],
            emissive: 0.0,
            snap_to_ground: false,
            script: String::new(),
            tags: vec![],
            data: serde_json::Value::Null,
            collider: true,
            body: String::new(),
            dynamic: false,
            material: String::new(),
            density: 0.0,
            mass: 0.0,
            velocity: [0.0; 3],
            restitution: None,
            friction: None,
            upright: false,
            animation: String::new(),
            animation_speed: 1.0,
            animation_once: false,
            anim_graph: serde_json::Value::Null,
            anim_params: serde_json::Map::new(),
            foot_ik: false,
            animation_source: String::new(),
            light: None,
            stream: None,
            lifecycle: None,
            interior: String::new(),
            hidden: false, unseen: false,
            parent: 0,
        }
    }
}

impl Entity {
    pub fn rotation_quat(&self) -> Quat {
        let r = self.rotation;
        Quat::from_euler(EulerRot::YXZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
    }

    /// The shading of the entity's plain materials, from its data (entity.wgsl Ent.shade): `"shading"` is "skin",
    /// "hair" (or "fur"), "cloth" (or "sheen", "velvet"), "clearcoat" (or "car_paint"), "metal" (or "chrome": a bare metal of the entity's
    /// colour, polished by the strength) or "iridescent" (or "pearl", "chameleon"); `"shading_strength"`
    /// scales it (default 1); `"dirt"` 0..1 lays dirt over the entity. Materials of a glTF model with a shading
    /// model of their own keep theirs.
    pub fn shade(&self) -> [f32; 4] {
        let Some(d) = self.data.as_object() else { return [0.0, 0.0, 1.0, 0.0] };
        let model = match d.get("shading").and_then(|v| v.as_str()).map(|s| s.to_ascii_lowercase()) {
            Some(s) => match s.as_str() {
                "skin" => 1.0,
                "hair" | "fur" => 2.0,
                "cloth" | "sheen" | "velvet" | "fabric" => 3.0,
                "clearcoat" | "clear_coat" | "car_paint" | "carpaint" => 4.0,
                "metal" | "chrome" => 5.0,
                "iridescent" | "pearl" | "chameleon" => 6.0,
                _ => 0.0,
            },
            None => 0.0,
        };
        let num = |k: &str, def: f64, hi: f64| d.get(k).and_then(|v| v.as_f64()).filter(|x| x.is_finite()).map_or(def, |x| x.clamp(0.0, hi)) as f32;
        let detail = d.get("character_detail").map_or(0.0, crate::charstudio::pack_detail);
        [model, num("dirt", 0.0, 1.0), num("shading_strength", 1.0, 4.0), detail]
    }

    /// `Ent.color` alpha (entity.wgsl): 1 where fallen snow lies on it as on anything else, towards 2 the less of it stays:
    /// somebody who walks about shakes it off.
    pub fn snow_off(&self) -> f32 {
        if self.mesh.starts_with("characters/") || !self.animation.is_empty() || !self.anim_graph.is_null() { 1.85 } else { 1.0 }
    }

    /// The ground beside a building (`data.foot`, made by architect::draw `foot_line`; 0: not known). Read by
    /// entity.wgsl `over_ground`, exact in an f32.
    pub fn foot(&self) -> f32 {
        self.data.as_object().and_then(|d| d.get("foot")?.as_u64()).map_or(0.0, |x| x.min((1 << 24) - 1) as f32)
    }

    /// A generated person's own colours of clothes and hair on a body that others wear too (`data.dye`, made by
    /// charstudio::dye; 0: the model's own). Read by entity.wgsl `redye`, exact in an f32.
    pub fn dye(&self) -> f32 {
        self.data.as_object().and_then(|d| d.get("dye")?.as_u64()).map_or(0.0, |x| x.min((1 << 20) - 1) as f32)
    }
}

fn solid(mesh: &mut Mesh, p: Vec3, n: Vec3) -> u32 {
    mesh.vert(p, n, Vec3::ONE, 0.0, [0.0, 0.0], MAT_SOLID, 1.0)
}

pub fn cube() -> Mesh {
    let mut m = Mesh::default();
    let dirs = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
    for n in dirs {
        let u = if n.y.abs() > 0.5 { Vec3::X } else { Vec3::Y };
        let v = n.cross(u);
        let c = n * 0.5;
        let a = solid(&mut m, c - u * 0.5 - v * 0.5, n);
        let b = solid(&mut m, c + u * 0.5 - v * 0.5, n);
        let cc = solid(&mut m, c + u * 0.5 + v * 0.5, n);
        let d = solid(&mut m, c - u * 0.5 + v * 0.5, n);
        m.quad(a, b, cc, d);
    }
    fix_winding(&mut m);
    m
}

pub fn sphere(seg: u32, rings: u32) -> Mesh {
    let mut m = Mesh::default();
    for r in 0..=rings {
        let phi = r as f32 / rings as f32 * std::f32::consts::PI;
        for s in 0..=seg {
            let th = s as f32 / seg as f32 * std::f32::consts::TAU;
            let n = Vec3::new(phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin());
            solid(&mut m, n * 0.5, n);
        }
    }
    for r in 0..rings {
        for s in 0..seg {
            let a = r * (seg + 1) + s;
            let b = a + seg + 1;
            m.quad(a, b, b + 1, a + 1);
        }
    }
    fix_winding(&mut m);
    m
}

pub fn cylinder(seg: u32, cone: bool) -> Mesh {
    let mut m = Mesh::default();
    let top_r = if cone { 0.0 } else { 0.5 };
    for s in 0..seg {
        let a0 = s as f32 / seg as f32 * std::f32::consts::TAU;
        let a1 = (s + 1) as f32 / seg as f32 * std::f32::consts::TAU;
        let d0 = Vec3::new(a0.cos(), 0.0, a0.sin());
        let d1 = Vec3::new(a1.cos(), 0.0, a1.sin());
        let slope = if cone { 0.5 } else { 0.0 };
        let n0 = (d0 + Vec3::Y * slope).normalize();
        let n1 = (d1 + Vec3::Y * slope).normalize();
        let i0 = solid(&mut m, d0 * 0.5 - Vec3::Y * 0.5, n0);
        let i1 = solid(&mut m, d1 * 0.5 - Vec3::Y * 0.5, n1);
        let i2 = solid(&mut m, d1 * top_r + Vec3::Y * 0.5, n1);
        let i3 = solid(&mut m, d0 * top_r + Vec3::Y * 0.5, n0);
        m.quad(i0, i3, i2, i1);
        let c = solid(&mut m, -Vec3::Y * 0.5, -Vec3::Y);
        let b0 = solid(&mut m, d0 * 0.5 - Vec3::Y * 0.5, -Vec3::Y);
        let b1 = solid(&mut m, d1 * 0.5 - Vec3::Y * 0.5, -Vec3::Y);
        m.tri(c, b0, b1);
        if !cone {
            let c = solid(&mut m, Vec3::Y * 0.5, Vec3::Y);
            let t0 = solid(&mut m, d0 * 0.5 + Vec3::Y * 0.5, Vec3::Y);
            let t1 = solid(&mut m, d1 * 0.5 + Vec3::Y * 0.5, Vec3::Y);
            m.tri(c, t1, t0);
        }
    }
    fix_winding(&mut m);
    m
}

pub fn plane() -> Mesh {
    let mut m = Mesh::default();
    let a = solid(&mut m, Vec3::new(-0.5, 0.0, -0.5), Vec3::Y);
    let b = solid(&mut m, Vec3::new(0.5, 0.0, -0.5), Vec3::Y);
    let c = solid(&mut m, Vec3::new(0.5, 0.0, 0.5), Vec3::Y);
    let d = solid(&mut m, Vec3::new(-0.5, 0.0, 0.5), Vec3::Y);
    m.quad(a, b, c, d);
    fix_winding(&mut m);
    m
}

/// Make every triangle wind counter-clockwise when seen from its normal side.
pub fn fix_winding(m: &mut Mesh) {
    for t in m.indices.chunks_mut(3) {
        let p = |i: u32| Vec3::from(m.vertices[i as usize].pos);
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let face = (b - a).cross(c - a);
        let nv = m.vertices[t[0] as usize].normal;
        let n = Vec3::new((nv & 0xff) as u8 as i8 as f32, ((nv >> 8) & 0xff) as u8 as i8 as f32, ((nv >> 16) & 0xff) as u8 as i8 as f32);
        if face.dot(n) < 0.0 {
            t.swap(1, 2);
        }
    }
}

pub fn primitive_meshes() -> Vec<(&'static str, Mesh)> {
    vec![("cube", cube()), ("sphere", sphere(48, 32)), ("cylinder", cylinder(36, false)), ("cone", cylinder(36, true)), ("plane", plane())]
}

/// Largest glTF file and mesh the importer accepts.
const MAX_GLTF_BYTES: u64 = 512 * 1024 * 1024;
const MAX_GLTF_VERTICES: usize = 20_000_000;

#[allow(clippy::too_many_arguments)]
fn gltf_node(file: &str, node: gltf::Node, parent: Mat4, buffers: &[gltf::buffer::Data], images: &[gltf::image::Data], mesh: &mut Mesh, depth: u32, skipped: &mut u32) -> anyhow::Result<()> {
    if depth > 64 {
        anyhow::bail!("node hierarchy is deeper than 64 levels");
    }
    let xf = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(m) = node.mesh() {
        for prim in m.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                *skipped += 1;
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = positions.collect();
            if mesh.vertices.len() + positions.len() > MAX_GLTF_VERTICES {
                anyhow::bail!("mesh has more than {MAX_GLTF_VERTICES} vertices");
            }
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|n| n.collect());
            let cols = vertex_colors(&prim, buffers, images, positions.len());
            let pbr = gltf_pbr(file, &prim, buffers, images);
            let open = vertex_occlusion(&prim, buffers, positions.len());
            let start = mesh.vertices.len() as u32;
            let count = positions.len() as u32;
            // read the indices first and check them: an index past the end would read
            // other meshes' vertices on the GPU
            let indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..count).collect(),
            };
            if indices.iter().any(|i| *i >= count) || !indices.len().is_multiple_of(3) {
                *skipped += 1;
                continue;
            }
            let normal_xf = xf.inverse().transpose();
            for (i, p) in positions.iter().enumerate() {
                let wp = xf.transform_point3(Vec3::from(*p));
                if !wp.is_finite() {
                    anyhow::bail!("mesh has non-finite vertex positions");
                }
                // accessors may be shorter than the position list in a broken file
                let n = normals.as_ref().and_then(|n| n.get(i)).copied().unwrap_or([0.0, 1.0, 0.0]);
                let n = normal_xf.transform_vector3(Vec3::from(n)).normalize_or(Vec3::Y);
                match &pbr {
                    Some((mi, uv)) => {
                        let (layer, lod) = crate::pbr::split_index(*mi);
                        mesh.vert_ex(wp, n, cols[i], 0.0, uv.get(i).copied().unwrap_or([0.0, 0.0]), crate::pbr::M_PBR, open.as_ref().map_or(1.0, |o| o[i]), lod, layer);
                    }
                    None => {
                        mesh.vert(wp, n, cols[i], 0.0, [0.0, 0.0], MAT_SOLID, 1.0);
                    }
                }
            }
            mesh.indices.extend(indices.into_iter().map(|i| i + start));
        }
    }
    for child in node.children() {
        gltf_node(file, child, xf, buffers, images, mesh, depth + 1, skipped)?;
    }
    Ok(())
}

/// The textured material of a primitive (pbr.rs) and its first uv set, when the material has any texture and
/// the GPU can draw them; the vertex colours are still baked as the stand-in while the textures stream in.
pub fn gltf_pbr(file: &str, prim: &gltf::Primitive, buffers: &[gltf::buffer::Data], images: &[gltf::image::Data]) -> Option<(u32, Vec<[f32; 2]>)> {
    if !crate::pbr::supported() {
        return None;
    }
    let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
    let mat = prim.material();
    let shading = gltf_shading(&mat);
    let hair = shading.shade & 15 == crate::pbr::SHADE_HAIR;
    // (hair cards are drawn opaque with a dithered cut-out, which TAA smooths, not sorted in the glass pass)
    let blend = mat.alpha_mode() == gltf::material::AlphaMode::Blend && !hair;
    // (without uvs only a see-through material, or one with a shading model of its own, is worth registering)
    let uv: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
        Some(t) => t.into_f32().collect(),
        None if blend || shading.shade != 0 => vec![],
        None => return None,
    };
    let textured = !uv.is_empty();
    let pbr = mat.pbr_metallic_roughness();
    use crate::pbr::Role;
    let mut lib = crate::pbr::lib();
    // a generated person's skin reads the maps every skin shares (entity.wgsl skin_close) from the slots it has no
    // pictures of its own for
    let own = shading.shade == crate::pbr::SHADE_SKIN && mat.extension_value("AUTBOT_skin").is_some();
    let maps: Option<[u32; 4]> = own.then(|| {
        use crate::charstudio::human::{pack, GENERATOR_VERSION};
        pack::SKIN_MAPS.map(|n| {
            lib.texture(&format!("{}{n}", pack::PREFIX), Role::Data, || {
                let key = format!("{n}\0{GENERATOR_VERSION}").into_bytes();
                Some(crate::pbr::Source::Made { key: std::sync::Arc::new(key), make: pack::texture })
            })
        })
    });
    let mut tex = |t: Option<gltf::texture::Texture>, role: crate::pbr::Role| -> u32 {
        let Some(t) = t.filter(|_| textured) else { return crate::pbr::NO_TEX };
        let idx = t.source().index();
        // a picture the program carries: one copy for every file that names it
        if let Some(name) = t.source().name().filter(|n| n.starts_with(crate::charstudio::human::pack::PREFIX)) {
            let short = &name[crate::charstudio::human::pack::PREFIX.len()..];
            return lib.texture(name, role, || {
                let key = format!("{short}\0{}", crate::charstudio::human::GENERATOR_VERSION).into_bytes();
                Some(crate::pbr::Source::Made { key: std::sync::Arc::new(key), make: crate::charstudio::human::pack::texture })
            });
        }
        let Some(img) = images.get(idx) else { return crate::pbr::NO_TEX };
        lib.texture(&format!("{file}#image{idx}"), role, || {
            let (w, h) = (img.width, img.height);
            let n = (w * h) as usize;
            let px: Vec<u8> = match img.format {
                gltf::image::Format::R8G8B8A8 if img.pixels.len() >= n * 4 => img.pixels[..n * 4].to_vec(),
                gltf::image::Format::R8G8B8 if img.pixels.len() >= n * 3 => img.pixels[..n * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
                gltf::image::Format::R8G8 if img.pixels.len() >= n * 2 => img.pixels[..n * 2].chunks_exact(2).flat_map(|c| [c[0], c[1], 0, 255]).collect(),
                gltf::image::Format::R8 if img.pixels.len() >= n => img.pixels[..n].iter().flat_map(|&c| [c, c, c, 255]).collect(),
                _ => return None,
            };
            Some(crate::pbr::Source::Rgba { w, h, px: std::sync::Arc::new(px) })
        })
    };
    // (textures on another uv set than the first are left out)
    let set0 = |c: u32| c == 0;
    let base_t = pbr.base_color_texture().filter(|i| set0(i.tex_coord())).map(|i| i.texture());
    let mr_t = pbr.metallic_roughness_texture().filter(|i| set0(i.tex_coord())).map(|i| i.texture());
    let normal = mat.normal_texture().filter(|i| set0(i.tex_coord()));
    let occ = mat.occlusion_texture().filter(|i| set0(i.tex_coord()));
    let emis_t = mat.emissive_texture().filter(|i| set0(i.tex_coord())).map(|i| i.texture());
    let mut m = crate::pbr::GpuMaterial {
        base: pbr.base_color_factor(),
        emissive: {
            let e = mat.emissive_factor();
            let k = 1.0;
            // (w: the alpha cut-off; -1 a hair material that was BLEND: cut out by a dither of its alpha)
            let cut = match mat.alpha_mode() {
                gltf::material::AlphaMode::Mask => mat.alpha_cutoff().unwrap_or(0.5),
                gltf::material::AlphaMode::Blend if hair => -1.0,
                _ => 0.0,
            };
            [e[0] * k, e[1] * k, e[2] * k, cut]
        },
        pbr: [pbr.metallic_factor(), pbr.roughness_factor(), normal.as_ref().map_or(1.0, |n| n.scale()), occ.as_ref().map_or(1.0, |o| o.strength())],
        tex: [tex(base_t, Role::Color), tex(normal.map(|n| n.texture()), Role::Normal), tex(mr_t, Role::Data), tex(occ.map(|o| o.texture()), Role::Mask)],
        tex2: [tex(emis_t, Role::Color), if blend { crate::pbr::F_BLEND } else { 0 }, crate::pbr::NO_TEX, shading.shade],
        ext: shading.ext,
        layer: shading.layer,
        sheen: shading.sheen,
    };
    if let Some([zones, zones2, pores, lines]) = maps {
        (m.tex[2], m.tex[3], m.tex2[0], m.tex2[2]) = (zones, zones2, pores, lines);
        m.tex2[1] |= crate::pbr::F_SKIN_MAPS;
    }
    let mi = lib.material(&format!("{file}#material{}", mat.index().map_or(-1, |i| i as i64)), m)?;
    Some((mi, uv))
}

/// A glTF material's shading model (pbr.rs SHADE_*, lighting.wgsl): what it is and its parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shading {
    pub shade: u32,
    pub ext: [f32; 4],
    pub layer: [f32; 4],
    pub sheen: [f32; 4],
}

/// The shading model of a glTF material, from its extensions and its name:
/// - skin: KHR_materials_diffuse_transmission (its colour tints the scattering, its factor the strength), or a name
///   with "skin" in it; KHR_materials_volume's attenuation colour then sets how far each colour scatters;
/// - hair: a name with "hair", "fur", "beard", "eyebrow" or "lash" in it, or KHR_materials_anisotropy on a material
///   that is not a metal (brushed metal keeps the standard model), its rotation turning the strand direction;
/// - a clear coat: KHR_materials_clearcoat (factor, roughness), or a name with "car_paint", "carpaint" or
///   "clearcoat" in it;
/// - a sheen: KHR_materials_sheen (colour, roughness), or a name with "velvet", "fabric" or "cloth" in it;
/// - a thin film: KHR_materials_iridescence (factor, greatest thickness) on a material of the standard model.
///
/// (The extensions' textures are not read: their factors hold across the material.)
pub fn gltf_shading(mat: &gltf::Material) -> Shading {
    use crate::pbr::{HAIR_SPEC, SHADE_COAT, SHADE_EYE, SHADE_HAIR, SHADE_SHEEN, SHADE_SKIN, SKIN_SSS};
    let name = mat.name().unwrap_or("").to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|k| name.contains(k));
    let ext = |k: &str| mat.extension_value(k).filter(|v| v.is_object());
    let num = |v: Option<&serde_json::Value>, k: &str, def: f32| v.and_then(|v| v.get(k)).and_then(|x| x.as_f64()).map_or(def, |x| x as f32);
    let rgb = |v: Option<&serde_json::Value>, k: &str, def: [f32; 3]| -> [f32; 3] {
        match v.and_then(|v| v.get(k)).and_then(|x| x.as_array()) {
            Some(a) if a.len() >= 3 => [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(def[i] as f64).clamp(0.0, 1.0) as f32),
            _ => def,
        }
    };
    let mut s = Shading::default();
    let metal = mat.pbr_metallic_roughness().metallic_factor();
    let base = mat.pbr_metallic_roughness().base_color_factor();
    let dt = ext("KHR_materials_diffuse_transmission");
    let aniso = ext("KHR_materials_anisotropy");
    if dt.is_some_and(|_| num(dt, "diffuseTransmissionFactor", 0.0) > 0.0) || has(&["skin"]) {
        s.shade = SHADE_SKIN;
        s.ext = SKIN_SSS;
        if dt.is_some() {
            // the colour light comes through in tints how far each colour scatters (red the furthest)
            let c = rgb(dt, "diffuseTransmissionColorFactor", [1.0; 3]);
            let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
            for i in 0..3 {
                s.ext[i] = (SKIN_SSS[i] * c[i] / mx).max(0.02);
            }
            s.ext[3] = num(dt, "diffuseTransmissionFactor", 1.0).clamp(0.0, 1.0);
        }
        let vol = ext("KHR_materials_volume");
        if vol.is_some_and(|v| v.get("attenuationColor").is_some()) {
            // Beer-Lambert: the colour left after the attenuation distance; a colour that is lost slowly goes further
            let c = rgb(vol, "attenuationColor", [1.0; 3]);
            let len = c.map(|x| -1.0 / x.clamp(0.01, 0.999).ln());
            let mx = len[0].max(len[1]).max(len[2]);
            for i in 0..3 {
                s.ext[i] = (SKIN_SSS[0] * len[i] / mx).max(0.02);
            }
        }
        // a generated person (charstudio skin_traits): skin has no coat and no sheen, so their slots carry it
        let own = ext("AUTBOT_skin");
        if own.is_some() {
            let v = |k: &str| num(own, k, 0.0).clamp(0.0, 1.0);
            s.layer = [v("melanin"), v("age"), v("weathering"), v("redness")];
            s.sheen = [v("beard"), v("oil"), v("own"), 0.0];
        }
    } else if let Some(e) = ext("AUTBOT_eye") {
        s.shade = SHADE_EYE;
        s.ext = [num(Some(e), "age", 0.0).clamp(0.0, 1.0), 0.0, 0.0, 0.0];
    } else if has(&["hair", "fur", "beard", "eyebrow", "lash"]) || aniso.is_some() && metal < 0.5 {
        s.shade = SHADE_HAIR;
        s.ext = HAIR_SPEC;
        if aniso.is_some() {
            // glTF's anisotropy runs along the texture's u axis, turned by the rotation
            s.ext[2] = num(aniso, "anisotropyStrength", 1.0).clamp(0.0, 1.0).max(0.2);
            s.ext[3] = num(aniso, "anisotropyRotation", 0.0) - std::f32::consts::FRAC_PI_2;
        }
        // Character Studio's ribbons of strands (charstudio/human/groom.rs): the picture holds no colour but how light
        // each strand is and a number of its own; `grey` is what a strand that has lost its colour looks like
        let extras = mat.extras().as_ref().and_then(|x| serde_json::from_str::<serde_json::Value>(x.get()).ok());
        if let Some(g) = extras.as_ref().and_then(|x| x.get("strands")) {
            let (g, skin) = (rgb(Some(g), "grey", [0.56, 0.55, 0.53]), rgb(Some(g), "skin", [0.0; 3]));
            s.layer = [skin[0], skin[1], skin[2], 1.0];
            s.ext[2] = num(Some(g), "shine", 1.0).clamp(0.0, 1.0);
            // (w: too short to throw a shadow of its own, raytrace.rs)
            s.sheen = [g[0], g[1], g[2], if has(&["beard", "eyebrow", "lash"]) { 1.0 } else { 0.0 }];
        }
    }
    if name == "cornea" && mat.alpha_mode() == gltf::material::AlphaMode::Blend && s.shade == 0 {
        // Refraction distance to the iris, in metres. The glass pass otherwise assumes 25 cm.
        s.ext[0] = 0.0026;
    }
    let cc = ext("KHR_materials_clearcoat");
    if cc.is_some_and(|_| num(cc, "clearcoatFactor", 0.0) > 0.0) {
        s.shade |= SHADE_COAT;
        s.layer[0] = num(cc, "clearcoatFactor", 0.0).clamp(0.0, 1.0);
        s.layer[1] = num(cc, "clearcoatRoughnessFactor", 0.0).clamp(0.0, 1.0);
    } else if has(&["car_paint", "carpaint", "clearcoat", "clear_coat"]) {
        s.shade |= SHADE_COAT;
        s.layer[0] = 1.0;
        s.layer[1] = 0.03;
    }
    let sh = ext("KHR_materials_sheen");
    let sc = rgb(sh, "sheenColorFactor", [0.0; 3]);
    if sh.is_some() && sc.iter().any(|c| *c > 0.0) {
        s.shade |= SHADE_SHEEN;
        s.sheen = [sc[0], sc[1], sc[2], 0.0];
        s.layer[2] = num(sh, "sheenRoughnessFactor", 0.0).clamp(0.0, 1.0);
    } else if sh.is_none() && has(&["velvet", "fabric", "cloth"]) {
        // (a sheen of the cloth's own colour, lightened)
        s.shade |= SHADE_SHEEN;
        let l = |c: f32| (c * 0.5 + 0.25).min(1.0);
        s.sheen = [l(base[0]), l(base[1]), l(base[2]), 0.0];
        s.layer[2] = 0.5;
    }
    let film = ext("KHR_materials_iridescence");
    let strength = num(film, "iridescenceFactor", 0.0).clamp(0.0, 1.0);
    if s.shade & 15 == 0 && strength > 0.0 {
        // (entity.wgsl reads both from one number: whole nanometres, and the strength behind the point)
        s.layer[3] = num(film, "iridescenceThicknessMaximum", 400.0).clamp(1.0, 2000.0).round() + strength * 0.99;
    }
    // what a person's garment is made of (charstudio/human/fabric.rs `Stuff::packed`, entity.wgsl `cloth_close`)
    if s.shade & 15 == 0
        && let Some(x) = mat.extras().as_ref().filter(|x| x.get().contains("stuff")).and_then(|x| serde_json::from_str::<serde_json::Value>(x.get()).ok())
        && let Some(a) = x["stuff"].as_array().filter(|a| a.len() == 4)
    {
        s.ext = [0, 1, 2, 3].map(|i| a[i].as_f64().unwrap_or(0.0) as f32);
    }
    s
}

/// A primitive's `_OCCLUSION` attribute (ambient occlusion per vertex, 0..1), if it has one of the right length.
pub fn vertex_occlusion(prim: &gltf::Primitive, buffers: &[gltf::buffer::Data], n: usize) -> Option<Vec<f32>> {
    let a = prim.get(&gltf::Semantic::Extras("OCCLUSION".into()))?;
    let v: Vec<f32> = gltf::accessor::Iter::<f32>::new(a, |b: gltf::Buffer| buffers.get(b.index()).map(|d| &d.0[..]))?.map(|x| if x.is_finite() { x.clamp(0.0, 1.0) } else { 1.0 }).collect();
    (v.len() == n).then_some(v)
}

/// Colour of each vertex of a primitive: its colour attribute times the material's base colour, times
/// its base colour texture sampled at the vertex (the engine draws vertex colours, not textures).
pub fn vertex_colors(prim: &gltf::Primitive, buffers: &[gltf::buffer::Data], images: &[gltf::image::Data], n: usize) -> Vec<Vec3> {
    let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
    let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
    let pbr = prim.material().pbr_metallic_roughness();
    let base = pbr.base_color_factor();
    let tex = pbr.base_color_texture().and_then(|info| {
        let img = images.get(info.texture().source().index())?;
        let uv: Vec<[f32; 2]> = reader.read_tex_coords(info.tex_coord())?.into_f32().collect();
        let bpp = match img.format {
            gltf::image::Format::R8G8B8A8 => 4,
            gltf::image::Format::R8G8B8 => 3,
            _ => return None,
        };
        if img.width == 0 || img.height == 0 || img.pixels.len() < (img.width * img.height) as usize * bpp {
            return None;
        }
        Some((img, uv, bpp))
    });
    let srgb = |c: u8| (c as f32 / 255.0).powf(2.2);
    (0..n)
        .map(|i| {
            let c = colors.as_ref().and_then(|c| c.get(i)).copied().unwrap_or([1.0; 4]);
            let mut col = Vec3::new(c[0] * base[0], c[1] * base[1], c[2] * base[2]);
            if let Some((img, uv, bpp)) = &tex
                && let Some(t) = uv.get(i) {
                    let x = ((t[0].rem_euclid(1.0) * img.width as f32) as u32).min(img.width - 1);
                    let y = ((t[1].rem_euclid(1.0) * img.height as f32) as u32).min(img.height - 1);
                    let o = (y * img.width + x) as usize * bpp;
                    col *= Vec3::new(srgb(img.pixels[o]), srgb(img.pixels[o + 1]), srgb(img.pixels[o + 2]));
                }
            col.clamp(Vec3::ZERO, Vec3::ONE)
        })
        .collect()
}

/// The checks every glTF load makes before reading the file: extension, existence, size.
pub fn check_gltf_path(path: &str) -> anyhow::Result<()> {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "gltf" && ext != "glb" {
        anyhow::bail!("unknown mesh '{path}': use cube, sphere, cylinder, cone, plane, tree:<species> or a .gltf/.glb file");
    }
    let meta = std::fs::metadata(path).map_err(|e| anyhow::anyhow!("cannot open {path}: {e}"))?;
    if meta.len() > MAX_GLTF_BYTES {
        anyhow::bail!("{path} is too large ({} MB; limit {} MB)", meta.len() / 1024 / 1024, MAX_GLTF_BYTES / 1024 / 1024);
    }
    Ok(())
}

/// Load a glTF/GLB file into a single mesh (all primitives merged, node transforms
/// applied through the hierarchy, base colours baked into vertices).
pub fn load_gltf(path: &str) -> anyhow::Result<Mesh> {
    crate::robust::guard_result("the model loader", || load_gltf_inner(path)).map_err(anyhow::Error::msg)
}

fn load_gltf_inner(path: &str) -> anyhow::Result<Mesh> {
    check_gltf_path(path)?;
    let (doc, buffers, images) = crate::robust::import_gltf(path).map_err(anyhow::Error::msg)?;
    let mut mesh = Mesh::default();
    let mut skipped = 0;
    // every scene's roots; a file without scenes falls back to nodes that nobody parents
    let mut roots: Vec<gltf::Node> = doc.scenes().flat_map(|s| s.nodes()).collect();
    if roots.is_empty() {
        let children: std::collections::HashSet<usize> = doc.nodes().flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>()).collect();
        roots = doc.nodes().filter(|n| !children.contains(&n.index())).collect();
    }
    for node in roots {
        gltf_node(path, node, Mat4::IDENTITY, &buffers, &images, &mut mesh, 0, &mut skipped)?;
    }
    if mesh.indices.is_empty() {
        anyhow::bail!("no triangle meshes found in {path}{}", if skipped > 0 { format!(" ({skipped} primitive(s) skipped: not triangles, or indices out of range)") } else { String::new() });
    }
    Ok(mesh)
}

impl Entity {
    /// Keep a transform written by a script finite and in range: a NaN would reach the physics, and a scene file
    /// holds it as `null`, which no loader accepts.
    pub fn sanitize_transform(&mut self) {
        for (v, default, limit) in [(&mut self.position, 0.0, 1.0e7), (&mut self.rotation, 0.0, 1.0e6), (&mut self.scale, 1.0, 1.0e5), (&mut self.color, 0.8, 1000.0), (&mut self.velocity, 0.0, 1.0e5)] {
            for x in v.iter_mut() {
                *x = if x.is_finite() { x.clamp(-limit, limit) } else { default };
            }
        }
    }

    /// Make an entity from outside (API, scene file) safe to simulate and draw:
    /// no NaN or infinity, sane sizes, bounded text.
    pub fn sanitize(&mut self) {
        let fix = |v: &mut [f32; 3], default: f32, limit: f32| {
            for x in v.iter_mut() {
                *x = if x.is_finite() { x.clamp(-limit, limit) } else { default };
            }
        };
        fix(&mut self.position, 0.0, 1.0e7);
        fix(&mut self.rotation, 0.0, 1.0e6);
        fix(&mut self.scale, 1.0, 1.0e5);
        fix(&mut self.color, 0.8, 1000.0);
        for c in self.color.iter_mut() {
            *c = c.max(0.0);
        }
        self.emissive = if self.emissive.is_finite() { self.emissive.clamp(0.0, 1000.0) } else { 0.0 };
        self.animation_speed = if self.animation_speed.is_finite() { self.animation_speed.clamp(-100.0, 100.0) } else { 1.0 };
        if self.animation.len() > 128 {
            let mut n = 128;
            while !self.animation.is_char_boundary(n) {
                n -= 1;
            }
            self.animation.truncate(n);
        }
        if self.anim_params.len() > 256 {
            let keep: Vec<String> = self.anim_params.keys().take(256).cloned().collect();
            self.anim_params.retain(|k, _| keep.contains(k));
        }
        if self.animation_source.len() > 1024 {
            self.animation_source.clear();
        }
        fix(&mut self.velocity, 0.0, 1.0e5);
        self.density = if self.density.is_finite() { self.density.clamp(0.0, 1.0e6) } else { 0.0 };
        self.mass = if self.mass.is_finite() { self.mass.clamp(0.0, 1.0e15) } else { 0.0 };
        self.restitution = self.restitution.filter(|r| r.is_finite()).map(|r| r.clamp(0.0, 1.0));
        self.friction = self.friction.filter(|r| r.is_finite()).map(|r| r.clamp(0.0, 10.0));
        if self.name.len() > 200 {
            self.name = self.name.chars().take(200).collect();
        }
        if self.mesh.trim().is_empty() {
            self.mesh = "cube".into();
        }
        self.tags.truncate(64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn primitives_are_well_formed() {
        for (name, m) in primitive_meshes() {
            assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0, "{name}");
            assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()), "{name}: index out of range");
            for v in &m.vertices {
                let p = Vec3::from(v.pos);
                assert!(p.is_finite() && p.abs().max_element() <= 0.5 + 1e-5, "{name}: primitives fit a 1 m box");
            }
            // every triangle faces the way its normal points
            for t in m.indices.chunks(3) {
                let p = |i: u32| Vec3::from(m.vertices[i as usize].pos);
                let face = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                let nv = m.vertices[t[0] as usize].normal;
                let n = Vec3::new((nv & 0xff) as u8 as i8 as f32, ((nv >> 8) & 0xff) as u8 as i8 as f32, ((nv >> 16) & 0xff) as u8 as i8 as f32);
                assert!(face.dot(n) >= 0.0, "{name}: triangle winds the wrong way");
            }
        }
    }

    #[test]
    fn entity_json_round_trip() {
        let e = Entity { id: 9, name: "n".into(), mesh: "tree:oak".into(), position: [1.5, -2.25, 3.0], rotation: [90.0, 0.0, 45.0], scale: [2.0, 3.0, 4.0], color: [0.1, 0.2, 0.3], emissive: 2.0, snap_to_ground: true, script: "fn update(dt) {}".into(), tags: vec!["a".into(), "b".into()], data: json!({"hp": 3, "items": ["x"]}), collider: false, body: String::new(), dynamic: true, material: "wood".into(), density: 0.0, mass: 12.5, velocity: [0.0, -1.0, 0.0], restitution: Some(0.5), friction: None, upright: false, animation: "walk".into(), animation_speed: 1.5, animation_once: true, anim_graph: json!({"node": "walk"}), anim_params: json!({"speed": 1.5}).as_object().unwrap().clone(), foot_ik: true, animation_source: "models/other.glb".into(), light: Some(Default::default()), parent: 4, hidden: false, unseen: false, stream: Some(false), lifecycle: None, interior: String::new() };
        let text = serde_json::to_string(&e).unwrap();
        let back: Entity = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&e).unwrap());
        // twice through is stable (no float drift)
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
    }

    #[test]
    fn missing_fields_take_defaults_and_wrong_types_are_errors() {
        let e: Entity = serde_json::from_value(json!({"mesh": "sphere"})).unwrap();
        assert_eq!(e.scale, [1.0; 3]);
        assert!(e.collider && e.script.is_empty() && e.data.is_null());
        assert!(serde_json::from_value::<Entity>(json!({"position": [1, 2]})).is_err());
        assert!(serde_json::from_value::<Entity>(json!({"scale": "big"})).is_err());
        assert!(serde_json::from_value::<Entity>(json!({"tags": "a"})).is_err());
        assert!(serde_json::from_value::<Vec<Entity>>(json!({"not": "a list"})).is_err());
    }

    #[test]
    fn sanitize_removes_bad_numbers() {
        let mut e = Entity { position: [f32::NAN, 1.0e30, 5.0], scale: [f32::INFINITY, 0.0, -2.0], color: [-1.0, f32::NAN, 0.5], emissive: f32::NAN, name: "x".repeat(500), mesh: "  ".into(), ..Default::default() };
        e.sanitize();
        assert_eq!(e.position, [0.0, 1.0e7, 5.0]);
        assert_eq!(e.scale, [1.0, 0.0, -2.0]);
        assert_eq!(e.color, [0.0, 0.8, 0.5]);
        assert_eq!(e.emissive, 0.0);
        assert_eq!(e.name.len(), 200);
        assert_eq!(e.mesh, "cube");
        assert!(e.rotation_quat().is_finite() && Vec3::from(e.scale).is_finite());
    }

    #[test]
    fn stamps_round_trip() {
        let st = crate::noise::Stamp { x: 1.0, z: -2.0, radius: 30.0, height: 55.5, kind: 0.0, falloff: 15.0, _pad0: 0.0, _pad1: 0.0 };
        let back: Vec<crate::noise::Stamp> = serde_json::from_str(&serde_json::to_string(&vec![st]).unwrap()).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].x, back[0].z, back[0].radius, back[0].height, back[0].falloff), (1.0, -2.0, 30.0, 55.5, 15.0));
        assert!(serde_json::from_str::<Vec<crate::noise::Stamp>>(r#"[{"x": 1}]"#).is_err(), "a stamp with missing fields is rejected, not half-read");
    }

    fn write_tmp(name: &str, bytes: &[u8]) -> String {
        let dir = std::env::temp_dir().join(format!("autbot_gltf_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_string()
    }

    fn b64(data: &[u8]) -> String {
        crate::mcp::b64(data)
    }

    /// A one-triangle glTF with the given index list, embedded as a data URI.
    fn tri_gltf(indices: [u16; 3], with_parent_offset: bool) -> String {
        let mut bin = vec![];
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        bin.extend_from_slice(&[0, 0]);
        let nodes = if with_parent_offset { json!([{"translation": [10.0, 0.0, 0.0], "children": [1]}, {"mesh": 0, "translation": [0.0, 5.0, 0.0]}]) } else { json!([{"mesh": 0}]) };
        json!({
            "asset": {"version": "2.0"},
            "scenes": [{"nodes": [0]}], "scene": 0, "nodes": nodes,
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "buffers": [{"byteLength": bin.len(), "uri": format!("data:application/octet-stream;base64,{}", b64(&bin))}],
            "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ]
        })
        .to_string()
    }

    #[test]
    fn gltf_import_good_and_bad_files() {
        // good file
        let m = load_gltf(&write_tmp("tri.gltf", tri_gltf([0, 1, 2], false).as_bytes())).unwrap();
        assert_eq!((m.vertices.len(), m.indices.len()), (3, 3));
        // parent transforms are applied
        let m = load_gltf(&write_tmp("nested.gltf", tri_gltf([0, 1, 2], true).as_bytes())).unwrap();
        assert_eq!(m.vertices[0].pos, [10.0, 5.0, 0.0]);
        // an index past the last vertex is refused instead of reaching the GPU
        let e = load_gltf(&write_tmp("oob.gltf", tri_gltf([0, 1, 7], false).as_bytes())).err().unwrap().to_string();
        assert!(e.contains("no triangle meshes") && e.contains("skipped"), "{e}");
        // missing, wrong type, garbage, truncated: errors, never panics
        assert!(load_gltf("does/not/exist.glb").err().unwrap().to_string().contains("cannot open"));
        assert!(load_gltf("spaceship").err().unwrap().to_string().contains("unknown mesh"));
        assert!(load_gltf(&write_tmp("garbage.glb", b"this is not a glb file at all")).is_err());
        assert!(load_gltf(&write_tmp("empty.gltf", b"")).is_err());
        assert!(load_gltf(&write_tmp("nomesh.gltf", br#"{"asset": {"version": "2.0"}}"#)).is_err());
        let good = tri_gltf([0, 1, 2], false);
        assert!(load_gltf(&write_tmp("cut.gltf", &good.as_bytes()[..good.len() / 2])).is_err());
        assert!(load_gltf(&write_tmp("missingbuf.gltf", good.replace("data:application/octet-stream;base64,", "nope.bin?").as_bytes())).is_err());
        std::fs::remove_dir_all(std::env::temp_dir().join(format!("autbot_gltf_{}", std::process::id()))).ok();
    }
}
