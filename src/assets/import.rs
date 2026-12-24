//! Importing assets into the project: copy or convert, fix units and up axis, describe
//! materials neutrally, compress textures, write the `.asset.json` sidecar, and the licence tool.

use super::geom::{self, Material, OutMesh};
use super::index::{self, Licence};
use super::{norm, read_path, write_atomic, write_path, Config, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

// ------------------------------------------------------------------ Blender

/// The Blender executable: the configured one, `AUTBOT_BLENDER`, PATH, or the usual install folders.
pub fn find_blender(cfg: &Config) -> Option<PathBuf> {
    if !cfg.blender.is_empty() {
        return Some(PathBuf::from(&cfg.blender)).filter(|p| p.is_file());
    }
    if let Some(b) = std::env::var_os("AUTBOT_BLENDER").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(b);
    }
    let exe = if cfg!(windows) { "blender.exe" } else { "blender" };
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        for base in [r"C:\Program Files\Blender Foundation", r"C:\Program Files (x86)\Blender Foundation"] {
            if let Ok(rd) = std::fs::read_dir(base) {
                let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("blender.exe")).filter(|p| p.is_file()).collect();
                dirs.sort();
                candidates.extend(dirs.into_iter().rev());
            }
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender"));
    } else {
        candidates.extend(["/usr/bin/blender", "/snap/bin/blender", "/opt/blender/blender"].map(PathBuf::from));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Python run inside Blender: import `src`, export `out` as GLB (+Y up, metres).
pub fn blender_script(src: &Path, out: &Path) -> String {
    let ext = geom::ext_of(src);
    let q = |p: &Path| format!("{:?}", p.to_string_lossy());
    let import = match ext.as_str() {
        "fbx" => format!("bpy.ops.import_scene.fbx(filepath={})", q(src)),
        "usd" | "usda" | "usdc" | "usdz" => format!("bpy.ops.wm.usd_import(filepath={})", q(src)),
        "dae" => format!("bpy.ops.wm.collada_import(filepath={})", q(src)),
        "obj" => format!("bpy.ops.wm.obj_import(filepath={})", q(src)),
        "stl" => format!("bpy.ops.wm.stl_import(filepath={})", q(src)),
        "ply" => format!("bpy.ops.wm.ply_import(filepath={})", q(src)),
        "3ds" => format!("bpy.ops.import_scene.max3ds(filepath={})", q(src)),
        // .blend is opened as the scene file itself
        _ => String::new(),
    };
    let reset = if ext == "blend" { "" } else { "bpy.ops.wm.read_factory_settings(use_empty=True)\n" };
    format!("import bpy\n{reset}{import}\nbpy.ops.export_scene.gltf(filepath={}, export_format='GLB', export_yup=True, export_apply=True)\n", q(out))
}

/// The command that converts `src` to a GLB at `out` (testable without running it).
pub fn blender_command(blender: &Path, src: &Path, out: &Path) -> Command {
    let mut c = Command::new(blender);
    c.arg("-b");
    if geom::ext_of(src) == "blend" {
        c.arg(src);
    }
    c.arg("--python-expr").arg(blender_script(src, out));
    c
}

/// Longest a conversion may take. A file Blender hangs on must not hold the engine for ever.
const BLENDER_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

pub fn convert_with_blender(cfg: &Config, src: &Path, out: &Path) -> Result<(), String> {
    let Some(b) = find_blender(cfg) else {
        return Err(format!("needs Blender: {} is {}; install Blender (blender.org) or set asset_roots {{blender: \"path/to/blender\"}}", src.display(), geom::ext_of(src).to_uppercase()));
    };
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let o = crate::robust::output_within(&mut blender_command(&b, src, out), BLENDER_LIMIT).map_err(|e| format!("Blender ({}) could not convert {}: {e}", b.display(), src.display()))?;
    if !o.status.success() || !out.is_file() {
        let err = String::from_utf8_lossy(&o.stderr);
        let outp = String::from_utf8_lossy(&o.stdout);
        let tail: String = format!("{outp}\n{err}").lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("Blender could not convert {}: {tail}", src.display()));
    }
    Ok(())
}

