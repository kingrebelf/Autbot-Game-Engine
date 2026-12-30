use super::super::sim::{Ground, PhysicsCfg, Sim};
use super::*;
use glam::{DVec3, Vec3};

const WHITE: [f32; 4] = [1.0; 4];

/// On flat ground, settled, out of gear with the brakes off.
fn parked(d: &VehicleDef, cfg: &PhysicsCfg) -> Sim {
    let mut s = Sim::new(d, DVec3::ZERO, 0.0, cfg);
    let low = s.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    s.translate(DVec3::new(0.0, 0.02 - low, 0.0));
    s.ground = Ground::build(0.0, 0.0, 1.0, 300, &|_, _| 0.0);
    for _ in 0..90 {
        s.advance(1.0 / 60.0, cfg);
    }
    s
}

#[test]
fn procedural_cars_build() {
    for k in KINDS {
        let d = def(k).unwrap();
        let s = spec(k).unwrap();
        println!("{k}: {} nodes, {} beams, {} triangles", d.nodes.len(), d.beams.len(), d.triangles.len());
        assert!((d.mass() - s.mass).abs() < 1.0, "{k} mass {}", d.mass());
        assert!(d.nodes.iter().all(|n| n.mass > 0.2), "{k}: a node without mass");
        assert_eq!(d.wheels.len(), 4);
        assert!(d.wheels.iter().all(|w| w.has_tire && !w.hub_nodes.is_empty()));
        assert!(d.triangles.len() < 260, "{k}: {} collision triangles", d.triangles.len());
        let vis = visual(&d, &[[0.5, 0.1, 0.1, 1.0]]);
        println!("{k}: {} vertices, {} drawn triangles, {} pieces", vis.mesh.vertices.len(), vis.triangles, vis.chunks.len());
        // every vertex hangs on nodes near it: a far one flies off when the car bends
        for c in &vis.chunks {
            let worst = c.binds.iter().flat_map(|b| b.c.to_vec()).fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(worst < 6.0, "{k} {}: bound with a coefficient of {worst}", c.name);
            assert!(c.verts.iter().all(|v| v.pos.iter().all(|x| x.is_finite())), "{k} {}", c.name);
        }
        let mean = |i: usize| vis.mesh.vertices.iter().map(move |v| v.pos[i]);
        let span = |i: usize| mean(i).fold(f32::MIN, f32::max) - mean(i).fold(f32::MAX, f32::min);
        assert!((span(1) as f64 - s.length).abs() < 0.15, "{k}: {} m long", span(1));
        let height = s.wheel_r * 0.75 + s.body_h + s.cabin_h;
        let mut last = usize::MAX;
        for lod in 0..models::LEVELS {
            let m = models::mesh(k, models::Part::Whole, lod);
            let (body, wheel) = (models::mesh(k, models::Part::Body, lod), models::mesh(k, models::Part::Wheel, lod));
            let n = m.indices.len() / 3;
            println!("{k}: level {lod}: {n} triangles, a wheel {}", wheel.indices.len() / 3);
            assert_eq!(m.indices.len(), body.indices.len() + 4 * wheel.indices.len());
            // (a bus is larger, and there are few of them)
            let most = [150_000, 34_000, 15_000, if matches!(*k, "bus" | "omnibus") { 3_600 } else { 2_600 }][lod];
            assert!(n < last / 2 && n < most, "{k}: level {lod} has {n} triangles");
            last = n;
            // see-through panes only where there is a cabin behind them
            assert_eq!(m.vertices.iter().any(|v| crate::renderer::clear_glass_vertex(v.flags, &[])), models::seen_into(models::index(k), lod), "{k}: clear glass at level {lod}");
            // upright in the car frame: the roof is up (+y), the ground at y = 0
            let top = m.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
            let low = m.vertices.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
            // (the bus carries its cooler on the roof)
            let over = if matches!(*k, "bus" | "omnibus") { 0.22 } else { 0.12 };
            assert!((top as f64 - height).abs() < over && low.abs() < 0.05, "{k}: level {lod} from {low} to {top}, {height} high");
        }
        let dt = super::super::drivetrain::Drivetrain::new(&d);
        assert!(dt.has_engine() && dt.driven[2] && dt.driven[3] && !dt.driven[0]);
    }
}

