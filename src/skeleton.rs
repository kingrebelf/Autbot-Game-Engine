//! Skeleton hierarchy helpers shared by inverse kinematics (ik.rs) and retargeting (retarget.rs):
//! node names and parents, world transforms from a local pose, and the humanoid bone map that is
//! detected from bone names (Mixamo, Unreal/Quaternius, Blender/Rigify, VRM, CesiumMan-style and
//! numbered chains), with overrides.

use crate::anim::Trs;
use glam::{Quat, Vec3};
use serde_json::{json, Value};

/// A transform with one uniform scale (what IK works with; a non-uniform scale is averaged).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub t: Vec3,
    pub r: Quat,
    pub s: f32,
}

impl Xf {
    pub const IDENTITY: Xf = Xf { t: Vec3::ZERO, r: Quat::IDENTITY, s: 1.0 };

    pub fn of(l: &Trs) -> Xf {
        Xf { t: l.t, r: l.r, s: (l.s.x + l.s.y + l.s.z) / 3.0 }
    }
    /// `self` followed by the child transform `l` (parent * local).
    pub fn mul(&self, l: &Xf) -> Xf {
        Xf { t: self.t + self.r * (l.t * self.s), r: (self.r * l.r).normalize(), s: self.s * l.s }
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.t + self.r * (p * self.s)
    }
    pub fn inv_point(&self, p: Vec3) -> Vec3 {
        self.r.inverse() * (p - self.t) / self.s.max(1e-9)
    }
    pub fn inv_vector(&self, v: Vec3) -> Vec3 {
        self.r.inverse() * v / self.s.max(1e-9)
    }
}

/// Names, parents and rest pose of every node of a model, parents before children in `order`.
#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<Option<usize>>,
    pub order: Vec<usize>,
    pub rest: Vec<Trs>,
}

impl Skeleton {
    /// From names, parents and the rest pose (the order is worked out; cycles are cut).
    pub fn new(names: Vec<String>, parents: Vec<Option<usize>>, rest: Vec<Trs>) -> Skeleton {
        let n = parents.len();
        let depth: Vec<usize> = (0..n)
            .map(|i| {
                let (mut d, mut p) = (0, parents[i]);
                while let Some(q) = p {
                    d += 1;
                    if d > 256 {
                        break;
                    }
                    p = parents[q];
                }
                d
            })
            .collect();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|i| depth[*i]);
        Skeleton { names, parents, order, rest }
    }

    pub fn len(&self) -> usize {
        self.parents.len()
    }

    /// World (model-space) transforms of a local pose.
    pub fn world(&self, pose: &[Trs]) -> Vec<Xf> {
        let mut w = vec![Xf::IDENTITY; pose.len()];
        self.world_into(pose, &mut w);
        w
    }

    pub fn world_into(&self, pose: &[Trs], w: &mut Vec<Xf>) {
        w.resize(pose.len(), Xf::IDENTITY);
        for &n in &self.order {
            if n >= pose.len() {
                continue;
            }
            let l = Xf::of(&pose[n]);
            w[n] = match self.parents[n] {
                Some(p) if p < pose.len() => w[p].mul(&l),
                _ => l,
            };
        }
    }

    /// World transform of a node's parent (identity for a root).
    pub fn parent_world(&self, world: &[Xf], n: usize) -> Xf {
        self.parents[n].map(|p| world[p]).unwrap_or(Xf::IDENTITY)
    }

    /// Give node `n` the world rotation `q`, then bring the world transforms up to date.
    pub fn set_world_rot(&self, pose: &mut [Trs], world: &mut Vec<Xf>, n: usize, q: Quat) {
        let pw = self.parent_world(world, n);
        pose[n].r = (pw.r.inverse() * q).normalize();
        self.world_into(pose, world);
    }

    /// Turn node `n` by the world-space rotation `d` (and everything below it).
    pub fn rotate_world(&self, pose: &mut [Trs], world: &mut Vec<Xf>, n: usize, d: Quat) {
        let q = d * world[n].r;
        self.set_world_rot(pose, world, n, q);
    }

    /// Move node `n` by a world-space offset.
    pub fn translate_world(&self, pose: &mut [Trs], world: &mut Vec<Xf>, n: usize, d: Vec3) {
        let pw = self.parent_world(world, n);
        pose[n].t += pw.inv_vector(d);
        self.world_into(pose, world);
    }

    /// A node by name: exact, then ignoring case and any `prefix:` (mixamorig:Hips matches hips).
    pub fn find(&self, name: &str) -> Option<usize> {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return Some(i);
        }
        let strip = |s: &str| s.rsplit([':', '|']).next().unwrap_or(s).to_ascii_lowercase();
        let want = strip(name);
        self.names.iter().position(|n| strip(n) == want)
    }

    pub fn is_ancestor(&self, a: usize, mut n: usize) -> bool {
        let mut guard = 0;
        while let Some(p) = self.parents[n] {
            if p == a {
                return true;
            }
            n = p;
            guard += 1;
            if guard > 256 {
                break;
            }
        }
        false
    }

    /// Nodes from `root` down to `tip` (both included), if `root` is `tip` or one of its ancestors.
    pub fn chain(&self, root: usize, tip: usize) -> Option<Vec<usize>> {
        let mut v = vec![tip];
        let mut n = tip;
        while n != root {
            n = self.parents[n]?;
            v.push(n);
            if v.len() > 256 {
                return None;
            }
        }
        v.reverse();
        Some(v)
    }

    pub fn depth(&self, mut n: usize) -> usize {
        let mut d = 0;
        while let Some(p) = self.parents[n] {
            n = p;
            d += 1;
            if d > 256 {
                break;
            }
        }
        d
    }
}

