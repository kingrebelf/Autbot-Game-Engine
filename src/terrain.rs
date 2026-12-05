//! CDLOD quadtree selection for the procedural terrain.

use crate::noise::{self, Stamp, WorldParams};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};
use std::collections::HashMap;

pub const GRID: u32 = 32;
pub const LEAF: f32 = 32.0;
pub const LEVELS: u32 = 12; // root = 32 * 2^12 = 131 km
pub const RANGE_MULT: f32 = 6.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Node {
    pub origin: [f32; 2],
    pub size: f32,
    pub morph_start: f32,
    pub morph_end: f32,
    pub level: f32,
    pub _pad: [f32; 2],
}

pub struct Terrain {
    bounds: HashMap<(u32, i32, i32), (f32, f32)>,
    pub nodes: Vec<Node>,
}

impl Terrain {
    pub fn new() -> Self {
        Terrain { bounds: HashMap::new(), nodes: vec![] }
    }

    pub fn clear_cache(&mut self) {
        self.bounds.clear();
    }

    /// Height range (lo, hi) of a selected node, if it is still in the cache.
    pub fn cached_bounds(&self, n: &Node) -> Option<(f32, f32)> {
        let (ix, iz) = ((n.origin[0] / n.size).round() as i32, (n.origin[1] / n.size).round() as i32);
        self.bounds.get(&(n.level as u32, ix, iz)).copied()
    }

    fn range(level: u32) -> f32 {
        LEAF * (1u32 << level) as f32 * RANGE_MULT
    }

    fn node_bounds(&mut self, level: u32, ix: i32, iz: i32, w: &WorldParams, stamps: &[Stamp]) -> (f32, f32) {
        if let Some(b) = self.bounds.get(&(level, ix, iz)) {
            return *b;
        }
        let size = LEAF * (1u32 << level) as f32;
        let o = Vec2::new(ix as f32 * size, iz as f32 * size);
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for j in 0..=2 {
            for i in 0..=2 {
                let h = noise::terrain_height(o + Vec2::new(i as f32, j as f32) * size * 0.5, w, stamps);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let margin = 25.0 + size * 0.12;
        let b = (lo - margin, hi + margin + 25.0);
        if self.bounds.len() > 200_000 {
            self.bounds.clear();
        }
        self.bounds.insert((level, ix, iz), b);
        b
    }

    pub fn select(&mut self, cam: Vec3, frustum: &[Vec4; 6], w: &WorldParams, stamps: &[Stamp]) {
        self.nodes.clear();
        let root_level = LEVELS - 1;
        let root_size = LEAF * (1u32 << root_level) as f32;
        // 2x2 roots centred on the origin
        for iz in -1..1 {
            for ix in -1..1 {
                let _ = root_size;
                self.visit(root_level, ix, iz, cam, frustum, w, stamps);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(&mut self, level: u32, ix: i32, iz: i32, cam: Vec3, frustum: &[Vec4; 6], w: &WorldParams, stamps: &[Stamp]) {
        let size = LEAF * (1u32 << level) as f32;
        let (lo, hi) = self.node_bounds(level, ix, iz, w, stamps);
        let bmin = Vec3::new(ix as f32 * size, lo, iz as f32 * size);
        let bmax = Vec3::new(bmin.x + size, hi, bmin.z + size);
        // frustum test (camera-relative planes)
        for p in frustum {
            let n = p.truncate();
            let v = Vec3::new(
                if n.x >= 0.0 { bmax.x } else { bmin.x },
                if n.y >= 0.0 { bmax.y } else { bmin.y },
                if n.z >= 0.0 { bmax.z } else { bmin.z },
            ) - cam;
            if n.dot(v) + p.w < 0.0 {
                return;
            }
        }
        let closest = cam.clamp(bmin, bmax);
        let dist = closest.distance(cam);
        if level == 0 || dist > Self::range(level - 1) {
            let r = Self::range(level);
            let morph_end = r * 0.98;
            let morph_start = r * 0.8;
            self.nodes.push(Node {
                origin: [bmin.x, bmin.z],
                size,
                morph_start,
                morph_end,
                level: level as f32,
                _pad: [0.0; 2],
            });
            return;
        }
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.visit(level - 1, ix * 2 + dx, iz * 2 + dz, cam, frustum, w, stamps);
        }
    }
}
