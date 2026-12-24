//! Geometry shared by the asset tools: load glTF/GLB/OBJ into flat triangle lists,
//! write small GLB files, and edit the JSON of an existing glTF/GLB.
//!
//! The engine draws vertex colours, so the GLBs written here bake each material's base
//! colour into `COLOR_0` (and still name the base colour texture, which the engine samples
//! into vertex colours at load).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Flat triangle mesh with every node transform applied.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl Geometry {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        bounds_of(&self.positions)
    }

    /// Append another geometry.
    pub fn append(&mut self, o: &Geometry) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&o.positions);
        self.normals.extend_from_slice(&o.normals);
        self.colors.extend_from_slice(&o.colors);
        self.uvs.extend_from_slice(&o.uvs);
        self.indices.extend(o.indices.iter().map(|i| i + base));
    }

    /// Fill missing normals with face normals and missing colours with white.
    pub fn complete(&mut self) {
        let n = self.positions.len();
        if self.colors.len() != n {
            self.colors = vec![[1.0; 3]; n];
        }
        if self.uvs.len() != n {
            self.uvs.clear();
        }
        if self.normals.len() != n {
            let mut acc = vec![glam::Vec3::ZERO; n];
            for t in self.indices.chunks_exact(3) {
                let p = |i: u32| glam::Vec3::from(self.positions[i as usize]);
                let fnorm = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                for &i in t {
                    acc[i as usize] += fnorm;
                }
            }
            self.normals = acc.into_iter().map(|v| v.normalize_or(glam::Vec3::Y).to_array()).collect();
        }
    }

    /// Apply a 4x4 transform to positions and normals.
    pub fn transform(&mut self, m: glam::Mat4) {
        let nm = m.inverse().transpose();
        for p in &mut self.positions {
            *p = m.transform_point3(glam::Vec3::from(*p)).to_array();
        }
        for n in &mut self.normals {
            *n = nm.transform_vector3(glam::Vec3::from(*n)).normalize_or(glam::Vec3::Y).to_array();
        }
    }
}

pub fn bounds_of(ps: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    if ps.is_empty() {
        return None;
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in ps {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    Some((lo, hi))
}

/// Material in the engine-neutral description the importer writes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    #[serde(default = "opaque")]
    pub alpha_mode: String,
    #[serde(default)]
    pub double_sided: bool,
    /// Texture role (albedo, normal, orm, roughness, metallic, ao, emissive, height, opacity) -> file.
    #[serde(default)]
    pub textures: BTreeMap<String, String>,
}

fn opaque() -> String {
    "opaque".into()
}

impl Default for Material {
    fn default() -> Self {
        Material { name: "default".into(), base_color: [0.8, 0.8, 0.8, 1.0], metallic: 0.0, roughness: 0.6, emissive: [0.0; 3], alpha_mode: opaque(), double_sided: false, textures: BTreeMap::new() }
    }
}

// ------------------------------------------------------------------ loading

/// Load any supported mesh file (glTF, GLB, OBJ) as one merged geometry.
pub fn load(path: &Path) -> Result<Geometry, String> {
    crate::robust::guard_result("the mesh loader", || load_inner(path))
}

fn load_inner(path: &Path) -> Result<Geometry, String> {
    let ext = ext_of(path);
    let mut g = match ext.as_str() {
        "gltf" | "glb" => load_gltf(path)?,
        "obj" => {
            let o = parse_obj_file(path)?;
            o.geometry()
        }
        _ => return Err(format!("{} cannot be read as a mesh here (glTF, GLB or OBJ; convert FBX/USD/.blend with import_asset)", path.display())),
    };
    g.complete();
    if g.indices.is_empty() {
        return Err(format!("no triangles in {}", path.display()));
    }
    Ok(g)
}

pub fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn load_gltf(path: &Path) -> Result<Geometry, String> {
    let (doc, buffers, images) = crate::robust::import_gltf(path)?;
    let mut g = Geometry::default();
    let mut roots: Vec<gltf::Node> = doc.default_scene().or_else(|| doc.scenes().next()).map(|s| s.nodes().collect()).unwrap_or_default();
    if roots.is_empty() {
        let children: std::collections::HashSet<usize> = doc.nodes().flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>()).collect();
        roots = doc.nodes().filter(|n| !children.contains(&n.index())).collect();
    }
    for r in roots {
        gltf_node(&r, glam::Mat4::IDENTITY, &buffers, &images, &mut g, 0);
    }
    Ok(g)
}

