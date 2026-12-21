//! Tests for the procedural world functions (noise.rs) and tile generation
//! (forest.rs). They live in their own file so the modules under test can be
//! reworked without merge conflicts here.
//!
//! The world is generated, never stored: these functions ARE the save format.
//! A change in their output moves every tree and hill in every saved scene, so
//! the golden values below must only change on purpose.

use crate::forest::{generate_tile, TileKey, TILE_CAP};
use crate::noise::*;
use glam::Vec2;

fn world() -> WorldParams {
    WorldParams { seed: 1337, size: 80_000.0, water_level: 40.0 }
}

fn stamp(kind: f32, height: f32) -> Stamp {
    Stamp { x: 100.0, z: 200.0, radius: 30.0, height, kind, falloff: 10.0, _pad0: 0.0, _pad1: 0.0 }
}

#[test]
fn hash_is_deterministic_and_well_spread() {
    assert_eq!(hash2(0, 0, 0), hash2(0, 0, 0));
    assert_ne!(hash2(1, 0, 0), hash2(0, 1, 0), "x and y are not interchangeable");
    assert_ne!(hash2(0, 0, 1), hash2(0, 0, 2), "the seed matters");
    assert_ne!(hash2(-3, 2, 7), hash2(3, 2, 7), "negative cells differ from positive ones");
    // hashf stays in [0, 1) and averages near one half
    let mut sum = 0.0f64;
    let mut buckets = [0u32; 10];
    let n = 20_000;
    for i in 0..n {
        let v = hashf(i % 173 - 86, i / 173 - 57, 42);
        assert!((0.0..1.0).contains(&v), "{v}");
        sum += v as f64;
        buckets[(v * 10.0) as usize] += 1;
    }
    assert!((sum / n as f64 - 0.5).abs() < 0.02);
    for b in buckets {
        assert!((b as f64 - n as f64 / 10.0).abs() < n as f64 * 0.02, "uneven distribution: {buckets:?}");
    }
}

#[test]
fn golden_values_have_not_drifted() {
    // integer hash: exact on every platform
    assert_eq!(hash2(0, 0, 0), GOLDEN_HASH[0]);
    assert_eq!(hash2(1, 2, 3), GOLDEN_HASH[1]);
    assert_eq!(hash2(-5, 9, 1337), GOLDEN_HASH[2]);
    // float results: allow for differences in fused multiply-add between CPUs
    let w = world();
    let pts = [Vec2::new(0.0, 0.0), Vec2::new(200.0, 300.0), Vec2::new(-1234.5, 987.25), Vec2::new(15_000.0, -22_000.0)];
    for (p, want) in pts.iter().zip(GOLDEN_HEIGHT) {
        let h = terrain_height(*p, &w, &[]);
        assert!((h - want).abs() < 0.05, "terrain_height({p}) = {h}, expected {want}");
    }
}
const GOLDEN_HASH: [u32; 3] = [0, 152338128, 1174945866];
const GOLDEN_HEIGHT: [f32; 4] = [89.90048, 50.76993, 218.50246, 692.032];

#[test]
fn noise_is_bounded_and_repeatable() {
    for i in 0..2000 {
        let p = Vec2::new(i as f32 * 0.37 - 300.0, i as f32 * -0.91 + 120.0);
        let v = vnoise_d(p, 5);
        assert!((-1.0..=1.0).contains(&v.x), "value noise out of range: {}", v.x);
        assert_eq!(v, vnoise_d(p, 5));
        let f = fbm(p, 5, 9);
        // "roughly [-1, 1]": the normalisation overshoots a little
        assert!(f.abs() <= 2.0, "fbm out of range: {f}");
        assert_eq!(f, fbm(p, 5, 9));
        assert!(erosion_fbm(p, 6, 9).is_finite());
    }
    assert_ne!(fbm(Vec2::new(3.3, 4.4), 4, 1), fbm(Vec2::new(3.3, 4.4), 4, 2));
}

