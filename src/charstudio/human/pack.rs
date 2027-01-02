//! The packed people data (assets/human/people.bin, written by tools/human/pack_human.py from MakeHuman's CC0
//! assets): the base mesh, its shape targets, garments, hair and their pictures. Everything is read on demand; the
//! file itself is part of the program.
//!
//! Pictures are shared: a generated file names them (`human:<name>`) instead of holding them, and the engine's
//! texture library loads each once however many people wear it (`texture`). A name can carry a recipe:
//!
//! - `skin_<age>_<ancestry>_<sex>[|bald][|shorn][|f<freckles>]`
//! - `eye|r,g,b` (iris colour)
//! - `<garment>|<pattern>|r,g,b|r,g,b` (cloth colour, pattern colour)
//! - `<lash>|soft` (finer lashes)
//! - `cut_<garment>`, `cut_<garment>_n` (a garment's seams, pockets and creases, painted in code: fabric.rs)
//! - `strands` (all hair, beards, brows and lashes: drawn in strands.rs, not packed; pbr.wgsl gives it its colour)
//!
//! Beside the pack lie the maps of the skin's zones and relief, made by tools/human/skin_maps.py: `skin_zones`,
//! `skin_zones2`, `skin_pores` and `skin_lines` (what is in them: entity.wgsl `skin_close`), and `skin_ao`.

use glam::Vec3;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

/// What names a picture of the pack in a generated file.
pub const PREFIX: &str = "human:";

static BIN: &[u8] = include_bytes!("../../../assets/human/people.bin");

/// The maps every skin shares, in the order the shader numbers them (entity.wgsl `pbr_extra`).
pub const SKIN_MAPS: [&str; 4] = ["skin_zones", "skin_zones2", "skin_pores", "skin_lines"];
static SKIN_MAP_FILES: [&[u8]; 4] = [
    include_bytes!("../../../assets/human/skin_zones.png"),
    include_bytes!("../../../assets/human/skin_zones2.png"),
    include_bytes!("../../../assets/human/skin_pores.png"),
    include_bytes!("../../../assets/human/skin_lines.png"),
];

/// How open the skin is at each base vertex, 0 (deep in a nostril) to 1.
pub fn skin_ao() -> &'static [f32] {
    static A: OnceLock<Vec<f32>> = OnceLock::new();
    A.get_or_init(|| {
        let open: Vec<f32> = include_bytes!("../../../assets/human/skin_ao.bin").iter().map(|&x| x as f32 / 255.0).collect();
        // (the lips were measured a little apart: the rim of the lower one, which looks up, counted as open to the whole sky, and shone
        // in the sun as a white line between closed lips. It is as shut in as what lies a few millimetres further in)
        let p = pack();
        let mouth = |q: glam::Vec3| q.x.abs() < 0.34 && (6.50..6.74).contains(&q.y) && q.z > 1.2;
        let round: Vec<usize> = (0..open.len().min(p.base.len())).filter(|&i| !p.ring[i].is_empty() && mouth(p.base[i])).collect();
        let mut out = open.clone();
        for &i in &round {
            for &j in round.iter().filter(|&&j| open[j] < 0.5) {
                let far = p.base[i].distance(p.base[j]);
                out[i] = out[i].min(open[j] + (1.0 - open[j]) * super::rig::sstep(0.012, 0.045, far));
            }
        }
        // (in the corners of the mouth the skin that faces ahead is seen, and as shut in as the gap beside it it was a black hole
        // at either end of every smile)
        let nrm = super::mesh_normals(&p.base, &p.skin_tri);
        for &i in &round {
            let corner = super::rig::sstep(0.17, 0.23, p.base[i].x.abs());
            out[i] = out[i].max(0.62 * corner * super::rig::sstep(0.45, 0.85, nrm[i].z));
        }
        out
    })
}

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    pub tex: String,
    /// per axis: two base vertices and the distance between them the offsets were measured at
    pub scale: [(usize, usize, f32); 3],
    /// the offsets' unit
    pub off: f32,
    /// uv origin and size
    pub uv: [f32; 3],
    #[serde(default)]
    pub sim: String,
}

type Arr = (String, Vec<usize>, usize, usize);
/// width, height, channels, offset, length, mean colour (linear)
type Img = (u32, u32, u32, usize, usize, Vec<f32>);

#[derive(Deserialize)]
struct Head {
    arrays: HashMap<String, Arr>,
    images: HashMap<String, Img>,
    targets: HashMap<String, f32>,
    axes: Vec<String>,
    base_scale: f32,
    rig_names: Vec<String>,
    joints: HashMap<String, Vec<usize>>,
    assets: HashMap<String, Asset>,
    skin_means: HashMap<String, Vec<f32>>,
}

/// The parts every person needs, unpacked once.
pub struct Pack {
    head: Head,
    data: &'static [u8],
    /// MakeHuman's base mesh (decimetres, y up, facing +z)
    pub base: Vec<Vec3>,
    pub rig_b: Vec<[u8; 4]>,
    pub rig_w: Vec<[f32; 4]>,
    /// the skin: base vertex per drawn vertex, uvs, triangles
    pub body_v: Vec<u16>,
    pub body_uv: Vec<[f32; 2]>,
    pub body_tri: Vec<[u32; 3]>,
    /// the skin's triangles over base vertices, and each base vertex's neighbours on it
    pub skin_tri: Vec<[u32; 3]>,
    pub ring: Vec<Vec<u16>>,
}

