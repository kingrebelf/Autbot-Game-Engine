//! Skin weights: which bones move each vertex, and how much.
//!
//! The distance field says which group a vertex belongs to and how far it is blended into the torso (the same
//! smooth-minimum blend that shaped the skin). Inside a group, weights run along the group's chain of joints:
//! a smooth step across each joint, as wide as the limb is thick there, hands one bone over to the next. Helper
//! twist bones share the forearm and the top of the upper arm, so a turned wrist twists the forearm along its
//! length instead of pinching at the wrist. A few passes of smoothing over the mesh finish it; every vertex ends
//! with at most four bones whose weights sum to one.

use super::body::{Body, G_ARM_L, G_ARM_R, G_HEAD, G_LEG_L, G_LEG_R, G_TORSO, GROUPS};
use super::sdf::smin_mix;
use glam::Vec3;

/// Up to 8 bones per vertex while weights are worked out.
#[derive(Clone, Copy, Debug, Default)]
pub struct W {
    pub b: [u16; 8],
    pub w: [f32; 8],
    pub n: u8,
}

impl W {
    pub fn one(b: usize) -> W {
        let mut x = W::default();
        x.add(b, 1.0);
        x
    }
    pub fn add(&mut self, b: usize, w: f32) {
        if w <= 1e-5 {
            return;
        }
        for i in 0..self.n as usize {
            if self.b[i] as usize == b {
                self.w[i] += w;
                return;
            }
        }
        if (self.n as usize) < 8 {
            self.b[self.n as usize] = b as u16;
            self.w[self.n as usize] = w;
            self.n += 1;
        } else {
            // full: replace the smallest if this is larger
            let (mi, mw) = (0..8).map(|i| (i, self.w[i])).fold((0, f32::MAX), |a, x| if x.1 < a.1 { x } else { a });
            if w > mw {
                self.b[mi] = b as u16;
                self.w[mi] = w;
            }
        }
    }
    pub fn mix(&mut self, o: &W, f: f32) {
        for i in 0..o.n as usize {
            self.add(o.b[i] as usize, o.w[i] * f);
        }
    }
    pub fn scaled(&self, f: f32) -> W {
        let mut x = *self;
        for w in x.w.iter_mut() {
            *w *= f;
        }
        x
    }
    /// The four largest, summing to one.
    /// The same weights cut to the four largest (what the file and the GPU take), normalised.
    pub fn limited(&self) -> W {
        let (b, w) = self.top4();
        let mut out = W::default();
        for k in 0..4 {
            if w[k] > 0.0 {
                out.b[out.n as usize] = b[k];
                out.w[out.n as usize] = w[k];
                out.n += 1;
            }
        }
        let s: f32 = out.w.iter().sum();
        for x in out.w.iter_mut() {
            *x /= s.max(1e-9);
        }
        out
    }

    pub fn top4(&self) -> ([u16; 4], [f32; 4]) {
        let mut indices = [0, 1, 2, 3, 4, 5, 6, 7];
        let idx = &mut indices[..self.n as usize];
        idx.sort_by(|a, b| self.w[*b].partial_cmp(&self.w[*a]).unwrap_or(std::cmp::Ordering::Equal));
        let mut b = [0u16; 4];
        let mut w = [0.0f32; 4];
        for (k, &i) in idx.iter().take(4).enumerate() {
            b[k] = self.b[i];
            w[k] = self.w[i];
        }
        let s: f32 = w.iter().sum();
        if s <= 1e-9 {
            return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
        }
        for x in w.iter_mut() {
            *x /= s;
        }
        // tiny weights are dropped (fewer bones to blend)
        for x in w.iter_mut() {
            if *x < 0.01 {
                *x = 0.0;
            }
        }
        let s: f32 = w.iter().sum();
        for x in w.iter_mut() {
            *x /= s;
        }
        (b, w)
    }
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Weights along a chain: `bones[i]` runs from joint i to joint i+1 (`joints` has one more entry);
/// `widths[i]` is the half width of the blend at joint i (i >= 1).
fn chain(p: Vec3, joints: &[Vec3], bones: &[usize], widths: &[f32]) -> W {
    let n = bones.len();
    // s[i]: how far past joint i the point is (0 before, 1 after), for i in 1..n
    let mut s = vec![1.0f32; n + 1];
    s[n] = 0.0;
    for i in 1..n {
        let din = (joints[i] - joints[i - 1]).normalize_or(Vec3::Y);
        let dout = (joints[i + 1] - joints[i]).normalize_or(din);
        let dir = (din + dout).normalize_or(din);
        let a = (p - joints[i]).dot(dir);
        s[i] = sstep(-widths[i], widths[i], a);
    }
    // keep the steps ordered along the chain
    for i in 2..n {
        s[i] = s[i].min(s[i - 1]);
    }
    let mut w = W::default();
    for i in 0..n {
        w.add(bones[i], (s[i] - s[i + 1]).max(0.0));
    }
    if w.n == 0 {
        w.add(bones[0], 1.0);
    }
    w
}

/// Where a skin vertex is: its group (body.rs G_*) and, on a limb, how far along it (arms: 0 shoulder, 1 elbow,
/// 2 wrist, 3 finger tips; legs: 0 hip, 1 knee, 2 ankle, 3 toe tip).
#[derive(Clone, Copy, Debug, Default)]
pub struct Region {
    pub group: u8,
    pub t: f32,
}

/// Position along a chain of joints: segment index plus the fraction along it.
pub fn chain_t(p: Vec3, joints: &[Vec3]) -> f32 {
    let mut best = (f32::MAX, 0.0);
    for i in 0..joints.len() - 1 {
        let (a, b) = (joints[i], joints[i + 1]);
        let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0);
        let d = (p - (a + (b - a) * t)).length_squared();
        if d < best.0 {
            best = (d, i as f32 + t);
        }
    }
    best.1
}

