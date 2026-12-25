//! Photographed leaves, needles, flowers and bark (assets/scans/plants, public domain; see SOURCES.json there and
//! tools/scans/plants.py, which cuts them out). `vegtex` puts the photographed leaves on its twigs in place of drawn
//! ones, and wraps the stems in photographed bark. The pictures are part of the executable.
//!
//! A leaf set is a sheet of square cells, one leaf in each: upright, its base at the bottom middle, all of one length.

use glam::{Vec2, Vec3};
use std::sync::OnceLock;

/// Which photographs a leaf is taken from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum LeafSet {
    Oak,
    Birch,
    Beech,
    Maple,
    Shrub,
    Willow,
    /// one narrow, toothed fern leaflet row (a pinna)
    Fern,
    /// a twice-pinnate leaf (jacaranda: also an acacia's, and near enough a bracken's)
    Pinnate,
    /// a spruce twig with its side twigs
    Fir,
    /// a flat spray of soft needles
    Flat,
    Pine,
    Daisy,
    Yellow,
    /// broad ground leaves (dock)
    Dock,
}

struct Sheet {
    cell: usize,
    cols: usize,
    count: usize,
    /// how much of the picture's length is stalk
    stalk: f32,
    /// a leaf with a plain outline, not a twig of needles or leaflets
    broad: bool,
    colour: &'static [u8],
    shape: &'static [u8],
}

macro_rules! sheet {
    ($name:literal, $cell:expr, $cols:expr, $count:expr, $stalk:expr, $broad:expr) => {
        Sheet {
            cell: $cell,
            cols: $cols,
            count: $count,
            stalk: $stalk,
            broad: $broad,
            colour: include_bytes!(concat!("../assets/scans/plants/leaves/", $name, "_c.jpg")),
            shape: include_bytes!(concat!("../assets/scans/plants/leaves/", $name, "_m.jpg")),
        }
    };
}

static SHEETS: [Sheet; 14] = [
    sheet!("oak", 512, 3, 6, 0.03, true),
    sheet!("birch", 512, 2, 4, 0.12, true),
    sheet!("beech", 512, 3, 6, 0.05, true),
    sheet!("maple", 512, 2, 4, 0.33, true),
    sheet!("shrub", 512, 3, 6, 0.10, true),
    sheet!("willow", 512, 3, 3, 0.02, true),
    sheet!("fern", 512, 5, 5, 0.0, false),
    sheet!("pinnate", 1024, 2, 2, 0.12, false),
    sheet!("fir", 1024, 2, 4, 0.0, false),
    sheet!("flat", 1024, 2, 2, 0.0, false),
    sheet!("pine", 1024, 2, 2, 0.0, false),
    sheet!("daisy", 256, 3, 6, 0.0, true),
    sheet!("yellow", 256, 5, 5, 0.0, true),
    sheet!("dock", 512, 2, 4, 0.20, true),
];

/// Pixels inside the rim at which the distance channel is full (RANGE in plants.py).
const RANGE: f32 = 24.0;
/// The leaf fills the cell but for this margin (plants.py: 0.0175 below, 0.965 long).
const FOOT: f32 = 0.0175;
const LONG: f32 = 0.965;

/// One halving of a cell: colour (linear) with the relief's height, and distance (pixels of the full cell) with light let through.
struct Level {
    n: usize,
    col: Vec<[f32; 4]>,
    shp: Vec<[f32; 2]>,
}

pub struct Leaves {
    pub count: usize,
    pub stalk: f32,
    cell: f32,
    /// mean colour of the leaves, linear
    pub mean: Vec3,
    cells: Vec<Vec<Level>>,
}

/// What a photographed leaf looks like at one point.
pub struct Texel {
    pub col: Vec3,
    /// distance to the rim in leaf lengths, positive inside
    pub dist: f32,
    pub through: f32,
    pub height: f32,
}

fn decode(bytes: &[u8]) -> image::RgbImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).expect("a scan built into the engine").to_rgb8()
}

fn linear(v: u8) -> f32 {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| { let s = i as f32 / 255.0; if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } }))[v as usize]
}

