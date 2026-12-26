//! Gullies that drain as a network (AUDIT W11). Hillsides carry gullies that run down the fall line, branch
//! uphill and join downhill, the joined ones deeper: four orders from 128 m apart down to 16 m, each a stripe
//! pattern that runs down the slope of the ground as it stands with the orders before it, so a finer gully turns
//! down the wall of the coarser one it meets and ends in its bed (the way the erosion filters of Clay John and
//! Rune Skovbo Johansen grow dendritic gullies from the gradient alone, with no flow to trace). Each order is a
//! "phasor" stripe noise: on a square lattice the four corners round a place each give a wave across the slope
//! with its own phase, and the place takes the phase of their weighted sum, so the stripes stay whole and follow
//! the slope without the lattice showing. The lattice lies in the plane of the cube face the place is on (the two
//! coordinates other than the largest), blended over 300 m at the cube's edges. Depth grows with the slope (none
//! on level ground) and with each order's spacing. The river layer applies it to the land before it cuts its
//! rivers, so gullies run down into a river valley and end on its floor. Twin: `gully` in planet.wgsl; the river
//! layer loops (procgen.rs, planet.wgsl, terrain.wgsl) call it.

use crate::procgen::{hash3, smoothstep, WPos};
use glam::{Vec2, Vec3};

/// Seed of the gully lattices (xor the body's seed).
pub const GULLY_SEED: u32 = 0x6a11e5;

/// The gullies at p, order by order (128, 64, 32 and 16 m apart): metres to add to the height. `g`: the slope of the
/// land so far, divided by the relief (metres per metre, along the ground: `erosion3g` of the hill layers). The terrain
/// draws far orders faded out (see gully_fade in planet.wgsl) and bakes them per node (gully_bake.wgsl); the orders
/// do not depend on that fade, so the bake does not depend on the camera. Twin of gully in planet.wgsl.
#[allow(clippy::unreadable_literal)]
pub fn gully(p: WPos, up: Vec3, g: Vec3, seed: u32) -> [f32; 4] {
    #[cfg(test)]
    if tests::OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return Default::default();
    }
    let s = g.length();
    // (none on level ground; full from a slope of one in ten, and no deeper past one in five)
    let st = smoothstep(0.02, 0.1, s) * s.min(0.2);
    if st <= 0.0 {
        return Default::default();
    }
    let ax = up.abs();
    let mx = ax.x.max(ax.y).max(ax.z);
    let rr = p.i.as_vec3().length();
    let mut sum = 0.0f32;
    let mut dh = [0.0f32; 4];
    for j in [0usize, 1, 2] {
        let wj = smoothstep(-300.0, 0.0, (ax[j] - mx) * rr);
        if wj <= 0.0 {
            continue;
        }
        let (a, b) = ((j + 1) % 3, (j + 2) % 3);
        let mut gg = Vec2::new(g[a], g[b]);
        let mut qo = 1.0;
        for o in [0u32, 1, 2, 3] {
            let n = 7 - o;
            let cs = (1u32 << n) as f32;
            let (c3, f3) = crate::procgen::lattice(p, 1, n, glam::IVec3::ZERO);
            let c = glam::IVec2::new(c3[a], c3[b]);
            let f = Vec2::new(f3[a], f3[b]);
            // across the slope as it stands now (the coarser orders included)
            let dir = Vec2::new(-gg.y, gg.x) / gg.length().max(1e-4);
            let u = f * f * (3.0 - 2.0 * f);
            let mut acc = Vec2::splat(0.0);
            for k in [0i32, 1, 2, 3] {
                let (ci, cj) = (k & 1, k >> 1);
                let w = (if ci == 1 { u.x } else { 1.0 - u.x }) * (if cj == 1 { u.y } else { 1.0 - u.y });
                let ph = (hash3(c.x.wrapping_add(ci), c.y.wrapping_add(cj), j as i32, seed.wrapping_add(o)) >> 8) as f32 * (1.0 / 16777216.0);
                let t = 6.2831853 * ((f - Vec2::new(ci as f32, cj as f32)).dot(dir) + ph);
                // (and its own strength: some gullies die out, so they do not run on side by side like a comb)
                let am = 0.25 + 1.5 * (ph * 7.0).fract().min(0.5);
                acc += (w * am) * Vec2::new(t.cos(), t.sin());
            }
            let m = acc.length().max(0.5);
            // (a narrow bed and broad round ribs: the root of the wave, from 0 in the bed to 1 on the rib)
            let r = (0.5 + 0.5 * acc.x / m + 0.08).sqrt();
            // (depth: a sixth of the spacing on a slope of one in five, each order 0.6 of the one before)
            let d = 0.5 * cs * st * qo;
            qo *= 0.6;
            dh[o as usize] += wj * d * (2.0 * r - 1.3);
            // (the next order runs down the slope with this one in it)
            gg += dir * (-6.2831853 * d * acc.y / (m * cs * 2.0 * r));
        }
        sum += wj;
    }
    dh.map(|h| h / sum)
}

