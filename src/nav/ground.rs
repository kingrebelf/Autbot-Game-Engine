//! What navigation and maps need to know about a body's surface, behind a small trait
//! so the search code can be tested on synthetic ground and run on worker threads.

use crate::procgen::{BodyData, Stamp, WPos};
use crate::universe::Site;
use glam::{DVec3, Vec3};
use std::sync::Arc;

/// One sample of the surface.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surface {
    /// ground height above the datum, metres
    pub height: f32,
    /// metres of water above the ground (0 on land)
    pub water: f32,
    /// tree cover 0..1
    pub forest: f32,
    /// 0 = broadleaf, 1 = conifer
    pub conifer: f32,
    /// 1 - normal.up
    pub slope: f32,
    pub snow: f32,
    /// bare rock 0..1
    pub rock: f32,
    /// natural ground colour (linear-ish 0..1), as seen from above without trees
    pub color: [f32; 3],
}

pub trait Ground: Sync {
    /// The local frame positions are given in (x east, z south).
    fn site(&self) -> Site;
    /// Height only (the cheap query pathfinding uses most).
    fn height_dir(&self, dir: DVec3) -> f32;
    /// Height, water, cover and colour (maps).
    fn surface_dir(&self, dir: DVec3) -> Surface;
    /// Tree cover at a direction whose height is known.
    fn forest_dir(&self, dir: DVec3, h: f32) -> f32;
    fn sea_level(&self) -> Option<f32>;
    fn height_range(&self) -> (f32, f32);
    fn name(&self) -> String;

    fn height(&self, x: f64, z: f64) -> f32 {
        self.height_dir(self.site().dir(x, z))
    }
    fn surface(&self, x: f64, z: f64) -> Surface {
        self.surface_dir(self.site().dir(x, z))
    }
    fn radius(&self) -> f64 {
        self.site().radius
    }
}

/// A body of the running engine: its compiled terrain, its terrain edits and a site frame.
#[derive(Clone)]
pub struct BodyProbe {
    pub data: Arc<BodyData>,
    pub stamps: Arc<Vec<Stamp>>,
    pub site: Site,
}

impl Ground for BodyProbe {
    fn site(&self) -> Site {
        self.site
    }
    fn height_dir(&self, dir: DVec3) -> f32 {
        self.data.height_dir(dir, &self.stamps)
    }
    fn forest_dir(&self, dir: DVec3, h: f32) -> f32 {
        let d = &self.data;
        let up = dir.as_vec3();
        let n = d.normal_dir(dir, &self.stamps, 1.5);
        let wp = WPos::from_d(dir * d.radius);
        if crate::procgen::cleared(wp, &self.stamps) {
            return 0.0;
        }
        d.forest_density(wp, up, h, 1.0 - n.dot(up))
    }
    fn surface_dir(&self, dir: DVec3) -> Surface {
        let d = &self.data;
        let up = dir.as_vec3();
        let h = d.height_dir(dir, &self.stamps);
        let n = d.normal_dir(dir, &self.stamps, 2.0);
        let slope = (1.0 - n.dot(up)).max(0.0);
        let wp = WPos::from_d(dir * d.radius);
        let water = if d.has_water { (d.sea_level - h).max(0.0) } else { 0.0 };
        let cleared = crate::procgen::cleared(wp, &self.stamps);
        let forest = if water > 0.0 || cleared { 0.0 } else { d.forest_density(wp, up, h, slope) };
        let conifer = if forest > 0.01 { d.conifer_factor(wp, up, h) } else { 0.0 };
        let steep = smooth(0.18, 0.45, slope);
        let (color, snow, rock) = match d.biome_at(wp, up, h, slope) {
            Some(bs) => {
                let grass = mix3(bs.bare.to_array(), bs.grass_tint.to_array(), bs.grass_cover.clamp(0.0, 1.0));
                let rock = (bs.bare_rock + steep).clamp(0.0, 1.0);
                let c = mix3(grass, bs.rock_tint.to_array(), rock);
                let snow = bs.snow.clamp(0.0, 1.0) * (1.0 - steep * 0.6);
                (mix3(c, [0.92, 0.94, 0.97], snow), snow, rock)
            }
            None if d.biome.vegetation => {
                let rel = h - d.zero_level();
                let snow = smooth(d.biome.snow_line[0], d.biome.snow_line[1], rel) * (1.0 - steep * 0.6);
                let grass = mix3([0.33, 0.42, 0.18], [0.45, 0.47, 0.25], smooth(0.0, 600.0, rel));
                let beach = smooth(4.0, 1.0, rel);
                let c = mix3(mix3(grass, [0.76, 0.70, 0.52], beach), [0.42, 0.40, 0.37], steep);
                (mix3(c, [0.92, 0.94, 0.97], snow), snow, steep)
            }
            None => {
                let t = ((h - d.min_height) / (d.max_height - d.min_height).max(1.0)).clamp(0.0, 1.0);
                (mix3(d.biome.tint_a, d.biome.tint_b, t), 0.0, steep)
            }
        };
        Surface { height: h, water, forest, conifer, slope, snow, rock, color }
    }
    fn sea_level(&self) -> Option<f32> {
        self.data.has_water.then_some(self.data.sea_level)
    }
    fn height_range(&self) -> (f32, f32) {
        (self.data.min_height, self.data.max_height)
    }
    fn name(&self) -> String {
        self.data.name.clone()
    }
}

