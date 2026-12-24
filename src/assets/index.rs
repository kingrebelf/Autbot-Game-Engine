//! The asset index: walking roots in a background job, reading per-file metadata, and the
//! single-file database (`assets/index.jsonl`, one JSON record per line).

use super::{geom, norm, write_atomic, Config, Root, Store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

/// Files at least this large are hashed from three samples instead of in full.
pub const SAMPLE_HASH_OVER: u64 = 64 * 1024 * 1024;
const SAMPLE: usize = 4 * 1024 * 1024;
/// Largest file whose contents are parsed for mesh statistics.
const MAX_PARSE: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MeshStats {
    pub vertices: u64,
    pub triangles: u64,
    #[serde(default)]
    pub meshes: u32,
    #[serde(default)]
    pub materials: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_min: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_max: Option<[f32; 3]>,
    /// Largest dimension in metres after the detected unit scale.
    #[serde(default)]
    pub size_m: f32,
    /// Detected source units: m, cm, mm, in, ft.
    #[serde(default)]
    pub units: String,
    #[serde(default = "one")]
    pub scale_to_m: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub units_reason: String,
    #[serde(default)]
    pub up_axis: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TexStats {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pbr_role: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct AudioStats {
    pub duration: f32,
    pub rate: u32,
    pub channels: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Licence {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// A person confirmed it (asset_license set), rather than a guess from the path.
    #[serde(default)]
    pub confirmed: bool,
    /// Where the record came from: record, licence_file, root, known_store.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub id: String,
    pub path: String,
    pub root: String,
    pub rel: String,
    pub name: String,
    pub kind: String,
    pub format: String,
    pub size: u64,
    pub mtime: u64,
    pub hash: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hash_sampled: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<MeshStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<TexStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<Licence>,
    /// Files beside it that belong to it (.mtl, .bin, .fbm folder, licence).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sidecars: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

pub fn asset_id(path: &str) -> String {
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(norm(path).as_bytes()))
}

// ------------------------------------------------------------------ kinds

pub const MODEL_EXT: &[&str] = &["gltf", "glb", "obj", "fbx", "usd", "usda", "usdc", "usdz", "blend", "dae", "3ds", "stl", "ply"];
pub const TEX_EXT: &[&str] = &["png", "jpg", "jpeg", "tga", "bmp", "tif", "tiff", "exr", "hdr", "dds", "ktx2", "webp"];
pub const AUDIO_EXT: &[&str] = &["wav", "ogg", "flac", "mp3", "aif", "aiff", "opus"];

/// Kind and format of a file from its name, or None to skip it.
pub fn kind_of(path: &Path) -> Option<(&'static str, String)> {
    let ext = geom::ext_of(path);
    let lower = norm(&path.to_string_lossy());
    let file = lower.rsplit('/').next().unwrap_or("");
    if file.ends_with(".prefab.json") || file.ends_with(".prefab") || (ext == "json" && lower.contains("/prefabs/")) {
        return Some(("prefab", "prefab".into()));
    }
    if MODEL_EXT.contains(&ext.as_str()) {
        let animish = ["anim", "animation", "mocap", "_clip", "@"].iter().any(|w| file.contains(w)) || lower.contains("/animations/");
        return Some((if ext == "bvh" || (animish && matches!(ext.as_str(), "fbx" | "glb" | "gltf")) { "animation" } else { "model" }, ext));
    }
    if ext == "bvh" {
        return Some(("animation", ext));
    }
    if TEX_EXT.contains(&ext.as_str()) {
        return Some(("texture", ext));
    }
    if AUDIO_EXT.contains(&ext.as_str()) {
        let music = ["/music/", "/soundtrack", "/ost/", "/bgm/", "/songs/"].iter().any(|w| lower.contains(w)) || ["music", "soundtrack", "theme_", "_theme", "bgm", "song"].iter().any(|w| file.contains(w));
        return Some((if music { "music" } else { "audio" }, ext));
    }
    if matches!(ext.as_str(), "mtl" | "mat" | "sbsar" | "sbs") || file.ends_with(".material.json") {
        return Some(("material", ext));
    }
    None
}

/// PBR role of a texture from its name.
pub fn pbr_role(name: &str) -> &'static str {
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = stem.split('.').next().unwrap_or(stem).to_lowercase();
    let toks: Vec<&str> = stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let has = |ws: &[&str]| toks.iter().any(|t| ws.contains(t)) || ws.iter().any(|w| w.len() > 4 && stem.contains(w));
    let last = toks.last().copied().unwrap_or("");
    if has(&["orm", "arm", "occlusionroughnessmetallic"]) {
        "orm"
    } else if has(&["normal", "normalgl", "normaldx", "nrm", "nor", "normalmap"]) || last == "n" {
        "normal"
    } else if has(&["albedo", "basecolor", "basecolour", "diffuse", "diff", "col", "color", "colour", "base"]) || last == "d" || last == "c" {
        "albedo"
    } else if has(&["roughness", "rough", "rgh"]) || last == "r" {
        "roughness"
    } else if has(&["metallic", "metalness", "metal", "mtl"]) || last == "m" {
        "metallic"
    } else if has(&["ao", "occlusion", "ambientocclusion"]) {
        "ao"
    } else if has(&["height", "displacement", "disp", "bump", "depth"]) || last == "h" {
        "height"
    } else if has(&["emissive", "emission", "emit", "glow"]) || last == "e" {
        "emissive"
    } else if has(&["opacity", "alpha", "mask", "transparency"]) {
        "opacity"
    } else if has(&["specular", "spec", "gloss", "glossiness"]) {
        "specular"
    } else {
        ""
    }
}

// ------------------------------------------------------------------ units

/// Guess the units of a mesh from its largest dimension and tags.
/// Returns (scale to metres, units, reason).
pub fn guess_units(extent: f32, tags: &[String]) -> (f64, &'static str, String) {
    const BIG: &[&str] = &["building", "house", "store", "shop", "city", "terrain", "landscape", "ship", "bridge", "street", "level", "map", "castle", "tower", "station", "environment", "scene", "town", "village"];
    const SMALL: &[&str] = &["chair", "table", "desk", "stool", "crate", "box", "barrel", "bottle", "can", "cup", "mug", "lamp", "door", "window", "sign", "bin", "trash", "prop", "fridge", "refrigerator", "shelf", "cabinet", "bench", "rock", "plant", "bush", "weapon", "gun", "rifle", "pistol", "sword", "tool", "character", "human", "person", "man", "woman", "zombie", "npc", "food", "book", "phone", "car", "sedan", "vehicle", "bike", "pallet", "tire", "wheel", "cone"];
    let has = |list: &[&str]| tags.iter().any(|t| list.iter().any(|b| t.starts_with(b)));
    // units written in the name win
    if tags.iter().any(|t| t == "cm" || t.starts_with("centimet")) {
        return (0.01, "cm", "the name says centimetres".into());
    }
    if tags.iter().any(|t| t == "mm" || t.starts_with("millimet")) {
        return (0.001, "mm", "the name says millimetres".into());
    }
    if tags.iter().any(|t| t == "inch" || t == "inches") {
        return (0.0254, "in", "the name says inches".into());
    }
    let (limit, what) = if has(BIG) { (1500.0, "a building or place") } else if has(SMALL) { (12.0, "an object of this kind") } else { (120.0, "a prop") };
    if extent > limit * 100.0 {
        (0.001, "mm", format!("largest side {extent:.0} units is far too big for {what} in metres or centimetres; read as millimetres"))
    } else if extent > limit {
        (0.01, "cm", format!("largest side {extent:.0} units would be {extent:.0} m, too big for {what}; read as centimetres ({:.2} m)", extent * 0.01))
    } else {
        (1.0, "m", String::new())
    }
}

/// Unit scale and up axis stored in an FBX file's GlobalSettings (binary or ASCII), if found.
/// Returns (UnitScaleFactor in centimetres per unit, UpAxis index 0=X 1=Y 2=Z, UpAxisSign).
pub fn fbx_settings(bytes: &[u8]) -> (Option<f64>, Option<i32>, Option<i32>) {
    let find_all = |needle: &[u8]| -> Vec<usize> { bytes.windows(needle.len()).enumerate().filter(|(_, w)| *w == needle).map(|(i, _)| i).collect() };
    let ascii = bytes.starts_with(b"; FBX") || !bytes.starts_with(b"Kaydara FBX Binary");
    let read_prop = |name: &str| -> Option<f64> {
        for pos in find_all(name.as_bytes()) {
            let after = pos + name.len();
            if ascii {
                // P: "UnitScaleFactor", "double", "Number", "",2.54
                let end = bytes[after..].iter().position(|&c| c == b'\n').map(|e| after + e).unwrap_or(bytes.len());
                let line = String::from_utf8_lossy(&bytes[after..end]);
                if let Some(v) = line.rsplit(',').next().and_then(|v| v.trim().parse::<f64>().ok()) {
                    return Some(v);
                }
            } else {
                // property record: S name, S type, S label, S flags, then D f64 or I i32
                let mut o = after;
                let mut ok = true;
                for _ in 0..3 {
                    if bytes.get(o) != Some(&b'S') || o + 5 > bytes.len() {
                        ok = false;
                        break;
                    }
                    let l = u32::from_le_bytes([bytes[o + 1], bytes[o + 2], bytes[o + 3], bytes[o + 4]]) as usize;
                    o += 5 + l;
                }
                if !ok || o + 1 > bytes.len() {
                    continue;
                }
                match bytes[o] {
                    b'D' if o + 9 <= bytes.len() => return Some(f64::from_le_bytes(bytes[o + 1..o + 9].try_into().ok()?)),
                    b'I' if o + 5 <= bytes.len() => return Some(i32::from_le_bytes(bytes[o + 1..o + 5].try_into().ok()?) as f64),
                    b'F' if o + 5 <= bytes.len() => return Some(f32::from_le_bytes(bytes[o + 1..o + 5].try_into().ok()?) as f64),
                    _ => {}
                }
            }
        }
        None
    };
    let name_end = |s: &str| if ascii { format!("\"{s}\"") } else { s.to_string() };
    let unit = read_prop(&name_end("UnitScaleFactor")).filter(|v| v.is_finite() && *v > 0.0);
    let up = read_prop(&name_end("UpAxis")).map(|v| v as i32);
    let sign = read_prop(&name_end("UpAxisSign")).map(|v| v as i32);
    (unit, up, sign)
}

// ------------------------------------------------------------------ metadata

pub fn hash_file(path: &Path, size: u64) -> std::io::Result<(String, bool)> {
    use xxhash_rust::xxh3::Xxh3;
    let mut f = std::fs::File::open(path)?;
    let mut h = Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    if size < SAMPLE_HASH_OVER {
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        return Ok((format!("{:016x}", h.digest()), false));
    }
    let mut chunk = vec![0u8; SAMPLE];
    for off in [0, size / 2 - SAMPLE as u64 / 2, size - SAMPLE as u64] {
        f.seek(SeekFrom::Start(off))?;
        f.read_exact(&mut chunk)?;
        h.update(&chunk);
    }
    h.update(&size.to_le_bytes());
    Ok((format!("{:016x}", h.digest()), true))
}

const STOP: &[&str] = &["the", "and", "a", "of", "for", "with", "in", "on", "to", "by", "new", "final", "copy", "export", "exported", "untitled", "default", "asset", "assets", "file", "files", "model", "models", "mesh", "meshes", "source", "sources", "textures", "texture", "maps", "fbx", "obj", "glb", "gltf", "blend", "high", "low", "lod", "lod0", "lod1", "lod2", "lod3", "hd", "sd", "png", "jpg", "tga", "wav", "ogg", "mp3", "mnt", "users", "documents", "downloads", "desktop", "share", "shares", "library", "libraries"];

/// Split a name into lowercase word tokens: camelCase, snake_case, digits and separators.
pub fn words(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in s.chars() {
        let boundary = match prev {
            Some(p) => (p.is_lowercase() && c.is_uppercase()) || (p.is_alphabetic() && c.is_ascii_digit() && cur.len() > 1 && !cur.chars().all(|x| x.is_ascii_digit())) || (p.is_ascii_digit() && c.is_alphabetic() && !matches!(c, 's' | 'S')),
            None => false,
        };
        if !c.is_alphanumeric() || boundary {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur).to_lowercase());
            }
            if !c.is_alphanumeric() {
                prev = None;
                continue;
            }
        }
        cur.push(c);
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur.to_lowercase());
    }
    out
}

