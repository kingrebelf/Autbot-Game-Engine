//! The body as signed distance parts on a skeleton, worked out from a resolved profile.
//!
//! Proportions follow adult anthropometry (heights and breadths as fractions of stature, separately for men
//! and women and blended by `sex`), then age (a child's large head and short legs, an old person's stoop and
//! lost muscle), weight, muscle and the proportion sliders. The joints come first; every part is placed from
//! them, so the skeleton always sits inside the skin it moves.
//!
//! The character stands on the origin in an A-pose (arms 50 degrees from vertical), facing +Z, +X to its left.
//! Parts belong to groups that blend into the torso but never into each other: arms do not web to the sides,
//! and legs do not web together even when the thighs touch.

use super::profile::Resolved;
use super::sdf::{cone, ellipsoid, flat_cone, frame, smin, smin_mix, ssub, Loft, Section, Shape};
use glam::{Quat, Vec3};

pub const G_TORSO: usize = 0;
pub const G_HEAD: usize = 1;
pub const G_ARM_L: usize = 2;
pub const G_ARM_R: usize = 3;
pub const G_LEG_L: usize = 4;
pub const G_LEG_R: usize = 5;
pub const GROUPS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Sub,
    /// added after the group's subtractions (eyelids into their carved sockets)
    Late,
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub shape: Shape,
    pub group: usize,
    /// 0 the group's main body; 1.. a finger (fingers do not blend into one another)
    pub sub: u8,
    pub op: Op,
    /// blend width into what came before (metres)
    pub k: f32,
}

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// rest position in model space
    pub pos: Vec3,
    /// helper twist bone: (driver bone, axis in the driver's rest frame, fraction of the driver's twist)
    pub twist: Option<(String, Vec3, f32)>,
}

/// The head's frame: face parts are written in head units (`hh`, the chin-to-crown height) from the point
/// between the eyes, u to the character's left, v up, w forward.
#[derive(Clone, Copy, Debug)]
pub struct HeadFrame {
    pub origin: Vec3,
    pub rot: Quat,
    pub hh: f32,
}

impl HeadFrame {
    pub fn p(&self, u: f32, v: f32, w: f32) -> Vec3 {
        self.origin + self.rot * (Vec3::new(u, v, w) * self.hh)
    }
    /// A model-space point in head units.
    pub fn local(&self, p: Vec3) -> Vec3 {
        (self.rot.inverse() * (p - self.origin)) / self.hh
    }
    pub fn dir(&self, d: Vec3) -> Vec3 {
        self.rot * d
    }
}

/// Places on the face and body other steps need (colours, blend shapes, clothes, hair).
#[derive(Clone, Debug)]
pub struct Landmarks {
    pub head: HeadFrame,
    /// eyeball centres (left, right) and radius, metres
    pub eyes: [Vec3; 2],
    pub eye_r: f32,
    /// eye opening, in head units: half widths to the inner and outer corners (radians around the eye) and
    /// half height (radians), tilt
    pub eye_open: [f32; 4],
    /// head units: mouth line height, half width, lip front; jaw hinge
    pub mouth_v: f32,
    pub mouth_half: f32,
    pub lip_w: f32,
    pub jaw_pivot: Vec3,
    pub crown_y: f32,
    pub chin_y: f32,
    pub shoulder_y: f32,
    pub chest_y: f32,
    pub waist_y: f32,
    pub hip_y: f32,
    pub crotch_y: f32,
    pub knee_y: f32,
    #[allow(dead_code)]
    pub ankle_y: f32,
    pub neck_r: f32,
    pub height: f32,
    /// soles of the feet (for the shoe soles), and the arm direction of the A-pose (left arm)
    pub arm_dir: Vec3,
}