fn gltf_node(node: &gltf::Node, parent: glam::Mat4, buffers: &[gltf::buffer::Data], images: &[gltf::image::Data], g: &mut Geometry, depth: u32) {
    if depth > 64 {
        return;
    }
    let xf = parent * glam::Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(m) = node.mesh() {
        for prim in m.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(pos) = reader.read_positions() else { continue };
            let pos: Vec<[f32; 3]> = pos.collect();
            let count = pos.len() as u32;
            let idx: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..count).collect(),
            };
            if idx.iter().any(|i| *i >= count) || !idx.len().is_multiple_of(3) {
                continue;
            }
            let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|n| n.collect());
            let uvs: Option<Vec<[f32; 2]>> = reader.read_tex_coords(0).map(|t| t.into_f32().collect());
            let cols = crate::scene::vertex_colors(&prim, buffers, images, pos.len());
            let mut part = Geometry {
                positions: pos,
                normals: normals.filter(|n| n.len() == count as usize).unwrap_or_default(),
                colors: cols.into_iter().map(|c| c.to_array()).collect(),
                uvs: uvs.filter(|u| u.len() == count as usize).unwrap_or_default(),
                indices: idx,
            };
            part.complete();
            part.transform(xf);
            if g.uvs.len() != g.positions.len() || part.uvs.is_empty() {
                // keep uvs only while every part has them
                if !g.positions.is_empty() || part.uvs.is_empty() {
                    g.uvs.clear();
                    part.uvs.clear();
                }
            }
            g.append(&part);
        }
    }
    for c in node.children() {
        gltf_node(&c, xf, buffers, images, g, depth + 1);
    }
}

// ------------------------------------------------------------------ OBJ

#[derive(Clone, Debug, Default)]
pub struct ObjVert {
    pub p: [f32; 3],
    pub uv: Option<[f32; 2]>,
    pub n: Option<[f32; 3]>,
}

/// A parsed OBJ: unique corners, one index list per material, the MTL materials.
#[derive(Clone, Debug, Default)]
pub struct Obj {
    pub verts: Vec<ObjVert>,
    pub prims: Vec<(String, Vec<u32>)>,
    pub materials: Vec<Material>,
    pub mtllibs: Vec<String>,
    pub objects: usize,
    pub position_count: usize,
}

impl Obj {
    pub fn triangles(&self) -> usize {
        self.prims.iter().map(|p| p.1.len() / 3).sum()
    }

    pub fn material(&self, name: &str) -> Material {
        self.materials.iter().find(|m| m.name == name).cloned().unwrap_or_else(|| Material { name: name.to_string(), ..Default::default() })
    }

    /// Geometry of one primitive, coloured with its material's base colour.
    pub fn prim_geometry(&self, i: usize) -> Geometry {
        let (mat, idx) = &self.prims[i];
        let m = self.material(mat);
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let mut g = Geometry::default();
        let has_n = idx.iter().all(|i| self.verts[*i as usize].n.is_some());
        let has_uv = idx.iter().all(|i| self.verts[*i as usize].uv.is_some());
        for &i in idx {
            let ni = *remap.entry(i).or_insert_with(|| {
                let v = &self.verts[i as usize];
                g.positions.push(v.p);
                if has_n {
                    g.normals.push(v.n.unwrap_or([0.0, 1.0, 0.0]));
                }
                if has_uv {
                    let uv = v.uv.unwrap_or([0.0, 0.0]);
                    // OBJ v runs up, glTF v runs down
                    g.uvs.push([uv[0], 1.0 - uv[1]]);
                }
                g.colors.push([m.base_color[0], m.base_color[1], m.base_color[2]]);
                (g.positions.len() - 1) as u32
            });
            g.indices.push(ni);
        }
        g.complete();
        g
    }

