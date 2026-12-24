//! Skin weights. MakeHuman's own weights for a game skeleton, with the helper twist bones worked in: they share the
//! forearm and the top of the upper arm, so a turned wrist twists the forearm along its length instead of pinching
//! at the wrist. Clothes and hair take the weights of the base-mesh vertices they are bound to.

use super::body::Body;
use super::pack::pack;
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

pub fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The weights of every base-mesh vertex on the body's skeleton (`v`: the vertices, where the bones are).
pub fn base_weights(b: &Body, v: &[Vec3]) -> Vec<W> {
    let p = pack();
    let map: Vec<usize> = p.rig_names().iter().map(|n| b.bone(if n == "Root" { "root" } else { n })).collect();
    // each arm bone with the helper that shares it: (bone, helper, from, to, true: the helper fades out along it)
    let mut share = vec![];
    for s in ["l", "r"] {
        let at = |n: &str| b.at(&format!("{n}_{s}"));
        share.push((b.bone(&format!("upperarm_{s}")), b.bone(&format!("upperarm_twist_01_{s}")), at("upperarm"), at("lowerarm"), true));
        share.push((b.bone(&format!("lowerarm_{s}")), b.bone(&format!("lowerarm_twist_01_{s}")), at("lowerarm"), at("hand"), false));
    }
    (0..v.len())
        .map(|i| {
            let mut w = W::default();
            for k in 0..4 {
                let (x, bone) = (p.rig_w[i][k], map[p.rig_b[i][k] as usize]);
                match share.iter().find(|s| s.0 == bone) {
                    Some(&(_, twist, from, to, fades)) => {
                        let d = to - from;
                        let t = (v[i] - from).dot(d) / d.length_squared();
                        let f = if fades { 0.5 * (1.0 - sstep(0.0, 0.7, t)) } else { sstep(0.05, 0.95, t) };
                        w.add(twist, x * f);
                        w.add(bone, x * (1.0 - f));
                    }
                    None => w.add(bone, x),
                }
            }
            if w.n == 0 {
                w = W::one(map[0]);
            }
            w
        })
        .collect()
}
