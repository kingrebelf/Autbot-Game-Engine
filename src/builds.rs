//! Build captures and comparisons: visual and performance regression checks.
//!
//! `capture_build {label}` renders a fixed set of camera views (by default made from the current scene: the
//! current camera, four sides and a top view of the entities' centre) through the normal screenshot path,
//! profiles each view, and writes `builds/<label>/` with the PNGs and `build.json` (git commit, engine version,
//! settings, entity counts, views, frame times). Screenshots render synchronously in the engine's frame, so a
//! capture is an ordinary tool call; on a slow software renderer it can take a while.
//!
//! `compare_builds {a, b}` compares two captures view by view: RMSE and SSIM of the images, the share of
//! pixels that changed, a diff heatmap PNG, and frame times, and flags regressions over thresholds.
//! The image maths (`rmse`, `ssim`, `heatmap`) is plain Rust over `image` buffers and unit-tested.

use crate::engine::Engine;
use glam::Vec3;
use image::{Rgb, RgbImage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const BUILDS_DIR: &str = "builds";

// ------------------------------------------------------------------ image metrics

/// Root mean square difference over the RGB channels, 0 (identical) to 255.
pub fn rmse(a: &RgbImage, b: &RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut sum = 0.0f64;
    for (p, q) in a.pixels().zip(b.pixels()) {
        for c in 0..3 {
            let d = p[c] as f64 - q[c] as f64;
            sum += d * d;
        }
    }
    let n = (a.width() as f64 * a.height() as f64 * 3.0).max(1.0);
    (sum / n).sqrt()
}

fn luma(img: &RgbImage) -> Vec<f64> {
    img.pixels().map(|p| 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64).collect()
}

/// Mean structural similarity of the luminance over 8x8 windows (stride 4): 1 is identical, near 0 unrelated.
pub fn ssim(a: &RgbImage, b: &RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let (w, h) = (a.width() as usize, a.height() as usize);
    let (la, lb) = (luma(a), luma(b));
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let win = 8.min(w).min(h).max(1);
    let stride = (win / 2).max(1);
    let (mut total, mut count) = (0.0, 0usize);
    let mut y = 0;
    while y + win <= h {
        let mut x = 0;
        while x + win <= w {
            let n = (win * win) as f64;
            let (mut ma, mut mb) = (0.0, 0.0);
            for j in y..y + win {
                for i in x..x + win {
                    ma += la[j * w + i];
                    mb += lb[j * w + i];
                }
            }
            ma /= n;
            mb /= n;
            let (mut va, mut vb, mut cov) = (0.0, 0.0, 0.0);
            for j in y..y + win {
                for i in x..x + win {
                    let (da, db) = (la[j * w + i] - ma, lb[j * w + i] - mb);
                    va += da * da;
                    vb += db * db;
                    cov += da * db;
                }
            }
            let d = n - 1.0;
            let (va, vb, cov) = if d > 0.0 { (va / d, vb / d, cov / d) } else { (0.0, 0.0, 0.0) };
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            count += 1;
            x += stride;
        }
        y += stride;
    }
    if count == 0 { 1.0 } else { total / count as f64 }
}

/// Share of pixels whose largest channel difference exceeds `threshold` (0-255).
pub fn changed_fraction(a: &RgbImage, b: &RgbImage, threshold: u8) -> f64 {
    let n = a.pixels().zip(b.pixels()).filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > threshold)).count();
    n as f64 / (a.width() as f64 * a.height() as f64).max(1.0)
}

/// Colour ramp for a difference 0..1: black, blue, magenta, red, yellow, white.
pub fn heat(t: f32) -> [u8; 3] {
    let stops: [(f32, [f32; 3]); 6] = [(0.0, [0.0, 0.0, 0.0]), (0.15, [0.0, 0.1, 0.8]), (0.35, [0.7, 0.0, 0.8]), (0.6, [1.0, 0.1, 0.0]), (0.85, [1.0, 0.9, 0.0]), (1.0, [1.0, 1.0, 1.0])];
    let t = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (w[0], w[1]);
        if t <= t1 {
            let f = (t - t0) / (t1 - t0);
            return [0, 1, 2].map(|i| ((c0[i] + (c1[i] - c0[i]) * f) * 255.0).round() as u8);
        }
    }
    [255; 3]
}

