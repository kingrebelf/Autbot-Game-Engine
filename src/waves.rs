//! The small waves of open water (shaders/water.wgsl `sea_slopes`): a square of sea that tiles in space and loops in
//! time, worked out once from a wind-sea spectrum. Each wave runs at its own deep-water speed, so long ones overtake
//! short ones as they do on a real lake. The shader reads it at three sizes at once.
//!
//! Every layer is one moment of the loop. rg: the slope of the surface along the tile's axes; b: its height; a: the
//! mean square of the slope, which the mips keep while the slopes themselves average out: what is lost is how rough
//! the water looks from there (the width of the sun's glitter).

use rayon::prelude::*;

/// Texels on a side, moments in the loop, waves across the tile at most.
pub const N: usize = 128;
pub const T: usize = 48;
const K: i32 = 30;
/// The tile's side (m) and the loop's length (s); at another size the clock runs by the square root of the scale.
pub const TILE_M: f32 = 24.0;
pub const LOOP_S: f32 = 12.0;

/// (kx, ky, slope amplitude, phase, cycles per loop)
fn spectrum() -> Vec<(i32, i32, f32, f32, i32)> {
    let mut out = vec![];
    let mut s = 0x9e37_79b9u32;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    let tau = std::f32::consts::TAU;
    let mut total = 0.0;
    for ky in -K..=K {
        for kx in -K..=K {
            let k = ((kx * kx + ky * ky) as f32).sqrt();
            let (r0, r1) = (rnd(), rnd());
            if !(2.0..=K as f32).contains(&k) {
                continue;
            }
            // running with the wind (+x), spread to both sides, a little against it
            let c = kx as f32 / k;
            let spread = 0.04 + if c > 0.0 { c * c } else { 0.0 };
            // the saturated part of a wind sea: every octave of wavelength adds the same steepness
            let a = (spread * -(r0.max(1e-6)).ln()).sqrt() / k;
            // deep water (9.81 k)^1/2, with the ripples' surface tension
            let w = tau * k / TILE_M;
            let f = (9.81 * w + 7.4e-5 * w * w * w).sqrt() * LOOP_S / tau;
            total += 0.5 * a * a;
            out.push((kx, ky, a, r1 * tau, f.round().max(1.0) as i32));
        }
    }
    let g = 1.0 / total.sqrt();
    for w in &mut out {
        w.2 *= g;
    }
    out
}

/// Every moment of the loop, `N` x `N` texels each, normalised to a mean square slope of 1.
pub fn tile() -> Vec<Vec<[f32; 4]>> {
    let spec = spectrum();
    let tau = std::f32::consts::TAU;
    let side = (2 * K + 1) as usize;
    let cs: Vec<(f32, f32)> = (0..N).map(|i| (tau * i as f32 / N as f32).sin_cos()).map(|(s, c)| (c, s)).collect();
    let e = |k: i32, x: usize| cs[(k * x as i32).rem_euclid(N as i32) as usize];
    (0..T)
        .into_par_iter()
        .map(|t| {
            // per wave the complex height; first along x for every ky, then along y
            let mut rows = vec![[0.0f32; 6]; side * N];
            for &(kx, ky, a, ph, f) in &spec {
                let k = ((kx * kx + ky * ky) as f32).sqrt();
                let (s, c) = (ph - tau * ((f * t as i32).rem_euclid(T as i32)) as f32 / T as f32).sin_cos();
                // slope = d/dx of A sin(k.x + p) = A k cos(..); height amplitude A = a / k (in tile radians)
                let (ux, uy, h) = (a * kx as f32 / k, a * ky as f32 / k, a / k);
                for x in 0..N {
                    let (ec, es) = e(kx, x);
                    let (re, im) = (c * ec - s * es, c * es + s * ec);
                    let r = &mut rows[(ky + K) as usize * N + x];
                    r[0] += ux * re;
                    r[1] += ux * im;
                    r[2] += uy * re;
                    r[3] += uy * im;
                    r[4] += h * re;
                    r[5] += h * im;
                }
            }
            let mut out = vec![[0.0f32; 4]; N * N];
            for y in 0..N {
                for ky in -K..=K {
                    let (ec, es) = e(ky, y);
                    let src = &rows[(ky + K) as usize * N..][..N];
                    for (o, r) in out[y * N..][..N].iter_mut().zip(src) {
                        o[0] += r[0] * ec - r[1] * es;
                        o[1] += r[2] * ec - r[3] * es;
                        o[2] += r[4] * es + r[5] * ec;
                    }
                }
            }
            for o in &mut out {
                o[3] = o[0] * o[0] + o[1] * o[1];
            }
            out
        })
        .collect()
}

pub fn texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let layers = crate::engine::frame_pool().install(tile);
    let mut data: Vec<u16> = vec![];
    let mut levels = 0;
    for l in layers {
        let mut cur = l;
        let mut n = N;
        levels = 0;
        loop {
            data.extend(cur.iter().flat_map(|t| t.map(|x| crate::raytrace::f16_bits(x) as u16)));
            levels += 1;
            if n == 1 {
                break;
            }
            let h = n / 2;
            cur = (0..h * h)
                .map(|i| {
                    let (x, y) = (i % h * 2, i / h * 2);
                    std::array::from_fn(|c| 0.25 * (cur[y * n + x][c] + cur[y * n + x + 1][c] + cur[(y + 1) * n + x][c] + cur[(y + 1) * n + x + 1][c]))
                })
                .collect();
            n = h;
        }
    }
    let desc = wgpu::TextureDescriptor {
        label: Some("water waves"),
        size: wgpu::Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: T as u32 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    device
        .create_texture_with_data(queue, &desc, wgpu::util::TextureDataOrder::LayerMajor, bytemuck::cast_slice(&data))
        .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_are_normalised_and_loop() {
        let t = tile();
        let mean = |f: &dyn Fn(&[f32; 4]) -> f32| t.iter().flatten().map(f).sum::<f32>() / (T * N * N) as f32;
        assert!((mean(&|p| p[3]) - 1.0).abs() < 0.1, "{}", mean(&|p| p[3]));
        assert!(mean(&|p| p[0]).abs() < 0.01 && mean(&|p| p[2]).abs() < 0.01);
        // the last moment leads into the first as any moment does into the next
        let step = |a: usize, b: usize| t[a].iter().zip(&t[b]).map(|(p, q)| (p[0] - q[0]).powi(2)).sum::<f32>();
        let (seam, inside) = (step(T - 1, 0), step(20, 21));
        assert!(seam < 1.5 * inside && inside < 1.5 * seam, "{seam} {inside}");
        // the slope is the height's own
        let l = &t[7];
        let k = N as f32 / std::f32::consts::TAU / 2.0;
        let err = (1..N - 1).map(|x| ((l[5 * N + x + 1][2] - l[5 * N + x - 1][2]) * k - l[5 * N + x][0]).abs()).sum::<f32>() / (N - 2) as f32;
        assert!(err < 0.25, "{err}");
    }

    #[test]
    fn the_shader_agrees_on_the_tile() {
        let src = include_str!("../shaders/water.wgsl");
        for (name, v) in [("WAVE_TILE", TILE_M), ("WAVE_LOOP", LOOP_S), ("WAVE_T", T as f32)] {
            assert!(src.contains(&format!("const {name}: f32 = {v:?};")), "{name}");
        }
    }
}