/// Tags from folder and file names (without the root).
pub fn tags_for(rel: &str) -> Vec<String> {
    let mut t: Vec<String> = vec![];
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    for (i, part) in parts.iter().enumerate() {
        let part = if i + 1 == parts.len() { part.split('.').next().unwrap_or(part) } else { part };
        for w in words(part) {
            let numeric = w.chars().all(|c| c.is_ascii_digit()) && !(w.len() == 4 && (w.starts_with("19") || w.starts_with("20")));
            let version = w.len() <= 3 && w.starts_with('v') && w[1..].chars().all(|c| c.is_ascii_digit()) && w.len() > 1;
            if w.len() < 2 || numeric || version || STOP.contains(&w.as_str()) {
                continue;
            }
            if !t.contains(&w) {
                t.push(w);
            }
        }
    }
    t
}

/// Known asset stores and their usual licences, recognised from the path.
const KNOWN: &[(&str, &str, &str)] = &[
    ("kenney", "Kenney", "CC0-1.0"),
    ("quaternius", "Quaternius", "CC0-1.0"),
    ("polyhaven", "Poly Haven", "CC0-1.0"),
    ("poly_haven", "Poly Haven", "CC0-1.0"),
    ("poly haven", "Poly Haven", "CC0-1.0"),
    ("ambientcg", "ambientCG", "CC0-1.0"),
    ("cc0textures", "ambientCG", "CC0-1.0"),
    ("mixamo", "Mixamo (Adobe)", "Mixamo terms: free for games, no redistribution of raw files"),
    ("megascans", "Quixel Megascans", "Fab/Megascans licence (check seat and engine terms)"),
    ("quixel", "Quixel Megascans", "Fab/Megascans licence (check seat and engine terms)"),
    ("synty", "Synty Studios", "Synty EULA: use in games, no redistribution of assets"),
    ("polygon_", "Synty Studios", "Synty EULA: use in games, no redistribution of assets"),
    ("sketchfab", "Sketchfab", "per model (check the model page)"),
    ("turbosquid", "TurboSquid", "TurboSquid Royalty Free licence"),
    ("cgtrader", "CGTrader", "CGTrader Royalty Free licence"),
    ("unity asset store", "Unity Asset Store", "Unity Asset Store EULA"),
    ("fab.com", "Fab", "Fab Standard licence"),
    ("freesound", "Freesound", "per sound (CC0 / CC-BY / CC-BY-NC)"),
];

