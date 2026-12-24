//! Reading the Collada (`.dae`) meshes BeamNG vehicles are made of. Every scene node with geometry becomes a
//! named mesh (BeamNG's flexbodies and props name meshes by their node), in the vehicle's own space with the
//! node's transform applied, split by material.
//!
//! `.cdae` files (BeamNG's compiled, undocumented format) are not read: a mod whose meshes exist only as
//! `.cdae` needs its `.dae` sources, or shows its tyres and generated parts only.

use glam::{DMat4, DVec3, Vec2, Vec3};
use std::collections::HashMap;

#[derive(Clone, Default)]
pub struct Part {
    pub material: String,
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    pub uv: Vec<Vec2>,
    pub idx: Vec<u32>,
}

#[derive(Clone, Default)]
pub struct DaeMesh {
    pub name: String,
    /// the node's transform (already applied to `parts`)
    pub world: DMat4,
    /// the document's unit and up-axis correction (part of `world`)
    pub fix: DMat4,
    pub parts: Vec<Part>,
}

impl DaeMesh {
    pub fn vertices(&self) -> usize {
        self.parts.iter().map(|p| p.pos.len()).sum()
    }
}

fn floats(s: &str) -> Vec<f32> {
    s.split_ascii_whitespace().map(|t| t.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.0)).collect()
}

fn ints(s: &str) -> Vec<u32> {
    s.split_ascii_whitespace().map(|t| t.parse::<u32>().unwrap_or(0)).collect()
}

fn node_matrix(n: roxmltree::Node) -> DMat4 {
    let mut m = DMat4::IDENTITY;
    for c in n.children().filter(|c| c.is_element()) {
        let t = c.text().unwrap_or("");
        match c.tag_name().name() {
            "matrix" => {
                let v: Vec<f64> = t.split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 16 {
                    // Collada matrices are row-major
                    let mm = DMat4::from_cols_array(&[v[0], v[4], v[8], v[12], v[1], v[5], v[9], v[13], v[2], v[6], v[10], v[14], v[3], v[7], v[11], v[15]]);
                    m *= mm;
                }
            }
            "translate" => {
                let v: Vec<f64> = t.split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 {
                    m *= DMat4::from_translation(DVec3::new(v[0], v[1], v[2]));
                }
            }
            "rotate" => {
                let v: Vec<f64> = t.split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 4 {
                    m *= DMat4::from_axis_angle(DVec3::new(v[0], v[1], v[2]).normalize_or(DVec3::Z), v[3].to_radians());
                }
            }
            "scale" => {
                let v: Vec<f64> = t.split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 {
                    m *= DMat4::from_scale(DVec3::new(v[0], v[1], v[2]));
                }
            }
            _ => {}
        }
    }
    m
}

/// Every named mesh in a Collada document. `wanted`, if given, limits which node names are built (the
/// geometry of the rest is skipped, which saves most of the time on big files).
pub fn load(text: &str, wanted: Option<&std::collections::HashSet<String>>) -> Result<Vec<DaeMesh>, String> {
    let doc = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("Collada: {e}"))?;
    let root = doc.root_element();
    let up_y = root.descendants().find(|n| n.has_tag_name("up_axis")).and_then(|n| n.text()).map(|t| t.trim() == "Y_UP").unwrap_or(false);
    let unit = root.descendants().find(|n| n.has_tag_name("unit")).and_then(|n| n.attribute("meter")).and_then(|m| m.parse::<f64>().ok()).unwrap_or(1.0);
    // material ids -> names
    let mut mat_name: HashMap<String, String> = HashMap::new();
    for m in root.descendants().filter(|n| n.has_tag_name("material")) {
        if let Some(id) = m.attribute("id") {
            mat_name.insert(id.to_string(), m.attribute("name").unwrap_or(id).to_string());
        }
    }
    let geoms: HashMap<String, roxmltree::Node> = root.descendants().filter(|n| n.has_tag_name("geometry")).filter_map(|g| g.attribute("id").map(|id| (id.to_string(), g))).collect();
    let mut out = vec![];
    // the visual scene's nodes, with their accumulated transforms
    let mut stack: Vec<(roxmltree::Node, DMat4)> = vec![];
    let fix = if up_y {
        // Y up to BeamNG's Z up
        DMat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0])
    } else {
        DMat4::IDENTITY
    } * DMat4::from_scale(DVec3::splat(unit));
    for vs in root.descendants().filter(|n| n.has_tag_name("visual_scene")) {
        for c in vs.children().filter(|c| c.has_tag_name("node")) {
            stack.push((c, fix));
        }
    }
    while let Some((n, parent)) = stack.pop() {
        let world = parent * node_matrix(n);
        for c in n.children().filter(|c| c.has_tag_name("node")) {
            stack.push((c, world));
        }
        for ig in n.children().filter(|c| c.has_tag_name("instance_geometry")) {
            let name = n.attribute("name").or(n.attribute("id")).unwrap_or("").to_string();
            if let Some(w) = wanted {
                if !w.contains(&name) {
                    continue;
                }
            }
            let url = ig.attribute("url").unwrap_or("").trim_start_matches('#');
            let Some(g) = geoms.get(url) else { continue };
            // symbol -> material name
            let mut bind: HashMap<String, String> = HashMap::new();
            for im in ig.descendants().filter(|x| x.has_tag_name("instance_material")) {
                let sym = im.attribute("symbol").unwrap_or("").to_string();
                let tgt = im.attribute("target").unwrap_or("").trim_start_matches('#');
                bind.insert(sym, mat_name.get(tgt).cloned().unwrap_or_else(|| tgt.to_string()));
            }
            let parts = geometry(*g, &bind, world)?;
            out.push(DaeMesh { name, world, fix, parts });
        }
    }
    Ok(out)
}