#[test]
fn the_dark_under_a_car_lies_on_the_road() {
    let cfg = PhysicsCfg::default();
    for k in KINDS {
        let d = def(k).unwrap();
        let mut s = parked(&d, &cfg);
        let fit = models::Fit::new(&d);
        let (hx, hz) = (spec(k).unwrap().width * 0.5, spec(k).unwrap().length * 0.5);
        for what in ["standing", "speeding up", "braking"] {
            s.controls.throttle = if what == "speeding up" { 1.0 } else { 0.0 };
            s.controls.brake = if what == "braking" { 1.0 } else { 0.0 };
            for _ in 0..if what == "braking" { 25 } else { 150 } {
                s.advance(1.0 / 60.0, &cfg);
            }
            let q = fit.pose(&s);
            let corners = |m: glam::DMat3, p: DVec3| [(-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz)].map(|(x, z)| (p + m * DVec3::new(x, 0.0, z)).y);
            let (m, p) = models::standing(&s, &q);
            println!("{k} {what}: by the body {:.3?}, by the tyres {:.3?}", corners(q.m, q.p), corners(m, p));
            assert!(m.y_axis.y > 0.99 && (m.determinant() - 1.0).abs() < 1e-2, "{k} {what}: {m:?}");
            assert!(corners(m, p).iter().all(|y| (0.005..0.05).contains(&(y + models::SHADE_LIFT as f64))), "{k} {what}: the dark is off the road");
        }
    }
}

#[test]
fn they_stand_drive_steer_and_brake() {
    let cfg = PhysicsCfg::default();
    for k in KINDS {
        let d = def(k).unwrap();
        let mut s = parked(&d, &cfg);
        let bent = |s: &Sim| s.beams.iter().filter(|b| b.broken).count();
        assert_eq!(bent(&s), 0, "{k}: broken by standing");
        let sag = s.com.y;
        println!("{k}: centre of mass {sag:.2} m up, speed {:.3}", s.com_v.length());
        assert!(s.com_v.length() < 0.1, "{k} does not come to rest: {:?}", s.com_v);
        s.controls.throttle = 1.0;
        let mut t100 = None;
        for i in 0..60 * 14 {
            s.advance(1.0 / 60.0, &cfg);
            if s.speed() > 27.8 && t100.is_none() {
                t100 = Some(i as f64 / 60.0);
            }
        }
        println!("{k}: 0-100 km/h in {t100:?} s, {:.0} km/h after 14 s", s.speed() * 3.6);
        assert!(s.speed() > 20.0, "{k}: {} m/s", s.speed());
        // brake to 15 m/s, then a steady turn
        s.controls.throttle = 0.0;
        s.controls.brake = 1.0;
        let (v0, x0, mut n) = (s.speed(), s.com, 0);
        while s.speed() > 14.0 && n < 600 {
            s.advance(1.0 / 60.0, &cfg);
            n += 1;
        }
        let dist = (s.com - x0).length();
        println!("{k}: braking {:.2} g", (v0 * v0 - s.speed().powi(2)) / (2.0 * dist) / 9.81);
        s.controls.brake = 0.0;
        s.controls.throttle = 0.25;
        s.controls.steer = 0.5;
        let h0 = s.axes().0;
        let mut turned = 0.0;
        let mut last = h0;
        for _ in 0..180 {
            s.advance(1.0 / 60.0, &cfg);
            let h = s.axes().0;
            turned += last.x * h.z - last.z * h.x;
            last = h;
        }
        println!("{k}: turned {:.0} degrees in 3 s at {:.1} m/s, up {:.2}", turned.to_degrees(), s.speed(), s.axes().1.y);
        assert!(turned > 0.5, "{k}: steers right by {turned}");
        assert!(s.axes().1.y > 0.95, "{k} rolled over");
        assert_eq!(bent(&s), 0, "{k}: broken by driving");
    }
}