// ------------------------------------------------------------------ humanoid bone map

/// The bones of the standard humanoid map, in a fixed order (names as in `humanoid_map`).
pub const BONES: &[&str] = &[
    "hips", "spine", "chest", "upper_chest", "neck", "head", "eye_l", "eye_r", //
    "shoulder_l", "upper_arm_l", "lower_arm_l", "hand_l", "shoulder_r", "upper_arm_r", "lower_arm_r", "hand_r", //
    "upper_leg_l", "lower_leg_l", "foot_l", "toes_l", "upper_leg_r", "lower_leg_r", "foot_r", "toes_r",
];

/// Index of a humanoid bone name in `BONES` (also takes VRM names such as leftUpperLeg).
pub fn bone_index(name: &str) -> Option<usize> {
    if let Some(i) = BONES.iter().position(|b| *b == name) {
        return Some(i);
    }
    let l = name.to_ascii_lowercase().replace(['_', ' ', '-', '.'], "");
    let (side, core) = if let Some(c) = l.strip_prefix("left") {
        ("_l", c)
    } else if let Some(c) = l.strip_prefix("right") {
        ("_r", c)
    } else {
        ("", l.as_str())
    };
    let core = match core {
        "upperchest" => "upper_chest",
        "upperarm" => "upper_arm",
        "lowerarm" => "lower_arm",
        "upperleg" => "upper_leg",
        "lowerleg" => "lower_leg",
        c => c,
    };
    let full = format!("{core}{side}");
    BONES.iter().position(|b| *b == full)
}

/// Which node plays each humanoid bone (indices into `BONES`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HumanoidMap {
    pub bones: Vec<Option<usize>>,
    /// naming convention it was detected from: mixamo, unreal, blender, vrm, generic
    pub convention: String,
}

impl HumanoidMap {
    pub fn get(&self, bone: &str) -> Option<usize> {
        bone_index(bone).and_then(|i| self.bones.get(i).copied().flatten())
    }
    pub fn set(&mut self, bone: &str, node: Option<usize>) {
        if let Some(i) = bone_index(bone) {
            self.bones.resize(BONES.len(), None);
            self.bones[i] = node;
        }
    }
    /// Both legs (upper, lower, foot) are known.
    pub fn has_legs(&self) -> bool {
        ["upper_leg_l", "lower_leg_l", "foot_l", "upper_leg_r", "lower_leg_r", "foot_r"].iter().all(|b| self.get(b).is_some())
    }
    pub fn has_arms(&self) -> bool {
        ["upper_arm_l", "lower_arm_l", "hand_l", "upper_arm_r", "lower_arm_r", "hand_r"].iter().all(|b| self.get(b).is_some())
    }
    /// Enough of a humanoid for retargeting: hips plus both legs.
    pub fn is_humanoid(&self) -> bool {
        self.get("hips").is_some() && self.has_legs()
    }

    pub fn to_json(&self, skel: &Skeleton) -> Value {
        let mut bones = serde_json::Map::new();
        let mut missing = vec![];
        for (i, b) in BONES.iter().enumerate() {
            match self.bones.get(i).copied().flatten() {
                Some(n) => {
                    bones.insert(b.to_string(), json!(skel.names.get(n).cloned().unwrap_or_default()));
                }
                None => missing.push(*b),
            }
        }
        json!({"convention": self.convention, "humanoid": self.is_humanoid(), "legs": self.has_legs(), "arms": self.has_arms(), "bones": bones, "missing": missing})
    }

