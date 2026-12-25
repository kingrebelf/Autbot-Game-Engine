//! Aircraft and ships, made in code to their size, their time and their owner's colours.
//!
//! Aircraft stand on their wheels with the nose along -z. Ships float: y = 0 is the waterline, the bow along -z,
//! `size` is beam, height above the water and length.

#[path = "craft_air.rs"]
mod air;
#[path = "craft_hull.rs"]
mod hull;
#[path = "craft_sail.rs"]
mod sail;
#[path = "craft_ships.rs"]
mod ships;
#[path = "craft_skin.rs"]
mod skin;

pub use air::aircraft;

use super::kit::Kb;
use super::sitekit::{v, SiteItem};
use glam::Vec3;

// ------------------------------------------------------------------ aircraft

/// The proportions of an aircraft type.
struct Plane {
    /// Fuselage radius and the height of its middle, metres for the length given.
    r: f32,
    y: f32,
    /// Wing: root and tip chord, sweep (tip leading edge behind the root's), position along the body (0 nose, 1 tail),
    /// height on the body (-1 low, 1 high), dihedral rise at the tip.
    chord: [f32; 2],
    sweep: f32,
    at: f32,
    high: f32,
    rise: f32,
    /// Engines: distance out as a fraction of the half span, and what they are.
    engines: Vec<(f32, Engine)>,
    t_tail: bool,
    tail_dragger: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Engine {
    /// Fan, with its radius.
    Jet(f32),
    /// Piston or turboprop: cowling radius.
    Prop(f32),
}

fn plane(kind: &str, [span, _, len]: [f32; 3]) -> Plane {
    use Engine::*;
    let q = len;
    let p = |r: f32, y: f32, chord: [f32; 2], sweep: f32, at: f32, high: f32, rise: f32, engines: Vec<(f32, Engine)>| Plane { r, y, chord, sweep, at, high, rise, engines, t_tail: false, tail_dragger: false };
    match kind {
        "light" => p(0.62, 1.35, [1.6, 1.15], 0.1, 0.25, 1.0, 0.18, vec![(0.0, Prop(0.45))]),
        "trimotor" => Plane { tail_dragger: true, ..p(1.15, 2.3, [3.9, 2.6], 0.5, 0.33, 0.9, 0.35, vec![(0.0, Prop(0.62)), (0.3, Prop(0.62))]) },
        "airliner2" => Plane { tail_dragger: true, ..p(1.25, 2.35, [4.3, 1.5], 2.0, 0.34, -0.75, 1.1, vec![(0.2, Prop(0.75))]) },
        "airliner4" => p(1.65, 3.1, [5.2, 1.9], 1.4, 0.38, -0.8, 1.6, vec![(0.22, Prop(0.75)), (0.46, Prop(0.75))]),
        "turboprop" => Plane { t_tail: true, ..p(1.4, 2.0, [2.6, 1.5], 0.4, 0.42, 1.0, 0.1, vec![(0.3, Prop(0.62))]) },
        "wide" | "freighter" => p(q * 0.0485, q * 0.093, [q * 0.17, q * 0.045], span * 0.26, 0.33, -0.7, span * 0.07, vec![(0.31, Jet(q * 0.028))]),
        _ => p(q * 0.0505, q * 0.1, [q * 0.158, q * 0.04], span * 0.2, 0.36, -0.7, span * 0.055, vec![(0.32, Jet(q * 0.0265))]),
    }
}

/// Height of the middle of the fuselage and its radius (for collisions).
pub fn fuselage(s: &SiteItem) -> (f32, f32) {
    let kind = s.kind.strip_prefix("aircraft:").unwrap_or("");
    match kind {
        "biplane" => (1.3, 0.5),
        "helicopter" | "evtol" => (1.5, 1.0),
        "spaceplane" => (4.6, 2.4),
        _ => {
            let p = plane(kind, s.size);
            (p.y, p.r)
        }
    }
}

impl Plane {
    fn jet(&self) -> bool {
        self.engines.iter().any(|e| matches!(e.1, Engine::Jet(_)))
    }
}

/// Put the lowest point on the ground.
fn settle(k: &mut Kb) {
    let lo = k.m.bounds().0.y;
    for q in &mut k.m.vertices {
        q.pos[1] -= lo;
    }
}

// ------------------------------------------------------------------ ships

/// The ship types of a time, by trade: model and size (beam, height above the water, length) and draught.
/// `size` 0 to 1 picks between the small and the large of the type.
pub fn ship_for(tech: f32, trade: &str, region: &str, size: f32) -> (&'static str, [f32; 3], f32) {
    let has = |c: &str| super::epoch::has(tech, c);
    let l = |a: f32, b: f32| (a + (b - a) * size.clamp(0.0, 1.0)).round();
    let of = |k: &'static str, len: f32, beam: f32, high: f32, draught: f32| (k, [(len * beam * 10.0).round() / 10.0, (len * high).round(), len], (len * draught * 10.0).round() / 10.0);
    let eastern = matches!(region, "east_asia" | "southeast_asia");
    if !has("sail") {
        return of("canoe", l(6.0, 11.0), 0.13, 0.12, 0.04);
    }
    if !has("steamship") {
        return match trade {
            "fishing" => of("boat", l(7.0, 11.0), 0.3, 0.9, 0.09),
            _ if eastern => of("junk", l(18.0, 38.0), 0.27, 0.8, 0.09),
            _ if matches!(region, "middle_east" | "north_africa" | "south_asia" | "east_africa") => of("dhow", l(14.0, 28.0), 0.27, 0.95, 0.09),
            _ if tech < 2.9 => of("roman", l(18.0, 34.0), 0.28, 0.75, 0.1),
            _ if !has("ocean_ship") => of("cog", l(16.0, 24.0), 0.31, 1.0, 0.11),
            _ => of("sailing", l(26.0, 48.0), 0.25, 0.95, 0.1),
        };
    }
    let boxy = has("container");
    match trade {
        "container" if boxy => of("container", l(170.0, 370.0), 0.14, 0.155, 0.039),
        "tanker" if has("oil") => of("tanker", l(110.0, if boxy { 270.0 } else { 160.0 }), 0.165, 0.13, 0.055),
        "bulk" => if has("motorway") { of("bulk", l(120.0, 225.0), 0.15, 0.14, 0.055) } else { of("steamer", l(70.0, 120.0), 0.135, 0.24, 0.055) },
        "ro_ro" if has("motorway") => of("ro_ro", l(120.0, 200.0), 0.15, 0.16, 0.034),
        "ferry" => if has("motor_road") { of("ferry", l(50.0, 150.0), 0.17, 0.17, 0.034) } else { of("steamer", l(40.0, 70.0), 0.15, 0.26, 0.045) },
        "passenger" => if boxy { of("cruise", l(180.0, 320.0), 0.12, 0.185, 0.025) } else { of("liner", l(120.0, 240.0), 0.115, 0.2, 0.04) },
        "fishing" => of("trawler", l(14.0, 32.0), 0.27, 0.42, 0.11),
        "tug" => of("tugboat", 28.0, 0.38, 0.5, 0.15),
        _ => if has("motorway") { of("freighter", l(90.0, 160.0), 0.145, 0.23, 0.055) } else { of("steamer", l(60.0, 125.0), 0.135, 0.25, 0.055) },
    }
}

fn wooden(kind: &str) -> bool {
    matches!(kind, "canoe" | "boat" | "junk" | "dhow" | "roman" | "cog" | "sailing")
}

/// Height of the main deck over the water.
fn freeboard(kind: &str, len: f32) -> f32 {
    len * match kind {
        "canoe" => 0.05, "boat" => 0.1, "junk" => 0.09, "dhow" => 0.08, "roman" => 0.09, "cog" => 0.12, "sailing" => 0.085,
        "container" => 0.05, "tanker" => 0.032, "bulk" => 0.036, "ro_ro" => 0.09, "ferry" => 0.05, "cruise" => 0.05, "liner" => 0.055, "trawler" => 0.08, "tugboat" => 0.07, _ => 0.042,
    }
}

pub fn ship_solids(s: &SiteItem) -> Vec<(Vec3, Vec3)> {
    let [w, h, l] = s.size;
    let kind = s.kind.strip_prefix("ship:").unwrap_or("");
    let d = freeboard(kind, l);
    let mut out = vec![(v(0.0, d * 0.5 - 1.0, l * 0.02), v(w * 0.46, d * 0.5 + 1.0, l * 0.42))];
    if matches!(kind, "container" | "tanker" | "bulk") {
        // the house: container ships have it further forward
        let z = l * if kind == "container" { 0.26 } else { 0.39 };
        out.push((v(0.0, (d + h * 0.8) * 0.5, z), v(w * 0.42, (h * 0.8 - d) * 0.5, l * 0.04)));
    }
    out
}

pub fn ship(k: &mut Kb, kind: &str, s: &SiteItem) {
    let d = freeboard(kind, s.size[2]);
    if wooden(kind) {
        // at sea the sails are set; seeds with bit 3 are sailing
        sail::ship(k, kind, s, d, s.seed & 8 != 0);
    } else {
        ships::ship(k, kind, s, d);
    }
}
