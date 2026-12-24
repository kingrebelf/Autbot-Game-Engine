//! Thumbnails: a small CPU rasteriser (z-buffer, Lambert shading with vertex colours, 3/4 view)
//! for models, a resize for textures. Cached in `assets/thumbs/`.

use super::geom::{self, Geometry};
use super::Store;
use glam::Vec3;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Render a geometry to an RGBA image of `size` x `size` (transparent background).
pub fn render(g: &Geometry, size: u32) -> image::RgbaImage {
    let ss = 2; // supersampling
    let n = size * ss;
    let mut color = vec![[0f32; 4]; (n * n) as usize];
    let mut depth = vec![f32::INFINITY; (n * n) as usize];
    let Some((lo, hi)) = g.bounds() else { return image::RgbaImage::new(size, size) };
    let center = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
    let radius = g.positions.iter().map(|p| (Vec3::from(*p) - center).length()).fold(1e-6f32, f32::max);
    // 3/4 view from front-right, a little above
    let yaw = 35f32.to_radians();
    let pitch = 25f32.to_radians();
    let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let eye = center + dir * radius * 3.0;
    let view = glam::camera::rh::view::look_at_mat4(eye, center, Vec3::Y);
    let fov = 2.0 * (1.08 / 3.0f32).asin();
    let proj = glam::camera::rh::proj::opengl::perspective(fov, 1.0, radius * 0.5, radius * 6.0);
    let vp = proj * view;
    let light = Vec3::new(0.5, 0.8, 0.35).normalize();
    let fill = Vec3::new(-0.6, 0.2, -0.4).normalize();
    let scr: Vec<Vec3> = g
        .positions
        .iter()
        .map(|p| {
            let c = vp * Vec3::from(*p).extend(1.0);
            let ndc = c.truncate() / c.w;
            Vec3::new((ndc.x * 0.5 + 0.5) * n as f32, (1.0 - (ndc.y * 0.5 + 0.5)) * n as f32, ndc.z)
        })
        .collect();
    for t in g.indices.chunks_exact(3) {
        let (a, b, c) = (scr[t[0] as usize], scr[t[1] as usize], scr[t[2] as usize]);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-9 {
            continue;
        }
        // face normal for flat-ish shading blended with vertex normals
        let pa = Vec3::from(g.positions[t[0] as usize]);
        let fnorm = (Vec3::from(g.positions[t[1] as usize]) - pa).cross(Vec3::from(g.positions[t[2] as usize]) - pa).normalize_or_zero();
        let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
        let maxx = a.x.max(b.x).max(c.x).ceil().min(n as f32 - 1.0) as i32;
        let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
        let maxy = a.y.max(b.y).max(c.y).ceil().min(n as f32 - 1.0) as i32;
        for y in miny..=maxy {
            for x in minx..=maxx {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a.z + w1 * b.z + w2 * c.z;
                let i = (y as u32 * n + x as u32) as usize;
                if z >= depth[i] || !(-1.0..=1.0).contains(&z) {
                    continue;
                }
                depth[i] = z;
                let vn = |k: usize| Vec3::from(g.normals.get(t[k] as usize).copied().unwrap_or(fnorm.to_array()));
                let mut nrm = (vn(0) * w0 + vn(1) * w1 + vn(2) * w2).normalize_or(fnorm);
                // light the side facing the camera (double-sided)
                if nrm.dot(eye - pa) < 0.0 {
                    nrm = -nrm;
                }
                let col = |k: usize| Vec3::from(g.colors.get(t[k] as usize).copied().unwrap_or([0.8; 3]));
                let base = col(0) * w0 + col(1) * w1 + col(2) * w2;
                let shade = 0.25 + 0.75 * nrm.dot(light).max(0.0) + 0.2 * nrm.dot(fill).max(0.0);
                let lit = (base * shade).powf(1.0 / 2.2).clamp(Vec3::ZERO, Vec3::ONE);
                color[i] = [lit.x, lit.y, lit.z, 1.0];
            }
        }
    }
    let mut img = image::RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = color[((y * ss + sy) * n + x * ss + sx) as usize];
                    for k in 0..3 {
                        acc[k] += c[k] * c[3];
                    }
                    acc[3] += c[3];
                }
            }
            let cov = acc[3] / (ss * ss) as f32;
            let px = if acc[3] > 0.0 { [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], cov] } else { [0.0; 4] };
            img.put_pixel(x, y, image::Rgba(px.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)));
        }
    }
    img
}

/// Cache file for a source path at a size (keyed by path, size and modified time).
pub fn cached_path(store: &Store, path: &Path, size: u32) -> Option<PathBuf> {
    let md = std::fs::metadata(path).ok()?;
    let mt = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let key = format!("{}|{}|{}", super::norm(&path.to_string_lossy()), md.len(), mt);
    let stem = geom::safe_name(path.file_stem().and_then(|s| s.to_str()).unwrap_or("asset"));
    Some(store.thumbs_dir().join(format!("{stem}_{:016x}_{size}.png", xxhash_rust::xxh3::xxh3_64(key.as_bytes()))))
}