/// A heatmap of where two images differ, over a dim grey copy of `a` so the scene stays recognisable.
pub fn heatmap(a: &RgbImage, b: &RgbImage) -> RgbImage {
    let mut out = RgbImage::new(a.width(), a.height());
    for (x, y, px) in out.enumerate_pixels_mut() {
        let (p, q) = (a.get_pixel(x, y), b.get_pixel(x, y));
        let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0) as f32 / 255.0;
        if d < 2.0 / 255.0 {
            let l = ((0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) * 0.25) as u8;
            *px = Rgb([l, l, l]);
        } else {
            // differences are usually small: stretch so a 25% change is already red
            *px = Rgb(heat((d * 2.5).sqrt()));
        }
    }
    out
}

/// Bring `b` to `a`'s size when they differ.
pub fn match_size(a: &RgbImage, b: RgbImage) -> RgbImage {
    if a.dimensions() == b.dimensions() {
        b
    } else {
        image::imageops::resize(&b, a.width(), a.height(), image::imageops::FilterType::Triangle)
    }
}

// ------------------------------------------------------------------ thresholds and verdicts

#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    pub ssim_min: f64,
    pub rmse_max: f64,
    pub perf_pct: f64,
    pub perf_min_ms: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds { ssim_min: 0.97, rmse_max: 8.0, perf_pct: 10.0, perf_min_ms: 0.5 }
    }
}

/// Frame time change from a to b: (percent, regressed?).
pub fn perf_change(a_ms: f64, b_ms: f64, t: &Thresholds) -> (f64, bool) {
    let pct = if a_ms > 0.0 { (b_ms - a_ms) / a_ms * 100.0 } else { 0.0 };
    (pct, pct > t.perf_pct && b_ms - a_ms > t.perf_min_ms)
}

// ------------------------------------------------------------------ engine glue

fn sanitize_label(l: &str) -> Result<String, String> {
    let s: String = l.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')).collect();
    if s.is_empty() || s.len() > 64 || s.starts_with('.') || s != l {
        return Err(format!("build label '{l}' must be 1-64 letters, digits, '_', '-' or '.' (not starting with '.')"));
    }
    crate::robust::check_not_reserved(&s)?;
    Ok(s)
}

fn build_dir(label: &str) -> Result<PathBuf, String> {
    Ok(Path::new(BUILDS_DIR).join(sanitize_label(label)?))
}

fn read_build(label: &str) -> Result<Value, String> {
    let p = build_dir(label)?.join("build.json");
    let t = std::fs::read_to_string(&p).map_err(|e| format!("no build '{label}' ({}: {e}); see list_builds", p.display()))?;
    serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))
}

