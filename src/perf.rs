//! Frame profiling: GPU timestamp queries per render stage and CPU timings.
//!
//! Usage (renderer): call `gpu_mark_*("label")` at the start of each stage and
//! `gpu_end_*()` after the last one; a stage lasts until the next mark. Results
//! arrive a few frames later (asynchronous read-back, never stalls the frame)
//! and are exposed smoothed (`gpu_ms`, `cpu_ms`) and accumulated (`report`).
//!
//! GPU timings need the TIMESTAMP_QUERY, TIMESTAMP_QUERY_INSIDE_ENCODERS and
//! TIMESTAMP_QUERY_INSIDE_PASSES features; without them only CPU timings work.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MAX_MARKS: u32 = 64;
const RING: usize = 6;

pub const GPU_FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS).union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES);

struct Readback {
    buf: wgpu::Buffer,
    ready: Arc<AtomicBool>,
    labels: Vec<&'static str>,
    busy: bool,
    mapping: bool,
    /// `Perf::tag` of the frame it belongs to
    tag: u32,
}

struct Gpu {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    ring: Vec<Readback>,
    period_ns: f32,
}

#[derive(Clone, Default)]
struct Stat {
    label: &'static str,
    ema: f32,
    sum: f64,
    max: f32,
    n: u32,
    seen: u32,
    /// every sample since the last reset with its frame's tag, when the table keeps them (`Perf::keep_samples`)
    samples: Vec<(u32, f32)>,
}

#[derive(Default)]
struct Table {
    stats: Vec<Stat>,
    frame: u32,
    frames_reported: u32,
    keep: bool,
    /// `Perf::tag` for what is added now
    tag: u32,
}

/// The table of CPU timings, shared by the renderer and the engine: the engine times its own steps without asking
/// for the renderer, which may be drawing on its own thread meanwhile (render_ahead.rs).
#[derive(Clone, Default)]
pub struct CpuTimes(Arc<std::sync::Mutex<Table>>);

impl CpuTimes {
    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record a CPU timing in milliseconds.
    pub fn cpu(&self, label: &'static str, ms: f32) {
        let mut t = self.table();
        let tag = t.tag;
        t.add(label, ms, tag);
    }

    /// The number of the frame the engine makes from now on (the renderer keeps its own until it draws that frame).
    pub fn set_tag(&self, tag: u32) {
        self.table().tag = tag;
    }
}

impl Table {
    fn add(&mut self, label: &'static str, ms: f32, tag: u32) {
        let frame = self.frame;
        let s = match self.stats.iter_mut().find(|s| s.label == label) {
            Some(s) => s,
            None => {
                self.stats.push(Stat { label, ema: ms, ..Default::default() });
                self.stats.last_mut().unwrap()
            }
        };
        s.ema += (ms - s.ema) * 0.1;
        s.sum += ms as f64;
        s.max = s.max.max(ms);
        s.n += 1;
        s.seen = frame;
        if self.keep {
            s.samples.push((tag, ms));
        }
    }
    fn smoothed(&self) -> Vec<(&'static str, f32)> {
        // stages that stopped reporting (e.g. a pass that was switched off) drop out
        self.stats.iter().filter(|s| self.frame.saturating_sub(s.seen) < 120).map(|s| (s.label, s.ema)).collect()
    }
    fn reset(&mut self) {
        self.frames_reported = 0;
        for s in &mut self.stats {
            s.sum = 0.0;
            s.max = 0.0;
            s.n = 0;
            s.samples.clear();
        }
    }
}

pub struct Perf {
    gpu: Option<Gpu>,
    labels: Vec<&'static str>,
    gpu_t: Table,
    cpu_t: CpuTimes,
    /// Set false to skip all GPU queries (they cost a little themselves).
    pub enabled: bool,
    /// The caller's number for the frame being made: samples are kept under it (`slow_parts`).
    tag: u32,
}