pub fn thumbnail(store: &Store, path: &Path, size: u32, refresh: bool) -> Result<Value, String> {
    let out = cached_path(store, path, size).ok_or_else(|| format!("cannot open {}", path.display()))?;
    if out.is_file() && !refresh {
        return Ok(json!({"path": out.display().to_string(), "cached": true, "width": size, "height": size}));
    }
    let ext = geom::ext_of(path);
    let img = if super::index::TEX_EXT.contains(&ext.as_str()) {
        let src = if ext == "dds" {
            let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let d = image_dds::ddsfile::Dds::read(std::io::BufReader::new(f)).map_err(|e| format!("bad DDS: {e}"))?;
            image::DynamicImage::ImageRgba8(image_dds::image_from_dds(&d, 0).map_err(|e| format!("cannot decode DDS: {e}"))?)
        } else {
            image::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?
        };
        src.thumbnail(size, size).to_rgba8()
    } else {
        let g = geom::load(path)?;
        render(&g, size)
    };
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut png = std::io::Cursor::new(vec![]);
    img.write_to(&mut png, image::ImageFormat::Png).map_err(|e| format!("cannot encode {}: {e}", out.display()))?;
    crate::robust::write_atomic(&out, png.into_inner())?;
    Ok(json!({"path": out.display().to_string(), "cached": false, "width": img.width(), "height": img.height()}))
}

pub fn thumb_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let path = super::resolve(store, p)?;
    thumbnail(store, &path, p["size"].as_u64().unwrap_or(256) as u32, p["refresh"].as_bool().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    #[test]
    fn thumbnail_is_not_empty_and_cached() {
        let d = tmpdir("thumb");
        let st = Store { dir: d.join("assets") };
        let p = d.join("crate.glb");
        write_mesh(&p, &cube(1.0));
        let r = thumbnail(&st, &p, 64, false).unwrap();
        assert_eq!(r["cached"], false);
        let img = image::open(r["path"].as_str().unwrap()).unwrap().to_rgba8();
        let opaque = img.pixels().filter(|p| p[3] > 200).count();
        assert!(opaque > 64 * 64 / 8, "only {opaque} pixels drawn");
        // shading: top, front and side faces differ in brightness
        let mut shades: Vec<u8> = img.pixels().filter(|p| p[3] == 255).map(|p| p[0]).collect();
        shades.sort();
        shades.dedup();
        assert!(shades.len() >= 3, "{shades:?}");
        // corners stay transparent
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(thumbnail(&st, &p, 64, false).unwrap()["cached"], true);
        // texture thumbnail
        let t = d.join("t.png");
        image::RgbaImage::from_pixel(300, 100, image::Rgba([10, 200, 30, 255])).save(&t).unwrap();
        let r = thumbnail(&st, &t, 64, false).unwrap();
        assert_eq!(r["width"], 64);
    }

    /// Writes docs/images/asset_manager.png: the example cottage, then a scanned-style rock
    /// and its generated LODs (100%, 25%, 6%), each rendered by the thumbnail rasteriser.
    #[test]
    #[ignore]
    fn docs_image() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let d = tmpdir("docs_img");
        let mut rock = sphere(1.0, 64);
        for (p, c) in rock.positions.iter_mut().zip(rock.colors.iter_mut()) {
            let v = Vec3::from(*p);
            let n = 1.0 + 0.18 * (v.x * 3.1).sin() * (v.z * 2.7).cos() + 0.08 * (v.y * 9.0 + v.x * 5.0).sin() + 0.04 * (v.z * 17.0).sin();
            *p = (v * n * Vec3::new(1.3, 0.8, 1.0)).to_array();
            let g = 0.45 + 0.1 * (v.y * 6.0).sin();
            *c = [g * 1.05, g * 0.97, g * 0.85];
        }
        rock.normals.clear();
        rock.complete();
        let rp = d.join("rock.glb");
        write_mesh(&rp, &rock);
        let lods = super::super::lod::generate(&rp, &[0.25, 0.06], None).unwrap();
        let mut tiles = vec![render(&geom::load(&root.join("examples/assets/cottage.gltf")).unwrap(), 320)];
        for l in lods["lods"].as_array().unwrap() {
            let mut g = geom::load(Path::new(l["path"].as_str().unwrap())).unwrap();
            // flat shading shows the triangle reduction
            let mut flat = Geometry::default();
            for t in g.indices.chunks_exact(3) {
                let b = flat.positions.len() as u32;
                for &i in t {
                    flat.positions.push(g.positions[i as usize]);
                    flat.colors.push(g.colors[i as usize]);
                }
                flat.indices.extend_from_slice(&[b, b + 1, b + 2]);
            }
            flat.complete();
            g = flat;
            tiles.push(render(&g, 320));
            println!("lod {} triangles", l["triangles"]);
        }
        let mut sheet = image::RgbaImage::from_pixel(320 * tiles.len() as u32, 320, image::Rgba([38, 42, 48, 255]));
        for (i, t) in tiles.iter().enumerate() {
            image::imageops::overlay(&mut sheet, t, i as i64 * 320, 0);
        }
        sheet.save(root.join("docs/images/asset_manager.png")).unwrap();
    }
}
