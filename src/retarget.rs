//! Animation retargeting: play clips authored on one skeleton on another.
//!
//! Both skeletons get a humanoid map (skeleton.rs). Each mapped bone takes the source bone's rotation
//! relative to the source's rest pose, in model space, so differing bind orientations do not matter; a
//! per-bone correction lines the target's rest directions up with the source's (a T-pose clip plays
//! right on an A-pose rig). The hips' movement is scaled by the ratio of hip heights; every other bone
//! keeps the target's own lengths. Clips are baked at 30 frames a second into ordinary clips on a copy of
//! the target model (kept in memory, used by the entity field `animation_source`), or written into a new
//! .glb/.gltf by the tool `retarget_animation`.

use crate::anim::{Clip, Model, Trs};
use crate::skeleton::{HumanoidMap, Skeleton, Xf, BONES};
use glam::{Mat3, Quat, Vec3};
use serde_json::{json, Value};
use std::sync::Arc;

/// Frames a second retargeted clips are baked at.
pub const BAKE_FPS: f32 = 30.0;

/// The humanoid bone above each bone in `BONES` (for bones with no child to aim along).
fn humanoid_parent(b: &str) -> Option<&'static str> {
    Some(match b {
        "spine" => "hips",
        "chest" => "spine",
        "upper_chest" => "chest",
        "neck" => "upper_chest",
        "head" => "neck",
        "eye_l" | "eye_r" => "head",
        "shoulder_l" | "shoulder_r" => "upper_chest",
        "upper_arm_l" => "shoulder_l",
        "upper_arm_r" => "shoulder_r",
        "lower_arm_l" => "upper_arm_l",
        "lower_arm_r" => "upper_arm_r",
        "hand_l" => "lower_arm_l",
        "hand_r" => "lower_arm_r",
        "upper_leg_l" | "upper_leg_r" => "hips",
        "lower_leg_l" => "upper_leg_l",
        "lower_leg_r" => "upper_leg_r",
        "foot_l" => "lower_leg_l",
        "foot_r" => "lower_leg_r",
        "toes_l" => "foot_l",
        "toes_r" => "foot_r",
        _ => return None,
    })
}

/// The humanoid bones a bone aims at, first found wins.
fn humanoid_children(b: &str) -> &'static [&'static str] {
    match b {
        "spine" => &["chest", "upper_chest", "neck", "head"],
        "chest" => &["upper_chest", "neck", "head"],
        "upper_chest" => &["neck", "head"],
        "neck" => &["head"],
        "shoulder_l" => &["upper_arm_l"],
        "shoulder_r" => &["upper_arm_r"],
        "upper_arm_l" => &["lower_arm_l"],
        "upper_arm_r" => &["lower_arm_r"],
        "lower_arm_l" => &["hand_l"],
        "lower_arm_r" => &["hand_r"],
        "upper_leg_l" => &["lower_leg_l"],
        "upper_leg_r" => &["lower_leg_r"],
        "lower_leg_l" => &["foot_l"],
        "lower_leg_r" => &["foot_r"],
        "foot_l" => &["toes_l"],
        "foot_r" => &["toes_r"],
        _ => &[],
    }
}

struct Pair {
    a: usize,
    b: usize,
    /// turns the target's rest orientation so its bone points where the source's rest bone points
    corr: Quat,
}

/// How one skeleton's poses carry over to another.
pub struct Plan {
    pairs: Vec<Pair>,
    hips: (usize, usize),
    /// target hip height over source hip height
    pub scale: f32,
    /// turns the source's facing to the target's (about the vertical)
    face: Quat,
    a_rest: Vec<Xf>,
    b_rest: Vec<Xf>,
}

fn facing(map: &HumanoidMap, w: &[Xf]) -> Vec3 {
    match (map.get("upper_leg_l"), map.get("upper_leg_r")) {
        (Some(l), Some(r)) => {
            let f = (w[l].t - w[r].t).cross(Vec3::Y);
            Vec3::new(f.x, 0.0, f.z).normalize_or(Vec3::Z)
        }
        _ => Vec3::Z,
    }
}