fn geometry(g: roxmltree::Node, bind: &HashMap<String, String>, world: DMat4) -> Result<Vec<Part>, String> {
    let Some(mesh) = g.children().find(|c| c.has_tag_name("mesh")) else { return Ok(vec![]) };
    // sources by id: (floats, stride)
    let mut src: HashMap<String, (Vec<f32>, usize)> = HashMap::new();
    for s in mesh.children().filter(|c| c.has_tag_name("source")) {
        let id = s.attribute("id").unwrap_or("").to_string();
        let data = s.children().find(|c| c.has_tag_name("float_array")).and_then(|f| f.text()).map(floats).unwrap_or_default();
        let stride = s.descendants().find(|c| c.has_tag_name("accessor")).and_then(|a| a.attribute("stride")).and_then(|x| x.parse().ok()).filter(|s| (1..=64).contains(s)).unwrap_or(3);
        src.insert(id, (data, stride));
    }
    // <vertices> maps to the position source (and sometimes normals)
    let mut vert_inputs: Vec<(String, String)> = vec![];
    let mut vert_id = String::new();
    if let Some(v) = mesh.children().find(|c| c.has_tag_name("vertices")) {
        vert_id = v.attribute("id").unwrap_or("").to_string();
        for i in v.children().filter(|c| c.has_tag_name("input")) {
            vert_inputs.push((i.attribute("semantic").unwrap_or("").to_string(), i.attribute("source").unwrap_or("").trim_start_matches('#').to_string()));
        }
    }
    let nmat = world.inverse().transpose();
    let mut parts: Vec<Part> = vec![];
    for p in mesh.children().filter(|c| matches!(c.tag_name().name(), "triangles" | "polylist" | "polygons")) {
        let mut pos_src = None;
        let mut nrm_src = None;
        let mut uv_src = None;
        let (mut off_v, mut off_n, mut off_t) = (None, None, None);
        let mut max_off = 0;
        for i in p.children().filter(|c| c.has_tag_name("input")) {
            let sem = i.attribute("semantic").unwrap_or("");
            let srcid = i.attribute("source").unwrap_or("").trim_start_matches('#').to_string();
            let off: usize = i.attribute("offset").and_then(|x| x.parse().ok()).filter(|o| *o < 64).unwrap_or(0);
            let set: usize = i.attribute("set").and_then(|x| x.parse().ok()).unwrap_or(0);
            max_off = max_off.max(off);
            match sem {
                "VERTEX" => {
                    off_v = Some(off);
                    if srcid == vert_id {
                        for (s, id) in &vert_inputs {
                            match s.as_str() {
                                "POSITION" => pos_src = Some(id.clone()),
                                "NORMAL" => {
                                    nrm_src = Some(id.clone());
                                    off_n = Some(off);
                                }
                                "TEXCOORD" if uv_src.is_none() => {
                                    uv_src = Some(id.clone());
                                    off_t = Some(off);
                                }
                                _ => {}
                            }
                        }
                    } else {
                        pos_src = Some(srcid);
                    }
                }
                "NORMAL" => {
                    nrm_src = Some(srcid);
                    off_n = Some(off);
                }
                "TEXCOORD" if set == 0 && off_t.is_none_or(|_| uv_src.is_none()) => {
                    if uv_src.is_none() {
                        uv_src = Some(srcid);
                        off_t = Some(off);
                    }
                }
                _ => {}
            }
        }
        let (Some(ps), Some(ov)) = (pos_src, off_v) else { continue };
        let Some((pdata, pstride)) = src.get(&ps) else { continue };
        let stride = max_off + 1;
        // the index lists and the polygon sizes
        let mut polys: Vec<(Vec<u32>, usize)> = vec![];
        match p.tag_name().name() {
            "triangles" => {
                if let Some(t) = p.children().find(|c| c.has_tag_name("p")).and_then(|x| x.text()) {
                    polys.push((ints(t), 3));
                }
            }
            "polylist" => {
                let vc = p.children().find(|c| c.has_tag_name("vcount")).and_then(|x| x.text()).map(ints).unwrap_or_default();
                let idx = p.children().find(|c| c.has_tag_name("p")).and_then(|x| x.text()).map(ints).unwrap_or_default();
                let mut k = 0;
                for n in vc {
                    let n = n as usize;
                    if k + n * stride > idx.len() {
                        break;
                    }
                    polys.push((idx[k..k + n * stride].to_vec(), n));
                    k += n * stride;
                }
            }
            _ => {
                for pp in p.children().filter(|c| c.has_tag_name("p")) {
                    let idx = ints(pp.text().unwrap_or(""));
                    let n = idx.len() / stride;
                    polys.push((idx, n));
                }
            }
        }
        let mat = bind.get(p.attribute("material").unwrap_or("")).cloned().unwrap_or_else(|| p.attribute("material").unwrap_or("").to_string());
        let pi = match parts.iter().position(|x| x.material == mat) {
            Some(i) => i,
            None => {
                parts.push(Part { material: mat.clone(), ..Default::default() });
                parts.len() - 1
            }
        };
        let part = &mut parts[pi];
        // (welded by value: exporters often give every corner its own normal and uv index)
        let mut weld: HashMap<(u32, [i16; 3], [i32; 2]), u32> = HashMap::new();
        let ndata = nrm_src.as_ref().and_then(|s| src.get(s));
        let tdata = uv_src.as_ref().and_then(|s| src.get(s));
        for (idx, n) in polys {
            let corners = if n == 3 && idx.len() > 3 * stride { idx.len() / stride } else { n };
            let mut ids: Vec<u32> = Vec::with_capacity(corners);
            for c in 0..corners {
                let base = c * stride;
                if base + max_off >= idx.len() {
                    break;
                }
                let vi = idx[base + ov];
                let ni = off_n.map(|o| idx[base + o]).unwrap_or(vi);
                let ti = off_t.map(|o| idx[base + o]).unwrap_or(vi);
                let nkey = ndata.map(|(nd, ns)| {
                    let k = ni as usize * ns;
                    if k + 2 < nd.len() { [(nd[k] * 1000.0) as i16, (nd[k + 1] * 1000.0) as i16, (nd[k + 2] * 1000.0) as i16] } else { [0; 3] }
                }).unwrap_or([0; 3]);
                let tkey = tdata.map(|(td, ts)| {
                    let k = ti as usize * ts;
                    if k + 1 < td.len() { [(td[k] * 8192.0) as i32, (td[k + 1] * 8192.0) as i32] } else { [0; 2] }
                }).unwrap_or([0; 2]);
                let key = (vi, nkey, tkey);
                let id = match weld.get(&key) {
                    Some(&i) => i,
                    None => {
                        let k = vi as usize * pstride;
                        if k + 2 >= pdata.len() {
                            continue;
                        }
                        let pw = world.transform_point3(DVec3::new(pdata[k] as f64, pdata[k + 1] as f64, pdata[k + 2] as f64));
                        part.pos.push(pw.as_vec3());
                        let nn = ndata
                            .and_then(|(nd, ns)| {
                                let k = ni as usize * ns;
                                (k + 2 < nd.len()).then(|| nmat.transform_vector3(DVec3::new(nd[k] as f64, nd[k + 1] as f64, nd[k + 2] as f64)).normalize_or_zero().as_vec3())
                            })
                            .unwrap_or(Vec3::ZERO);
                        part.nrm.push(nn);
                        let uv = tdata
                            .and_then(|(td, ts)| {
                                let k = ti as usize * ts;
                                (k + 1 < td.len()).then(|| Vec2::new(td[k], 1.0 - td[k + 1]))
                            })
                            .unwrap_or(Vec2::ZERO);
                        part.uv.push(uv);
                        let i = (part.pos.len() - 1) as u32;
                        weld.insert(key, i);
                        i
                    }
                };
                ids.push(id);
            }
            if n == 3 && ids.len() > 3 {
                for t in ids.chunks(3).filter(|t| t.len() == 3) {
                    part.idx.extend_from_slice(t);
                }
            } else {
                for k in 1..ids.len().saturating_sub(1) {
                    part.idx.extend_from_slice(&[ids[0], ids[k], ids[k + 1]]);
                }
            }
        }
    }
    // flat normals for parts that came without any
    for part in parts.iter_mut() {
        if part.nrm.iter().all(|n| *n == Vec3::ZERO) && !part.idx.is_empty() {
            let mut acc = vec![Vec3::ZERO; part.pos.len()];
            for t in part.idx.chunks(3) {
                let (a, b, c) = (part.pos[t[0] as usize], part.pos[t[1] as usize], part.pos[t[2] as usize]);
                let n = (b - a).cross(c - a);
                for &i in t {
                    acc[i as usize] += n;
                }
            }
            part.nrm = acc.into_iter().map(|n| n.normalize_or_zero()).collect();
        }
    }
    parts.retain(|p| !p.idx.is_empty());
    Ok(parts)
}
