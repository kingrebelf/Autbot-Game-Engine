//! The body: MakeHuman's base mesh shaped by a profile, and the skeleton inside it.
//!
//! The shape is a weighted sum of measured differences ("targets"): sex, age, ancestry, muscle and weight first
//! (MakeHuman's own weighting: baby, child, young, old), then stature, then the profile's sliders, then a set of
//! small facial differences only the seed knows, so that no two faces are the same.

use super::pack::{pack, Pack};
use super::profile::{Resolved, Rng, BODY, FACE};
use glam::{Quat, Vec3};

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// rest position in model space
    pub pos: Vec3,
    /// helper twist bone: (driver bone, axis in the driver's rest frame, fraction of the driver's twist)
    pub twist: Option<(String, Vec3, f32)>,
}

/// The head's frame: places on the face in head units (`hh`, the chin-to-crown height) from the point between the
/// eyes, u to the character's left, v up, w forward.
#[derive(Clone, Copy, Debug)]
pub struct HeadFrame {
    pub origin: Vec3,
    pub rot: Quat,
    pub hh: f32,
}

impl HeadFrame {
    /// A model-space point in head units.
    pub fn local(&self, p: Vec3) -> Vec3 {
        (self.rot.inverse() * (p - self.origin)) / self.hh
    }
}

/// Places on the body other steps need (metres).
#[derive(Clone, Debug)]
pub struct Landmarks {
    pub head: HeadFrame,
    /// eyeball centres (left, right)
    pub eyes: [Vec3; 2],
    pub mouth: Vec3,
    pub crown_y: f32,
    pub chin_y: f32,
    pub height: f32,
}

#[derive(Clone)]
pub struct Body {
    pub bones: Vec<Bone>,
    pub marks: Landmarks,
    /// every base-mesh vertex (skin first, then the helpers clothes hang on), metres, soles at y = 0
    pub v: Vec<Vec3>,
    /// metres per MakeHuman unit
    pub unit: f32,
    /// how far the lids are closed at rest (left, right; shares of a blink)
    pub lids: [f32; 2],
}

/// An adult iris is 11.7 mm across, a baby's hardly less (metres, half of it).
pub fn iris_radius(age: f32) -> f32 {
    0.00585 * (0.92 + 0.08 * super::rig::sstep(1.0, 14.0, age))
}

impl Body {
    pub fn bone(&self, name: &str) -> usize {
        self.bones.iter().position(|b| b.name == name).unwrap_or_else(|| panic!("no bone {name}"))
    }
    pub fn at(&self, name: &str) -> Vec3 {
        self.bones[self.bone(name)].pos
    }
    /// Move the whole body up (shoe soles lift the feet off the ground).
    pub fn lift(&mut self, dy: f32) {
        let d = Vec3::Y * dy;
        self.v.iter_mut().for_each(|p| *p += d);
        self.bones.iter_mut().skip(1).for_each(|b| b.pos += d);
        let m = &mut self.marks;
        m.head.origin += d;
        m.eyes.iter_mut().for_each(|e| *e += d);
        m.mouth += d;
        m.crown_y += dy;
        m.chin_y += dy;
    }
}

/// MakeHuman's age weights: (baby, child, young, old).
fn ages(years: f32) -> [f32; 4] {
    let a = if years < 25.0 { (years - 1.0) / 48.0 } else { 0.5 + (years - 25.0) / 130.0 };
    if a < 0.5 {
        let young = ((a - 0.1875) * 3.2).max(0.0);
        [(1.0 - 5.333 * a).max(0.0), ((5.333 * a).min(1.0) - young).max(0.0), young, 0.0]
    } else {
        let old = 2.0 * a - 1.0;
        [0.0, 0.0, 1.0 - old, old]
    }
}
/// (min, average, max) weights of a 0..1 slider.
fn three(x: f32) -> [f32; 3] {
    [(1.0 - 2.0 * x).max(0.0), 1.0 - (2.0 * x - 1.0).abs(), (2.0 * x - 1.0).max(0.0)]
}