/// Seed of the ribs' lattices (xor the body's seed).
pub const RIB_SEED: u32 = 5;

/// The spurs and valleys of a mountain the planet map lifts, as a sum of about -1.85 to 1.85: four orders of ribs from
/// 1024 m apart down to 128 m, each running down the slope of the ground as it stands with the orders before it, so
/// they branch as the gullies do (see `gully`). A rib has two straight faces that meet in a sharp crest and a sharp
/// bed. `g`: the slope of the land the map gives. Twin of ribs in planet.wgsl.
#[allow(clippy::unreadable_literal)]
pub fn ribs(p: WPos, up: Vec3, g: Vec3, seed: u32) -> f32 {
    // (on level land they have no way to run)
    let run = smoothstep(0.02, 0.10, g.length());
    if run <= 0.0 {
        return 0.0;
    }
    let ax = up.abs();
    let mx = ax.x.max(ax.y).max(ax.z);
    let rr = p.i.as_vec3().length();
    let (mut sum, mut h) = (0.0f32, 0.0f32);
    for j in [0usize, 1, 2] {
        let wj = smoothstep(-300.0, 0.0, (ax[j] - mx) * rr);
        if wj <= 0.0 {
            continue;
        }
        let (a, b) = ((j + 1) % 3, (j + 2) % 3);
        let mut gg = Vec2::new(g[a], g[b]);
        let mut q = 1.0;
        for o in [0u32, 1, 2, 3] {
            let n = 10 - o;
            let cs = (1u32 << n) as f32;
            let (c3, f3) = crate::procgen::lattice(p, 1, n, glam::IVec3::ZERO);
            let c = glam::IVec2::new(c3[a], c3[b]);
            let f = Vec2::new(f3[a], f3[b]);
            let dir = Vec2::new(-gg.y, gg.x) / gg.length().max(1e-4);
            let u = f * f * (3.0 - 2.0 * f);
            let mut acc = Vec2::ZERO;
            for k in [0i32, 1, 2, 3] {
                let (ci, cj) = (k & 1, k >> 1);
                let w = (if ci == 1 { u.x } else { 1.0 - u.x }) * (if cj == 1 { u.y } else { 1.0 - u.y });
                let ph = (hash3(c.x.wrapping_add(ci), c.y.wrapping_add(cj), j as i32, seed.wrapping_add(o)) >> 8) as f32 * (1.0 / 16777216.0);
                let t = 6.2831853 * ((f - Vec2::new(ci as f32, cj as f32)).dot(dir) + ph);
                let am = 0.4 + 1.2 * (ph * 7.0).fract().min(0.5);
                acc += (w * am) * Vec2::new(t.cos(), t.sin());
            }
            // (the phase: 0 on the crest, pi in the bed; the ribs die away where the corners' waves cancel)
            let al = acc.length();
            let ph = acc.y.atan2(acc.x);
            let k = (al / 0.35).min(1.0);
            h += wj * q * k * (1.0 - 0.63661977 * ph.abs());
            // (the next order turns with this one's faces, by a fixed share and smoothly over its crest and bed: by the
            // slope as it is they would spin round within a few metres where the land is gentle, and tear the ground)
            gg -= dir * (0.45 * gg.length() * k * acc.y / al.max(1e-6));
            q *= 0.55;
        }
        sum += wj;
    }
    run * h / sum
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// The ground the graphics card draws on a mapped mountain (range_shape in planet.wgsl) is the ground the walker
    /// stands on (procgen::range_shape), point for point.
    #[test]
    fn gpu_ribs_match_the_cpu() {
        use wgpu::util::DeviceExt;
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })) else {
            eprintln!("no GPU adapter: GPU parity not checked");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: wgpu::Limits::default(), experimental_features: wgpu::ExperimentalFeatures::disabled(), memory_hints: wgpu::MemoryHints::Performance, trace: wgpu::Trace::Off })).unwrap();
        let entry = r#"
