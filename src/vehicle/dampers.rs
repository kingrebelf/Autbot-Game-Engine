//! Shock absorbers. A real damper of 4 to 16 kN s/m sits between nodes of a kilogram or two; stepped as a plain
//! dashpot it blows up, and capping its rate (as stability.rs caps the bracing) leaves a car that floats and hops.
//! So a damper works through the rubber of its mounts: a dashpot in series with a stiff spring (a Maxwell
//! element), solved implicitly. At suspension speeds it gives its full rate; only above a few tens of hertz,
//! where the bushing would swallow it anyway, does the spring take over. `dampCutoffHz` asks for the same kind
//! of filter and sets a softer mount when it is lower.

use super::sim::Beam;
use glam::DVec3;

/// Stiffness of a top mount, N/m, before the node budgets cap it.
pub const MOUNT: f64 = 2.5e6;

/// Rates, N s/m: compression slow and fast, extension slow and fast.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub bump: f64,
    pub bump_fast: f64,
    pub rebound: f64,
    pub rebound_fast: f64,
}

#[derive(Clone, Debug)]
pub struct Damper {
    pub beam: usize,
    a: u32,
    b: u32,
    pub rates: Rates,
    /// speeds where bump and rebound go from slow to fast, m/s
    split: [f64; 2],
    /// the mount's stiffness, N/m
    pub mount: f64,
    /// lowest mount stiffness per N s/m that `dampCutoffHz` allows (0: none given)
    cutoff: f64,
    /// force now, N, positive pulling the ends together
    pub force: f64,
}

/// Whether a beam is there to damp: hardly any stiffness of its own next to a real damping rate.
pub fn is_damper(b: &Beam) -> bool {
    let c = b.c.max(b.c_reb).max(b.c_fast).max(b.c_reb_fast);
    c >= 400.0 && b.k < c * 40.0 && matches!(b.kind, super::def::BeamKind::Bounded | super::def::BeamKind::Normal)
}

impl Damper {
    /// Take the damping out of a beam; the beam keeps its spring and its stops.
    pub fn take(i: usize, b: &mut Beam, split_rebound: f64, cutoff_hz: f64) -> Damper {
        let rates = Rates { bump: b.c, bump_fast: b.c_fast, rebound: b.c_reb, rebound_fast: b.c_reb_fast };
        let rates = if b.kind == super::def::BeamKind::Bounded { rates } else { Rates { bump: b.c, bump_fast: b.c, rebound: b.c, rebound_fast: b.c } };
        (b.c, b.c_fast, b.c_reb, b.c_reb_fast) = (0.0, 0.0, 0.0, 0.0);
        let split = [b.split, if split_rebound.is_finite() { split_rebound } else { b.split }].map(|s| if s > 0.0 { s } else { f64::INFINITY });
        Damper { beam: i, a: b.a, b: b.b, rates, split, mount: MOUNT, cutoff: std::f64::consts::TAU * cutoff_hz, force: 0.0 }
    }

    /// The force after a step of `h` seconds with the ends parting at `vr` m/s.
    fn next(&self, vr: f64, h: f64) -> f64 {
        let trial = self.force + self.mount * h * vr;
        let (c, fast, split) = if trial > 0.0 { (self.rates.rebound, self.rates.rebound_fast, self.split[1]) } else { (self.rates.bump, self.rates.bump_fast, self.split[0]) };
        if c < 1e-3 {
            return 0.0;
        }
        let mount = if self.cutoff > 0.0 { self.mount.min(c * self.cutoff) } else { self.mount };
        let s = (self.force + mount * h * vr).abs();
        // slow side: speed = F / c
        let f = s / (1.0 + mount * h / c);
        let knee = c * split;
        let f = if f <= knee {
            f
        } else {
            // fast side: speed = split + (F - knee) / fast
            let fast = fast.max(1.0);
            ((s - mount * h * (split - knee / fast)) / (1.0 + mount * h / fast)).max(knee)
        };
        f * trial.signum()
    }
}

/// One step of every damper, adding to the node forces.
pub fn step(list: &mut [Damper], beams: &[Beam], x: &[DVec3], v: &[DVec3], f: &mut [DVec3], h: f64) {
    for d in list {
        if beams[d.beam].broken {
            d.force = 0.0;
            continue;
        }
        let (a, b) = (d.a as usize, d.b as usize);
        let dir = (x[b] - x[a]).normalize_or_zero();
        d.force = d.next((v[b] - v[a]).dot(dir), h);
        let p = dir * d.force;
        f[a] += p;
        f[b] -= p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn damper(mount: f64) -> Damper {
        Damper { beam: 0, a: 0, b: 1, rates: Rates { bump: 4000.0, bump_fast: 1500.0, rebound: 12000.0, rebound_fast: 4000.0 }, split: [0.3; 2], mount, cutoff: 0.0, force: 0.0 }
    }

    #[test]
    fn full_rate_at_suspension_speeds_and_knee() {
        let h = 1.0 / 2000.0;
        for (v, want) in [(-0.1, -400.0), (-0.8, -(1200.0 + 0.5 * 1500.0)), (0.2, 2400.0), (0.8, 3600.0 + 0.5 * 4000.0)] {
            let mut d = damper(1.0e6);
            for _ in 0..400 {
                d.force = d.next(v, h);
            }
            assert!((d.force - want).abs() < 1.0, "{v}: {} not {want}", d.force);
        }
        // a wheel hopping at 12 Hz still loses about as much as with an ideal dashpot
        let mut d = damper(1.0e6);
        let (mut got, mut ideal) = (0.0, 0.0);
        for i in 0..4000 {
            let v = 0.2 * (std::f64::consts::TAU * 12.0 * i as f64 * h).sin();
            d.force = d.next(v, h);
            got += d.force * v * h;
            ideal += v * v * if v > 0.0 { 12000.0 } else { 4000.0 } * h;
        }
        assert!(got > ideal * 0.6 && got < ideal * 1.05, "{got} of {ideal}");
    }

    #[test]
    fn stays_stable_between_light_nodes() {
        // 1 kg against the ground through 16 kN s/m: a plain explicit dashpot would explode at 2000 Hz
        let mut d = damper(1.6 / (2000.0f64.powi(2)).recip() * 0.5);
        d.rates = Rates { bump: 16000.0, bump_fast: 16000.0, rebound: 16000.0, rebound_fast: 16000.0 };
        let h = 1.0 / 2000.0;
        let mut v = 1.0;
        for _ in 0..4000 {
            d.force = d.next(v, h);
            v -= d.force * h;
        }
        assert!(v.abs() < 1e-3, "{v}");
    }
}