    pub fn geometry(&self) -> Geometry {
        let mut g = Geometry::default();
        for i in 0..self.prims.len() {
            let mut p = self.prim_geometry(i);
            if !g.positions.is_empty() && (g.uvs.is_empty() || p.uvs.is_empty()) {
                g.uvs.clear();
                p.uvs.clear();
            }
            g.append(&p);
        }
        g
    }
}

pub fn parse_obj_file(path: &Path) -> Result<Obj, String> {
    let text = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&text);
    let mut o = parse_obj(&text);
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    for lib in o.mtllibs.clone() {
        if let Ok(t) = std::fs::read(dir.join(&lib)) {
            o.materials.extend(parse_mtl(&String::from_utf8_lossy(&t)));
        }
    }
    Ok(o)
}

fn floats<const N: usize>(it: &mut std::str::SplitWhitespace) -> [f32; N] {
    let mut a = [0.0; N];
    for x in a.iter_mut() {
        *x = it.next().and_then(|s| s.parse().ok()).filter(|v: &f32| v.is_finite()).unwrap_or(0.0);
    }
    a
}

pub fn parse_obj(text: &str) -> Obj {
    let mut ps: Vec<[f32; 3]> = vec![];
    let mut ts: Vec<[f32; 2]> = vec![];
    let mut ns: Vec<[f32; 3]> = vec![];
    let mut o = Obj::default();
    let mut corner: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut cur_mat = String::from("default");
    let mut prim_of: HashMap<String, usize> = HashMap::new();
    let resolve = |i: i64, len: usize| -> Option<usize> {
        if i > 0 {
            Some(i as usize - 1).filter(|&k| k < len)
        } else if i < 0 {
            let k = len as i64 + i;
            (k >= 0).then_some(k as usize)
        } else {
            None
        }
    };
    for line in text.lines() {
        let line = line.trim();
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => ps.push(floats::<3>(&mut it)),
            Some("vt") => ts.push(floats::<2>(&mut it)),
            Some("vn") => ns.push(floats::<3>(&mut it)),
            Some("usemtl") => cur_mat = it.collect::<Vec<_>>().join(" "),
            Some("mtllib") => o.mtllibs.push(line[6..].trim().to_string()),
            Some("o") | Some("g") => o.objects += 1,
            Some("f") => {
                let mut face: Vec<u32> = vec![];
                for c in it {
                    let mut parts = c.split('/');
                    let vi: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let ti: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let ni: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let Some(v) = resolve(vi, ps.len()) else { continue };
                    let t = resolve(ti, ts.len());
                    let n = resolve(ni, ns.len());
                    let key = (v as i64, t.map(|x| x as i64).unwrap_or(-1), n.map(|x| x as i64).unwrap_or(-1));
                    let id = *corner.entry(key).or_insert_with(|| {
                        o.verts.push(ObjVert { p: ps[v], uv: t.map(|k| ts[k]), n: n.map(|k| ns[k]) });
                        (o.verts.len() - 1) as u32
                    });
                    face.push(id);
                }
                if face.len() >= 3 {
                    let pi = *prim_of.entry(cur_mat.clone()).or_insert_with(|| {
                        o.prims.push((cur_mat.clone(), vec![]));
                        o.prims.len() - 1
                    });
                    for k in 1..face.len() - 1 {
                        o.prims[pi].1.extend_from_slice(&[face[0], face[k], face[k + 1]]);
                    }
                }
            }
            _ => {}
        }
    }
    o.position_count = ps.len();
    o
}