#[test]
fn noise_derivative_matches_finite_differences() {
    for i in 0..200 {
        let p = Vec2::new(i as f32 * 0.173 + 0.31, i as f32 * 0.291 - 7.77);
        let v = vnoise_d(p, 3);
        let e = 1e-3;
        let dx = (vnoise_d(p + Vec2::X * e, 3).x - vnoise_d(p - Vec2::X * e, 3).x) / (2.0 * e);
        let dy = (vnoise_d(p + Vec2::Y * e, 3).x - vnoise_d(p - Vec2::Y * e, 3).x) / (2.0 * e);
        assert!((v.y - dx).abs() < 0.03 && (v.z - dy).abs() < 0.03, "at {p}: analytic ({}, {}) vs numeric ({dx}, {dy})", v.y, v.z);
    }
}

#[test]
fn smoothstep_edges() {
    assert_eq!(smoothstep(0.0, 1.0, -5.0), 0.0);
    assert_eq!(smoothstep(0.0, 1.0, 5.0), 1.0);
    assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
    assert_eq!(smoothstep(10.0, 20.0, 10.0), 0.0);
}

#[test]
fn terrain_is_continuous_and_seeded() {
    let w = world();
    for i in 0..300 {
        let p = Vec2::new(i as f32 * 211.3 - 30_000.0, i as f32 * -157.9 + 25_000.0);
        let h = terrain_height(p, &w, &[]);
        assert!(h.is_finite() && (-500.0..3000.0).contains(&h), "height {h} at {p}");
        // no cliffs taller than the step: the ground can be walked on
        let h2 = terrain_height(p + Vec2::new(0.25, 0.25), &w, &[]);
        assert!((h - h2).abs() < 2.0, "discontinuity at {p}: {h} vs {h2}");
        let n = terrain_normal(p, &w, &[], 1.0);
        assert!((n.length() - 1.0).abs() < 1e-4 && n.y > 0.0, "normal {n} at {p}");
    }
    let p = Vec2::new(321.0, -654.0);
    assert_eq!(terrain_height(p, &w, &[]), terrain_height(p, &w, &[]));
    let other = WorldParams { seed: 1338, ..w };
    assert_ne!(terrain_height(p, &w, &[]), terrain_height(p, &other, &[]));
}

#[test]
fn the_world_ends_in_ocean() {
    let w = world();
    for p in [Vec2::new(60_000.0, 0.0), Vec2::new(0.0, -60_000.0), Vec2::new(-70_000.0, 70_000.0)] {
        let h = terrain_height(p, &w, &[]);
        assert!(h < w.water_level, "outside the world the ground is under water (got {h} at {p})");
        assert_eq!(forest_density(p, h, 0.0, &w), 0.0, "no forest outside the world");
    }
}

#[test]
fn stamps_edit_the_ground() {
    let w = world();
    let c = Vec2::new(100.0, 200.0);
    let base = terrain_height(c, &w, &[]);
    // flatten: exact inside the radius, untouched beyond radius + falloff, blended between
    let flat = [stamp(0.0, 77.0)];
    assert_eq!(terrain_height(c, &w, &flat), 77.0);
    assert_eq!(terrain_height(c + Vec2::new(29.0, 0.0), &w, &flat), 77.0);
    let far = c + Vec2::new(41.0, 0.0);
    assert_eq!(terrain_height(far, &w, &flat), terrain_height(far, &w, &[]));
    let mid = c + Vec2::new(35.0, 0.0);
    let (lo, hi) = (77.0f32.min(terrain_height(mid, &w, &[])), 77.0f32.max(terrain_height(mid, &w, &[])));
    let m = terrain_height(mid, &w, &flat);
    assert!(m >= lo - 1e-3 && m <= hi + 1e-3, "the blend ring stays between the two heights");
    // raise adds, negative lowers
    assert!((terrain_height(c, &w, &[stamp(1.0, 12.0)]) - (base + 12.0)).abs() < 1e-3);
    assert!((terrain_height(c, &w, &[stamp(1.0, -4.0)]) - (base - 4.0)).abs() < 1e-3);
    // clear (kind 2) only removes vegetation; the height is as before
    // (apply_stamps treats every kind >= 0.5 as "raise", and clear stamps carry height 0)
    assert_eq!(terrain_height(c, &w, &[stamp(2.0, 0.0)]), base);
    // edits apply in order
    assert!((terrain_height(c, &w, &[stamp(0.0, 50.0), stamp(1.0, 5.0)]) - 55.0).abs() < 1e-4);
    // a zero falloff must not divide by zero
    let hard = Stamp { falloff: 0.0, ..stamp(0.0, 60.0) };
    assert!(terrain_height(c + Vec2::new(30.0, 0.0), &w, &[hard]).is_finite());
}