    /// Replace bones from an override object `{bone: node name or index}` (null removes a bone).
    pub fn apply_overrides(&mut self, skel: &Skeleton, o: &Value) -> Result<(), String> {
        let Some(m) = o.as_object() else { return Err("humanoid_map override must be an object {bone: node name}".into()) };
        for (k, v) in m {
            if bone_index(k).is_none() {
                let hint = crate::settings::suggest(k, BONES.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                return Err(format!("'{k}' is not a humanoid bone{hint}; bones: {}", BONES.join(", ")));
            }
            let node = match v {
                Value::Null => None,
                Value::Number(n) => Some(n.as_u64().map(|i| i as usize).filter(|i| *i < skel.len()).ok_or(format!("{k}: no node {n}"))?),
                Value::String(s) => Some(skel.find(s).ok_or(format!("{k}: the model has no node '{s}'"))?),
                _ => return Err(format!("{k}: give a node name or index")),
            };
            self.set(k, node);
        }
        self.convention = format!("{} + override", self.convention);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    L,
    R,
    C,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Hips,
    Spine,
    Chest,
    UpperChest,
    Neck,
    Head,
    Eye,
    Shoulder,
    UpperArm,
    LowerArm,
    Hand,
    Arm,
    UpperLeg,
    LowerLeg,
    Foot,
    Toes,
    Leg,
}

/// Side and lower-case core of a bone name: "mixamorig:LeftUpLeg" -> (L, "upleg"),
/// "thigh_l" -> (L, "thigh"), "J_Bip_L_Foot" -> (L, "foot"), "upper_arm.R" -> (R, "upperarm").
fn split_name(name: &str) -> (Side, String) {
    let s = name.rsplit([':', '|']).next().unwrap_or(name);
    // a capital L or R glued to the end of a word: "ThighL", "HandR"
    let bytes = s.as_bytes();
    let mut side = Side::C;
    let mut s = s.to_string();
    if bytes.len() >= 3 && matches!(bytes[bytes.len() - 1], b'L' | b'R') && bytes[bytes.len() - 2].is_ascii_lowercase() {
        side = if bytes[bytes.len() - 1] == b'L' { Side::L } else { Side::R };
        s.pop();
    }
    let lower = s.to_ascii_lowercase();
    let mut tokens: Vec<String> = lower.split(['_', '.', '-', ' ']).filter(|t| !t.is_empty()).map(|t| t.to_string()).collect();
    // prefixes that carry no meaning
    while let Some(t) = tokens.first() {
        if matches!(t.as_str(), "mixamorig" | "def" | "j" | "bip" | "bip01" | "bip001" | "b" | "bn" | "jnt" | "skeleton" | "rig" | "cc" | "base") && tokens.len() > 1 {
            tokens.remove(0);
        } else {
            break;
        }
    }
    let mut core = String::new();
    for t in &tokens {
        match t.as_str() {
            "l" | "left" => side = Side::L,
            "r" | "right" => side = Side::R,
            "c" => {}
            _ => core.push_str(t),
        }
    }
    for (word, sd) in [("left", Side::L), ("right", Side::R)] {
        if let Some(i) = core.find(word) {
            side = sd;
            core.replace_range(i..i + word.len(), "");
        }
    }
    if side == Side::C && core.len() > 3 {
        // "lthigh", "rhand" (some exporters glue the side to the front)
        for (p, sd) in [("l", Side::L), ("r", Side::R)] {
            if let Some(rest) = core.strip_prefix(p)
                && ["thigh", "calf", "foot", "toe", "hand", "upperarm", "forearm", "clavicle", "shoulder", "knee", "shin"].iter().any(|w| rest.starts_with(w)) {
                    side = sd;
                    core = rest.to_string();
                    break;
                }
        }
    }
    let core: String = core.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    (side, core)
}

fn classify(name: &str) -> Option<(Side, Class)> {
    let (side, core) = split_name(name);
    if core.is_empty() || core.starts_with("ik") || core.starts_with("mch") || core.starts_with("org") || core.starts_with("ctrl") {
        return None;
    }
    const SKIP: &[&str] = &[
        "thumb", "index", "middle", "ring", "pinky", "little", "finger", "twist", "roll", "end", "top", "pole", "helper", "jaw", "tongue", "brow", "lid", "cheek",
        "lip", "nose", "weapon", "prop", "socket", "attach", "corrective", "metacarpal", "tail", "hair", "breast", "cloth", "skirt", "target",
    ];
    if SKIP.iter().any(|w| core.contains(w)) {
        return None;
    }
    use Class::*;
    const RULES: &[(&str, Class)] = &[
        ("toe", Toes),
        ("ball", Toes),
        ("foot", Foot),
        ("ankle", Foot),
        ("upleg", UpperLeg),
        ("upperleg", UpperLeg),
        ("thigh", UpperLeg),
        ("femur", UpperLeg),
        ("calf", LowerLeg),
        ("shin", LowerLeg),
        ("knee", LowerLeg),
        ("lowerleg", LowerLeg),
        ("lowleg", LowerLeg),
        ("leg", Leg),
        ("clavicle", Shoulder),
        ("shoulder", Shoulder),
        ("collar", Shoulder),
        ("forearm", LowerArm),
        ("lowerarm", LowerArm),
        ("lowarm", LowerArm),
        ("elbow", LowerArm),
        ("upperarm", UpperArm),
        ("uparm", UpperArm),
        ("hand", Hand),
        ("wrist", Hand),
        ("arm", Arm),
        ("hips", Hips),
        ("pelvis", Hips),
        ("hip", Hips),
        ("upperchest", UpperChest),
        ("chest", Chest),
        ("spine", Spine),
        ("torso", Spine),
        ("abdomen", Spine),
        ("waist", Spine),
        ("neck", Neck),
        ("head", Head),
        ("eye", Eye),
    ];
    let class = RULES.iter().find(|(w, _)| core.contains(w)).map(|r| r.1)?;
    let sided = matches!(class, Eye | Shoulder | UpperArm | LowerArm | Hand | Arm | UpperLeg | LowerLeg | Foot | Toes | Leg);
    match (sided, side) {
        // a hip with a side is the top of a leg (BVH "LeftHip")
        (false, Side::L | Side::R) if class == Hips => Some((side, UpperLeg)),
        (false, Side::L | Side::R) => None,
        (true, Side::C) => None,
        _ => Some((side, class)),
    }
}

/// The longest run of candidates that are ancestors of one another, top first.
fn longest_chain(skel: &Skeleton, cands: &[usize]) -> Vec<usize> {
    let mut best: Vec<usize> = vec![];
    for &c in cands {
        let mut chain: Vec<usize> = cands.iter().copied().filter(|&a| a == c || skel.is_ancestor(a, c)).collect();
        chain.sort_by_key(|&n| skel.depth(n));
        if chain.len() > best.len() || (chain.len() == best.len() && !best.is_empty() && skel.depth(c) < skel.depth(*best.last().unwrap())) {
            best = chain;
        }
    }
    best
}

/// Work out the humanoid map from bone names and the hierarchy.
pub fn detect(skel: &Skeleton) -> HumanoidMap {
    let classes: Vec<Option<(Side, Class)>> = skel.names.iter().map(|n| classify(n)).collect();
    let mut m = HumanoidMap { bones: vec![None; BONES.len()], convention: String::new() };
    let lower: Vec<String> = skel.names.iter().map(|n| n.to_ascii_lowercase()).collect();
    m.convention = if lower.iter().any(|n| n.starts_with("mixamorig")) {
        "mixamo"
    } else if lower.iter().any(|n| n.starts_with("j_bip")) {
        "vrm"
    } else if lower.iter().any(|n| n == "thigh_l" || n == "upperarm_l" || n == "spine_01") {
        "unreal"
    } else if skel.names.iter().any(|n| n.ends_with(".L") || n.ends_with(".R")) {
        "blender"
    } else {
        "generic"
    }
    .to_string();
    let of = |side: Side, set: &[Class]| -> Vec<usize> { (0..skel.len()).filter(|&i| classes[i].is_some_and(|(s, c)| s == side && set.contains(&c))).collect() };
    use Class::*;
    for (side, sfx) in [(Side::L, "_l"), (Side::R, "_r")] {
        // legs: anchor on an explicit foot, else take the chain from the top
        let chain = longest_chain(skel, &of(side, &[UpperLeg, LowerLeg, Foot, Toes, Leg]));
        if chain.len() >= 3 {
            let k = chain.iter().position(|&n| classes[n].unwrap().1 == Foot).filter(|&k| k >= 2).unwrap_or(2);
            m.set(&format!("upper_leg{sfx}"), Some(chain[k - 2]));
            m.set(&format!("lower_leg{sfx}"), Some(chain[k - 1]));
            m.set(&format!("foot{sfx}"), Some(chain[k]));
            m.set(&format!("toes{sfx}"), chain.get(k + 1).copied());
        }
        let chain = longest_chain(skel, &of(side, &[Shoulder, UpperArm, LowerArm, Hand, Arm]));
        if chain.len() >= 3 {
            let k = chain.iter().position(|&n| classes[n].unwrap().1 == Hand).filter(|&k| k >= 2).unwrap_or(chain.len().min(4) - 1);
            m.set(&format!("hand{sfx}"), Some(chain[k]));
            m.set(&format!("lower_arm{sfx}"), Some(chain[k - 1]));
            m.set(&format!("upper_arm{sfx}"), Some(chain[k - 2]));
            if k >= 3 {
                m.set(&format!("shoulder{sfx}"), Some(chain[k - 3]));
            }
        }
    }
    let shallowest = |cls: Class| (0..skel.len()).filter(|&i| classes[i].is_some_and(|(s, c)| s == Side::C && c == cls)).min_by_key(|&i| skel.depth(i));
    let common = |a: Option<usize>, b: Option<usize>| -> Option<usize> {
        let (a, b) = (a?, b?);
        let mut n = skel.parents[a];
        while let Some(p) = n {
            if p == b || skel.is_ancestor(p, b) {
                return Some(p);
            }
            n = skel.parents[p];
        }
        None
    };
    let leg_root = common(m.get("upper_leg_l"), m.get("upper_leg_r"));
    let hips = match (shallowest(Hips), leg_root) {
        // the named hips if the legs hang below it
        (Some(h), Some(r)) if h == r || skel.is_ancestor(h, r) => Some(r),
        (Some(h), None) => Some(h),
        (_, r) => r,
    };
    m.set("hips", hips);
    let arm_root = common(m.get("upper_arm_l"), m.get("upper_arm_r"));
    // neck and head: named ones below the hips
    let below = |n: usize| hips.is_none_or(|h| skel.is_ancestor(h, n));
    let necks: Vec<usize> = {
        let mut v: Vec<usize> = (0..skel.len()).filter(|&i| classes[i].is_some_and(|(s, c)| s == Side::C && c == Neck) && below(i)).collect();
        v.sort_by_key(|&i| skel.depth(i));
        v
    };
    let mut head = (0..skel.len()).filter(|&i| classes[i].is_some_and(|(s, c)| s == Side::C && c == Head) && below(i)).min_by_key(|&i| skel.depth(i));
    let mut neck = necks.first().copied();
    if head.is_none() && necks.len() >= 2 {
        // CesiumMan: neck_joint_1, neck_joint_2
        head = necks.last().copied();
    } else if head.is_none() {
        head = neck.and_then(|n| (0..skel.len()).find(|&c| skel.parents[c] == Some(n) && classes[c].is_none()));
    }
    if neck.is_none()
        && let Some(h) = head {
            neck = skel.parents[h].filter(|p| Some(*p) != hips && Some(*p) != arm_root && arm_root.is_none_or(|a| skel.is_ancestor(a, *p)));
        }
    m.set("head", head);
    m.set("neck", neck);
    // the spine: what lies between the hips and the neck (or the arms)
    if let Some(h) = hips {
        let top = neck.or(head).and_then(|n| skel.parents[n]).or(arm_root);
        if let Some(path) = top.and_then(|t| skel.chain(h, t)) {
            let p: Vec<usize> = path.into_iter().skip(1).collect();
            match p.len() {
                0 => {}
                1 => m.set("spine", Some(p[0])),
                2 => {
                    m.set("spine", Some(p[0]));
                    m.set("chest", Some(p[1]));
                }
                k => {
                    m.set("spine", Some(p[0]));
                    m.set("chest", Some(p[k - 2]));
                    m.set("upper_chest", Some(p[k - 1]));
                }
            }
        }
    }
    for (side, b) in [(Side::L, "eye_l"), (Side::R, "eye_r")] {
        let e = (0..skel.len()).find(|&i| classes[i] == Some((side, Eye)) && head.is_none_or(|h| skel.is_ancestor(h, i)));
        m.set(b, e);
    }
    m
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn trs(t: Vec3) -> Trs {
        Trs { t, r: Quat::IDENTITY, s: Vec3::ONE }
    }

    /// A skeleton from (name, parent name, local offset) rows, all with identity rotations.
    pub fn build(rows: &[(&str, &str, [f32; 3])]) -> Skeleton {
        let names: Vec<String> = rows.iter().map(|r| r.0.to_string()).collect();
        let parents = rows.iter().map(|r| if r.1.is_empty() { None } else { names.iter().position(|n| n == r.1) }).collect();
        let rest = rows.iter().map(|r| trs(Vec3::from(r.2))).collect();
        Skeleton::new(names, parents, rest)
    }

    /// A humanoid with the given bone names, in the order: hips, spine, chest, upper_chest, neck, head,
    /// shoulder, upper_arm, lower_arm, hand, upper_leg, lower_leg, foot, toes (with {s} for the side).
    pub fn humanoid(n: [&str; 14], left: &str, right: &str, extra: &[(&str, &str, [f32; 3])]) -> Skeleton {
        let mut rows: Vec<(String, String, [f32; 3])> = vec![
            ("Armature".into(), "".into(), [0.0, 0.0, 0.0]),
            (n[0].into(), "Armature".into(), [0.0, 1.0, 0.0]),
            (n[1].into(), n[0].into(), [0.0, 0.1, 0.0]),
            (n[2].into(), n[1].into(), [0.0, 0.15, 0.0]),
            (n[3].into(), n[2].into(), [0.0, 0.15, 0.0]),
            (n[4].into(), n[3].into(), [0.0, 0.15, 0.0]),
            (n[5].into(), n[4].into(), [0.0, 0.1, 0.0]),
        ];
        for (s, x) in [(left, 1.0f32), (right, -1.0)] {
            let f = |k: usize| n[k].replace("{s}", s);
            rows.push((f(6), n[3].into(), [0.05 * x, 0.1, 0.0]));
            rows.push((f(7), f(6), [0.12 * x, 0.0, 0.0]));
            rows.push((f(8), f(7), [0.28 * x, 0.0, 0.0]));
            rows.push((f(9), f(8), [0.25 * x, 0.0, 0.0]));
            rows.push((format!("{}Index1", f(9)), f(9), [0.08 * x, 0.0, 0.0]));
            rows.push((f(10), n[0].into(), [0.1 * x, -0.05, 0.0]));
            rows.push((f(11), f(10), [0.0, -0.45, 0.0]));
            rows.push((f(12), f(11), [0.0, -0.42, 0.0]));
            rows.push((f(13), f(12), [0.0, -0.06, 0.12]));
        }
        for e in extra {
            rows.push((e.0.into(), e.1.into(), e.2));
        }
        let r: Vec<(&str, &str, [f32; 3])> = rows.iter().map(|r| (r.0.as_str(), r.1.as_str(), r.2)).collect();
        build(&r)
    }

    fn check(skel: &Skeleton, want: &[(&str, &str)]) -> HumanoidMap {
        let m = detect(skel);
        for (bone, node) in want {
            let got = m.get(bone).map(|i| skel.names[i].as_str());
            assert_eq!(got, Some(*node), "{bone} in {:?}: {}", m.convention, m.to_json(skel));
        }
        assert!(m.is_humanoid() && m.has_arms(), "{}", m.to_json(skel));
        m
    }

    #[test]
    fn detects_mixamo_names() {
        let s = humanoid(
            ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head", "mixamorig:{s}Shoulder", "mixamorig:{s}Arm", "mixamorig:{s}ForeArm", "mixamorig:{s}Hand", "mixamorig:{s}UpLeg", "mixamorig:{s}Leg", "mixamorig:{s}Foot", "mixamorig:{s}ToeBase"],
            "Left",
            "Right",
            &[("mixamorig:HeadTop_End", "mixamorig:Head", [0.0, 0.2, 0.0]), ("mixamorig:LeftEye", "mixamorig:Head", [0.03, 0.05, 0.08]), ("mixamorig:LeftToe_End", "mixamorig:LeftToeBase", [0.0, 0.0, 0.05])],
        );
        let m = check(
            &s,
            &[("hips", "mixamorig:Hips"), ("spine", "mixamorig:Spine"), ("chest", "mixamorig:Spine1"), ("upper_chest", "mixamorig:Spine2"), ("neck", "mixamorig:Neck"), ("head", "mixamorig:Head"), ("shoulder_l", "mixamorig:LeftShoulder"), ("upper_arm_l", "mixamorig:LeftArm"), ("lower_arm_r", "mixamorig:RightForeArm"), ("hand_l", "mixamorig:LeftHand"), ("upper_leg_l", "mixamorig:LeftUpLeg"), ("lower_leg_l", "mixamorig:LeftLeg"), ("foot_r", "mixamorig:RightFoot"), ("toes_l", "mixamorig:LeftToeBase"), ("eye_l", "mixamorig:LeftEye")],
        );
        assert_eq!(m.convention, "mixamo");
    }

    #[test]
    fn detects_unreal_and_quaternius_names() {
        let s = humanoid(
            ["pelvis", "spine_01", "spine_02", "spine_03", "neck_01", "Head", "clavicle_{s}", "upperarm_{s}", "lowerarm_{s}", "hand_{s}", "thigh_{s}", "calf_{s}", "foot_{s}", "ball_{s}"],
            "l",
            "r",
            &[("thigh_twist_01_l", "thigh_l", [0.0, -0.2, 0.0]), ("calf_twist_01_l", "calf_l", [0.0, -0.2, 0.0]), ("ik_foot_l", "Armature", [0.1, 0.0, 0.0])],
        );
        let m = check(
            &s,
            &[("hips", "pelvis"), ("spine", "spine_01"), ("chest", "spine_02"), ("upper_chest", "spine_03"), ("neck", "neck_01"), ("head", "Head"), ("shoulder_l", "clavicle_l"), ("upper_arm_r", "upperarm_r"), ("lower_arm_l", "lowerarm_l"), ("hand_r", "hand_r"), ("upper_leg_l", "thigh_l"), ("lower_leg_l", "calf_l"), ("foot_l", "foot_l"), ("toes_r", "ball_r")],
        );
        assert_eq!(m.convention, "unreal");
    }

    #[test]
    fn detects_blender_rigify_names() {
        let s = humanoid(["hips", "spine", "chest", "upper_chest", "neck", "head", "shoulder.{s}", "upper_arm.{s}", "forearm.{s}", "hand.{s}", "thigh.{s}", "shin.{s}", "foot.{s}", "toe.{s}"], "L", "R", &[]);
        let m = check(&s, &[("hips", "hips"), ("spine", "spine"), ("upper_chest", "upper_chest"), ("upper_arm_l", "upper_arm.L"), ("lower_arm_r", "forearm.R"), ("upper_leg_r", "thigh.R"), ("lower_leg_l", "shin.L"), ("toes_l", "toe.L")]);
        assert_eq!(m.convention, "blender");
    }

    #[test]
    fn detects_vrm_names() {
        let s = humanoid(
            ["J_Bip_C_Hips", "J_Bip_C_Spine", "J_Bip_C_Chest", "J_Bip_C_UpperChest", "J_Bip_C_Neck", "J_Bip_C_Head", "J_Bip_{s}_Shoulder", "J_Bip_{s}_UpperArm", "J_Bip_{s}_LowerArm", "J_Bip_{s}_Hand", "J_Bip_{s}_UpperLeg", "J_Bip_{s}_LowerLeg", "J_Bip_{s}_Foot", "J_Bip_{s}_ToeBase"],
            "L",
            "R",
            &[("J_Adj_L_FaceEye", "J_Bip_C_Head", [0.03, 0.05, 0.08]), ("J_Adj_R_FaceEye", "J_Bip_C_Head", [-0.03, 0.05, 0.08])],
        );
        let m = check(&s, &[("hips", "J_Bip_C_Hips"), ("chest", "J_Bip_C_Chest"), ("upper_chest", "J_Bip_C_UpperChest"), ("shoulder_r", "J_Bip_R_Shoulder"), ("lower_leg_l", "J_Bip_L_LowerLeg"), ("toes_r", "J_Bip_R_ToeBase"), ("eye_r", "J_Adj_R_FaceEye")]);
        assert_eq!(m.convention, "vrm");
    }

    #[test]
    fn detects_cesium_man_numbered_chains() {
        // CesiumMan's joints: generic numbered chains, and the left arm counts down
        let s = build(&[
            ("Z_UP", "", [0.0, 0.0, 0.0]),
            ("Armature", "Z_UP", [0.0, 0.0, 0.0]),
            ("Skeleton_torso_joint_1", "Armature", [0.0, 1.0, 0.0]),
            ("leg_joint_R_1", "Skeleton_torso_joint_1", [-0.1, 0.0, 0.0]),
            ("leg_joint_R_2", "leg_joint_R_1", [0.0, -0.45, 0.0]),
            ("leg_joint_R_3", "leg_joint_R_2", [0.0, -0.45, 0.0]),
            ("leg_joint_R_5", "leg_joint_R_3", [0.0, -0.05, 0.1]),
            ("leg_joint_L_1", "Skeleton_torso_joint_1", [0.1, 0.0, 0.0]),
            ("leg_joint_L_2", "leg_joint_L_1", [0.0, -0.45, 0.0]),
            ("leg_joint_L_3", "leg_joint_L_2", [0.0, -0.45, 0.0]),
            ("leg_joint_L_5", "leg_joint_L_3", [0.0, -0.05, 0.1]),
            ("Skeleton_torso_joint_2", "Skeleton_torso_joint_1", [0.0, 0.2, 0.0]),
            ("torso_joint_3", "Skeleton_torso_joint_2", [0.0, 0.2, 0.0]),
            ("Skeleton_arm_joint_R", "torso_joint_3", [-0.2, 0.1, 0.0]),
            ("Skeleton_arm_joint_R__2_", "Skeleton_arm_joint_R", [-0.3, 0.0, 0.0]),
            ("Skeleton_arm_joint_R__3_", "Skeleton_arm_joint_R__2_", [-0.25, 0.0, 0.0]),
            ("Skeleton_arm_joint_L__4_", "torso_joint_3", [0.2, 0.1, 0.0]),
            ("Skeleton_arm_joint_L__3_", "Skeleton_arm_joint_L__4_", [0.3, 0.0, 0.0]),
            ("Skeleton_arm_joint_L__2_", "Skeleton_arm_joint_L__3_", [0.25, 0.0, 0.0]),
            ("Skeleton_neck_joint_1", "torso_joint_3", [0.0, 0.15, 0.0]),
            ("Skeleton_neck_joint_2", "Skeleton_neck_joint_1", [0.0, 0.1, 0.0]),
        ]);
        check(
            &s,
            &[("hips", "Skeleton_torso_joint_1"), ("spine", "Skeleton_torso_joint_2"), ("chest", "torso_joint_3"), ("neck", "Skeleton_neck_joint_1"), ("head", "Skeleton_neck_joint_2"), ("upper_leg_l", "leg_joint_L_1"), ("lower_leg_l", "leg_joint_L_2"), ("foot_l", "leg_joint_L_3"), ("toes_l", "leg_joint_L_5"), ("upper_arm_l", "Skeleton_arm_joint_L__4_"), ("lower_arm_l", "Skeleton_arm_joint_L__3_"), ("hand_l", "Skeleton_arm_joint_L__2_"), ("hand_r", "Skeleton_arm_joint_R__3_")],
        );
    }

    #[test]
    fn overrides_replace_bones_and_check_names() {
        let s = humanoid(["Hips", "Spine", "Chest", "UpperChest", "Neck", "Head", "{s}Shoulder", "{s}UpperArm", "{s}LowerArm", "{s}Hand", "{s}UpperLeg", "{s}LowerLeg", "{s}Foot", "{s}Toes"], "Left", "Right", &[]);
        let mut m = detect(&s);
        assert!(m.is_humanoid());
        m.apply_overrides(&s, &json!({"head": "Neck", "leftToes": null})).unwrap();
        assert_eq!(m.get("head"), s.find("Neck"));
        assert_eq!(m.get("toes_l"), None);
        assert!(m.apply_overrides(&s, &json!({"hed": "Neck"})).unwrap_err().contains("did you mean 'head'"));
        assert!(m.apply_overrides(&s, &json!({"head": "Nope"})).is_err());
        // a skeleton with no humanoid names finds nothing
        let tail = build(&[("a", "", [0.0; 3]), ("b", "a", [0.0, 1.0, 0.0]), ("c", "b", [0.0, 1.0, 0.0])]);
        assert!(!detect(&tail).is_humanoid());
    }

    #[test]
    fn world_transforms_and_rotations() {
        let s = build(&[("a", "", [0.0, 1.0, 0.0]), ("b", "a", [0.0, 1.0, 0.0]), ("c", "b", [0.0, 1.0, 0.0])]);
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        assert!((w[2].t - Vec3::new(0.0, 3.0, 0.0)).length() < 1e-6);
        s.rotate_world(&mut pose, &mut w, 1, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
        assert!((w[2].t - Vec3::new(-1.0, 2.0, 0.0)).length() < 1e-5, "{:?}", w[2].t);
        s.translate_world(&mut pose, &mut w, 0, Vec3::X);
        assert!((w[2].t - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);
        assert_eq!(s.chain(0, 2), Some(vec![0, 1, 2]));
        assert_eq!(s.chain(2, 0), None);
        assert_eq!(s.find("B"), Some(1));
    }
}