/// The same for weight, past the measured ends: half of everybody is the ideal figure (`m/ideal-*`), beside which a man of
/// a hundred and twenty kilos only looked broad.
fn girth(x: f32, sex: f32) -> [f32; 3] {
    let [thin, _, heavy] = three(x);
    let (thin, heavy) = (thin * 1.25, (heavy * (1.5 + 0.7 * sex)).min(1.45));
    [thin, 1.0 - thin - heavy, heavy]
}

/// Base vertices in the middle of the upper and lower lip, where they meet.
const LIPS: [usize; 2] = [467, 468];
/// And in the corners of the mouth, left and right.
const CORNERS: [usize; 2] = [7129, 369];

/// Below this `mouth_line` a resting mouth looks sulky.
const LEVEL: f32 = -0.008;

/// How far the corners of the mouth lie above its middle, as a share of its width (below it: under 0).
fn mouth_line(v: &[Vec3]) -> f32 {
    let [l, r] = CORNERS.map(|i| v[i]);
    (l.y + r.y - v[LIPS[0]].y - v[LIPS[1]].y) * 0.5 / (l.x - r.x).max(1e-3)
}

const AGES: [&str; 4] = ["baby", "child", "young", "old"];
const LEVELS: [&str; 3] = ["min", "average", "max"];

/// The middle of the left or right eyeball. MakeHuman's own joint lies up to two millimetres off the opening its lids
/// leave, more on men and the old, so that eyes turned about it look down and apart; this one is straight behind the
/// middle of the iris (between three vertices of the helper mesh the eyes hang on).
fn eye_middle(p: &Pack, right: bool, v: &[Vec3]) -> Vec3 {
    let (at, w) = if right { ([14670, 14697, 14706], [0.5, 0.1034, 0.3966]) } else { ([14661, 14634, 14625], [0.5, 0.2714, 0.2286]) };
    let front: Vec3 = (0..3).map(|k| v[at[k]] * w[k]).sum();
    let joint = p.joint(if right { "joint-r-eye" } else { "joint-l-eye" }, v);
    Vec3::new(front.x, front.y, joint.z - 0.006)
}

/// The top of the head is a dome, whatever the sliders make of it: three centimetres under the crown a head is four fifths
/// as wide as where it is widest. Mixed at random, some were cones, a third narrower, plain to see under cropped hair, and
/// others as good as flat.
fn round_skull(p: &super::pack::Pack, v: &mut [Vec3]) {
    let on = |i: usize| p.base[i].y > 7.3 && p.base[i].y < 9.5 && p.base[i].x.abs() < 1.2 && !super::groom::is_ear(p.base[i]);
    // (of the skin: the mesh has places of its own above it, for hair to be hung on)
    let top = p.skin_tri.iter().flatten().map(|&i| i as usize).filter(|&i| on(i)).map(|i| v[i].y).fold(f32::MIN, f32::max);
    let tall = top - (v[LIPS[0]].y + v[LIPS[1]].y) * 0.5;
    // (from the crown to the mouth are four fifths of a head)
    let depth = |y: f32| (top - y) / (tall * 1.25);
    const N: usize = 40;
    let mut wide = [0.0f32; N];
    for t in &p.skin_tri {
        let t = t.map(|i| i as usize);
        if !t.iter().all(|&i| on(i)) {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (v[t[k]], v[t[(k + 1) % 3]]);
            for s in 0..8 {
                let q = a.lerp(b, s as f32 / 8.0);
                let j = (depth(q.y) * 100.0) as usize;
                if j < N {
                    wide[j] = wide[j].max(q.x.abs());
                }
            }
        }
    }
    let most = wide.iter().fold(0.0, |a: f32, &b| a.max(b));
    // how much wider or narrower it has to be at each hundredth of a head below the crown
    let mut need: [f32; N] = std::array::from_fn(|j| {
        let u = ((j as f32 + 0.5) / 30.0).min(1.0);
        let dome = most * (1.0 - (1.0 - u).powf(1.72)).sqrt() * 0.97;
        if wide[j] > 0.0 && j < 30 { (dome / wide[j]).clamp(0.86, 1.4) } else { 1.0 }
    });
    // (the last centimetre is one or two triangles: it goes with what is below it)
    let first = need[6];
    need[..6].fill(first);
    // (evenly from one height to the next)
    let soft: [f32; N] = std::array::from_fn(|j| {
        let (a, b) = (j.saturating_sub(4), (j + 5).min(N));
        need[a..b].iter().sum::<f32>() / (b - a) as f32
    });
    for i in (0..v.len()).filter(|&i| p.base[i].y > 7.0 && p.base[i].x.abs() < 1.2) {
        let d = (depth(v[i].y) * 100.0 - 0.5).max(0.0);
        let j = d as usize;
        if j + 1 < N {
            v[i].x *= soft[j] + (soft[j + 1] - soft[j]) * d.fract();
        }
    }
}