#[test]
fn forest_density_is_a_probability() {
    let w = world();
    for i in 0..500 {
        let p = Vec2::new(i as f32 * 97.1 - 20_000.0, i as f32 * 61.7 - 15_000.0);
        let h = terrain_height(p, &w, &[]);
        let n = terrain_normal(p, &w, &[], 1.0);
        let d = forest_density(p, h, 1.0 - n.y, &w);
        assert!((0.0..=1.0).contains(&d), "density {d}");
        if h < w.water_level {
            assert_eq!(d, 0.0, "no trees under water");
        }
        let c = conifer_factor(p, h, &w);
        assert!((0.0..=1.0).contains(&c));
    }
    assert_eq!(forest_density(Vec2::ZERO, 100.0, 0.9, &w), 0.0, "no trees on cliffs");
    assert_eq!(forest_density(Vec2::ZERO, 2000.0, 0.0, &w), 0.0, "no trees above the tree line");
}

// Vegetation tiles live on the planet: a cube face cell at a fixed quadtree depth,
// instances stored relative to the tile's own tangent frame.
fn test_body(seed: u32) -> crate::procgen::BodyData {
    let (t, b) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
    crate::procgen::BodyData::compile("t", 320_000.0, seed, &t, &b).unwrap()
}

/// (depth, cells per tile edge) giving roughly the engine's tile and cell sizes.
const TILE_LAYERS: [(u8, u32, u32); 2] = [(0, 12, 29), (1, 13, 29)];

fn land_tiles(body: &crate::procgen::BodyData, layer: u8, depth: u32) -> Vec<TileKey> {
    // tiles around points of the face that are above the sea
    let n = 1u32 << depth;
    let mut out = vec![];
    for k in 0..4000u32 {
        let (x, y) = (k.wrapping_mul(2_654_435_761u32.wrapping_mul(k + 1)) % n, k.wrapping_mul(40_503).wrapping_add(17) % n);
        let geo = crate::forest::tile_geo(2, depth, x, y, body.radius);
        if body.height_dir(geo.origin.normalize(), crate::procgen::Stamps::none()) > body.sea_level + 5.0 {
            out.push(TileKey { layer, face: 2, x, y });
            if out.len() == 4 {
                break;
            }
        }
    }
    out
}

#[test]
fn tiles_are_deterministic_bounded_and_inside_their_square() {
    let body = test_body(1337);
    let mut total = 0;
    for (layer, depth, cells) in TILE_LAYERS {
        let keys = land_tiles(&body, layer, depth);
        assert!(!keys.is_empty(), "no land tiles found");
        for key in keys {
            let a = generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none());
            let b = generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none());
            assert_eq!(a.len(), b.len());
            assert!(a.iter().zip(&b).all(|(p, q)| p.pos == q.pos && p.packed == q.packed), "tile {key:?} is not deterministic");
            assert!(a.len() <= TILE_CAP);
            total += a.len();
            let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, body.radius);
            let arc = crate::terrain::face_arc(body.radius) / (1u64 << depth) as f64;
            for inst in &a {
                let local = glam::Vec3::from(inst.pos).as_dvec3();
                let p = geo.origin + geo.frame * local;
                assert!((glam::DVec2::new(local.x, local.z).length()) < arc * 1.6, "instance far outside tile {key:?}");
                assert!(p.length() - body.radius > body.sea_level as f64 - 1.0, "vegetation under water");
                assert!((inst.arch() as usize) < crate::treegen::ARCH_COUNT);
                assert!(inst.scale() >= 0.25 && inst.scale() <= 4.0);
            }
        }
    }
    assert!(total > 100, "the sample land tiles should hold vegetation (got {total})");
    // a different seed gives a different forest
    let key = land_tiles(&body, 1, 13)[0];
    let a = generate_tile(key, 13, 29, &body, crate::procgen::Stamps::none());
    let b = generate_tile(key, 13, 29, &test_body(7), crate::procgen::Stamps::none());
    assert!(a.len() != b.len() || a.iter().zip(&b).any(|(p, q)| p.pos != q.pos));
}

