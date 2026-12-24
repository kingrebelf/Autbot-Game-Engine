//! Collision shapes for meshes: box, convex hull, convex decomposition (V-HACD) and trimesh,
//! computed with parry (the collision library rapier uses).

use super::geom;
use super::{write_atomic, Store};
use rapier3d_f64::parry;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Opts {
    pub max_hulls: u32,
    pub resolution: u32,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { max_hulls: 16, resolution: 64 }
    }
}

type V3 = parry::math::Vector;

fn r4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

fn hull_json(pts: &[V3], tris: &[[u32; 3]]) -> Value {
    json!({
        "vertices": pts.iter().map(|p| [r4(p.x), r4(p.y), r4(p.z)]).collect::<Vec<_>>(),
        "triangles": tris,
    })
}

/// Make the shape; returns its JSON description (without writing it).
pub fn shape(g: &geom::Geometry, kind: &str, o: &Opts) -> Result<Value, String> {
    let pts: Vec<V3> = g.positions.iter().map(|p| V3::new(p[0] as f64, p[1] as f64, p[2] as f64)).collect();
    let (lo, hi) = g.bounds().ok_or("no vertices")?;
    Ok(match kind {
        "box" => {
            let c = [0, 1, 2].map(|k| r4(((lo[k] + hi[k]) * 0.5) as f64));
            let h = [0, 1, 2].map(|k| r4(((hi[k] - lo[k]) * 0.5) as f64));
            json!({"kind": "box", "center": c, "half_extents": h})
        }
        "convex" => {
            let (v, t) = parry::transformation::convex_hull(&pts);
            if v.len() < 4 {
                return Err("the mesh is flat: a convex hull needs volume (use box or trimesh)".into());
            }
            json!({"kind": "convex", "hulls": [hull_json(&v, &t)]})
        }
        "convex_decomp" => {
            let welded = super::lod::weld(g);
            let wpts: Vec<V3> = welded.positions.iter().map(|p| V3::new(p[0] as f64, p[1] as f64, p[2] as f64)).collect();
            let idx: Vec<[u32; 3]> = welded.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
            let params = parry::transformation::vhacd::VHACDParameters { resolution: o.resolution, max_convex_hulls: o.max_hulls, ..Default::default() };
            let v = parry::transformation::vhacd::VHACD::decompose(&params, &wpts, &idx, false);
            let hulls: Vec<Value> = v.compute_convex_hulls(4).into_iter().filter(|(p, _)| p.len() >= 4).map(|(p, t)| hull_json(&p, &t)).collect();
            if hulls.is_empty() {
                return Err("convex decomposition found no hulls (is the mesh closed?)".into());
            }
            json!({"kind": "convex_decomp", "hulls": hulls})
        }
        "trimesh" => {
            let w = super::lod::weld(g);
            json!({
                "kind": "trimesh",
                "vertices": w.positions.iter().map(|p| [r4(p[0] as f64), r4(p[1] as f64), r4(p[2] as f64)]).collect::<Vec<_>>(),
                "triangles": w.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect::<Vec<_>>(),
            })
        }
        _ => return Err(format!("unknown collision kind '{kind}' (box, convex, convex_decomp, trimesh)")),
    })
}

pub fn generate(path: &Path, kind: &str, o: &Opts, out: Option<PathBuf>) -> Result<Value, String> {
    let g = geom::load(path)?;
    let mut v = shape(&g, kind, o)?;
    v["source"] = json!(path.display().to_string());
    let out = out.unwrap_or_else(|| geom::with_suffix(path, "", "collision.json"));
    write_atomic(&out, serde_json::to_string(&v).unwrap_or_default().as_bytes())?;
    // (physics reads these files: src/solids.rs)
    crate::solids::forget_files();
    // the reply stays short: counts, not every vertex
    let mut r = json!({"kind": kind, "path": out.display().to_string()});
    match kind {
        "box" => {
            r["center"] = v["center"].clone();
            r["half_extents"] = v["half_extents"].clone();
        }
        "trimesh" => r["triangles"] = json!(v["triangles"].as_array().map(|a| a.len())),
        _ => {
            let hulls = v["hulls"].as_array().cloned().unwrap_or_default();
            r["hulls"] = json!(hulls.len());
            r["hull_vertices"] = json!(hulls.iter().map(|h| h["vertices"].as_array().map(|a| a.len()).unwrap_or(0)).collect::<Vec<_>>());
        }
    }
    Ok(r)
}

pub fn collision_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let path = super::resolve(store, p)?;
    let o = Opts { max_hulls: p["max_hulls"].as_u64().unwrap_or(16) as u32, resolution: p["resolution"].as_u64().unwrap_or(64) as u32 };
    let out = p["out"].as_str().map(|s| crate::agent::check_path(s, Some(&["json"]))).transpose()?;
    generate(&path, p["kind"].as_str().unwrap_or("convex"), &o, out)
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    #[test]
    fn hulls_and_boxes() {
        let s = sphere(1.0, 16);
        let v = shape(&s, "convex", &Opts::default()).unwrap();
        let verts = v["hulls"][0]["vertices"].as_array().unwrap();
        assert!(verts.len() > 20 && verts.len() <= s.positions.len());
        // every hull vertex is on the sphere
        for p in verts {
            let r = (0..3).map(|k| p[k].as_f64().unwrap().powi(2)).sum::<f64>().sqrt();
            assert!((r - 1.0).abs() < 1e-3);
        }
        let c = cube(2.0);
        let v = shape(&c, "convex", &Opts::default()).unwrap();
        assert_eq!(v["hulls"][0]["vertices"].as_array().unwrap().len(), 8);
        let b = shape(&c, "box", &Opts::default()).unwrap();
        assert_eq!(b["half_extents"], json!([1.0, 1.0, 1.0]));
        let t = shape(&c, "trimesh", &Opts::default()).unwrap();
        assert_eq!(t["vertices"].as_array().unwrap().len(), 8);
        assert_eq!(t["triangles"].as_array().unwrap().len(), 12);

        // an L shape decomposes into more than one hull
        let mut l = cube(1.0);
        let mut arm = cube(1.0);
        arm.transform(glam::Mat4::from_translation(glam::Vec3::new(1.0, 0.0, 0.0)));
        let mut up = cube(1.0);
        up.transform(glam::Mat4::from_translation(glam::Vec3::new(0.0, 1.0, 0.0)) );
        l.append(&arm);
        l.append(&up);
        let mut up2 = cube(1.0);
        up2.transform(glam::Mat4::from_translation(glam::Vec3::new(0.0, 2.0, 0.0)));
        l.append(&up2);
        let d = shape(&l, "convex_decomp", &Opts { max_hulls: 8, resolution: 32 }).unwrap();
        assert!(d["hulls"].as_array().unwrap().len() >= 2, "{}", d["hulls"].as_array().unwrap().len());

        let dir = tmpdir("coll");
        let p = dir.join("c.glb");
        write_mesh(&p, &c);
        let r = generate(&p, "convex", &Opts::default(), None).unwrap();
        assert!(Path::new(r["path"].as_str().unwrap()).is_file());
        assert_eq!(r["hull_vertices"][0], 8);
    }
}
