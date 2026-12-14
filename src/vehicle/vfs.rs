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

pub struct Vfs {
    sources: Vec<(String, Source)>,
    /// normalised path -> (source, the name as stored)
    index: HashMap<String, (usize, String)>,
    /// normalised paths in mount order (first mount first), for listing
    order: Vec<String>,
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
        Vfs { sources: vec![], index: HashMap::new(), order: vec![] }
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
                for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() {
                    let p = e.path();
                    if p.is_dir() {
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
                let mut f = z.by_name(stored).map_err(|e| format!("{path}: {e}"))?;
                let mut buf = Vec::with_capacity(f.size() as usize);
                f.read_to_end(&mut buf).map_err(|e| format!("{path}: {e}"))?;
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

    pub fn source_labels(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.0.clone()).collect()
    }
}