/// Into a wall (a steep bank) at `kmh`. Returns the car before (nodes in its frame), and after.
fn into_wall(kind: &str, kmh: f64, cfg: &PhysicsCfg) -> (VehicleDef, Vec<DVec3>, Vec<DVec3>, Sim) {
    let d = def(kind).unwrap();
    let mut s = parked(&d, cfg);
    let frame = |s: &Sim| -> Vec<DVec3> {
        let (f, u, l) = s.axes();
        s.x.iter().map(|x| *x - s.x[s.refn[0]]).map(|q| DVec3::new(q.dot(l), -q.dot(f), q.dot(u))).collect()
    };
    let before = frame(&s);
    s.v.iter_mut().for_each(|v| v.z -= kmh / 3.6);
    let nose = s.x.iter().map(|p| p.z).fold(f64::MAX, f64::min);
    s.ground = Ground::build(0.0, s.com.z, 0.25, 400, &|_, z| if z < nose - 0.4 { 3.0 } else { 0.0 });
    for _ in 0..60 {
        s.advance(1.0 / 60.0, cfg);
    }
    let after = frame(&s);
    (d, before, after, s)
}

#[test]
fn a_wall_crumples_the_nose_and_spares_the_cabin() {
    for k in KINDS {
        let (d, a, b, s) = into_wall(k, 56.0, &PhysicsCfg::default());
        let id = |n: &str| d.nodes.iter().position(|x| x.id == n).unwrap();
        let shorter = |p: &str, q: &str| (a[id(p)] - a[id(q)]).length() - (b[id(p)] - b[id(q)]).length();
        let (nose, cabin, roof) = (shorter("s0fc", "s3fc"), shorter("s3fc", "s6fc"), shorter("r0l", "s3fl"));
        println!("{k}: nose {nose:.2} m shorter, cabin {cabin:.3}, roof {roof:.3}, fired {:?}, {} beams broken", s.deform.fired_list(), s.damage.broken);
        assert!((0.15..0.7).contains(&nose), "{k}: the nose crumples by {nose}");
        assert!(cabin.abs() < 0.08 && roof.abs() < 0.1, "{k}: the cabin holds: {cabin} {roof}");
        assert!(s.deform.fired("lamp_FL") && s.deform.fired("lamp_FR"), "{k}: the headlamps are gone");
        assert!(!s.deform.fired("lamp_RL") && !s.deform.fired("glass_rear"), "{k}: the rear is whole");
        // and the picture shows it
        let mut vis = visual(&d, &[WHITE]);
        assert!(super::super::flex::show_damage(&mut vis, |g| s.deform.fired(g)) >= 2);
    }
}

#[test]
fn a_nudge_leaves_no_mark_and_the_profiles_switch_damage_off() {
    let (_, _, _, s) = into_wall("sedan", 4.0, &PhysicsCfg::default());
    assert!(s.deform.fired_list().is_empty() && s.damage.broken == 0, "4 km/h: {:?}", s.deform.fired_list());
    for p in ["durable", "arcade"] {
        let cfg = PhysicsCfg::profile(p).unwrap();
        let (d, a, b, s) = into_wall("sedan", 56.0, &cfg);
        let id = |n: &str| d.nodes.iter().position(|x| x.id == n).unwrap();
        let bent = ((a[id("s0fc")] - a[id("s3fc")]).length() - (b[id("s0fc")] - b[id("s3fc")]).length()).abs();
        assert!(bent < 0.05 && s.damage.broken == 0 && s.deform.fired_list().is_empty(), "{p}: bent by {bent}, {:?}", s.deform.fired_list());
    }
}

/// What a car costs to make: one appears in a frame whenever traffic comes near.
#[test]
fn cheap_to_make() {
    let cfg = PhysicsCfg::default();
    let d = def("sedan").unwrap();
    let _ = visual(&d, &[WHITE]);
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        (0..20).for_each(|_| f());
        t.elapsed().as_secs_f64() * 1000.0 / 20.0
    };
    println!("copy of the model {:.2} ms, solver {:.2} ms, definition {:.2} ms", time(&|| drop(visual(&d, &[WHITE]))), time(&|| drop(Sim::new(&d, DVec3::ZERO, 0.0, &cfg))), time(&|| drop(def("sedan"))));
}

#[test]
fn they_keep_a_straight_line_under_power() {
    for k in KINDS {
        let d = def(k).unwrap();
        for grip in [1.0, 0.5] {
            let cfg = PhysicsCfg { ground_friction: grip, ..Default::default() };
            let mut s = parked(&d, &cfg);
            let (x0, z0) = (s.com.x, s.com.z);
            s.controls.throttle = 1.0;
            for _ in 0..480 {
                s.advance(1.0 / 60.0, &cfg);
            }
            let (side, along) = ((s.com.x - x0).abs(), (s.com.z - z0).abs());
            println!("{k} grip {grip}: {side:.2} m aside in {along:.0} m, {:.0} km/h", s.speed() * 3.6);
            assert!(side < along * 0.03, "{k} at grip {grip}: {side} aside in {along}");
        }
    }
}

