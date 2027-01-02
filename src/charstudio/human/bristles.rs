//! Short hair of the face: beards, moustaches and stubble grown from the skin they stand on, brows whose hairs follow
//! the bone, and lashes along the lids. All of it is ribbons of the strand atlas (strands.rs), bound to the skin at
//! their roots, so it moves with the jaw, the lips, the brows and the lids.
//!
//! Places are on MakeHuman's neutral head, as in groom.rs.

use super::groom::{pigment, roots, tag, Ribbon, Root, Sink};
use super::pack::pack;
use super::profile::{Resolved, Rng};
use super::rig::{sstep, W};
use super::strands;
use super::wear::Wardrobe;
use super::{Mat, Piece};
use glam::Vec3;

const MOUTH: f32 = 6.690;

/// How much beard grows at a place of the neutral face, 0..1, by style (a line from the sideburn down the cheek to the
/// mouth's corner, free of the lips, ending above the throat), and how much of that is the moustache over the lip.
fn field(q: Vec3, style: &str, my: f32) -> (f32, f32) {
    let x = q.x.abs();
    let off = sstep(1.0, 1.35, (x / 0.27).hypot((q.y - my) / 0.085));
    let front = sstep(0.35, 0.7, q.z);
    let cheek = my + 0.07 + 1.15 * (x - 0.30).max(0.0).powf(1.3) + 0.012 * (q.z * 37.0).sin();
    // (shaved from halfway back under the jaw: not down the throat into the collar)
    let under = sstep(5.98, 6.20, q.y - 0.25 * (0.9 - q.z).clamp(0.0, 0.5)) * sstep(0.78, 1.02, q.z + 2.5 * (q.y - 6.17).max(0.0));
    // (up along the jaw it stays before the ear)
    // (what is only some days old thins out up the cheek over three fingers' width; a grown beard over one: cut
    // to a line it was a mask strapped on. Before the ear it meets the sideburn)
    let edge = if style == "stubble" { sstep(-0.10, 0.42, cheek - q.y + 0.05 * (q.x * 23.0 + q.y * 31.0).sin()).powf(1.4) } else { sstep(-0.05, 0.24, cheek + 0.16 * sstep(0.60, 0.76, x) - q.y + 0.03 * (q.x * 23.0 + q.y * 31.0).sin()).powf(1.25) };
    let beard = edge * off * under * sstep(7.33, 7.20, q.y) * sstep(0.02, 0.22, q.z - 0.62 * if style == "stubble" { sstep(6.60, 6.95, q.y) } else { sstep(6.12, 6.52, q.y) });
    // (it slopes from under the nose down to the mouth's corners: as high out there it is two patches on the cheeks)
    let nose = my + 0.175 - 0.115 * sstep(0.10, 0.33, x);
    let lip = sstep(0.0, 0.04, q.y - (my + 0.03)) * sstep(0.0, 0.05, nose - q.y) * sstep(0.0, 0.08, 0.33 - x) * off * front * (0.45 + 0.55 * sstep(0.0, 0.035, x));
    // (a moustache by itself ends at the corners of the mouth: a few hairs further down were black crumbs beside the lower lip)
    let down = if style == "moustache" { [-0.05, 0.02] } else { [-0.12, -0.03] };
    // (and close beside them, thinning out by degrees: single strokes on the cheek were a scribble)
    // (beside a goatee it is the same moustache, drawn on down to the chin)
    let alone = matches!(style, "moustache" | "goatee");
    let corner = if alone { sstep(0.0, 0.07, 0.32 - x) * sstep(0.20, 0.26, x) } else { sstep(0.0, 0.05, 0.075 - (x - 0.31).abs()) } * sstep(down[0], down[1], q.y - my) * sstep(0.0, 0.06, my + 0.08 - q.y) * front * if alone { 0.5 } else { 0.9 };
    let mou = lip.max(corner);
    // (and it ends under the chin: further back it is a stripe down the throat as soon as the head is raised. Narrower downwards)
    let chin = sstep(-0.02, 0.15, 0.27 - 0.10 * sstep(6.45, 6.15, q.y) - x + 0.02 * (q.y * 41.0).sin()) * sstep(0.0, 0.05, my - 0.075 - q.y) * sstep(6.06, 6.24, q.y) * off * front * sstep(1.20, 1.38, q.z);
    let all = match style {
        "moustache" => mou,
        "goatee" => chin.max(mou * 0.95),
        _ => beard.max(mou),
    };
    (all, if style == "goatee" { mou } else { lip })
}

