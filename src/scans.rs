//! Photo scans of real surfaces (assets/scans, all CC0): one list of sources, one packer (tools/scans/pack.py),
//! one loader for everything that draws with them.
//!
//! A scan is a tileable square of `metres` a side in `assets/scans/<area>/`:
//!
//!   `<name>_c.jpg`  colour (sRGB)
//!   `<name>_s.jpg`  normal x, normal y, height (0 deepest, 255 highest)
//!   `<name>_r.jpg`  roughness, ambient occlusion (any size; optional)
//!   `<name>_m.jpg`  opacity, translucency, roughness, for cut-outs such as leaves (optional)
//!
//! The first row of a picture is the bottom of the surface, so v points up a wall and the normal's y with it.
//! The files are built into the executable (build.rs lists them); assets/scans/SOURCES.json says where each comes
//! from. To add one: an entry there, then `python3 tools/scans/pack.py <area> <name>`.

use rayon::prelude::*;

mod files {
    // pub static FILES: &[(&str, &[u8])]: "<area>/<name>_c.jpg" and its bytes, in name order
    include!(concat!(env!("OUT_DIR"), "/scans.rs"));
}

/// The bytes of a file of assets/scans.
pub fn file(name: &str) -> Option<&'static [u8]> {
    files::FILES.binary_search_by(|(n, _)| (*n).cmp(name)).ok().map(|i| files::FILES[i].1)
}

/// A scan, decoded: `n` x `n` pixels, bottom row first.
pub struct Scan {
    pub n: usize,
    /// red, green, blue (sRGB) and height
    pub color_height: Vec<[u8; 4]>,
    /// normal x, normal y, roughness, ambient occlusion
    pub normal_rough_ao: Vec<[u8; 4]>,
    /// opacity, translucency, roughness
    #[allow(dead_code)]
    pub mask: Option<Vec<[u8; 3]>>,
}

fn picture(name: &str, n: Option<u32>) -> Option<image::RgbImage> {
    let img = image::load_from_memory_with_format(file(name)?, image::ImageFormat::Jpeg).ok()?.into_rgb8();
    let side = n.unwrap_or(img.width());
    Some(if img.dimensions() == (side, side) { img } else { image::imageops::resize(&img, side, side, image::imageops::FilterType::Triangle) })
}

/// Decode a scan, at its own size or at `side` pixels. None: there is no such scan.
///
/// Not over rayon's threads: a bark is loaded by whichever row of its picture asks first while the other rows wait for
/// it. A loader that hands out work picks up one of those rows meanwhile, waits for itself, and every thread stands still.
pub fn load(area: &str, name: &str, side: Option<u32>) -> Option<Scan> {
    let c = picture(&format!("{area}/{name}_c.jpg"), side)?;
    let n = c.width();
    let s = picture(&format!("{area}/{name}_s.jpg"), Some(n))?;
    let r = picture(&format!("{area}/{name}_r.jpg"), Some(n));
    let mask = picture(&format!("{area}/{name}_m.jpg"), Some(n)).map(|m| m.pixels().map(|p| p.0).collect());
    let (c, s) = (c.as_raw(), s.as_raw());
    let count = (n * n) as usize;
    let color_height = (0..count).map(|i| [c[i * 3], c[i * 3 + 1], c[i * 3 + 2], s[i * 3 + 2]]).collect();
    let normal_rough_ao = (0..count)
        .map(|i| {
            let (rough, ao) = r.as_ref().map_or((217, 255), |r| (r.as_raw()[i * 3], r.as_raw()[i * 3 + 1]));
            [s[i * 3], s[i * 3 + 1], rough, ao]
        })
        .collect();
    Some(Scan { n: n as usize, color_height, normal_rough_ao, mask })
}

/// sRGB byte to linear light.
pub fn linear(v: u8) -> f32 {
    let x = v as f32 / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

/// Linear light to an sRGB byte.
pub fn srgb(v: f32) -> u8 {
    let x = v.clamp(0.0, 1.0);
    ((if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }) * 255.0 + 0.5) as u8
}