/// The meshes all cars of a kind share lie where the car's own nodes put its own mesh, standing and driving, and a
/// car that has only been driven does not ask for a mesh of its own; one that hit something does.
#[test]
fn shared_meshes_fit_the_car() {
    let cfg = PhysicsCfg::default();
    for k in KINDS {
        let d = def(k).unwrap();
        let fit = models::Fit::new(&d);
        let mut s = parked(&d, &cfg);
        let sag = |s: &Sim| -> Vec<f64> { d.wheels.iter().map(|w| ((w.radius - models::wheel(s, w).unwrap().1.y) * 1000.0).round()).collect() };
        println!("{k}: standing, its hubs sit lower than the tyres' radius by {:?} mm", sag(&s));
        let mut worst = fit.pose(&s).dent;
        s.controls.throttle = 1.0;
        for i in 0..60 * 8 {
            s.controls.steer = if i > 200 { 0.4 } else { 0.0 };
            if i > 380 {
                s.controls.throttle = 0.0;
                s.controls.brake = 1.0;
            }
            s.advance(1.0 / 60.0, &cfg);
            worst = worst.max(fit.pose(&s).dent);
        }
        println!("{k}: driving bends the shell by {:.1} mm at most, {:.1} J", worst * 1000.0, s.damage.energy);
        assert!(!models::shows(&s, worst), "{k}: {worst} m, {} J", s.damage.energy);
        // (braking in a bend it leans on its tyres: let it come to rest)
        for _ in 0..60 * 4 {
            s.advance(1.0 / 60.0, &cfg);
        }
        println!("{k}: after driving {:?} mm, flat: {:?}", sag(&s), s.damage.punctured);
        assert!(s.damage.punctured.is_empty(), "{k}: driving burst {:?}", s.damage.punctured);
        // the ground under its middle is where the wheels' feet are
        let at = fit.pose(&s).p;
        assert!(at.y.abs() < 0.12, "{k}: the body's origin is {:.2} m off the ground", at.y);
        for w in &d.wheels {
            let (m, c) = models::wheel(&s, w).unwrap();
            assert!((m.determinant() - 1.0).abs() < 1e-6 && (c.y - w.radius).abs() < 0.06, "{k} {}: {c:?}, radius {}", w.name, w.radius);
        }
        let (d, _, _, s) = into_wall(k, 40.0, &cfg);
        assert!(models::shows(&s, models::Fit::new(&d).pose(&s).dent), "{k}: the crash shows");
    }
}