pub fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Analytic ground for tests and previews: rolling hills, a lake, a ridge and a forest band.
pub struct TestGround {
    pub site: Site,
}

impl TestGround {
    pub fn new() -> Self {
        TestGround { site: Site::new(0, 1.0e7, 0.0, 0.0) }
    }
    fn h_local(x: f64, z: f64) -> f32 {
        // hills
        let mut h = 60.0 + 8.0 * ((x * 0.004).sin() + (z * 0.003).cos()) as f32;
        // a lake (bowl) around (300, 0): water out to about 85 m
        let d = ((x - 300.0).powi(2) + z.powi(2)).sqrt();
        if d < 200.0 {
            h -= 80.0 * (1.0 - (d / 200.0) as f32).powf(1.5);
        }
        // a steep ridge (cliff wall) along x = -200 between z -300 and 300, with a pass at z = 0
        let rx = (x + 200.0).abs();
        if rx < 12.0 && z.abs() < 300.0 && z.abs() > 20.0 {
            h += 40.0 * (1.0 - rx as f32 / 12.0);
        }
        h
    }
    fn local(&self, dir: DVec3) -> (f64, f64) {
        let l = self.site.to_local(dir * self.site.radius);
        (l.x, l.z)
    }
}

impl Ground for TestGround {
    fn site(&self) -> Site {
        self.site
    }
    fn height_dir(&self, dir: DVec3) -> f32 {
        let (x, z) = self.local(dir);
        Self::h_local(x, z)
    }
    fn forest_dir(&self, dir: DVec3, _h: f32) -> f32 {
        let (x, _) = self.local(dir);
        if (100.0..200.0).contains(&x) { 0.9 } else { 0.0 }
    }
    fn surface_dir(&self, dir: DVec3) -> Surface {
        let h = self.height_dir(dir);
        let water = (40.0 - h).max(0.0);
        let forest = if water > 0.0 { 0.0 } else { self.forest_dir(dir, h) };
        let (x, z) = self.local(dir);
        let e = 1.0;
        let gx = (Self::h_local(x + e, z) - Self::h_local(x - e, z)) / 2.0;
        let gz = (Self::h_local(x, z + e) - Self::h_local(x, z - e)) / 2.0;
        let n = Vec3::new(-gx, 1.0, -gz).normalize();
        let slope = 1.0 - n.y;
        Surface { height: h, water, forest, conifer: 0.3, slope, snow: 0.0, rock: smooth(0.2, 0.4, slope), color: mix3([0.35, 0.45, 0.2], [0.45, 0.42, 0.38], smooth(0.2, 0.4, slope)) }
    }
    fn sea_level(&self) -> Option<f32> {
        Some(40.0)
    }
    fn height_range(&self) -> (f32, f32) {
        (0.0, 120.0)
    }
    fn name(&self) -> String {
        "Testland".into()
    }
}
