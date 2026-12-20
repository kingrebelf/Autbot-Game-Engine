//! Levels of detail with meshoptimizer.

use super::geom::{self, Geometry, Material, OutMesh};
use super::{write_path, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// Merge vertices that share a position and (roughly) a colour, so the simplifier can collapse
/// across UV and normal seams. Normals are recomputed smooth.
pub fn weld(g: &Geometry) -> Geometry {
    let mut map: HashMap<[u32; 6], u32> = HashMap::new();
    let mut out = Geometry::default();
    let mut remap = Vec::with_capacity(g.positions.len());
    for i in 0..g.positions.len() {
        let p = g.positions[i];
        let c = g.colors.get(i).copied().unwrap_or([1.0; 3]);
        let q = |x: f32| (x * 64.0).round() as i32 as u32;
        let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), q(c[0]), q(c[1]), q(c[2])];
        let id = *map.entry(key).or_insert_with(|| {
            out.positions.push(p);
            out.colors.push(c);
            (out.positions.len() - 1) as u32
        });
        remap.push(id);
    }
    out.indices = g.indices.iter().map(|&i| remap[i as usize]).collect();
    // drop triangles that became degenerate
    let mut idx = Vec::with_capacity(out.indices.len());
    for t in out.indices.chunks_exact(3) {
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            idx.extend_from_slice(t);
        }
    }
    out.indices = idx;
    out.complete();
    out
}

/// Simplify to about `ratio` of the triangles. Returns the mesh and the relative error.
pub fn simplify(g: &Geometry, ratio: f32) -> (Geometry, f32) {
    let target = ((g.indices.len() as f32 * ratio) as usize / 3 * 3).max(3);
    let bytes: &[u8] = bytemuck::cast_slice(&g.positions);
    let Ok(adapter) = meshopt::VertexDataAdapter::new(bytes, 12, 0) else { return (g.clone(), 0.0) };
    let mut err = 0.0f32;
    let mut idx = meshopt::simplify(&g.indices, &adapter, target, 0.05, meshopt::SimplifyOptions::None, Some(&mut err));
    if idx.len() as f32 > target as f32 * 1.5 {
        // topology stopped the careful simplifier; the sloppy one ignores it
        let mut e2 = 0.0f32;
        let s = meshopt::simplify_sloppy(&g.indices, &adapter, target, 0.2, Some(&mut e2));
        if !s.is_empty() && s.len() < idx.len() {
            idx = s;
            err = e2;
        }
    }
    // compact the vertex buffer to the used vertices
    let mut used: HashMap<u32, u32> = HashMap::new();
    let mut out = Geometry::default();
    for i in idx.iter_mut() {
        let n = *used.entry(*i).or_insert_with(|| {
            out.positions.push(g.positions[*i as usize]);
            out.colors.push(g.colors.get(*i as usize).copied().unwrap_or([1.0; 3]));
            out.normals.push(g.normals.get(*i as usize).copied().unwrap_or([0.0, 1.0, 0.0]));
            (out.positions.len() - 1) as u32
        });
        *i = n;
    }
    out.indices = idx;
    out.indices = meshopt::optimize_vertex_cache(&out.indices, out.positions.len());
    (out, err)
}

/// Screen-height fraction below which a level with `ratio` of the triangles is good enough.
pub fn screen_size(ratio: f32) -> f32 {
    (0.5 * ratio.sqrt() * 1000.0).round() / 1000.0
}

pub fn generate(path: &Path, ratios: &[f64], out_dir: Option<&Path>) -> Result<Value, String> {
    if ratios.is_empty() || ratios.iter().any(|r| !(*r > 0.0 && *r < 1.0)) {
        return Err("ratios must be between 0 and 1, e.g. [0.5, 0.25, 0.1]".into());
    }
    let src = geom::load(path)?;
    let base = weld(&src);
    let stem = geom::safe_name(path.file_stem().and_then(|s| s.to_str()).unwrap_or("mesh"));
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default());
    let mut lods = vec![json!({"level": 0, "path": path.display().to_string(), "triangles": src.triangles(), "ratio": 1.0, "error": 0.0, "screen_size": 0.5})];
    for (i, r) in ratios.iter().enumerate() {
        let (g, err) = simplify(&base, *r as f32);
        let p = dir.join(format!("{stem}_lod{}.glb", i + 1));
        geom::write_glb(&p, &[OutMesh { name: format!("{stem}_lod{}", i + 1), geometry: &g, material: Material { name: "lod".into(), base_color: [1.0; 4], ..Default::default() } }], Some(json!({"lod_of": path.display().to_string(), "ratio": r})))?;
        lods.push(json!({"level": i + 1, "path": p.display().to_string(), "triangles": g.triangles(), "ratio": r, "achieved": (g.triangles() as f64 / src.triangles().max(1) as f64 * 1000.0).round() / 1000.0, "error": (err * 10000.0).round() / 10000.0, "screen_size": screen_size(*r as f32)}));
    }
    Ok(json!({"lods": lods, "note": "switch to level N when the object covers less than its screen_size of the screen height"}))
}

pub fn lod_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let path = super::resolve(store, p)?;
    let ratios: Vec<f64> = match p.get("ratios").and_then(|r| r.as_array()) {
        Some(a) => a.iter().filter_map(|x| x.as_f64()).collect(),
        None => (1..=p["levels"].as_u64().unwrap_or(3)).map(|i| 0.5f64.powi(i as i32)).collect(),
    };
    let out = p["out"].as_str().map(write_path).transpose()?;
    generate(&path, &ratios, out.as_deref())
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    #[test]
    fn lods_reduce_triangles() {
        let d = tmpdir("lod");
        let p = d.join("ball.glb");
        write_mesh(&p, &sphere(1.0, 24));
        let r = generate(&p, &[0.5, 0.25, 0.1], None).unwrap();
        let l = r["lods"].as_array().unwrap();
        assert_eq!(l.len(), 4);
        let t0 = l[0]["triangles"].as_u64().unwrap();
        let mut prev = t0;
        for lv in &l[1..] {
            let t = lv["triangles"].as_u64().unwrap();
            assert!(t < prev, "{r}");
            prev = t;
            assert!(Path::new(lv["path"].as_str().unwrap()).is_file());
        }
        assert!((l[3]["triangles"].as_u64().unwrap() as f64) < t0 as f64 * 0.2, "{r}");
        assert!(l[1]["screen_size"].as_f64().unwrap() > l[3]["screen_size"].as_f64().unwrap());
        // the engine loads a LOD
        assert!(crate::scene::load_gltf(l[2]["path"].as_str().unwrap()).is_ok());
        assert!(generate(&p, &[1.5], None).is_err());
    }
}