/// A garment, hairstyle or face part as packed.
pub struct Mesh {
    pub refs: Vec<[u16; 3]>,
    pub w: Vec<[f32; 3]>,
    pub off: Vec<Vec3>,
    /// drawn vertices: which bound vertex, uv
    pub v: Vec<u16>,
    pub uv: Vec<[f32; 2]>,
    pub tri: Vec<[u32; 3]>,
    /// the skin under each bound vertex (empty where the pack does not measure it), and what it covers
    pub near: Vec<[u16; 3]>,
    pub near_w: Vec<[f32; 3]>,
    pub cover: Vec<bool>,
}

pub fn pack() -> &'static Pack {
    static P: OnceLock<Pack> = OnceLock::new();
    P.get_or_init(|| {
        assert_eq!(&BIN[..4], b"AHUM", "assets/human/people.bin is not a people pack");
        let n = u32::from_le_bytes([BIN[4], BIN[5], BIN[6], BIN[7]]) as usize;
        let head: Head = serde_json::from_slice(&inflate(&BIN[8..8 + n])).expect("assets/human/people.bin header");
        let mut p = Pack { head, data: &BIN[8 + n..], base: vec![], rig_b: vec![], rig_w: vec![], body_v: vec![], body_uv: vec![], body_tri: vec![], skin_tri: vec![], ring: vec![] };
        let s = p.head.base_scale;
        p.base = p.i16s("base").chunks_exact(3).map(|c| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) * s).collect();
        p.rig_b = p.bytes("rig/b").chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        p.rig_w = p.bytes("rig/w").chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]].map(|x| x as f32 / 255.0)).collect();
        p.body_v = p.u16s("body/v");
        p.body_uv = planes2(&p.u16s("body/uv")).into_iter().map(|c| c.map(|x| x as f32 / 65535.0)).collect();
        p.body_tri = planes3(&p.u16s("body/tri")).into_iter().map(|c| c.map(|x| x as u32)).collect();
        p.skin_tri = p.body_tri.iter().map(|t| t.map(|i| p.body_v[i as usize] as u32)).collect();
        let mut ring: Vec<Vec<u16>> = vec![vec![]; p.base.len()];
        for t in &p.skin_tri {
            for k in 0..3 {
                for o in [t[(k + 1) % 3], t[(k + 2) % 3]] {
                    let r = &mut ring[t[k] as usize];
                    if !r.contains(&(o as u16)) {
                        r.push(o as u16);
                    }
                }
            }
        }
        p.ring = ring;
        p
    })
}

fn inflate(b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    flate2::read::ZlibDecoder::new(b).read_to_end(&mut out).expect("assets/human/people.bin is damaged");
    out
}

/// (arrays are stored one component after another: they compress better)
fn planes3<T: Copy>(v: &[T]) -> Vec<[T; 3]> {
    let n = v.len() / 3;
    (0..n).map(|i| [v[i], v[n + i], v[2 * n + i]]).collect()
}
fn planes2<T: Copy>(v: &[T]) -> Vec<[T; 2]> {
    let n = v.len() / 2;
    (0..n).map(|i| [v[i], v[n + i]]).collect()
}

impl Pack {
    fn bytes(&self, name: &str) -> Vec<u8> {
        let a = self.head.arrays.get(name).unwrap_or_else(|| panic!("people.bin has no array {name}"));
        inflate(&self.data[a.2..a.2 + a.3])
    }
    fn u16s(&self, name: &str) -> Vec<u16> {
        let b = self.bytes(name);
        let n = b.len() / 2;
        (0..n).map(|i| u16::from_le_bytes([b[i], b[n + i]])).collect()
    }
    fn i16s(&self, name: &str) -> Vec<i16> {
        self.u16s(name).into_iter().map(|x| x as i16).collect()
    }

    /// Add `weight` of a shape target to `v` (nothing where the pack has no such target: the original is empty).
    pub fn add(&self, name: &str, weight: f32, v: &mut [Vec3]) {
        if weight == 0.0 {
            return;
        }
        let Some(&scale) = self.head.targets.get(name) else { return };
        let (idx, d) = (self.u16s(&format!("t/{name}/i")), self.i16s(&format!("t/{name}/d")));
        let n = idx.len();
        let k = scale * weight;
        let mut at = 0u16;
        let mut acc = [0i16; 3];
        for i in 0..n {
            at = at.wrapping_add(idx[i]);
            for (c, a) in acc.iter_mut().enumerate() {
                *a = a.wrapping_add(d[c * n + i]);
            }
            v[at as usize] += Vec3::new(acc[0] as f32, acc[1] as f32, acc[2] as f32) * k;
        }
    }

    /// A slider's shape at `x` (-1 .. 1, a little beyond for the bold).
    pub fn axis(&self, name: &str, x: f32, v: &mut [Vec3]) {
        self.add(&format!("a/{name}{}", if x < 0.0 { "-" } else { "+" }), x.abs(), v);
    }
    /// The sliders only a seed sets.
    pub fn hidden_axes(&self) -> impl Iterator<Item = &str> {
        self.head.axes.iter().map(|s| s.as_str()).filter(|s| s.starts_with("x_"))
    }

    pub fn joint(&self, name: &str, v: &[Vec3]) -> Vec3 {
        let c = self.head.joints.get(name).unwrap_or_else(|| panic!("people.bin has no joint {name}"));
        c.iter().map(|&i| v[i]).sum::<Vec3>() / c.len() as f32
    }
    pub fn rig_names(&self) -> &[String] {
        &self.head.rig_names
    }

    pub fn asset(&self, name: &str) -> &Asset {
        self.head.assets.get(name).unwrap_or_else(|| panic!("people.bin has no asset {name}"))
    }