const LICENCE_FILES: &[&str] = &["license", "license.txt", "license.md", "licence", "licence.txt", "licence.md", "license.html", "readme.txt", "credits.txt", "attribution.txt"];

/// Guess the licence of a file: a licence file in its folder or a parent (up to the root),
/// the root's configured licence, or a known store in the path.
pub fn detect_licence(path: &Path, root: Option<&Root>, cache: &mut HashMap<PathBuf, Option<Licence>>) -> Option<Licence> {
    let root_norm = root.map(|r| norm(&r.path));
    let mut dir = path.parent();
    let mut depth = 0;
    while let Some(d) = dir {
        let hit = cache.entry(d.to_path_buf()).or_insert_with(|| licence_in_dir(d)).clone();
        if let Some(l) = hit {
            return Some(l);
        }
        depth += 1;
        // inside a root: up to the root; elsewhere: three folders up
        let at_top = match root_norm.as_deref() {
            Some(r) => norm(&d.to_string_lossy()).trim_end_matches('/') == r.trim_end_matches('/') || depth > 32,
            None => depth >= 3,
        };
        if at_top {
            break;
        }
        dir = d.parent();
    }
    if let Some(r) = root
        && !r.licence.is_empty()
    {
        return Some(Licence { licence: r.licence.clone(), origin: r.origin.clone(), from: "root".into(), ..Default::default() });
    }
    let p = norm(&path.to_string_lossy());
    KNOWN.iter().find(|(k, _, _)| p.contains(k)).map(|(_, origin, lic)| Licence { licence: lic.to_string(), origin: origin.to_string(), from: "known_store".into(), ..Default::default() })
}

fn licence_in_dir(d: &Path) -> Option<Licence> {
    let rd = std::fs::read_dir(d).ok()?;
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if !LICENCE_FILES.contains(&n.as_str()) {
            continue;
        }
        let mut text = String::new();
        let _ = std::fs::File::open(e.path()).and_then(|f| f.take(16384).read_to_string(&mut text));
        let lic = licence_from_text(&text);
        if lic.is_empty() && n.starts_with("readme") {
            continue;
        }
        return Some(Licence { licence: if lic.is_empty() { "see licence file".into() } else { lic }, from: "licence_file".into(), notes: e.path().display().to_string(), ..Default::default() });
    }
    None
}

pub fn licence_from_text(t: &str) -> String {
    let l = t.to_lowercase();
    let pairs: &[(&str, &str)] = &[
        ("cc0", "CC0-1.0"),
        ("creative commons zero", "CC0-1.0"),
        ("public domain", "CC0-1.0 / public domain"),
        ("attribution-noncommercial", "CC-BY-NC"),
        ("cc-by-nc", "CC-BY-NC"),
        ("attribution-sharealike", "CC-BY-SA"),
        ("cc-by-sa", "CC-BY-SA"),
        ("cc-by 4.0", "CC-BY-4.0"),
        ("cc by 4.0", "CC-BY-4.0"),
        ("creative commons attribution", "CC-BY"),
        ("cc-by", "CC-BY"),
        ("mit license", "MIT"),
        ("royalty free", "Royalty free (see file)"),
        ("royalty-free", "Royalty free (see file)"),
        ("eula", "EULA (see file)"),
    ];
    pairs.iter().find(|(k, _)| l.contains(k)).map(|(_, v)| v.to_string()).unwrap_or_default()
}