impl Perf {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let gpu = if device.features().contains(GPU_FEATURES) {
            let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("perf"), ty: wgpu::QueryType::Timestamp, count: MAX_MARKS });
            let size = MAX_MARKS as u64 * 8;
            let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("perf resolve"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
            let ring = (0..RING)
                .map(|_| Readback {
                    buf: device.create_buffer(&wgpu::BufferDescriptor { label: Some("perf readback"), size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }),
                    ready: Arc::new(AtomicBool::new(false)),
                    labels: vec![],
                    busy: false,
                    mapping: false,
                    tag: 0,
                })
                .collect();
            Some(Gpu { set, resolve, ring, period_ns: queue.get_timestamp_period() })
        } else {
            log::warn!("GPU timestamp queries unavailable; per-pass GPU timings disabled");
            None
        };
        Perf { gpu, labels: vec![], gpu_t: Table::default(), cpu_t: CpuTimes::default(), enabled: true, tag: 0 }
    }

    /// The table the CPU timings go to, for whoever times steps outside the renderer.
    pub fn cpu_times(&self) -> CpuTimes {
        self.cpu_t.clone()
    }

    /// What is timed here from now on belongs to the frame the engine made last (`CpuTimes::set_tag`).
    pub fn follow_tag(&mut self) {
        self.tag = self.cpu_t.table().tag;
    }

    pub fn gpu_available(&self) -> bool {
        self.gpu.is_some()
    }

    fn next(&mut self, label: &'static str) -> Option<(&wgpu::QuerySet, u32)> {
        if !self.enabled || self.labels.len() as u32 >= MAX_MARKS {
            return None;
        }
        let g = self.gpu.as_ref()?;
        self.labels.push(label);
        Some((&g.set, self.labels.len() as u32 - 1))
    }

    /// Start a stage between passes.
    pub fn gpu_mark(&mut self, enc: &mut wgpu::CommandEncoder, label: &'static str) {
        if let Some((set, i)) = self.next(label) {
            enc.write_timestamp(set, i);
        }
    }
    /// Start a stage inside a render pass.
    pub fn gpu_mark_rp(&mut self, pass: &mut wgpu::RenderPass, label: &'static str) {
        if let Some((set, i)) = self.next(label) {
            pass.write_timestamp(set, i);
        }
    }
    /// Start a stage inside a compute pass.
    pub fn gpu_mark_cp(&mut self, pass: &mut wgpu::ComputePass, label: &'static str) {
        if let Some((set, i)) = self.next(label) {
            pass.write_timestamp(set, i);
        }
    }

    /// Close the last stage and queue the read-back. Call once, before `submit`.
    pub fn gpu_end(&mut self, enc: &mut wgpu::CommandEncoder) {
        self.gpu_mark(enc, "");
        let labels = std::mem::take(&mut self.labels);
        let Some(g) = self.gpu.as_mut() else { return };
        if labels.len() < 2 {
            return;
        }
        let Some(rb) = g.ring.iter_mut().find(|r| !r.busy) else { return };
        let bytes = labels.len() as u64 * 8;
        enc.resolve_query_set(&g.set, 0..labels.len() as u32, &g.resolve, 0);
        enc.copy_buffer_to_buffer(&g.resolve, 0, &rb.buf, 0, bytes);
        rb.labels = labels;
        rb.busy = true;
        rb.tag = self.tag;
    }

    /// Call after `submit`: maps what `gpu_end` queued and collects finished frames.
    pub fn gpu_after_submit(&mut self, device: &wgpu::Device) {
        self.gpu_t.frame += 1;
        self.cpu_t.table().frame += 1;
        let Some(g) = self.gpu.as_mut() else { return };
        let _ = device.poll(wgpu::PollType::Poll);
        for rb in &mut g.ring {
            if !rb.busy {
                continue;
            }
            if rb.ready.swap(false, Ordering::AcqRel) {
                if let Ok(data) = rb.buf.slice(..).get_mapped_range() {
                    let t: &[u64] = bytemuck::cast_slice(&data[..rb.labels.len() * 8]);
                    let mut total = 0.0;
                    for (i, label) in rb.labels.iter().enumerate().take(rb.labels.len() - 1) {
                        let ms = t[i + 1].saturating_sub(t[i]) as f32 * g.period_ns * 1e-6;
                        if !label.is_empty() && ms < 5000.0 {
                            self.gpu_t.add(label, ms, rb.tag);
                            total += ms;
                        }
                    }
                    self.gpu_t.add("gpu total", total, rb.tag);
                    self.gpu_t.frames_reported += 1;
                }
                rb.buf.unmap();
                rb.busy = false;
                rb.mapping = false;
                rb.labels.clear();
            } else if !rb.mapping {
                rb.mapping = true;
                let flag = rb.ready.clone();
                rb.buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    if r.is_ok() {
                        flag.store(true, Ordering::Release);
                    }
                });
            }
        }
    }

    /// Record a CPU timing in milliseconds.
    pub fn cpu(&mut self, label: &'static str, ms: f32) {
        let mut t = self.cpu_t.table();
        if label == "render encode" {
            t.frames_reported += 1;
        }
        t.add(label, ms, self.tag);
    }

    /// Smoothed per-stage GPU times (ms), in frame order.
    pub fn gpu_ms(&self) -> Vec<(&'static str, f32)> {
        self.gpu_t.smoothed()
    }
    pub fn cpu_ms(&self) -> Vec<(&'static str, f32)> {
        self.cpu_t.table().smoothed()
    }

    pub fn reset(&mut self) {
        self.gpu_t.reset();
        self.cpu_t.table().reset();
    }

    /// Keep every sample from now on (bench), for `cpu_percentile` and `slow_parts`.
    pub fn keep_samples(&mut self) {
        self.cpu_t.table().keep = true;
        self.gpu_t.keep = true;
    }

    /// Every sample kept, one row a frame and one column a timer, as CSV (needs `keep_samples`).
    pub fn csv(&self, frames: u32) -> String {
        let cpu = self.cpu_t.table();
        let mut cols: Vec<(String, Vec<f32>)> = vec![];
        for (side, t) in [("gpu", &self.gpu_t), ("cpu", &*cpu)] {
            for s in &t.stats {
                let mut v = vec![0.0; frames as usize];
                for &(tag, ms) in &s.samples {
                    if let Some(x) = v.get_mut(tag as usize) {
                        *x += ms;
                    }
                }
                cols.push((format!("{side} {}", s.label.replace(',', "")), v));
            }
        }
        let mut out = format!("frame,{}\n", cols.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join(","));
        for f in 0..frames as usize {
            out += &format!("{f},{}\n", cols.iter().map(|c| format!("{:.3}", c.1[f])).collect::<Vec<_>>().join(","));
        }
        out
    }

    /// What frame `tag` spent more on than a usual one: (label, its ms, the median ms), the largest difference first.
    /// Several timers of one part in a frame count together. (needs `keep_samples`)
    pub fn slow_parts(&self, tag: u32) -> Vec<(String, f32, f32)> {
        let cpu = self.cpu_t.table();
        let mut out = vec![];
        for (side, t) in [("gpu", &self.gpu_t), ("cpu", &*cpu)] {
            for s in t.stats.iter().filter(|s| !s.samples.is_empty()) {
                let ms: f32 = s.samples.iter().filter(|x| x.0 == tag).map(|x| x.1).sum();
                let mut all: Vec<f32> = s.samples.iter().map(|x| x.1).collect();
                let mid = all.len() / 2;
                let median = *all.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1;
                out.push((format!("{side} {}", s.label), ms, median));
            }
        }
        out.sort_by(|a, b| (b.1 - b.2).total_cmp(&(a.1 - a.2)));
        out
    }

    /// The `p`th percentile (0-100) of a CPU timer's samples since the last reset (needs `keep_samples`).
    pub fn cpu_percentile(&self, label: &str, p: f32) -> Option<f32> {
        let t = self.cpu_t.table();
        let s = t.stats.iter().find(|s| s.label == label && !s.samples.is_empty())?;
        let mut v: Vec<f32> = s.samples.iter().map(|x| x.1).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        Some(v[(((v.len() - 1) as f32) * p / 100.0).round() as usize])
    }

    /// (label, average ms per frame, worst ms) since the last `reset`, GPU then CPU.
    /// Stages that do not run every frame (throttled shadow cascades) are averaged over all frames.
    pub fn report(&self) -> (Vec<(&'static str, f32, f32)>, Vec<(&'static str, f32, f32)>) {
        let f = |t: &Table| t.stats.iter().filter(|s| s.n > 0).map(|s| (s.label, (s.sum / t.frames_reported.max(1) as f64) as f32, s.max)).collect();
        (f(&self.gpu_t), f(&self.cpu_t.table()))
    }

    pub fn json(&self) -> serde_json::Value {
        let m = |v: Vec<(&'static str, f32)>| v.into_iter().map(|(k, ms)| (k.to_string(), serde_json::json!((ms as f64 * 1000.0).round() / 1000.0))).collect::<serde_json::Map<_, _>>();
        serde_json::json!({"gpu_ms": m(self.gpu_ms()), "cpu_ms": m(self.cpu_ms()), "gpu_timers": self.gpu_available()})
    }
}