impl Leaves {
    fn load(s: &Sheet) -> Leaves {
        let (c, m) = (decode(s.colour), decode(s.shape));
        let n = s.cell;
        let (mut sum, mut w) = (Vec3::ZERO, 0.0f32);
        let mut cells = vec![];
        for k in 0..s.count {
            let (ox, oy) = ((k % s.cols * n) as u32, (k / s.cols * n) as u32);
            let mut l = Level { n, col: Vec::with_capacity(n * n), shp: Vec::with_capacity(n * n) };
            for y in 0..n as u32 {
                for x in 0..n as u32 {
                    let p = c.get_pixel(ox + x, oy + y).0;
                    let q = m.get_pixel(ox + x, oy + y).0;
                    let rgb = Vec3::new(linear(p[0]), linear(p[1]), linear(p[2]));
                    if q[0] > 128 {
                        sum += rgb;
                        w += 1.0;
                    }
                    l.col.push([rgb.x, rgb.y, rgb.z, q[2] as f32 / 255.0]);
                    l.shp.push([(q[0] as f32 / 255.0 - 0.5) * 2.0 * RANGE, q[1] as f32 / 255.0]);
                }
            }
            if s.broad {
                // a broad leaf seen larger than its picture: the JPEG's blocks must not fray its outline
                // (the stalk below it is hardly wider than the brush, and would go)
                let src: Vec<f32> = l.shp.iter().map(|p| p[0]).collect();
                for y in 2..((1.0 - FOOT - s.stalk * LONG) * n as f32) as usize {
                    for x in 2..n - 2 {
                        let mut a = 0.0;
                        for dy in 0..5 {
                            for dx in 0..5 {
                                a += src[(y + dy - 2) * n + x + dx - 2];
                            }
                        }
                        l.shp[y * n + x][0] = a / 25.0;
                    }
                }
            }
            let mut levels = vec![l];
            while levels.last().unwrap().n > 32 {
                let p = levels.last().unwrap();
                let h = p.n / 2;
                let mut q = Level { n: h, col: vec![[0.0; 4]; h * h], shp: vec![[0.0; 2]; h * h] };
                for y in 0..h {
                    for x in 0..h {
                        for i in [(y * 2) * p.n + x * 2, (y * 2) * p.n + x * 2 + 1, (y * 2 + 1) * p.n + x * 2, (y * 2 + 1) * p.n + x * 2 + 1] {
                            for c in 0..4 {
                                q.col[y * h + x][c] += p.col[i][c] * 0.25;
                            }
                            for c in 0..2 {
                                q.shp[y * h + x][c] += p.shp[i][c] * 0.25;
                            }
                        }
                    }
                }
                levels.push(q);
            }
            cells.push(levels);
        }
        Leaves { count: s.count, stalk: s.stalk, cell: n as f32, mean: sum / w.max(1.0), cells }
    }

    /// Leaf `k` at `x` along it (0 the base, 1 the tip) and `y` across, both in leaf lengths, for a picture in which
    /// the leaf is `len` pixels long.
    pub fn at(&self, k: usize, x: f32, y: f32, len: f32) -> Option<Texel> {
        let (u, v) = (0.5 + y * LONG, 1.0 - FOOT - x * LONG);
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let levels = &self.cells[k % self.count];
        let lod = (self.cell * LONG / len.max(1.0)).log2().max(0.0).round() as usize;
        let l = &levels[lod.min(levels.len() - 1)];
        let (px, py) = (u * l.n as f32 - 0.5, v * l.n as f32 - 0.5);
        let (x0, y0) = (px.floor(), py.floor());
        let (fx, fy) = (px - x0, py - y0);
        let ix = |i: f32| i.clamp(0.0, l.n as f32 - 1.0) as usize;
        let (mut c, mut s) = ([0.0f32; 4], [0.0f32; 2]);
        for (dx, dy, w) in [(0.0, 0.0, (1.0 - fx) * (1.0 - fy)), (1.0, 0.0, fx * (1.0 - fy)), (0.0, 1.0, (1.0 - fx) * fy), (1.0, 1.0, fx * fy)] {
            let i = ix(y0 + dy) * l.n + ix(x0 + dx);
            for k in 0..4 {
                c[k] += l.col[i][k] * w;
            }
            for k in 0..2 {
                s[k] += l.shp[i][k] * w;
            }
        }
        Some(Texel { col: Vec3::new(c[0], c[1], c[2]), dist: s[0] / (self.cell * LONG), through: s[1], height: c[3] })
    }

    /// The factor that brings the photographs to the mean colour `want`: their lamp is not the engine's sun. A quarter
    /// of the photographs' own hue is kept.
    pub fn grade(&self, want: Vec3) -> Vec3 {
        // (the drawn leaves' greens were purer than any leaf's: a real one throws back half as much red as green)
        let want = if want.y > want.x && want.x > want.z { want * Vec3::new(1.14, 0.94, 1.25) } else { want };
        let lum = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(1e-4);
        let even = Vec3::splat(lum(want) / lum(self.mean));
        let full = want / self.mean.max(Vec3::splat(1e-4));
        let g = even.lerp(full, 0.75);
        g * (lum(want) / lum(self.mean * g))
    }
}

pub fn leaves(set: LeafSet) -> &'static Leaves {
    static LOADED: [OnceLock<Leaves>; 14] = [const { OnceLock::new() }; 14];
    LOADED[set as usize].get_or_init(|| Leaves::load(&SHEETS[set as usize]))
}

/// A photographed bark, repeating both ways.
pub struct Bark {
    n: usize,
    /// linear colour and roughness
    col: Vec<[f32; 4]>,
    height: Vec<f32>,
}