pub fn parse_mtl(text: &str) -> Vec<Material> {
    let mut out: Vec<Material> = vec![];
    for line in text.lines() {
        let line = line.trim();
        let mut it = line.split_whitespace();
        let Some(key) = it.next() else { continue };
        if key == "newmtl" {
            out.push(Material { name: it.collect::<Vec<_>>().join(" "), ..Default::default() });
            continue;
        }
        let Some(m) = out.last_mut() else { continue };
        // the file name is the last word (options like -bm 1.0 come first)
        let file = || line.split_whitespace().last().unwrap_or("").to_string();
        match key {
            "Kd" => {
                let c = floats::<3>(&mut it);
                m.base_color = [c[0], c[1], c[2], m.base_color[3]];
            }
            "d" => m.base_color[3] = floats::<1>(&mut it)[0],
            "Tr" => m.base_color[3] = 1.0 - floats::<1>(&mut it)[0],
            "Ns" => {
                let ns = floats::<1>(&mut it)[0].clamp(0.0, 1000.0);
                m.roughness = (1.0 - (ns / 1000.0).sqrt()).clamp(0.05, 1.0);
            }
            "Pr" => m.roughness = floats::<1>(&mut it)[0],
            "Pm" => m.metallic = floats::<1>(&mut it)[0],
            "Ke" => m.emissive = floats::<3>(&mut it),
            "map_Kd" => {
                m.textures.insert("albedo".into(), file());
            }
            "map_Bump" | "map_bump" | "bump" | "norm" => {
                m.textures.insert("normal".into(), file());
            }
            "map_Pr" => {
                m.textures.insert("roughness".into(), file());
            }
            "map_Pm" => {
                m.textures.insert("metallic".into(), file());
            }
            "map_Ke" => {
                m.textures.insert("emissive".into(), file());
            }
            "map_d" => {
                m.textures.insert("opacity".into(), file());
            }
            _ => {}
        }
        if m.base_color[3] < 0.999 {
            m.alpha_mode = "blend".into();
        }
    }
    out
}

// ------------------------------------------------------------------ GLB writing

/// One mesh to write: geometry plus its material. Texture paths in the material are
/// written as relative image URIs.
pub struct OutMesh<'a> {
    pub name: String,
    pub geometry: &'a Geometry,
    pub material: Material,
}

struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn push(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let mut v = json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.data.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }

    fn vec_accessor<const N: usize>(&mut self, v: &[[f32; N]], ty: &str, minmax: bool) -> usize {
        let bytes: Vec<u8> = v.iter().flat_map(|a| a.iter().flat_map(|f| f.to_le_bytes())).collect();
        let view = self.push(&bytes, Some(34962));
        let mut acc = json!({"bufferView": view, "componentType": 5126, "count": v.len(), "type": ty});
        if minmax {
            let mut lo = [f32::INFINITY; N];
            let mut hi = [f32::NEG_INFINITY; N];
            for a in v {
                for k in 0..N {
                    lo[k] = lo[k].min(a[k]);
                    hi[k] = hi[k].max(a[k]);
                }
            }
            acc["min"] = json!(lo.to_vec());
            acc["max"] = json!(hi.to_vec());
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }

    fn index_accessor(&mut self, idx: &[u32]) -> usize {
        let bytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        let view = self.push(&bytes, Some(34963));
        self.accessors.push(json!({"bufferView": view, "componentType": 5125, "count": idx.len(), "type": "SCALAR"}));
        self.accessors.len() - 1
    }
}