/// The vertex at the edge of the upper lid above the pupil (left, right).
pub const LID: [usize; 2] = [6785, 1];

/// Hold the upper lids where a relaxed eye does: the edge lies over the top of the iris, some two millimetres down,
/// lower on the old. (As MakeHuman leaves them they stand clear of it on some faces, a stare, and droop to the pupil on
/// others.) Returns how far they closed, in shares of a blink.
fn rest_lids(p: &Pack, r: &Resolved, rng: &mut Rng, v: &mut [Vec3]) -> [f32; 2] {
    let old = super::rig::sstep(45.0, 85.0, r.age);
    let both = rng.normal(0.35).clamp(-0.6, 0.6);
    [false, true].map(|right| {
        let mut d = vec![Vec3::ZERO; v.len()];
        p.add(&format!("e/eye-{}-closure", if right { "right" } else { "left" }), 1.0, &mut d);
        let (eye, e) = (eye_middle(p, right, v), LID[usize::from(right)]);
        // (millimetres above the pupil's middle; a unit is 100 mm; one lid hangs a trace lower than the other)
        let want = iris_radius(r.age) * 1000.0 - 1.5 - both - 0.6 * old - 0.2 * r.sex + rng.normal(0.18).clamp(-0.3, 0.3);
        // (never down to the pupil)
        let want = want.max(2.9);
        let close = ((v[e].y - eye.y) * 100.0 - want) / (-d[e].y * 100.0).max(1.0);
        let close = close.clamp(-0.2, 0.45);
        v.iter_mut().zip(&d).for_each(|(a, b)| *a += *b * close);
        close
    })
}