fn git(args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git").args(args).output().ok()?;
    if !o.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn r(x: f64, k: f64) -> f64 {
    (x * k).round() / k
}

/// The default views: the current camera, four sides and a top view of the scene's centre.
fn default_views(e: &Engine) -> Vec<Value> {
    let ctx = e.scripts.ctx.borrow();
    let pts: Vec<Vec3> = ctx.entities.iter().filter(|x| crate::placement::on_frame(e, x)).map(|x| {
        let p = Vec3::from(x.position);
        if x.snap_to_ground { Vec3::new(p.x, e.ground(p.x, p.z) + p.y, p.z) } else { p }
    }).filter(|p| p.is_finite()).collect();
    let player = e.player_local().as_vec3();
    let (centre, radius) = if pts.is_empty() {
        (player, 20.0)
    } else {
        let c = pts.iter().copied().sum::<Vec3>() / pts.len() as f32;
        let rms = (pts.iter().map(|p| (*p - c).length_squared()).sum::<f32>() / pts.len() as f32).sqrt();
        (c, rms.clamp(8.0, 300.0))
    };
    let mut v = vec![json!({"name": "current", "camera": {"x": player.x, "y": player.y, "z": player.z, "yaw": e.yaw_deg(), "pitch": e.player.pitch.to_degrees().clamp(-89.0, 89.0)}})];
    let d = radius * 1.6;
    let el = 30f32.to_radians();
    for (name, bearing) in [("north", 0.0f32), ("east", 90.0), ("south", 180.0), ("west", 270.0)] {
        let b = bearing.to_radians();
        let eye = centre + Vec3::new(b.sin() * el.cos(), el.sin(), -b.cos() * el.cos()) * d;
        let eye_y = eye.y.max(e.ground(eye.x, eye.z) + 2.0);
        v.push(json!({"name": name, "camera": {"x": eye.x, "y": eye_y, "z": eye.z, "look_at": [centre.x, centre.y, centre.z]}}));
    }
    v.push(json!({"name": "top", "camera": {"x": centre.x, "y": centre.y + d * 1.2, "z": centre.z + d * 0.012, "look_at": [centre.x, centre.y, centre.z]}}));
    v
}

fn entity_counts(e: &Engine) -> Value {
    let ctx = e.scripts.ctx.borrow();
    let (mut prim, mut gltf, mut tree, mut arch, mut dynamic, mut lights) = (0, 0, 0, 0, 0, 0);
    for x in &ctx.entities {
        match x.mesh.as_str() {
            m if crate::placement::primitive_box(m).is_some() => prim += 1,
            m if m.starts_with("tree:") => tree += 1,
            m if m.starts_with("arch:") => arch += 1,
            _ => gltf += 1,
        }
        dynamic += x.dynamic as usize;
        lights += x.light.is_some() as usize;
    }
    json!({"total": ctx.entities.len(), "primitives": prim, "models": gltf, "trees": tree, "building_kit": arch, "dynamic": dynamic, "lights": lights})
}

pub fn capture_build(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let label = p["label"].as_str().ok_or("label is required")?;
    let dir = build_dir(label)?;
    if dir.join("build.json").exists() && p["overwrite"].as_bool() != Some(true) {
        return Err(format!("build '{label}' exists; pass overwrite: true or pick another label"));
    }
    let views: Vec<Value> = if let Some(v) = p.get("views").and_then(|v| v.as_array()) {
        v.iter().enumerate().map(|(i, x)| {
            let cam = x.get("camera").cloned().unwrap_or_else(|| x.clone());
            let name = x.get("name").and_then(|n| n.as_str()).map(String::from).unwrap_or(format!("view{i}"));
            json!({"name": name, "camera": cam})
        }).collect()
    } else if let Some(from) = p.get("views_from").and_then(|v| v.as_str()) {
        read_build(from)?["views"].as_array().cloned().unwrap_or_default().into_iter().map(|v| json!({"name": v["name"], "camera": v["camera"]})).collect()
    } else {
        default_views(e)
    };
    if views.is_empty() || views.len() > 32 {
        return Err("capture_build needs 1 to 32 views".into());
    }
    for v in &views {
        let n = v["name"].as_str().unwrap_or("");
        sanitize_label(n).map_err(|_| format!("view name '{n}' must be letters, digits, '_', '-' or '.'"))?;
        if !v["camera"].is_object() {
            return Err(format!("view '{n}': camera must be an object of screenshot camera fields (x, y, z, yaw, pitch, look_at, body, lat, lon, alt)"));
        }
    }
    std::fs::create_dir_all(&dir).map_err(|er| format!("{}: {er}", dir.display()))?;
    let w = p["width"].as_u64().unwrap_or(1280);
    let h = p["height"].as_u64().unwrap_or(720);
    let tod = p["time_of_day"].as_f64().unwrap_or(12.0);
    let bench = p["bench_seconds"].as_f64().unwrap_or(2.0);
    // put the camera back afterwards
    let me = e.player_local();
    let restore = json!({"x": me.x, "y": me.y, "z": me.z, "yaw": e.yaw_deg(), "pitch": e.player.pitch.to_degrees().clamp(-89.0, 89.0), "mode": serde_json::to_value(e.player.mode).unwrap_or(Value::Null)});
    let old_tod = e.settings.time_of_day;
    let t0 = std::time::Instant::now();
    let mut out_views = vec![];
    let mut err = None;
    for v in &views {
        let name = v["name"].as_str().unwrap_or("view");
        let mut sp = v["camera"].clone();
        let file = dir.join(format!("{name}.png"));
        sp["path"] = json!(file.to_string_lossy());
        sp["width"] = json!(w);
        sp["height"] = json!(h);
        sp["time_of_day"] = json!(tod);
        let shot = match crate::tools::call(e, "screenshot", &sp) {
            Ok(s) => s,
            Err(er) => {
                err = Some(format!("view '{name}': {}", er.message));
                break;
            }
        };
        let mut perf = Value::Null;
        if bench > 0.0 {
            let probe = crate::tools::call(e, "profile", &json!({"frames": 5, "warmup": 2, "settle": false, "width": w, "height": h})).ok();
            let avg = probe.as_ref().and_then(|v| v["avg_ms"].as_f64()).unwrap_or(16.0).max(0.1);
            let frames = ((bench * 1000.0 / views.len() as f64 / avg).round() as u64).clamp(5, 2000);
            if let Ok(pr) = crate::tools::call(e, "profile", &json!({"frames": frames, "warmup": 0, "settle": false, "width": w, "height": h})) {
                perf = json!({"frames": frames, "avg_ms": pr["avg_ms"], "median_ms": pr["median_ms"], "p99_ms": pr["p99_ms"], "fps": pr["fps"], "cpu_frame_build_ms": pr["cpu_frame_build_ms"], "render": pr["render"]});
            }
        }
        out_views.push(json!({"name": name, "camera": v["camera"], "image": format!("{name}.png"), "shot_camera": shot["camera"], "perf": perf}));
    }
    e.settings.time_of_day = old_tod;
    let _ = crate::tools::call(e, "set_camera", &restore);
    if let Some(er) = err {
        return Err(er);
    }
    let avgs: Vec<f64> = out_views.iter().filter_map(|v| v["perf"]["avg_ms"].as_f64()).collect();
    let mean = if avgs.is_empty() { Value::Null } else { json!(r(avgs.iter().sum::<f64>() / avgs.len() as f64, 100.0)) };
    let commit = git(&["rev-parse", "--short=12", "HEAD"]);
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).map(|s| !s.is_empty());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let build = json!({
        "label": label,
        "unix_time": now,
        "engine_version": env!("CARGO_PKG_VERSION"),
        "git": {"commit": commit, "branch": git(&["rev-parse", "--abbrev-ref", "HEAD"]), "dirty": dirty},
        "gpu": e.renderer.adapter_name,
        "resolution": [w, h],
        "time_of_day": tod,
        "body": e.cosmos.bodies[e.frame_body].def.name,
        "entities": entity_counts(e),
        "settings": serde_json::to_value(&e.settings).unwrap_or(Value::Null),
        "views": out_views,
        "perf": {"mean_avg_ms": mean, "bench_seconds": bench},
        "capture_seconds": r(t0.elapsed().as_secs_f64(), 10.0),
    });
    let path = dir.join("build.json");
    crate::robust::write_atomic(&path, serde_json::to_string_pretty(&build).map_err(|er| er.to_string())?)?;
    let images: Vec<Value> = build["views"].as_array().unwrap().iter().map(|v| json!({"view": v["name"], "path": dir.join(v["image"].as_str().unwrap_or("")).to_string_lossy()})).collect();
    Ok(json!({"label": label, "dir": dir.to_string_lossy(), "views": build["views"].as_array().map(|v| v.len()), "perf": build["perf"], "git": build["git"], "entities": build["entities"], "images": images}))
}

