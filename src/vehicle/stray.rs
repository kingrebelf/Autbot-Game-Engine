//! Pieces that have come off: a bumper on the road, a torn-off bonnet, a wheel in the ditch. Their nodes stay in the
//! solver, but they no longer count for where the car is, how fast it goes and how big it is; without that a car that
//! left its bumper a kilometre behind would think its middle was metres off.

use super::def::BeamKind;
use super::sim::Sim;
use glam::DVec3;

/// Further from the car than this, a piece lies where it is (the ground under it is no longer loaded), m.
const LEFT_BEHIND: f64 = 40.0;

#[derive(Default)]
pub struct Strays {
    /// broken beams when it was last worked out
    seen: usize,
    /// per node: off the car (empty: nothing is)
    pub off: Vec<bool>,
    held: Vec<(usize, DVec3)>,
}

impl Strays {
    #[inline]
    pub fn is(&self, node: usize) -> bool {
        self.off.get(node).copied().unwrap_or(false)
    }
    pub fn clear(&mut self) {
        *self = Strays::default();
    }
}

fn root(p: &mut [u32], mut i: u32) -> u32 {
    while p[i as usize] != i {
        p[i as usize] = p[p[i as usize] as usize];
        i = p[i as usize];
    }
    i
}

/// Once a frame: what still hangs on the car (its heaviest connected piece), if anything broke since.
pub fn look(sim: &mut Sim) {
    if sim.damage.broken != sim.strays.seen {
        sim.strays.seen = sim.damage.broken;
        let n = sim.x.len();
        let mut p: Vec<u32> = (0..n as u32).collect();
        let mut join = |a: u32, b: u32| {
            let (a, b) = (root(&mut p, a), root(&mut p, b));
            p[a as usize] = b;
        };
        for b in sim.beams.iter().filter(|b| !b.broken && b.kind != BeamKind::Support) {
            join(b.a, b.b);
        }
        for (a, b) in sim.other_links() {
            join(a, b);
        }
        let mut mass = vec![0.0; n];
        for i in 0..n {
            mass[root(&mut p, i as u32) as usize] += sim.m[i];
        }
        let car = (0..n).max_by(|&a, &b| mass[a].total_cmp(&mass[b])).unwrap_or(0) as u32;
        let off: Vec<bool> = (0..n as u32).map(|i| root(&mut p, i) != car).collect();
        sim.strays.off = if off.contains(&true) { off } else { vec![] };
        sim.strays.held.clear();
    }
    if sim.strays.off.is_empty() {
        return;
    }
    for i in 0..sim.x.len() {
        if !sim.strays.off[i] || sim.x[i].distance_squared(sim.com) < LEFT_BEHIND * LEFT_BEHIND {
            continue;
        }
        match sim.strays.held.iter().find(|h| h.0 == i) {
            Some(h) => sim.x[i] = h.1,
            None => sim.strays.held.push((i, sim.x[i])),
        }
        sim.v[i] = DVec3::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use crate::vehicle::procedural;
    use crate::vehicle::sim::{Ground, PhysicsCfg, Sim};
    use glam::DVec3;

    #[test]
    fn a_lost_bumper_does_not_pull_the_car_back() {
        let cfg = PhysicsCfg::default();
        let d = procedural::def("sedan").unwrap();
        let mut s = Sim::new(&d, DVec3::new(0.0, 0.02, 0.0), 0.0, &cfg);
        s.ground = Ground::build(0.0, 0.0, 1.0, 400, &|_, _| 0.0);
        for (b, bd) in s.beams.iter_mut().zip(&d.beams) {
            if bd.break_group.starts_with("bumper_R") {
                b.broken = true;
            }
        }
        s.damage.broken = 30;
        s.controls.throttle = 1.0;
        for _ in 0..60 * 8 {
            s.advance(1.0 / 60.0, &cfg);
        }
        let (body, lost) = (s.x[s.refn[0]], s.x[d.nodes.iter().position(|n| n.id.starts_with("bumper_R")).unwrap()]);
        println!("car at {body:.1}, bumper at {lost:.1}, middle {:.1}", s.com);
        assert!(body.z < -50.0 && lost.z > -10.0 && lost.y > -0.3, "the bumper stays behind on the road");
        assert!((s.com - body).length() < 1.0, "the car is where its body is: {} and {body}", s.com);
    }
}