    pub fn mesh(&self, name: &str) -> Mesh {
        let a = self.asset(name);
        let q = |k: &str| format!("g/{name}/{k}");
        let has = self.head.arrays.contains_key(&q("near"));
        let cover = if has { self.bytes(&q("cover")).iter().flat_map(|b| (0..8).map(move |k| b >> k & 1 == 1)).take(self.base.len()).collect() } else { vec![] };
        Mesh {
            refs: planes3(&self.u16s(&q("ref"))),
            w: planes3(&self.i16s(&q("w"))).into_iter().map(|c| c.map(|x| x as f32 / 8192.0)).collect(),
            off: planes3(&self.i16s(&q("off"))).into_iter().map(|c| Vec3::from(c.map(|x| x as f32)) * a.off).collect(),
            v: self.u16s(&q("v")),
            uv: planes2(&self.u16s(&q("uv"))).into_iter().map(|c| [a.uv[0] + c[0] as f32 / 65535.0 * a.uv[2], a.uv[1] + c[1] as f32 / 65535.0 * a.uv[2]]).collect(),
            tri: planes3(&self.u16s(&q("tri"))).into_iter().map(|c| c.map(|x| x as u32)).collect(),
            near: if has { planes3(&self.u16s(&q("near"))) } else { vec![] },
            near_w: if has { planes3(&self.bytes(&q("nb"))).into_iter().map(|c| c.map(|x| x as f32 / 255.0)).collect() } else { vec![] },
            cover,
        }
    }

    pub fn has_image(&self, name: &str) -> bool {
        self.head.images.contains_key(name)
    }
    fn mean(&self, name: &str) -> [f32; 3] {
        match self.head.images.get(name).map(|i| i.5.as_slice()) {
            Some([r, g, b, ..]) => [*r, *g, *b],
            Some([l]) => [*l; 3],
            _ if name == "cut_jeans" => [0.56; 3],
            _ if name.starts_with("cut_") => [0.92; 3],
            _ => [1.0; 3],
        }
    }
    /// A skin's own colour on the arms, on the face and on the forehead (medians, linear).
    pub fn skin_mean(&self, name: &str) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let m = &self.head.skin_means[name.trim_start_matches("skin_")];
        ([m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]])
    }

    fn jpeg(&self, name: &str) -> Option<image::DynamicImage> {
        let i = self.head.images.get(name)?;
        image::load_from_memory_with_format(&self.data[i.3..i.3 + i.4], image::ImageFormat::Jpeg).ok()
    }
}

fn floats<const N: usize>(s: &str) -> Option<[f32; N]> {
    let v: Vec<f32> = s.split(',').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    v.try_into().ok()
}

/// A colour as it is written in a texture's name.
pub fn color_name(c: [f32; 3]) -> String {
    let r = |x: f32| (x * 500.0).round() / 500.0;
    format!("{},{},{}", r(c[0]), r(c[1]), r(c[2]))
}

/// The mean colour (linear) of a texture by name, without making it.
pub fn mean_color(name: &str) -> [f32; 3] {
    let mut parts = name.split('|');
    let base = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    if base.starts_with("skin_") && !base.ends_with("_n") {
        return pack().skin_mean(base).1;
    }
    if let [_, a, b] = rest[..]
        && let (Some(a), Some(b)) = (floats::<3>(a), floats::<3>(b))
    {
        return [0, 1, 2].map(|i| a[i] * 0.65 + b[i] * 0.35);
    }
    pack().mean(base)
}

