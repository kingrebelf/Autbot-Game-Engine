//! What should be live: the cells around the camera plus the cells it is heading for, in the order they should
//! arrive. Pure functions of the grid, the camera and the settings, so they are tested without an engine.

use super::cells::{CellGrid, CellKey};
use glam::DVec3;
use std::collections::HashMap;

/// The live radius in use: `stream_radius`, never below the ground-cover distance (what stands at your feet is
/// always there) or two cells, and never past the tree distance (beyond it the world is far scenery anyway).
pub fn clamp_radius(stream_radius: f64, ground_distance: f64, tree_distance: f64, cell_size: f64) -> f64 {
    let lo = ground_distance.max(2.0 * cell_size);
    stream_radius.min(tree_distance.max(lo)).max(lo)
}

/// The cells that should be live, each with a priority (lower first: metres, roughly "how soon will the camera
/// need it").
///
/// The cells within `radius` of the camera, plus a corridor of the same radius along the velocity reaching
/// `lookahead_s` seconds ahead, so a fast car has the road ahead loaded before it gets there. The priority is the
/// distance to the nearest point of that path plus half the distance along it: cells at the camera come first,
/// then those ahead before those behind at the same distance.
pub fn desired(grid: &CellGrid, cam: DVec3, vel: DVec3, radius: f64, lookahead_s: f64) -> HashMap<CellKey, f64> {
    let up = cam.normalize_or_zero();
    // velocity along the ground (climbing or diving does not change which cells are near)
    let v = vel - up * vel.dot(up);
    let reach = (v.length() * lookahead_s).min(20.0 * radius.max(1.0));
    let steps = if reach > 1.0 { ((reach / (radius * 0.5).max(1.0)).ceil() as usize).clamp(1, 8) } else { 0 };
    let mut out: HashMap<CellKey, f64> = HashMap::new();
    for s in 0..=steps {
        let along = if steps == 0 { 0.0 } else { reach * s as f64 / steps as f64 };
        let p = if along > 0.0 { up * grid.radius + v.normalize() * along } else { up * grid.radius };
        for (k, d) in grid.within(p, radius) {
            let score = d + along * 0.5;
            out.entry(k).and_modify(|s| *s = s.min(score)).or_insert(score);
        }
    }
    out
}

/// Should a live cell be unloaded? Only well outside the live radius (`hysteresis` times it, 1.25), so a camera
/// wandering on a cell border does not load and unload the same cell again and again.
pub fn should_unload(grid: &CellGrid, cam: DVec3, k: CellKey, radius: f64, hysteresis: f64, desired: &HashMap<CellKey, f64>) -> bool {
    !desired.contains_key(&k) && grid.arc(cam, grid.center(k)) > radius * hysteresis
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> CellGrid {
        CellGrid::new(0, 320_000.0, 256.0)
    }

    #[test]
    fn radius_is_clamped_sensibly() {
        assert_eq!(clamp_radius(1500.0, 220.0, 5000.0, 256.0), 1500.0);
        assert_eq!(clamp_radius(1500.0, 150.0, 600.0, 256.0), 600.0, "not past the tree distance");
        assert_eq!(clamp_radius(100.0, 220.0, 5000.0, 256.0), 512.0, "at least two cells");
        assert_eq!(clamp_radius(9000.0, 220.0, 300.0, 256.0), 512.0, "the floor wins over a tiny tree distance");
    }

    #[test]
    fn standing_still_is_a_disc() {
        let g = grid();
        let cam = DVec3::new(0.3, 1.0, 0.2).normalize() * (g.radius + 50.0);
        let d = desired(&g, cam, DVec3::ZERO, 1500.0, 4.0);
        assert_eq!(d.len(), g.within(cam, 1500.0).len());
        assert_eq!(d.iter().min_by(|a, b| a.1.total_cmp(b.1)).unwrap().0, &g.key_of(cam));
    }

    #[test]
    fn moving_fast_loads_ahead_first() {
        let g = grid();
        let up = DVec3::Y;
        let cam = up * g.radius;
        let east = DVec3::X;
        let still = desired(&g, cam, DVec3::ZERO, 1000.0, 4.0);
        let fast = desired(&g, cam, east * 300.0, 1000.0, 4.0); // 300 m/s: 1.2 km ahead
        assert!(fast.len() > still.len());
        let ahead = g.key_of(up * g.radius + east * 1900.0);
        let behind = g.key_of(up * g.radius - east * 1900.0);
        assert!(fast.contains_key(&ahead) && !still.contains_key(&ahead));
        assert!(!fast.contains_key(&behind));
        // a cell a little ahead comes before the same distance behind
        let a = g.key_of(up * g.radius + east * 700.0);
        let b = g.key_of(up * g.radius - east * 700.0);
        assert!(fast[&a] < fast[&b]);
        // vertical speed does not reach anywhere
        assert_eq!(desired(&g, cam, up * 500.0, 1000.0, 4.0).len(), still.len());
    }

    #[test]
    fn unload_has_hysteresis() {
        let g = grid();
        let cam = DVec3::Y * g.radius;
        let d = desired(&g, cam, DVec3::ZERO, 1000.0, 4.0);
        let at = |m: f64| g.key_of(DVec3::Y * g.radius + DVec3::X * m);
        assert!(!should_unload(&g, cam, at(900.0), 1000.0, 1.25, &d));
        assert!(!should_unload(&g, cam, at(1100.0), 1000.0, 1.25, &d), "between the radii: kept");
        assert!(should_unload(&g, cam, at(1500.0), 1000.0, 1.25, &d));
    }
}