/// Build a GLB (one node per mesh) and return its bytes.
pub fn build_glb(meshes: &[OutMesh], extras: Option<Value>) -> Vec<u8> {
    let mut bin = Bin { data: vec![], views: vec![], accessors: vec![] };
    let mut gl_meshes = vec![];
    let mut materials = vec![];
    let mut images: Vec<Value> = vec![];
    let mut textures: Vec<Value> = vec![];
    let mut nodes = vec![];
    for (i, m) in meshes.iter().enumerate() {
        let g = m.geometry;
        let mut attrs = serde_json::Map::new();
        attrs.insert("POSITION".into(), json!(bin.vec_accessor(&g.positions, "VEC3", true)));
        if g.normals.len() == g.positions.len() {
            attrs.insert("NORMAL".into(), json!(bin.vec_accessor(&g.normals, "VEC3", false)));
        }
        if g.colors.len() == g.positions.len() {
            attrs.insert("COLOR_0".into(), json!(bin.vec_accessor(&g.colors, "VEC3", false)));
        }
        if g.uvs.len() == g.positions.len() && !g.uvs.is_empty() {
            attrs.insert("TEXCOORD_0".into(), json!(bin.vec_accessor(&g.uvs, "VEC2", false)));
        }
        let ind = bin.index_accessor(&g.indices);
        let mat = &m.material;
        let mut pbr = json!({"baseColorFactor": mat.base_color, "metallicFactor": mat.metallic, "roughnessFactor": mat.roughness});
        if let Some(t) = mat.textures.get("albedo") {
            images.push(json!({"uri": t}));
            textures.push(json!({"source": images.len() - 1}));
            pbr["baseColorTexture"] = json!({"index": textures.len() - 1});
        }
        let mut mj = json!({"name": mat.name, "pbrMetallicRoughness": pbr, "doubleSided": mat.double_sided});
        if let Some(t) = mat.textures.get("normal") {
            images.push(json!({"uri": t}));
            textures.push(json!({"source": images.len() - 1}));
            mj["normalTexture"] = json!({"index": textures.len() - 1});
        }
        if mat.emissive != [0.0; 3] {
            mj["emissiveFactor"] = json!(mat.emissive);
        }
        if mat.alpha_mode == "blend" {
            mj["alphaMode"] = json!("BLEND");
        }
        materials.push(mj);
        gl_meshes.push(json!({"name": m.name, "primitives": [{"attributes": attrs, "indices": ind, "material": i}]}));
        nodes.push(json!({"name": m.name, "mesh": i}));
    }
    let node_ids: Vec<usize> = (0..nodes.len()).collect();
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "Autbot Asset Manager"},
        "scene": 0,
        "scenes": [{"nodes": node_ids}],
        "nodes": nodes,
        "meshes": gl_meshes,
        "materials": materials,
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
    }
    if let Some(x) = extras {
        doc["asset"]["extras"] = x;
    }
    write_glb_container(&doc, &bin.data)
}

pub fn write_glb(path: &Path, meshes: &[OutMesh], extras: Option<Value>) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("cannot create {}: {e}", p.display()))?;
    }
    crate::robust::write_atomic(path, build_glb(meshes, extras))
}

/// Pack a glTF JSON document and binary buffer into GLB bytes.
pub fn write_glb_container(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut js = serde_json::to_vec(doc).unwrap_or_default();
    while !js.len().is_multiple_of(4) {
        js.push(b' ');
    }
    let mut b = bin.to_vec();
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    let total = 12 + 8 + js.len() + if b.is_empty() { 0 } else { 8 + b.len() };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&js);
    if !b.is_empty() {
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&b);
    }
    out
}

/// Split GLB bytes into the JSON document and the binary chunk.
pub fn read_glb_container(bytes: &[u8]) -> Result<(Value, Vec<u8>), String> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err("not a GLB file".into());
    }
    let u = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
    let mut off = 12;
    let mut doc = None;
    let mut bin = vec![];
    while off + 8 <= bytes.len() {
        let len = u(off);
        let ty = u(off + 4) as u32;
        let end = (off + 8).checked_add(len).filter(|e| *e <= bytes.len()).ok_or("GLB chunk runs past the end")?;
        let data = &bytes[off + 8..end];
        if ty == 0x4E4F_534A {
            doc = Some(serde_json::from_slice::<Value>(data).map_err(|e| format!("bad GLB JSON: {e}"))?);
        } else if ty == 0x004E_4942 && bin.is_empty() {
            bin = data.to_vec();
        }
        off = end;
    }
    Ok((doc.ok_or("GLB has no JSON chunk")?, bin))
}