fn srgb_lut() -> &'static ([f32; 256], Vec<u8>) {
    static L: OnceLock<([f32; 256], Vec<u8>)> = OnceLock::new();
    L.get_or_init(|| {
        let to = std::array::from_fn(|i| crate::vehicle::materials::srgb_to_linear(i as f32 / 255.0));
        let from = (0..4096)
            .map(|i| {
                let x = i as f32 / 4095.0;
                let v = if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
                (v * 255.0 + 0.5) as u8
            })
            .collect();
        (to, from)
    })
}
fn enc(x: f32) -> u8 {
    srgb_lut().1[(x.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]
}
fn dec(x: u8) -> f32 {
    srgb_lut().0[x as usize]
}

/// A picture by name (see the module's notes), RGBA8. None for a name the pack cannot make.
pub fn texture(name: &str) -> Option<image::RgbaImage> {
    let p = pack();
    let mut parts = name.split('|');
    let base = parts.next()?;
    let args: Vec<&str> = parts.collect();
    if let Some(i) = SKIN_MAPS.iter().position(|m| *m == base) {
        let mut im = image::load_from_memory_with_format(SKIN_MAP_FILES[i], image::ImageFormat::Png).ok()?.to_rgba8();
        if i == 1 {
            // (its third channel says where the photographs hold the eye: a round patch that lay over the upper lid as
            // well, and gave every closed eye the mauve of wet flesh. All but the lid's very edge is skin)
            let size = im.width();
            for (x, y, c) in im.enumerate_pixels_mut().filter(|(_, _, c)| c.0[2] > 0) {
                let t = mask_at(lid_map(), size, x, y);
                c.0[2] = (c.0[2] as f32 * (1.0 - super::rig::sstep(0.06, 0.30, t) * (1.0 - super::rig::sstep(0.94, 1.0, t)))) as u8;
            }
        }
        return Some(im);
    }
    if base.starts_with("cut_") {
        return super::fabric::picture(base);
    }
    if base.starts_with("skin_") && !base.ends_with("_n") {
        return skin(p, base, &args);
    }
    if base.starts_with("skin_") {
        return skin_relief(p, base);
    }
    if base == "strands" {
        return Some(super::strands::atlas());
    }
    if base == "teeth" {
        return teeth(p);
    }
    if base == "eye" {
        return eye(p, args.first().and_then(|a| floats(a)));
    }
    if args[..] == ["soft"] {
        // finer strands: a man's or a child's lashes
        let mut im = texture(base)?;
        im.pixels_mut().for_each(|c| c.0[3] = (c.0[3] as f32 * 0.55) as u8);
        return Some(im);
    }
    if let [pattern, a, b] = args[..] {
        return patterned(p, base, pattern, floats(a)?, floats(b)?);
    }
    // a cut-out: the strands' lightness (white where the pack has none) and the alpha map beside it
    if let Some(a) = p.jpeg(&format!("{base}_a")) {
        let a = a.to_luma8();
        let c = p.jpeg(base).map(|c| c.to_rgb8());
        return Some(image::RgbaImage::from_fn(a.width(), a.height(), |x, y| {
            let c = c.as_ref().map_or([255; 3], |c| c.get_pixel(x, y).0);
            image::Rgba([c[0], c[1], c[2], a.get_pixel(x, y).0[0]])
        }));
    }
    p.jpeg(base).map(|i| i.to_rgba8())
}

/// The teeth and gums: cut apart they lie as islands on black, and in the smaller copies of the picture, which are all one
/// sees of a mouth, that black ran into them from every side (a row of teeth looked like a comb). It is filled with the
/// colour of the nearest island.
fn teeth(p: &Pack) -> Option<image::RgbaImage> {
    let mut im = p.jpeg("teeth")?.to_rgba8();
    let (w, h) = (im.width() as i32, im.height() as i32);
    let at = |x: i32, y: i32| (y.rem_euclid(h) * w + x.rem_euclid(w)) as usize;
    // (the islands' own rims are dark already, by the picture's compression: they count as black)
    let lit: Vec<bool> = im.pixels().map(|c| *c.0[..3].iter().max().unwrap() > 48).collect();
    let mut from: Vec<Option<usize>> = (0..w * h).map(|i| (-1..=1).all(|d| lit[at(i % w + d, i / w)] && lit[at(i % w, i / w + d)]).then_some(i as usize)).collect();
    let mut edge: std::collections::VecDeque<i32> = (0..w * h).filter(|&i| from[i as usize].is_some()).collect();
    while let Some(i) = edge.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let j = at(i % w + dx, i / w + dy);
            if from[j].is_none() {
                from[j] = from[i as usize];
                edge.push_back(j as i32);
            }
        }
    }
    let old: Vec<[u8; 4]> = im.pixels().map(|c| c.0).collect();
    for (c, f) in im.pixels_mut().zip(from) {
        let o = old[f?];
        // (and the shade painted into the teeth, for a mouth lit from nowhere, is too deep: the engine has its own)
        let grey = o[0].abs_diff(o[1]) < 26;
        c.0 = if grey { o.map(|v| (v as f32 * 0.55 + 175.0 * 0.45) as u8) } else { o };
        c.0[3] = 255;
    }
    Some(im)
}

/// A small mask read between its texels, for a picture `size` across.
fn mask_at(m: &image::GrayImage, size: u32, x: u32, y: u32) -> f32 {
    let k = m.width() as f32 / size as f32;
    let (fx, fy) = (((x as f32 + 0.5) * k - 0.5).max(0.0), ((y as f32 + 0.5) * k - 0.5).max(0.0));
    let (x0, y0) = (fx as u32, fy as u32);
    let (x1, y1) = ((x0 + 1).min(m.width() - 1), (y0 + 1).min(m.height() - 1));
    let (tx, ty) = (fx.fract(), fy.fract());
    let g = |x, y| m.get_pixel(x, y).0[0] as f32 / 255.0;
    (g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx) * (1.0 - ty) + (g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx) * ty
}

/// Where the skin of the upper lids lies in the pictures of the skin: 1 at the lid's edge, falling to 0 where a blink no
/// longer moves it. (The people were photographed with open eyes: these few texels hold the edge of the iris and lashes,
/// and a closing lid pulls them out to four times their height.)
fn lid_map() -> &'static image::GrayImage {
    static M: OnceLock<image::GrayImage> = OnceLock::new();
    M.get_or_init(|| {
        const N: u32 = 2048;
        let p = pack();
        let d = super::face::movement("blink");
        let most = d.iter().map(|v| -v.y).fold(1e-6, f32::max);
        let t: Vec<f32> = d.iter().map(|v| (-v.y / most).clamp(0.0, 1.0)).collect();
        let mut im = image::GrayImage::new(N, N);
        for tri in &p.body_tri {
            let k = tri.map(|i| t[p.body_v[i as usize] as usize]);
            if k.iter().all(|x| *x < 0.004) {
                continue;
            }
            let [a, b, c] = tri.map(|i| p.body_uv[i as usize].map(|x| x * N as f32 - 0.5));
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            if area.abs() < 1e-6 {
                continue;
            }
            let lo = [0, 1].map(|j| a[j].min(b[j]).min(c[j]).floor().max(0.0) as u32);
            let hi = [0, 1].map(|j| (a[j].max(b[j]).max(c[j]).ceil() as u32).min(N - 1));
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    let q = [x as f32, y as f32];
                    let wb = ((q[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (q[1] - a[1])) / area;
                    let wc = ((b[0] - a[0]) * (q[1] - a[1]) - (q[0] - a[0]) * (b[1] - a[1])) / area;
                    let wa = 1.0 - wb - wc;
                    if wa.min(wb).min(wc) >= -0.01 {
                        let v = ((wa * k[0] + wb * k[1] + wc * k[2]).clamp(0.0, 1.0) * 255.0) as u8;
                        let c = im.get_pixel_mut(x, y);
                        c.0[0] = c.0[0].max(v);
                    }
                }
            }
        }
        // (a little over its edge, which is read between two texels)
        for _ in 0..3 {
            let o = im.clone();
            for (x, y, c) in im.enumerate_pixels_mut().filter(|(x, y, c)| c.0[0] == 0 && *x > 0 && *y > 0 && *x < N - 1 && *y < N - 1) {
                let m = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].map(|(i, j)| o.get_pixel(i, j).0[0]).into_iter().max().unwrap_or(0);
                if m > 100 {
                    c.0[0] = m;
                }
            }
        }
        im
    })
}