/// A beard, a moustache or stubble.
pub fn beard(r: &Resolved, ward: &Wardrobe) -> Option<Piece> {
    let style = r.facial_hair.as_str();
    // (over the count of ribbons, their width)
    let (count, wide) = match r.detail.as_str() {
        "crowd" => (0.19, 2.2),
        "hero" => (1.7, 0.85),
        _ => (1.0, 1.0),
    };
    let stubble = style == "stubble";
    let mut g = Rng::new(r.seed ^ 0xbea2_d001);
    // how long it is worn (mm at the chin), how curly
    let (n, long) = match style {
        "stubble" => (1150, 1.6 + 1.6 * g.f()),
        "moustache" => (90, 8.0 + 6.0 * g.f()),
        "goatee" => (840, 8.0 + 12.0 * g.f()),
        // (a crowd's beard has as few as ever)
        "beard" => (if r.detail == "crowd" { 1950 } else { 1380 }, 11.0 + 22.0 * g.f().powf(1.4)),
        _ => return None,
    };
    let k = ward.body.marks.head.hh / 0.225;
    let curl = 0.25 + 0.75 * sstep(0.4, 0.8, r.ancestry[1]);
    let my = {
        let b = &pack().base;
        (b[467].y + b[468].y) * 0.5
    };
    debug_assert!((my - MOUTH).abs() < 0.3);
    let mut sink = Sink { p: Piece::new(if stubble { "stubble" } else { "beard" }, Mat::Beard), head: ward.body.bone("head"), chin: ward.body.marks.chin_y, both: !stubble && r.detail != "crowd" };
    sink.p.tex = "strands".into();
    sink.p.morph = true;
    let (ink, grey) = pigment(r.facial_hair_color, r.age);
    // (a beard is never as black as a head of hair: it is short, and light comes through it)
    sink.p.tint = [ink[0].max(0.026), ink[1].max(0.021), ink[2].max(0.018)];
    let reach = |q: Vec3| q.y > 5.85 && q.y < 7.45 && q.z > 0.0 && q.x.abs() < 0.86;
    // (the inside of the mouth has skin too)
    let grow = |q: Vec3| if q.z < 1.36 - 0.9 * q.x.abs() && q.x.abs() < 0.45 && q.y > my - 0.2 { (0.0, 0.0) } else { field(q, style, my) };
    let whole = !stubble && count > 0.5;
    if whole {
        // (under a moustache by itself only a breath of it, where it is thickest: on so narrow a strip its ragged edge was smeared
        // charcoal)
        shade(&mut sink, ward, k, my, tag(0.42, grey, 0.5), &|q| if style == "moustache" { 0.95 * grow(q).0 } else if style == "goatee" { if q.y > my - 0.06 { 0.95 } else { 0.72 } * grow(q).0 } else { grow(q).0 });
    } else if stubble && count > 0.5 {
        // (what one sees of stubble from a step away is an even shadow, with hairs in it: hairs alone were blots of dots on bare skin)
        shade(&mut sink, ward, k, my, tag(0.42, grey, 0.5), &|q| 0.30 * grow(q).0);
    }
    let mut all = roots(ward, (n as f32 * count) as usize, &mut g, reach, |q| grow(q).0 * if stubble || q.z < 1.0 { 1.0 } else { 1.0 - grow(q).1 });
    if !stubble {
        // (the lip is a hundredth of a beard's skin and gets its own share: spread over all of it, a moustache is a few hairs)
        all.extend(roots(ward, (if style == "moustache" { 820.0 } else if style == "goatee" { 760.0 } else { 420.0 } * count) as usize, &mut g, reach, |q| if style == "moustache" { grow(q).0 } else { grow(q).1 }));
    }
    for (i, root) in all.into_iter().enumerate() {
        // (under the hairs one sees a beard is dense with short ones: without them it is tufts on bare skin)
        let q = root.q;
        let x = q.x.abs();
        let lip = q.y > my + 0.02 && x < 0.36 && q.z > 1.0;
        // (the hairs of a moustache that stands free: single ones. Combed and clumped like a beard's, one beside a goatee was
        // crumbs on the lip)
        let single = style == "moustache" || style == "goatee" && (lip || x > 0.19 && q.y > my - 0.10);
        let (stubble, long) = if whole && !lip && !single && i % 5 > 2 { (true, 3.6) } else { (stubble, long) };
        let u = [g.f(), g.f(), g.f(), g.f()];
        // down the cheeks and a little forward; out to both sides from under the nose; forward and down under the chin
        let under = sstep(-0.2, -0.75, root.n.y);
        // (a moustache by itself falls over the corners: combed out as wide as a beard's, its ends curled up on the cheeks)
        let out = if single { 0.30 + x * 1.1 } else { 0.35 + x * 2.6 };
        let flow = if lip { Vec3::new(q.x.signum() * out, -0.75, 0.1) } else { Vec3::new(-q.x * 0.35, -1.0, 0.25 + 1.1 * under) };
        let bend = Vec3::new(g.normal(0.13), g.normal(0.09), g.normal(0.12)) * if lip && single { 0.8 } else if lip { 1.4 } else { 1.0 };
        let along = flow.normalize() + bend;
        let along = (along - root.n * along.dot(root.n)).normalize_or(Vec3::NEG_Y);
        // short on the cheeks, longest at the chin
        let at_chin = sstep(0.55, 0.1, x) * sstep(my - 0.05, my - 0.25, q.y);
        let mm = if stubble {
            long * (0.8 + 0.5 * u[0])
        } else if lip {
            (long * 0.6).clamp(6.5, 10.5) * (0.7 + 0.5 * u[0])
        } else {
            (5.0 + (long - 5.0) * (0.28 + 0.72 * at_chin)) * (0.65 + 0.6 * u[0])
        };
        // (a card is longer than its hairs: they start all along it)
        let len = mm * 0.001 * k * (if stubble { 1.0 } else { 0.75 + 0.25 * root.grow }) + 0.002 * k;
        let len = if stubble { mm * 0.001 * k / 0.17 } else { len };
        // (the lip bulges under the hairs that lie on it: as flat as a beard's they went in and out of it and left crumbs)
        let lift = if stubble { 0.10 } else if lip { 0.26 + 0.14 * u[1] } else { 0.20 + 0.16 * u[1] };
        let rows = if stubble { 2 } else { ((mm / 6.0) as usize).clamp(2, 5) + (count > 0.5) as usize };
        let mut line = Vec::with_capacity(rows);
        for i in 0..rows {
            let t = i as f32 / (rows - 1) as f32;
            let s = t * len;
            // it stands off at first and falls under its own weight
            let out = root.n * (lift * s * (1.0 - 0.45 * t) + if lip && !stubble { 0.0011 } else { 0.00025 } * k);
            let fall = Vec3::NEG_Y * (s * t * if lip || stubble { 0.05 } else { 0.40 });
            let sway = root.n.cross(along) * ((t * 5.0 + u[3] * 6.28).sin() * 0.0016 * curl * t * k * if stubble { 0.0 } else if lip { 0.3 } else { 1.0 });
            line.push(root.p + along * (s * (1.0 - 0.25 * t)) + out + fall + sway);
        }
        let face = (root.n + bend * 0.8).normalize_or(root.n);
        let w = (if stubble && whole { 0.0105 } else if stubble { 0.0088 } else { 0.0078 + 0.0032 * u[2] }) * k * wide;
        // (up the cheek, where it thins out, a few hairs each: whole cards by themselves are combs lying on the skin)
        // (single hairs: cards as wide as in a beard were blots)
        let w = if single { w * 0.72 } else { w };
        let w = if whole && !lip { w * (0.35 + 0.65 * sstep(0.1, 0.7, root.grow)) } else { w };
        let pick = (u[3] * 40.0) as usize;
        let tile = if single { strands::brow(u[2] >= 0.6) } else if stubble && whole { strands::crop(pick % 2) } else if stubble { strands::stubble(pick) } else if pick % 3 != 0 { strands::crop(pick % 2) } else { strands::coarse() };
        let share = (grey + 0.25 * at_chin * grey + (u[2] - 0.5) * 0.3 * grey).clamp(0.0, 1.0);
        let rib = Ribbon { line, face: vec![face; rows], lit: vec![], shard: 1.0, wide: [w, w, w * 0.75], tile, tag: tag(0.46 + 0.26 * (u[1] - 0.5), share, u[0]), occl: if stubble { [0.9, 1.0] } else { [0.62, 0.75 + 0.25 * u[0]] }, round: 0.25 };
        let mut ws = W::default();
        (0..3).for_each(|k| ws.mix(&ward.w[root.refs[k] as usize], root.w[k]));
        let ws = ws.limited();
        sink.lay(&rib, |_, _| (root.refs, root.w, ws));
    }
    Some(sink.p)
}