impl Bark {
    /// `mean`: the bark's colour in the open, linear (the photographs were taken under all kinds of light).
    fn load(name: &str, mean: Vec3) -> Option<Bark> {
        let s = crate::scans::load("plants", name, None)?;
        let n = s.n;
        let mut col: Vec<[f32; 4]> = s.color_height.iter().zip(&s.normal_rough_ao).map(|(p, q)| [linear(p[0]), linear(p[1]), linear(p[2]), q[2] as f32 / 255.0]).collect();
        let height = s.color_height.iter().map(|p| p[3] as f32 / 255.0).collect();
        let sum = col.iter().fold(Vec3::ZERO, |a, p| a + Vec3::new(p[0], p[1], p[2])) / col.len() as f32;
        let lum = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(1e-4);
        let g = Vec3::splat(lum(mean) / lum(sum)).lerp(mean / sum, 0.75);
        for p in &mut col {
            for k in 0..3 {
                p[k] *= g[k];
            }
        }
        Some(Bark { n, col, height })
    }

    /// (colour, height 0..1, roughness)
    pub fn at(&self, u: f32, v: f32) -> (Vec3, f32, f32) {
        let n = self.n as f32;
        let p = Vec2::new(u, v) * n - 0.5;
        let f = p - p.floor();
        let (x0, y0) = (p.x.floor() as i32, p.y.floor() as i32);
        let m = self.n as i32;
        let (mut c, mut h) = ([0.0f32; 4], 0.0);
        for (dx, dy, w) in [(0, 0, (1.0 - f.x) * (1.0 - f.y)), (1, 0, f.x * (1.0 - f.y)), (0, 1, (1.0 - f.x) * f.y), (1, 1, f.x * f.y)] {
            let i = ((y0 + dy).rem_euclid(m) * m + (x0 + dx).rem_euclid(m)) as usize;
            for k in 0..4 {
                c[k] += self.col[i][k] * w;
            }
            h += self.height[i] * w;
        }
        (Vec3::new(c[0], c[1], c[2]), h, c[3].clamp(0.45, 1.0))
    }
}

/// The photographed bark of a surface layer (vegtex::SURF_*), where there is one.
pub fn bark(layer: u32) -> Option<&'static Bark> {
    use crate::vegtex::*;
    macro_rules! b {
        ($name:literal, $r:expr, $g:expr, $b:expr) => {{
            static B: OnceLock<Option<Bark>> = OnceLock::new();
            B.get_or_init(|| Bark::load($name, Vec3::new($r, $g, $b))).as_ref()
        }};
    }
    match layer {
        SURF_OAK => b!("bark_oak", 0.150, 0.132, 0.110),
        SURF_BIRCH => b!("bark_birch", 0.480, 0.462, 0.425),
        SURF_BEECH => b!("bark_beech", 0.165, 0.163, 0.147),
        SURF_MAPLE => b!("bark_maple", 0.170, 0.155, 0.135),
        SURF_PINE => b!("bark_pine", 0.150, 0.108, 0.080),
        SURF_SPRUCE => b!("bark_spruce", 0.140, 0.112, 0.092),
        SURF_PALM => b!("bark_palm", 0.190, 0.168, 0.138),
        SURF_FIG => b!("bark_fig", 0.200, 0.180, 0.150),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_leaf_scan_is_public_domain() {
        let list: serde_json::Value = serde_json::from_str(include_str!("../assets/scans/plants/leaves/SOURCES.json")).unwrap();
        for s in list["scans"].as_array().unwrap() {
            assert!(s["licence"].as_str().unwrap().starts_with("CC0") && s["page"].as_str().unwrap().starts_with("https://"), "{s}");
        }
    }

    #[test]
    fn every_leaf_fills_its_cell_and_stands_on_its_base() {
        for (i, s) in SHEETS.iter().enumerate() {
            let l = Leaves::load(s);
            assert!(l.mean.min_element() > 0.0 && l.mean.max_element() < 0.95, "sheet {i}: mean {:?}", l.mean);
            for k in 0..l.count {
                let inside = |x: f32, y: f32| l.at(k, x, y, 256.0).is_some_and(|t| t.dist > 0.0);
                let grid = |x0: f32, x1: f32| (0..2000).filter(|j| inside(x0 + (x1 - x0) * (j / 100) as f32 / 20.0, (j % 100) as f32 / 100.0 - 0.5)).count();
                assert!(grid(0.0, 1.0) > 40, "sheet {i} leaf {k} is all but empty");
                // (a maple leaf wider than it is long is held by its sides)
                assert!(grid(0.0, 0.12) > 0 && grid(0.75, 1.0) > 0, "sheet {i} leaf {k} does not reach from its base to its tip");
                // nothing runs over the edge into a neighbour's cell
                assert!((0..200).all(|j| !inside(j as f32 / 200.0, -0.514) && !inside(j as f32 / 200.0, 0.514)), "sheet {i} leaf {k} is cut off");
            }
        }
    }

    #[test]
    fn barks_repeat_and_have_relief() {
        for layer in 0..crate::vegtex::SURF_COUNT {
            let Some(b) = bark(layer) else { continue };
            let (lo, hi) = b.height.iter().fold((1.0f32, 0.0f32), |a, h| (a.0.min(*h), a.1.max(*h)));
            assert!(hi - lo > 0.8, "bark {layer} is flat");
            let (a, z) = (b.at(0.0, 0.3), b.at(1.0, 0.3));
            assert!((a.0 - z.0).length() < 1e-3 && (a.1 - z.1).abs() < 1e-3);
        }
    }
}
