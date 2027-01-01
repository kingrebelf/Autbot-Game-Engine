//! Write a generated character as a glTF binary (.glb): one node per bone, a skin, two skinned meshes (the face
//! mesh with the blend shapes, and the rest) and one material per kind of surface.
//!
//! Materials are named so the renderer picks the right shading by name (scene.rs `gltf_shading`): `skin` (skin
//! scattering), `hair_strands`, `eyebrow`, `eyelash`, `beard` (hair shading), `cloth_*` (fabric sheen), `eye`
//! (iris behind a clear cornea). Pictures are named, not held (`human:<name>`, pack.rs): the file is geometry, and a crowd shares
//! its textures; `embed` writes them in for other programs. Blend shapes are sparse accessors with their names in
//! `mesh.extras.targetNames`. Helper twist bones carry `extras.twist` {driver, axis, fraction}; the profile that made
//! the character is in `asset.extras.autbot_character`.

use super::{Character, Mat, Piece};
use glam::Vec3;
use serde_json::{json, Value};

struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn align(&mut self) {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
    }
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        let mut v = json!({"buffer": 0, "byteOffset": off, "byteLength": bytes.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.views.push(v);
        self.views.len() - 1
    }
    fn acc(&mut self, a: Value) -> usize {
        self.accessors.push(a);
        self.accessors.len() - 1
    }
    fn floats(&mut self, v: &[f32], count: usize, ty: &str, minmax: bool) -> usize {
        let view = self.view(bytemuck::cast_slice(v), Some(34962));
        let mut a = json!({"bufferView": view, "componentType": 5126, "count": count, "type": ty});
        if minmax && count > 0 {
            let k = v.len() / count;
            let mut lo = vec![f32::MAX; k];
            let mut hi = vec![f32::MIN; k];
            for c in v.chunks(k) {
                for i in 0..k {
                    lo[i] = lo[i].min(c[i]);
                    hi[i] = hi[i].max(c[i]);
                }
            }
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.acc(a)
    }
    /// A sparse VEC3 accessor of `count` zeros with values at `idx` (at least one entry).
    fn sparse3(&mut self, count: usize, idx: &[u32], vals: &[f32], minmax: bool) -> usize {
        let (idx, vals): (Vec<u32>, Vec<f32>) = if idx.is_empty() { (vec![0], vec![0.0; 3]) } else { (idx.to_vec(), vals.to_vec()) };
        let iv = self.view(bytemuck::cast_slice(&idx), None);
        let vv = self.view(bytemuck::cast_slice(&vals), None);
        let mut a = json!({"componentType": 5126, "count": count, "type": "VEC3",
            "sparse": {"count": idx.len(), "indices": {"bufferView": iv, "componentType": 5125}, "values": {"bufferView": vv}}});
        if minmax {
            let mut lo = [0.0f32; 3];
            let mut hi = [0.0f32; 3];
            for c in vals.chunks(3) {
                for i in 0..3 {
                    lo[i] = lo[i].min(c[i]);
                    hi[i] = hi[i].max(c[i]);
                }
            }
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.acc(a)
    }
}

/// The colour of the fine hairs that stand off cloth and catch the light at its edge: mostly that of the light, a third
/// the dye's (entity.wgsl `redye` works it out again for another dye).
fn fuzz(dye: [f32; 3], share: f32) -> [f32; 3] {
    let l = 0.2 * dye[0] + 0.7 * dye[1] + 0.1 * dye[2];
    dye.map(|d| ((l + (d - l) * 0.35) * share + 0.004 + 0.012 * share).min(1.0))
}

/// The glTF material of a piece (the renderer picks its shading from the name: skin, hair, cloth...). Cloth gets an
/// explicit sheen of its own colour, dimmed: the renderer's default for a cloth name is meant for white base colours.
fn material(p: &Piece, r: &super::profile::Resolved, tex: &mut dyn FnMut(&str) -> usize) -> Value {
    let c = p.tint;
    let rough = r.skin_roughness * 0.4 + 0.32;
    let pbr = |r: f32| json!({"baseColorFactor": [c[0], c[1], c[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": r});
    // (alpha: strands are cut out; the renderer dithers the edge, docs/RENDERING.md)
    let strands = |n: &str, r: f32, cut: f32| json!({"name": n, "alphaMode": "MASK", "alphaCutoff": cut, "doubleSided": true, "pbrMetallicRoughness": pbr(r)});
    // ribbons of the strand atlas (groom.rs): see-through by its alpha, their colour worked out from the hair's own and
    // the grey in it (scene.rs `gltf_shading`, pbr.wgsl)
    // (and the skin it grows on, for the shade of the roots over the scalp)
    let scalp = super::scalp_colour(r);
    // (a band of light needs locks that lie alongside each other. Cropped hair ends everywhere and points every way: each of its
    // ribbons had a pale spot of its own, and the back of a head was a leopard's)
    // (the longer locks on top of short hair show some of it: without any, black hair was a hole in the picture)
    let shine = match r.hair_style.as_str() {
        "short" => 0.42,
        "fade" | "buzz" | "afro" => 0.18,
        _ => 1.0,
    };
    let grown = |n: &str, r: f32| json!({"name": n, "alphaMode": "BLEND", "doubleSided": true, "pbrMetallicRoughness": pbr(r), "extras": {"strands": {"grey": super::groom::GREY, "skin": scalp, "shine": if n == "hair_strands" { shine } else { 1.0 }}}});
    let mut v = match &p.mat {
        // (what the skin shader needs to know of the person beside the picture, scene.rs `gltf_shading`)
        Mat::Skin => json!({"name": "skin", "pbrMetallicRoughness": pbr(rough), "extensions": {"AUTBOT_skin": super::skin_traits(r)}}),
        Mat::Nail => json!({"name": "nail", "pbrMetallicRoughness": pbr(0.34)}),
        Mat::Eye => json!({"name": "eye", "pbrMetallicRoughness": pbr(0.3), "extensions": {"AUTBOT_eye": {"age": super::rig::sstep(40.0, 85.0, r.age)}}}),
        Mat::Teeth => json!({"name": "teeth", "pbrMetallicRoughness": pbr(0.3)}),
        Mat::Tongue => json!({"name": "tongue", "pbrMetallicRoughness": pbr(0.4)}),
        Mat::Lash if p.tex == "strands" => grown("eyelash", 0.55),
        Mat::Lash => strands("eyelash", 0.6, 0.35),
        Mat::Brow => grown("eyebrow", 0.55),
        Mat::Beard => grown(if p.name == "stubble" { "beard_stubble" } else { "beard" }, 0.5),
        // (coils point every way: no band of light runs over them)
        Mat::HairCards => grown("hair_strands", if p.name == "hair_coils" { 0.85 } else { 0.42 }),
        Mat::Cloth(k) => {
            let m = super::pack::mean_color(&p.tex);
            let sheen = [0, 1, 2].map(|i| (c[i] * m[i] * 0.35 + 0.01).min(1.0));
            json!({"name": format!("cloth_{k}"), "pbrMetallicRoughness": pbr(if k == "shoes" { 0.7 } else { 0.9 }), "extensions": {"KHR_materials_sheen": {"sheenColorFactor": sheen, "sheenRoughnessFactor": 0.6}}})
        }
        Mat::Leather(k) => json!({"name": format!("leather_{k}"), "pbrMetallicRoughness": pbr(0.45)}),
        Mat::Plain(k, r) => json!({"name": k, "pbrMetallicRoughness": pbr(*r)}),
    };
    if let Some(s) = &p.stuff {
        // (what it is made of, for the threads the renderer draws from close by: scene.rs `gltf_shading`)
        v["extras"] = json!({"stuff": s.packed()});
        if !matches!(&p.mat, Mat::Cloth(k) if k == "shoes") {
            let (rough, share, sheen) = s.surface();
            let m = super::pack::mean_color(&p.tex);
            v["pbrMetallicRoughness"]["roughnessFactor"] = json!(rough);
            if matches!(p.mat, Mat::Cloth(_)) {
                let c = fuzz([0, 1, 2].map(|i| c[i] * m[i]), share);
                v["extensions"] = json!({"KHR_materials_sheen": {"sheenColorFactor": c, "sheenRoughnessFactor": sheen}});
            }
        }
    }
    if matches!(&p.mat, Mat::Plain(k, _) if k == "buckle") || p.name == "button_brass" {
        v["pbrMetallicRoughness"]["metallicFactor"] = json!(1.0);
    }
    if matches!(p.mat, Mat::Cloth(_)) && (p.sim.starts_with("cloth:") || matches!(p.name.as_str(), "shawl" | "scarf" | "apron" | "hoodie" | "bonnet" | "hat_peak")) {
        // (what hangs open is seen from the inside too)
        v["doubleSided"] = json!(true);
    }
    if !p.tex.is_empty() {
        v["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": tex(&p.tex)});
    }
    if !p.nor.is_empty() {
        v["normalTexture"] = json!({"index": tex(&p.nor), "scale": 1.0});
    }
    v
}

/// A one-pixel PNG of a linear colour: what stands in a generated file for a shared picture.
fn pixel(c: [f32; 3]) -> Vec<u8> {
    use image::ImageEncoder;
    let px = c.map(|x| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8);
    let mut out = vec![];
    let _ = image::codecs::png::PngEncoder::new(&mut out).write_image(&[px[0], px[1], px[2], 255], 1, 1, image::ExtendedColorType::Rgba8);
    out
}

/// A generated file with its shared pictures written into it, so any program can show it.
pub fn embed(glb: &[u8]) -> Option<Vec<u8>> {
    let n = u32::from_le_bytes(glb.get(12..16)?.try_into().ok()?) as usize;
    let mut doc: Value = serde_json::from_slice(glb.get(20..20 + n)?).ok()?;
    let mut bin = glb.get(28 + n..)?.to_vec();
    for im in doc["images"].as_array_mut()? {
        let Some(name) = im["name"].as_str().and_then(|s| s.strip_prefix(super::pack::PREFIX)).map(str::to_string) else { continue };
        let Some((bytes, mime)) = super::pack::encoded(&name) else { continue };
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        im["name"] = json!(name);
        im["mimeType"] = json!(mime);
        im["_at"] = json!([bin.len(), bytes.len()]);
        bin.extend(bytes);
    }
    let views: Vec<(usize, Value)> = doc["images"].as_array()?.iter().enumerate().filter_map(|(i, im)| im.get("_at").map(|a| (i, a.clone()))).collect();
    for (i, a) in views {
        let at = doc["bufferViews"].as_array()?.len();
        doc["bufferViews"].as_array_mut()?.push(json!({"buffer": 0, "byteOffset": a[0], "byteLength": a[1]}));
        doc["images"][i]["bufferView"] = json!(at);
        doc["images"][i].as_object_mut()?.remove("_at");
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    Some(container(&doc, &bin))
}

fn container(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut js = serde_json::to_vec(doc).unwrap_or_default();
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
    o.extend_from_slice(bin);
    o
}

/// The character as .glb bytes.
pub fn write(c: &Character) -> Vec<u8> {
    let b = &c.body;
    let mut bin = Bin { data: vec![], views: vec![], accessors: vec![] };
    // ---- nodes: bones first (in order), then the two mesh nodes
    let mut nodes: Vec<Value> = vec![];
    for (i, bone) in b.bones.iter().enumerate() {
        let local = match bone.parent {
            Some(p) => bone.pos - b.bones[p].pos,
            None => bone.pos,
        };
        let mut n = json!({"name": bone.name, "translation": local.to_array()});
        let children: Vec<usize> = b.bones.iter().enumerate().filter(|(_, x)| x.parent == Some(i)).map(|(k, _)| k).collect();
        if !children.is_empty() {
            n["children"] = json!(children);
        }
        if let Some((driver, axis, f)) = &bone.twist {
            n["extras"] = json!({"twist": {"driver": driver, "axis": axis.to_array(), "fraction": f}});
        }
        nodes.push(n);
    }
    let nb = b.bones.len();
    // inverse bind matrices: the bones are not turned at rest, so each is a translation back from its place
    let ibm: Vec<f32> = b.bones.iter().flat_map(|x| glam::Mat4::from_translation(-x.pos).to_cols_array()).collect();
    let ibm_acc = {
        let view = bin.view(bytemuck::cast_slice(&ibm), None);
        bin.acc(json!({"bufferView": view, "componentType": 5126, "count": nb, "type": "MAT4"}))
    };
    // ---- materials, and the pictures they name (shared by everyone: one pixel stands in for each, pack.rs)
    let mut names: Vec<String> = vec![];
    let mut mats: Vec<Value> = vec![];
    let mat_ids: Vec<usize> = c
        .pieces
        .iter()
        .map(|p| {
            let v = material(p, &c.profile, &mut |n| {
                names.iter().position(|x| x == n).unwrap_or_else(|| {
                    names.push(n.to_string());
                    names.len() - 1
                })
            });
            mats.iter().position(|m| *m == v).unwrap_or_else(|| {
                mats.push(v);
                mats.len() - 1
            })
        })
        .collect();
    let mut images: Vec<Value> = vec![];
    for n in &names {
        let c = if n.ends_with("_n") { [0.216, 0.216, 1.0] } else { super::pack::mean_color(n) };
        let view = bin.view(&pixel(c), None);
        images.push(json!({"name": format!("{}{n}", super::pack::PREFIX), "bufferView": view, "mimeType": "image/png"}));
    }
    let textures: Vec<Value> = (0..images.len()).map(|i| json!({"source": i, "sampler": 0})).collect();
    // ---- meshes
    let morph_names: Vec<String> = c.morphs.iter().map(|m| m.name.clone()).collect();
    let mut meshes: Vec<Value> = vec![];
    for with_morphs in [true, false] {
        let mut prims = vec![];
        for (pi, p) in c.pieces.iter().enumerate() {
            if p.morph != with_morphs || p.tris.is_empty() {
                continue;
            }
            let n = p.pos.len();
            let pos: Vec<f32> = p.pos.iter().flat_map(|v| v.to_array()).collect();
            let nrm: Vec<f32> = p.nrm.iter().flat_map(|v| v.normalize_or(Vec3::Y).to_array()).collect();
            let uv: Vec<f32> = p.uv.iter().flatten().copied().collect();
            let mut joints: Vec<u16> = Vec::with_capacity(n * 4);
            let mut weights: Vec<f32> = Vec::with_capacity(n * 4);
            for i in 0..n {
                let (j, w) = p.weights[i].top4();
                joints.extend_from_slice(&j);
                weights.extend_from_slice(&w);
            }
            let idx: Vec<u32> = p.tris.iter().flatten().copied().collect();
            let a_pos = bin.floats(&pos, n, "VEC3", true);
            let a_nrm = bin.floats(&nrm, n, "VEC3", false);
            let a_uv = bin.floats(&uv, n, "VEC2", false);
            let a_j = {
                let view = bin.view(bytemuck::cast_slice(&joints), Some(34962));
                bin.acc(json!({"bufferView": view, "componentType": 5123, "count": n, "type": "VEC4"}))
            };
            let a_w = bin.floats(&weights, n, "VEC4", false);
            let a_i = {
                let view = bin.view(bytemuck::cast_slice(&idx), Some(34963));
                bin.acc(json!({"bufferView": view, "componentType": 5125, "count": idx.len(), "type": "SCALAR"}))
            };
            let mut prim = json!({"attributes": {"POSITION": a_pos, "NORMAL": a_nrm, "TEXCOORD_0": a_uv, "JOINTS_0": a_j, "WEIGHTS_0": a_w}, "indices": a_i, "material": mat_ids[pi]});
            // occlusion per vertex (hair cards): the engine's loader takes it as the vertex's ambient occlusion
            if p.occl.len() == n {
                prim["attributes"]["_OCCLUSION"] = json!(bin.floats(&p.occl, n, "SCALAR", false));
            }
            // cloth and hair simulation (src/cloth): pin weights per vertex, and what the piece is
            if !p.sim.is_empty() && p.pin.len() == n {
                prim["attributes"]["_CLOTH_PIN"] = json!(bin.floats(&p.pin, n, "SCALAR", false));
                prim["extras"] = json!({"cloth": {"kind": p.sim, "piece": p.name}});
            }
            if with_morphs {
                let mut targets = vec![];
                for m in &c.morphs {
                    let d = &m.deltas[pi];
                    let ids: Vec<u32> = d.iter().map(|x| x.0).collect();
                    let dp: Vec<f32> = d.iter().flat_map(|x| x.1.to_array()).collect();
                    let dn: Vec<f32> = d.iter().flat_map(|x| x.2.to_array()).collect();
                    let tp = bin.sparse3(n, &ids, &dp, true);
                    let tn = bin.sparse3(n, &ids, &dn, false);
                    targets.push(json!({"POSITION": tp, "NORMAL": tn}));
                }
                prim["targets"] = json!(targets);
            }
            prims.push(prim);
        }
        if prims.is_empty() {
            continue;
        }
        let mut mesh = json!({"name": if with_morphs { "face" } else { "body" }, "primitives": prims});
        if with_morphs {
            mesh["weights"] = json!(vec![0.0; morph_names.len()]);
            mesh["extras"] = json!({"targetNames": morph_names});
        }
        meshes.push(mesh);
    }
    let mut roots = vec![0usize];
    for (i, m) in meshes.iter().enumerate() {
        nodes.push(json!({"name": format!("{}_mesh", m["name"].as_str().unwrap_or("mesh")), "mesh": i, "skin": 0}));
        roots.push(nodes.len() - 1);
    }
    bin.align();
    let doc = json!({
        "asset": {"version": "2.0", "generator": "Autbot Character Studio", "extras": {"autbot_character": c.profile.to_json(), "generator_version": super::GENERATOR_VERSION}},
        "extensionsUsed": ["KHR_materials_sheen", "AUTBOT_skin", "AUTBOT_eye"],
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "skins": [{"joints": (0..nb).collect::<Vec<_>>(), "inverseBindMatrices": ibm_acc, "skeleton": 0}],
        "meshes": meshes,
        "materials": mats,
        "images": images,
        "textures": textures,
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    // (no clips of its own: the engine gives it the clip library when it loads it, clips.rs)
    container(&doc, &bin.data)
}