/// Skin weights for model-space points on the body's surface, and where each point is.
pub fn weights(body: &Body, pos: &[Vec3]) -> Vec<(W, Region)> {
    use rayon::prelude::*;
    let h = body.marks.height;
    let id = |n: &str| body.bone(n);
    let at = |n: &str| body.at(n);
    let fingers = ["index", "middle", "ring", "pinky", "thumb"];
    pos.par_iter()
        .map(|&p| {
            let det = body.detail_with(p, None, true);
            let g = &det.groups;
            // the torso's own weights: spine by height, the clavicles at the top
            let torso = || -> W {
                let mut w = chain(
                    p,
                    &[at("pelvis") - Vec3::Y * 0.2 * h, at("spine_01"), at("spine_02"), at("spine_03"), at("neck_01") + Vec3::Y * 0.05 * h],
                    &[id("pelvis"), id("spine_01"), id("spine_02"), id("spine_03")],
                    &[0.0, 0.035 * h, 0.04 * h, 0.04 * h],
                );
                for sfx in ["l", "r"] {
                    let (a, b) = (at(&format!("clavicle_{sfx}")), at(&format!("upperarm_{sfx}")));
                    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                    let d = (p - (a + (b - a) * t)).length();
                    let c = (1.0 - sstep(0.035 * h, 0.08 * h, d)) * sstep(body.marks.chest_y, body.marks.shoulder_y - 0.01 * h, p.y) * (0.35 + 0.5 * t);
                    if c > 0.0 {
                        let mut x = w.scaled(1.0 - c);
                        x.add(id(&format!("clavicle_{sfx}")), c);
                        w = x;
                    }
                }
                w
            };
            let limb = |grp: usize| -> W {
                match grp {
                    G_HEAD => chain(p, &[at("neck_01") - Vec3::Y * 0.1 * h, at("head"), at("head") + Vec3::Y * 0.3 * h], &[id("neck_01"), id("head")], &[0.0, 0.018 * h]),
                    G_ARM_L | G_ARM_R => {
                        let sfx = if grp == G_ARM_L { "l" } else { "r" };
                        let b = |n: &str| id(&format!("{n}_{sfx}"));
                        let a = |n: &str| at(&format!("{n}_{sfx}"));
                        let (sh, el, wr) = (a("upperarm"), a("lowerarm"), a("hand"));
                        let tip = a("middle_03") + (a("middle_03") - a("middle_02")) * 1.2;
                        let mut arm = chain(p, &[sh - (el - sh) * 0.3, el, wr, tip], &[b("upperarm"), b("lowerarm"), b("hand")], &[0.0, 0.026 * h, 0.012 * h]);
                        // twist helpers: the top of the upper arm, the forearm towards the wrist
                        let tu = ((p - sh).dot(el - sh) / (el - sh).length_squared()).clamp(0.0, 1.0);
                        let tf = ((p - el).dot(wr - el) / (wr - el).length_squared()).clamp(0.0, 1.0);
                        let mut out = W::default();
                        for i in 0..arm.n as usize {
                            let (bi, wi) = (arm.b[i] as usize, arm.w[i]);
                            if bi == b("upperarm") {
                                let f = 0.5 * (1.0 - sstep(0.0, 0.7, tu));
                                out.add(b("upperarm_twist_01"), wi * f);
                                out.add(bi, wi * (1.0 - f));
                            } else if bi == b("lowerarm") {
                                let f = sstep(0.05, 0.95, tf);
                                out.add(b("lowerarm_twist_01"), wi * f);
                                out.add(bi, wi * (1.0 - f));
                            } else {
                                out.add(bi, wi);
                            }
                        }
                        arm = out;
                        // a finger nearer than the palm takes over by its blend
                        if let Some((sub, _, mixf)) = det.finger {
                            let f = fingers[(sub as usize).clamp(1, 5) - 1];
                            let js: Vec<Vec3> = (1..=3).map(|k| a(&format!("{f}_0{k}"))).collect();
                            let end = js[2] + (js[2] - js[1]) * 1.3;
                            let r = if f == "thumb" { 0.008 * h } else { 0.0055 * h };
                            let fw = chain(p, &[wr, js[0], js[1], js[2], end], &[b("hand"), b(&format!("{f}_01")), b(&format!("{f}_02")), b(&format!("{f}_03"))], &[0.0, r * 1.4, r, r]);
                            let mut x = arm.scaled(1.0 - mixf);
                            x.mix(&fw, mixf);
                            arm = x;
                        }
                        arm
                    }
                    _ => {
                        let sfx = if grp == G_LEG_L { "l" } else { "r" };
                        let b = |n: &str| id(&format!("{n}_{sfx}"));
                        let a = |n: &str| at(&format!("{n}_{sfx}"));
                        let (hip, kn, an, ball) = (a("thigh"), a("calf"), a("foot"), a("ball"));
                        let toe = ball + (ball - an).with_y(0.0).normalize() * 0.06 * h;
                        chain(p, &[hip + Vec3::Y * 0.2 * h, kn, an, ball, toe], &[b("thigh"), b("calf"), b("foot"), b("ball")], &[0.0, 0.03 * h, 0.022 * h, 0.012 * h])
                    }
                }
            };
            // which limb the point blends from, and how much of it
            let mut best = (G_TORSO, g[G_TORSO], 0.0f32);
            for grp in 1..GROUPS {
                if g[grp] >= 1e2 {
                    continue;
                }
                let k = body.attach_k[grp];
                let blended = super::sdf::smin(g[G_TORSO], g[grp], k);
                if blended < best.1 {
                    best = (grp, blended, smin_mix(g[G_TORSO], g[grp], k));
                }
            }
            let grp = if best.0 != G_TORSO && best.2 > 0.5 { best.0 } else { G_TORSO };
            let t = match grp {
                G_ARM_L | G_ARM_R => {
                    let s = if grp == G_ARM_L { "l" } else { "r" };
                    let tip = at(&format!("middle_03_{s}")) + (at(&format!("middle_03_{s}")) - at(&format!("middle_02_{s}"))) * 1.2;
                    chain_t(p, &[at(&format!("upperarm_{s}")), at(&format!("lowerarm_{s}")), at(&format!("hand_{s}")), tip])
                }
                G_LEG_L | G_LEG_R => {
                    let s = if grp == G_LEG_L { "l" } else { "r" };
                    let (an, ball) = (at(&format!("foot_{s}")), at(&format!("ball_{s}")));
                    let toe = ball + (ball - an).with_y(0.0).normalize() * 0.06 * h;
                    chain_t(p, &[at(&format!("thigh_{s}")), at(&format!("calf_{s}")), an, toe])
                }
                _ => 0.0,
            };
            let region = Region { group: grp as u8, t };
            let w = if best.0 == G_TORSO || best.2 >= 0.999 {
                if best.0 == G_TORSO {
                    torso()
                } else {
                    limb(best.0)
                }
            } else {
                let mut w = torso().scaled(1.0 - best.2);
                w.mix(&limb(best.0), best.2);
                w
            };
            (w, region)
        })
        .collect()
}

/// Smooth weights over the mesh: each pass moves every vertex part of the way to its neighbours' average.
pub fn smooth(w: &mut [W], tris: &[[u32; 3]], passes: usize, amount: f32) {
    use rayon::prelude::*;
    let n = w.len();
    let mut nb: Vec<Vec<u32>> = vec![vec![]; n];
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k] as usize, t[(k + 1) % 3]);
            if !nb[a].contains(&b) {
                nb[a].push(b);
                nb[b as usize].push(t[k]);
            }
        }
    }
    for _ in 0..passes {
        let old = w.to_vec();
        w.par_iter_mut().enumerate().for_each(|(i, weight)| {
            if nb[i].is_empty() {
                return;
            }
            let mut avg = W::default();
            let f = 1.0 / nb[i].len() as f32;
            for &j in &nb[i] {
                avg.mix(&old[j as usize], f);
            }
            let mut x = old[i].scaled(1.0 - amount);
            x.mix(&avg, amount);
            *weight = x;
        });
    }
}