/// What lies under a full beard: the skin itself half a millimetre up in an even shade of hair, thinning out to its edge. Between
/// the hairs one sees more hair there, not skin.
fn shade(sink: &mut Sink, ward: &Wardrobe, k: f32, my: f32, tg: [f32; 2], grow: &dyn Fn(Vec3) -> f32) {
    let (p, tl) = (pack(), strands::cap());
    let much: Vec<f32> = p.base.iter().map(|q| if q.y > 5.85 && q.y < 7.45 && q.z > 0.0 && q.x.abs() < 0.86 { grow(*q) } else { 0.0 }).collect();
    // (a full beard's lies higher: flat over the bend of the jaw it let a patch of skin through)
    let stubble = sink.p.name == "stubble";
    let mut at = std::collections::HashMap::new();
    for t in p.skin_tri.iter().filter(|t| t.iter().any(|&i| much[i as usize] > 0.01)) {
        let v = t.map(|i| {
            *at.entry(i).or_insert_with(|| {
                let i = i as usize;
                let q = p.base[i];
                // (a moustache is thinner: hairs over skin, or it is a smudge under the nose)
                let cover = 0.86 * much[i].powf(1.3) * if q.y > my && q.x.abs() < 0.40 { if stubble { 0.60 } else { 0.80 } } else { 1.0 };
                let u = 0.5 + 0.4 * (i as f32 * 2.4).sin();
                sink.p.pos.push(ward.body.v[i] + ward.nrm[i] * (0.0002 + if stubble { 0.0004 } else { 0.0009 } * much[i]) * k);
                sink.p.nrm.push(ward.nrm[i]);
                sink.p.uv.push([tl.u[0] + (tl.u[1] - tl.u[0]) * u + tg[0], tl.v[0] + (tl.v[1] - tl.v[0]) * (0.02 + 0.93 * cover) + tg[1]]);
                sink.p.refs.push([i as u16; 3]);
                sink.p.ref_w.push([1.0, 0.0, 0.0]);
                sink.p.weights.push(ward.w[i].limited());
                sink.p.occl.push(1.0 - 0.3 * cover);
                sink.p.pos.len() as u32 - 1
            })
        });
        sink.p.tris.push(v);
    }
    // (as fine as the skin of a face close by: flat over its curve, the shade let the skin through in patches)
    // (a full beard's hairs lie over it)
    if sink.p.name == "stubble" {
        let base: Vec<u16> = sink.p.refs.iter().map(|r| r[0]).collect();
        sink.p.refine(|t| t.iter().all(|&i| super::fine_face(p.base[base[i as usize] as usize])));
    }
}