/// Read everything we can about one file.
pub fn analyze(path: &Path, root: &Root, rel: &str, size: u64, mtime: u64, lic_cache: &mut HashMap<PathBuf, Option<Licence>>) -> Option<Asset> {
    let (kind, format) = kind_of(path)?;
    let ps = path.to_string_lossy().to_string();
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let mut a = Asset { id: asset_id(&ps), path: ps, root: root.path.clone(), rel: rel.replace('\\', "/"), name, kind: kind.into(), format: format.clone(), size, mtime, tags: tags_for(rel), ..Default::default() };
    match hash_file(path, size) {
        Ok((h, sampled)) => {
            a.hash = h;
            a.hash_sampled = sampled;
        }
        Err(e) => a.note = format!("cannot read: {e}"),
    }
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    match a.kind.as_str() {
        "model" | "animation" => {
            match format.as_str() {
                "gltf" | "glb" if size <= MAX_PARSE => match gltf_stats(path) {
                    Ok(m) => a.mesh = Some(m),
                    Err(e) => a.note = e,
                },
                "obj" if size <= MAX_PARSE => {
                    if let Ok(o) = geom::parse_obj_file(path) {
                        let g = o.geometry();
                        let mut m = MeshStats { vertices: o.position_count as u64, triangles: o.triangles() as u64, meshes: o.prims.len() as u32, materials: o.materials.len().max(o.prims.len()) as u32, up_axis: "+y (assumed)".into(), ..Default::default() };
                        m.textures = o.materials.iter().flat_map(|m| m.textures.values().cloned()).collect();
                        if let Some((lo, hi)) = g.bounds() {
                            m.bounds_min = Some(lo);
                            m.bounds_max = Some(hi);
                        }
                        a.mesh = Some(m);
                        for lib in &o.mtllibs {
                            a.sidecars.push(dir.join(lib).display().to_string());
                        }
                    }
                }
                "fbx" => {
                    let mut head = vec![];
                    let _ = std::fs::File::open(path).and_then(|f| f.take(4 << 20).read_to_end(&mut head));
                    let (unit, up, sign) = fbx_settings(&head);
                    let mut m = MeshStats { up_axis: match (up, sign.unwrap_or(1)) { (Some(0), s) => if s < 0 { "-x" } else { "+x" }, (Some(2), s) => if s < 0 { "-z" } else { "+z" }, (Some(_), s) => if s < 0 { "-y" } else { "+y" }, _ => "" }.into(), ..Default::default() };
                    if let Some(u) = unit {
                        m.scale_to_m = u / 100.0;
                        m.units = match u { x if (x - 1.0).abs() < 1e-6 => "cm", x if (x - 100.0).abs() < 1e-4 => "m", x if (x - 0.1).abs() < 1e-6 => "mm", x if (x - 2.54).abs() < 1e-4 => "in", x if (x - 30.48).abs() < 1e-3 => "ft", _ => "custom" }.into();
                        m.units_reason = format!("FBX UnitScaleFactor {u}");
                    }
                    a.mesh = Some(m);
                    a.note = "FBX: geometry statistics need conversion (import_asset uses Blender)".into();
                    let fbm = dir.join(format!("{stem}.fbm"));
                    if fbm.is_dir() {
                        a.sidecars.push(fbm.display().to_string());
                    }
                }
                _ => a.note = format!("{format}: metadata only; import_asset converts it through Blender"),
            }
            if let Some(m) = a.mesh.as_mut() {
                finish_units(m, &a.tags);
                if a.kind == "model" && m.triangles == 0 && !m.clips.is_empty() && matches!(format.as_str(), "gltf" | "glb") {
                    a.kind = "animation".into();
                }
                if a.kind == "animation" && m.triangles > 0 && m.clips.is_empty() && matches!(format.as_str(), "gltf" | "glb") {
                    a.kind = "model".into();
                }
            }
        }
        "texture" => {
            let mut t = TexStats { pbr_role: pbr_role(&a.name).into(), ..Default::default() };
            if format == "dds" {
                if let Ok(f) = std::fs::File::open(path)
                    && let Ok(d) = image_dds::ddsfile::Dds::read(std::io::BufReader::new(f))
                {
                    t.width = d.get_width();
                    t.height = d.get_height();
                    t.color = format!("{:?}", d.get_dxgi_format().map(|f| format!("{f:?}")).or_else(|| d.get_d3d_format().map(|f| format!("{f:?}"))).unwrap_or_default());
                    t.color = t.color.trim_matches('"').to_string();
                }
            } else if let Ok(r) = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()) {
                use image::ImageDecoder;
                if let Ok(dec) = r.into_decoder() {
                    let (w, h) = dec.dimensions();
                    let ct = dec.color_type();
                    t.width = w;
                    t.height = h;
                    t.channels = ct.channel_count();
                    t.color = format!("{ct:?}");
                }
            }
            a.texture = Some(t);
        }
        "audio" | "music" => {
            if format == "wav"
                && let Ok(r) = hound::WavReader::open(path)
            {
                let sp = r.spec();
                let frames = r.duration();
                a.audio = Some(AudioStats { duration: frames as f32 / sp.sample_rate.max(1) as f32, rate: sp.sample_rate, channels: sp.channels });
                if a.kind == "audio" && frames as f32 / sp.sample_rate.max(1) as f32 > 90.0 {
                    a.kind = "music".into();
                }
            }
        }
        _ => {}
    }
    a.licence = detect_licence(path, Some(root), lic_cache);
    Some(a)
}

fn finish_units(m: &mut MeshStats, tags: &[String]) {
    let (Some(lo), Some(hi)) = (m.bounds_min, m.bounds_max) else {
        if m.units.is_empty() {
            m.units = "unknown".into();
        }
        return;
    };
    let ext = (0..3).map(|k| hi[k] - lo[k]).fold(0.0f32, f32::max);
    if m.units.is_empty() {
        let (s, u, why) = guess_units(ext, tags);
        m.scale_to_m = s;
        m.units = u.into();
        m.units_reason = why;
    }
    m.size_m = ((ext as f64) * m.scale_to_m) as f32;
}

/// Mesh statistics of a glTF/GLB from its JSON (buffers are not decoded: counts and bounds come
/// from the accessors, transformed through the node hierarchy).
pub fn gltf_stats(path: &Path) -> Result<MeshStats, String> {
    // (the glTF library panics on some damaged files, for example an image without a type)
    crate::robust::guard_result("reading a glTF file", || read_gltf_stats(path))
}

fn read_gltf_stats(path: &Path) -> Result<MeshStats, String> {
    let g = gltf::Gltf::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let doc = &g.document;
    crate::robust::check_gltf_nodes(doc).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut m = MeshStats { meshes: doc.meshes().count() as u32, materials: doc.materials().count() as u32, up_axis: "+y".into(), ..Default::default() };
    m.textures = doc
        .images()
        .map(|i| match i.source() {
            gltf::image::Source::Uri { uri, .. } if !uri.starts_with("data:") => geom::percent_decode(uri),
            _ => i.name().map(String::from).unwrap_or_else(|| format!("embedded_{}", i.index())),
        })
        .collect();
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    fn walk(n: gltf::Node, parent: glam::Mat4, m: &mut MeshStats, lo: &mut [f32; 3], hi: &mut [f32; 3], depth: u32) {
        if depth > 64 {
            return;
        }
        let xf = parent * glam::Mat4::from_cols_array_2d(&n.transform().matrix());
        if let Some(mesh) = n.mesh() {
            for p in mesh.primitives() {
                let Some(pos) = p.get(&gltf::Semantic::Positions) else { continue };
                m.vertices += pos.count() as u64;
                let ic = p.indices().map(|i| i.count()).unwrap_or(pos.count());
                if p.mode() == gltf::mesh::Mode::Triangles {
                    m.triangles += (ic / 3) as u64;
                }
                let bb = p.bounding_box();
                for c in 0..8 {
                    let corner = glam::Vec3::new(if c & 1 == 0 { bb.min[0] } else { bb.max[0] }, if c & 2 == 0 { bb.min[1] } else { bb.max[1] }, if c & 4 == 0 { bb.min[2] } else { bb.max[2] });
                    let w = xf.transform_point3(corner);
                    if w.is_finite() {
                        for k in 0..3 {
                            lo[k] = lo[k].min(w[k]);
                            hi[k] = hi[k].max(w[k]);
                        }
                    }
                }
            }
        }
        for c in n.children() {
            walk(c, xf, m, lo, hi, depth + 1);
        }
    }
    let roots: Vec<gltf::Node> = doc.default_scene().or_else(|| doc.scenes().next()).map(|s| s.nodes().collect()).unwrap_or_else(|| doc.nodes().collect());
    for r in roots {
        walk(r, glam::Mat4::IDENTITY, &mut m, &mut lo, &mut hi, 0);
    }
    if lo[0].is_finite() {
        m.bounds_min = Some(lo);
        m.bounds_max = Some(hi);
    }
    for s in doc.skins() {
        for j in s.joints() {
            let n = j.name().map(String::from).unwrap_or_else(|| format!("joint_{}", j.index()));
            if !m.bones.contains(&n) {
                m.bones.push(n);
            }
        }
    }
    for (i, an) in doc.animations().enumerate() {
        let dur = an.samplers().filter_map(|s| s.input().max().and_then(|v| v.as_array().and_then(|a| a.first().and_then(|x| x.as_f64())))).fold(0.0f64, f64::max);
        m.clips.push(Clip { name: an.name().map(String::from).unwrap_or_else(|| format!("clip_{i}")), duration: dur as f32 });
    }
    Ok(m)
}

