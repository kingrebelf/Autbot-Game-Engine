//! The Intelligent Driver Model (Treiber, Hennecke and Helbing 2000): one acceleration from the free-road term
//! and the interaction with whatever is ahead (a car, a stop line, a person), plus a ballistic position update.

use serde::{Deserialize, Serialize};

/// Hardest braking any driver uses (an emergency stop), m/s^2.
pub const B_MAX: f32 = 9.0;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct IdmParams {
    /// maximum acceleration, m/s^2
    pub a: f32,
    /// comfortable deceleration, m/s^2
    pub b: f32,
    /// desired time headway, s
    pub t: f32,
    /// standstill gap, m
    pub s0: f32,
}

impl Default for IdmParams {
    fn default() -> Self {
        IdmParams { a: 1.5, b: 2.0, t: 1.4, s0: 2.0 }
    }
}

/// Acceleration behind something `gap` metres ahead (bumper to bumper) closing at `dv` = v - v_leader.
pub fn accel(p: &IdmParams, v: f32, v0: f32, gap: f32, dv: f32) -> f32 {
    let free = free_term(v, v0);
    let s_star = p.s0 + (v * p.t + v * dv / (2.0 * (p.a * p.b).sqrt())).max(0.0);
    let g = gap.max(0.05);
    (p.a * (free - (s_star / g).powi(2))).max(-B_MAX)
}

/// Acceleration on a free road.
pub fn free(p: &IdmParams, v: f32, v0: f32) -> f32 {
    (p.a * free_term(v, v0)).max(-p.b)
}

fn free_term(v: f32, v0: f32) -> f32 {
    if v0 < 0.1 {
        return if v > 0.0 { -1.0 } else { 0.0 };
    }
    1.0 - (v / v0).powi(4)
}

/// Deceleration needed to be down to `v_target` within `dist` metres (0 when already slow enough).
pub fn approach(v: f32, v_target: f32, dist: f32) -> f32 {
    if v <= v_target {
        return f32::INFINITY;
    }
    -((v * v - v_target * v_target) / (2.0 * dist.max(0.5))).min(B_MAX)
}

/// Ballistic update: (distance travelled, new speed); never reverses.
pub fn integrate(v: f32, a: f32, dt: f32) -> (f32, f32) {
    let v1 = v + a * dt;
    if v1 >= 0.0 {
        ((v + v1) * 0.5 * dt, v1)
    } else {
        // stops within the step
        let ds = if a < 0.0 { -v * v / (2.0 * a) } else { 0.0 };
        (ds.max(0.0), 0.0)
    }
}

/// Distance needed to stop from v at deceleration b.
pub fn stopping_distance(v: f32, b: f32) -> f32 {
    v * v / (2.0 * b.max(0.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idm_basics() {
        let p = IdmParams::default();
        // free road: accelerates below v0, ~0 at v0
        assert!(free(&p, 5.0, 14.0) > 1.0);
        assert!(free(&p, 14.0, 14.0).abs() < 1e-4);
        // a stopped car close ahead: brakes hard
        assert!(accel(&p, 14.0, 14.0, 10.0, 14.0) < -5.0);
        // steady following at the equilibrium gap: about zero
        let v = 10.0f32;
        let s_eq = (p.s0 + v * p.t) / (1.0 - (v / 14.0).powi(4)).sqrt();
        assert!(accel(&p, v, 14.0, s_eq, 0.0).abs() < 0.05);
        let (ds, v1) = integrate(1.0, -5.0, 1.0);
        assert_eq!(v1, 0.0);
        assert!((ds - 0.1).abs() < 1e-5);
    }
}