/// Put every scene's root nodes under one new node with `matrix` (column-major).
/// Keeps skins, animations and materials untouched.
pub fn wrap_roots(doc: &mut Value, name: &str, matrix: glam::Mat4) {
    let nodes = doc.get("nodes").and_then(|n| n.as_array()).map(|a| a.len()).unwrap_or(0);
    let mut roots: Vec<Value> = vec![];
    if let Some(scenes) = doc.get("scenes").and_then(|s| s.as_array())
        && !scenes.is_empty()
    {
        for s in scenes {
            for n in s.get("nodes").and_then(|n| n.as_array()).into_iter().flatten() {
                if !roots.contains(n) {
                    roots.push(n.clone());
                }
            }
        }
    } else {
        let mut child = vec![false; nodes];
        for n in doc.get("nodes").and_then(|n| n.as_array()).into_iter().flatten() {
            for c in n.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
                if let Some(i) = c.as_u64().filter(|&i| (i as usize) < nodes) {
                    child[i as usize] = true;
                }
            }
        }
        roots = (0..nodes).filter(|i| !child[*i]).map(|i| json!(i)).collect();
        doc["scenes"] = json!([{"nodes": []}]);
        doc["scene"] = json!(0);
    }
    if !doc.get("nodes").is_some_and(|n| n.is_array()) {
        doc["nodes"] = json!([]);
    }
    let m = matrix.to_cols_array();
    doc["nodes"].as_array_mut().unwrap().push(json!({"name": name, "matrix": m, "children": roots}));
    for s in doc["scenes"].as_array_mut().unwrap() {
        s["nodes"] = json!([nodes]);
    }
}

/// External (relative, non-data) URIs of a glTF document: buffers and images.
pub fn external_uris(doc: &Value) -> Vec<String> {
    let mut out = vec![];
    for key in ["buffers", "images"] {
        for b in doc.get(key).and_then(|b| b.as_array()).into_iter().flatten() {
            if let Some(u) = b.get("uri").and_then(|u| u.as_str())
                && !u.starts_with("data:")
                && !u.contains("://")
            {
                out.push(u.to_string());
            }
        }
    }
    out
}

/// Replace URIs in a glTF document by `map[old]`.
pub fn rename_uris(doc: &mut Value, map: &HashMap<String, String>) {
    for key in ["buffers", "images"] {
        if let Some(a) = doc.get_mut(key).and_then(|b| b.as_array_mut()) {
            for b in a {
                if let Some(u) = b.get("uri").and_then(|u| u.as_str()).map(String::from)
                    && let Some(n) = map.get(&u)
                {
                    b["uri"] = json!(n);
                }
            }
        }
    }
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Materials of a glTF document in the neutral description (texture paths are the image URIs or names).
pub fn gltf_materials(doc: &gltf::Document) -> Vec<Material> {
    let img_name = |t: gltf::Texture| -> String {
        let img = t.source();
        match img.source() {
            gltf::image::Source::Uri { uri, .. } => percent_decode(uri),
            gltf::image::Source::View { .. } => img.name().map(String::from).unwrap_or_else(|| format!("embedded_image_{}", img.index())),
        }
    };
    doc.materials()
        .map(|m| {
            let pbr = m.pbr_metallic_roughness();
            let mut tex = BTreeMap::new();
            if let Some(t) = pbr.base_color_texture() {
                tex.insert("albedo".to_string(), img_name(t.texture()));
            }
            if let Some(t) = pbr.metallic_roughness_texture() {
                tex.insert("orm".to_string(), img_name(t.texture()));
            }
            if let Some(t) = m.normal_texture() {
                tex.insert("normal".to_string(), img_name(t.texture()));
            }
            if let Some(t) = m.occlusion_texture() {
                tex.insert("ao".to_string(), img_name(t.texture()));
            }
            if let Some(t) = m.emissive_texture() {
                tex.insert("emissive".to_string(), img_name(t.texture()));
            }
            Material {
                name: m.name().unwrap_or("material").to_string(),
                base_color: pbr.base_color_factor(),
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
                emissive: m.emissive_factor(),
                alpha_mode: match m.alpha_mode() {
                    gltf::material::AlphaMode::Opaque => "opaque",
                    gltf::material::AlphaMode::Mask => "mask",
                    gltf::material::AlphaMode::Blend => "blend",
                }
                .into(),
                double_sided: m.double_sided(),
                textures: tex,
            }
        })
        .collect()
}

/// A file name that is safe on every system.
pub fn safe_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect();
    let n = n.trim_matches(|c| c == '.' || c == '_').to_string();
    if n.is_empty() { "asset".into() } else if crate::robust::reserved_name(&n) { format!("asset_{n}") } else { n }
}