fn load_rgb(path: &Path) -> Result<RgbImage, String> {
    image::open(path).map(|i| i.to_rgb8()).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn compare_builds(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (la, lb) = (p["a"].as_str().ok_or("a is required")?, p["b"].as_str().ok_or("b is required")?);
    let (ba, bb) = (read_build(la)?, read_build(lb)?);
    let (da, db) = (build_dir(la)?, build_dir(lb)?);
    let th = p.get("thresholds").cloned().unwrap_or(json!({}));
    let d = Thresholds::default();
    let t = Thresholds {
        ssim_min: th["ssim_min"].as_f64().unwrap_or(d.ssim_min),
        rmse_max: th["rmse_max"].as_f64().unwrap_or(d.rmse_max),
        perf_pct: th["perf_pct"].as_f64().unwrap_or(d.perf_pct),
        perf_min_ms: th["perf_min_ms"].as_f64().unwrap_or(d.perf_min_ms),
    };
    let heat_dir = db.join(format!("diff_vs_{}", sanitize_label(la)?));
    let write_heat = p["heatmaps"].as_bool().unwrap_or(true);
    if write_heat {
        std::fs::create_dir_all(&heat_dir).map_err(|e| format!("{}: {e}", heat_dir.display()))?;
    }
    let mut views = vec![];
    let mut regressions = vec![];
    let va = ba["views"].as_array().cloned().unwrap_or_default();
    let vb = bb["views"].as_array().cloned().unwrap_or_default();
    let mut missing = vec![];
    for x in &va {
        let name = x["name"].as_str().unwrap_or("");
        let Some(y) = vb.iter().find(|y| y["name"] == x["name"]) else {
            missing.push(name.to_string());
            continue;
        };
        let ia = load_rgb(&da.join(x["image"].as_str().unwrap_or("")))?;
        let ib_raw = load_rgb(&db.join(y["image"].as_str().unwrap_or("")))?;
        let resized = ia.dimensions() != ib_raw.dimensions();
        let ib = match_size(&ia, ib_raw);
        let (e_rmse, e_ssim, changed) = (rmse(&ia, &ib), ssim(&ia, &ib), changed_fraction(&ia, &ib, 16));
        let moved = x["camera"] != y["camera"];
        let mut v = json!({"view": name, "rmse": r(e_rmse, 100.0), "ssim": r(e_ssim, 10000.0), "changed_pixels": r(changed, 10000.0), "resized": resized, "camera_differs": moved});
        if write_heat {
            let hp = heat_dir.join(format!("{name}.png"));
            heatmap(&ia, &ib).save(&hp).map_err(|e| format!("{}: {e}", hp.display()))?;
            v["heatmap"] = json!(hp.to_string_lossy());
        }
        let img_bad = e_ssim < t.ssim_min || e_rmse > t.rmse_max;
        if img_bad {
            regressions.push(json!({"view": name, "kind": "image", "message": format!("view '{name}' changed: SSIM {e_ssim:.4} (min {}), RMSE {e_rmse:.2} (max {})", t.ssim_min, t.rmse_max)}));
        }
        if let (Some(pa), Some(pb)) = (x["perf"]["avg_ms"].as_f64(), y["perf"]["avg_ms"].as_f64()) {
            let (pct, bad) = perf_change(pa, pb, &t);
            v["perf"] = json!({"a_ms": pa, "b_ms": pb, "change_pct": r(pct, 10.0), "p99_a": x["perf"]["p99_ms"], "p99_b": y["perf"]["p99_ms"]});
            if bad {
                regressions.push(json!({"view": name, "kind": "perf", "message": format!("view '{name}' is {pct:.1}% slower ({pa:.2} -> {pb:.2} ms)")}));
            }
        }
        v["regressed"] = json!(img_bad);
        views.push(v);
    }
    if views.is_empty() {
        return Err(format!("builds '{la}' and '{lb}' share no views (capture b with views_from: \"{la}\")"));
    }
    let overall = match (ba["perf"]["mean_avg_ms"].as_f64(), bb["perf"]["mean_avg_ms"].as_f64()) {
        (Some(pa), Some(pb)) => {
            let (pct, bad) = perf_change(pa, pb, &t);
            json!({"a_ms": pa, "b_ms": pb, "change_pct": r(pct, 10.0), "regressed": bad})
        }
        _ => Value::Null,
    };
    let mut notes = vec![];
    if ba["resolution"] != bb["resolution"] {
        notes.push("the builds were captured at different resolutions".to_string());
    }
    if ba["gpu"] != bb["gpu"] {
        notes.push("the builds were captured on different GPUs: frame times are not comparable".to_string());
    }
    if !missing.is_empty() {
        notes.push(format!("views only in '{la}': {}", missing.join(", ")));
    }
    let images: Vec<Value> = views.iter().filter_map(|v| v.get("heatmap").map(|h| json!({"view": v["view"], "path": h}))).collect();
    Ok(json!({
        "a": {"label": la, "commit": ba["git"]["commit"], "entities": ba["entities"]["total"]},
        "b": {"label": lb, "commit": bb["git"]["commit"], "entities": bb["entities"]["total"]},
        "passed": regressions.is_empty(),
        "regressions": regressions,
        "views": views,
        "perf": overall,
        "thresholds": {"ssim_min": t.ssim_min, "rmse_max": t.rmse_max, "perf_pct": t.perf_pct, "perf_min_ms": t.perf_min_ms},
        "notes": notes,
        "images": images,
    }))
}

pub fn list_builds(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(BUILDS_DIR) {
        for d in rd.flatten() {
            let Ok(t) = std::fs::read_to_string(d.path().join("build.json")) else { continue };
            let Ok(b) = serde_json::from_str::<Value>(&t) else { continue };
            out.push(json!({"label": b["label"], "unix_time": b["unix_time"], "commit": b["git"]["commit"], "dirty": b["git"]["dirty"], "views": b["views"].as_array().map(|v| v.len()), "mean_avg_ms": b["perf"]["mean_avg_ms"], "entities": b["entities"]["total"], "gpu": b["gpu"]}));
        }
    }
    out.sort_by_key(|b| b["unix_time"].as_u64().unwrap_or(0));
    Ok(json!({"builds": out, "dir": BUILDS_DIR}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, obj, string, Tool};
    vec![
        Tool::new("capture_build", "builds and regressions", "Record a build for regression checks: render a fixed set of camera views through the screenshot path and profile each, then write builds/<label>/ with the PNGs and build.json (git commit, engine version, settings, entity counts, frame times). Default views: the current camera, four sides and a top view of the scene's centre; capture later builds with views_from so compare_builds lines them up. The camera and time of day are put back afterwards.")
            .param(string("label", "Name of the build (folder name: letters, digits, _ - .).").req())
            .param(arr("views", "List of {name, camera: {x, y, z, yaw, pitch, look_at, body, lat, lon, alt}} (the screenshot camera fields). Default: made from the current scene."))
            .param(string("views_from", "Reuse the views of this earlier build (for comparable captures)."))
            .param(num("bench_seconds", "Seconds of profiling spread over the views (default 2; 0 skips frame timing).").range(0.0, 600.0))
            .param(num("time_of_day", "Hour for every view (default 12, so captures compare).").range(0.0, 24.0))
            .param(int("width", "Image width (default 1280).").range(64.0, 7680.0))
            .param(int("height", "Image height (default 720).").range(64.0, 4320.0))
            .param(boolean("overwrite", "Replace an existing build with this label."))
            .images()
            .returns("{label, dir, views, perf: {mean_avg_ms}, git: {commit, branch, dirty}, entities, images: [{view, path}]}")
            .run(capture_build),
        Tool::new("compare_builds", "builds and regressions", "Compare two captured builds view by view: image RMSE and SSIM, the share of changed pixels, a diff heatmap PNG per view (in builds/<b>/diff_vs_<a>/), and frame times. Flags regressions over the thresholds; passed is true when there are none.")
            .param(string("a", "The reference build's label.").req())
            .param(string("b", "The build to check against it.").req())
            .param(obj("thresholds", "{ssim_min: 0.97, rmse_max: 8 (0-255), perf_pct: 10, perf_min_ms: 0.5}: limits beyond which a view counts as a regression."))
            .param(boolean("heatmaps", "Write diff heatmap PNGs (default true)."))
            .images()
            .returns("{passed, regressions: [{view, kind: image|perf, message}], views: [{view, rmse, ssim, changed_pixels, heatmap, perf: {a_ms, b_ms, change_pct}}], perf, notes, images}")
            .run(compare_builds),
        Tool::new("list_builds", "builds and regressions", "Captured builds in builds/, oldest first, with commit, view count and mean frame time.")
            .returns("{builds: [{label, unix_time, commit, dirty, views, mean_avg_ms, entities, gpu}]}")
            .run(list_builds),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(w: u32, h: u32, shift: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let v = (((x + shift) / 4 + y / 4) % 2) as u8 * 200 + 20;
            Rgb([v, (x * 255 / w) as u8, (y * 255 / h) as u8])
        })
    }

    #[test]
    fn identical_images_are_perfect() {
        let a = pattern(64, 48, 0);
        assert_eq!(rmse(&a, &a), 0.0);
        assert!((ssim(&a, &a) - 1.0).abs() < 1e-9);
        assert_eq!(changed_fraction(&a, &a, 16), 0.0);
    }

    #[test]
    fn rmse_matches_a_hand_computed_value() {
        let a = RgbImage::from_pixel(10, 10, Rgb([100, 100, 100]));
        let b = RgbImage::from_pixel(10, 10, Rgb([110, 100, 90]));
        // per pixel squared errors 100, 0, 100 -> mean 200/3
        assert!((rmse(&a, &b) - (200.0f64 / 3.0).sqrt()).abs() < 1e-9);
        assert_eq!(changed_fraction(&a, &b, 5), 1.0);
        assert_eq!(changed_fraction(&a, &b, 10), 0.0);
    }

    #[test]
    fn ssim_ranks_distortions() {
        let a = pattern(96, 64, 0);
        // a small brightness offset keeps the structure
        let bright = RgbImage::from_fn(96, 64, |x, y| { let p = a.get_pixel(x, y); Rgb([p[0].saturating_add(8), p[1].saturating_add(8), p[2].saturating_add(8)]) });
        // the pattern shifted half a period has the opposite structure
        let shifted = pattern(96, 64, 4);
        let noise = RgbImage::from_fn(96, 64, |x, y| { let h = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)).wrapping_mul(2246822519); Rgb([(h >> 8) as u8, (h >> 16) as u8, (h >> 24) as u8]) });
        let (s_b, s_s, s_n) = (ssim(&a, &bright), ssim(&a, &shifted), ssim(&a, &noise));
        assert!(s_b > 0.95, "{s_b}");
        assert!(s_s < s_b && s_n < 0.3, "{s_s} {s_n}");
        assert!((ssim(&a, &shifted) - ssim(&shifted, &a)).abs() < 1e-9, "symmetric");
        // a flat grey image against itself and a slightly different grey
        let g1 = RgbImage::from_pixel(16, 16, Rgb([128, 128, 128]));
        let g2 = RgbImage::from_pixel(16, 16, Rgb([130, 130, 130]));
        assert!(ssim(&g1, &g2) > 0.99);
    }

    #[test]
    fn heatmap_marks_only_changed_pixels() {
        let a = RgbImage::from_pixel(20, 10, Rgb([80, 80, 80]));
        let mut b = a.clone();
        for x in 10..20 {
            for y in 0..10 {
                b.put_pixel(x, y, Rgb([250, 80, 80]));
            }
        }
        let hm = heatmap(&a, &b);
        assert_eq!(*hm.get_pixel(2, 2), Rgb([20, 20, 20]), "unchanged: dim grey");
        let p = hm.get_pixel(15, 5);
        assert!(p[0] > 200, "changed: hot {p:?}");
        assert_eq!(heat(0.0), [0, 0, 0]);
        assert_eq!(heat(1.0), [255, 255, 255]);
    }

    #[test]
    fn different_sizes_are_resized_and_perf_regressions_flagged() {
        let a = pattern(64, 48, 0);
        let b = match_size(&a, pattern(32, 24, 0));
        assert_eq!(b.dimensions(), (64, 48));
        let t = Thresholds::default();
        assert!(perf_change(10.0, 12.0, &t).1);
        assert!(!perf_change(10.0, 10.5, &t).1);
        assert!(!perf_change(1.0, 1.3, &t).1, "30% of 1 ms is under the 0.5 ms floor");
        assert!(!perf_change(10.0, 8.0, &t).1, "faster is fine");
    }

    /// Writes docs/images/build_diff_heatmap.png: the low and extreme preset screenshots and their heatmap.
    #[test]
    #[ignore]
    fn write_doc_heatmap() {
        let root = env!("CARGO_MANIFEST_DIR");
        let a = image::open(format!("{root}/docs/images/preset_low.jpg")).unwrap().to_rgb8();
        let b = match_size(&a, image::open(format!("{root}/docs/images/preset_extreme.jpg")).unwrap().to_rgb8());
        eprintln!("rmse {:.2} ssim {:.4} changed {:.3}", rmse(&a, &b), ssim(&a, &b), changed_fraction(&a, &b, 16));
        let h = heatmap(&a, &b);
        let (w, ht) = (640, 360);
        let mut out = RgbImage::new(w * 3, ht);
        for (k, img) in [&a, &b, &h].iter().enumerate() {
            let small = image::imageops::resize(*img, w, ht, image::imageops::FilterType::Triangle);
            image::imageops::replace(&mut out, &small, (k as u32 * w) as i64, 0);
        }
        out.save(format!("{root}/docs/images/build_diff_heatmap.png")).unwrap();
    }

    #[test]
    fn labels_are_safe_folder_names() {
        assert!(sanitize_label("v1.2-rc_3").is_ok());
        for bad in ["", "../x", "a/b", ".hidden", "a b"] {
            assert!(sanitize_label(bad).is_err(), "{bad}");
        }
    }
}
