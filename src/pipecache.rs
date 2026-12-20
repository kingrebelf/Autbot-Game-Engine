//! The pipelines made on earlier runs, kept on disk (a wgpu `PipelineCache`; Vulkan only).
//!
//! Turning the terrain's and the water's shaders into GPU code is most of the start on a fresh machine (20 pipelines
//! took 26-36 s on an RTX 4090). Drivers keep their own cache of that work, but how much they keep, and when, is up
//! to them; with a cache of its own the engine hands the driver last run's results itself. The file lives in
//! `cache/` beside the executable (`AUTBOT_CACHE_DIR` moves it, `AUTBOT_PIPELINE_CACHE=0` turns it off), named after
//! the GPU and the engine's source fingerprint: a new build starts a new file and removes the old ones, so it never
//! fills up with pipelines no build uses. The driver checks the data itself and ignores a cache from another driver.
//! On DirectX 12 and other backends wgpu has no pipeline cache; nothing is kept there.

use std::path::PathBuf;
use std::sync::Mutex;

/// Bigger files are not loaded (a cache that grew past any sense starts again).
const MAX_BYTES: u64 = 1 << 30;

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
        // the files of other builds go (each would only grow with pipelines no build makes any more)
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with(&prefix) && n != name {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let data = std::fs::metadata(&path).ok().filter(|m| m.len() <= MAX_BYTES).and_then(|_| std::fs::read(&path).ok());
        // SAFETY: the data was written by `get_data` of a cache of this kind of device (the name carries the
        // vendor, device and backend); `fallback: true` makes wgpu and the driver drop data they find invalid or
        // from another driver version and start empty instead
        let cache = unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: Some("autbot pipelines"), data: data.as_deref(), fallback: true }) };
        let n = data.as_ref().map_or(0, |d| d.len());
        log::info!("pipeline cache: {} ({} KB from an earlier run)", path.display(), n >> 10);
        Some(PipeCache { cache, path, saved: Mutex::new(n) })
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
