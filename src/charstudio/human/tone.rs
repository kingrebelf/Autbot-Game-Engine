//! Skin colour: two pigments over a scattering dermis, then the variation that makes skin read as skin.
//!
//! Albedo comes from a melanin and a haemoglobin concentration, each absorbing more of some colours than others
//! (melanin most in the blue, blood most in the green): R = base * exp(-(c_m * s_m + c_h * s_h)). On top go the
//! places that are redder (lips, cheeks, nose, ears, knuckles, knees), darker (under the eyes, creases) or
//! lighter (nails, palms), fine mottling, freckles, age spots and wrinkle lines with `weathering`, and stubble.

use super::body::Body;
use super::profile::Resolved;
use glam::Vec3;

fn hash(x: i32, y: i32, z: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ s.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth value noise 0..1 at a point, cells of `scale` metres.
pub fn noise(p: Vec3, scale: f32, seed: u32) -> f32 {
    let q = p / scale;
    let f = q.floor();
    let t = q - f;
    let s = t * t * (Vec3::splat(3.0) - 2.0 * t);
    let (x, y, z) = (f.x as i32, f.y as i32, f.z as i32);
    let mut v = 0.0;
    for c in 0..8 {
        let (dx, dy, dz) = (c & 1, (c >> 1) & 1, (c >> 2) & 1);
        let w = (if dx == 1 { s.x } else { 1.0 - s.x }) * (if dy == 1 { s.y } else { 1.0 - s.y }) * (if dz == 1 { s.z } else { 1.0 - s.z });
        v += w * hash(x + dx, y + dy, z + dz, seed);
    }
    v
}

/// Albedo (linear rgb) of skin with these pigment concentrations.
pub fn albedo(melanin: f32, blood: f32) -> [f32; 3] {
    let cm = 0.1 + 3.2 * melanin.clamp(0.0, 1.0).powf(1.3);
    let ch = 0.25 + 0.7 * blood.max(0.0);
    let sm = [0.45, 0.62, 0.85];
    let sh = [0.03, 0.55, 0.42];
    // carotene, bilirubin and the dermis's own yellow absorb blue in every skin, so even the fairest is warmer
    // than pink: without it fair skin came out with as much blue as green, grey-pink, and went grey-green
    // under the green light of a wood
    let sy = [0.0, 0.08, 0.55];
    let cy = 0.5 * (1.0 - 0.5 * melanin.clamp(0.0, 1.0));
    let base = [0.95, 0.9, 0.85];
    let k = 0.8;
    [0, 1, 2].map(|i| base[i] * (-(cm * sm[i] + ch * sh[i] + cy * sy[i])).exp() * k)
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a head-local point (head units) is on the lips' vermilion, 0..1.
pub fn lip_mask(m: &super::body::Landmarks, q: Vec3) -> f32 {
    let dy = q.y - m.mouth_v;
    let lw = m.mouth_half;
    let lipx = 1.0 - sstep(lw * 0.75, lw * 1.02, q.x.abs());
    let upper = (1.0 - sstep(0.018, 0.036, dy)) * sstep(-0.004, 0.004, dy);
    let lower = (1.0 - sstep(0.024, 0.046, -dy)) * sstep(-0.004, 0.004, -dy);
    (upper.max(lower) * lipx * sstep(m.lip_w - 0.09, m.lip_w - 0.04, q.z)).clamp(0.0, 1.0)
}

/// Colour of every skin vertex (linear rgb, alpha 1).
pub fn skin_colors(r: &Resolved, body: &Body, pos: &[Vec3], nrm: &[Vec3]) -> Vec<[f32; 4]> {
    let m = &body.marks;
    let hf = &m.head;
    let seed = r.seed as u32;
    let h = m.height;
    let stubble = match r.facial_hair.as_str() {
        "stubble" => 0.55,
        "beard" | "goatee" | "moustache" => 0.3,
        _ => 0.0,
    } * r.sex;
    let hair = r.facial_hair_color;
    let tips: Vec<Vec3> = ["l", "r"].iter().flat_map(|s| ["index", "middle", "ring", "pinky", "thumb"].map(|f| body.at(&format!("{f}_03_{s}")))).collect();
    let knuckles: Vec<Vec3> = ["l", "r"].iter().flat_map(|s| ["index", "middle", "ring", "pinky"].map(|f| body.at(&format!("{f}_01_{s}")))).collect();
    let joints: Vec<Vec3> = ["lowerarm_l", "lowerarm_r", "calf_l", "calf_r"].iter().map(|b| body.at(b)).collect();
    pos.iter()
        .zip(nrm)
        .map(|(&p, &n)| {
            let q = hf.local(p);
            let mut mel = r.melanin;
            let mut blood = r.redness;
            let mut dark = 1.0f32;
            let in_head = q.y > -0.75 && q.length() < 1.2;
            // fine mottling and broad blotches
            let fine = noise(p, 0.0025, seed) - 0.5;
            let blot = noise(p, 0.018, seed + 1) - 0.5;
            dark *= 1.0 + fine * 0.05 + blot * 0.025;
            blood += blot * 0.1;
            if in_head {
                // lips: the vermilion, between the mouth line and the lip edges
                let lip = lip_mask(m, q);
                blood += lip * (1.1 + 0.3 * (1.0 - r.sex));
                mel += lip * 0.06;
                dark *= 1.0 - lip * 0.12;
                // cheeks, nose, ears redder
                for sd in [1.0f32, -1.0] {
                    let ch = Vec3::new(sd * 0.17, -0.14, 0.04);
                    blood += 0.35 * (-(q - ch).length_squared() / (2.0 * 0.06f32.powi(2))).exp();
                    let ear = Vec3::new(sd * 0.36, -0.05, -0.29);
                    blood += 0.45 * (-(q - ear).length_squared() / (2.0 * 0.07f32.powi(2))).exp();
                    // under the eyes: darker, a little blue
                    let ue = Vec3::new(sd * 0.135, -0.075, 0.04);
                    let u = (-(q - ue).length_squared() / (2.0 * 0.035f32.powi(2))).exp();
                    dark *= 1.0 - 0.1 * u * (0.5 + r.weathering);
                }
                let nose = Vec3::new(0.0, -0.19, 0.2);
                blood += 0.3 * (-(q - nose).length_squared() / (2.0 * 0.05f32.powi(2))).exp();
                // inside the mouth: dark wet red
                if q.z < m.lip_w - 0.035 && (q.y - m.mouth_v).abs() < 0.02 && q.x.abs() < m.mouth_half && q.z > -0.15 {
                    let inside = sstep(m.lip_w - 0.035, m.lip_w - 0.07, q.z);
                    blood += inside * 1.6;
                    dark *= 1.0 - 0.6 * inside;
                }
                // under the eyeballs (the pink corner flesh)
                for c in m.eyes {
                    let dd = (p - c).length();
                    if dd < m.eye_r + 0.0012 {
                        blood += 1.2;
                        dark *= 0.8;
                    }
                }
                // wrinkles with age: forehead lines, crow's feet, the folds from nose to mouth
                let wr = r.weathering;
                if wr > 0.05 {
                    let fore = sstep(0.12, 0.18, q.y) * (1.0 - sstep(0.36, 0.42, q.y)) * (1.0 - sstep(0.22, 0.3, q.x.abs())) * sstep(0.0, 0.08, q.z);
                    let line = ((q.y * 95.0 + (q.x * 6.0).sin() * 0.6).sin().max(0.0)).powi(6);
                    dark *= 1.0 - wr * 0.18 * fore * line;
                    for sd in [1.0f32, -1.0] {
                        let corner = Vec3::new(sd * 0.27, -0.01, -0.02);
                        let d = q - corner;
                        let near = (-(d.length_squared()) / (2.0 * 0.04f32.powi(2))).exp();
                        let rays = ((d.y.atan2(d.x * sd) * 9.0).sin().max(0.0)).powi(4);
                        dark *= 1.0 - wr * 0.22 * near * rays;
                        // the nasolabial fold: a line from beside the nose to past the mouth corner
                        let a = Vec3::new(sd * 0.07, -0.2, 0.12);
                        let b = Vec3::new(sd * 0.135, -0.36, 0.06);
                        let t = ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                        let dl = (q - (a + (b - a) * t)).length();
                        dark *= 1.0 - (0.08 + 0.18 * wr) * (1.0 - sstep(0.004, 0.016, dl));
                    }
                }
                // stubble over the jaw, chin and upper lip
                if stubble > 0.0 {
                    let jaw = sstep(-0.12, -0.18, q.y) * sstep(-0.32, -0.2, q.z) * (1.0 - lip) * (1.0 - sstep(-0.62, -0.55, q.y) * sstep(-0.1, -0.2, q.z));
                    let mous = (1.0 - sstep(0.07, 0.1, q.y - m.mouth_v)) * sstep(0.0, 0.02, q.y - m.mouth_v) * (1.0 - sstep(0.1, 0.14, q.x.abs()));
                    let cover = (jaw.max(mous) * stubble * (0.6 + 0.4 * noise(p, 0.0015, seed + 7))).clamp(0.0, 0.85);
                    let base = albedo(mel, blood);
                    let c = [0, 1, 2].map(|i| (base[i] * dark) * (1.0 - cover) + hair[i] * 0.6 * cover);
                    return [c[0], c[1], c[2], 1.0];
                }
            }
            // freckles and age spots
            if r.freckles > 0.0 {
                let sun = if in_head { 1.0 } else { sstep(m.chest_y, m.shoulder_y, p.y) * 0.6 + 0.3 };
                let f = noise(p, 0.004, seed + 3);
                if f > 1.0 - 0.22 * r.freckles * sun {
                    mel += 0.12 + 0.1 * r.freckles;
                }
            }
            if r.weathering > 0.4 {
                let s = noise(p, 0.009, seed + 5);
                if s > 0.93 - 0.08 * (r.weathering - 0.4) && (in_head || p.y > m.waist_y) {
                    mel += 0.08 + 0.12 * r.weathering;
                }
            }
            // hands: knuckles redder, nails lighter, palms lighter for darker skin
            for k in &knuckles {
                blood += 0.35 * (1.0 - sstep(0.006 * h, 0.016 * h, (p - *k).length()));
            }
            for j in &joints {
                blood += 0.2 * (1.0 - sstep(0.01 * h, 0.04 * h, (p - *j).length()));
            }
            for t in &tips {
                let d = (p - *t).length();
                if d < 0.02 * h {
                    let nail = 1.0 - sstep(0.008 * h, 0.014 * h, d);
                    // (the back of the finger: away from the palm)
                    let back = n.dot(body.marks.arm_dir.cross(Vec3::Z).normalize() * if p.x > 0.0 { -1.0 } else { 1.0 }).max(0.0);
                    let k2 = nail * sstep(0.2, 0.6, back);
                    mel -= k2 * mel * 0.6;
                    blood += k2 * 0.3;
                    dark *= 1.0 + k2 * 0.25;
                }
            }
            let mut c = albedo(mel, blood);
            for x in c.iter_mut() {
                *x = (*x * dark).clamp(0.0, 1.0);
            }
            [c[0], c[1], c[2], 1.0]
        })
        .collect()
}