/// The skin in front at (x, y) of the neutral face, as a root.
fn front(ward: &Wardrobe, x: f32, y: f32) -> Option<Root> {
    let p = pack();
    let b = ward.body;
    let mut best: Option<(f32, [usize; 3], [f32; 3])> = None;
    for t in &p.skin_tri {
        let t = t.map(|i| i as usize);
        let q = t.map(|i| p.base[i]);
        if q.iter().all(|q| q.y < y) || q.iter().all(|q| q.y > y) || q[0].z < 1.0 {
            continue;
        }
        let e = |a: Vec3, b: Vec3| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
        let w = [e(q[1], q[2]), e(q[2], q[0]), e(q[0], q[1])];
        let all = w[0] + w[1] + w[2];
        if all <= 1e-9 || w.iter().any(|x| *x < 0.0) {
            continue;
        }
        let w = w.map(|x| x / all);
        let z = (0..3).map(|k| q[k].z * w[k]).sum::<f32>();
        if best.is_none_or(|b| z > b.0) {
            best = Some((z, t, w));
        }
    }
    let (z, t, w) = best?;
    let m = |f: &dyn Fn(usize) -> Vec3| (0..3).map(|k| f(t[k]) * w[k]).sum::<Vec3>();
    Some(Root { p: m(&|i| b.v[i]), n: m(&|i| ward.nrm[i]).normalize_or(Vec3::Z), q: Vec3::new(x, y, z), refs: t.map(|i| i as u16), w, grow: 1.0 })
}