/// The vertices in MakeHuman's units, before they are scaled to the person's height, and the lids' rest.
fn shape(p: &Pack, r: &Resolved) -> (Vec<Vec3>, [f32; 2]) {
    let mut v = p.base.clone();
    let mut jobs: Vec<(String, f32)> = vec![];
    let ages = ages(r.age);
    for (g, gw) in [("male", r.sex), ("female", 1.0 - r.sex)] {
        for (a, aw) in AGES.iter().zip(ages) {
            let k = gw * aw;
            if k < 1e-3 {
                continue;
            }
            for (race, rw) in super::profile::ANCESTRY.iter().zip(r.ancestry) {
                jobs.push((format!("m/{race}-{g}-{a}"), k * rw));
            }
            let grown = matches!(*a, "young" | "old");
            // (children have no muscle variants)
            let muscle = if grown { three(r.muscle) } else { [0.0, 1.0, 0.0] };
            for (m, mw) in LEVELS.iter().zip(muscle) {
                for (w, ww) in LEVELS.iter().zip(if grown { girth(r.weight, r.sex) } else { three(r.weight) }) {
                    jobs.push((format!("m/{g}-{a}-{m}-{w}"), k * mw * ww));
                }
            }
            jobs.push((format!("m/ideal-{g}-{a}"), k * 0.5));
        }
    }
    for (n, w) in &jobs {
        if w.abs() > 1e-3 {
            p.add(n, *w, &mut v);
        }
    }
    // --- stature: most of the way with the target (long legs, the head keeps its size), the rest by scale
    let tall = |v: &[Vec3]| {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for t in &p.skin_tri {
            let y = v[t[0] as usize].y;
            lo = lo.min(y);
            hi = hi.max(y);
        }
        hi - lo
    };
    let h0 = tall(&v);
    // (a unit is a decimetre for adults; children are drawn at their own age's size)
    let want = r.height * 10.0;
    let side = if want > h0 { "max" } else { "min" };
    let mut d = vec![Vec3::ZERO; v.len()];
    for (g, gw) in [("male", r.sex), ("female", 1.0 - r.sex)] {
        for (a, aw) in AGES.iter().zip(ages) {
            if gw * aw > 1e-3 {
                p.add(&format!("m/height-{g}-{a}-{side}"), gw * aw, &mut d);
            }
        }
    }
    let full: Vec<Vec3> = v.iter().zip(&d).map(|(a, b)| *a + *b).collect();
    let reach = tall(&full) - h0;
    if reach.abs() > 0.05 {
        let t = ((want - h0) / reach * 0.75).clamp(0.0, 0.9);
        v.iter_mut().zip(&d).for_each(|(a, b)| *a += *b * t);
    }
    // --- the profile's sliders (a child's face varies less)
    let grown = super::rig::sstep(3.0, 17.0, r.age);
    let soft = 0.55 + 0.45 * grown;
    for (n, x) in FACE.iter().zip(&r.face) {
        // (a man's lips are the thinner, and MakeHuman's foreheads high ones)
        let usual = match *n {
            "lip_fullness" => -0.35 * r.sex * grown,
            // (nor are women's heads as broad for their necks and eyes)
            "jaw_width" => -0.30 * (1.0 - r.sex) * grown,
            "eye_size" => 0.14 * (1.0 - r.sex) * grown,
            "forehead" => -0.30 * grown,
            _ => 0.0,
        };
        p.axis(n, (x * 0.85 + usual).max(-1.0) * soft, &mut v);
    }
    for (n, x) in BODY.iter().zip(&r.body) {
        if *n == "head_size" {
            continue;
        }
        // (a girl has no bust to size)
        let k = if *n == "chest" { grown * grown } else { 1.0 };
        // (MakeHuman's men are built like swimmers: an ordinary man's shoulder joints are a fifth of his height apart.
        // A heavy one's chest needs the room: his arms would hang in it)
        let ordinary = if *n == "shoulder_width" { -0.72 * r.sex * grown * (1.0 - ((r.weight - 0.5) / 0.2).clamp(0.0, 1.0)) } else { 0.0 };
        p.axis(n, ((x * 0.8 + ordinary) * k).max(-1.05), &mut v);
    }
    // --- what only the seed knows
    let mut rng = Rng::new(r.seed ^ 0x5eed_face);
    // (a face is remembered by two or three things that stand out, the rest of it near the middle)
    let axes: Vec<&str> = p.hidden_axes().filter(|n| *n != "x_belly" && !n.starts_with("x_asym")).collect();
    let marked: [usize; 3] = std::array::from_fn(|_| (rng.u64() % axes.len() as u64) as usize);
    for n in p.hidden_axes() {
        let sd = match n {
            "x_belly" => 0.0,
            "x_eye_bag" | "x_laugh" | "x_double_chin" | "x_head_depth" | "x_chin_w" | "x_progn" | "x_brow_angle" => 0.15,
            // (what tells people apart from across a street is the head's outline, and close by the lips)
            "x_head_round" | "x_head_oval" | "x_head_diamond" => 0.27,
            "x_cupid" | "x_nose_vol" | "x_nose_w2" | "x_mouth_y" => 0.27,
            "x_chin_cleft" => 0.2,
            "x_head_age" => 0.1,
            // (a crooked mouth is a smirk)
            n if n.starts_with("x_asym") => if n.contains("mouth") || n.contains("jaw") || n.contains("cheek") { 0.06 } else if n.contains("brow") { 0.2 } else { 0.4 },
            _ => 0.21,
        };
        let mut x = rng.normal(sd).clamp(-0.75, 0.75);
        if marked.iter().any(|&k| axes[k] == n) {
            x += x.signum() * sd * 1.2;
        }
        let fat = r.weight - 0.5;
        let old = super::rig::sstep(35.0, 80.0, r.age);
        match n {
            "x_head_fat" => x = x * 0.6 + fat * 0.9,
            "x_double_chin" => x = x.max(0.0) * 0.5 + (fat * 1.3).max(0.0) + old * 0.2,
            "x_cheek_vol" => x += fat * 0.5 - old * 0.25 - super::rig::sstep(28.0, 50.0, r.age) * 0.12,
            "x_eye_bag" => x = x.abs() * 0.6 + old * 0.5,
            "x_laugh" => x = x.abs() * 0.6 + old * 0.55 + super::rig::sstep(28.0, 50.0, r.age) * 0.22,
            // (MakeHuman's resting face is stern: the brows ease and the mouth's corners lift a little)
            "x_brow_angle" => x += 0.85,
            // (a little: lifted in everybody, all of them wore the same smile)
            "x_mouth_ang" => x = (x * 0.8 + 0.32).max(0.08),
            "x_head_oval" => x += 0.40 * (1.0 - r.sex),
            // (wider than this, the bridge is a slab between the eyes)
            "x_nose_w1" | "x_nose_w2" => x = x.min(0.25),
            "x_belly" => x = (fat * 1.5).max(0.0) * grown,
            _ => {}
        }
        p.axis(n, x * soft, &mut v);
    }
    // the lips meet (as they come, a slit of teeth shows along the mouth's whole width)
    p.add("e/mouth-open", -0.06, &mut v);
    p.add("e/mouth-part-later", -0.08, &mut v);
    // (a mouth at rest is level, give or take a millimetre. MakeHuman's women, full lips above all, had corners that hung three
    // or four below the middle, and stood there with a pout)
    let line = mouth_line(&v);
    if line < LEVEL {
        let up = (LEVEL - line) * 0.75 * (v[CORNERS[0]].x - v[CORNERS[1]].x);
        for i in CORNERS {
            let c = p.base[i];
            for (q, b0) in v.iter_mut().zip(&p.base) {
                let d = *b0 - c;
                q.y += up * (-(d.x * d.x + d.z * d.z * 0.5) / (0.13 * 0.13) - d.y * d.y / (0.15 * 0.15)).exp();
            }
        }
    }
    // the trace of a smile, in some
    let trace = 0.11 * rng.f();
    v.iter_mut().zip(super::face::smile()).for_each(|(q, s)| *q += *s * trace);
    // --- no two halves of a face are alike: the line of the eyes and the mouth's a little askew, one half the wider,
    // the nose and the chin off the middle by a millimetre or two (all smooth, so that eyes and teeth go along)
    {
        let mut own = Rng::new(r.seed ^ 0x0a5c_e4ed);
        let mut at = |sd: f32| own.normal(sd).clamp(-2.0 * sd, 2.0 * sd) * grown.max(0.4);
        let (eyes, lips, nose, chin, wide, deep) = (at(0.007), at(0.012), at(0.013), at(0.018), at(0.012), at(0.012));
        // (the mouth's line goes with the eyes': one askew against the other is a mouth pulled up on one side)
        let lips = 0.6 * eyes + 0.35 * lips;
        let (eye, mouth) = ((p.base[LID[0]] + p.base[LID[1]]) * 0.5, (p.base[LIPS[0]] + p.base[LIPS[1]]) * 0.5);
        let (half, tall) = ((p.base[LID[0]].x - p.base[LID[1]].x).abs() * 0.5, eye.y - mouth.y);
        let bump = |y: f32, at: f32, r: f32| (-((y - at) / r).powi(2)).exp();
        for (q, b0) in v.iter_mut().zip(&p.base) {
            let k = super::rig::sstep(6.1, 6.5, b0.y) * if b0.x.abs() > 1.0 { 0.0 } else { 1.0 };
            if k == 0.0 {
                continue;
            }
            let x = (b0.x / half).clamp(-2.0, 2.0);
            let front = super::rig::sstep(-0.1, 0.5, b0.z);
            q.y += k * (eyes * bump(b0.y, eye.y, tall * 0.45) + lips * bump(b0.y, mouth.y, tall * 0.35)) * x * front;
            q.x += k * (nose * bump(b0.y, mouth.y + tall * 0.42, tall * 0.35) + chin * bump(b0.y, mouth.y - tall * 0.6, tall * 0.45)) * front + k * wide * b0.x.abs();
            q.z += k * deep * x * 0.5 * front;
        }
    }
    // --- the head's outline from the front: MakeHuman's is a block, as wide at the jaw and the temples as at the
    // cheekbones, and flat on top. People's jaws are four fifths as wide as their cheekbones, the forehead narrows
    // towards the hair, and the crown is a dome. (Eyes, nose and mouth stay where
    // they are, and so do the neck under a collar and the top of the head: the body is scaled by its height, and clothes
    // would fall differently)
    {
        let sm = super::rig::sstep;
        let girl = 1.0 - r.sex;
        for (q, b0) in v.iter_mut().zip(&p.base) {
            let (x, y) = (b0.x.abs(), b0.y);
            if !(6.1..9.5).contains(&y) || x > 1.2 {
                continue;
            }
            let side = sm(0.36, 0.74, x) * grown;
            let front = sm(0.30, 0.95, b0.z);
            let jaw = (0.115 + 0.01 * girl) * sm(6.45, 6.90, y) * (1.0 - sm(6.90, 7.32, y));
            let cheek = 0.045 * sm(6.90, 7.32, y);
            // (from the corner of the jaw it runs down to the chin in one line: a chin is half as wide as the face)
            let chin = (0.15 + 0.04 * girl) * grown * sm(6.10, 6.32, y) * (1.0 - sm(6.40, 6.86, y)) * sm(0.10, 0.44, x) * sm(0.25, 0.75, b0.z);
            let temple = 0.065 * front * sm(7.40, 7.80, y);
            let crown = 0.05 * sm(7.85, 8.25, y);
            q.x *= 1.0 - (jaw + cheek + temple + crown) * side - chin;
            // (a brow is round from side to side too, not a wall)
            q.z -= 0.075 * grown * sm(7.50, 7.80, y) * front * sm(0.12, 0.60, x);
            q.y -= 0.038 * grown * sm(8.10, 8.50, y) * sm(0.0, 0.55, x);
        }
    }
    round_skull(p, &mut v);
    // --- the head's size, about the top of the neck
    // (and their heads a little small for them: 13.2 hundredths of the height, chin to crown)
    let hs = r.b("head_size") * 0.05 + 0.050 * grown;
    if hs != 0.0 {
        let c = p.joint("neck_01", &v);
        let top = p.joint("head", &v).y;
        for (q, b0) in v.iter_mut().zip(&p.base) {
            // (by the neutral mesh's height, so the neck blends)
            let k = super::rig::sstep(5.9, 6.6, b0.y) * if b0.x.abs() > 1.6 { 0.0 } else { 1.0 };
            let mid = Vec3::new(0.0, top, c.z);
            *q += (*q - mid) * hs * k;
        }
    }
    let lids = rest_lids(p, r, &mut rng, &mut v);
    (v, lids)
}