pub fn with_suffix(path: &Path, suffix: &str, ext: &str) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
    path.with_file_name(format!("{stem}{suffix}.{ext}"))
}

#[cfg(test)]
pub mod fixtures {
    //! Tiny generated test files.
    use super::*;

    /// Unit cube centred at the origin, scaled by `s`.
    pub fn cube(s: f32) -> Geometry {
        let mut g = Geometry::default();
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
            ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
            ([0., 1., 0.], [0., 0., 1.], [1., 0., 0.]),
            ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
            ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
            ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
        ];
        for (n, u, v) in faces {
            let b = g.positions.len() as u32;
            for (a, c) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                let p = [0, 1, 2].map(|k| (n[k] + u[k] * a + v[k] * c) * 0.5 * s);
                g.positions.push(p);
                g.normals.push(n);
                g.colors.push([0.8, 0.2, 0.2]);
            }
            g.indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
        g
    }

    /// UV sphere with `seg` segments (2*seg*seg triangles roughly).
    pub fn sphere(r: f32, seg: u32) -> Geometry {
        let mut g = Geometry::default();
        for y in 0..=seg {
            for x in 0..=seg * 2 {
                let th = std::f32::consts::PI * y as f32 / seg as f32;
                let ph = std::f32::consts::PI * x as f32 / seg as f32;
                let n = [th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin()];
                g.positions.push([n[0] * r, n[1] * r, n[2] * r]);
                g.normals.push(n);
                g.colors.push([0.3, 0.6, 0.9]);
            }
        }
        let w = seg * 2 + 1;
        for y in 0..seg {
            for x in 0..seg * 2 {
                let a = y * w + x;
                g.indices.extend_from_slice(&[a, a + w, a + 1, a + 1, a + w, a + w + 1]);
            }
        }
        g
    }

    pub fn write_mesh(path: &Path, g: &Geometry) {
        write_glb(path, &[OutMesh { name: "m".into(), geometry: g, material: Material::default() }], None).unwrap();
    }

    /// GLB with a tiny skeleton of `bones` (name, parent index or -1) and one animation of `secs`.
    pub fn write_skinned(path: &Path, bones: &[(&str, i32)], secs: f32) {
        let g = cube(1.0);
        let glb = build_glb(&[OutMesh { name: "body".into(), geometry: &g, material: Material::default() }], None);
        let (mut doc, mut bin) = read_glb_container(&glb).unwrap();
        let first = doc["nodes"].as_array().unwrap().len();
        let mut nodes = doc["nodes"].as_array().unwrap().clone();
        for (i, (name, _)) in bones.iter().enumerate() {
            let children: Vec<usize> = bones.iter().enumerate().filter(|(_, b)| b.1 == i as i32).map(|(k, _)| first + k).collect();
            let mut n = json!({"name": name, "translation": [0.0, 0.1, 0.0]});
            if !children.is_empty() {
                n["children"] = json!(children);
            }
            nodes.push(n);
        }
        let roots: Vec<usize> = bones.iter().enumerate().filter(|(_, b)| b.1 < 0).map(|(k, _)| first + k).collect();
        doc["nodes"] = json!(nodes);
        let mut scene_nodes = doc["scenes"][0]["nodes"].as_array().unwrap().clone();
        scene_nodes.extend(roots.iter().map(|r| json!(r)));
        doc["scenes"][0]["nodes"] = json!(scene_nodes);
        // animation sampler input (times) + output (translations)
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let t_off = bin.len();
        for t in [0.0f32, secs] {
            bin.extend_from_slice(&t.to_le_bytes());
        }
        let o_off = bin.len();
        for v in [0.0f32, 0.1, 0.0, 0.0, 0.2, 0.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let nv = doc["bufferViews"].as_array().unwrap().len();
        let na = doc["accessors"].as_array().unwrap().len();
        doc["bufferViews"].as_array_mut().unwrap().push(json!({"buffer": 0, "byteOffset": t_off, "byteLength": 8}));
        doc["bufferViews"].as_array_mut().unwrap().push(json!({"buffer": 0, "byteOffset": o_off, "byteLength": 24}));
        doc["accessors"].as_array_mut().unwrap().push(json!({"bufferView": nv, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [secs]}));
        doc["accessors"].as_array_mut().unwrap().push(json!({"bufferView": nv + 1, "componentType": 5126, "count": 2, "type": "VEC3"}));
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        let joints: Vec<usize> = (0..bones.len()).map(|k| first + k).collect();
        doc["skins"] = json!([{"joints": joints}]);
        doc["animations"] = json!([{"name": "Walk", "samplers": [{"input": na, "output": na + 1}], "channels": [{"sampler": 0, "target": {"node": first, "path": "translation"}}]}]);
        std::fs::write(path, write_glb_container(&doc, &bin)).unwrap();
    }

    pub fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("autbot_assets_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn glb_round_trip_and_obj() {
        let d = tmpdir("geom");
        let p = d.join("cube.glb");
        write_mesh(&p, &cube(2.0));
        let g = load(&p).unwrap();
        assert_eq!(g.triangles(), 12);
        let (lo, hi) = g.bounds().unwrap();
        assert!((hi[0] - lo[0] - 2.0).abs() < 1e-5);
        // the engine's own loader reads what we write
        assert_eq!(crate::scene::load_gltf(p.to_str().unwrap()).unwrap().indices.len(), 36);

        std::fs::write(d.join("m.mtl"), "newmtl red\nKd 1 0 0\nNs 250\nmap_Kd red.png\n").unwrap();
        std::fs::write(d.join("q.obj"), "mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nusemtl red\nf 1/1 2/1 3/1 4/1\n").unwrap();
        let o = parse_obj_file(&d.join("q.obj")).unwrap();
        assert_eq!(o.triangles(), 2);
        assert_eq!(o.material("red").base_color[0], 1.0);
        assert_eq!(o.material("red").textures["albedo"], "red.png");
        let g = load(&d.join("q.obj")).unwrap();
        assert_eq!(g.colors[0], [1.0, 0.0, 0.0]);
    }

    #[test]
    fn wrap_roots_keeps_scene() {
        let glb = build_glb(&[OutMesh { name: "a".into(), geometry: &cube(1.0), material: Material::default() }], None);
        let (mut doc, bin) = read_glb_container(&glb).unwrap();
        wrap_roots(&mut doc, "root", glam::Mat4::from_scale(glam::Vec3::splat(0.01)));
        let d = tmpdir("wrap");
        let p = d.join("w.glb");
        std::fs::write(&p, write_glb_container(&doc, &bin)).unwrap();
        let (lo, hi) = load(&p).unwrap().bounds().unwrap();
        assert!((hi[1] - lo[1] - 0.01).abs() < 1e-6);
    }
}