// ------------------------------------------------------------------ units and axes

pub fn units_scale(u: &str) -> Option<f64> {
    Some(match u {
        "m" => 1.0,
        "cm" => 0.01,
        "mm" => 0.001,
        "in" => 0.0254,
        "ft" => 0.3048,
        _ => return None,
    })
}

/// Rotation that takes the source up axis to +Y.
pub fn up_rotation(up: &str) -> glam::Mat4 {
    use std::f32::consts::FRAC_PI_2;
    match up {
        "z" | "+z" => glam::Mat4::from_rotation_x(-FRAC_PI_2),
        "-z" => glam::Mat4::from_rotation_x(FRAC_PI_2),
        "x" | "+x" => glam::Mat4::from_rotation_z(FRAC_PI_2),
        "-x" => glam::Mat4::from_rotation_z(-FRAC_PI_2),
        "-y" => glam::Mat4::from_rotation_x(std::f32::consts::PI),
        _ => glam::Mat4::IDENTITY,
    }
}

// ------------------------------------------------------------------ textures

/// Compress an image to DDS with mipmaps: BC5 for normal maps, BC7 (sRGB for colour) otherwise.
pub fn compress_texture(src: &Path, role: &str) -> Result<PathBuf, String> {
    use image_dds::{ImageFormat, Mipmaps, Quality};
    let img = image::open(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?.to_rgba8();
    let format = match role {
        "normal" => ImageFormat::BC5RgUnorm,
        "albedo" | "emissive" => ImageFormat::BC7RgbaUnormSrgb,
        _ => ImageFormat::BC7RgbaUnorm,
    };
    let dds = image_dds::dds_from_image(&img, format, Quality::Fast, Mipmaps::GeneratedAutomatic).map_err(|e| format!("cannot compress {}: {e}", src.display()))?;
    let out = src.with_extension("dds");
    let mut f = std::fs::File::create(&out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    dds.write(&mut f).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    Ok(out)
}

// ------------------------------------------------------------------ import

pub struct ImportOpts {
    pub dest: Option<PathBuf>,
    pub name: Option<String>,
    pub scale: Option<f64>,
    pub units: String,
    pub up_axis: Option<String>,
    pub generate: Value,
    pub compress: bool,
    pub overwrite: bool,
}

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    // copying a file onto itself would empty it
    if same_file(src, dst) {
        return Ok(());
    }
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("cannot create {}: {e}", p.display()))?;
    }
    std::fs::copy(src, dst).map(|_| ()).map_err(|e| format!("cannot copy {} to {}: {e}", src.display(), dst.display()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Copies the files a model refers to beside it. Two of the same name from different folders both stay.
struct Beside<'a> {
    from: &'a Path,
    to: &'a Path,
    taken: HashMap<String, PathBuf>,
}

impl Beside<'_> {
    /// Copy `rel` (a path in the source folder); its new name, or None when there is no such file.
    fn add(&mut self, rel: &str) -> Result<Option<String>, String> {
        let src = self.from.join(rel);
        if !src.is_file() {
            return Ok(None);
        }
        let name = geom::safe_name(&Path::new(rel).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(rel.into()));
        let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
        let mut n = name.clone();
        let mut k = 2;
        // (file names differ by more than case on every system)
        while self.taken.get(&n.to_lowercase()).is_some_and(|t| *t != src) {
            n = format!("{stem}_{k}{ext}");
            k += 1;
        }
        self.taken.insert(n.to_lowercase(), src.clone());
        copy_file(&src, &self.to.join(&n))?;
        Ok(Some(n))
    }
}