pub struct Body {
    pub parts: Vec<Part>,
    pub lofts: Vec<Loft>,
    /// how wide each limb group blends into the torso
    pub attach_k: [f32; GROUPS],
    /// fingers into the palm
    pub finger_k: f32,
    pub bones: Vec<Bone>,
    pub marks: Landmarks,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn table(t: &[(f32, f32)], x: f32) -> f32 {
    if x <= t[0].0 {
        return t[0].1;
    }
    for w in t.windows(2) {
        if x <= w[1].0 {
            return lerp(w[0].1, w[1].1, (x - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    t[t.len() - 1].1
}

/// Evaluated distance with the per-group detail the rig needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Detail {
    pub d: f32,
    /// each group's own distance (before blending into the torso)
    pub groups: [f32; GROUPS],
    /// fingers of the group the point is nearest: (sub index, its distance) when a finger is nearer than the palm
    pub finger: Option<(u8, f32, f32)>,
}

impl Body {
    /// Signed distance of the whole body, over a subset of parts (indices into `parts`; None for all).
    pub fn dist_with(&self, p: Vec3, parts: Option<&[u32]>) -> f32 {
        self.detail_with(p, parts, false).d
    }

    pub fn detail_with(&self, p: Vec3, parts: Option<&[u32]>, want_fingers: bool) -> Detail {
        const BIG: f32 = 1e3;
        let mut main = [BIG; GROUPS];
        // fingers: (group, sub) -> distance; at most 5 per arm
        let mut fing = [[BIG; 6]; GROUPS];
        let mut subs = [(0usize, 0.0f32); 48];
        let mut ns = 0usize;
        let mut late = [(0usize, 0.0f32); 8];
        let mut nl = 0usize;
        let mut eval = |i: usize| {
            let pt = &self.parts[i];
            let d = pt.shape.dist(p, &self.lofts);
            match (pt.op, pt.sub) {
                (Op::Add, 0) => main[pt.group] = smin(main[pt.group], d, pt.k),
                (Op::Add, s) => {
                    let f = &mut fing[pt.group][s as usize];
                    *f = smin(*f, d, pt.k);
                }
                (Op::Sub, _) => {
                    if ns < subs.len() {
                        subs[ns] = (i, d);
                        ns += 1;
                    }
                }
                (Op::Late, _) => {
                    if nl < late.len() {
                        late[nl] = (i, d);
                        nl += 1;
                    }
                }
            }
        };
        match parts {
            Some(list) => list.iter().for_each(|&i| eval(i as usize)),
            None => (0..self.parts.len()).for_each(&mut eval),
        }
        let mut finger = None;
        for g in 0..GROUPS {
            let fm = fing[g].iter().copied().fold(BIG, f32::min);
            if fm < BIG {
                if want_fingers {
                    let (s, fd) = fing[g].iter().enumerate().fold((0, BIG), |b, (i, d)| if *d < b.1 { (i, *d) } else { b });
                    if fd < main[g] + 0.004 && finger.as_ref().is_none_or(|f: &(u8, f32, f32)| fd < f.1) {
                        finger = Some((s as u8, fd, smin_mix(main[g], fd, self.finger_k)));
                    }
                }
                main[g] = smin(main[g], fm, self.finger_k);
            }
        }
        for &(i, d) in &subs[..ns] {
            let g = self.parts[i].group;
            main[g] = ssub(main[g], d, self.parts[i].k);
        }
        for &(i, d) in &late[..nl] {
            let g = self.parts[i].group;
            main[g] = smin(main[g], d, self.parts[i].k);
        }
        let mut d = main[G_TORSO];
        for g in 1..GROUPS {
            if main[g] < BIG {
                d = d.min(smin(main[G_TORSO], main[g], self.attach_k[g]));
            }
        }
        Detail { d, groups: main, finger }
    }

    pub fn bone(&self, name: &str) -> usize {
        self.bones.iter().position(|b| b.name == name).unwrap_or_else(|| panic!("no bone {name}"))
    }
    pub fn at(&self, name: &str) -> Vec3 {
        self.bones[self.bone(name)].pos
    }
}

struct B {
    parts: Vec<Part>,
    bones: Vec<Bone>,
}
impl B {
    fn add(&mut self, group: usize, k: f32, shape: Shape) {
        self.parts.push(Part { shape, group, sub: 0, op: Op::Add, k });
    }
    fn finger(&mut self, group: usize, sub: u8, k: f32, shape: Shape) {
        self.parts.push(Part { shape, group, sub, op: Op::Add, k });
    }
    fn sub(&mut self, group: usize, k: f32, shape: Shape) {
        self.parts.push(Part { shape, group, sub: 0, op: Op::Sub, k });
    }
    fn late(&mut self, group: usize, k: f32, shape: Shape) {
        self.parts.push(Part { shape, group, sub: 0, op: Op::Late, k });
    }
    fn bone(&mut self, name: &str, parent: &str, pos: Vec3) {
        let parent = if parent.is_empty() { None } else { Some(self.bones.iter().position(|b| b.name == parent).unwrap_or_else(|| panic!("no parent {parent}"))) };
        self.bones.push(Bone { name: name.into(), parent, pos, twist: None });
    }
}

/// Build the body for a profile.
pub fn build(r: &Resolved) -> Body {
    let h = r.height;
    let sex = r.sex;
    let age = r.age;
    // growth 0 (toddler) .. 1 (adult), and old age 0 .. 1
    let grown = sstep(3.0, 18.0, age);
    let old = sstep(55.0, 92.0, age);
    let fat = (r.weight - 0.5) * 2.0; // -1 .. 1
    let fatp = fat.max(0.0);
    let musc = (r.muscle - 0.4) * (0.4 + 0.6 * grown);
    let mf = |m: f32, f: f32| lerp(f, m, sex);

    // --- heights
    let head_frac = table(&[(2.0, 0.235), (5.0, 0.195), (8.0, 0.175), (12.0, 0.155), (16.0, 0.138), (20.0, 0.131), (100.0, 0.128)], age) * (1.0 + 0.06 * r.b("head_size"));
    let hh = h * head_frac;
    let leg_frac = table(&[(2.0, 0.37), (6.0, 0.425), (10.0, 0.455), (16.0, 0.47), (100.0, 0.47)], age) * (1.0 + 0.045 * r.b("leg_length")) - 0.005 * (1.0 - sex);
    let crown = h;
    let chin = h - hh;
    let neck_len = 0.40 * hh * (1.0 + 0.25 * r.b("neck_length")) * (1.0 - 0.15 * old) * lerp(0.8, 1.0, grown);
    let shoulder_y = chin - neck_len;
    let crotch = h * leg_frac;
    let span = shoulder_y - crotch;
    let hip_y = crotch + 0.144 * span;
    let waist_y = crotch + (0.37 + 0.04 * r.b("torso_length")) * span;
    let chest_y = crotch + 0.72 * span;
    let knee_y = crotch * 0.606;
    let ankle_y = crotch * 0.083;

    // --- breadths (fractions of h), blended, then weight and muscle
    let child_w = lerp(1.08, 1.0, grown); // children are a little stockier for their height
    let sh_half = h * mf(0.113, 0.103) * (1.0 + 0.07 * r.b("shoulder_width") + 0.05 * musc) * lerp(0.9, 1.0, grown) * (1.0 - 0.04 * old);
    let hip_half = h * mf(0.097, 0.108) * (1.0 + 0.07 * r.b("hip_width") + 0.15 * fat) * lerp(0.95, 1.0, grown) * child_w;
    let hip_depth = h * mf(0.064, 0.068) * (1.0 + 0.18 * fat) * child_w;
    let waist_half = h * lerp(mf(0.082, 0.07), 0.088, 1.0 - grown) * (1.0 + 0.26 * fat + 0.05 * old) * child_w;
    let waist_depth = h * lerp(mf(0.058, 0.052), 0.062, 1.0 - grown) * (1.0 + 0.36 * fat + 0.08 * old) * child_w;
    let chest_half = h * mf(0.094, 0.084) * (1.0 + 0.13 * fat + 0.06 * musc) * child_w * (1.0 + 0.04 * r.b("shoulder_width"));
    let chest_depth = h * mf(0.066, 0.06) * (1.0 + 0.2 * fat + 0.05 * musc - 0.04 * old) * child_w;
    let neck_r = h * mf(0.034, 0.03) * (1.0 + 0.16 * fat + 0.1 * musc) * lerp(1.12, 1.0, grown);
    let limb = (1.0 + 0.2 * fat) * child_w;
    let lm = 1.0 + 0.16 * musc;
    let hip_sep = h * mf(0.05, 0.055) * (1.0 + 0.06 * r.b("hip_width") + 0.1 * fatp);

    // --- spine (z: back is -), stoop moves the top forward
    let st = r.posture;
    let mut b = B { parts: vec![], bones: vec![] };
    b.bone("root", "", Vec3::ZERO);
    b.bone("pelvis", "root", Vec3::new(0.0, hip_y, -0.006 * h));
    b.bone("spine_01", "pelvis", Vec3::new(0.0, lerp(hip_y, waist_y, 0.75), -0.012 * h));
    b.bone("spine_02", "spine_01", Vec3::new(0.0, lerp(waist_y, chest_y, 0.5), -0.014 * h + st * 0.008 * h));
    b.bone("spine_03", "spine_02", Vec3::new(0.0, chest_y, -0.012 * h + st * 0.022 * h));
    let neck_base = Vec3::new(0.0, shoulder_y + 0.012 * h - st * 0.01 * h, -0.02 * h + st * 0.045 * h);
    b.bone("neck_01", "spine_03", neck_base);

    // --- head frame: the point between the eyes, pitched by the stoop (chin pushed forward to look ahead)
    let head_pitch = (-6.0 + st * 4.0f32).to_radians();
    let eye_y = chin + hh * 0.47;
    let hf = HeadFrame { origin: Vec3::new(0.0, eye_y - st * 0.02 * h, 0.072 * hh + neck_base.z + 0.02 * h + st * 0.035 * h), rot: Quat::from_rotation_x(head_pitch), hh };
    let head_joint = hf.p(0.0, -0.33, -0.28);
    b.bone("head", "neck_01", head_joint);

    // --- torso loft
    let mut lofts = vec![];
    let back_z = |y: f32| -> f32 {
        // the spine's curve: belly slightly forward, chest back then forward with the stoop
        let t = ((y - crotch) / span).clamp(0.0, 1.0);
        h * (0.004 * (t * 3.1).sin() - 0.006 + st * 0.04 * sstep(0.5, 1.0, t))
    };
    let iliac = lerp(hip_y, waist_y, 0.45);
    let ribs = lerp(waist_y, chest_y, 0.45);
    let armpit = lerp(chest_y, shoulder_y, 0.45);
    let secs = vec![
        Section { y: crotch - 0.01 * h, a: hip_half * 0.42, b: hip_depth * 0.5, z: back_z(crotch), back: 0.0 },
        Section { y: lerp(crotch, hip_y, 0.5), a: hip_half * 0.86, b: hip_depth * 0.86, z: back_z(crotch) - 0.004 * h, back: hip_depth * 0.08 },
        Section { y: hip_y, a: hip_half, b: hip_depth * 0.95, z: back_z(hip_y) - 0.004 * h, back: hip_depth * 0.12 },
        Section { y: iliac, a: lerp(hip_half, waist_half, 0.55), b: lerp(hip_depth, waist_depth, 0.6), z: back_z(iliac), back: hip_depth * 0.03 },
        Section { y: waist_y, a: waist_half, b: waist_depth, z: back_z(waist_y) + 0.004 * h * (1.0 + fatp), back: 0.0 },
        Section { y: ribs, a: lerp(waist_half, chest_half, 0.65), b: lerp(waist_depth, chest_depth, 0.55), z: back_z(ribs), back: 0.0 },
        Section { y: chest_y, a: chest_half, b: chest_depth, z: back_z(chest_y), back: 0.0 },
        Section { y: armpit, a: chest_half * 1.0, b: chest_depth * 0.93, z: back_z(armpit) - 0.002 * h, back: 0.0 },
        Section { y: shoulder_y - 0.008 * h, a: sh_half * 0.86, b: chest_depth * 0.6, z: back_z(shoulder_y) - 0.012 * h, back: 0.0 },
        Section { y: neck_base.y + 0.004 * h, a: neck_r * 1.25, b: neck_r * 1.1, z: neck_base.z + 0.002 * h, back: 0.0 },
    ];
    lofts.push(Loft { sections: secs });
    b.add(G_TORSO, 0.0, Shape::Loft(0));
    let tk = 0.03 * h;
    // buttocks
    let butt = (1.0 + 0.25 * fat + 0.12 * (1.0 - sex)) * lerp(0.75, 1.0, grown);
    for s in [1.0f32, -1.0] {
        b.add(G_TORSO, tk, ellipsoid(Vec3::new(s * hip_half * 0.42, hip_y - 0.022 * h - old * 0.01 * h, back_z(hip_y) - hip_depth * 0.5), Vec3::new(hip_half * 0.52, 0.07 * h, hip_depth * 0.5) * butt, Vec3::Y, Vec3::Z));
    }
    // chest: pectorals, breasts
    let pec = (0.6 + musc * 1.5 + 0.3 * sex).clamp(0.2, 1.8) * grown;
    if pec > 0.05 {
        for s in [1.0f32, -1.0] {
            b.add(G_TORSO, 0.025 * h, ellipsoid(Vec3::new(s * chest_half * 0.44, chest_y + 0.034 * h, back_z(chest_y) + chest_depth * 0.55), Vec3::new(chest_half * 0.5, 0.045 * h, chest_depth * 0.42 * pec.sqrt()), Vec3::Y, Vec3::Z));
        }
    }
    let bust = (1.0 - sex) * sstep(10.0, 17.0, age) * (0.65 + 0.45 * fat + 0.5 * r.b("chest")).max(0.15);
    if bust > 0.05 {
        let sag = 0.012 * h * old + 0.005 * h * bust;
        let rr = Vec3::new(0.037 * h, 0.034 * h, 0.03 * h) * (0.7 + 0.45 * bust);
        for s in [1.0f32, -1.0] {
            let c = Vec3::new(s * chest_half * 0.5, chest_y + 0.004 * h - sag, back_z(chest_y) + chest_depth * 0.74);
            b.add(G_TORSO, 0.022 * h, ellipsoid(c, rr, Vec3::new(s * 0.15, 1.0, -0.25), Vec3::new(s * 0.25, 0.0, 1.0)));
        }
    }
    // belly
    let belly = (0.35 + 0.9 * fatp + 0.25 * old + 0.3 * (1.0 - grown)) * (1.0 - 0.3 * musc.max(0.0));
    b.add(G_TORSO, 0.04 * h, ellipsoid(Vec3::new(0.0, waist_y - 0.016 * h, back_z(waist_y) + waist_depth * 0.45), Vec3::new(waist_half * 0.82, 0.075 * h, waist_depth * 0.62 * belly.max(0.2)), Vec3::Y, Vec3::Z));
    // trapezius
    for s in [1.0f32, -1.0] {
        b.add(G_TORSO, 0.02 * h, cone(Vec3::new(s * neck_r * 0.8, neck_base.y + 0.004 * h, neck_base.z - 0.004 * h), Vec3::new(s * sh_half * 0.78, shoulder_y + 0.004 * h, back_z(shoulder_y) - 0.01 * h), 0.02 * h * lm, 0.016 * h * lm));
    }

    // --- neck and head
    let skull_base = hf.p(0.0, -0.4, -0.3);
    b.add(G_HEAD, 0.0, cone(neck_base + Vec3::new(0.0, -0.02 * h, 0.0), skull_base, neck_r, neck_r * 0.9));
    if sex > 0.55 && age > 14.0 {
        let c = lerp(neck_base.y, chin, 0.55);
        b.add(G_HEAD, 0.012 * h, ellipsoid(Vec3::new(0.0, c, neck_base.z + neck_r * 0.82 + 0.01 * h * st), Vec3::new(0.011, 0.016, 0.009) * h / 1.75 * (sex - 0.4), Vec3::Y, Vec3::Z));
    }
    // the tendons at the sides of the neck (sternocleidomastoid), from behind the ear to the top of the breastbone:
    // they show on lean and older necks and soften with fat
    let tendon = ((1.0 - fat.max(0.0)) * (0.5 + 0.5 * old) * grown).clamp(0.0, 1.0);
    if tendon > 0.2 {
        for s in [1.0f32, -1.0] {
            let mastoid = hf.p(s * 0.27, -0.36, -0.3);
            let notch = neck_base + Vec3::new(s * neck_r * 0.22, 0.004 * h, neck_r * 0.92);
            b.add(G_HEAD, 0.012 * h, cone(mastoid, notch, neck_r * 0.2 * tendon, neck_r * 0.17 * tendon));
        }
    }
    let marks_face = face(&mut b, r, &hf, grown, old, fat);

    // --- arms
    let ua_len = h * 0.186 * (1.0 + 0.06 * r.b("arm_length"));
    let fa_len = h * 0.146 * (1.0 + 0.06 * r.b("arm_length"));
    let hand_len = h * 0.108 * lerp(1.06, 1.0, grown);
    let ang = (50.0f32 + 4.0 * fatp + 3.0 * musc.max(0.0)).to_radians();
    let r_ua = h * mf(0.029, 0.026) * limb * lm;
    let r_el = h * mf(0.022, 0.019) * limb * lm.sqrt();
    let r_fa = h * mf(0.025, 0.021) * limb * lm;
    let r_wr = h * mf(0.0165, 0.0145) * (1.0 + 0.1 * fat) * child_w;
    let mut arm_dir = Vec3::ZERO;
    for (side, sfx, g) in [(1.0f32, "l", G_ARM_L), (-1.0, "r", G_ARM_R)] {
        let clav = Vec3::new(side * 0.018 * h, shoulder_y - 0.012 * h, back_z(shoulder_y) + chest_depth * 0.55);
        let sh = Vec3::new(side * sh_half, shoulder_y - 0.018 * h, back_z(shoulder_y) - 0.004 * h + st * 0.01 * h);
        let d = Vec3::new(side * ang.sin(), -ang.cos(), 0.0).normalize();
        if side > 0.0 {
            arm_dir = d;
        }
        let el = sh + d * ua_len;
        // forearm turned a little forward (a relaxed elbow)
        let d2 = (d + Vec3::Z * 0.12).normalize();
        let wr = el + d2 * fa_len;
        b.bone(&format!("clavicle_{sfx}"), "spine_03", clav);
        b.bone(&format!("upperarm_{sfx}"), &format!("clavicle_{sfx}"), sh);
        b.bone(&format!("upperarm_twist_01_{sfx}"), &format!("upperarm_{sfx}"), sh + d * ua_len * 0.25);
        b.bone(&format!("lowerarm_{sfx}"), &format!("upperarm_{sfx}"), el);
        b.bone(&format!("lowerarm_twist_01_{sfx}"), &format!("lowerarm_{sfx}"), el + d2 * fa_len * 0.75);
        b.bone(&format!("hand_{sfx}"), &format!("lowerarm_{sfx}"), wr);
        let n = b.bones.len();
        // (the twist bones are the 4th and 2nd last: upperarm_twist_01, lowerarm_twist_01)
        b.bones[n - 4].twist = Some((format!("upperarm_{sfx}"), d, -0.5));
        b.bones[n - 2].twist = Some((format!("hand_{sfx}"), d2, 0.5));
        // deltoid, upper arm, biceps, triceps
        b.add(g, 0.0, ellipsoid(sh + d * 0.02 * h + Vec3::new(side * 0.006 * h, 0.004 * h, 0.0), Vec3::new(0.033 * h, 0.05 * h, 0.035 * h) * limb.sqrt() * lm, d, Vec3::Z));
        b.add(g, 0.02 * h, cone(sh + d * 0.01 * h, el, r_ua, r_el));
        if musc > -0.2 {
            let m = (0.6 + musc * 1.6).clamp(0.2, 1.6);
            b.add(g, 0.018 * h, ellipsoid(sh + d * ua_len * 0.55 + Vec3::Z * r_ua * 0.45, Vec3::new(0.02 * h, 0.055 * h, 0.017 * h * m), d, Vec3::Z));
            b.add(g, 0.018 * h, ellipsoid(sh + d * ua_len * 0.42 - Vec3::Z * r_ua * 0.4, Vec3::new(0.021 * h, 0.06 * h, 0.016 * h * m), d, Vec3::Z));
        }
        // forearm, its muscle near the elbow, wrist
        let pn = if side > 0.0 { d2.cross(Vec3::Z) } else { Vec3::Z.cross(d2) }.normalize(); // palm normal (out of the palm)
        b.add(g, 0.012 * h, flat_cone(el, wr, r_el * 1.02, r_wr, 0.78, pn));
        b.add(g, 0.016 * h, ellipsoid(el + d2 * fa_len * 0.28 + pn.cross(d2) * 0.0, Vec3::new(r_fa * 1.0, 0.055 * h, r_fa * 0.82), d2, -pn));
        hand(&mut b, g, sfx, side, wr, d2, pn, hand_len, r_wr, grown);
    }

    // --- legs
    let r_th = h * mf(0.052, 0.056) * limb * lm.sqrt();
    let r_kn = h * mf(0.031, 0.03) * (1.0 + 0.15 * fat) * child_w;
    let r_ca = h * mf(0.033, 0.031) * limb * lm.sqrt();
    let r_an = h * mf(0.019, 0.017) * (1.0 + 0.08 * fat) * child_w;
    // keep a gap between the thighs: the hips spread as the thighs grow
    let min_sep = r_th * 0.95 + 0.004 * h;
    let hx = hip_sep.max(min_sep);
    let foot_len = h * 0.152 * lerp(1.04, 1.0, grown);
    for (side, sfx, g) in [(1.0f32, "l", G_LEG_L), (-1.0, "r", G_LEG_R)] {
        let hip = Vec3::new(side * hx, hip_y, -0.004 * h);
        let knee = Vec3::new(side * hx * 0.9, knee_y, 0.006 * h);
        let ank = Vec3::new(side * hx * 0.86, ankle_y, -0.004 * h);
        let out = (side * 7.0f32).to_radians();
        let fwd = Vec3::new(out.sin(), 0.0, out.cos());
        let heel_back = ank - fwd * 0.028 * h;
        let ball = Vec3::new(heel_back.x, 0.011 * h, heel_back.z) + fwd * foot_len * 0.72;
        let toe = Vec3::new(heel_back.x, 0.009 * h, heel_back.z) + fwd * foot_len;
        b.bone(&format!("thigh_{sfx}"), "pelvis", hip);
        b.bone(&format!("calf_{sfx}"), &format!("thigh_{sfx}"), knee);
        b.bone(&format!("foot_{sfx}"), &format!("calf_{sfx}"), ank);
        b.bone(&format!("ball_{sfx}"), &format!("foot_{sfx}"), ball);
        // thigh with its front and inner mass, knee cap, calf with its muscle, ankle bones
        b.add(g, 0.0, cone(hip + Vec3::new(side * 0.012 * h, 0.01 * h, -0.004 * h), knee, r_th, r_kn * 1.08));
        b.add(g, 0.025 * h, ellipsoid(lerp3(hip, knee, 0.4) + Vec3::new(0.0, 0.0, r_th * 0.35), Vec3::new(r_th * 0.75, 0.11 * h, r_th * 0.62 * (0.8 + 0.4 * musc.max(0.0))), (hip - knee).normalize(), Vec3::Z));
        b.add(g, 0.02 * h, ellipsoid(lerp3(hip, knee, 0.3) + Vec3::new(-side * r_th * 0.35, 0.0, -0.004 * h), Vec3::new(r_th * 0.6, 0.1 * h, r_th * 0.65) * (0.9 + 0.2 * fatp + 0.1 * (1.0 - sex)), (hip - knee).normalize(), Vec3::Z));
        b.add(g, 0.012 * h, ellipsoid(knee + Vec3::new(0.0, 0.004 * h, r_kn * 0.72), Vec3::new(r_kn * 0.45, r_kn * 0.5, r_kn * 0.25), Vec3::Y, Vec3::Z));
        b.add(g, 0.01 * h, cone(knee, ank, r_kn, r_an));
        b.add(g, 0.02 * h, ellipsoid(lerp3(knee, ank, 0.3) + Vec3::new(0.0, 0.0, -r_ca * 0.38), Vec3::new(r_ca * 0.85, 0.075 * h, r_ca * 0.62), (knee - ank).normalize(), Vec3::Z));
        for s2 in [1.0f32, -1.0] {
            b.add(g, 0.006 * h, Shape::Sphere { c: ank + Vec3::new(s2 * r_an * 0.85, -0.002 * h, 0.0), r: r_an * 0.42 });
        }
        // foot: heel, arch block, toes
        let fr = frame(Vec3::Y, fwd);
        b.add(g, 0.012 * h, Shape::Sphere { c: Vec3::new(heel_back.x, 0.026 * h, heel_back.z) + fwd * 0.017 * h, r: 0.024 * h });
        let mid = lerp3(Vec3::new(heel_back.x, 0.0, heel_back.z), ball, 0.55);
        b.add(g, 0.016 * h, Shape::RoundBox { c: Vec3::new(mid.x, 0.024 * h, mid.z), half: Vec3::new(0.019 * h, 0.01 * h, foot_len * 0.3), inv: fr.inverse(), round: 0.012 * h });
        b.add(g, 0.01 * h, Shape::RoundBox { c: lerp3(ball, toe, 0.45) + Vec3::new(0.0, 0.004 * h, 0.0) - fwd * 0.004 * h, half: Vec3::new(0.022 * h, 0.004 * h, foot_len * 0.11), inv: frame(Vec3::Y, fwd + Vec3::new(-side * 0.15, 0.0, 0.0)).inverse(), round: 0.009 * h });
    }

    // the order of attachment: limbs blend into the torso
    let mut attach = [0.0; GROUPS];
    attach[G_HEAD] = 0.035 * h;
    attach[G_ARM_L] = 0.03 * h;
    attach[G_ARM_R] = 0.03 * h;
    attach[G_LEG_L] = 0.045 * h;
    attach[G_LEG_R] = 0.045 * h;
    let marks = Landmarks {
        head: hf,
        eyes: marks_face.eyes,
        eye_r: marks_face.eye_r,
        eye_open: marks_face.eye_open,
        mouth_v: marks_face.mouth_v,
        mouth_half: marks_face.mouth_half,
        lip_w: marks_face.lip_w,
        jaw_pivot: hf.p(0.0, -0.13, -0.33),
        crown_y: crown,
        chin_y: chin,
        shoulder_y,
        chest_y,
        waist_y,
        hip_y,
        crotch_y: crotch,
        knee_y,
        ankle_y,
        neck_r,
        height: h,
        arm_dir,
    };
    // eyes as bones (look-at)
    let (el, er) = (marks.eyes[0], marks.eyes[1]);
    b.bone("eye_l", "head", el);
    b.bone("eye_r", "head", er);
    Body { parts: b.parts, lofts, attach_k: attach, finger_k: 0.005 * h, bones: b.bones, marks }
}

fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t
}

/// Palm, four fingers and the thumb, with their bones. `d` runs along the hand, `pn` out of the palm.
#[allow(clippy::too_many_arguments)]
fn hand(b: &mut B, g: usize, sfx: &str, side: f32, wr: Vec3, d: Vec3, pn: Vec3, lh: f32, r_wr: f32, grown: f32) {
    let across = pn.cross(d) * side; // towards the thumb (forward, +Z, for both hands)
    let across = if across.dot(Vec3::Z) < 0.0 { -across } else { across };
    let pw = lh * lerp(0.44, 0.42, grown);
    let palm_c = wr + d * lh * 0.24 - pn * lh * 0.01;
    let inv = Quat::from_mat3(&glam::Mat3::from_cols(across, d, across.cross(d))).inverse();
    b.add(g, 0.006 * lh / 0.19, Shape::RoundBox { c: palm_c, half: Vec3::new(pw * 0.38, lh * 0.19, lh * 0.022), inv, round: lh * 0.06 });
    // the wrist into the palm
    b.add(g, 0.012 * lh / 0.19, flat_cone(wr - d * lh * 0.05, wr + d * lh * 0.12, r_wr, r_wr * 1.02, 0.7, pn));
    // thenar (thumb) and hypothenar pads
    b.add(g, 0.008 * lh / 0.19, ellipsoid(wr + d * lh * 0.17 + across * pw * 0.3 - pn * lh * 0.04, Vec3::new(lh * 0.095, lh * 0.14, lh * 0.07), d, -pn));
    b.add(g, 0.008 * lh / 0.19, ellipsoid(wr + d * lh * 0.2 - across * pw * 0.32 - pn * lh * 0.03, Vec3::new(lh * 0.07, lh * 0.14, lh * 0.055), d, -pn));
    // fingers: across offset, knuckle along the hand, (proximal, middle, distal) lengths, radius, spread (deg)
    type Finger<'a> = (&'a str, f32, f32, [f32; 3], f32, f32);
    let fingers: [Finger; 4] = [
        ("index", 0.33, 0.47, [0.235, 0.14, 0.105], 0.05, 5.0),
        ("middle", 0.11, 0.48, [0.255, 0.16, 0.11], 0.052, 0.0),
        ("ring", -0.11, 0.465, [0.24, 0.15, 0.105], 0.049, -5.0),
        ("pinky", -0.32, 0.43, [0.185, 0.11, 0.095], 0.043, -11.0),
    ];
    let k = 0.004 * lh / 0.19;
    let hand_bone = format!("hand_{sfx}");
    for (i, (name, ofs, kn, lens, rad, spread)) in fingers.iter().enumerate() {
        let base = wr + d * lh * kn + across * pw * ofs - pn * lh * 0.012;
        let mut dir = Quat::from_axis_angle(pn, -side * spread.to_radians() * side * side) * d;
        // spread is around the palm normal; positive toward the thumb
        dir = (Quat::from_axis_angle(pn, 0.0) * dir).normalize();
        let tilt = (across * (spread / 60.0) + d).normalize();
        dir = (dir + tilt).normalize();
        let curls = [10.0f32, 14.0, 10.0];
        let mut p = base;
        let mut r0 = lh * rad;
        let curl_axis = across.cross(d).normalize(); // turning about this moves the finger towards the palm
        let curl_axis = if (Quat::from_axis_angle(curl_axis, 0.3) * d).dot(-pn) > 0.0 { curl_axis } else { -curl_axis };
        let mut parent = hand_bone.clone();
        for (j, (len, c)) in lens.iter().zip(curls).enumerate() {
            dir = (Quat::from_axis_angle(curl_axis, c.to_radians()) * dir).normalize();
            let bname = format!("{name}_0{}_{sfx}", j + 1);
            b.bone(&bname, &parent, p);
            parent = bname;
            let q = p + dir * lh * len;
            let r1 = r0 * if j == 2 { 0.8 } else { 0.9 };
            b.finger(g, (i + 1) as u8, k, flat_cone(p, q - dir * r1 * 0.6, r0, r1, 0.88, pn));
            p = q;
            r0 = r1;
        }
    }
    // thumb: from the base of the palm, out to the front and along
    let mut dir = (d * 0.62 + across * 0.62 - pn * 0.35).normalize();
    let mut p = wr + d * lh * 0.07 + across * pw * 0.2 - pn * lh * 0.03;
    let lens = [0.24f32, 0.16, 0.135];
    let rads = [0.068f32, 0.055, 0.05];
    let mut parent = hand_bone;
    let axis = d.cross(across).normalize();
    for j in 0..3 {
        let bname = format!("thumb_0{}_{sfx}", j + 1);
        b.bone(&bname, &parent, p);
        parent = bname;
        let q = p + dir * lh * lens[j];
        let r1 = lh * rads[j] * 0.88;
        b.finger(g, 5, k, flat_cone(p, q - dir * r1 * 0.5, lh * rads[j], r1, 0.85, pn));
        p = q;
        dir = (Quat::from_axis_angle(axis, -side * 0.0) * (dir + d * 0.25)).normalize();
    }
}

struct FaceMarks {
    eyes: [Vec3; 2],
    eye_r: f32,
    eye_open: [f32; 4],
    mouth_v: f32,
    mouth_half: f32,
    lip_w: f32,
}

/// The head: skull, jaw, cheeks, brow, nose, lips, eyelids, ears; the mouth slit and cavity carved out.
fn face(b: &mut B, r: &Resolved, f: &HeadFrame, grown: f32, old: f32, fat: f32) -> FaceMarks {
    let g = G_HEAD;
    let hh = f.hh;
    let sex = r.sex;
    let mf = |m: f32, w: f32| lerp(w, m, sex);
    let fatp = fat.max(0.0);
    let s = |name: &str| r.f(name);
    let child = 1.0 - grown;
    let p = |u: f32, v: f32, w: f32| f.p(u, v, w);
    let e = |c: Vec3, rr: Vec3| ellipsoid(c, rr * hh, f.dir(Vec3::Y), f.dir(Vec3::Z));
    let et = |c: Vec3, rr: Vec3, up: Vec3, fwd: Vec3| ellipsoid(c, rr * hh, f.dir(up), f.dir(fwd));
    let k = |x: f32| x * hh;

    // cranium (a child's is larger against the face), forehead slope
    let fh = s("forehead");
    b.add(g, k(0.12), e(p(0.0, 0.1 + 0.02 * child, -0.29), Vec3::new(0.335 + 0.02 * child, 0.43 + 0.02 * fh + 0.03 * child, 0.44 + 0.02 * child)));
    b.add(g, k(0.08), e(p(0.0, 0.17, -0.06 + 0.015 * fh), Vec3::new(0.27, 0.27, 0.2)));
    // jaw: the lower face, its angles and the chin
    let jw = 1.0 + 0.1 * s("jaw_width") + 0.05 * sex - 0.08 * child + 0.06 * fatp;
    let chin = s("chin");
    b.add(g, k(0.1), e(p(0.0, -0.2, -0.08), Vec3::new(0.225 * jw, 0.24, 0.26)));
    for sd in [1.0f32, -1.0] {
        // Broad masseter at the angle, then the jaw tapers along the mandible to the chin.
        let angle = p(sd * 0.213 * jw, -0.28 + 0.025 * child, -0.225);
        b.add(g, k(0.065), et(p(sd * 0.193 * jw, -0.197, -0.197),
            Vec3::new(0.055 + 0.01 * sex + 0.012 * fatp, 0.137, 0.089), Vec3::new(0.0, 1.0, -0.24), Vec3::Z));
        b.add(g, k(0.082), cone(angle, p(sd * 0.075 * (1.0 + 0.1 * chin), -0.447 - 0.012 * chin, 0.04), k(0.043 + 0.008 * sex), k(0.036)));
    }
    b.add(g, k(0.09), e(p(0.0, -0.44 - 0.015 * chin + 0.02 * child, 0.055 + 0.02 * chin - 0.02 * child), Vec3::new(0.11 + 0.025 * chin + 0.02 * sex, 0.065, 0.075)));
    // Fill the plane between the mandibular ridge and cheek so the gonial angle
    // reads as a change in slope rather than a separate knob under the cheek.
    b.add(g, k(0.08), e(p(0.0, -0.313, -0.088), Vec3::new(0.221 * jw, 0.142, 0.211)));
    // jowls and double chin with weight and age
    let jowl = 0.4 * old + 0.6 * fatp;
    if jowl > 0.15 {
        b.add(g, k(0.08), e(p(0.0, -0.45, -0.14), Vec3::new(0.15, 0.035 + 0.045 * jowl, 0.12)));
        for sd in [1.0f32, -1.0] {
            b.add(g, k(0.085), e(p(sd * 0.141, -0.329 - 0.024 * old, -0.017), Vec3::new(0.068, 0.084, 0.086) * (0.4 + 0.6 * jowl)));
        }
    }
    // cheekbones and cheeks (fuller in children and heavier people, hollow in the old)
    let cb = 1.0 + 0.25 * s("cheekbones");
    for sd in [1.0f32, -1.0] {
        // The zygomatic arch recedes towards the ear. Keep a separate, softer cheek pad below.
        let high = p(sd * 0.185, -0.096 + 0.026 * (cb - 1.0), 0.036);
        b.add(g, k(0.052), cone(high, p(sd * (0.252 + 0.05 * (cb - 1.0)), -0.063, -0.145), k(0.064 * cb), k(0.046 * cb)));
        let full = 0.6 + 0.6 * child + 0.6 * fatp - 0.4 * old;
        b.add(g, k(0.071), et(p(sd * 0.163, -0.175 - 0.041 * old, 0.006),
            Vec3::new(0.078 + 0.018 * full, 0.114, 0.056 + 0.046 * full),
            Vec3::new(sd * 0.28, 1.0, 0.12), Vec3::Z));
    }
    // maxilla and the muzzle around the mouth
    b.add(g, k(0.07), e(p(0.0, -0.26, 0.02), Vec3::new(0.155, 0.12, 0.135)));
    // brow ridge
    let brow = 1.0 + 0.3 * s("brow") + 0.35 * (sex - 0.5) - 0.4 * child;
    b.add(g, k(0.05), e(p(0.0, 0.085, 0.045), Vec3::new(0.26, 0.055, 0.075 + 0.012 * brow.max(0.2))));
    for sd in [1.0f32, -1.0] {
        b.add(g, k(0.035), e(p(sd * 0.135, 0.075, 0.06 + 0.008 * brow), Vec3::new(0.085, 0.04, 0.05) * brow.max(0.3).sqrt()));
    }

    // eyes: carved sockets, lids around the eyeball
    let re = 0.0118 * lerp(0.93, 1.0, grown) * (1.0 + 0.05 * s("eye_size")) / hh;
    let es = 0.133 * (1.0 + 0.07 * s("eye_spacing")) + 0.008 * child;
    let eyes = [p(es, 0.0, 0.052), p(-es, 0.0, 0.052)];
    let tilt = 0.12 * s("eye_tilt");
    let open_h = (0.36 + 0.06 * s("eye_size") + 0.06 * child - 0.08 * old).clamp(0.25, 0.6);
    let eye_open = [1.04, 1.16, open_h, tilt];
    for c in eyes {
        // A deeper cut at the bridge leaves the medial corner visible.
        b.sub(g, k(0.021), e(c + f.dir(Vec3::new(0.0, -0.035, 0.67)) * (re * hh), Vec3::new(1.23, 0.78 + open_h * 0.27, 1.78) * re));
    }
    // after the carve: a sphere just under the eyeball (the eyeball hides it) and the lid shell around the
    // opening
    for (i, c) in eyes.iter().enumerate() {
        let sd = if i == 0 { 1.0 } else { -1.0 };
        b.late(g, 0.0012, Shape::Sphere { c: *c, r: re * hh * 0.72 });
        b.late(g, 0.0055, Shape::Lid { c: *c, r: re * hh + 0.0019, inv: f.rot.inverse(), side: sd, inner: eye_open[0], outer: eye_open[1], half_h: eye_open[2], tilt: eye_open[3] });
    }
    // nose: bridge, tip, wings; nostrils carved
    let nl = 1.0 + 0.12 * s("nose_length") + 0.08 * old - 0.25 * child;
    let nw = 1.0 + 0.14 * s("nose_width") + 0.05 * old + 0.1 * (r.melanin - 0.4);
    let nb = 1.0 + 0.4 * s("nose_bridge") - 0.4 * child;
    let tip = p(0.0, -0.19 * nl, 0.205 + 0.03 * nl - 0.03 * child);
    let nasion = p(0.0, 0.02, 0.085 + 0.012 * nb);
    b.add(g, k(0.035), cone(nasion, tip - f.dir(Vec3::new(0.0, -0.02, 0.03)) * hh, k(0.026 * (0.8 + 0.2 * nw)), k(0.034 * nw)));
    b.add(g, k(0.025), e(tip, Vec3::new(0.04 * nw, 0.036, 0.037)));
    for sd in [1.0f32, -1.0] {
        b.add(g, k(0.02), e(p(sd * 0.05 * nw, -0.205 * nl, 0.145), Vec3::new(0.035 * nw, 0.03, 0.04)));
        b.sub(g, k(0.008), e(p(sd * 0.024 * nw, -0.235 * nl, 0.165 + 0.015 * nl), Vec3::new(0.016 * nw, 0.008, 0.024)));
    }
    // lips and the mouth: the slit is open a little so the jaw blend shape can part it
    let lf = (1.0 + 0.25 * s("lip_fullness") - 0.35 * old + 0.12 * (r.melanin - 0.4) + 0.08 * (1.0 - sex)).clamp(0.35, 1.35);
    let lw = 1.0 + 0.1 * s("lip_width") - 0.1 * child;
    let mv = -0.31 - 0.02 * (nl - 1.0);
    let lip_front = 0.175 - 0.02 * child;
    b.add(g, k(0.018), et(p(0.0, mv + 0.019 * lf, lip_front - 0.042), Vec3::new(0.1 * lw, 0.019 * lf, 0.04), Vec3::new(0.0, 1.0, -0.4), Vec3::Z));
    b.add(g, k(0.018), et(p(0.0, mv - 0.024 * lf, lip_front - 0.05), Vec3::new(0.092 * lw, 0.022 * lf, 0.042), Vec3::new(0.0, 1.0, 0.3), Vec3::Z));
    // philtrum ridge and chin cleft hints
    b.add(g, k(0.015), e(p(0.0, mv + 0.075, lip_front - 0.045), Vec3::new(0.03, 0.04, 0.03)));
    b.sub(g, k(0.004), e(p(0.0, mv, lip_front + 0.02), Vec3::new(0.1 * lw, 0.0016, 0.07)));
    b.sub(g, k(0.03), e(p(0.0, mv - 0.01, 0.01), Vec3::new(0.08, 0.05, 0.09)));
    // ears
    let ear = 1.0 + 0.1 * s("ear_size") + 0.12 * old + 0.08 * child;
    for sd in [1.0f32, -1.0] {
        let c = p(sd * 0.335, -0.05, -0.29);
        let up = Vec3::new(0.0, 1.0, -0.25);
        b.add(g, k(0.03), et(c, Vec3::new(0.035, 0.13 * ear, 0.075 * ear), up, Vec3::new(sd * 0.35, 0.0, 1.0)));
        b.sub(g, k(0.012), et(c + f.dir(Vec3::new(sd * 0.04, -0.01, 0.01)) * hh, Vec3::new(0.025, 0.085 * ear, 0.047 * ear), up, Vec3::new(sd * 0.35, 0.0, 1.0)));
        // the helix (the rolled rim, from the front of the top round the back to the lobe) and the antihelix (the
        // ridge inside it), added after the bowl is carved
        let upn = up.normalize();
        let fwd = Vec3::new(sd * 0.35, 0.0, 1.0).normalize();
        let side = upn.cross(fwd).normalize() * -sd;
        let side = if side.x * sd < 0.0 { -side } else { side };
        let rim = |th: f32, sc: f32, out: f32| -> Vec3 {
            let l = upn * (0.118 * ear * sc * th.sin()) + fwd * (0.068 * ear * sc * th.cos()) + side * out;
            c + f.dir(l) * hh
        };
        let steps = 9;
        for i in 0..steps {
            let (t0, t1) = (1.2 + 3.4 * i as f32 / steps as f32, 1.2 + 3.4 * (i + 1) as f32 / steps as f32);
            let rr = k(0.012 + 0.004 * (1.0 - ((t0 - 3.1).abs() / 1.8).min(1.0)));
            b.late(g, k(0.006), cone(rim(t0, 1.0, 0.014), rim(t1, 1.0, 0.014), rr, rr));
        }
        for i in 0..5 {
            let (t0, t1) = (1.7 + 2.2 * i as f32 / 5.0, 1.7 + 2.2 * (i + 1) as f32 / 5.0);
            b.late(g, k(0.006), cone(rim(t0, 0.62, 0.01), rim(t1, 0.62, 0.01), k(0.008), k(0.008)));
        }
    }
    let _ = mf;
    FaceMarks { eyes, eye_r: re * hh, eye_open, mouth_v: mv, mouth_half: 0.106 * lw, lip_w: lip_front }
}