fn hip_height(map: &HumanoidMap, w: &[Xf]) -> f32 {
    let hips = w[map.get("hips").unwrap()].t.y;
    let floor = ["foot_l", "foot_r", "toes_l", "toes_r"].iter().filter_map(|b| map.get(b)).map(|n| w[n].t.y).fold(f32::INFINITY, f32::min);
    (hips - floor.min(0.0)).max(1e-4)
}

/// Rotation of the frame with `up` as Y and `side` (made square to it) as X.
fn frame(up: Vec3, side: Vec3) -> Quat {
    let y = up.normalize_or(Vec3::Y);
    let x = (side - y * side.dot(y)).normalize_or(y.any_orthonormal_vector());
    let z = x.cross(y);
    Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize()
}

/// Plan a retarget from skeleton `a` (the clips' own) to skeleton `b`.
pub fn plan(a: &Skeleton, am: &HumanoidMap, b: &Skeleton, bm: &HumanoidMap) -> Result<Plan, String> {
    if !am.is_humanoid() {
        return Err(format!("the source is not a humanoid (needs hips and both legs; it has {})", am.to_json(a)["bones"]));
    }
    if !bm.is_humanoid() {
        return Err(format!("the target is not a humanoid (needs hips and both legs; it has {})", bm.to_json(b)["bones"]));
    }
    let (a_rest, b_rest) = (a.world(&a.rest), b.world(&b.rest));
    let face = crate::ik::arc(facing(am, &a_rest), facing(bm, &b_rest));
    let mut corr: Vec<Option<Quat>> = vec![None; BONES.len()];
    let mut pairs = vec![];
    for (i, bone) in BONES.iter().enumerate() {
        let (Some(na), Some(nb)) = (am.get(bone), bm.get(bone)) else { continue };
        let c = if *bone == "hips" {
            let dir = |m: &HumanoidMap, w: &[Xf], s: &Skeleton| {
                let up = ["spine", "chest", "upper_chest", "neck", "head"].iter().find_map(|x| m.get(x)).map(|n| w[n].t - w[m.get("hips").unwrap()].t).unwrap_or(Vec3::Y);
                let side = w[m.get("upper_leg_l").unwrap()].t - w[m.get("upper_leg_r").unwrap()].t;
                let _ = s;
                (up, side)
            };
            let (ua, sa) = dir(am, &a_rest, a);
            let (ub, sb) = dir(bm, &b_rest, b);
            Some(frame(face * ua, face * sa) * frame(ub, sb).inverse())
        } else {
            humanoid_children(bone).iter().find_map(|ch| {
                let (ca, cb) = (am.get(ch)?, bm.get(ch)?);
                let (da, db) = (face * (a_rest[ca].t - a_rest[na].t), b_rest[cb].t - b_rest[nb].t);
                (da.length_squared() > 1e-12 && db.length_squared() > 1e-12).then(|| crate::ik::arc(db, da))
            })
        };
        // bones with nothing to aim at keep the correction of the bone above them
        let mut up = humanoid_parent(bone);
        let mut c = c;
        while c.is_none() {
            match up {
                Some(p) => {
                    c = corr[BONES.iter().position(|x| *x == p).unwrap()];
                    up = humanoid_parent(p);
                }
                None => c = Some(Quat::IDENTITY),
            }
        }
        corr[i] = c;
        pairs.push(Pair { a: na, b: nb, corr: c.unwrap() });
    }
    let hips = (am.get("hips").unwrap(), bm.get("hips").unwrap());
    let scale = hip_height(bm, &b_rest) / hip_height(am, &a_rest);
    Ok(Plan { pairs, hips, scale, face, a_rest, b_rest })
}