// ------------------------------------------------------------------ database

#[derive(Default, Debug)]
pub struct Index {
    pub assets: Vec<Asset>,
    by_path: HashMap<String, usize>,
    by_id: HashMap<String, usize>,
    /// Bumped on every load, so caches built from an index know when to rebuild.
    pub generation: u64,
}

impl Index {
    pub fn new(assets: Vec<Asset>) -> Index {
        let mut i = Index { assets, ..Default::default() };
        i.reindex();
        i
    }
    fn reindex(&mut self) {
        self.by_path = self.assets.iter().enumerate().map(|(i, a)| (norm(&a.path), i)).collect();
        self.by_id = self.assets.iter().enumerate().map(|(i, a)| (a.id.clone(), i)).collect();
    }
    pub fn get_path(&self, p: &str) -> Option<&Asset> {
        self.by_path.get(&norm(p)).map(|&i| &self.assets[i])
    }
    pub fn get_id(&self, id: &str) -> Option<&Asset> {
        self.by_id.get(id).map(|&i| &self.assets[i])
    }
}

static CACHE: Mutex<Option<(PathBuf, u64, Arc<Index>)>> = Mutex::new(None);
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn file_stamp(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len() ^ m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)).unwrap_or(0)
}

/// The index, loaded once and reloaded when the file changes.
pub fn load(store: &Store) -> Arc<Index> {
    let path = store.index_path();
    let stamp = file_stamp(&path);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, s, idx)) = c.as_ref()
        && *p == path
        && *s == stamp
    {
        return idx.clone();
    }
    let mut assets = vec![];
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines().skip(1) {
            if let Ok(a) = serde_json::from_str::<Asset>(line) {
                assets.push(a);
            }
        }
    }
    let mut idx = Index::new(assets);
    idx.generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let idx = Arc::new(idx);
    *c = Some((path, stamp, idx.clone()));
    idx
}

pub fn save(store: &Store, assets: &[Asset]) -> Result<(), String> {
    let mut out = String::with_capacity(assets.len() * 400);
    out.push_str(&json!({"autbot_asset_index": 1, "assets": assets.len(), "updated": now()}).to_string());
    out.push('\n');
    for a in assets {
        out.push_str(&serde_json::to_string(a).unwrap_or_default());
        out.push('\n');
    }
    write_atomic(&store.index_path(), out.as_bytes())?;
    // make the next load see the new file even if size and time look equal
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ------------------------------------------------------------------ the job

#[derive(Clone, Debug, Default, Serialize)]
pub struct JobStatus {
    pub job: u64,
    pub state: String,
    pub root: String,
    pub full: bool,
    pub files_found: u64,
    pub walking: bool,
    pub processed: u64,
    pub reused: u64,
    pub analysed: u64,
    pub removed: u64,
    pub current: String,
    pub errors: Vec<String>,
    pub started: u64,
    pub finished: u64,
    pub assets: u64,
    pub embedded: u64,
    #[serde(skip)]
    pub cancel: bool,
    #[serde(skip)]
    pub dir: PathBuf,
}

static JOB: Mutex<Option<Arc<Mutex<JobStatus>>>> = Mutex::new(None);
static JOB_IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn job_status() -> Option<JobStatus> {
    JOB.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|j| j.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

const SKIP_DIRS: &[&str] = &["node_modules", "__macosx", "$recycle.bin", "system volume information", "thumbs", "target"];

/// Every file under `root` (skipping hidden and system folders).
fn walk(root: &Path, status: &Arc<Mutex<JobStatus>>, out: &mut Vec<(PathBuf, u64, u64)>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if status.lock().map(|s| s.cancel).unwrap_or(true) {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            if let Ok(mut s) = status.lock()
                && s.errors.len() < 50
            {
                s.errors.push(format!("cannot list {}", d.display()));
            }
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) && !name.ends_with(".fbm") {
                    stack.push(e.path());
                }
            } else if ft.is_file() && kind_of(&e.path()).is_some() {
                let Ok(md) = e.metadata() else { continue };
                let mt = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                out.push((e.path(), md.len(), mt));
                if let Ok(mut s) = status.lock() {
                    s.files_found += 1;
                }
            }
        }
    }
}

/// Run one index pass (in the calling thread).
pub fn run_index(store: &Store, cfg: &Config, only_root: Option<&Root>, full: bool, status: &Arc<Mutex<JobStatus>>) -> Result<(), String> {
    let old = load(store);
    let roots: Vec<Root> = match only_root {
        Some(r) => vec![r.clone()],
        None => cfg.roots.clone(),
    };
    let root_set: Vec<String> = roots.iter().map(|r| norm(&r.path)).collect();
    // keep records of roots not being indexed now (and of roots that still exist in the config)
    let configured: Vec<String> = cfg.roots.iter().map(|r| norm(&r.path)).collect();
    let mut kept: Vec<Asset> = old.assets.iter().filter(|a| !root_set.contains(&norm(&a.root)) && configured.contains(&norm(&a.root))).cloned().collect();
    let dropped_roots = old.assets.iter().filter(|a| !configured.contains(&norm(&a.root))).count() as u64;
    let mut new_assets: Vec<Asset> = vec![];
    let mut lic_cache = HashMap::new();
    let mut fresh_ids: Vec<String> = vec![];
    for root in &roots {
        let rp = PathBuf::from(&root.path);
        let mut files = vec![];
        if let Ok(mut s) = status.lock() {
            s.walking = true;
        }
        walk(&rp, status, &mut files);
        if let Ok(mut s) = status.lock() {
            s.walking = false;
        }
        files.sort();
        for (i, (path, size, mtime)) in files.iter().enumerate() {
            if status.lock().map(|s| s.cancel).unwrap_or(true) {
                break;
            }
            let ps = path.to_string_lossy().to_string();
            let prev = old.get_path(&ps);
            let rec = match prev {
                Some(a) if !full && a.size == *size && a.mtime == *mtime => {
                    if let Ok(mut s) = status.lock() {
                        s.reused += 1;
                    }
                    let mut a = a.clone();
                    a.root = root.path.clone();
                    Some(a)
                }
                _ => {
                    if let Ok(mut s) = status.lock() {
                        s.current = ps.clone();
                    }
                    let rel = path.strip_prefix(&rp).map(|r| r.to_string_lossy().to_string()).unwrap_or_else(|_| ps.clone());
                    let a = analyze(path, root, &rel, *size, *mtime, &mut lic_cache);
                    if let Ok(mut s) = status.lock() {
                        s.analysed += 1;
                        if let Some(a) = &a
                            && !a.note.is_empty()
                            && a.note.starts_with("cannot")
                            && s.errors.len() < 50
                        {
                            s.errors.push(format!("{}: {}", a.path, a.note));
                        }
                    }
                    if let Some(a) = &a {
                        fresh_ids.push(a.id.clone());
                    }
                    a
                }
            };
            if let Some(a) = rec {
                new_assets.push(a);
            }
            if let Ok(mut s) = status.lock() {
                s.processed += 1;
            }
            // checkpoint big first runs so an interrupted index resumes where it stopped
            if i > 0 && i % 2000 == 0 {
                let mut all = kept.clone();
                all.extend(new_assets.iter().cloned());
                save(store, &all)?;
            }
        }
    }
    let cancelled = status.lock().map(|s| s.cancel).unwrap_or(false);
    if cancelled {
        // keep old records of files not reached
        let have: std::collections::HashSet<String> = new_assets.iter().map(|a| norm(&a.path)).collect();
        kept.extend(old.assets.iter().filter(|a| root_set.contains(&norm(&a.root)) && !have.contains(&norm(&a.path))).cloned());
    }
    let have_now: std::collections::HashSet<String> = new_assets.iter().map(|a| norm(&a.path)).collect();
    let gone = old.assets.iter().filter(|a| root_set.contains(&norm(&a.root)) && !have_now.contains(&norm(&a.path))).count() as u64;
    kept.extend(new_assets);
    kept.sort_by(|a, b| a.path.cmp(&b.path));
    save(store, &kept)?;
    if let Ok(mut s) = status.lock() {
        s.removed = if cancelled { 0 } else { gone } + dropped_roots;
        s.assets = kept.len() as u64;
    }
    if !cfg.embeddings_url.is_empty() && !cancelled {
        match super::search::update_embeddings(store, cfg, &kept, &fresh_ids) {
            Ok(n) => {
                if let Ok(mut s) = status.lock() {
                    s.embedded = n as u64;
                }
            }
            Err(e) => {
                if let Ok(mut s) = status.lock() {
                    s.errors.push(format!("embeddings: {e}"));
                }
            }
        }
    }
    Ok(())
}

