//! Skeleton compatibility for animation retargeting: name bones to a common humanoid set
//! across the usual rigs (Mixamo, UE5/UE4 and Quaternius, Rigify, Unity humanoid/Biped, plain
//! names) and compare names and hierarchy.

use super::Store;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// A skeleton: bones in order with their parent's index.
#[derive(Clone, Debug, Default)]
pub struct Skeleton {
    pub bones: Vec<String>,
    pub parents: Vec<Option<usize>>,
}

pub fn read_gltf(path: &Path) -> Result<Skeleton, String> {
    let g = gltf::Gltf::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let doc = &g.document;
    let skin = doc.skins().max_by_key(|s| s.joints().count()).ok_or_else(|| format!("{} has no skeleton (no glTF skin)", path.display()))?;
    let joints: Vec<gltf::Node> = skin.joints().collect();
    let pos: HashMap<usize, usize> = joints.iter().enumerate().map(|(i, n)| (n.index(), i)).collect();
    let mut parents = vec![None; joints.len()];
    for (i, n) in joints.iter().enumerate() {
        for c in n.children() {
            if let Some(&ci) = pos.get(&c.index()) {
                parents[ci] = Some(i);
            }
        }
    }
    Ok(Skeleton { bones: joints.iter().map(|n| n.name().map(String::from).unwrap_or_else(|| format!("joint_{}", n.index()))).collect(), parents })
}

const PREFIXES: &[&str] = &["mixamorig:", "mixamorig_", "mixamorig1:", "mixamorig2:", "Armature|", "Armature_", "DEF-", "ORG-", "MCH-", "Bip01 ", "Bip001 ", "bip01_", "Bip01_", "Bip001_", "J_Bip_", "CC_Base_", "RigBody|"];

fn strip_prefixes(name: &str) -> &str {
    let mut n = name;
    for p in PREFIXES {
        if let Some(r) = n.strip_prefix(p) {
            n = r;
        }
    }
    match n.rfind(':') {
        Some(i) => &n[i + 1..],
        None => n,
    }
}

/// The canonical humanoid bone a name stands for, if recognised.
pub fn canonical(name: &str) -> Option<String> {
    let raw = strip_prefixes(name).to_lowercase();
    // side: Left/Right prefix, _l/_r, .l/.r or " l" suffix, l_/r_/"l " prefix (Biped: "L Thigh")
    let (side, rest) = if let Some(r) = raw.strip_prefix("left") {
        ("l", r.to_string())
    } else if let Some(r) = raw.strip_prefix("right") {
        ("r", r.to_string())
    } else if let Some(r) = ["_l", ".l", " l", "-l"].iter().find_map(|s| raw.strip_suffix(s)) {
        ("l", r.to_string())
    } else if let Some(r) = ["_r", ".r", " r", "-r"].iter().find_map(|s| raw.strip_suffix(s)) {
        ("r", r.to_string())
    } else if let Some(r) = ["l_", "l ", "l."].iter().find_map(|s| raw.strip_prefix(s)) {
        ("l", r.to_string())
    } else if let Some(r) = ["r_", "r ", "r."].iter().find_map(|s| raw.strip_prefix(s)) {
        ("r", r.to_string())
    } else {
        ("", raw.clone())
    };
    let core: String = rest.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let core = core.trim_matches('.').replace('.', "");
    let centre: Option<&str> = match core.as_str() {
        "hips" | "pelvis" | "hip" | "root.x" | "torso" | "spine0" => Some("hips"),
        "spine" | "spine01" | "spine1x" | "spine001" if side.is_empty() => Some("spine"),
        "spine1" | "spine02" | "spine002" | "chest" => Some("chest"),
        "spine2" | "spine03" | "spine003" | "upperchest" | "spine004" => Some("upper_chest"),
        "neck" | "neck01" | "spine005" | "neck1" => Some("neck"),
        "head" | "spine006" => Some("head"),
        _ => None,
    };
    if let Some(c) = centre
        && side.is_empty()
    {
        return Some(c.into());
    }
    if side.is_empty() {
        return None;
    }
    let limb: Option<String> = match core.as_str() {
        "shoulder" | "clavicle" => Some("shoulder".into()),
        "arm" | "upperarm" | "uparm" => Some("upper_arm".into()),
        "forearm" | "lowerarm" | "elbow" => Some("lower_arm".into()),
        "hand" | "wrist" => Some("hand".into()),
        "upleg" | "thigh" | "upperleg" | "hip" => Some("upper_leg".into()),
        "leg" | "calf" | "lowerleg" | "shin" | "knee" => Some("lower_leg".into()),
        "foot" | "ankle" => Some("foot".into()),
        "toebase" | "ball" | "toes" | "toe" | "toe01" => Some("toes".into()),
        _ => {
            // fingers: mixamo HandIndex1, UE index_01, Rigify f_index.01, thumb.01
            let f = core.trim_start_matches("hand").trim_start_matches("f");
            ["thumb", "index", "middle", "ring", "pinky"].iter().find_map(|fname| {
                let rest = f.strip_prefix(fname).or_else(|| if *fname == "pinky" { f.strip_prefix("little") } else { None })?;
                let num: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
                let k: u32 = num.parse().ok()?;
                (1..=4).contains(&k).then(|| format!("{fname}_{k}"))
            })
        }
    };
    limb.map(|l| format!("{l}_{side}"))
}