pub fn import(store: &Store, src: &Path, o: &ImportOpts) -> Result<Value, String> {
    let cfg = store.config();
    if !src.is_file() {
        return Err(format!("{} is not a file", src.display()));
    }
    let ext = geom::ext_of(src);
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
    let name = geom::safe_name(o.name.as_deref().unwrap_or(stem));
    let dir = o.dest.clone().unwrap_or_else(|| store.imported_dir().join(&name));
    // a .gltf stays one, beside its .bin and textures
    let out = dir.join(format!("{name}.{}", if ext == "gltf" { "gltf" } else { "glb" }));
    if same_file(src, &out) {
        return Err(format!("{} is the imported file itself; import the original, or pass another name or dest", src.display()));
    }
    if out.exists() && !o.overwrite {
        return Err(format!("{} already exists (pass overwrite: true to replace it)", out.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let tags = index::tags_for(&src.to_string_lossy());
    let mut notes: Vec<String> = vec![];
    let mut materials: Vec<Material> = vec![];
    let mut copied_textures: Vec<(PathBuf, String)> = vec![];
    let src_dir = src.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut beside = Beside { from: &src_dir, to: &dir, taken: HashMap::from([(format!("{name}.{}", geom::ext_of(&out)).to_lowercase(), PathBuf::new())]) };

    // 1. get a GLB-or-glTF document and its binary
    let (mut doc, bin, converted) = match ext.as_str() {
        "glb" => {
            let bytes = std::fs::read(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
            let (d, b) = geom::read_glb_container(&bytes)?;
            (d, b, None)
        }
        "gltf" => {
            let d: Value = serde_json::from_slice(&std::fs::read(src).map_err(|e| e.to_string())?).map_err(|e| format!("bad glTF JSON: {e}"))?;
            (d, vec![], None)
        }
        "obj" => {
            let obj = geom::parse_obj_file(src)?;
            let mut geos = vec![];
            for i in 0..obj.prims.len() {
                let mut m = obj.material(&obj.prims[i].0);
                // copy textures beside the GLB
                for (role, t) in m.textures.clone() {
                    if let Some(fname) = beside.add(&t)? {
                        copied_textures.push((dir.join(&fname), role.clone()));
                        m.textures.insert(role, fname);
                    } else {
                        notes.push(format!("texture {t} not found"));
                        m.textures.remove(&role);
                    }
                }
                geos.push((obj.prim_geometry(i), m));
            }
            let meshes: Vec<OutMesh> = geos.iter().map(|(g, m)| OutMesh { name: m.name.clone(), geometry: g, material: m.clone() }).collect();
            let bytes = geom::build_glb(&meshes, None);
            let (d, b) = geom::read_glb_container(&bytes)?;
            materials = geos.into_iter().map(|g| g.1).collect();
            (d, b, Some("obj"))
        }
        "fbx" | "usd" | "usda" | "usdc" | "usdz" | "blend" | "dae" | "3ds" | "stl" | "ply" => {
            let tmp = dir.join(format!("{name}.blender.glb"));
            convert_with_blender(&cfg, src, &tmp)?;
            let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&tmp);
            let (d, b) = geom::read_glb_container(&bytes)?;
            notes.push("converted with Blender (units and axes from the file's own settings)".into());
            (d, b, Some("blender"))
        }
        _ => return Err(format!("{} is not a model import_asset can read (glTF, GLB, OBJ; FBX, USD, .blend, DAE through Blender)", src.display())),
    };

    // 2. external files of a .gltf: copy them and point the document at the copies
    if ext == "gltf" {
        let mut map = HashMap::new();
        for u in geom::external_uris(&doc) {
            let dec = geom::percent_decode(&u);
            if let Some(fname) = beside.add(&dec)? {
                map.insert(u.clone(), fname);
            } else {
                notes.push(format!("{dec} referenced but missing"));
            }
        }
        geom::rename_uris(&mut doc, &map);
    }
    if ext == "glb" {
        // a GLB may still reference external images
        let mut map = HashMap::new();
        for u in geom::external_uris(&doc) {
            let dec = geom::percent_decode(&u);
            if let Some(fname) = beside.add(&dec)? {
                map.insert(u.clone(), fname);
            }
        }
        geom::rename_uris(&mut doc, &map);
    }

    // 3. write it once untransformed to measure it
    let write_doc = |doc: &Value| -> Result<(), String> {
        if ext == "gltf" {
            write_atomic(&out, serde_json::to_string(doc).unwrap_or_default().as_bytes())
        } else {
            write_atomic(&out, &geom::write_glb_container(doc, &bin))
        }
    };
    write_doc(&doc)?;
    let mesh_path = out.clone();
    let geo = geom::load(&mesh_path)?;
    let (lo, hi) = geo.bounds().ok_or("the model has no vertices")?;
    let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.0f32, f32::max);

    // 4. units
    let mut fbx_unit = None;
    let mut fbx_up = None;
    if ext == "fbx" {
        let head = std::fs::read(src).unwrap_or_default();
        let (u, up, sign) = index::fbx_settings(&head[..head.len().min(4 << 20)]);
        fbx_unit = u;
        fbx_up = up.map(|a| match (a, sign.unwrap_or(1) < 0) {
            (0, false) => "x",
            (0, true) => "-x",
            (2, false) => "z",
            (2, true) => "-z",
            (_, true) => "-y",
            _ => "y",
        });
    }
    let (scale, units, reason) = if let Some(s) = o.scale {
        (s, "custom".to_string(), "scale given".to_string())
    } else if let Some(s) = units_scale(&o.units) {
        (s, o.units.clone(), "units given".to_string())
    } else if converted == Some("blender") {
        // Blender already applied the file's unit scale; only catch obvious centimetre exports
        let (s, u, why) = index::guess_units(extent, &tags);
        (s, u.to_string(), if s == 1.0 { format!("Blender applied the file's units{}", fbx_unit.map(|u| format!(" (UnitScaleFactor {u})")).unwrap_or_default()) } else { why })
    } else {
        let (s, u, why) = index::guess_units(extent, &tags);
        (s, u.to_string(), if why.is_empty() { "size is plausible in metres".into() } else { why })
    };
    let up = o.up_axis.clone().unwrap_or_else(|| if converted == Some("blender") { "y".into() } else { fbx_up.unwrap_or("y").into() });
    let rot = up_rotation(&up);
    let fix = rot * glam::Mat4::from_scale(glam::Vec3::splat(scale as f32));
    if fix != glam::Mat4::IDENTITY {
        geom::wrap_roots(&mut doc, "autbot_import_fix", fix);
        write_doc(&doc)?;
    }

    // 5. materials (glTF documents)
    if materials.is_empty()
        && let Ok(g) = gltf::Gltf::open(&mesh_path)
    {
        materials = geom::gltf_materials(&g.document);
        for m in &materials {
            for (role, t) in &m.textures {
                let p = dir.join(t);
                if p.is_file() {
                    copied_textures.push((p, role.clone()));
                }
            }
        }
    }
    let mut dds = vec![];
    if o.compress {
        copied_textures.sort();
        copied_textures.dedup();
        for (t, role) in &copied_textures {
            match compress_texture(t, role) {
                Ok(p) => dds.push(json!({"source": t.display().to_string(), "dds": p.display().to_string(), "format": if role == "normal" { "BC5" } else { "BC7" }})),
                Err(e) => notes.push(e),
            }
        }
        if copied_textures.is_empty() {
            notes.push("no external textures to compress (embedded GLB images are left as they are)".into());
        }
    }

    // 6. extras
    let mut sidecar = json!({
        "autbot_asset": 1,
        "name": name,
        "mesh": mesh_path.display().to_string(),
        "source": src.display().to_string(),
        "source_format": ext,
        "source_hash": index::hash_file(src, std::fs::metadata(src).map(|m| m.len()).unwrap_or(0)).map(|h| h.0).unwrap_or_default(),
        "imported": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "scale": scale,
        "units": units,
        "units_reason": reason,
        "up_axis": up,
        "size_m": [(hi[0] - lo[0]) as f64 * scale, (hi[1] - lo[1]) as f64 * scale, (hi[2] - lo[2]) as f64 * scale],
        "triangles": geo.triangles(),
        "materials": materials,
        "licence": index::effective_licence(store, &src.to_string_lossy(), index::detect_licence(src, cfg.root_of(&src.to_string_lossy()), &mut HashMap::new()).as_ref()),
        "notes": notes,
    });
    if !dds.is_empty() {
        sidecar["textures_dds"] = json!(dds);
    }
    let g = &o.generate;
    let gen_lods = match g.get("lods") {
        Some(Value::Bool(true)) => Some(vec![0.5, 0.25, 0.125]),
        Some(Value::Array(a)) => Some(a.iter().filter_map(|x| x.as_f64()).collect()),
        _ => None,
    };
    if let Some(r) = gen_lods {
        let l = super::lod::generate(&mesh_path, &r, None)?;
        sidecar["lods"] = l["lods"].clone();
    }
    if let Some(kind) = g.get("collision").and_then(|c| c.as_str().map(String::from).or_else(|| c.as_bool().filter(|b| *b).map(|_| "convex".to_string()))) {
        let c = super::collision::generate(&mesh_path, &kind, &Default::default(), None)?;
        sidecar["collision"] = json!({"kind": kind, "path": c["path"]});
    }
    if let Some(t) = g.get("thumbnail") {
        let size = t.as_u64().unwrap_or(256).clamp(32, 1024) as u32;
        if t.as_bool() != Some(false) {
            let th = super::thumbs::thumbnail(store, &mesh_path, size, true)?;
            sidecar["thumbnail"] = th["path"].clone();
        }
    }
    let sc = dir.join(format!("{name}.asset.json"));
    write_atomic(&sc, serde_json::to_string_pretty(&sidecar).unwrap_or_default().as_bytes())?;
    let mut r = sidecar.clone();
    r["sidecar"] = json!(sc.display().to_string());
    r["dir"] = json!(dir.display().to_string());
    r["spawn"] = json!({"method": "spawn_entity", "params": {"mesh": mesh_path.display().to_string().replace('\\', "/")}});
    Ok(r)
}

pub fn import_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let src = read_path(store, p["path"].as_str().unwrap_or(""))?;
    // also accept an index id
    let src = if !src.exists() && let Some(a) = index::load(store).get_id(p["path"].as_str().unwrap_or("")) { read_path(store, &a.path)? } else { src };
    let o = ImportOpts {
        dest: p["dest"].as_str().map(write_path).transpose()?,
        name: p["name"].as_str().map(String::from),
        scale: p["scale"].as_f64(),
        units: p["units"].as_str().unwrap_or("auto").to_string(),
        up_axis: p["up_axis"].as_str().map(String::from),
        generate: p.get("generate").cloned().unwrap_or(json!({})),
        compress: p["compress_textures"].as_bool().unwrap_or(false),
        overwrite: p["overwrite"].as_bool().unwrap_or(false),
    };
    import(store, &src, &o)
}

// ------------------------------------------------------------------ licences

pub fn license_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let ps = p["path"].as_str().unwrap_or("");
    let path = read_path(store, ps)?;
    let ps = path.to_string_lossy().to_string();
    if let Some(set) = p.get("set").and_then(|s| s.as_object()) {
        let mut recs = index::licence_records(store);
        let mut l: Licence = recs.get(&norm(&ps)).cloned().unwrap_or_default();
        let get = |k: &str| set.get(k).and_then(|v| v.as_str()).map(String::from);
        if let Some(v) = get("licence").or_else(|| get("license")) {
            l.licence = v;
        }
        if let Some(v) = get("origin") {
            l.origin = v;
        }
        if let Some(v) = get("author") {
            l.author = v;
        }
        if let Some(v) = get("source") {
            l.source = v;
        }
        if let Some(v) = get("notes") {
            l.notes = v;
        }
        l.confirmed = set.get("confirmed").and_then(|v| v.as_bool()).unwrap_or(true);
        l.from = String::new();
        recs.insert(norm(&ps), l);
        write_atomic(&store.licences_path(), serde_json::to_string_pretty(&recs).unwrap_or_default().as_bytes())?;
    }
    let cfg = store.config();
    let idx = index::load(store);
    let indexed = idx.get_path(&ps).and_then(|a| a.licence.clone());
    let detected = indexed.or_else(|| index::detect_licence(&path, cfg.root_of(&ps), &mut HashMap::new()));
    let l = index::effective_licence(store, &ps, detected.as_ref());
    let mut v = json!(l.clone().unwrap_or_default());
    v["path"] = json!(ps);
    if l.is_none() {
        v["from"] = json!("unknown");
        v["advice"] = json!("no licence found: record one with set: {licence, origin, source} before shipping this asset");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    fn opts() -> ImportOpts {
        ImportOpts { dest: None, name: None, scale: None, units: "auto".into(), up_axis: None, generate: json!({}), compress: false, overwrite: false }
    }

    #[test]
    fn import_fixes_centimetres_and_z_up() {
        let d = tmpdir("import");
        let st = Store { dir: d.join("assets") };
        // a 90 cm chair stored in centimetres
        let src = d.join("chair.glb");
        write_mesh(&src, &cube(90.0));
        let r = import(&st, &src, &opts()).unwrap();
        assert_eq!(r["units"], "cm");
        let g = geom::load(Path::new(r["mesh"].as_str().unwrap())).unwrap();
        let (lo, hi) = g.bounds().unwrap();
        assert!((hi[1] - lo[1] - 0.9).abs() < 1e-4, "{lo:?} {hi:?}");
        // the engine's loader reads the import
        assert!(crate::scene::load_gltf(r["mesh"].as_str().unwrap()).is_ok());
        assert!(Path::new(r["sidecar"].as_str().unwrap()).is_file());
        // again without overwrite fails
        assert!(import(&st, &src, &opts()).unwrap_err().contains("overwrite"));

        // a Z-up OBJ post 3 m tall along Z, with a material and a texture
        let mut post = String::from("mtllib post.mtl\nusemtl wood\n");
        for (x, y, z) in [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (0, 0, 3), (1, 0, 3), (1, 1, 3), (0, 1, 3)] {
            post.push_str(&format!("v {x} {y} {z}\n"));
        }
        post.push_str("f 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\nf 5 6 7 8\nf 1 4 3 2\n");
        std::fs::write(d.join("post.obj"), post).unwrap();
        std::fs::write(d.join("post.mtl"), "newmtl wood\nKd 0.5 0.3 0.1\nmap_Kd wood_albedo.png\n").unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([120, 80, 40, 255])).save(d.join("wood_albedo.png")).unwrap();
        let mut o = opts();
        o.up_axis = Some("z".into());
        o.compress = true;
        o.generate = json!({"lods": [0.5], "collision": "box", "thumbnail": 64});
        let r = import(&st, &d.join("post.obj"), &o).unwrap();
        let g = geom::load(Path::new(r["mesh"].as_str().unwrap())).unwrap();
        let (lo, hi) = g.bounds().unwrap();
        assert!((hi[1] - lo[1] - 3.0).abs() < 1e-4, "{lo:?} {hi:?}");
        assert_eq!(r["materials"][0]["textures"]["albedo"], "wood_albedo.png");
        assert!((r["materials"][0]["base_color"][0].as_f64().unwrap() - 0.5).abs() < 1e-6);
        let dds = r["textures_dds"][0]["dds"].as_str().unwrap();
        let dd = image_dds::ddsfile::Dds::read(std::fs::File::open(dds).unwrap()).unwrap();
        assert!(dd.get_num_mipmap_levels() > 1);
        assert_eq!(r["lods"].as_array().unwrap().len(), 2);
        assert!(Path::new(r["thumbnail"].as_str().unwrap()).is_file());
        assert!(r["collision"]["path"].is_string());
    }

    #[test]
    fn gltf_with_external_buffer_is_copied() {
        let d = tmpdir("import_gltf");
        let st = Store { dir: d.join("assets") };
        let glb = geom::build_glb(&[OutMesh { name: "a".into(), geometry: &cube(1.0), material: Material::default() }], None);
        let (mut doc, bin) = geom::read_glb_container(&glb).unwrap();
        doc["buffers"][0]["uri"] = json!("my%20data.bin");
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/my data.bin"), &bin).unwrap();
        std::fs::write(d.join("src/box.gltf"), doc.to_string()).unwrap();
        let r = import(&st, &d.join("src/box.gltf"), &opts()).unwrap();
        let mesh = r["mesh"].as_str().unwrap();
        assert!(mesh.ends_with(".gltf"));
        assert!(Path::new(mesh).with_file_name("my_data.bin").is_file());
        assert_eq!(geom::load(Path::new(mesh)).unwrap().triangles(), 12);
    }

    #[test]
    fn blender_conversion_command_and_fake_binary() {
        let cmd = blender_command(Path::new("blender"), Path::new("/lib/car.fbx"), Path::new("/out/car.glb"));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(args[0], "-b");
        assert_eq!(args[1], "--python-expr");
        assert!(args[2].contains("import_scene.fbx(filepath=\"/lib/car.fbx\")") && args[2].contains("export_format='GLB'"), "{}", args[2]);
        let cmd = blender_command(Path::new("blender"), Path::new("/lib/house.blend"), Path::new("/o.glb"));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(args[1], "/lib/house.blend");
        assert!(!args[3].contains("read_factory_settings"));

        let d = tmpdir("blender");
        let st = Store { dir: d.join("assets") };
        std::fs::write(d.join("truck.fbx"), b"; FBX 7.4.0 project file\n P: \"UnitScaleFactor\", \"double\", \"Number\", \"\",1\n").unwrap();
        // no Blender configured anywhere sensible: clear message
        let mut c = st.config();
        c.blender = d.join("nope").display().to_string();
        st.save_config(&c).unwrap();
        assert!(import(&st, &d.join("truck.fbx"), &opts()).unwrap_err().contains("needs Blender"));
        #[cfg(unix)]
        {
            // a fake Blender: finds the export path in the script and writes a GLB there
            let cube_glb = d.join("cube.glb");
            write_mesh(&cube_glb, &cube(4.0));
            let fake = d.join("fake_blender.sh");
            let script = r#"#!/bin/sh
for a in "$@"; do
  out=$(printf '%s' "$a" | grep -o 'gltf(filepath="[^"]*"' | sed 's/gltf(filepath="//; s/"$//')
  if [ -n "$out" ]; then cp "CUBE" "$out"; fi
done
"#
            .replace("CUBE", &cube_glb.display().to_string());
            std::fs::write(&fake, script).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
            c.blender = fake.display().to_string();
            st.save_config(&c).unwrap();
            let r = import(&st, &d.join("truck.fbx"), &opts()).unwrap();
            assert_eq!(r["triangles"], 12);
            assert!(r["notes"][0].as_str().unwrap().contains("Blender"));
        }
    }

    #[test]
    fn licence_records() {
        let d = tmpdir("licence");
        let st = Store { dir: d.join("assets") };
        std::fs::create_dir_all(d.join("pack/sub")).unwrap();
        std::fs::write(d.join("pack/LICENSE.txt"), "Creative Commons Attribution 4.0 (CC-BY 4.0)").unwrap();
        write_mesh(&d.join("pack/sub/a.glb"), &cube(1.0));
        let r = license_tool(&st, &json!({"path": d.join("pack/sub/a.glb").to_str().unwrap()})).unwrap();
        assert_eq!(r["from"], "licence_file");
        assert!(r["licence"].as_str().unwrap().starts_with("CC-BY"));
        // a record for the folder wins
        license_tool(&st, &json!({"path": d.join("pack").to_str().unwrap(), "set": {"licence": "Bought: Studio X EULA", "origin": "Studio X"}})).unwrap();
        let r = license_tool(&st, &json!({"path": d.join("pack/sub/a.glb").to_str().unwrap()})).unwrap();
        assert_eq!(r["licence"], "Bought: Studio X EULA");
        assert_eq!(r["from"], "record");
        assert_eq!(r["confirmed"], true);
    }
}