pub fn index_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let status_only = p["status"].as_bool().unwrap_or(false);
    if p["cancel"].as_bool().unwrap_or(false) {
        if let Some(j) = JOB.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            j.lock().unwrap_or_else(|e| e.into_inner()).cancel = true;
        }
        return Ok(json!(job_status()));
    }
    if status_only {
        return Ok(job_status().map(|s| json!(s)).unwrap_or_else(|| json!({"state": "idle", "assets": load(store).assets.len()})));
    }
    if let Some(s) = job_status()
        && s.state == "running"
        && s.dir == store.dir
    {
        let mut v = json!(s);
        v["note"] = json!("an index job is already running; this is its progress");
        return Ok(v);
    }
    let cfg = store.config();
    if cfg.roots.is_empty() {
        return Err("no asset roots yet: add one with asset_roots {add: \"D:/Assets\"}".into());
    }
    let only = match p["root"].as_str() {
        Some(r) => Some(cfg.roots.iter().find(|x| x.name == r || norm(&x.path) == norm(r)).cloned().ok_or_else(|| format!("root '{r}' is not configured (see asset_roots)"))?),
        None => None,
    };
    let full = p["full"].as_bool().unwrap_or(false);
    let id = JOB_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let st = Arc::new(Mutex::new(JobStatus { job: id, state: "running".into(), root: only.as_ref().map(|r| r.path.clone()).unwrap_or_else(|| "all".into()), full, started: now(), dir: store.dir.clone(), ..Default::default() }));
    let finish = |st: &Arc<Mutex<JobStatus>>, r: Result<(), String>| {
        let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
        s.finished = now();
        s.current.clear();
        s.state = match r {
            Ok(()) if s.cancel => "cancelled".into(),
            Ok(()) => "done".into(),
            Err(e) => {
                s.errors.push(e);
                "failed".into()
            }
        };
    };
    if p["wait"].as_bool().unwrap_or(false) {
        // runs here, so it does not replace the background job's status
        let r = run_index(store, &cfg, only.as_ref(), full, &st);
        finish(&st, r);
        let s = st.lock().unwrap_or_else(|e| e.into_inner()).clone();
        return Ok(json!(s));
    }
    *JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(st.clone());
    let store2 = store.clone();
    let st2 = st.clone();
    std::thread::Builder::new()
        .name("asset-index".into())
        .spawn(move || {
            // (whatever happens the job ends: a job left "running" would refuse every later one)
            let r = crate::robust::guard_result("the asset index", || run_index(&store2, &cfg, only.as_ref(), full, &st2));
            finish(&st2, r);
        })
        .map_err(|e| format!("cannot start the index thread: {e}"))?;
    Ok(json!(job_status()))
}

/// Licence records set by hand (`asset_license set`), keyed by normalised path.
pub fn licence_records(store: &Store) -> HashMap<String, Licence> {
    std::fs::read_to_string(store.licences_path()).ok().and_then(|s| serde_json::from_str::<HashMap<String, Licence>>(&s).ok()).unwrap_or_default()
}

/// The licence that applies to `path`: a record for it or a parent folder, else what the index found.
pub fn effective_licence(store: &Store, path: &str, indexed: Option<&Licence>) -> Option<Licence> {
    let recs = licence_records(store);
    let mut p = norm(path);
    loop {
        if let Some(l) = recs.get(&p) {
            let mut l = l.clone();
            l.from = "record".into();
            return Some(l);
        }
        match p.rfind('/') {
            Some(i) if i > 0 => p.truncate(i),
            _ => break,
        }
    }
    indexed.cloned()
}

pub fn info_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let idx = load(store);
    if p.get("path").is_none() && p.get("id").is_none() {
        let mut kinds: HashMap<&str, u64> = HashMap::new();
        let mut bytes = 0u64;
        for a in &idx.assets {
            *kinds.entry(a.kind.as_str()).or_default() += 1;
            bytes += a.size;
        }
        let cfg = store.config();
        return Ok(json!({
            "assets": idx.assets.len(),
            "bytes": bytes,
            "kinds": kinds,
            "roots": cfg.roots,
            "index": store.index_path().display().to_string(),
            "job": job_status(),
            "embeddings": !cfg.embeddings_url.is_empty(),
        }));
    }
    let path = super::resolve(store, p)?;
    let ps = path.to_string_lossy().to_string();
    let indexed = idx.get_path(&ps).cloned();
    let cfg = store.config();
    // read it fresh: the file may have changed since the last index
    let fresh = match std::fs::metadata(&path) {
        Ok(md) if md.is_file() => {
            let mt = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            match &indexed {
                Some(a) if a.size == md.len() && a.mtime == mt => Some(a.clone()),
                _ => {
                    let root = cfg.root_of(&ps).cloned().unwrap_or_else(|| Root { path: path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(), ..Default::default() });
                    let rel = ps.get(root.path.len()..).unwrap_or(&ps).trim_start_matches(['/', '\\']).to_string();
                    analyze(&path, &root, &rel, md.len(), mt, &mut HashMap::new())
                }
            }
        }
        Ok(_) => return Err(format!("{ps} is a folder")),
        Err(e) => return Err(format!("cannot open {ps}: {e}")),
    };
    let Some(asset) = fresh else {
        return Err(format!("{ps} is not an asset type the manager knows (models, textures, audio, materials, prefabs)"));
    };
    let licence = effective_licence(store, &ps, asset.licence.as_ref());
    let sidecar_path = geom::with_suffix(&path, "", "asset.json");
    let sidecar = std::fs::read_to_string(&sidecar_path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let thumb = super::thumbs::cached_path(store, &path, 256).filter(|t| t.exists()).map(|t| t.display().to_string());
    Ok(json!({"asset": asset, "indexed": indexed.is_some(), "licence": licence, "sidecar": sidecar, "thumbnail": thumb}))
}