pub fn build(r: &Resolved) -> Body {
    let p = pack();
    let (mut v, lids) = shape(p, r);
    // (a cloth tied over the ears presses them to the head: standing off it, one came out through the cloth)
    if r.clothing.iter().any(|g| matches!(g.kind.as_str(), "headscarf" | "coif" | "bonnet")) {
        for (v, q) in v.iter_mut().zip(&p.base).filter(|x| super::groom::is_ear(*x.1)) {
            v.x -= q.x.signum() * 0.72 * (q.x.abs() - 0.755);
        }
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for t in &p.skin_tri {
        let y = v[t[0] as usize].y;
        lo = lo.min(y);
        hi = hi.max(y);
    }
    let unit = r.height / (hi - lo);
    let ground = Vec3::Y * lo;
    v.iter_mut().for_each(|x| *x = (*x - ground) * unit);
    let j = |n: &str| p.joint(n, &v);
    let mut bones: Vec<Bone> = vec![];
    let mut add = |name: &str, parent: &str, pos: Vec3| {
        let parent = if parent.is_empty() { None } else { Some(bones.iter().position(|b| b.name == parent).unwrap_or_else(|| panic!("no bone {parent}"))) };
        bones.push(Bone { name: name.into(), parent, pos, twist: None });
    };
    add("root", "", Vec3::ZERO);
    for (n, up) in [("pelvis", "root"), ("spine_01", "pelvis"), ("spine_02", "spine_01"), ("spine_03", "spine_02"), ("neck_01", "spine_03"), ("head", "neck_01")] {
        add(n, up, j(n));
    }
    let mut twists = vec![];
    for s in ["l", "r"] {
        let n = |b: &str| format!("{b}_{s}");
        let (sh, el, wr) = (j(&n("upperarm")), j(&n("lowerarm")), j(&n("hand")));
        add(&n("clavicle"), "spine_03", j(&n("clavicle")));
        add(&n("upperarm"), &n("clavicle"), sh);
        add(&n("upperarm_twist_01"), &n("upperarm"), sh.lerp(el, 0.25));
        add(&n("lowerarm"), &n("upperarm"), el);
        add(&n("lowerarm_twist_01"), &n("lowerarm"), el.lerp(wr, 0.75));
        add(&n("hand"), &n("lowerarm"), wr);
        twists.push((n("upperarm_twist_01"), n("upperarm"), (el - sh).normalize(), -0.5));
        twists.push((n("lowerarm_twist_01"), n("hand"), (wr - el).normalize(), 0.5));
        for f in ["thumb", "index", "middle", "ring", "pinky"] {
            for k in 1..=3 {
                let up = if k == 1 { n("hand") } else { n(&format!("{f}_0{}", k - 1)) };
                let b = n(&format!("{f}_0{k}"));
                add(&b, &up, j(&b));
            }
        }
    }
    for s in ["l", "r"] {
        let n = |b: &str| format!("{b}_{s}");
        for (b, up) in [("thigh", "pelvis".to_string()), ("calf", n("thigh")), ("foot", n("calf")), ("ball", n("foot"))] {
            add(&n(b), &up, j(&n(b)));
        }
    }
    let eyes = [eye_middle(p, false, &v), eye_middle(p, true, &v)];
    add("eye_l", "head", eyes[0]);
    add("eye_r", "head", eyes[1]);
    for (b, driver, axis, f) in twists {
        if let Some(x) = bones.iter_mut().find(|x| x.name == b) {
            x.twist = Some((driver, axis, f));
        }
    }
    let crown_y = r.height;
    // the chin's lowest point: the skin in front of the jaw, below the mouth
    // (where the lips meet)
    let mouth = (v[LIPS[0]] + v[LIPS[1]]) * 0.5;
    let base_mouth = (p.base[LIPS[0]] + p.base[LIPS[1]]) * 0.5;
    let chin_y = (0..p.base.len())
        .filter(|&i| !p.ring[i].is_empty() && p.base[i].x.abs() < 0.15 && p.base[i].z > base_mouth.z - 0.35 && p.base[i].y < base_mouth.y && p.base[i].y > base_mouth.y - 0.55)
        .map(|i| v[i].y)
        .fold(mouth.y, f32::min);
    let head = HeadFrame { origin: (eyes[0] + eyes[1]) * 0.5, rot: Quat::IDENTITY, hh: crown_y - chin_y };
    Body { bones, marks: Landmarks { head, eyes, mouth, crown_y, chin_y, height: r.height }, v, unit, lids }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_pouts_at_rest() {
        let mut lines = vec![];
        for seed in 1u64..41 {
            let r = super::super::profile::resolve(&serde_json::json!({"seed": seed, "sex": 0, "age": 20 + (seed * 7) % 40})).unwrap();
            lines.push(mouth_line(&build(&r).v));
        }
        let least = lines.iter().copied().fold(f32::MAX, f32::min);
        println!("MOUTHS from {least:.3} to {:.3}", lines.iter().copied().fold(f32::MIN, f32::max));
        assert!(least > -0.035, "a mouth hangs at its corners: {least:.3} of its width");
        // (and still no two alike)
        assert!(lines.iter().filter(|l| **l > 0.0).count() > 3 && lines.iter().filter(|l| **l < -0.01).count() > 3, "{lines:.3?}");
    }
}