/// The target skeleton's local pose for a source pose.
pub fn retarget_pose(p: &Plan, a: &Skeleton, b: &Skeleton, pose_a: &[Trs]) -> Vec<Trs> {
    let wa = a.world(pose_a);
    let mut want: Vec<Option<Quat>> = vec![None; b.len()];
    for pr in &p.pairs {
        let d = p.face * (wa[pr.a].r * p.a_rest[pr.a].r.inverse()) * p.face.inverse();
        want[pr.b] = Some((d * pr.corr * p.b_rest[pr.b].r).normalize());
    }
    let hips_at = p.b_rest[p.hips.1].t + p.face * (wa[p.hips.0].t - p.a_rest[p.hips.0].t) * p.scale;
    let mut out = b.rest.clone();
    let mut wb = vec![Xf::IDENTITY; b.len()];
    for &n in &b.order {
        let pw = b.parents[n].map(|q| wb[q]).unwrap_or(Xf::IDENTITY);
        if let Some(q) = want[n] {
            out[n].r = (pw.r.inverse() * q).normalize();
        }
        if n == p.hips.1 {
            out[n].t = pw.inv_point(hips_at);
        }
        wb[n] = pw.mul(&Xf::of(&out[n]));
    }
    out
}

/// One retargeted clip as sampled tracks.
pub struct Baked {
    pub name: String,
    pub times: Vec<f32>,
    pub rotations: Vec<(usize, Vec<Quat>)>,
    pub translations: Vec<(usize, Vec<Vec3>)>,
}

impl Baked {
    pub fn clip(&self) -> Clip {
        Clip::baked(self.name.clone(), self.times.clone(), self.rotations.clone(), self.translations.clone())
    }
}

/// The humanoid map of a model: detected, then the sidecar file's overrides.
pub fn map_of(mesh: &str, skel: &Skeleton) -> Result<HumanoidMap, String> {
    let mut m = crate::skeleton::detect(skel);
    if let Some(o) = crate::ik::sidecar_map(mesh) {
        m.apply_overrides(skel, &o)?;
    }
    Ok(m)
}

