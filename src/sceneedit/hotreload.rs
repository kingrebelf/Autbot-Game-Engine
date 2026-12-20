//! Hot reload: notice files the world uses changing on disk, by polling their modification time and size
//! about once a second on the engine thread (a few `stat` calls; no extra thread, no `notify` crate, works
//! the same on Windows, macOS and Linux).
//!
//! Watched: glTF/GLB models used by entities (with the `.bin` buffers and image files a `.gltf` refers to,
//! because the importer bakes textures into vertex colours), `.rhai` files named by an entity's
//! `data.script_file`, prefab files that instances in the world came from, a scene file if asked for, and
//! any extra paths given to `hot_reload`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What we last saw of one file: modification time and length, or None if it did not exist.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
}

#[derive(Default, Debug)]
pub struct Watcher {
    seen: HashMap<PathBuf, Stamp>,
}

impl Watcher {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.seen.keys()
    }

    /// Remember a file as it is now (a file this engine just wrote or started using), so a change right
    /// after it is noticed by the next poll.
    pub fn remember(&mut self, p: &Path) {
        self.seen.insert(p.to_path_buf(), stamp(p));
    }

    /// Check `paths`; return those that changed (or appeared, or vanished) since the last poll. A path seen for
    /// the first time is only remembered. Paths no longer in the list are forgotten.
    pub fn poll(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut changed = vec![];
        let mut next = HashMap::with_capacity(paths.len());
        for p in paths {
            if next.contains_key(p) {
                continue;
            }
            let now = stamp(p);
            if let Some(before) = self.seen.get(p)
                && *before != now
            {
                changed.push(p.clone());
            }
            next.insert(p.clone(), now);
        }
        self.seen = next;
        changed
    }
}

pub fn is_model(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    l.ends_with(".gltf") || l.ends_with(".glb")
}

/// Files a `.gltf` refers to (external buffers and images), as paths next to it. Embedded `data:` URIs and
/// `.glb` files (self-contained) give nothing.
pub fn gltf_dependencies(path: &Path) -> Vec<PathBuf> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gltf")) {
        return vec![];
    }
    let Ok(meta) = std::fs::metadata(path) else { return vec![] };
    if meta.len() > 64 * 1024 * 1024 {
        return vec![];
    }
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return vec![] };
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut out = vec![];
    for key in ["buffers", "images"] {
        for item in v[key].as_array().into_iter().flatten() {
            if let Some(uri) = item["uri"].as_str()
                && !uri.starts_with("data:")
                && !uri.contains("://")
            {
                let uri = percent_decode(uri);
                out.push(dir.join(uri));
            }
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(x) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(x);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn notices_changes_new_and_deleted_files() {
        let dir = std::env::temp_dir().join(format!("autbot_hot_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.rhai");
        let b = dir.join("b.glb");
        std::fs::write(&a, "fn init() {}").unwrap();
        let mut w = Watcher::default();
        let list = vec![a.clone(), b.clone()];
        assert!(w.poll(&list).is_empty(), "first sight only remembers");
        assert!(w.poll(&list).is_empty(), "nothing changed");
        // same length, newer time
        std::fs::write(&a, "fn init() {1}").unwrap();
        let f = std::fs::File::options().write(true).open(&a).unwrap();
        f.set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        drop(f);
        assert_eq!(w.poll(&list), vec![a.clone()]);
        // a file appears
        std::fs::write(&b, b"glb").unwrap();
        assert_eq!(w.poll(&list), vec![b.clone()]);
        // and goes
        std::fs::remove_file(&b).unwrap();
        assert_eq!(w.poll(&list), vec![b.clone()]);
        assert_eq!(w.len(), 2);
        // dropped from the list: forgotten
        w.poll(&[a.clone()]);
        assert_eq!(w.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn gltf_dependencies_are_found() {
        let dir = std::env::temp_dir().join(format!("autbot_hotdep_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let g = dir.join("m.gltf");
        std::fs::write(&g, r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"m.bin","byteLength":4},{"uri":"data:application/octet-stream;base64,AAAA"}],"images":[{"uri":"tex%20a.png"},{"bufferView":0}]}"#).unwrap();
        let d = gltf_dependencies(&g);
        assert_eq!(d, vec![dir.join("m.bin"), dir.join("tex a.png")]);
        assert!(gltf_dependencies(&dir.join("x.glb")).is_empty());
        assert!(is_model("a/B.GLB") && !is_model("cube"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