/// The colour of brows and lashes: darker than fair hair, and grey later than it.
fn brow_ink(r: &Resolved) -> ([f32; 3], f32) {
    let (c, grey) = pigment(r.hair_color, r.age);
    let l = c.iter().sum::<f32>() / 3.0;
    let k = if l > 0.12 { 0.50 } else { 0.95 };
    // (single hairs with skin between them are never the black of a whole head of hair)
    ([0, 1, 2].map(|i| (c[i] * k + [0.012, 0.008, 0.006][i]).clamp(0.004, 1.0)), (grey * 1.1 - 0.25).clamp(0.0, 1.0))
}

/// Brows: a few hundred hairs over the edge of the brow bone, upright by the nose, turning over the arch and lying along
/// the tail, those from above combed down and those from below up.
pub fn brows(r: &Resolved, ward: &Wardrobe) -> Piece {
    let mut g = Rng::new(r.seed ^ 0xb40e_77a1);
    let man = r.sex >= 0.5;
    let k = ward.body.marks.head.hh / 0.225;
    let mut sink = Sink { p: Piece::new("brows", Mat::Brow), head: ward.body.bone("head"), chin: ward.body.marks.chin_y, both: false };
    sink.p.tex = "strands".into();
    sink.p.morph = true;
    let (ink, grey) = brow_ink(r);
    sink.p.tint = ink;
    let crowd = r.detail == "crowd";
    let (thick, arch, start) = (if man { 0.030 + 0.016 * g.f() } else { 0.025 + 0.013 * g.f() }, if man { 0.0 } else { 0.007 } + 0.012 * g.f(), 0.085 + 0.03 * g.f());
    let thick = thick * if r.age < 12.0 { 0.75 } else { 1.0 };
    let bushy = 0.8 + 0.3 * g.f() + 0.3 * sstep(50.0, 75.0, r.age) * man as u32 as f32;
    let n = if crowd { 26 } else if man { 165 } else { 190 };
    // the brow's middle line and half its height, along it
    let mid = |s: f32| 7.400 + (0.036 + arch) * sstep(-0.05, 0.66, s) - (0.036 + arch) * sstep(0.55, 1.15, s);
    // (fullest a third of the way out, then ever narrower to the temple: as high all along, a man's were two bars)
    let (wane, from) = if man { (0.72, 0.34) } else { (0.50, 0.50) };
    let half = |s: f32| thick * (0.34 + 0.66 * sstep(-0.04, 0.32, s)) * (1.0 - wane * sstep(from, 1.05, s));
    for side in [1.0f32, -1.0] {
        if !crowd && man {
            // (an even shade under the hairs, as of a beard: between them one sees more of them, and without it they gather in blots.
            // A woman's are finer and closer instead: a shade shows round them as a painted edge)
            let (tl, tg) = (strands::cap(), tag(0.42, grey, 0.5));
            const N: usize = 16;
            let mut last: Option<[u32; 5]> = None;
            for i in 0..=N {
                let s = -0.03 + 1.06 * i as f32 / N as f32;
                let mut row = [0u32; 5];
                let mut whole = true;
                for (j, id) in row.iter_mut().enumerate() {
                    let a = (j as f32 - 2.0) * 0.6;
                    let Some(root) = front(ward, side * (start + (0.525 - start) * s), mid(s) + a * half(s)) else {
                        whole = false;
                        break;
                    };
                    let cover = 0.42 * [0.0, 0.75, 1.0, 0.75, 0.0][j] * sstep(-0.03, 0.30, s) * sstep(1.03, 0.75, s);
                    let u = 0.5 + 0.4 * (i as f32 * 2.4 + j as f32).sin();
                    sink.p.pos.push(root.p + root.n * (0.0007 * k));
                    sink.p.nrm.push(root.n);
                    sink.p.uv.push([tl.u[0] + (tl.u[1] - tl.u[0]) * u + tg[0], tl.v[0] + (tl.v[1] - tl.v[0]) * (0.02 + 0.93 * cover) + tg[1]]);
                    sink.p.refs.push(root.refs);
                    sink.p.ref_w.push(root.w);
                    let mut ws = W::default();
                    (0..3).for_each(|k| ws.mix(&ward.w[root.refs[k] as usize], root.w[k]));
                    sink.p.weights.push(ws.limited());
                    sink.p.occl.push(1.0 - 0.15 * cover);
                    *id = sink.p.pos.len() as u32 - 1;
                }
                if let (Some(b), true) = (last, whole) {
                    for j in 0..4 {
                        let q = [b[j], row[j], row[j + 1], b[j + 1]];
                        // (seen from the front on both sides of the face)
                        let q = if side > 0.0 { q } else { [q[3], q[2], q[1], q[0]] };
                        sink.p.tris.push([q[0], q[1], q[2]]);
                        sink.p.tris.push([q[0], q[2], q[3]]);
                    }
                }
                last = whole.then_some(row);
            }
        }
        for i in 0..n {
            let u = [g.f(), g.f(), g.f(), g.f()];
            // along the brow, denser through the middle, and across it (-1 the lower edge .. 1 the upper)
            let s = (i as f32 + u[0]) / n as f32;
            let across = (u[1] + u[2]) - 1.0;
            // (it thins out towards the temple: as close there as over the eye, its end is a drawn line)
            if !crowd && u[3] * 0.8 < sstep(0.70, 1.08, s) {
                continue;
            }
            // (nor do all end at one height: along the top they stand further apart)
            if !crowd && man && across > 0.25 && u[2] * 0.9 < sstep(0.25, 1.0, across) {
                continue;
            }
            let x = start + (0.525 - start) * s;
            // (they rise from their roots: rooted evenly their tips would gather in a line along the top)
            let y = mid(s) + (across - if man { 0.0 } else { 0.22 }) * half(s);
            let Some(root) = front(ward, side * x, y) else { continue };
            // upright at the nose, along the brow further out
            let turn = sstep(-0.05, 0.42, s);
            let rise = (1.15 - 1.2 * turn) - across * (0.25 + 0.45 * turn) - 0.26 * sstep(0.60, 1.0, s) + g.normal(if man { 0.17 } else { 0.11 } + 0.08 * sstep(0.6, 1.0, s));
            let along = Vec3::new(side * (0.30 + 0.9 * turn), rise, 0.0);
            let along = (along - root.n * along.dot(root.n)).normalize_or(Vec3::Y);
            let len = (0.0056 + 0.0034 * u[3]) * k * bushy * (1.0 - 0.25 * sstep(0.7, 1.0, s)) * if crowd { 1.25 } else { 1.0 };
            let line: Vec<Vec3> = [0.0f32, 0.5, 1.0].iter().map(|&t| root.p + along * (len * t) + root.n * (0.0008 + 0.0009 * t * (1.3 - t)) * k).collect();
            let w = if crowd { 0.0034 } else if man { 0.0020 } else { 0.0016 } * k * if crowd { 2.2 } else { 1.0 } * (1.0 - 0.3 * sstep(0.7, 1.0, s));
            let rib = Ribbon { line, face: vec![root.n; 3], lit: vec![], shard: 1.0, wide: [w, w, w * 0.8], tile: strands::brow(!crowd), tag: tag(0.40 + 0.25 * u[3], grey + (u[1] - 0.5) * 0.4 * grey, u[0]), occl: [0.8, 1.0], round: 0.1 };
            let mut ws = W::default();
            (0..3).for_each(|k| ws.mix(&ward.w[root.refs[k] as usize], root.w[k]));
            let ws = ws.limited();
            sink.lay(&rib, |_, _| (root.refs, root.w, ws));
        }
    }
    sink.p
}

