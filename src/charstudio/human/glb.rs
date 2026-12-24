//! Write a generated character as a glTF binary (.glb): one node per bone, a skin, two skinned meshes (the face
//! mesh with the blend shapes, and the rest), one material per kind of surface, and the clips.
//!
//! Materials are named so the renderer picks the right shading by name (scene.rs `gltf_shading`): `skin` (skin
//! scattering), `hair`, `eyebrow`, `eyelash`, `beard` (hair shading), `cloth_*` (fabric sheen), `cornea`
//! (see-through). Colours are vertex colours (COLOR_0, linear). Blend shapes are sparse accessors with their
//! names in `mesh.extras.targetNames`. Helper twist bones carry `extras.twist` {driver, axis, fraction}; the
//! profile that made the character is in `asset.extras.autbot_character`.

use super::{Character, Mat};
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

/// The glTF material for a piece: (name, json).
/// A material by name (the renderer picks its shading from the name: skin, hair, cloth...). Cloth gets an explicit
/// sheen of its own colour, dimmed: the renderer's default for a cloth name with no sheen is a bright one meant for
/// white base colours, which washes dark vertex-coloured fabric out.
fn material(m: &Mat, skin_rough: f32, mean: [f32; 3], tex: &dyn Fn(&str) -> Option<usize>, hair_base: usize) -> (String, Value) {
    let pbr = |rough: f32| json!({"baseColorFactor": [1.0, 1.0, 1.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": rough});
    match m {
        Mat::Skin => {
            let mut v = json!({"name": "skin", "pbrMetallicRoughness": pbr(skin_rough)});
            if let (Some(a), Some(n), Some(o)) = (tex("skin_albedo"), tex("skin_normal"), tex("skin_orm")) {
                // (the ORM map holds the roughness itself: the factor is 1)
                v["pbrMetallicRoughness"] = json!({"baseColorFactor": [1.0, 1.0, 1.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": 1.0,
                    "baseColorTexture": {"index": a}, "metallicRoughnessTexture": {"index": o}});
                v["normalTexture"] = json!({"index": n, "scale": 1.0});
                v["occlusionTexture"] = json!({"index": o, "strength": 1.0});
            }
            ("skin".into(), v)
        }
        Mat::Eye => {
            let mut v = json!({"name": "eye", "pbrMetallicRoughness": pbr(0.25)});
            if let Some(a) = tex("eye_albedo") {
                v["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": a});
            }
            ("eye".into(), v)
        }
        Mat::Lash => {
            let mut v = json!({"name": "eyelash", "pbrMetallicRoughness": pbr(0.6)});
            if let Some(a) = tex("lash_strands") {
                v["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": a});
                v["alphaMode"] = json!("MASK");
                v["alphaCutoff"] = json!(0.4);
                v["doubleSided"] = json!(true);
            }
            ("eyelash".into(), v)
        }
        Mat::Cornea => ("cornea".into(), json!({"name": "cornea", "alphaMode": "BLEND", "pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, 0.025], "metallicFactor": 0.0, "roughnessFactor": 0.03}})),
        Mat::Teeth => ("teeth".into(), json!({"name": "teeth", "pbrMetallicRoughness": pbr(0.35)})),
        Mat::Hair => ("hair".into(), json!({"name": "hair", "pbrMetallicRoughness": pbr(0.5)})),
        Mat::Brow => ("eyebrow".into(), json!({"name": "eyebrow", "pbrMetallicRoughness": pbr(0.6)})),
        Mat::Beard => ("beard".into(), json!({"name": "beard", "pbrMetallicRoughness": pbr(0.6)})),
        Mat::Cloth(k) => {
            let n = format!("cloth_{k}");
            let rough = if k.contains("denim") { 0.9 } else { 0.85 };
            let sheen = mean.map(|c| (c * 0.6 + 0.015).min(1.0));
            (n.clone(), json!({"name": n, "pbrMetallicRoughness": pbr(rough), "extensions": {"KHR_materials_sheen": {"sheenColorFactor": sheen, "sheenRoughnessFactor": 0.6}}}))
        }
        // hair cards and stubble: alpha-tested strand textures (the renderer dithers the cut-out, docs/RENDERING.md)
        Mat::HairCards(t) | Mat::BeardCards(t) | Mat::Stubble(t) => {
            let (n, rough, cut) = match m {
                Mat::HairCards(_) => ("hair_cards", 0.45, 0.4),
                Mat::BeardCards(_) => ("beard_cards", 0.55, 0.4),
                _ => ("beard_stubble", 0.6, 0.35),
            };
            (n.into(), json!({"name": n, "alphaMode": "MASK", "alphaCutoff": cut, "doubleSided": true,
                "pbrMetallicRoughness": {"baseColorTexture": {"index": hair_base + t}, "baseColorFactor": [1.0, 1.0, 1.0, 1.0], "metallicFactor": 0.0, "roughnessFactor": rough}}))
        }
        Mat::Leather(k) => {
            let n = format!("leather_{k}");
            (n.clone(), json!({"name": n, "pbrMetallicRoughness": pbr(0.42)}))
        }
    }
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
    // ---- images and textures (baked maps, bake.rs)
    let mut images: Vec<Value> = vec![];
    for im in &c.images {
        let view = bin.view(&im.bytes, None);
        images.push(json!({"name": im.name, "bufferView": view, "mimeType": im.mime}));
    }
    let mut textures: Vec<Value> = (0..images.len()).map(|i| json!({"source": i, "sampler": 0})).collect();
    // the hair's strand textures (hair.rs) as PNG after them: `Mat::HairCards(t)` is texture `hair_base + t`;
    // strands clamp (sampler 1), the stubble tiles (sampler 0)
    let hair_base = images.len();
    for t in &c.textures {
        let mut png = vec![];
        use image::ImageEncoder;
        if image::codecs::png::PngEncoder::new(&mut png).write_image(&t.rgba, t.w, t.h, image::ExtendedColorType::Rgba8).is_err() {
            png.clear();
        }
        let view = bin.view(&png, None);
        textures.push(json!({"source": images.len(), "sampler": if t.tile { 0 } else { 1 }}));
        images.push(json!({"name": t.name, "bufferView": view, "mimeType": "image/png"}));
    }
    let tex = |name: &str| c.images.iter().position(|i| i.name == name);
    let textured = |m: &Mat| match m {
        Mat::Skin => tex("skin_albedo").is_some(),
        Mat::Eye => tex("eye_albedo").is_some(),
        Mat::Lash => tex("lash_strands").is_some(),
        _ => false,
    };
    // ---- materials
    let mut mats: Vec<Value> = vec![];
    let mut mat_names: Vec<String> = vec![];
    let mut mat_of = |p: &super::Piece| -> usize {
        let n = p.col.len().max(1) as f32;
        let mean = p.col.iter().fold([0.0f32; 3], |a, c| [a[0] + c[0] / n, a[1] + c[1] / n, a[2] + c[2] / n]);
        let (n, v) = material(&p.mat, c.profile.skin_roughness * 0.5 + 0.3, mean, &tex, hair_base);
        if let Some(i) = mat_names.iter().position(|x| *x == n) {
            return i;
        }
        mat_names.push(n);
        mats.push(v);
        mats.len() - 1
    };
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
            let col: Vec<f32> = p.col.iter().flatten().copied().collect();
            let uv: Vec<f32> = p.uv.iter().flatten().copied().collect();
            let mut joints: Vec<u16> = Vec::with_capacity(n * 4);
            let mut weights: Vec<f32> = Vec::with_capacity(n * 4);
            for i in 0..n {
                let (j, w) = p.vertex_weights(i).top4();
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
            let mut prim = json!({"attributes": {"POSITION": a_pos, "NORMAL": a_nrm, "TEXCOORD_0": a_uv, "JOINTS_0": a_j, "WEIGHTS_0": a_w}, "indices": a_i, "material": mat_of(p)});
            // (a textured piece's colour is its texture: glTF multiplies COLOR_0 into it, so it is left out; loaders
            // sample the texture at the vertices for their stand-in)
            if !textured(&p.mat) {
                let a_col = bin.floats(&col, n, "VEC4", false);
                prim["attributes"]["COLOR_0"] = json!(a_col);
            }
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
    // ---- clips
    let mut anims = vec![];
    for clip in &c.clips {
        let times = bin.floats(&clip.times, clip.times.len(), "SCALAR", true);
        let mut samplers = vec![];
        let mut channels = vec![];
        for (node, qs) in &clip.rotations {
            let f: Vec<f32> = qs.iter().flat_map(|q| q.normalize().to_array()).collect();
            let out = bin.floats(&f, qs.len(), "VEC4", false);
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "rotation"}}));
            samplers.push(json!({"input": times, "output": out, "interpolation": "LINEAR"}));
        }
        for (node, ps) in &clip.translations {
            let parent = b.bones[*node].parent.map(|p| b.bones[p].pos).unwrap_or(Vec3::ZERO);
            let f: Vec<f32> = ps.iter().flat_map(|p| (*p - parent).to_array()).collect();
            let out = bin.floats(&f, ps.len(), "VEC3", false);
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "translation"}}));
            samplers.push(json!({"input": times, "output": out, "interpolation": "LINEAR"}));
        }
        anims.push(json!({"name": clip.name, "samplers": samplers, "channels": channels}));
    }
    bin.align();
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "Autbot Character Studio", "extras": {"autbot_character": c.profile.to_json(), "generator_version": super::GENERATOR_VERSION}},
        "extensionsUsed": ["KHR_materials_sheen"],
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "skins": [{"joints": (0..nb).collect::<Vec<_>>(), "inverseBindMatrices": ibm_acc, "skeleton": 0}],
        "meshes": meshes,
        "materials": mats,
        "images": images,
        "textures": textures,
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}, {"magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071}],
        "animations": anims,
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    // (no clips of its own: the engine gives it the clip library when it loads it, clips.rs)
    if c.clips.is_empty()
        && let Some(d) = doc.as_object_mut()
    {
        d.remove("animations");
    }
    let mut js = serde_json::to_vec(&doc).unwrap_or_default();
    while !js.len().is_multiple_of(4) {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.data.len();
    let mut o = Vec::with_capacity(total);
    o.extend_from_slice(b"glTF");
    o.extend_from_slice(&2u32.to_le_bytes());
    o.extend_from_slice(&(total as u32).to_le_bytes());
    o.extend_from_slice(&(js.len() as u32).to_le_bytes());
    o.extend_from_slice(b"JSON");
    o.extend_from_slice(&js);
    o.extend_from_slice(&(bin.data.len() as u32).to_le_bytes());
    o.extend_from_slice(b"BIN\0");
    o.extend_from_slice(&bin.data);
    o
}