// ------------------------------------------------------------------ duplicates

/// Name with copy and version suffixes removed: "Crate_02 (1)" -> "crate".
pub fn base_name(n: &str) -> String {
    let w: Vec<String> = words(n).into_iter().filter(|w| !w.chars().all(|c| c.is_ascii_digit()) && w != "copy" && !(w.starts_with('v') && w.len() <= 3 && w[1..].chars().all(|c| c.is_ascii_digit())) && w != "final" && w != "new" && w != "old").collect();
    w.join("_")
}

pub fn find_duplicates(assets: &[&Asset], limit: usize) -> Value {
    let mut by_hash: HashMap<(u64, &str), Vec<&Asset>> = HashMap::new();
    for a in assets.iter().filter(|a| !a.hash.is_empty()) {
        by_hash.entry((a.size, a.hash.as_str())).or_default().push(a);
    }
    let mut exact: Vec<(u64, Value)> = by_hash
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|((size, hash), v)| {
            let wasted = size * (v.len() as u64 - 1);
            (wasted, json!({"hash": hash, "size": size, "bytes_wasted": wasted, "files": v.iter().map(|a| &a.path).collect::<Vec<_>>()}))
        })
        .collect();
    exact.sort_by_key(|e| std::cmp::Reverse(e.0));
    let wasted: u64 = exact.iter().map(|e| e.0).sum();
    // near: same geometry (counts and rounded bounds)
    let mut by_geo: HashMap<(u64, u64, [i64; 3]), Vec<&Asset>> = HashMap::new();
    let mut by_name: HashMap<(String, &str), Vec<&Asset>> = HashMap::new();
    for a in assets {
        if let Some(m) = &a.mesh
            && m.triangles > 0
            && let (Some(lo), Some(hi)) = (m.bounds_min, m.bounds_max)
        {
            let ext = [0, 1, 2].map(|k| ((hi[k] - lo[k]) as f64 * m.scale_to_m * 50.0).round() as i64);
            by_geo.entry((m.vertices, m.triangles, ext)).or_default().push(a);
        }
        let b = base_name(&a.name);
        if !b.is_empty() {
            by_name.entry((b, a.kind.as_str())).or_default().push(a);
        }
    }
    let mut near: Vec<Value> = vec![];
    let mut seen: std::collections::HashSet<Vec<String>> = std::collections::HashSet::new();
    let mut push = |reason: String, v: Vec<&Asset>, near: &mut Vec<Value>| {
        // groups that are only exact copies are already listed
        let distinct: std::collections::HashSet<&str> = v.iter().map(|a| a.hash.as_str()).collect();
        if distinct.len() < 2 {
            return;
        }
        let mut key: Vec<String> = v.iter().map(|a| a.path.clone()).collect();
        key.sort();
        if seen.insert(key.clone()) {
            near.push(json!({"reason": reason, "files": key}));
        }
    };
    for ((verts, tris, _), v) in by_geo.into_iter().filter(|(_, v)| v.len() > 1) {
        push(format!("same geometry: {verts} vertices, {tris} triangles, same size"), v, &mut near);
    }
    for ((name, kind), v) in by_name.into_iter().filter(|(_, v)| v.len() > 1) {
        // similar file size (within 10%) or same texture resolution
        let mut groups: Vec<Vec<&Asset>> = vec![];
        for a in v {
            match groups.iter_mut().find(|g| {
                let b = g[0];
                let close = (a.size as f64 - b.size as f64).abs() <= 0.1 * a.size.max(b.size) as f64;
                let same_tex = matches!((&a.texture, &b.texture), (Some(x), Some(y)) if x.width == y.width && x.height == y.height);
                close || same_tex
            }) {
                Some(g) => g.push(a),
                None => groups.push(vec![a]),
            }
        }
        for g in groups.into_iter().filter(|g| g.len() > 1) {
            push(format!("same name '{name}' ({kind}) with copy/version suffixes and similar size"), g, &mut near);
        }
    }
    near.truncate(limit);
    let exact: Vec<Value> = exact.into_iter().take(limit).map(|e| e.1).collect();
    json!({"exact": exact, "near": near, "wasted_bytes": wasted})
}

