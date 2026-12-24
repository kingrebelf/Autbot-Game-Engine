//! A read-only file system over BeamNG content: mod `.zip` files and unpacked folders, searched in order.
//!
//! BeamNG mods are zips laid out like the game's own content (`vehicles/<model>/...`). A vehicle can use
//! parts and textures from other places too (the game's `vehicles/common` folder, another model's zip),
//! so every lookup goes through all mounted sources. Paths compare without case and with `/`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

enum Source {
    Dir(PathBuf),
    Zip(Mutex<zip::ZipArchive<std::io::BufReader<File>>>),
}

/// Files one mounted folder may hold, and the largest file read out of a zip.
const MAX_FILES: usize = 400_000;
const MAX_FILE_BYTES: u64 = 1 << 30;

pub struct Vfs {
    sources: Vec<(String, Source)>,
    /// normalised path -> (source, the name as stored)
    index: HashMap<String, (usize, String)>,
    /// normalised paths in mount order (first mount first), for listing
    order: Vec<String>,
    /// Collada file -> the node names in it (a quick text scan, cached): stock meshes live in shared files
    /// such as `common/tires/tires.dae` whose names say nothing about the meshes inside
    dae_names: Mutex<HashMap<String, std::sync::Arc<std::collections::HashSet<String>>>>,
    /// part name -> the .jbeam file that defines it, over every vehicle; made at the first look-up after a mount
    part_index: Mutex<Option<HashMap<String, String>>>,
}

pub fn norm(p: &str) -> String {
    let p = p.replace('\\', "/").to_lowercase();
    let mut out: Vec<&str> = vec![];
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

impl Default for Vfs {
    fn default() -> Self {
        Vfs { sources: vec![], index: HashMap::new(), order: vec![], dae_names: Mutex::new(HashMap::new()), part_index: Mutex::new(None) }
    }
}

impl Vfs {
    /// Mount a zip or a folder. A folder that is itself a vehicle (holds .jbeam files, no `vehicles/`) is
    /// mounted as `vehicles/<folder name>/`. Earlier mounts win when two hold the same path.
    pub fn mount(&mut self, path: &Path) -> Result<usize, String> {
        let label = path.display().to_string();
        let si = self.sources.len();
        let mut names: Vec<(String, String)> = vec![];
        if path.is_dir() {
            let has_vehicles = path.join("vehicles").is_dir();
            let prefix = if has_vehicles {
                String::new()
            } else {
                let looks_vehicle = std::fs::read_dir(path).map_err(|e| format!("{label}: {e}"))?.flatten().any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("jbeam")));
                if looks_vehicle {
                    format!("vehicles/{}/", path.file_name().and_then(|n| n.to_str()).unwrap_or("vehicle"))
                } else {
                    String::new()
                }
            };
            let mut stack = vec![path.to_path_buf()];
            while let Some(d) = stack.pop() {
                if names.len() > MAX_FILES || stack.len() > MAX_FILES {
                    return Err(format!("{label} holds more than {MAX_FILES} files: pass the folder of one mod or of the vehicles"));
                }
                for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() {
                    let p = e.path();
                    // (links are not followed: they can loop)
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(p);
                    } else if let Ok(rel) = p.strip_prefix(path) {
                        let stored = rel.to_string_lossy().replace('\\', "/");
                        names.push((format!("{prefix}{stored}"), stored));
                    }
                }
            }
            self.sources.push((label, Source::Dir(path.to_path_buf())));
        } else {
            let f = File::open(path).map_err(|e| format!("{label}: {e}"))?;
            let z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("{label} is not a readable zip: {e}"))?;
            for i in 0..z.len() {
                if let Some(Ok(n)) = z.name_for_index(i) {
                    if !n.ends_with('/') {
                        names.push((n.to_string(), n.to_string()));
                    }
                }
            }
            // a zip of a bare vehicle folder (no vehicles/ at the top)
            let any_vehicles = names.iter().any(|(n, _)| norm(n).starts_with("vehicles/"));
            if !any_vehicles {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("vehicle").to_string();
                let top_dirs: std::collections::HashSet<String> = names.iter().filter_map(|(n, _)| n.split('/').next().map(|s| s.to_string())).collect();
                let single = top_dirs.len() == 1 && names.iter().all(|(n, _)| n.contains('/'));
                for (n, _) in names.iter_mut() {
                    *n = if single { format!("vehicles/{n}") } else { format!("vehicles/{stem}/{n}") };
                }
            }
            self.sources.push((label, Source::Zip(Mutex::new(z))));
        }
        *self.part_index.lock().map_err(|_| "index lock poisoned".to_string())? = None;
        let mut added = 0;
        for (virt, stored) in names {
            let k = norm(&virt);
            if !self.index.contains_key(&k) {
                self.order.push(k.clone());
                self.index.insert(k, (si, stored));
                added += 1;
            }
        }
        Ok(added)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.index.contains_key(&norm(path))
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let k = norm(path);
        let (si, stored) = self.index.get(&k).ok_or_else(|| format!("{path} not found"))?;
        match &self.sources[*si].1 {
            Source::Dir(root) => std::fs::read(root.join(stored)).map_err(|e| format!("{path}: {e}")),
            Source::Zip(z) => {
                let mut z = z.lock().map_err(|_| "zip lock poisoned".to_string())?;
                let f = z.by_name(stored).map_err(|e| format!("{path}: {e}"))?;
                // (the size is what the zip says: it may be wrong, or a bomb)
                if f.size() > MAX_FILE_BYTES {
                    return Err(format!("{path} is too large ({} MB unpacked)", f.size() >> 20));
                }
                let mut buf = Vec::with_capacity((f.size() as usize).min(64 << 20));
                f.take(MAX_FILE_BYTES + 1).read_to_end(&mut buf).map_err(|e| format!("{path}: {e}"))?;
                if buf.len() as u64 > MAX_FILE_BYTES {
                    return Err(format!("{path} is too large"));
                }
                Ok(buf)
            }
        }
    }

    pub fn read_text(&self, path: &str) -> Result<String, String> {
        let b = self.read(path)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }

    /// Every file under a folder (normalised paths), recursively.
    pub fn list(&self, dir: &str) -> Vec<String> {
        let d = norm(dir);
        let pre = if d.is_empty() { String::new() } else { format!("{d}/") };
        self.order.iter().filter(|p| p.starts_with(&pre)).cloned().collect()
    }

    /// The vehicle models present: names of `vehicles/<name>/` folders with at least one .jbeam file.
    pub fn models(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for p in &self.order {
            if let Some(rest) = p.strip_prefix("vehicles/") {
                if let Some((m, _)) = rest.split_once('/') {
                    if p.ends_with(".jbeam") && m != "common" && !out.iter().any(|x| x == m) {
                        out.push(m.to_string());
                    }
                }
            }
        }
        out
    }

    /// Find a file by its name anywhere (BeamNG resolves textures and meshes by name across folders):
    /// first under `prefer`, then anywhere.
    pub fn find_name(&self, name: &str, prefer: &str) -> Option<String> {
        let n = norm(name);
        let base = n.rsplit('/').next().unwrap_or(&n).to_string();
        if self.index.contains_key(&n) {
            return Some(n);
        }
        let pre = norm(prefer);
        let mut best: Option<&String> = None;
        for p in &self.order {
            if p.rsplit('/').next() == Some(base.as_str()) {
                if p.starts_with(&pre) {
                    return Some(p.clone());
                }
                best.get_or_insert(p);
            }
        }
        best.cloned()
    }

    /// The names of the `<node>`s in a Collada file, read once and cached.
    pub fn dae_node_names(&self, path: &str) -> std::sync::Arc<std::collections::HashSet<String>> {
        let k = norm(path);
        if let Some(n) = self.dae_names.lock().ok().and_then(|m| m.get(&k).cloned()) {
            return n;
        }
        let names = std::sync::Arc::new(self.read(&k).map(|b| scan_node_names(&b)).unwrap_or_default());
        if let Ok(mut m) = self.dae_names.lock() {
            m.insert(k, names.clone());
        }
        names
    }

    /// The .jbeam file of any mounted vehicle that defines a part (shared ones in `vehicles/common` first).
    pub fn part_file(&self, part: &str) -> Option<String> {
        let mut ix = self.part_index.lock().ok()?;
        let ix = ix.get_or_insert_with(|| {
            use rayon::prelude::*;
            let mut files: Vec<&String> = self.order.iter().filter(|p| p.starts_with("vehicles/") && p.ends_with(".jbeam")).collect();
            files.sort_by_key(|p| !p.starts_with("vehicles/common/"));
            let names: Vec<Vec<String>> = files.par_iter().map(|f| self.read(f).map(|b| scan_top_keys(&b)).unwrap_or_default()).collect();
            let mut m = HashMap::new();
            for (f, ns) in files.iter().zip(names) {
                for n in ns {
                    m.entry(n).or_insert_with(|| f.to_string());
                }
            }
            m
        });
        ix.get(part).cloned()
    }

    pub fn source_labels(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.0.clone()).collect()
    }
}

