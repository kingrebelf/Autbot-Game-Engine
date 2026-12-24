//! Autbot Asset Manager: index a person's asset library (local folders, mapped drives, UNC
//! shares), search it by meaning, find duplicates, and import assets into the project with
//! fixed units and up-axis, LODs, collision, thumbnails and licence records.
//!
//! Nothing here changes the world: every tool reads or writes files only.
//!
//! Files (all under the project's `assets/` folder, see [`Store`]):
//! - `asset_roots.json`  the configured roots and settings (embeddings URL, Blender path)
//! - `index.jsonl`       one JSON record per asset (header line first)
//! - `index.emb`         optional embedding vectors
//! - `licences.json`     licence/origin records set with `asset_license`
//! - `thumbs/`           cached thumbnails
//! - `imported/<name>/`  imported assets with their `.asset.json` sidecars

pub mod collision;
pub mod geom;
pub mod import;
pub mod index;
pub mod lod;
pub mod search;
pub mod skeleton;
pub mod thumbs;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Where the asset manager keeps its files.
#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    /// The project's `assets/` folder (or `AUTBOT_ASSETS_DIR`).
    pub fn project() -> Store {
        Store { dir: std::env::var_os("AUTBOT_ASSETS_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("assets")) }
    }
    pub fn config_path(&self) -> PathBuf {
        self.dir.join("asset_roots.json")
    }
    pub fn index_path(&self) -> PathBuf {
        self.dir.join("index.jsonl")
    }
    pub fn emb_path(&self) -> PathBuf {
        self.dir.join("index.emb")
    }
    pub fn licences_path(&self) -> PathBuf {
        self.dir.join("licences.json")
    }
    pub fn thumbs_dir(&self) -> PathBuf {
        self.dir.join("thumbs")
    }
    pub fn imported_dir(&self) -> PathBuf {
        self.dir.join("imported")
    }

    pub fn config(&self) -> Config {
        std::fs::read_to_string(self.config_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save_config(&self, c: &Config) -> Result<(), String> {
        write_atomic(&self.config_path(), serde_json::to_string_pretty(c).unwrap_or_default().as_bytes())
    }
}

/// One library root.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Root {
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Licence that applies to everything under the root unless a file says otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub roots: Vec<Root>,
    /// OpenAI-compatible embeddings endpoint, e.g. http://max-ai:8080/v1/embeddings. Empty = off.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub embeddings_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub embeddings_model: String,
    /// Blender executable for FBX/USD/.blend conversion. Empty = look on PATH.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub blender: String,
}

impl Config {
    /// The configured root that contains `path`, if any (case-insensitive, either slash).
    pub fn root_of(&self, path: &str) -> Option<&Root> {
        let p = norm(path);
        self.roots.iter().filter(|r| {
            let r = norm(&r.path);
            let r = r.trim_end_matches('/');
            p == r || p.starts_with(&format!("{r}/"))
        }).max_by_key(|r| r.path.len())
    }
}

/// Lowercase path with forward slashes, for comparisons.
pub fn norm(p: &str) -> String {
    p.trim().replace('\\', "/").to_lowercase()
}

pub fn is_network(p: &str) -> bool {
    crate::robust::is_network_path(p)
}

/// Check a path to read from. Network paths (UNC shares) are allowed only inside a root the person
/// configured with `asset_roots`; everything else follows the engine's usual path rules.
pub fn read_path(store: &Store, path: &str) -> Result<PathBuf, String> {
    let t = path.trim();
    if is_network(t) {
        if t.contains('\0') {
            return Err("path contains a NUL character".into());
        }
        if store.config().root_of(t).is_some() {
            return Ok(PathBuf::from(t));
        }
        return Err(format!("network path {t} is not inside a configured asset root (add the share with asset_roots {{add}})"));
    }
    crate::agent::check_path(t, None)
}

/// Check a path to write to: local only.
pub fn write_path(path: &str) -> Result<PathBuf, String> {
    crate::agent::check_path(path, None)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::robust::write_atomic(path, bytes)
}

/// Resolve `path` or `id` (an index id or a path) to a file path, checking it.
pub fn resolve(store: &Store, p: &Value) -> Result<PathBuf, String> {
    let s = p.get("path").and_then(|v| v.as_str()).or_else(|| p.get("id").and_then(|v| v.as_str())).ok_or("pass path or id")?;
    if p.get("path").is_none() || (s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit()) && !Path::new(s).exists()) {
        let idx = index::load(store);
        if let Some(a) = idx.get_id(s) {
            return read_path(store, &a.path);
        }
        if p.get("path").is_none() {
            return Err(format!("no indexed asset with id {s}"));
        }
    }
    read_path(store, s)
}

// ------------------------------------------------------------------ roots tool

pub fn roots_tool(store: &Store, p: &Value) -> Result<Value, String> {
    let mut c = store.config();
    let mut changed = false;
    if let Some(add) = p.get("add").and_then(|v| v.as_str()) {
        let add = add.trim();
        if add.is_empty() || add.contains('\0') {
            return Err("add: path is empty".into());
        }
        if !is_network(add) && !Path::new(add).is_dir() {
            return Err(format!("add: {add} is not a folder on this machine (mapped drives and \\\\server\\share paths are fine)"));
        }
        let root = Root {
            path: add.to_string(),
            name: p.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            licence: p.get("licence").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            origin: p.get("origin").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        };
        c.roots.retain(|r| norm(&r.path) != norm(add));
        c.roots.push(root);
        changed = true;
    }
    if let Some(rm) = p.get("remove").and_then(|v| v.as_str()) {
        let before = c.roots.len();
        c.roots.retain(|r| norm(&r.path) != norm(rm) && r.name != rm);
        if c.roots.len() == before {
            return Err(format!("remove: no root {rm}"));
        }
        changed = true;
    }
    for (k, field) in [("embeddings_url", 0), ("embeddings_model", 1), ("blender", 2)] {
        if let Some(v) = p.get(k).and_then(|v| v.as_str()) {
            let v = v.trim().to_string();
            if field == 0 && !v.is_empty() && !v.starts_with("http://") {
                return Err("embeddings_url must be an http:// URL of an OpenAI-compatible /v1/embeddings endpoint (or \"\" for off)".into());
            }
            match field {
                0 => c.embeddings_url = v,
                1 => c.embeddings_model = v,
                _ => {
                    // (a tool call must not name just any program for the importer to run)
                    let stem = Path::new(&v).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                    if !v.is_empty() && (is_network(&v) || !stem.starts_with("blender")) {
                        return Err("blender must be the path of a Blender executable on this computer".into());
                    }
                    c.blender = v
                }
            }
            changed = true;
        }
    }
    if changed {
        store.save_config(&c)?;
    }
    let idx = index::load(store);
    let roots: Vec<Value> = c
        .roots
        .iter()
        .map(|r| {
            let n = idx.assets.iter().filter(|a| norm(&a.root) == norm(&r.path)).count();
            json!({"path": r.path, "name": r.name, "licence": r.licence, "origin": r.origin, "reachable": Path::new(&r.path).is_dir(), "indexed": n})
        })
        .collect();
    Ok(json!({
        "roots": roots,
        "embeddings_url": c.embeddings_url,
        "embeddings_model": c.embeddings_model,
        "blender": import::find_blender(&c).map(|b| b.display().to_string()),
        "config": store.config_path().display().to_string(),
        "changed": changed,
    }))
}

// ------------------------------------------------------------------ tools

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, obj, string, Tool};
    const KINDS: &[&str] = &["model", "texture", "material", "animation", "audio", "music", "prefab"];
    vec![
        Tool::new("asset_roots", "assets", "List, add or remove the folders of the asset library (local folders, mapped drives such as Z:\\Assets, or UNC shares such as \\\\server\\share\\assets; network roots are allowed because you configure them). Also sets the optional embeddings endpoint and the Blender path. Stored in assets/asset_roots.json. Changes no world state.")
            .param(string("add", "Folder to add as a root."))
            .param(string("remove", "Root path or name to remove."))
            .param(string("name", "With add: a short name for the root."))
            .param(string("licence", "With add: licence for everything under the root unless a file says otherwise (e.g. CC0, 'Synty EULA')."))
            .param(string("origin", "With add: where the assets came from (store, author, marketplace)."))
            .param(string("embeddings_url", "OpenAI-compatible embeddings endpoint, e.g. http://max-ai:8080/v1/embeddings (llama-server). \"\" turns it off (the default)."))
            .param(string("embeddings_model", "Model name sent to the embeddings endpoint."))
            .param(string("blender", "Path to the Blender executable used to convert FBX, USD and .blend files. Default: found on PATH."))
            .returns("{roots: [{path, name, licence, origin, reachable, indexed}], embeddings_url, blender}")
            .run(|_, p| roots_tool(&Store::project(), p)),
        Tool::new("index_assets", "assets", "Index the asset library in a background thread (frames keep running): kind, format, size, content hash, mesh stats (vertices, triangles, materials, bounds, units, up axis, bones, clips), texture stats (resolution, channels, PBR role), audio stats, tags and licence. Incremental: unchanged files (same size and modified time) are kept. Returns a job id at once; asset_info {} or index_assets {status: true} shows progress.")
            .param(string("root", "Only this root (path or name). Default: every root."))
            .param(boolean("full", "Re-read every file, not only new and changed ones."))
            .param(boolean("wait", "Run to the end before replying (for scripts and small libraries)."))
            .param(boolean("status", "Only report the current job's progress."))
            .param(boolean("cancel", "Stop the running job (what it finished is kept)."))
            .returns("{job, state, files_found, processed, reused, analysed, removed, errors, assets}")
            .run(|_, p| index::index_tool(&Store::project(), p)),
        Tool::new("search_assets", "assets", "Search the asset index by meaning, offline: words in names, folders and tags with stemming and a built-in concept table (store = shop = market, fridge = refrigerator = cooler, car = vehicle = sedan, era and condition words), BM25 ranking, plus optional embeddings. A query with commas or 'and' is split into groups that share their style words ('weathered American convenience stores, refrigerated displays and period vehicles'). like: path finds similar assets. Each result says why it matched.")
            .param(string("query", "What to find, in words."))
            .param(string("like", "Path or id of an asset: find similar ones instead."))
            .param(string("kind", "Only this kind.").choices(KINDS))
            .param(int("limit", "Results to return (default 20, per group for split queries).").range(1.0, 500.0))
            .param(obj("filters", "{min_tris, max_tris, has_skeleton, has_animation, licence, origin, format, root, pbr_role, min_size, max_size (largest dimension in metres)}."))
            .returns("{results: [{id, path, name, kind, score, why, ...}], groups?: [{clause, results}]}")
            .run(|_, p| search::search_tool(&Store::project(), p)),
        Tool::new("asset_info", "assets", "Everything known about one asset (index record, licence, import sidecar, cached thumbnail), read fresh from the file. Without path or id: the index summary (assets per kind, roots) and the progress of a running index job.")
            .param(string("path", "Asset file path."))
            .param(string("id", "Asset id from search_assets."))
            .returns("{asset, licence, sidecar?, thumbnail?} or {assets, kinds, roots, job}")
            .run(|_, p| index::info_tool(&Store::project(), p)),
        Tool::new("import_asset", "assets", "Copy or convert an asset into the project (assets/imported/<name>/): glTF/GLB are copied (with their buffers and images), OBJ is converted to GLB, FBX/USD/.blend/DAE are converted through Blender when it is installed. Fixes units to metres (from metadata, or from the size: a 180 m chair is in centimetres) and the up axis to +Y, writes a neutral PBR material description and an .asset.json sidecar (source, licence, scale, LODs, collision). Returns a mesh path that spawn_entity accepts.")
            .param(string("path", "Source file (inside a root or local).").req())
            .param(string("dest", "Destination folder (default assets/imported/<name>)."))
            .param(string("name", "Name of the imported asset (default: the file name)."))
            .param(num("scale", "Scale to metres, e.g. 0.01 for centimetres. Default: detected.").range(1e-6, 1e6))
            .param(string("units", "Source units instead of a scale. auto (default) detects them.").choices(&["auto", "m", "cm", "mm", "in", "ft"]))
            .param(string("up_axis", "Source up axis. Default: detected (glTF is +Y).").choices(&["y", "z", "-y", "-z", "x", "-x"]))
            .param(obj("generate", "{lods: true|[ratios], collision: box|convex|convex_decomp|trimesh, thumbnail: true|size}."))
            .param(boolean("compress_textures", "Also write BC7 (colour) / BC5 (normal maps) DDS files with mipmaps next to the textures."))
            .param(boolean("overwrite", "Replace an earlier import of the same name."))
            .returns("{mesh, dir, sidecar, scale, up_axis, materials, lods?, collision?, thumbnail?}")
            .run(|_, p| import::import_tool(&Store::project(), p)),
        Tool::new("generate_lods", "assets", "Make levels of detail for a glTF/GLB/OBJ mesh with meshoptimizer: one GLB per level (<name>_lod1.glb ...) with triangle counts, error and the screen size (fraction of screen height) below which to switch.")
            .param(string("path", "Mesh file.").req())
            .param(int("levels", "Number of reduced levels (default 3).").range(1.0, 8.0))
            .param(arr("ratios", "Triangle ratios per level, e.g. [0.5, 0.25, 0.1]. Overrides levels."))
            .param(string("out", "Output folder (default: next to the mesh)."))
            .returns("{lods: [{level, path, triangles, ratio, error, screen_size}]}")
            .run(|_, p| lod::lod_tool(&Store::project(), p)),
        Tool::new("generate_collision", "assets", "Make a collision shape for a mesh: box (bounds), convex (one hull), convex_decomp (V-HACD, several hulls for concave things) or trimesh (welded triangles, for static scenery). Written as <name>.collision.json.")
            .param(string("path", "Mesh file.").req())
            .param(string("kind", "Shape kind (default convex).").choices(&["box", "convex", "convex_decomp", "trimesh"]))
            .param(int("max_hulls", "convex_decomp: most hulls (default 16).").range(1.0, 256.0))
            .param(int("resolution", "convex_decomp: voxel resolution (default 64).").range(16.0, 256.0))
            .param(string("out", "Output .json path (default next to the mesh)."))
            .returns("{kind, path, hulls|half_extents|triangles, ...}")
            .run(|_, p| collision::collision_tool(&Store::project(), p)),
        Tool::new("asset_thumbnail", "assets", "A PNG preview of a model (software-rendered 3/4 view with vertex and base colours) or a texture, cached in assets/thumbs/. Returned as an image over MCP.")
            .param(string("path", "Asset file (model or image).").req())
            .param(int("size", "Square size in pixels (default 256).").range(32.0, 1024.0))
            .param(boolean("refresh", "Render again even if cached."))
            .returns("{path, cached, width, height}")
            .images()
            .run(|_, p| thumbs::thumb_tool(&Store::project(), p)),
        Tool::new("find_duplicates", "assets", "Find duplicate assets in the index: exact (same content hash and size) and near (same geometry counts and bounds, or the same name with a copy/version suffix and similar size).")
            .param(string("root", "Only this root (path or name)."))
            .param(string("kind", "Only this kind.").choices(KINDS))
            .param(int("limit", "Most groups to return (default 100).").range(1.0, 10000.0))
            .returns("{exact: [{hash, files, bytes_wasted}], near: [{reason, files}], wasted_bytes}")
            .run(|_, p| index::duplicates_tool(&Store::project(), p)),
        Tool::new("asset_license", "assets", "Read or record where an asset came from and its licence. Reads licence files beside the asset, the root's licence and known stores (Kenney, Quaternius, Poly Haven, ambientCG: CC0; Mixamo; Synty; Megascans...). set writes a record to assets/licences.json (the library itself is never written).")
            .param(string("path", "Asset file (or a folder: applies to everything under it).").req())
            .param(obj("set", "{licence, origin, author, source (URL), notes, confirmed} to record."))
            .returns("{path, licence, origin, author, source, notes, confirmed, from}")
            .run(|_, p| import::license_tool(&Store::project(), p)),
        Tool::new("check_skeleton", "assets", "Compare two skeletons (glTF/GLB files, or bone lists) for animation retargeting: rig type (Mixamo, UE5/Quaternius, Rigify, Unity humanoid...), bones mapped to a common humanoid set, missing and extra bones, hierarchy differences, and whether clips from one will play on the other.")
            .param(string("a", "First file (path or id), e.g. the character.").req())
            .param(string("b", "Second file (path or id), e.g. the animation source.").req())
            .returns("{compatible, rig_a, rig_b, exact_matches, mapped, missing_in_a, missing_in_b, hierarchy_mismatches, mapping}")
            .run(|_, p| skeleton::check_tool(&Store::project(), p)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_paths_only_inside_roots() {
        let d = geom::fixtures::tmpdir("roots");
        let st = Store { dir: d.clone() };
        assert!(read_path(&st, r"\\nas\share\a.glb").unwrap_err().contains("not inside a configured asset root"));
        let mut c = st.config();
        c.roots.push(Root { path: r"\\NAS\Share".into(), ..Default::default() });
        st.save_config(&c).unwrap();
        assert!(read_path(&st, r"\\nas\share\props\a.glb").is_ok());
        assert!(read_path(&st, r"\\nas\shareother\a.glb").is_err());
        // roots tool lists and removes
        let r = roots_tool(&st, &json!({"remove": r"\\nas\share"})).unwrap();
        assert_eq!(r["roots"].as_array().unwrap().len(), 0);
        assert!(roots_tool(&st, &json!({"add": "/definitely/not/here"})).is_err());
        let r = roots_tool(&st, &json!({"add": d.to_str().unwrap(), "name": "local", "licence": "CC0"})).unwrap();
        assert_eq!(r["roots"][0]["name"], "local");
        assert!(roots_tool(&st, &json!({"embeddings_url": "https://x"})).is_err());
    }

    #[test]
    fn tools_are_registered() {
        let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
        for n in ["asset_roots", "index_assets", "search_assets", "asset_info", "import_asset", "generate_lods", "generate_collision", "asset_thumbnail", "find_duplicates", "asset_license", "check_skeleton"] {
            assert!(names.contains(&n), "{n}");
            assert!(crate::tools::find(n).is_some(), "{n} not in registry");
        }
    }
}