/// The lids' edges and where the lashes of MakeHuman's strips end, from the nose outwards (the left eye).
const UPPER: ([[f32; 3]; 12], [[f32; 3]; 12]) = (
    [[0.184, 7.279, 1.379], [0.198, 7.285, 1.389], [0.213, 7.295, 1.392], [0.237, 7.309, 1.397], [0.268, 7.321, 1.405], [0.311, 7.329, 1.408], [0.347, 7.327, 1.405], [0.379, 7.322, 1.397], [0.405, 7.314, 1.387], [0.422, 7.307, 1.379], [0.431, 7.300, 1.372], [0.437, 7.294, 1.367]],
    [[0.182, 7.286, 1.406], [0.191, 7.296, 1.410], [0.208, 7.311, 1.415], [0.231, 7.328, 1.423], [0.266, 7.345, 1.435], [0.307, 7.358, 1.441], [0.346, 7.362, 1.441], [0.381, 7.362, 1.436], [0.411, 7.358, 1.429], [0.438, 7.349, 1.421], [0.463, 7.337, 1.413], [0.488, 7.319, 1.404]],
);
const LOWER: ([[f32; 3]; 12], [[f32; 3]; 12]) = (
    [[0.191, 7.257, 1.385], [0.207, 7.256, 1.387], [0.223, 7.251, 1.391], [0.245, 7.247, 1.399], [0.275, 7.243, 1.407], [0.310, 7.238, 1.411], [0.349, 7.240, 1.408], [0.382, 7.246, 1.396], [0.405, 7.258, 1.384], [0.419, 7.265, 1.373], [0.426, 7.271, 1.367], [0.432, 7.275, 1.362]],
    [[0.183, 7.243, 1.402], [0.199, 7.232, 1.404], [0.219, 7.222, 1.409], [0.243, 7.215, 1.415], [0.274, 7.207, 1.422], [0.311, 7.204, 1.425], [0.349, 7.203, 1.421], [0.381, 7.205, 1.412], [0.406, 7.211, 1.401], [0.433, 7.221, 1.391], [0.448, 7.230, 1.387], [0.455, 7.236, 1.384]],
);

