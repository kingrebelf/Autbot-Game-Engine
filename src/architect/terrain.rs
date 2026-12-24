//! The ground the generators build on. The engine implements `Ground` over its
//! procedural planet; tests use the analytic terrains below. `HeightCache`
//! samples any ground once onto a grid so routing does not re-evaluate noise.

use glam::Vec2;

pub trait Ground {
    fn height(&self, x: f32, z: f32) -> f32;
    fn water_level(&self) -> f32;
    /// Level of the water surface at a point: the sea, or a river running above it.
    fn water_at(&self, _x: f32, _z: f32) -> f32 {
        self.water_level()
    }
    /// Height and water level together (one terrain evaluation where the ground can do both).
    fn height_water(&self, x: f32, z: f32) -> (f32, f32) {
        (self.height(x, z), self.water_at(x, z))
    }
    fn is_water(&self, x: f32, z: f32) -> bool {
        self.height(x, z) < self.water_at(x, z)
    }
    /// Fill a square grid of `n` x `n` points (row-major, `cell` apart from `origin`) with height and water
    /// level. Grounds that can be evaluated from several threads override this: a town's grid is up to
    /// 1.4 million terrain evaluations, by far the largest part of planning one.
    fn fill_grid(&self, origin: Vec2, cell: f32, n: usize, h: &mut [f32], w: &mut [f32]) {
        for j in 0..n {
            for i in 0..n {
                (h[j * n + i], w[j * n + i]) = self.height_water(origin.x + i as f32 * cell, origin.y + j as f32 * cell);
            }
        }
    }
    fn slope_deg(&self, x: f32, z: f32) -> f32 {
        let e = 1.0;
        let dx = (self.height(x + e, z) - self.height(x - e, z)) / (2.0 * e);
        let dz = (self.height(x, z + e) - self.height(x, z - e)) / (2.0 * e);
        (dx * dx + dz * dz).sqrt().atan().to_degrees()
    }
}

pub struct Flat {
    pub h: f32,
    pub water: f32,
}

impl Ground for Flat {
    fn height(&self, _x: f32, _z: f32) -> f32 {
        self.h
    }
    fn water_level(&self) -> f32 {
        self.water
    }
}

/// Rolling hills with a meandering river and a ridge: a varied test bed.
pub struct Valley {
    pub seed: u64,
    pub relief: f32,
}

impl Ground for Valley {
    fn height(&self, x: f32, z: f32) -> f32 {
        let n = |f: f32, s: u64| super::geom::value_noise(x * f, z * f, self.seed ^ s) * 2.0 - 1.0;
        let hills = n(1.0 / 900.0, 1) * 0.6 + n(1.0 / 350.0, 2) * 0.3 + n(1.0 / 120.0, 3) * 0.1;
        // the river meanders north-south about x = 350 sin(z / 700)
        let cx = 350.0 * (z / 700.0).sin() - 600.0;
        let d = (x - cx).abs();
        let channel = if d < 25.0 { -6.0 + d * 0.12 } else { -3.0 + ((d - 25.0) / 400.0).min(1.0) * 3.0 };
        let ridge = ((x - 900.0) / 600.0).clamp(-1.0, 1.0);
        let ridge = (1.0 - ridge * ridge) * 0.8;
        50.0 + channel * 2.0 + (hills + ridge) * self.relief + (d.min(800.0) / 800.0) * 6.0
    }
    fn water_level(&self) -> f32 {
        40.0
    }
}

/// A coast for the tests of ports: land to the south, a bay in the shore, the sea deepening to the north.
pub struct Coast {
    pub seed: u64,
    pub relief: f32,
}

impl Ground for Coast {
    fn height(&self, x: f32, z: f32) -> f32 {
        let n = |f: f32, s: u64| super::geom::value_noise(x * f, z * f, self.seed ^ s) * 2.0 - 1.0;
        let bay = 700.0 * (-(x / 900.0).powi(2)).exp();
        let shore = z - bay + n(1.0 / 700.0, 1) * 160.0 + n(1.0 / 180.0, 2) * 25.0;
        let rise = if shore > 0.0 { 2.0 + shore * 0.02 + (n(1.0 / 500.0, 3) * 0.5 + 0.5) * self.relief * (shore / 900.0).min(1.0) - 2.0 * (-shore / 30.0).exp() } else { shore * 0.022 };
        40.0 + rise.max(-60.0)
    }
    fn water_level(&self) -> f32 {
        40.0
    }
}

/// Heights sampled once on a regular grid and interpolated.
pub struct HeightCache {
    pub origin: Vec2,
    pub cell: f32,
    pub nx: usize,
    pub nz: usize,
    pub h: Vec<f32>,
    pub water: f32,
    /// water surface per grid point (rivers above the sea), same layout as `h`
    pub w: Vec<f32>,
}

impl HeightCache {
    pub fn new(g: &dyn Ground, centre: Vec2, half: f32, cell: f32) -> Self {
        let n = ((2.0 * half / cell).ceil() as usize + 1).clamp(2, 2049);
        let cell = 2.0 * half / (n - 1) as f32;
        let origin = centre - Vec2::splat(half);
        let mut h = vec![0.0; n * n];
        let mut w = vec![0.0; n * n];
        g.fill_grid(origin, cell, n, &mut h, &mut w);
        HeightCache { origin, cell, nx: n, nz: n, h, water: g.water_level(), w }
    }
    pub fn contains(&self, p: Vec2) -> bool {
        let l = (p - self.origin) / self.cell;
        l.x >= 0.0 && l.y >= 0.0 && l.x <= (self.nx - 1) as f32 && l.y <= (self.nz - 1) as f32
    }
}

impl Ground for HeightCache {
    fn height(&self, x: f32, z: f32) -> f32 {
        let l = (Vec2::new(x, z) - self.origin) / self.cell;
        let fx = l.x.clamp(0.0, (self.nx - 1) as f32 - 1e-3);
        let fz = l.y.clamp(0.0, (self.nz - 1) as f32 - 1e-3);
        let (i, j) = (fx as usize, fz as usize);
        let (tx, tz) = (fx - i as f32, fz - j as f32);
        let at = |i: usize, j: usize| self.h[j * self.nx + i];
        let a = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
        let b = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
        a + (b - a) * tz
    }
    fn water_level(&self) -> f32 {
        self.water
    }
    fn water_at(&self, x: f32, z: f32) -> f32 {
        // nearest grid point: rivers have sharp banks, an average would smear them
        let l = ((Vec2::new(x, z) - self.origin) / self.cell).round();
        let i = (l.x.max(0.0) as usize).min(self.nx - 1);
        let j = (l.y.max(0.0) as usize).min(self.nz - 1);
        self.w.get(j * self.nx + i).copied().unwrap_or(self.water)
    }
}