/// Which rig convention the bone names follow.
pub fn rig_type(s: &Skeleton) -> &'static str {
    let has = |f: &dyn Fn(&str) -> bool| s.bones.iter().filter(|b| f(b)).count() * 4 >= s.bones.len().max(1);
    if has(&|b| b.starts_with("mixamorig")) {
        "mixamo"
    } else if s.bones.iter().any(|b| b == "pelvis") && s.bones.iter().any(|b| b == "spine_01") && s.bones.iter().any(|b| b.ends_with("_l")) {
        "ue5/quaternius"
    } else if has(&|b| b.starts_with("DEF-") || b.ends_with(".L") || b.ends_with(".R")) {
        "rigify/blender"
    } else if has(&|b| b.starts_with("Bip01") || b.starts_with("Bip001")) {
        "3ds max biped"
    } else if s.bones.iter().any(|b| b == "Hips") && s.bones.iter().any(|b| b.starts_with("Left")) {
        "unity humanoid / plain"
    } else {
        "unknown"
    }
}

/// Bones every humanoid clip needs.
pub const CORE: &[&str] = &["hips", "spine", "chest", "neck", "head", "upper_arm_l", "lower_arm_l", "hand_l", "upper_arm_r", "lower_arm_r", "hand_r", "upper_leg_l", "lower_leg_l", "foot_l", "upper_leg_r", "lower_leg_r", "foot_r"];

fn canon_map(s: &Skeleton) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for (i, b) in s.bones.iter().enumerate() {
        if let Some(c) = canonical(b) {
            m.entry(c).or_insert(i);
        }
    }
    m
}

/// Nearest mapped ancestor of bone i, as a canonical name.
fn canon_parent(s: &Skeleton, i: usize, back: &HashMap<usize, String>) -> Option<String> {
    let mut p = s.parents[i];
    let mut guard = 0;
    while let Some(k) = p {
        if let Some(c) = back.get(&k) {
            return Some(c.clone());
        }
        p = s.parents[k];
        guard += 1;
        if guard > 256 {
            break;
        }
    }
    None
}

