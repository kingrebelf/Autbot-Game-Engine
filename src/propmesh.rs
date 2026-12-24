//! Meshes of the prop pack (`assets/props`, made by tools/props/build_pack.py): textured models that stand in towns
//! by the hundred, so each has a far version with a fraction of the triangles.

use crate::treegen::Mesh;
use glam::Vec3;
use std::path::Path;

/// Triangles of the near version of a small prop at most, unless its catalogue entry says otherwise.
pub const NEAR_TRIS: usize = 10_000;

/// Load a prop in metres. `far`: about an eighth of its triangles, for where it is a few dozen pixels high.
pub fn load(path: &Path, tris: usize, far: bool) -> Option<Mesh> {
    let m = match crate::scene::load_gltf(&path.to_string_lossy()) {
        Ok(m) => m,
        Err(e) => {
            log::warn!("prop {}: {e}", path.display());
            return None;
        }
    };
    let near = tris.max(12);
    let all = m.indices.len() / 3;
    Some(if far {
        fewer(m, (all.min(near) / 8).max(150), 0.05)
    } else if all > near {
        fewer(m, near, 0.01)
    } else {
        m
    })
}

/// At most about `tris` triangles, moved by no more than `error` of its size where that can be done.
fn fewer(m: Mesh, tris: usize, error: f32) -> Mesh {
    if m.indices.len() / 3 <= tris {
        return m;
    }
    let pos: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.pos).collect();
    let Ok(ad) = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&pos), 12, 0) else { return m };
    let mut idx = meshopt::simplify(&m.indices, &ad, tris * 3, error, meshopt::SimplifyOptions::None, None);
    if idx.len() > tris * 3 * 2 {
        // (many loose shells, each too small to lose an edge: let whole parts merge)
        let sloppy = meshopt::simplify_sloppy(&m.indices, &ad, tris * 3, error, None);
        if !sloppy.is_empty() {
            idx = sloppy;
        }
    }
    if idx.is_empty() {
        return m;
    }
    // only the vertices still used
    let mut to = vec![u32::MAX; m.vertices.len()];
    let mut out = Mesh::default();
    for i in idx {
        let t = &mut to[i as usize];
        if *t == u32::MAX {
            *t = out.vertices.len() as u32;
            out.vertices.push(m.vertices[i as usize]);
        }
        out.indices.push(*t);
    }
    out
}

/// How far away (m) a prop of this size changes to its far version.
pub fn far_from(size: [f32; 3]) -> f32 {
    (Vec3::from(size).abs().max_element() * 18.0).clamp(22.0, 160.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_far_version_keeps_its_box() {
        let m = crate::scene::sphere(48, 32);
        let f = fewer(m.clone(), 300, 0.05);
        assert!(f.indices.len() / 3 <= 600 && f.indices.len() >= 60, "{} triangles", f.indices.len() / 3);
        assert!(f.indices.iter().all(|i| (*i as usize) < f.vertices.len()));
        let top = |m: &Mesh| m.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        assert!((top(&m) - top(&f)).abs() < 0.05);
    }
}