#[test]
fn clear_and_flatten_stamps_remove_vegetation() {
    use crate::procgen::{Stamp as PStamp, WPos};
    let body = test_body(1337);
    let (depth, cells) = (13, 29);
    let key = land_tiles(&body, 1, depth).into_iter().find(|k| generate_tile(*k, depth, cells, &body, crate::procgen::Stamps::none()).len() > 20).expect("a vegetated tile");
    let before = generate_tile(key, depth, cells, &body, crate::procgen::Stamps::none());
    let geo = crate::forest::tile_geo(key.face as usize, depth, key.x, key.y, body.radius);
    let centre = geo.origin.normalize() * body.radius;
    let clear = PStamp { road: None, center: WPos::from_d(centre), radius: 400.0, height: 0.0, kind: 2.0, falloff: 0.0 };
    assert!(generate_tile(key, depth, cells, &body, &crate::procgen::Stamps::new(vec![clear])).is_empty());
    let small = PStamp { radius: 10.0, ..clear };
    let after = generate_tile(key, depth, cells, &body, &crate::procgen::Stamps::new(vec![small]));
    assert!(after.len() <= before.len());
    assert!(after.iter().all(|i| glam::Vec2::new(i.pos[0], i.pos[2]).length() >= 9.0));
}

#[test]
fn instance_packing_round_trips() {
    use crate::forest::Instance;
    for (arch, rot, scale) in [(0u32, 0.0f32, 1.0f32), (6, 0.5, 0.4), (3, 0.999, 3.9), (1, 0.25, 2.2)] {
        let i = Instance::new(glam::Vec3::new(1.0, 2.0, 3.0), arch, rot, scale);
        assert_eq!(i.arch(), arch);
        // scale is logarithmic in 64 steps: within 2.3 % and exactly what quantize_scale promises
        assert!((i.scale() / scale - 1.0).abs() < 0.023, "{} vs {scale}", i.scale());
        assert_eq!(i.scale(), Instance::quantize_scale(scale));
        assert!((i.yaw() / std::f32::consts::TAU - rot).abs() <= 1.0 / 64.0);
        assert_eq!(i.tilt(), glam::Vec2::ZERO);
        assert_eq!(i.pos, [1.0, 2.0, 3.0]);
    }
    // ground tilt: within half a step (1 cm per metre), zero exact, fields do not bleed into each other
    for (tx, tz) in [(0.0f32, 0.0f32), (0.4663, -0.2), (-1.1, 1.26), (0.013, -0.007)] {
        let i = Instance::tilted(glam::Vec3::ZERO, 25, 0.7, 1.3, glam::Vec2::new(tx, tz));
        assert!((i.tilt().x - tx).abs() <= 0.0101 && (i.tilt().y - tz).abs() <= 0.0101, "{:?} vs {tx} {tz}", i.tilt());
        assert_eq!(i.arch(), 25);
        assert_eq!(i.scale(), Instance::quantize_scale(1.3));
    }
    // out-of-range values are clamped, not wrapped into another field
    let big = Instance::tilted(glam::Vec3::ZERO, 2, 0.0, 100.0, glam::Vec2::new(9.0, -9.0));
    assert_eq!(big.arch(), 2);
    assert!((big.scale() - 4.0).abs() < 0.01);
    assert!((big.tilt().x - 1.26).abs() < 1e-4 && (big.tilt().y + 1.26).abs() < 1e-4);
    assert_eq!(Instance::new(glam::Vec3::ZERO, 2, 0.0, -5.0).scale(), 0.25);
}

/// Prints the golden values; run with `cargo test print_golden -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_golden() {
    println!("HASH [{}, {}, {}]", hash2(0, 0, 0), hash2(1, 2, 3), hash2(-5, 9, 1337));
    let w = world();
    for p in [Vec2::new(0.0, 0.0), Vec2::new(200.0, 300.0), Vec2::new(-1234.5, 987.25), Vec2::new(15_000.0, -22_000.0)] {
        println!("HEIGHT {:?}", terrain_height(p, &w, &[]));
    }
}