/// Lashes, a few hairs to a ribbon, bound to the lids like MakeHuman's strips. `strip` is one of those: its bound
/// vertices on this body, on the neutral one, and what they hang on.
pub fn lashes(r: &Resolved, ward: &Wardrobe, here: &[Vec3], neutral: &[Vec3], refs: &[[u16; 3]], ref_w: &[[f32; 3]]) -> Piece {
    let mut g = Rng::new(r.seed ^ 0x1a54_e500);
    let head = ward.body.bone("head");
    let mut sink = Sink { p: Piece::new("lashes", Mat::Lash), head, chin: ward.body.marks.chin_y, both: true };
    sink.p.tex = "strands".into();
    sink.p.morph = true;
    let c = brow_ink(r).0;
    sink.p.tint = c.map(|x| ((x - 0.012).max(0.0) * 0.45).min(0.06) + 0.005);
    let woman = r.sex < 0.5 && r.age > 12.0;
    let k = ward.body.marks.head.hh / 0.225;
    for side in [1.0f32, -1.0] {
        for (rows, n, reach, wide) in [(&UPPER, 44, if woman { 1.55 } else { 1.20 }, 0.0020), (&LOWER, 24, if woman { 0.85 } else { 0.70 }, 0.0016)] {
            let near = |q: [f32; 3]| {
                let q = Vec3::new(q[0] * side, q[1], q[2]);
                (0..neutral.len()).min_by(|&a, &b| (neutral[a] - q).length_squared().total_cmp(&(neutral[b] - q).length_squared())).unwrap_or(0)
            };
            let (root, tip) = (rows.0.map(near), rows.1.map(near));
            for i in 0..n {
                let u = [g.f(), g.f(), g.f()];
                let s = ((i as f32 + 0.2 + 0.6 * u[0]) / n as f32) * 10.98;
                let (a, t) = (s as usize, s.fract());
                let (p, q) = (here[root[a]].lerp(here[root[a + 1]], t), here[tip[a]].lerp(here[tip[a + 1]], t));
                // (longest over the outer half of the eye)
                let l = reach * (0.65 + 0.45 * sstep(1.0, 7.5, s)) * (0.8 + 0.35 * u[1]);
                let out = (q - p) * l;
                let fan = Vec3::new(side * g.normal(0.10), 0.0, 0.0) * out.length();
                // they leave the lid forwards and curl up (the lower ones down)
                let line = vec![p, p + out * 0.55 + Vec3::Z * (out.length() * 0.10) - Vec3::Y * (out.y * 0.14), p + out + fan];
                let along = out.normalize_or(Vec3::Z);
                let face = (Vec3::X * side).cross(along).normalize_or(Vec3::Y);
                let face = if face.y < 0.0 { -face } else { face };
                let w = wide * k * (0.8 + 0.4 * u[2]);
                let rib = Ribbon { line, face: vec![face; 3], lit: vec![], shard: 1.0, wide: [w, w, w * 0.8], tile: strands::lash(), tag: tag(0.45, 0.0, u[0]), occl: [0.6, 0.9], round: 0.0 };
                let v = root[if t < 0.5 { a } else { a + 1 }];
                sink.lay(&rib, |_, _| (refs[v], ref_w[v], W::one(head)));
            }
        }
    }
    sink.p
}