/// Small helper: `let t = Stopwatch::new(); ...; perf.cpu("x", t.ms());`
pub struct Stopwatch(std::time::Instant);
impl Stopwatch {
    pub fn new() -> Self {
        Stopwatch(std::time::Instant::now())
    }
    pub fn ms(&self) -> f32 {
        self.0.elapsed().as_secs_f32() * 1000.0
    }
}

/// Asynchronous copy of a small GPU buffer back to the CPU (a few frames late,
/// never blocks). Used to read the indirect draw arguments the culling pass
/// wrote, i.e. how many instances and triangles were actually drawn.
pub struct BufferPeek {
    ring: Vec<(wgpu::Buffer, Arc<AtomicBool>, u8, u32)>, // state: 0 free, 1 copied, 2 mapping; tag
    size: u64,
    pub latest: Vec<u32>,
    /// Caller's tag of the frame `latest` belongs to.
    pub latest_tag: u32,
}

impl BufferPeek {
    pub fn new(device: &wgpu::Device, size: u64) -> Self {
        let ring = (0..3)
            .map(|_| {
                let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("peek"), size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
                (b, Arc::new(AtomicBool::new(false)), 0u8, 0u32)
            })
            .collect();
        BufferPeek { ring, size, latest: vec![], latest_tag: 0 }
    }

    /// Queue a copy of `src` (call before `submit`).
    pub fn copy(&mut self, enc: &mut wgpu::CommandEncoder, src: &wgpu::Buffer, tag: u32) {
        if let Some(r) = self.ring.iter_mut().find(|r| r.2 == 0) {
            enc.copy_buffer_to_buffer(src, 0, &r.0, 0, self.size);
            r.2 = 1;
            r.3 = tag;
        }
    }

    /// Call after `submit` (and after the device was polled).
    pub fn after_submit(&mut self) {
        for r in &mut self.ring {
            if r.2 == 1 {
                let flag = r.1.clone();
                r.0.slice(..).map_async(wgpu::MapMode::Read, move |res| {
                    if res.is_ok() {
                        flag.store(true, Ordering::Release);
                    }
                });
                r.2 = 2;
            } else if r.2 == 2 && r.1.swap(false, Ordering::AcqRel) {
                if let Ok(data) = r.0.slice(..).get_mapped_range() {
                    self.latest = bytemuck::cast_slice::<u8, u32>(&data).to_vec();
                    self.latest_tag = r.3;
                }
                r.0.unmap();
                r.2 = 0;
            }
        }
    }
}