impl Scan {
    /// The mean colour, linear.
    pub fn mean(&self) -> [f32; 3] {
        let lut: Vec<f32> = (0..=255).map(linear).collect();
        let mut m = [0.0f64; 3];
        for p in &self.color_height {
            for (k, m) in m.iter_mut().enumerate() {
                *m += lut[p[k] as usize] as f64;
            }
        }
        m.map(|x| (x / self.color_height.len() as f64) as f32)
    }

    /// Shift the colours so that their mean is `to` (linear): the surface keeps its pattern and takes the tone the
    /// place asks for.
    pub fn recolour(&mut self, to: [f32; 3]) {
        let m = self.mean();
        let lut: [Vec<u8>; 3] = std::array::from_fn(|k| (0..=255).map(|v| srgb(linear(v) * to[k] / m[k].max(1e-4))).collect());
        self.color_height.par_iter_mut().for_each(|p| {
            for k in 0..3 {
                p[k] = lut[k][p[k] as usize];
            }
        });
    }

    /// As a layer of the generated texture arrays (vegtex.rs, surftex.rs): linear colour and height, normal, roughness
    /// and occlusion. For an array that holds tints, `recolour([0.5; 3])` first.
    #[allow(dead_code)]
    pub fn layer(&self) -> crate::vegtex::Layer {
        let lut: Vec<f32> = (0..=255).map(linear).collect();
        let a = self.color_height.iter().map(|p| [lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize], p[3] as f32 / 255.0]).collect();
        let b = self.normal_rough_ao.iter().map(|p| p.map(|v| v as f32 / 255.0)).collect();
        crate::vegtex::Layer { n: self.n, a, b }
    }
}

/// The side of a scan's square in metres (assets/scans/SOURCES.json).
#[allow(dead_code)]
pub fn metres(area: &str, name: &str) -> Option<f32> {
    static LIST: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../assets/scans/SOURCES.json")).unwrap_or_default());
    LIST[area][name]["metres"].as_f64().map(|m| m as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scan that is packed is on the list of sources with its page and a CC0 licence, every one on the list is
    /// packed, and every one decodes to a square whose normals are level on average.
    #[test]
    fn every_scan_has_a_source_and_loads() {
        let list: serde_json::Value = serde_json::from_str(include_str!("../assets/scans/SOURCES.json")).unwrap();
        let mut listed = std::collections::BTreeSet::new();
        for (area, scans) in list.as_object().unwrap() {
            for (name, e) in scans.as_object().unwrap() {
                assert!(e["licence"].as_str().unwrap().starts_with("CC0"), "{area}/{name}: only CC0 scans may go into the repository");
                assert!(e["page"].as_str().unwrap().starts_with("https://") && e["metres"].as_f64().unwrap() > 0.0, "{area}/{name}");
                let mut s = load(area, name, Some(256)).unwrap_or_else(|| panic!("{area}/{name} is listed but not packed"));
                assert_eq!((s.n, s.color_height.len(), s.normal_rough_ao.len()), (256, 256 * 256, 256 * 256));
                let lean = |k: usize| s.normal_rough_ao.iter().map(|p| p[k] as f64 / 255.0 - 0.5).sum::<f64>() / 65536.0;
                assert!(lean(0).abs() < 0.08 && lean(1).abs() < 0.08, "{area}/{name}: the normals lean {:.2} {:.2}", lean(0), lean(1));
                s.recolour([0.10, 0.08, 0.06]);
                assert!(s.mean().iter().zip([0.10, 0.08, 0.06]).all(|(a, b)| (a / b - 1.0).abs() < 0.15), "{area}/{name}: {:?}", s.mean());
                assert_eq!(metres(area, name), e["metres"].as_f64().map(|m| m as f32));
                assert_eq!(s.layer().a.len(), 65536);
                listed.insert(format!("{area}/{name}"));
            }
        }
        for (f, _) in files::FILES {
            assert!(listed.contains(&f[..f.len() - 6]), "{f} is not in assets/scans/SOURCES.json");
        }
        assert!(load("ground", "no such thing", None).is_none());
    }
}
