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
        }
    }
}

impl Entity {
    pub fn rotation_quat(&self) -> Quat {
        let r = self.rotation;
        Quat::from_euler(EulerRot::YXZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
    }
    pub fn model_rel(&self, world_pos: Vec3, cam: Vec3) -> Mat4 {
        Mat4::from_scale_rotation_translation(Vec3::from(self.scale), self.rotation_quat(), world_pos - cam)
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
fn fix_winding(m: &mut Mesh) {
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
    vec![("cube", cube()), ("sphere", sphere(24, 16)), ("cylinder", cylinder(20, false)), ("cone", cylinder(20, true)), ("plane", plane())]
}

/// Load a glTF/GLB file into a single mesh (all primitives merged, base colours baked into vertices).
pub fn load_gltf(path: &str) -> anyhow::Result<Mesh> {
    let (doc, buffers, _) = gltf::import(path)?;
    let mut mesh = Mesh::default();
    for node in doc.nodes() {
        let Some(m) = node.mesh() else { continue };
        let xf = Mat4::from_cols_array_2d(&node.transform().matrix());
        for prim in m.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = positions.collect();
            let normals: Vec<[f32; 3]> = reader.read_normals().map(|n| n.collect()).unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
            let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());
            let base = prim.material().pbr_metallic_roughness().base_color_factor();
            let start = mesh.vertices.len() as u32;
            for (i, p) in positions.iter().enumerate() {
                let wp = xf.transform_point3(Vec3::from(*p));
                let n = xf.transform_vector3(Vec3::from(normals[i])).normalize_or_zero();
                let c = colors.as_ref().map(|c| c[i]).unwrap_or([1.0; 4]);
                let col = Vec3::new(c[0] * base[0], c[1] * base[1], c[2] * base[2]);
                mesh.vert(wp, n, col, 0.0, [0.0, 0.0], MAT_SOLID, 1.0);
            }
            match reader.read_indices() {
                Some(idx) => mesh.indices.extend(idx.into_u32().map(|i| i + start)),
                None => mesh.indices.extend(start..mesh.vertices.len() as u32),
            }
        }
    }
    if mesh.indices.is_empty() {
        anyhow::bail!("no triangle meshes found in {path}");
    }
    Ok(mesh)
}