pub fn duplicates_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let idx = load(store);
    if idx.assets.is_empty() {
        return Err("the asset index is empty: run index_assets first".into());
    }
    let cfg = store.config();
    let root = p["root"].as_str().map(|r| cfg.roots.iter().find(|x| x.name == r).map(|x| norm(&x.path)).unwrap_or_else(|| norm(r)));
    let kind = p["kind"].as_str();
    let list: Vec<&Asset> = idx.assets.iter().filter(|a| root.as_ref().is_none_or(|r| norm(&a.root) == *r) && kind.is_none_or(|k| a.kind == k)).collect();
    let mut v = find_duplicates(&list, p["limit"].as_u64().unwrap_or(100) as usize);
    v["checked"] = json!(list.len());
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::super::geom::fixtures::*;
    use super::*;

    pub fn library(name: &str) -> (Store, PathBuf) {
        let d = tmpdir(name);
        let lib = d.join("lib");
        std::fs::create_dir_all(lib.join("Stores/Convenience")).unwrap();
        std::fs::create_dir_all(lib.join("Vehicles/1950s")).unwrap();
        std::fs::create_dir_all(lib.join("Textures")).unwrap();
        std::fs::create_dir_all(lib.join("Kenney/props")).unwrap();
        write_mesh(&lib.join("Stores/Convenience/weathered_gas_station_shop.glb"), &cube(12.0));
        write_mesh(&lib.join("Stores/Convenience/RefrigeratedDisplayCase.glb"), &cube(2.0));
        write_mesh(&lib.join("Vehicles/1950s/sedan_classic.glb"), &sphere(2.0, 12));
        write_mesh(&lib.join("Kenney/props/barrel.glb"), &cube(1.0));
        write_mesh(&lib.join("Kenney/props/barrel_copy.glb"), &cube(1.0));
        // centimetre chair
        write_mesh(&lib.join("Kenney/props/chair_cm.glb"), &cube(90.0));
        image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 100, 50, 255])).save(lib.join("Textures/brick_wall_Normal.png")).unwrap();
        let st = Store { dir: d.join("assets") };
        super::super::roots_tool(&st, &json!({"add": lib.to_str().unwrap(), "name": "lib"})).unwrap();
        (st, lib)
    }

    #[test]
    fn index_incremental_and_duplicates() {
        let (st, lib) = library("index");
        let r = index_tool(&st, &json!({"wait": true})).unwrap();
        assert_eq!(r["state"], "done", "{r}");
        assert_eq!(r["analysed"], 7);
        let idx = load(&st);
        assert_eq!(idx.assets.len(), 7);
        let shop = idx.assets.iter().find(|a| a.name.contains("gas_station")).unwrap();
        assert_eq!(shop.kind, "model");
        assert_eq!(shop.mesh.as_ref().unwrap().triangles, 12);
        assert!(shop.tags.contains(&"weathered".to_string()) && shop.tags.contains(&"convenience".to_string()), "{:?}", shop.tags);
        let chair = idx.assets.iter().find(|a| a.name == "chair_cm").unwrap();
        assert_eq!(chair.mesh.as_ref().unwrap().units, "cm");
        assert!((chair.mesh.as_ref().unwrap().size_m - 0.9).abs() < 1e-3);
        assert_eq!(chair.licence.as_ref().unwrap().licence, "CC0-1.0");
        let tex = idx.assets.iter().find(|a| a.kind == "texture").unwrap();
        assert_eq!(tex.texture.as_ref().unwrap().pbr_role, "normal");
        assert_eq!(tex.texture.as_ref().unwrap().width, 8);

        // second run reuses everything; a changed file is re-read; a deleted one is dropped
        let r = index_tool(&st, &json!({"wait": true})).unwrap();
        assert_eq!(r["analysed"], 0);
        assert_eq!(r["reused"], 7);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        write_mesh(&lib.join("Kenney/props/barrel.glb"), &sphere(1.0, 6));
        std::fs::remove_file(lib.join("Textures/brick_wall_Normal.png")).unwrap();
        let r = index_tool(&st, &json!({"wait": true})).unwrap();
        assert_eq!(r["analysed"], 1, "{r}");
        assert_eq!(r["removed"], 1);
        assert_eq!(load(&st).assets.len(), 6);

        // duplicates: restore the exact copy
        write_mesh(&lib.join("Kenney/props/barrel.glb"), &cube(1.0));
        write_mesh(&lib.join("Kenney/props/barrel_v2.glb"), &cube(1.02));
        index_tool(&st, &json!({"wait": true})).unwrap();
        let d = duplicates_tool(&st, &json!({})).unwrap();
        let exact = d["exact"].as_array().unwrap();
        assert_eq!(exact.len(), 1, "{d}");
        assert_eq!(exact[0]["files"].as_array().unwrap().len(), 2);
        let near = d["near"].as_array().unwrap();
        assert!(near.iter().any(|n| n["files"].as_array().unwrap().iter().any(|f| f.as_str().unwrap().contains("barrel_v2"))), "{d}");

        let info = info_tool(&st, &json!({})).unwrap();
        assert_eq!(info["assets"], 7);
        let one = info_tool(&st, &json!({"path": lib.join("Vehicles/1950s/sedan_classic.glb").to_str().unwrap()})).unwrap();
        assert_eq!(one["asset"]["kind"], "model");
        assert_eq!(one["indexed"], true);
    }

    #[test]
    fn background_job_reports_progress() {
        let (st, _) = library("job");
        let r = index_tool(&st, &json!({})).unwrap();
        // the tool returns at once with the job's status; a small library on a fast runner can already be done
        assert!(r["state"] == "running" || r["state"] == "done", "{r}");
        for _ in 0..200 {
            if job_status().is_some_and(|s| s.state != "running") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        // another test may have started a job in between; just check ours finished cleanly
        let s = job_status().unwrap();
        assert_ne!(s.state, "running");
    }

    #[test]
    fn metadata_helpers() {
        assert_eq!(pbr_role("Brick_BaseColor"), "albedo");
        assert_eq!(pbr_role("rock_02_nor_gl_4k"), "normal");
        assert_eq!(pbr_role("metal_plate_ORM"), "orm");
        assert_eq!(pbr_role("wood_Roughness.png"), "roughness");
        assert_eq!(pbr_role("crate_ao"), "ao");
        assert_eq!(pbr_role("logo"), "");
        assert_eq!(words("RefrigeratedDisplayCase_02"), vec!["refrigerated", "display", "case", "02"]);
        assert_eq!(words("car1950s"), vec!["car", "1950s"]);
        assert!(tags_for("Vehicles/1950s/sedan_v2_final.glb").contains(&"1950s".to_string()));
        assert!(!tags_for("Vehicles/1950s/sedan_v2_final.glb").contains(&"v2".to_string()));
        assert_eq!(base_name("Crate_02 (1)"), "crate");
        assert_eq!(guess_units(1.8, &[]).1, "m");
        assert_eq!(guess_units(180.0, &[]).1, "cm");
        assert_eq!(guess_units(180.0, &["building".into()]).1, "m");
        assert_eq!(guess_units(1_800_000.0, &[]).1, "mm");
        assert_eq!(guess_units(90.0, &["chair".into()]).1, "cm");
        assert_eq!(guess_units(90.0, &[]).1, "m");
        // FBX unit scale, ASCII and binary forms
        let ascii = b"; FBX 7.4.0 project file\nGlobalSettings:  {\n P: \"UpAxis\", \"int\", \"Integer\", \"\",2\n P: \"UpAxisSign\", \"int\", \"Integer\", \"\",1\n P: \"UnitScaleFactor\", \"double\", \"Number\", \"\",2.54\n}\n";
        assert_eq!(fbx_settings(ascii), (Some(2.54), Some(2), Some(1)));
        let mut bin = b"Kaydara FBX Binary  \0".to_vec();
        bin.extend_from_slice(b"xxUnitScaleFactor");
        for s in ["double", "Number", ""] {
            bin.push(b'S');
            bin.extend_from_slice(&(s.len() as u32).to_le_bytes());
            bin.extend_from_slice(s.as_bytes());
        }
        bin.push(b'D');
        bin.extend_from_slice(&100.0f64.to_le_bytes());
        assert_eq!(fbx_settings(&bin).0, Some(100.0));
        assert_eq!(licence_from_text("This asset pack is released under Creative Commons Zero (CC0)"), "CC0-1.0");
    }

    #[test]
    fn gltf_stats_bones_and_clips() {
        let d = tmpdir("skin");
        let p = d.join("hero_anim.glb");
        write_skinned(&p, &[("Hips", -1), ("Spine", 0), ("Head", 1)], 1.5);
        let m = gltf_stats(&p).unwrap();
        assert_eq!(m.bones, vec!["Hips", "Spine", "Head"]);
        assert_eq!(m.clips.len(), 1);
        assert!((m.clips[0].duration - 1.5).abs() < 1e-5);
        assert_eq!(m.triangles, 12);
        // big file hashing samples
        let big = d.join("big.bin");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(SAMPLE_HASH_OVER + 10).unwrap();
        let (h, sampled) = hash_file(&big, SAMPLE_HASH_OVER + 10).unwrap();
        assert!(sampled && h.len() == 16);
    }
}