/// Bake clips of model `a` (all, or those named) for model `b`.
pub fn bake(a: &Model, am: &HumanoidMap, b: &Model, bm: &HumanoidMap, only: Option<&[String]>) -> Result<Vec<Baked>, String> {
    let (sa, sb) = (a.skeleton(), b.skeleton());
    let p = plan(&sa, am, &sb, bm)?;
    if let Some(names) = only {
        for n in names {
            if a.clip(n).is_none() {
                return Err(format!("the source has no clip '{n}'; it has: {}", a.clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")));
            }
        }
    }
    let mut out = vec![];
    for (ci, c) in a.clips.iter().enumerate() {
        if only.is_some_and(|o| !o.contains(&c.name)) {
            continue;
        }
        let frames = ((c.duration * BAKE_FPS).ceil() as usize).clamp(1, 100_000);
        let times: Vec<f32> = (0..=frames).map(|i| c.duration * i as f32 / frames as f32).collect();
        let nodes: Vec<usize> = p.pairs.iter().map(|x| x.b).collect();
        let mut rot: Vec<Vec<Quat>> = vec![Vec::with_capacity(times.len()); nodes.len()];
        let mut hips = Vec::with_capacity(times.len());
        for &t in &times {
            let pb = retarget_pose(&p, &sa, &sb, &a.pose(Some(ci), t));
            for (k, &n) in nodes.iter().enumerate() {
                let mut q = pb[n].r;
                // keep neighbouring keys on the same side so they blend the short way
                if let Some(prev) = rot[k].last()
                    && prev.dot(q) < 0.0 {
                        q = -q;
                    }
                rot[k].push(q);
            }
            hips.push(pb[p.hips.1].t);
        }
        out.push(Baked { name: c.name.clone(), times, rotations: nodes.into_iter().zip(rot).collect(), translations: vec![(p.hips.1, hips)] });
    }
    if out.is_empty() {
        return Err("the source has no clips".into());
    }
    Ok(out)
}

/// Key under which the retargeted copy of `mesh` with the clips of `source` is kept.
pub fn key(mesh: &str, source: &str) -> String {
    format!("{mesh}|from:{source}")
}

fn is_gltf(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    l.ends_with(".gltf") || l.ends_with(".glb")
}

fn load_pair(e: &mut crate::engine::Engine, mesh: &str, source: &str) -> Result<(Arc<Model>, Arc<Model>), String> {
    for p in [mesh, source] {
        if !is_gltf(p) {
            return Err(format!("'{p}' is not a glTF model (.gltf or .glb)"));
        }
        crate::agent::check_path(p, None)?;
    }
    let a = e.anims.model(source).map_err(|err| format!("{source}: {err}"))?;
    let b = e.anims.model(mesh).map_err(|err| format!("{mesh}: {err}"))?;
    Ok((a, b))
}

/// The model `mesh` playing the clips of `source`, retargeted (baked once, then kept).
pub fn model_for(e: &mut crate::engine::Engine, mesh: &str, source: &str) -> Result<Arc<Model>, String> {
    let k = key(mesh, source);
    if let Some(m) = e.anims.models.get(&k) {
        return m.clone();
    }
    let r = (|| {
        let (a, b) = load_pair(e, mesh, source)?;
        let (am, bm) = (map_of(source, &a.skeleton())?, map_of(mesh, &b.skeleton())?);
        let baked = bake(&a, &am, &b, &bm, None)?;
        Ok(Arc::new(b.with_clips(baked.iter().map(|x| x.clip()).collect())))
    })();
    e.anims.models.insert(k, r.clone());
    r
}

// ------------------------------------------------------------------ writing glTF

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Add the baked clips to a glTF document: data goes at the end of `bin`, which is buffer `buffer`.
fn add_animations(doc: &mut Value, bin: &mut Vec<u8>, buffer: usize, baked: &[Baked]) {
    let names: Vec<String> = doc["animations"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    for k in ["accessors", "bufferViews", "animations"] {
        if !doc[k].is_array() {
            doc[k] = json!([]);
        }
    }
    let mut put = |doc: &mut Value, floats: &[f32], count: usize, ty: &str, minmax: Option<(f32, f32)>| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend(floats.iter().flat_map(|x| x.to_le_bytes()));
        let views = doc["bufferViews"].as_array_mut().unwrap();
        views.push(json!({"buffer": buffer, "byteOffset": off, "byteLength": floats.len() * 4}));
        let view = views.len() - 1;
        let mut acc = json!({"bufferView": view, "componentType": 5126, "count": count, "type": ty});
        if let Some((lo, hi)) = minmax {
            acc["min"] = json!([lo]);
            acc["max"] = json!([hi]);
        }
        let accs = doc["accessors"].as_array_mut().unwrap();
        accs.push(acc);
        accs.len() - 1
    };
    for b in baked {
        let input = put(doc, &b.times, b.times.len(), "SCALAR", Some((b.times[0], *b.times.last().unwrap())));
        let mut samplers = vec![];
        let mut channels = vec![];
        for (node, qs) in &b.rotations {
            let f: Vec<f32> = qs.iter().flat_map(|q| q.to_array()).collect();
            let out = put(doc, &f, qs.len(), "VEC4", None);
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "rotation"}}));
            samplers.push(json!({"input": input, "output": out, "interpolation": "LINEAR"}));
        }
        for (node, ps) in &b.translations {
            let f: Vec<f32> = ps.iter().flat_map(|p| p.to_array()).collect();
            let out = put(doc, &f, ps.len(), "VEC3", None);
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "translation"}}));
            samplers.push(json!({"input": input, "output": out, "interpolation": "LINEAR"}));
        }
        let name = if names.contains(&b.name) { format!("{}_retargeted", b.name) } else { b.name.clone() };
        doc["animations"].as_array_mut().unwrap().push(json!({"name": name, "samplers": samplers, "channels": channels}));
    }
}