/// The photographs' relief. It was read off their lightness, so it holds folds and lines, but also every mottle and the
/// stubble of shaved heads as bumps: it is halved on the face (skin_close adds the pores) and taken off the scalp.
fn skin_relief(p: &Pack, base: &str) -> Option<image::RgbaImage> {
    let mut im = p.jpeg(base)?.to_rgba8();
    let m = p.jpeg("scalp")?.to_luma8();
    let size = im.width();
    for (x, y, c) in im.enumerate_pixels_mut() {
        let stray = stray_hair(size, x, y);
        let k = 0.5 * (1.0 - 0.94 * mask_at(&m, size, x, y)) * (1.0 - 0.9 * stray[0].max(stray[1])) * (1.0 - super::rig::sstep(0.05, 0.3, mask_at(lid_map(), size, x, y)));
        for i in 0..2 {
            c.0[i] = (127.5 + (c.0[i] as f32 - 127.5) * k).round() as u8;
        }
    }
    Some(im)
}

/// Where the photographed people's own hair shows outside the scalp's mask: across the nape below the hairline, and before
/// the ear. Everybody had that stubble in spots on the neck and a dark smudge at the temple, whatever hair was their own.
fn stray_hair(size: u32, x: u32, y: u32) -> [f32; 2] {
    let step = super::rig::sstep;
    let k = 2048.0 / size as f32;
    let (x, y) = ((x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
    let (left, y) = (y > HEAD_MID, if y > HEAD_MID { 2.0 * HEAD_MID - y } else { y });
    // (the mouth's island begins right beside the one half)
    let from = if left { 366.0 } else { 300.0 };
    let nape = step(1500.0, 1540.0, x) * step(1925.0, 1885.0, x) * step(from, from + 12.0, y) * step(740.0, 690.0, y);
    let r = (((x - TEMPLE[0]) / 62.0).powi(2) + ((y - TEMPLE[1]) / 46.0).powi(2)).sqrt();
    [nape, 0.9 * step(1.0, 0.55, r)]
}
/// The line in the skins' pictures (2,048 across) about which the head's two halves mirror, and the middle of a temple.
const HEAD_MID: f32 = 1057.0;
const TEMPLE: [f32; 2] = [1697.0, 846.0];

/// Paints over that hair with the skin around it. `fore` is what the scalp was painted with.
fn clear_stray_hair(im: &mut image::RgbaImage, fore: [f32; 3]) {
    let size = im.width();
    let k = size as f32 / 2048.0;
    let old = im.clone();
    // the mean colour about a place of the picture
    let mean = |x: f32, y: f32, rx: i32, ry: i32| {
        let mut s = [0.0; 3];
        for j in -4..=4 {
            for i in -4..=4 {
                let at = |v: f32, r: i32, n: i32| (((v + (r * n) as f32 / 4.0) * k) as i32).clamp(0, size as i32 - 1) as u32;
                let c = old.get_pixel(at(x, rx, i), at(y, ry, j)).0;
                (0..3).for_each(|a| s[a] += dec(c[a]) / 81.0);
            }
        }
        s
    };
    let neck: Vec<[f32; 3]> = (0..size).map(|y| mean(1942.0, (y as f32 + 0.5) / k, 16, 20)).collect();
    let around = [false, true].map(|left| {
        (0..20).map(|i| i as f32 / 20.0 * std::f32::consts::TAU).map(|a| [TEMPLE[0] + 74.0 * a.cos(), TEMPLE[1] + 55.0 * a.sin()]).map(|[x, y]| [x, if left { 2.0 * HEAD_MID - y } else { y }]).map(|[x, y]| ([x, y], mean(x, y, 6, 6))).collect::<Vec<_>>()
    });
    for (x, y, c) in im.enumerate_pixels_mut() {
        if (x as f32) < 1490.0 * k {
            continue;
        }
        let (px, py) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
        let [nape, temple] = stray_hair(size, x, y);
        if nape > 0.0 {
            let t = super::rig::sstep(1740.0, 1900.0, px);
            let n = 1.0 + noise(x, y, 5) * 0.03 + noise(x / 9, y / 9, 6) * 0.03;
            (0..3).for_each(|i| c.0[i] = enc(dec(c.0[i]) * (1.0 - nape) + (fore[i] + (neck[y as usize][i] - fore[i]) * t) * n * nape));
        }
        if temple > 0.0 {
            let (mut s, mut all) = ([0.0; 3], 0.0);
            for (q, v) in &around[(py > HEAD_MID) as usize] {
                let w = 1.0 / ((q[0] - px).powi(2) + (q[1] - py).powi(2)).max(1.0);
                all += w;
                (0..3).for_each(|i| s[i] += v[i] * w);
            }
            let n = 1.0 + noise(x, y, 5) * 0.03;
            (0..3).for_each(|i| c.0[i] = enc(dec(c.0[i]) * (1.0 - temple) + s[i] / all * n * temple));
        }
    }
}

/// How far a skin's flush is drawn towards its own forehead's colour (`skin`).
pub fn calm(base: &str) -> f32 {
    if base.starts_with("skin_old") {
        0.65
    } else if base.starts_with("skin_middleage") {
        0.5
    } else {
        0.35
    }
}

/// What a bare scalp has over one even colour, by channel: clouds of blood a thumb and a fingertip wide, pores, and on the old
/// brown spots. Painted in one colour it was a cap of plastic that began at the forehead. Places are in 2,048ths.
fn scalp_tone(x: f32, y: f32, grain: f32, old: bool) -> [f32; 3] {
    let n = |d: f32, q: u32| smooth_noise(x / d, y / d, 0, q) * 2.0 - 1.0;
    // (redder than the forehead it goes on from: the shader takes what has no blood marked in it for bone, and paints it yellow)
    let blood = 0.22 + 0.15 * n(74.0, 41) + 0.13 * n(27.0, 42) + 0.07 * n(9.0, 43);
    let fine = 1.0 + 0.030 * n(3.2, 44) + 0.025 * grain + 0.035 * n(120.0, 45);
    let spot = if old { super::rig::sstep(0.56, 0.78, n(15.0, 46)) * super::rig::sstep(-0.2, 0.4, n(90.0, 47)) * 0.26 } else { 0.0 };
    [[0.08, 0.35], [0.66, 0.75], [0.52, 1.0]].map(|[b, s]| 0.985 * fine * (-blood * b - spot * s).exp())
}

/// Where hair still grows on a bald head, 0..1: from above the ears round the back, down to the nape.
fn shorn(x: f32, y: f32) -> f32 {
    let step = super::rig::sstep;
    let out = (y - HEAD_MID).abs();
    let wave = 14.0 * (smooth_noise(x / 40.0, y / 40.0, 0, 51) - 0.5);
    let top = 1625.0 - 0.27 * (out - 289.0) + wave;
    let low = 1690.0 + 105.0 * step(300.0, 400.0, out) + wave;
    step(top, top + 60.0, x) * step(low + 30.0, low, x) * step(205.0, 265.0, out + wave) * step(790.0, 740.0, out)
}

/// A skin with its painted scalp taken off (bald) and freckles put on.
fn skin(p: &Pack, base: &str, args: &[&str]) -> Option<image::RgbaImage> {
    let mut im = p.jpeg(base)?.to_rgba8();
    let size = im.width();
    let at = |m: &image::GrayImage, x: u32, y: u32| mask_at(m, size, x, y);
    let fore = p.skin_mean(base).2;
    // the photographed people were flushed in patches, the old ones most: their colour is drawn towards the face's
    // own, keeping how light each place is (but for the lips)
    let calm = calm(base);
    let zones = image::load_from_memory_with_format(SKIN_MAP_FILES[0], image::ImageFormat::Png).ok()?.to_rgba8();
    let lips = image::GrayImage::from_fn(zones.width(), zones.height(), |x, y| image::Luma([zones.get_pixel(x, y).0[1]]));
    let light = |c: [f32; 3]| 0.3 * c[0] + 0.6 * c[1] + 0.1 * c[2];
    let lf = light(fore).max(1e-3);
    for (x, y, c) in im.enumerate_pixels_mut() {
        // (the grey cloth painted on every skin is not skin)
        let spread = c.0[0].max(c.0[1]).max(c.0[2]) - c.0[0].min(c.0[1]).min(c.0[2]);
        let k = calm * (1.0 - at(&lips, x, y)) * ((spread as f32 - 24.0) / 14.0).clamp(0.0, 1.0);
        let v = [0, 1, 2].map(|i| dec(c.0[i]));
        let l = light(v) / lf;
        for i in 0..3 {
            c.0[i] = enc(v[i] + (fore[i] * l - v[i]) * k);
        }
    }
    // the upper lids: their own thin skin, a little darker and redder than the forehead, with the fold they close from
    let lids = lid_map();
    let step = super::rig::sstep;
    for (x, y, c) in im.enumerate_pixels_mut() {
        let t = at(lids, x, y);
        if t < 0.03 {
            continue;
        }
        let n = 1.0 + 0.05 * noise(x, y, 11) + 0.05 * noise(x / 3, y / 3, 12);
        let fold = 1.0 - 0.24 * (-((t - 0.20) / 0.07).powi(2)).exp();
        let edge = 1.0 - 0.30 * step(0.86, 0.99, t);
        let k = 0.92 * step(0.05, 0.32, t);
        for (i, tone) in [0.90, 0.80, 0.77].iter().enumerate() {
            let v = dec(c.0[i]);
            c.0[i] = enc((v + (fore[i] * tone * n - v) * k) * fold * edge);
        }
    }
    for a in args {
        if *a == "bald" {
            let m = p.jpeg("scalp")?.to_luma8();
            for y in 0..size {
                for x in 0..size {
                    let k = at(&m, x, y);
                    if k > 0.004 {
                        let c = im.get_pixel_mut(x, y);
                        let tone = scalp_tone(x as f32 * 2048.0 / size as f32, y as f32 * 2048.0 / size as f32, noise(x, y, 5), base.starts_with("skin_old"));
                        for i in 0..3 {
                            let s = fore[i] * tone[i];
                            c.0[i] = enc(dec(c.0[i]) * (1.0 - k) + s * k);
                        }
                    }
                }
            }
            clear_stray_hair(&mut im, fore);
        } else if *a == "shorn" {
            // what still grows on a bald head, shaved: a horseshoe of grey shade round its sides and back, of single dots
            for (x, y, c) in im.enumerate_pixels_mut() {
                let k = shorn(x as f32 * 2048.0 / size as f32, y as f32 * 2048.0 / size as f32);
                if k > 0.01 {
                    let dot = if rnd(x / 2, y / 2, 31) > 0.62 { 1.0 } else { 0.45 };
                    let v = [0, 1, 2].map(|i| dec(c.0[i]));
                    let l = light(v);
                    for (i, tone) in [0.66, 0.68, 0.73].iter().enumerate() {
                        c.0[i] = enc(v[i] + (l * tone - v[i]) * (0.46 * k * dot));
                    }
                }
            }
        } else if let Some(f) = a.strip_prefix('f').and_then(|x| x.parse::<f32>().ok()) {
            let m = p.jpeg("freckle")?.to_luma8();
            // spots of a millimetre or so, thrown over a grid
            let cell = 7u32;
            for cy in 0..size / cell {
                for cx in 0..size / cell {
                    let (r0, r1, r2, r3) = (rnd(cx, cy, 1), rnd(cx, cy, 2), rnd(cx, cy, 3), rnd(cx, cy, 4));
                    let (px, py) = ((cx as f32 + r0) * cell as f32, (cy as f32 + r1) * cell as f32);
                    let k = at(&m, (px as u32).min(size - 1), (py as u32).min(size - 1)) * f;
                    if r2 > k * 0.85 {
                        continue;
                    }
                    let r = 0.8 + 1.9 * r3 * r3 * r3;
                    let deep = 0.30 + 0.35 * rnd(cx, cy, 5);
                    for y in (py - r - 1.0).max(0.0) as u32..=((py + r + 1.0) as u32).min(size - 1) {
                        for x in (px - r - 1.0).max(0.0) as u32..=((px + r + 1.0) as u32).min(size - 1) {
                            let d = ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).sqrt();
                            let a = (1.0 - (d / r).powi(2)).max(0.0) * deep;
                            let c = im.get_pixel_mut(x, y);
                            for (i, t) in [0.62, 0.42, 0.30].iter().enumerate() {
                                c.0[i] = enc(dec(c.0[i]) * (1.0 - a * (1.0 - t)));
                            }
                        }
                    }
                }
            }
        }
    }
    Some(im)
}

fn rnd(x: u32, y: u32, s: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}
fn noise(x: u32, y: u32, s: u32) -> f32 {
    rnd(x, y, s) * 2.0 - 1.0
}

/// Noise in 0..1 between lattice points; x repeats every `wrap` (0: does not).
fn smooth_noise(x: f32, y: f32, wrap: u32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let at = |i: f32, j: f32| {
        let i = if wrap > 0 { (i as i32).rem_euclid(wrap as i32) } else { i as i32 };
        rnd((i + 4096) as u32, (j as i32 + 4096) as u32, seed)
    };
    (at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx) * (1.0 - ty) + (at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx) * ty
}

/// MakeHuman's white of the eye with an iris painted in: fibres that run out from the pupil and cross, a collarette
/// where the two muscles meet, darker pits between the fibres, amber round the pupil and a soft dark rim. Flat and
/// without a highlight: the shader puts it behind the cornea and lights it.
fn eye(p: &Pack, color: Option<[f32; 3]>) -> Option<image::RgbaImage> {
    let mut im = p.jpeg("eye")?.to_rgba8();
    let Some(color) = color else { return Some(im) };
    let s = im.width() as f32;
    let step = |a: f32, b: f32, x: f32| super::rig::sstep(a, b, x);
    // (named eye colours are what people call them; irises are greyer, and pale ones lighter than their name)
    let grey = color.iter().sum::<f32>() / 3.0;
    let keep = 0.48 - 0.16 * step(0.0, 0.1, color[2] - color[0]);
    let color = color.map(|c| (c * keep + grey * (1.0 - keep)) * 0.8);
    // blue and grey irises have hardly any amber, green and hazel ones the most
    let amber = 0.25 + 0.5 * step(0.0, 0.08, color[1] - color[2]);
    let tau = std::f32::consts::TAU;
    for (which, (cx, cy)) in EYE_CENTRES.into_iter().enumerate() {
        let (cx, cy, r, seed) = (cx * s, cy * s, IRIS_R * s, 40 + 20 * which as u32);
        for y in (cy - r * 1.25) as u32..(cy + r * 1.25) as u32 {
            for x in (cx - r * 1.25) as u32..(cx + r * 1.25) as u32 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / r, (y as f32 + 0.5 - cy) / r);
                let d = (dx * dx + dy * dy).sqrt();
                let k = 1.0 - step(0.93, 1.12, d);
                let c = im.get_pixel_mut(x, y);
                if k > 0.0 {
                    let a = dy.atan2(dx) / tau + 0.5;
                    // fibres: ridges round the circle that wander as they run outwards
                    let ridge = |n: u32, drift: f32, long: f32, q: u32| {
                        let w = (smooth_noise(a * 18.0, d * 3.0, 18, seed + q) - 0.5) * drift;
                        1.0 - (smooth_noise(a * n as f32 + w, d * long, n, seed + q + 1) * 2.0 - 1.0).abs()
                    };
                    let fibre = 0.5 * ridge(46, 2.6, 3.0, 1).powi(2) + 0.35 * ridge(92, 3.0, 5.0, 3).powi(2) + 0.25 * ridge(170, 3.0, 9.0, 5);
                    let edge = 0.52 + 0.09 * (smooth_noise(a * 11.0, 0.0, 11, seed + 7) - 0.5);
                    let collar = (-((d - edge) / 0.045).powi(2)).exp();
                    let inner = 1.0 - step(edge - 0.03, edge + 0.05, d);
                    // pits, mostly just outside the collarette
                    let pit = step(0.70, 0.86, smooth_noise(a * 13.0, d * 6.0, 13, seed + 8)) * step(edge, edge + 0.08, d) * (1.0 - step(0.78, 0.9, d));
                    let pupil = step(0.27, 0.315, d);
                    let rim = 1.0 - 0.82 * step(0.74, 0.985, d).powf(1.6);
                    let warm = amber * (inner * 0.8 + 0.25 * (1.0 - step(0.5, 0.8, d)) * smooth_noise(a * 9.0, d * 4.0, 9, seed + 9));
                    let light = (0.45 + 0.95 * fibre + 0.45 * collar) * (1.0 - 0.55 * pit) * (1.0 - 0.25 * inner);
                    let own = [0.24, 0.135, 0.045].map(|v| v * (0.35 + 2.6 * grey).min(1.0));
                    for i in 0..3 {
                        let v = (color[i] * (1.0 - warm) + own[i] * warm) * light * rim * pupil + 0.0015;
                        c.0[i] = enc(dec(c.0[i]) * (1.0 - k) + v * k);
                    }
                }
            }
        }
    }
    Some(im)
}
/// Where the two irises lie in the eye texture, and their radius (fractions of its side).
pub const EYE_CENTRES: [(f32, f32); 2] = [(0.7105, 0.2965), (0.2905, 0.7100)];
pub const IRIS_R: f32 = 0.118;