struct RibIn { i: vec4i, f: vec4f, g: vec4f };
@group(1) @binding(0) var<storage, read> rib_in: array<RibIn>;
@group(1) @binding(1) var<storage, read_write> rib_out: array<f32>;
@compute @workgroup_size(64) fn rib_parity(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= arrayLength(&rib_in)) { return; }
    let q = rib_in[id.x];
    g_lmin = 0.0;
    rib_out[id.x] = range_shape(WPos(q.i.xyz, q.f.xyz), normalize(vec3f(q.i.xyz) + q.f.xyz), 3u, q.f.w, q.g.w, q.g.xyz);
}
"#;
        let src = format!("{}\n{}\n{}\n{entry}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("rib parity"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &m, entry_point: Some("rib_parity"), compilation_options: Default::default(), cache: None });
        let rnd = |k: i32, j: i32| crate::procgen::hashf3(k, j, 0, 77);
        let (mut input, mut want): (Vec<[u32; 12]>, Vec<f32>) = (vec![], vec![]);
        for k in 0..4096 {
            let d = glam::DVec3::new(rnd(k, 0) as f64 - 0.5, rnd(k, 1) as f64 - 0.5, rnd(k, 2) as f64 - 0.5).normalize();
            let p = WPos::from_d(d * 320_000.0);
            let up = (p.i.as_vec3() + p.f).normalize();
            let (t1, t2) = crate::procgen::tangent_basis(up);
            let g = (t1 * (rnd(k, 3) - 0.5) + t2 * (rnd(k, 4) - 0.5)) * 0.9;
            let (mtn, above) = ((1400.0 * rnd(k, 5) - 300.0).max(-20.0), 120.0 + 1500.0 * rnd(k, 6));
            want.push(crate::procgen::range_shape(p, up, 3, mtn, above, g));
            input.push([p.i.x as u32, p.i.y as u32, p.i.z as u32, 0, p.f.x.to_bits(), p.f.y.to_bits(), p.f.z.to_bits(), mtn.to_bits(), g.x.to_bits(), g.y.to_bits(), g.z.to_bits(), above.to_bits()]);
        }
        let size = (want.len() * 4) as u64;
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&input), usage: wgpu::BufferUsages::STORAGE });
        let ob = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(1), entries: &[wgpu::BindGroupEntry { binding: 0, resource: ib.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: ob.as_entire_binding() }] });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipe);
            pass.set_bind_group(1, &g1, &[]);
            pass.dispatch_workgroups((want.len() as u32).div_ceil(64), 1, 1);
        }
        enc.copy_buffer_to_buffer(&ob, 0, &read, 0, size);
        queue.submit(Some(enc.finish()));
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let got: Vec<f32> = bytemuck::cast_slice(&slice.get_mapped_range().expect("map")).to_vec();
        let mut off: Vec<f32> = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).collect();
        off.sort_by(f32::total_cmp);
        println!("ribs, GPU against CPU over {} places: half within {} m, all within {} m", off.len(), off[off.len() / 2], off[off.len() - 1]);
        // (a place right on a bed's line may fall to either side of it: the two sides are level there, but a finer
        // rib then starts from the other slope)
        assert!(off[off.len() * 99 / 100] < 0.5, "GPU and CPU disagree: {} m", off[off.len() * 99 / 100]);
        let (lo, hi) = want.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(lo < -200.0 && hi > 100.0, "ribs from {lo} to {hi} m");
    }

    /// The ribs never tear the ground: a hand's breadth on, the height is the same but for a slope one can name.
    #[test]
    fn ribs_do_not_tear() {
        let rnd = |k: i32, j: i32| crate::procgen::hashf3(k, j, 0, 78);
        let mut worst = (0.0f32, 0);
        for k in 0..400 {
            let d = glam::DVec3::new(rnd(k, 0) as f64 - 0.5, rnd(k, 1) as f64 - 0.5, rnd(k, 2) as f64 - 0.5).normalize();
            let up = d.as_vec3();
            let (t1, t2) = crate::procgen::tangent_basis(up);
            let g = (t1 * (rnd(k, 3) - 0.5) + t2 * (rnd(k, 4) - 0.5)) * 0.9;
            // (a kilometre's walk across the slope, 0.25 m a step)
            let way = t1 * rnd(k, 5) + t2 * (1.0 - rnd(k, 5));
            let at = |i: i32| {
                let p = WPos::from_d(d * 320_000.0 + (way * (0.25 * i as f32)).as_dvec3());
                150.0 * ribs(p, up, g, 9)
            };
            let mut last = at(0);
            for i in 1..4000 {
                let h = at(i);
                if (h - last).abs() > worst.0 {
                    worst = ((h - last).abs(), k);
                }
                last = h;
            }
        }
        println!("largest step in 0.25 m: {} m (walk {})", worst.0, worst.1);
        assert!(worst.0 < 1.5, "the ground tears: {} m in 0.25 m on walk {}", worst.0, worst.1);
    }

    /// A hillshade of the default planet round a place, with and without the gullies (CX, CZ in the site frame,
    /// SIZE metres across, PX pixels): out/gully_on.png, out/gully_off.png. `cargo test --release gully_map -- --ignored`
    #[test]
    #[ignore]
    fn gully_map() {
        use crate::universe::{Cosmos, Universe};
        let mut cosmos = Cosmos::build(Universe::default_system(1337, 320_000.0), 1337, 40.0).unwrap();
        let home = cosmos.home;
        let sp = match cosmos.bodies[home].def.spawn {
            Some(sp) => sp,
            None => cosmos.pick_spawn(home),
        };
        cosmos.bodies[home].def.spawn = Some(sp);
        let site = cosmos.site(home, sp[0], sp[1]);
        let body = cosmos.bodies[home].data.clone();
        let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
        let (cx, cz, size, px) = (env("CX", -41000.0), env("CZ", -63000.0), env("SIZE", 2048.0), env("PX", 512.0) as u32);
        std::fs::create_dir_all("out").unwrap();
        let mut prev: Vec<f32> = vec![];
        for (off, name) in [(true, "off"), (false, "on")] {
            OFF.store(off, std::sync::atomic::Ordering::Relaxed);
            let st = size / px as f64;
            let n = px as usize + 1;
            let mut hs = vec![0.0f32; n * n];
            for zi in 0..n {
                for xi in 0..n {
                    let dir = site.dir(cx - size / 2.0 + xi as f64 * st, cz - size / 2.0 + zi as f64 * st);
                    hs[zi * n + xi] = body.height_river(WPos::from_d(dir * body.radius), dir.as_vec3(), crate::procgen::Stamps::none()).0;
                }
            }
            let img = image::RgbImage::from_fn(px, px, |x, y| {
                let (x, y) = (x as usize, y as usize);
                let h = hs[y * n + x];
                let dx = (hs[y * n + x + 1] - h) / st as f32;
                let dz = (hs[(y + 1) * n + x] - h) / st as f32;
                let nn = Vec3::new(-dx, 1.0, -dz).normalize();
                let l = nn.dot(Vec3::new(-0.5, 0.7, -0.5).normalize()).max(0.0);
                let c = if h < 40.0 { [60.0, 90.0, 160.0] } else { [200.0, 190.0, 150.0] };
                image::Rgb([(c[0] * l) as u8, (c[1] * l) as u8, (c[2] * l) as u8])
            });
            img.save(format!("out/gully_{name}.png")).unwrap();
            let hmin = hs.iter().cloned().fold(f32::MAX, f32::min);
            let hmax = hs.iter().cloned().fold(f32::MIN, f32::max);
            println!("{name}: heights {hmin:.1}..{hmax:.1}");
            if !prev.is_empty() {
                let d: Vec<f32> = hs.iter().zip(&prev).map(|(a, b)| (a - b).abs()).collect();
                let big = d.iter().filter(|x| **x > 1.0).count() as f32 / d.len() as f32;
                println!("gullies: mean {:.2} m, max {:.1} m, share over 1 m {:.2}", d.iter().sum::<f32>() / d.len() as f32, d.iter().cloned().fold(0.0, f32::max), big);
            }
            prev = hs.clone();
        }
        OFF.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