/// Write a copy of the glTF model `to` with the baked clips added. A .glb gets them in its binary chunk;
/// a .gltf gets an embedded buffer and must be written to its own folder (its other files are shared).
pub fn write_with_clips(to: &str, out: &std::path::Path, baked: &[Baked]) -> Result<(), String> {
    let bytes = std::fs::read(to).map_err(|e| format!("{to}: {e}"))?;
    let out_glb = out.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("glb"));
    let data = if bytes.starts_with(b"glTF") {
        if bytes.len() < 20 {
            return Err(format!("{to}: not a valid .glb"));
        }
        let jlen = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        if 20 + jlen > bytes.len() {
            return Err(format!("{to}: not a valid .glb"));
        }
        let mut doc: Value = serde_json::from_slice(&bytes[20..20 + jlen]).map_err(|e| format!("{to}: {e}"))?;
        let mut bin = vec![];
        let rest = &bytes[20 + jlen..];
        if rest.len() >= 8 && &rest[4..8] == b"BIN\0" {
            let blen = u32::from_le_bytes(rest[0..4].try_into().unwrap()) as usize;
            bin = rest[8..(8 + blen).min(rest.len())].to_vec();
        }
        if !doc["buffers"].is_array() || doc["buffers"].as_array().unwrap().is_empty() {
            doc["buffers"] = json!([{"byteLength": 0}]);
        }
        if doc["buffers"][0].get("uri").is_some() {
            return Err(format!("{to}: its first buffer is an outside file; convert it to a self-contained .glb first"));
        }
        if !out_glb {
            return Err("a .glb model is written as .glb: give out a .glb path".into());
        }
        add_animations(&mut doc, &mut bin, 0, baked);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        let mut js = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        while !js.len().is_multiple_of(4) {
            js.push(b' ');
        }
        let total = 12 + 8 + js.len() + 8 + bin.len();
        let mut o = Vec::with_capacity(total);
        o.extend_from_slice(b"glTF");
        o.extend_from_slice(&2u32.to_le_bytes());
        o.extend_from_slice(&(total as u32).to_le_bytes());
        o.extend_from_slice(&(js.len() as u32).to_le_bytes());
        o.extend_from_slice(b"JSON");
        o.extend_from_slice(&js);
        o.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        o.extend_from_slice(b"BIN\0");
        o.extend_from_slice(&bin);
        o
    } else {
        if out_glb {
            return Err("a .gltf model is written as .gltf: give out a .gltf path".into());
        }
        let mut doc: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{to}: {e}"))?;
        let dir = |p: &std::path::Path| std::fs::canonicalize(p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."))).ok();
        let outside = ["buffers", "images"].iter().any(|k| doc[*k].as_array().is_some_and(|a| a.iter().any(|x| x["uri"].as_str().is_some_and(|u| !u.starts_with("data:")))));
        if outside {
            if let Some(parent) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if dir(std::path::Path::new(to)) != dir(out) {
                return Err(format!("{to} uses files beside it: write out into the same folder (or retarget a .glb)"));
            }
        }
        if !doc["buffers"].is_array() {
            doc["buffers"] = json!([]);
        }
        let idx = doc["buffers"].as_array().unwrap().len();
        let mut bin = vec![];
        add_animations(&mut doc, &mut bin, idx, baked);
        doc["buffers"].as_array_mut().unwrap().push(json!({"byteLength": bin.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&bin))}));
        serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?
    };
    if let Some(parent) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
    }
    std::fs::write(out, data).map_err(|e| format!("{}: {e}", out.display()))
}