pub fn compare(a: &Skeleton, b: &Skeleton) -> Value {
    let exact = a.bones.iter().filter(|x| b.bones.contains(x)).count();
    let ma = canon_map(a);
    let mb = canon_map(b);
    let back_a: HashMap<usize, String> = ma.iter().map(|(k, v)| (*v, k.clone())).collect();
    let back_b: HashMap<usize, String> = mb.iter().map(|(k, v)| (*v, k.clone())).collect();
    let mut mapping = serde_json::Map::new();
    let mut hier = vec![];
    for (c, &ia) in &ma {
        if let Some(&ib) = mb.get(c) {
            mapping.insert(a.bones[ia].clone(), json!(b.bones[ib]));
            let pa = canon_parent(a, ia, &back_a);
            let pb = canon_parent(b, ib, &back_b);
            // a missing middle bone (no upper chest) is fine; a different known parent is not
            if pa != pb && pa.as_ref().is_some_and(|p| mb.contains_key(p)) && pb.as_ref().is_some_and(|p| ma.contains_key(p)) {
                hier.push(json!({"bone": c, "parent_in_a": pa, "parent_in_b": pb}));
            }
        }
    }
    let core_missing_a: Vec<&str> = CORE.iter().filter(|c| !ma.contains_key(**c)).copied().collect();
    let core_missing_b: Vec<&str> = CORE.iter().filter(|c| !mb.contains_key(**c)).copied().collect();
    let only_a: Vec<&String> = ma.keys().filter(|k| !mb.contains_key(*k)).collect();
    let only_b: Vec<&String> = mb.keys().filter(|k| !ma.contains_key(*k)).collect();
    let unmapped_a: Vec<&String> = a.bones.iter().enumerate().filter(|(i, _)| !back_a.contains_key(i)).map(|(_, n)| n).collect();
    let unmapped_b: Vec<&String> = b.bones.iter().enumerate().filter(|(i, _)| !back_b.contains_key(i)).map(|(_, n)| n).collect();
    let same_names = exact == a.bones.len() && exact == b.bones.len();
    let compatible = hier.is_empty() && (same_names || (core_missing_a.is_empty() && core_missing_b.is_empty()));
    let advice = if same_names {
        "identical bone names: clips play directly".to_string()
    } else if compatible {
        "same humanoid layout with different names: retarget with the mapping (rest poses may still differ; check A-pose vs T-pose)".to_string()
    } else if !core_missing_a.is_empty() || !core_missing_b.is_empty() {
        "not a full humanoid on both sides: clips will not retarget cleanly".to_string()
    } else {
        "hierarchy differs: retargeting needs manual fixes".to_string()
    };
    json!({
        "compatible": compatible,
        "advice": advice,
        "rig_a": rig_type(a),
        "rig_b": rig_type(b),
        "bones_a": a.bones.len(),
        "bones_b": b.bones.len(),
        "exact_matches": exact,
        "mapped": mapping.len(),
        "mapping": mapping,
        "missing_in_a": only_b,
        "missing_in_b": only_a,
        "core_missing_in_a": core_missing_a,
        "core_missing_in_b": core_missing_b,
        "unmapped_a": unmapped_a,
        "unmapped_b": unmapped_b,
        "hierarchy_mismatches": hier,
    })
}

fn load(store: &Store, s: &str) -> Result<Skeleton, String> {
    let p = super::resolve(store, &json!({"path": s}))?;
    match super::geom::ext_of(&p).as_str() {
        "gltf" | "glb" => read_gltf(&p),
        _ => {
            // fall back to bone names the index recorded (parents unknown)
            let idx = super::index::load(store);
            let a = idx.get_path(&p.to_string_lossy()).ok_or_else(|| format!("{} is not glTF/GLB: convert it with import_asset first", p.display()))?;
            let bones = a.mesh.as_ref().map(|m| m.bones.clone()).unwrap_or_default();
            if bones.is_empty() {
                return Err(format!("no bones known for {}: convert it with import_asset first", p.display()));
            }
            Ok(Skeleton { parents: vec![None; bones.len()], bones })
        }
    }
}