/// The wheels must not shake on their links while they brake in a bend. One run says little: a hair more lock and the
/// van's front rails bent. So the heavy ones, and the oldest, at several angles.
#[test]
fn braking_hard_in_a_bend_bends_nothing() {
    let cfg = PhysicsCfg::default();
    let bad: Vec<String> = KINDS
        .iter()
        .filter(|k| ["van", "pickup", "vintage"].contains(k))
        .flat_map(|k| [0.28, 0.30, 0.33, 0.35, 0.365, 0.38, 0.42, 0.69].map(|steer| (k, steer)))
        .filter_map(|(k, steer)| {
            let mut s = parked(&def(k).unwrap(), &cfg);
            s.controls.throttle = 1.0;
            for i in 0..60 * 8 {
                s.controls.steer = if i > 200 { steer } else { 0.0 };
                if i > 380 {
                    s.controls.throttle = 0.0;
                    s.controls.brake = 1.0;
                }
                s.advance(1.0 / 60.0, &cfg);
            }
            println!("{k} at {steer}: {:.1} J", s.damage.energy);
            (s.damage.energy > 60.0).then(|| format!("{k} at {steer}: {:.0} J", s.damage.energy))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// The beams shine from the lamps one sees, in front of the car, one on each side.
#[test]
fn beams_come_out_of_the_lamps() {
    use super::super::lights::{lamps, F_LOWBEAM};
    for k in KINDS {
        let d = def(k).unwrap();
        let t = std::time::Instant::now();
        let seen = beams(k)[0].unwrap_or_else(|| panic!("{k}: no dipped beam to be seen"));
        let made = t.elapsed();
        let front = d.nodes.iter().map(|n| n.pos.y).fold(f64::MAX, f64::min);
        println!("{k}: {seen:.2}, the frame's front {front:.2}, {made:.1?}");
        assert!((0.4..1.1).contains(&seen.z) && (0.35..1.1).contains(&seen.x) && seen.y < front + 0.75, "{k}: {seen}");
        let low: Vec<DVec3> = lamps(&d).iter().filter(|l| l.function == F_LOWBEAM).map(|l| d.nodes[l.node].pos + l.offset).collect();
        assert_eq!(low.len(), 2, "{k}");
        for p in low {
            assert!(DVec3::new(p.x.abs(), p.y, p.z).distance(seen) < 1e-6, "{k}: {p} {seen}");
        }
    }
}

/// Steering right turns the wheel clockwise as the driver sees it: its top goes to the right. It stays in its place.
#[test]
fn the_steering_wheel_turns() {
    use super::super::{dash, flex};
    for k in KINDS {
        let d = def(k).unwrap();
        let mut vis = visual(&d, &[WHITE]);
        let rest: Vec<Vec3> = d.nodes.iter().map(|n| n.pos.as_vec3()).collect();
        let ring = |vis: &mut Visual| {
            let w = flex::update_of(vis, &rest, 0.0, |n| n == "steering wheel");
            assert_eq!(w.len(), 1, "{k}: one steering wheel is drawn");
            w[0].1.iter().map(|v| Vec3::from(v.pos)).collect::<Vec<_>>()
        };
        let before = ring(&mut vis);
        let made: Vec<Vec3> = vis.chunks.iter().find(|c| c.name == "steering wheel").unwrap().verts.iter().map(|v| Vec3::from(v.pos)).collect();
        assert!(before.iter().zip(&made).all(|(a, b)| a.distance(*b) < 1e-3), "{k}: straight ahead it is as it was made");
        let g = dash::Gauges { steering_wheel_deg: 90.0, ..Default::default() };
        assert_eq!(dash::animate(&mut vis, &d, &g), 1);
        let after = ring(&mut vis);
        let (top, _) = before.iter().enumerate().max_by(|a, b| a.1.z.total_cmp(&b.1.z)).unwrap();
        let middle = |p: &[Vec3]| p.iter().sum::<Vec3>() / p.len() as f32;
        // (+x is the car's left)
        assert!(after[top].x < before[top].x - 0.12, "{k}: the top goes to the right: {} {}", before[top], after[top]);
        assert!(middle(&before).distance(middle(&after)) < 0.06, "{k}: it stays on its column");
    }
}

/// Few of the people at the wheel are bald: behind glass a bare head looks like a dummy's.
#[test]
fn most_drivers_have_hair() {
    let hair: Vec<String> = (0..drivers::PEOPLE).map(|i| crate::charstudio::human::profile::resolve(&drivers::person(i).profile()).unwrap().hair_style).collect();
    println!("{hair:?}");
    assert!(hair.iter().filter(|h| *h == "bald").count() <= 2, "{hair:?}");
}

/// A driver sits in the car they are in: head under the roof, hands at the wheel, feet over the floor.
#[test]
fn drivers_fit_their_cars() {
    for who in 0..drivers::PEOPLE {
        let m = drivers::sitting(who).unwrap();
        let (lo, hi) = m.vertices.iter().fold((Vec3::splat(9.0), Vec3::splat(-9.0)), |(a, b), v| (a.min(v.pos.into()), b.max(v.pos.into())));
        println!("driver {who}: {lo:.2} to {hi:.2}, {} triangles", m.indices.len() / 3);
        for (k, kind) in KINDS.iter().enumerate() {
            let (l, s) = look(kind);
            let w = if matches!(*kind, "bus" | "omnibus") { citybus::wheel(&l) } else if matches!(*kind, "vintage" | "delivery") { vintage::wheel(&l) } else { fitout::steering(&coach::Coach::new(l, kind, s.wheel_r, 10.0)) };
            let h = drivers::hips(k);
            let wheel = Vec3::new(-w.x as f32, w.z as f32, w.y as f32);
            let near = m.vertices.iter().map(|v| (Vec3::from(v.pos) + h - wheel).length()).fold(9.0, f32::min);
            println!("  {kind}: head {:.2} under the roof's {:.2}, feet {:.2} over the floor's {:.2}, {near:.2} m from the wheel's middle", h.y + hi.y, l.top, h.y + lo.y, l.floor);
            assert!(h.y + hi.y < l.top as f32 + 0.01, "{kind}: the head is through the roof");
            // (the side glass ends some 13 cm under the middle of the roof: seen from the pavement the face is in the window)
            assert!(h.y + hi.y < l.top as f32 - 0.10, "{kind}: the forehead is above the window");
            assert!(h.y + lo.y > l.floor as f32, "{kind}: the feet hang out under the floor");
            assert!(near < 0.24, "{kind}: the hands do not reach the wheel");
        }
    }
}

/// Nobody looks through a car by way of its wheel arches: a gap between the lining and the inner wall showed as a
/// white fleck over the tyre.
#[test]
fn wheel_arches_are_closed() {
    for kind in ["sedan", "hatch", "estate", "suv", "pickup", "classic", "van"] {
        let (l, s) = look(kind);
        let m = models::mesh(kind, models::Part::Whole, 0);
        let at = |i: u32| Vec3::from(m.vertices[i as usize].pos);
        let tris: Vec<[Vec3; 3]> = m.indices.chunks(3).map(|t| [at(t[0]), at(t[1]) - at(t[0]), at(t[2]) - at(t[0])]).collect();
        // (which way round the triangles go: the others are not drawn)
        let outward = |t: &[u32], k: &[Vec3; 3]| k[1].cross(k[2]).dot(crate::anim::unpack_snorm(m.vertices[t[0] as usize].normal)) > 0.0;
        let turn = if m.indices.chunks(3).zip(&tris).filter(|(t, k)| outward(t, k)).count() * 2 > tris.len() { 1.0 } else { -1.0 };
        let (hw, r, y) = (l.hw as f32, s.wheel_r as f32, l.axle_r as f32);
        let mut through = 0;
        for back in [-0.8, 0.8] {
            let eye = Vec3::new(-hw - 2.3, 1.5, y + back);
            for i in 0..60 * 6 {
                let (a, q) = ((20.0 + 140.0 * (i / 6) as f32 / 59.0).to_radians(), r + 0.042 * (i % 6) as f32 / 5.0);
                let d = (Vec3::new(-hw + 0.01, r + q * a.sin(), y - q * a.cos()) - eye).normalize();
                let ground = -eye.y / d.y;
                let far_side = d.y >= 0.0 || (eye + d * ground).x > hw;
                let hit = |k: &[Vec3; 3]| {
                    let h = d.cross(k[2]);
                    let det = k[1].dot(h);
                    if det * turn < 1e-10 {
                        return false;
                    }
                    let o = eye - k[0];
                    let q = o.cross(k[1]);
                    let (u, w) = (o.dot(h) / det, d.dot(q) / det);
                    u >= 0.0 && w >= 0.0 && u + w <= 1.0 && k[2].dot(q) / det > 0.0
                };
                through += usize::from(far_side && !tris.iter().any(hit));
            }
        }
        println!("{kind}: daylight on {through} of 720 rays");
        assert!(through <= 1, "{kind}: {through} rays go through");
    }
}

/// A bent car's own model is copied in the background: a frame asks and gets it later, a picture gets it at once.
#[test]
fn a_bent_car_does_not_hold_the_frame_up() {
    let t = std::time::Instant::now();
    let first = models::copy("hatch", 1, false);
    assert!(first.is_none() && t.elapsed().as_millis() < 100, "the first asker waits a few frames");
    assert!(models::copy("hatch", 1, true).is_some(), "a picture has no later frame");
    let mut got = None;
    for _ in 0..1200 {
        got = models::copy("hatch", 1, false);
        if got.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let v = got.expect("never ready");
    assert_eq!(v.mesh.vertices.len(), models::soft_now("hatch", 1).mesh.vertices.len());
}

/// What each shared mesh costs to make, for tuning.
#[test]
#[ignore]
fn cost_of_the_shared_meshes() {
    for lod in (0..models::LEVELS).rev() {
        for k in KINDS {
            let ms = [models::Part::Body, models::Part::Wheel, models::Part::Whole].map(|p| {
                let t = std::time::Instant::now();
                std::hint::black_box(models::mesh(k, p, lod));
                t.elapsed().as_secs_f32() * 1000.0
            });
            println!("level {lod} {k}: {ms:.1?} ms");
        }
    }
}