// ------------------------------------------------------------------ tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, int, string, Tool};
    vec![
        Tool::new("humanoid_map", "animation", "Which bone of a glTF model plays each humanoid bone (hips, spine, chest, neck, head, arms, legs, feet, toes, eyes), detected from the bone names (Mixamo, Unreal/Quaternius, Blender/Rigify, VRM, CesiumMan-style numbered chains). Overrides: the entity's data.humanoid_map {bone: node name}, or a file <model>.humanoid.json beside the model. Foot IK, reach targets and retargeting use it.")
            .param(int("id", "An entity whose mesh is a .gltf/.glb model."))
            .param(string("mesh", "Or the model file itself."))
            .param(any("override", "Try overrides without saving them: {bone: node name or index, ...} (null removes a bone)."))
            .returns("{mesh, convention, humanoid, legs, arms, bones: {hips: name, ...}, missing, forward, leg_length, nodes}")
            .run(|e, p| {
                let (mesh, data) = match (p.get("id").and_then(|v| v.as_u64()), p.get("mesh").and_then(|v| v.as_str())) {
                    (Some(id), _) => {
                        let c = e.scripts.ctx.borrow();
                        let x = c.entities.iter().find(|x| x.id == id as u32).ok_or(format!("no entity {id}"))?;
                        (x.mesh.clone(), x.data.get("humanoid_map").cloned())
                    }
                    (None, Some(m)) => (m.to_string(), None),
                    _ => return Err("pass id or mesh".into()),
                };
                if !is_gltf(&mesh) {
                    return Err(format!("'{mesh}' is not a glTF model: only .gltf and .glb models have skeletons"));
                }
                crate::agent::check_path(&mesh, None)?;
                let model = e.anims.model(&mesh)?;
                let mut o = data.filter(|v| v.is_object()).unwrap_or(json!({}));
                if let Some(extra) = p.get("override").filter(|v| !v.is_null()) {
                    let m = extra.as_object().ok_or("override must be an object {bone: node name}")?;
                    for (k, v) in m {
                        o[k] = v.clone();
                    }
                }
                let o = (!o.as_object().unwrap().is_empty()).then_some(o);
                let mut v = crate::ik::describe_map(e, &mesh, &model, o.as_ref())?;
                v["mesh"] = json!(mesh);
                Ok(v)
            }),
        Tool::new("retarget_animation", "animation", "Retarget clips from one humanoid glTF model onto another (rotations relative to each rest pose, hip movement scaled by hip height, the target keeps its bone lengths). With out, writes a copy of the target model with the clips added (.glb stays .glb; a .gltf gets an embedded buffer and must be written to its own folder). Without out, keeps them in memory. Either way an entity with mesh `to` and animation_source `from` plays them.")
            .param(string("from", "The model whose clips to take (.gltf/.glb).").req())
            .param(string("to", "The model to put them on (.gltf/.glb).").req())
            .param(arr("clips", "Clip names to take (default: all)."))
            .param(string("out", "Write the target model with the retargeted clips here (.glb or .gltf)."))
            .returns("{from, to, clips: [{name, seconds}], out?, scale, bones}")
            .run(|e, p| {
                let from = p["from"].as_str().ok_or("from required")?.to_string();
                let to = p["to"].as_str().ok_or("to required")?.to_string();
                let only: Option<Vec<String>> = match p.get("clips").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| "clips must be a list of clip names")?),
                    None => None,
                };
                let (a, b) = load_pair(e, &to, &from)?;
                let (sa, sb) = (a.skeleton(), b.skeleton());
                let (am, bm) = (map_of(&from, &sa)?, map_of(&to, &sb)?);
                let pl = plan(&sa, &am, &sb, &bm)?;
                let baked = bake(&a, &am, &b, &bm, only.as_deref())?;
                let clips: Vec<Value> = baked.iter().map(|x| json!({"name": x.name, "seconds": x.times.last().copied().unwrap_or(0.0)})).collect();
                let mut res = json!({"from": from, "to": to, "clips": clips, "scale": pl.scale, "bones": pl.pairs.len()});
                if let Some(out) = p.get("out").and_then(|v| v.as_str()) {
                    let path = crate::agent::check_path(out, Some(&["glb", "gltf"]))?;
                    write_with_clips(&to, &path, &baked)?;
                    res["out"] = json!(path.display().to_string());
                } else {
                    // keep them for entities with this mesh and animation_source
                    let all = if only.is_some() { bake(&a, &am, &b, &bm, None)? } else { baked };
                    e.anims.models.insert(key(&to, &from), Ok(Arc::new(b.with_clips(all.iter().map(|x| x.clip()).collect()))));
                    res["hint"] = json!(format!("spawn or update an entity with mesh '{to}' and animation_source '{from}' to play them"));
                }
                Ok(res)
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::tests::humanoid;
    use crate::skeleton::detect;
    use std::f32::consts::FRAC_PI_2;

    /// Skeleton B: limbs 1.4 times longer, every bone bound with a different orientation (each bone's
    /// local frame turned, the offsets turned to match so the rest shape is the same).
    fn twisted_long() -> Skeleton {
        let base = humanoid(["Hips", "Spine", "Chest", "UpperChest", "Neck", "Head", "{s}Shoulder", "{s}UpperArm", "{s}LowerArm", "{s}Hand", "{s}UpperLeg", "{s}LowerLeg", "{s}Foot", "{s}Toes"], "Left", "Right", &[]);
        let mut s = Skeleton::new(base.names.iter().map(|n| format!("B_{n}")).collect(), base.parents.clone(), base.rest.clone());
        let rest = base.world(&base.rest);
        // a rotation per node; rebuild locals so each node's world position is its old one scaled
        let rot = |i: usize| Quat::from_euler(glam::EulerRot::XYZ, 0.3 * i as f32, -0.7 + 0.2 * i as f32, 1.1 * (i % 3) as f32);
        let world_r: Vec<Quat> = (0..s.len()).map(rot).collect();
        let pos: Vec<Vec3> = rest.iter().map(|x| x.t * 1.4).collect();
        for n in 0..s.len() {
            let (pp, pr) = match s.parents[n] {
                Some(p) => (pos[p], world_r[p]),
                None => (Vec3::ZERO, Quat::IDENTITY),
            };
            s.rest[n].r = pr.inverse() * world_r[n];
            s.rest[n].t = pr.inverse() * (pos[n] - pp);
        }
        s
    }

    fn source() -> Skeleton {
        humanoid(["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head", "mixamorig:{s}Shoulder", "mixamorig:{s}Arm", "mixamorig:{s}ForeArm", "mixamorig:{s}Hand", "mixamorig:{s}UpLeg", "mixamorig:{s}Leg", "mixamorig:{s}Foot", "mixamorig:{s}ToeBase"], "Left", "Right", &[])
    }

    /// A source pose: thigh forward, knee bent, arm down and forward, hips moved and turned.
    fn posed(a: &Skeleton) -> Vec<Trs> {
        let mut p = a.rest.clone();
        let f = |n: &str| a.find(n).unwrap();
        p[f("mixamorig:LeftUpLeg")].r = Quat::from_rotation_x(-0.6);
        p[f("mixamorig:LeftLeg")].r = Quat::from_rotation_x(0.9);
        p[f("mixamorig:RightArm")].r = Quat::from_rotation_z(-1.2) * Quat::from_rotation_y(0.5);
        p[f("mixamorig:LeftForeArm")].r = Quat::from_rotation_y(0.8);
        p[f("mixamorig:Hips")].t += Vec3::new(0.1, -0.05, 0.2);
        p[f("mixamorig:Hips")].r = Quat::from_rotation_y(0.3);
        p
    }

    #[test]
    fn retargeted_pose_puts_end_effectors_in_proportionally_the_same_places() {
        let a = source();
        let b = twisted_long();
        let (am, bm) = (detect(&a), detect(&b));
        assert!(bm.is_humanoid(), "{}", bm.to_json(&b));
        let p = plan(&a, &am, &b, &bm).unwrap();
        assert!((p.scale - 1.4).abs() < 1e-3, "{}", p.scale);
        let pa = posed(&a);
        let pb = retarget_pose(&p, &a, &b, &pa);
        let (wa, wb) = (a.world(&pa), b.world(&pb));
        for bone in ["foot_l", "foot_r", "hand_l", "hand_r", "head", "lower_leg_l", "toes_l", "hips"] {
            let (na, nb) = (am.get(bone).unwrap(), bm.get(bone).unwrap());
            assert!((wa[na].t * 1.4 - wb[nb].t).length() < 1e-3, "{bone}: {} vs {}", wa[na].t * 1.4, wb[nb].t);
        }
        // B keeps its own bone lengths
        let (k, f) = (bm.get("lower_leg_l").unwrap(), bm.get("foot_l").unwrap());
        assert!(((wb[f].t - wb[k].t).length() - (b.rest[f].t.length())).abs() < 1e-4);
        // the rest pose carries over as the rest pose
        let pb = retarget_pose(&p, &a, &b, &a.rest);
        let w = b.world(&pb);
        let rest = b.world(&b.rest);
        for n in 0..b.len() {
            assert!((w[n].t - rest[n].t).length() < 1e-4, "{}", b.names[n]);
        }
    }

    #[test]
    fn a_t_pose_clip_plays_right_on_an_a_pose_rig() {
        let a = source();
        // B: arms hang 45 degrees down in its rest pose (A-pose)
        let mut b = source();
        for (s, sign) in [("Left", -1.0f32), ("Right", 1.0)] {
            let n = b.find(&format!("mixamorig:{s}Arm")).unwrap();
            b.rest[n].r = Quat::from_rotation_z(sign * std::f32::consts::FRAC_PI_4);
        }
        let (am, bm) = (detect(&a), detect(&b));
        let p = plan(&a, &am, &b, &bm).unwrap();
        // the source raises its left arm straight up
        let mut pa = a.rest.clone();
        pa[a.find("mixamorig:LeftArm").unwrap()].r = Quat::from_rotation_z(FRAC_PI_2);
        let pb = retarget_pose(&p, &a, &b, &pa);
        let (wa, wb) = (a.world(&pa), b.world(&pb));
        let dir = |w: &[Xf], m: &HumanoidMap| (w[m.get("hand_l").unwrap()].t - w[m.get("upper_arm_l").unwrap()].t).normalize();
        assert!(dir(&wa, &am).dot(dir(&wb, &bm)) > 0.9999, "{} vs {}", dir(&wa, &am), dir(&wb, &bm));
    }

    #[test]
    fn baked_clips_play_and_write_into_a_glb_and_gltf() {
        // the two-bone bar of anim.rs is no humanoid: retargeting refuses it with a reason
        let dir = std::env::temp_dir().join(format!("autbot_rt_{}", std::process::id()));
        let bar = crate::anim::load(&crate::anim::tests::write_bar(&dir)).unwrap();
        let s = bar.skeleton();
        let m = detect(&s);
        assert!(plan(&s, &m, &s, &m).err().unwrap().contains("not a humanoid"));
        // write baked tracks for the bar's "upper" node into a .gltf copy and load it back
        let q = Quat::from_rotation_z(0.5);
        let baked = vec![Baked { name: "bend".into(), times: vec![0.0, 0.5, 1.0], rotations: vec![(1, vec![Quat::IDENTITY, q, q])], translations: vec![] }];
        let out = dir.join("bar_rt.gltf");
        write_with_clips(dir.join("bar.gltf").to_str().unwrap(), &out, &baked).unwrap();
        let back = crate::anim::load(out.to_str().unwrap()).unwrap();
        let names: Vec<&str> = back.clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["bend", "bend_retargeted"]);
        let pose = back.pose(back.clip("bend_retargeted"), 0.75);
        assert!(pose[1].r.dot(q).abs() > 0.9999);
        // a .gltf with outside files must stay in its folder
        let elsewhere = std::env::temp_dir().join(format!("autbot_rt_other_{}", std::process::id())).join("x.gltf");
        assert!(write_with_clips(dir.join("bar.gltf").to_str().unwrap(), &elsewhere, &baked).unwrap_err().contains("same folder"));
        // a .glb round trip
        let glb = dir.join("bar.glb");
        // make a glb of the bar: its JSON with the buffer moved into the binary chunk
        let mut doc: Value = serde_json::from_slice(&std::fs::read(dir.join("bar.gltf")).unwrap()).unwrap();
        let bin = std::fs::read(dir.join("bar.bin")).unwrap();
        doc["buffers"] = json!([{"byteLength": bin.len()}]);
        let mut js = serde_json::to_vec(&doc).unwrap();
        while !js.len().is_multiple_of(4) {
            js.push(b' ');
        }
        let mut bb = bin.clone();
        while !bb.len().is_multiple_of(4) {
            bb.push(0);
        }
        let mut g = b"glTF".to_vec();
        g.extend(2u32.to_le_bytes());
        g.extend(((20 + js.len() + 8 + bb.len()) as u32).to_le_bytes());
        g.extend((js.len() as u32).to_le_bytes());
        g.extend(b"JSON");
        g.extend(&js);
        g.extend((bb.len() as u32).to_le_bytes());
        g.extend(b"BIN\0");
        g.extend(&bb);
        std::fs::write(&glb, g).unwrap();
        let out2 = dir.join("bar_rt.glb");
        write_with_clips(glb.to_str().unwrap(), &out2, &baked).unwrap();
        let back = crate::anim::load(out2.to_str().unwrap()).unwrap();
        assert_eq!(back.clips.len(), 2);
        assert!(back.pose(back.clip("bend_retargeted"), 1.0)[1].r.dot(q).abs() > 0.9999);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }
}