pub fn check_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let a = load(store, p["a"].as_str().unwrap_or(""))?;
    let b = load(store, p["b"].as_str().unwrap_or(""))?;
    Ok(compare(&a, &b))
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    fn humanoid(names: &[(&str, i32)]) -> Skeleton {
        Skeleton { bones: names.iter().map(|n| n.0.to_string()).collect(), parents: names.iter().map(|n| (n.1 >= 0).then_some(n.1 as usize)).collect() }
    }

    const MIXAMO: &[(&str, i32)] = &[
        ("mixamorig:Hips", -1), ("mixamorig:Spine", 0), ("mixamorig:Spine1", 1), ("mixamorig:Spine2", 2), ("mixamorig:Neck", 3), ("mixamorig:Head", 4),
        ("mixamorig:LeftShoulder", 3), ("mixamorig:LeftArm", 6), ("mixamorig:LeftForeArm", 7), ("mixamorig:LeftHand", 8),
        ("mixamorig:RightShoulder", 3), ("mixamorig:RightArm", 10), ("mixamorig:RightForeArm", 11), ("mixamorig:RightHand", 12),
        ("mixamorig:LeftUpLeg", 0), ("mixamorig:LeftLeg", 14), ("mixamorig:LeftFoot", 15), ("mixamorig:LeftToeBase", 16),
        ("mixamorig:RightUpLeg", 0), ("mixamorig:RightLeg", 18), ("mixamorig:RightFoot", 19), ("mixamorig:RightToeBase", 20),
        ("mixamorig:LeftHandIndex1", 9),
    ];
    const UE5: &[(&str, i32)] = &[
        ("root", -1), ("pelvis", 0), ("spine_01", 1), ("spine_02", 2), ("spine_03", 3), ("neck_01", 4), ("head", 5),
        ("clavicle_l", 4), ("upperarm_l", 7), ("lowerarm_l", 8), ("hand_l", 9),
        ("clavicle_r", 4), ("upperarm_r", 11), ("lowerarm_r", 12), ("hand_r", 13),
        ("thigh_l", 1), ("calf_l", 15), ("foot_l", 16), ("ball_l", 17),
        ("thigh_r", 1), ("calf_r", 19), ("foot_r", 20), ("ball_r", 21),
        ("index_01_l", 10),
    ];

    #[test]
    fn canonical_names() {
        assert_eq!(canonical("mixamorig:LeftUpLeg").as_deref(), Some("upper_leg_l"));
        assert_eq!(canonical("thigh_r").as_deref(), Some("upper_leg_r"));
        assert_eq!(canonical("DEF-thigh.L").as_deref(), Some("upper_leg_l"));
        assert_eq!(canonical("DEF-forearm.R").as_deref(), Some("lower_arm_r"));
        assert_eq!(canonical("pelvis").as_deref(), Some("hips"));
        assert_eq!(canonical("spine_01").as_deref(), Some("spine"));
        assert_eq!(canonical("mixamorig:Spine1").as_deref(), Some("chest"));
        assert_eq!(canonical("mixamorig:RightHandThumb2").as_deref(), Some("thumb_2_r"));
        assert_eq!(canonical("index_01_l").as_deref(), Some("index_1_l"));
        assert_eq!(canonical("DEF-f_pinky.01.L").as_deref(), Some("pinky_1_l"));
        assert_eq!(canonical("Bip01 L Thigh").as_deref(), Some("upper_leg_l"));
        assert_eq!(canonical("tail_03"), None);
    }

    #[test]
    fn mixamo_vs_ue5_is_compatible_and_missing_bones_reported() {
        let m = humanoid(MIXAMO);
        let u = humanoid(UE5);
        let r = compare(&m, &u);
        assert_eq!(r["rig_a"], "mixamo");
        assert_eq!(r["rig_b"], "ue5/quaternius");
        assert_eq!(r["compatible"], true, "{r}");
        assert_eq!(r["mapping"]["mixamorig:LeftUpLeg"], "thigh_l");
        assert!(r["unmapped_b"].as_array().unwrap().iter().any(|b| b == "root"));
        // a rig without legs
        let half: Vec<(&str, i32)> = MIXAMO[..14].to_vec();
        let r = compare(&humanoid(&half), &u);
        assert_eq!(r["compatible"], false);
        assert!(r["core_missing_in_a"].as_array().unwrap().iter().any(|b| b == "foot_l"));
        assert!(r["missing_in_a"].as_array().unwrap().iter().any(|b| b == "toes_l"));
        // hierarchy: hand parented to the spine
        let mut bad = humanoid(MIXAMO);
        bad.parents[9] = Some(2);
        let r = compare(&bad, &m);
        assert_eq!(r["compatible"], false);
        assert!(!r["hierarchy_mismatches"].as_array().unwrap().is_empty());
    }

    #[test]
    fn reads_gltf_skins() {
        let d = tmpdir("skel");
        let a = d.join("a.glb");
        let b = d.join("b.glb");
        write_skinned(&a, &[("Hips", -1), ("Spine", 0), ("Head", 1)], 1.0);
        write_skinned(&b, &[("Hips", -1), ("Spine", 0), ("Head", 1)], 2.0);
        let st = Store { dir: d.join("assets") };
        let r = check_tool(&st, &json!({"a": a.to_str().unwrap(), "b": b.to_str().unwrap()})).unwrap();
        assert_eq!(r["exact_matches"], 3);
        assert_eq!(r["compatible"], true);
        let s = read_gltf(&a).unwrap();
        assert_eq!(s.parents, vec![None, Some(0), Some(1)]);
    }
}