/// `name` attributes of `<node ...>` tags, without parsing the XML (shared stock files run to tens of MB).
pub fn scan_node_names(b: &[u8]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut i = 0;
    while let Some(off) = find(&b[i..], b"<node") {
        let start = i + off + 5;
        i = start;
        if !matches!(b.get(start), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            continue;
        }
        let end = find(&b[start..], b">").map(|e| start + e).unwrap_or(b.len());
        let tag = &b[start..end];
        let get = |attr: &[u8]| -> Option<String> {
            let mut j = 0;
            while let Some(o) = find(&tag[j..], attr) {
                let a = j + o;
                j = a + attr.len();
                let before_ok = a == 0 || matches!(tag[a - 1], b' ' | b'\t' | b'\r' | b'\n');
                if before_ok && tag.get(j) == Some(&b'"') {
                    let v0 = j + 1;
                    let v1 = tag[v0..].iter().position(|&c| c == b'"').map(|p| v0 + p)?;
                    return Some(String::from_utf8_lossy(&tag[v0..v1]).into_owned());
                }
            }
            None
        };
        if let Some(n) = get(b"name=").or_else(|| get(b"id=")) {
            out.insert(n);
        }
        i = end;
    }
    out
}

/// The keys of the outermost object of a jbeam text, without parsing the rest.
pub fn scan_top_keys(b: &[u8]) -> Vec<String> {
    let mut out = vec![];
    let (mut i, mut depth) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2 + find(&b[i + 2..], b"*/").map(|e| e + 1).unwrap_or(b.len());
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' => {
                let st = i + 1;
                i = st;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 && i < b.len() {
                    let mut j = i + 1;
                    while b.get(j).is_some_and(|c| c.is_ascii_whitespace()) {
                        j += 1;
                    }
                    if b.get(j) == Some(&b':') {
                        out.push(String::from_utf8_lossy(&b[st..i]).into_owned());
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

#[cfg(test)]
mod scan_tests {
    #[test]
    fn node_names_from_text() {
        let t = br#"<visual_scene><node id="a1" name="tire_01a_13x5_23" type="NODE"><node id="b"><nodes/></node></node></visual_scene>"#;
        let n = super::scan_node_names(t);
        assert!(n.contains("tire_01a_13x5_23"));
        assert!(n.contains("b"));
        assert_eq!(n.len(), 2);
    }
}
