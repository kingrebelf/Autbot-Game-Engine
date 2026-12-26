//! The pipelines made on earlier runs, kept on disk (a wgpu `PipelineCache`; Vulkan only).
//!
//! Turning the terrain's and the water's shaders into GPU code is most of the start on a fresh machine (20 pipelines
//! took 26-36 s on an RTX 4090). Drivers keep their own cache of that work, but how much they keep, and when, is up
//! to them; with a cache of its own the engine hands the driver last run's results itself. The file lives in
//! `cache/` beside the executable (`AUTBOT_CACHE_DIR` moves it, `AUTBOT_PIPELINE_CACHE=0` turns it off), named after
//! the GPU and the engine's source fingerprint. A new build starts from the newest file of the builds before it, because
//! the driver finds a pipeline again by its code and most shaders are the same from one build to the next; the old files
//! are removed. What no build uses any more goes when the file has grown past `SEED_BYTES`: then the next build starts
//! empty. The driver checks the data itself and ignores a cache from another driver.
//! On DirectX 12 and other backends wgpu has no pipeline cache; nothing is kept there.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Bigger files are not loaded (a cache that grew past any sense starts again).
const MAX_BYTES: u64 = 1 << 30;
/// A file of another build that is bigger than this is not taken over (one build's pipelines are about 22 MB).
const SEED_BYTES: u64 = 128 << 20;

/// Make a pipeline and note how long that took (`RUST_LOG=autbot::pipecache=debug`): what the driver finds in its cache
/// takes a few milliseconds, what it has to compile takes seconds.
pub fn timed<P>(label: &str, make: impl FnOnce() -> P) -> P {
    let t0 = std::time::Instant::now();
    let p = make();
    log::debug!("pipeline {label}: {:.2}s", t0.elapsed().as_secs_f32());
    p
}

/// The feature a device needs for the cache, if the adapter has it and it is not turned off.
pub fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
    if dir().is_some() && adapter.features().contains(wgpu::Features::PIPELINE_CACHE) {
        wgpu::Features::PIPELINE_CACHE
    } else {
        wgpu::Features::empty()
    }
}

fn dir() -> Option<PathBuf> {
    if std::env::var("AUTBOT_PIPELINE_CACHE").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off")) || cfg!(test) {
        return None;
    }
    if let Ok(d) = std::env::var("AUTBOT_CACHE_DIR") {
        return Some(PathBuf::from(d));
    }
    Some(std::env::current_exe().ok()?.parent()?.join("cache"))
}

/// `pipelines-<gpu>-<source fingerprint>.bin`; the prefix is what the files of other builds share.
fn file_name(info: &wgpu::AdapterInfo) -> Option<(String, String)> {
    let key = wgpu::util::pipeline_cache_key(info)?;
    let prefix = format!("pipelines-{key}-");
    Some((prefix.clone(), format!("{prefix}{}.bin", env!("AUTBOT_SRC_HASH"))))
}

/// The data to start from: this build's own file (true), else the newest one of another build (false). The files of other
/// builds are removed.
fn read(dir: &Path, prefix: &str, name: &str) -> (Option<Vec<u8>>, bool) {
    let load = |p: &Path, max: u64| std::fs::metadata(p).ok().filter(|m| m.len() <= max).and_then(|_| std::fs::read(p).ok());
    let mut others: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with(prefix) && n != name {
            others.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path()));
        }
    }
    others.sort();
    let own = dir.join(name);
    let data = if own.exists() {
        (load(&own, MAX_BYTES), true)
    } else {
        // (a half-written file of a run that was stopped is no start)
        (others.iter().rev().find(|(_, p)| p.extension().is_some_and(|x| x == "bin")).and_then(|(_, p)| load(p, SEED_BYTES)), false)
    };
    for (_, p) in others {
        let _ = std::fs::remove_file(p);
    }
    data
}

pub struct PipeCache {
    pub cache: wgpu::PipelineCache,
    path: PathBuf,
    /// bytes in the file as last written or read
    saved: Mutex<usize>,
}

impl PipeCache {
    /// The cache for this device, filled from the file of an earlier run when there is one.
    pub fn open(device: &wgpu::Device, info: &wgpu::AdapterInfo) -> Option<PipeCache> {
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            log::info!("pipeline cache: not available on {:?} (the driver's own cache is all there is)", info.backend);
            return None;
        }
        let dir = dir()?;
        let (prefix, name) = file_name(info)?;
        let path = dir.join(&name);
        let (data, own) = read(&dir, &prefix, &name);
        // SAFETY: the data was written by `get_data` of a cache of this kind of device (the name carries the
        // vendor, device and backend); `fallback: true` makes wgpu and the driver drop data they find invalid or
        // from another driver version and start empty instead
        let cache = unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: Some("autbot pipelines"), data: data.as_deref(), fallback: true }) };
        let n = data.as_ref().map_or(0, |d| d.len());
        // What the driver took, not what was in the file: it drops data it does not like without a word, and by the size
        // of the file a new cache would never look worth writing. (Every start of such a build then compiled for half a
        // minute.)
        let taken = cache.get_data().map_or(0, |d| d.len());
        log::info!("pipeline cache: {} ({} KB from {}, {} KB taken by the driver)", path.display(), n >> 10, if own { "an earlier run" } else { "another build" }, taken >> 10);
        Some(PipeCache { cache, path, saved: Mutex::new(if own { taken } else { 0 }) })
    }

    /// Write the cache to its file if it grew since it was last written (to a temporary file, then renamed over it,
    /// so a run that stops half-way leaves the old file).
    pub fn save(&self) {
        let Some(data) = self.cache.get_data() else { return };
        let Ok(mut saved) = self.saved.lock() else { return };
        if data.len() <= *saved {
            return;
        }
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.path.with_extension(format!("tmp{}", std::process::id()));
        match std::fs::write(&tmp, &data).and_then(|_| std::fs::rename(&tmp, &self.path)) {
            Ok(()) => {
                log::debug!("pipeline cache: wrote {} KB", data.len() >> 10);
                *saved = data.len();
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                log::warn!("pipeline cache: cannot write {}: {e}", self.path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_build_starts_from_the_newest_cache_of_the_others() {
        let dir = std::env::temp_dir().join(format!("autbot-pipecache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let put = |n: &str, what: &[u8], age: u64| {
            let f = dir.join(n);
            std::fs::write(&f, what).unwrap();
            let at = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(at).unwrap();
        };
        assert_eq!(read(&dir, "p-gpu-", "p-gpu-c.bin"), (None, false));
        put("p-gpu-a.bin", b"old", 90);
        put("p-gpu-b.bin", b"newer", 60);
        put("p-gpu-b.tmp12", b"half", 30);
        put("p-other-a.bin", b"another card", 10);
        assert_eq!(read(&dir, "p-gpu-", "p-gpu-c.bin"), (Some(b"newer".to_vec()), false));
        assert!(!dir.join("p-gpu-a.bin").exists() && !dir.join("p-gpu-b.bin").exists() && !dir.join("p-gpu-b.tmp12").exists());
        assert!(dir.join("p-other-a.bin").exists());
        put("p-gpu-c.bin", b"own", 50);
        put("p-gpu-d.bin", b"later", 5);
        assert_eq!(read(&dir, "p-gpu-", "p-gpu-c.bin"), (Some(b"own".to_vec()), true));
        assert!(!dir.join("p-gpu-d.bin").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