/// A garment's own shading dyed in two colours by a pattern.
fn patterned(p: &Pack, base: &str, pattern: &str, a: [f32; 3], b: [f32; 3]) -> Option<image::RgbaImage> {
    let im = p.jpeg(base)?.to_rgb8();
    let (w, h) = im.dimensions();
    let stripe = p.jpeg(&format!("{base}_stripe")).map(|s| s.to_luma8());
    let mask = p.jpeg(&format!("{base}_mask")).map(|s| s.to_luma8());
    let knit = if pattern == "knit" { p.jpeg("knit").map(|k| k.to_luma8()) } else { None };
    // (tiling cloth must repeat; a garment's own picture spans about 1.2 m)
    let tile = matches!(base, "fabric" | "leather" | "knit");
    let mean = p.mean(base);
    let l = mean.iter().sum::<f32>() / 3.0;
    let band = |x: f32, period: f32, duty: f32| -> f32 {
        let t = (x / period).rem_euclid(1.0);
        ((duty - (t - 0.5).abs() * 2.0) * period * 0.25 + 0.5).clamp(0.0, 1.0)
    };
    let (n_check, n_stripe) = if tile { (4.0, 6.0) } else { (13.0, 40.0) };
    let (pc, ps) = (w as f32 / n_check, w as f32 / n_stripe);
    Some(image::RgbaImage::from_fn(w, h, |x, y| {
        let c = im.get_pixel(x, y).0;
        let shade = c.map(|v| dec(v) / l.max(0.05));
        let (fx, fy) = (x as f32, y as f32);
        let t = if let Some(m) = &mask {
            m.get_pixel(x, y).0[0] as f32 / 255.0
        } else {
            match pattern {
                "stripes" => match &stripe {
                    Some(s) => s.get_pixel(x, y).0[0] as f32 / 255.0,
                    None => band(if tile { fx } else { fy }, ps * 2.0, 0.5),
                },
                "check" => {
                    // a twill weave of two bands and a thin over-check
                    let tw = ((x + y) / 2 % 2) as f32;
                    let (u, v) = (band(fx, pc, 0.45), band(fy, pc, 0.45));
                    let over = band(fx + pc * 0.5, pc, 0.06).max(band(fy + pc * 0.5, pc, 0.06));
                    (u * (0.35 + 0.3 * tw) + v * (0.65 - 0.3 * tw)).min(1.0).max(over * 0.8)
                }
                _ => 0.0,
            }
        };
        let k = knit.as_ref().map_or(1.0, |k| dec(k.get_pixel(x * 2 % k.width(), y * 2 % k.height()).0[0]) / 0.45);
        let o = [0, 1, 2].map(|i| enc((a[i] * (1.0 - t) + b[i] * t) * shade[i] * k));
        image::Rgba([o[0], o[1], o[2], 255])
    }))
}

/// A picture as a file, for a copy other programs can open.
pub fn encoded(name: &str) -> Option<(Vec<u8>, &'static str)> {
    let p = pack();
    if let Some(i) = p.head.images.get(name)
        && name != "teeth"
        && !p.head.images.contains_key(&format!("{name}_a"))
    {
        return Some((p.data[i.3..i.3 + i.4].to_vec(), "image/jpeg"));
    }
    let mut im = texture(name)?;
    if name == "strands" {
        // (other programs know a picture that is multiplied by the hair's colour: how light each strand is)
        for p in im.pixels_mut() {
            let l = (p.0[0] as f32 * 1.37).min(255.0) as u8;
            p.0 = [l, l, l, p.0[3]];
        }
    }
    let mut out = std::io::Cursor::new(vec![]);
    if im.pixels().any(|p| p.0[3] < 255) {
        im.write_to(&mut out, image::ImageFormat::Png).ok()?;
        return Some((out.into_inner(), "image/png"));
    }
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode_image(&image::DynamicImage::ImageRgba8(im).to_rgb8()).ok()?;
    Some((out.into_inner(), "image/jpeg"))
}
