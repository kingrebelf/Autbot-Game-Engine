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

/// The gullies at p: (metres to add to the height, the gradient of that per metre, body space, along the ground).
/// `g`: the slope of the land so far (metres per metre, along the ground: `erosion3g` of the hill layers),
/// `lmin`: the detail limit (0: every order; orders whose spacing is under twice it fade out).
/// Twin of gully in planet.wgsl.
#[allow(clippy::unreadable_literal)]
pub fn gully(p: WPos, up: Vec3, g: Vec3, lmin: f32, seed: u32) -> (f32, Vec3) {
    #[cfg(test)]
    if tests::OFF.load(std::sync::atomic::Ordering::Relaxed) {
        return Default::default();
    }
    let s = g.length();
    // (none on level ground; full from a slope of one in ten, and no deeper past one in five)
    let st = smoothstep(0.02, 0.1, s) * s.min(0.2);
    if st <= 0.0 {
        return (0.0, Vec3::ZERO);
    }
    let ax = up.abs();
    let mx = ax.x.max(ax.y).max(ax.z);
    let rr = p.i.as_vec3().length();
    let mut sum = 0.0f32;
    let mut dh = 0.0f32;
    let mut dg = Vec3::splat(0.0);
    for j in [0usize, 1, 2] {
        let wj = smoothstep(-300.0, 0.0, (ax[j] - mx) * rr);
        if wj <= 0.0 {
            continue;
        }
        let (a, b) = ((j + 1) % 3, (j + 2) % 3);
        let mut gg = Vec2::new(g[a], g[b]);
        let mut hj = 0.0f32;
        let mut gj = Vec2::splat(0.0);
        let mut qo = 1.0;
        for o in [0u32, 1, 2, 3] {
            let n = 7 - o;
            let cs = (1u32 << n) as f32;
            let mut wo = 1.0;
            if lmin > 0.0 {
                wo = (cs / lmin - 2.0).clamp(0.0, 1.0);
            }
            if wo <= 0.0 {
                break;
            }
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
            let d = 0.5 * cs * st * wo * qo;
            qo *= 0.6;
            hj += d * (2.0 * r - 1.3);
            let go = dir * (-6.2831853 * d * acc.y / (m * cs * 2.0 * r));
            gj += go;
            gg += go;
        }
        sum += wj;
        dh += wj * hj;
        dg += wj * back(gj, a, b);
    }
    let dg = dg / sum;
    (dh / sum, dg - up * dg.dot(up))
}

/// The face plane's two components back in 3D (gully_back in planet.wgsl).
fn back(v: Vec2, a: usize, b: usize) -> Vec3 {
    let mut e = Vec3::ZERO;
    e[a] = v.x;
    e[b] = v.y;
    e
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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
                    hs[zi * n + xi] = body.height_river(WPos::from_d(dir * body.radius), dir.as_vec3(), &[]).0;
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
