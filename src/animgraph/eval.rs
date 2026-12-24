//! Running a graph: pose operations (sample, blend, additive, masks), blend spaces, state machines,
//! root motion and events.

use super::def::*;
use crate::anim::{Model, Trs};
use glam::{Quat, Vec2, Vec3};
use serde_json::{json, Value};

/// Most states a machine keeps blending at once (older ones are dropped).
const MAX_CHAIN: usize = 4;

/// Root motion of one frame in model space: horizontal translation and turn about +Y (radians).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub t: Vec3,
    pub yaw: f32,
}

impl Motion {
    fn scaled(self, w: f32) -> Motion {
        Motion { t: self.t * w, yaw: self.yaw * w }
    }
    fn add(self, o: Motion) -> Motion {
        Motion { t: self.t + o.t, yaw: self.yaw + o.yaw }
    }
    fn lerp(self, o: Motion, w: f32) -> Motion {
        self.scaled(1.0 - w).add(o.scaled(w))
    }
}

/// The runtime state of one node (mirrors the node tree).
#[derive(Clone, Debug, Default)]
pub struct Rt {
    /// clip: seconds into it; blend space: phase 0..1
    pub time: f32,
    /// not evaluated yet (events at the start time fire, no root motion on the first frame)
    pub fresh: bool,
    /// normalised time since the node started (1 = one pass), not wrapped
    pub norm: f32,
    /// the node's share of the final pose last frame
    pub weight: f32,
    pub children: Vec<Rt>,
    /// blend: each child's local weight last frame
    pub weights: Vec<f32>,
    /// machine: the states being blended, oldest first; the last one is the current state
    pub chain: Vec<Entry>,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub state: usize,
    pub rt: Rt,
    /// progress of the blend into this state, 0..1 (1: fully in)
    pub p: f32,
    pub dur: f32,
    pub curve: Curve,
}

impl Rt {
    pub fn new(n: &Node) -> Rt {
        let mut rt = Rt { fresh: true, ..Default::default() };
        match n {
            Node::Clip { .. } => {}
            Node::Blend1d { points, .. } => rt.children = points.iter().map(|p| Rt::new(&p.1)).collect(),
            Node::Blend2d { points, .. } => rt.children = points.iter().map(|p| Rt::new(&p.1)).collect(),
            Node::Blend { base, top, .. } => rt.children = vec![Rt::new(base), Rt::new(top)],
            Node::Machine(m) => rt.chain = vec![Entry { state: m.start, rt: Rt::new(&m.states[m.start].1), p: 1.0, dur: 0.0, curve: Curve::Linear }],
        }
        rt
    }
}

/// A clip that played this frame: its share of the layer and the events it passed.
#[derive(Clone, Debug)]
pub struct Hit {
    pub layer: usize,
    pub clip: usize,
    pub weight: f32,
    pub events: Vec<String>,
}

pub struct Cx<'a> {
    pub model: &'a Model,
    pub params: &'a mut [f32],
    pub dt: f32,
    pub layer: usize,
    pub hits: Vec<Hit>,
    pub root: Option<&'a RootMotion>,
}

/// Twist about +Y of a rotation, in radians.
pub fn yaw_of(q: Quat) -> f32 {
    let a = 2.0 * q.y.atan2(q.w);
    let pi = std::f32::consts::PI;
    (a + pi).rem_euclid(2.0 * pi) - pi
}

/// Additive: `base` plus `w` times the difference between `add` and `reference` (local space).
pub fn additive(base: &Trs, add: &Trs, reference: &Trs, w: f32) -> Trs {
    let dr = (reference.r.inverse() * add.r).normalize();
    let dr = Quat::IDENTITY.slerp(dr, w);
    let ds = add.s / reference.s.max(Vec3::splat(1e-6));
    Trs { t: base.t + (add.t - reference.t) * w, r: (base.r * dr).normalize(), s: base.s * Vec3::ONE.lerp(ds, w) }
}

/// Put `top` over `out` with weight `w`, a bone mask and override or additive blending.
pub fn overlay(out: &mut [Trs], top: &[Trs], over: &Overlay, w: f32) {
    if w <= 0.0 {
        return;
    }
    for i in 0..out.len().min(top.len()) {
        let m = w * over.mask.as_ref().and_then(|m| m.weights.get(i)).copied().unwrap_or(1.0);
        if m <= 0.0 {
            continue;
        }
        out[i] = match &over.additive {
            Some(a) => additive(&out[i], &top[i], a.pose.get(i).unwrap_or(&top[i]), m),
            None => out[i].lerp(&top[i], m),
        };
    }
}

/// Weights of a 1D blend space at `x`: the two neighbours share it linearly.
pub fn weights_1d(ats: &[f32], x: f32) -> Vec<f32> {
    let n = ats.len();
    let mut w = vec![0.0; n];
    if n == 0 {
        return w;
    }
    if x <= ats[0] {
        w[0] = 1.0;
    } else if x >= ats[n - 1] {
        w[n - 1] = 1.0;
    } else {
        let i = ats.partition_point(|a| *a <= x).clamp(1, n - 1);
        let f = (x - ats[i - 1]) / (ats[i] - ats[i - 1]);
        w[i - 1] = 1.0 - f;
        w[i] = f;
    }
    w
}

fn signed_angle(a: Vec2, b: Vec2) -> f32 {
    if a.length_squared() < 1e-12 || b.length_squared() < 1e-12 {
        return 0.0;
    }
    a.perp_dot(b).atan2(a.dot(b))
}

/// Weights of a 2D blend space at `p` by gradient bands (Johansen 2009): cartesian, or directional
/// (polar: speed and angle, for strafing sets where samples sit on rings around an idle at the centre).
pub fn weights_2d(pts: &[[f32; 2]], p: [f32; 2], directional: bool) -> Vec<f32> {
    let n = pts.len();
    if n == 1 {
        return vec![1.0];
    }
    let p = Vec2::from(p);
    let mut h = vec![1.0f32; n];
    for i in 0..n {
        let pi = Vec2::from(pts[i]);
        for (j, pj) in pts.iter().enumerate() {
            if i == j {
                continue;
            }
            let pj = Vec2::from(*pj);
            let (vij, vip) = if directional {
                let (mi, mj, m) = (pi.length(), pj.length(), p.length());
                let mean = ((mi + mj) * 0.5).max(1e-6);
                // the angle term uses the sample's own direction when one end is the centre
                let ang_ij = signed_angle(pi, pj);
                let ang_ip = signed_angle(pi, p);
                (Vec2::new((mj - mi) / mean, ang_ij), Vec2::new((m - mi) / mean, ang_ip))
            } else {
                (pj - pi, p - pi)
            };
            let l2 = vij.length_squared();
            let hij = if l2 < 1e-12 { 1.0 } else { (1.0 - vip.dot(vij) / l2).clamp(0.0, 1.0) };
            h[i] = h[i].min(hij);
        }
    }
    let sum: f32 = h.iter().sum();
    if sum > 1e-6 {
        h.iter_mut().for_each(|x| *x /= sum);
    } else {
        // outside every band: the nearest sample
        let k = (0..n).min_by(|a, b| (Vec2::from(pts[*a]) - p).length_squared().total_cmp(&(Vec2::from(pts[*b]) - p).length_squared())).unwrap_or(0);
        h = vec![0.0; n];
        h[k] = 1.0;
    }
    h
}

fn blend_weights(n: &Node, params: &[f32]) -> Vec<f32> {
    match n {
        Node::Blend1d { param, points, .. } => {
            let ats: Vec<f32> = points.iter().map(|p| p.0).collect();
            weights_1d(&ats, params.get(*param).copied().unwrap_or(0.0))
        }
        Node::Blend2d { x, y, points, directional, .. } => {
            let pts: Vec<[f32; 2]> = points.iter().map(|p| p.0).collect();
            weights_2d(&pts, [params.get(*x).copied().unwrap_or(0.0), params.get(*y).copied().unwrap_or(0.0)], *directional)
        }
        _ => vec![],
    }
}

fn children(n: &Node) -> Vec<&Node> {
    match n {
        Node::Blend1d { points, .. } => points.iter().map(|p| &p.1).collect(),
        Node::Blend2d { points, .. } => points.iter().map(|p| &p.1).collect(),
        _ => vec![],
    }
}

/// Seconds one pass of a node takes at its speed (for sync: blend spaces run at the weighted length).
pub fn duration(n: &Node, rt: &Rt, model: &Model, params: &[f32]) -> f32 {
    match n {
        Node::Clip { idx, speed, .. } => {
            let s = speed.get(params).abs();
            model.clips[*idx].duration.max(1e-3) / s.max(1e-3)
        }
        Node::Blend1d { .. } | Node::Blend2d { .. } => {
            let w = blend_weights(n, params);
            children(n).iter().zip(&w).zip(&rt.children).filter(|((_, w), _)| **w > 0.0).map(|((c, w), r)| w * duration(c, r, model, params)).sum::<f32>().max(1e-3)
        }
        Node::Blend { base, .. } => duration(base, &rt.children[0], model, params),
        Node::Machine(m) => match rt.chain.last() {
            Some(e) => duration(&m.states[e.state].1, &e.rt, model, params),
            None => 1.0,
        },
    }
}

/// Start a node at a phase (0..1) of its pass: used when a transition matches phase.
pub fn set_phase(n: &Node, rt: &mut Rt, model: &Model, params: &[f32], ph: f32) {
    let ph = ph.rem_euclid(1.0);
    match n {
        Node::Clip { idx, speed, .. } => {
            let d = model.clips[*idx].duration.max(1e-3);
            rt.time = if speed.get(params) >= 0.0 { ph * d } else { (1.0 - ph) * d };
            rt.norm = ph;
            rt.fresh = false;
        }
        Node::Blend1d { .. } | Node::Blend2d { .. } => {
            rt.time = ph;
            rt.norm = ph;
            for (c, r) in children(n).into_iter().zip(rt.children.iter_mut()) {
                set_phase(c, r, model, params, ph);
            }
        }
        Node::Blend { base, top, .. } => {
            set_phase(base, &mut rt.children[0], model, params, ph);
            set_phase(top, &mut rt.children[1], model, params, ph);
        }
        Node::Machine(_) => {}
    }
}

/// Root motion between two times of a clip (no wrap in between).
fn clip_motion(cx: &Cx, clip: usize, a: f32, b: f32) -> Motion {
    let Some(rm) = cx.root else { return Motion::default() };
    let (ta, tb) = (cx.model.sample_node(clip, rm.idx, a), cx.model.sample_node(clip, rm.idx, b));
    let (_, pr, _) = rm.parent.to_scale_rotation_translation();
    let d = rm.parent.transform_vector3(tb.t - ta.t);
    let yaw = if rm.yaw { yaw_of((pr * tb.r) * (pr * ta.r).inverse()) } else { 0.0 };
    Motion { t: Vec3::new(d.x, 0.0, d.z), yaw }
}

fn lerp_into(acc: &mut [Trs], p: &[Trs], w: f32) {
    for (a, b) in acc.iter_mut().zip(p) {
        *a = a.lerp(b, w);
    }
}

/// Evaluate a node: advance its time by `cx.dt` (or to the phase `sync` of a synchronised blend),
/// write its pose to `out` and return its root motion. `w` is its share of the layer.
pub fn eval(n: &Node, rt: &mut Rt, cx: &mut Cx, w: f32, sync: Option<f32>, out: &mut Vec<Trs>) -> Motion {
    rt.weight = w;
    match n {
        Node::Clip { idx, speed, looping, events, .. } => {
            let c = &cx.model.clips[*idx];
            let d = c.duration.max(1e-3);
            let sp = speed.get(cx.params);
            let fwd = sp >= 0.0;
            let prev = rt.time;
            let (end, start) = if fwd { (d, 0.0) } else { (0.0, d) };
            let (new, wrapped) = match sync {
                Some(ph) => {
                    let new = if fwd { ph * d } else { (1.0 - ph) * d };
                    let wrapped = !rt.fresh && if fwd { new < prev - 1e-6 } else { new > prev + 1e-6 };
                    let step = if fwd { new - prev } else { prev - new };
                    rt.norm += if rt.fresh { ph } else { (step / d).rem_euclid(1.0) };
                    (new, wrapped)
                }
                None if *looping => {
                    let raw = prev + cx.dt * sp;
                    rt.norm += (cx.dt * sp).abs() / d;
                    (raw.rem_euclid(d), raw >= d || raw < 0.0)
                }
                None => {
                    let new = (prev + cx.dt * sp).clamp(0.0, d);
                    rt.norm = if fwd { new / d } else { (d - new) / d };
                    (new, false)
                }
            };
            // events passed between prev and new, in the direction of play
            let mut fired = vec![];
            let passed = |t: f32, a: f32, b: f32, incl_a: bool| -> bool {
                if fwd { (t > a || (incl_a && t >= a)) && t <= b } else { (t < a || (incl_a && t <= a)) && t >= b }
            };
            for e in events {
                let hit = if wrapped { passed(e.time, prev, end, false) || passed(e.time, start, new, true) } else { passed(e.time, prev, new, rt.fresh) };
                if hit {
                    fired.push(e.name.clone());
                }
            }
            let motion = if rt.fresh || cx.root.is_none() || cx.layer != 0 {
                Motion::default()
            } else if wrapped {
                clip_motion(cx, *idx, prev, end).add(clip_motion(cx, *idx, start, new))
            } else {
                clip_motion(cx, *idx, prev, new)
            };
            rt.time = new;
            rt.fresh = false;
            out.clear();
            out.extend_from_slice(cx.model.rest_pose());
            // (a clip with no share of the pose only keeps its clock)
            if w > 0.0 {
                cx.model.sample_into(*idx, new, out);
            }
            cx.hits.push(Hit { layer: cx.layer, clip: *idx, weight: w, events: fired });
            motion
        }
        Node::Blend1d { sync: own, .. } | Node::Blend2d { sync: own, .. } => {
            let ws = blend_weights(n, cx.params);
            let kids = children(n);
            let child_sync = if *own {
                Some(match sync {
                    Some(ph) => {
                        rt.time = ph;
                        ph
                    }
                    None => {
                        let d = duration(n, rt, cx.model, cx.params);
                        if !rt.fresh {
                            rt.time = (rt.time + cx.dt / d).rem_euclid(1.0);
                            rt.norm += cx.dt / d;
                        }
                        rt.time
                    }
                })
            } else {
                sync
            };
            rt.fresh = false;
            let mut motion = Motion::default();
            let mut tmp = vec![];
            let mut cum = 0.0;
            let mut first = true;
            for (k, (c, r)) in kids.iter().zip(rt.children.iter_mut()).enumerate() {
                let wk = ws[k];
                let m = eval(c, r, cx, w * wk, child_sync, &mut tmp);
                motion = motion.add(m.scaled(wk));
                if wk <= 0.0 {
                    continue;
                }
                cum += wk;
                if first {
                    out.clear();
                    out.extend_from_slice(&tmp);
                    first = false;
                } else {
                    lerp_into(out, &tmp, wk / cum);
                }
            }
            if !*own {
                // the heaviest child's progress
                if let Some(k) = (0..ws.len()).max_by(|a, b| ws[*a].total_cmp(&ws[*b])) {
                    rt.norm = rt.children[k].norm;
                }
            }
            rt.weights = ws;
            motion
        }
        Node::Blend { base, top, over } => {
            let wv = over.weight.get(cx.params).clamp(0.0, 1.0);
            let motion = eval(base, &mut rt.children[0], cx, w, sync, out);
            let mut tmp = vec![];
            eval(top, &mut rt.children[1], cx, w * wv, sync, &mut tmp);
            overlay(out, &tmp, over, wv);
            rt.norm = rt.children[0].norm;
            rt.weights = vec![1.0 - wv, wv];
            rt.fresh = false;
            motion
        }
        Node::Machine(m) => {
            rt.fresh = false;
            // 1. at most one transition a frame, from the current state (or any state)
            let cur = rt.chain.last().map(|e| (e.state, e.rt.norm));
            if let Some((cs, cnorm)) = cur {
                for t in &m.transitions {
                    match t.from {
                        Some(f) if f != cs => continue,
                        None if t.to == cs && !t.to_self => continue,
                        _ => {}
                    }
                    if t.exit_time.is_some_and(|et| cnorm < et) {
                        continue;
                    }
                    if !t.when.iter().all(|c| c.test(cx.params)) {
                        continue;
                    }
                    for c in &t.when {
                        if let Cond::Trigger(i) = c {
                            cx.params[*i] = 0.0;
                        }
                    }
                    let node = &m.states[t.to].1;
                    let mut nrt = Rt::new(node);
                    if t.match_phase {
                        set_phase(node, &mut nrt, cx.model, cx.params, cnorm);
                    }
                    let e = Entry { state: t.to, rt: nrt, p: if t.duration <= 0.0 { 1.0 } else { 0.0 }, dur: t.duration, curve: t.curve };
                    if e.p >= 1.0 {
                        rt.chain.clear();
                    }
                    rt.chain.push(e);
                    while rt.chain.len() > MAX_CHAIN {
                        rt.chain.remove(0);
                    }
                    break;
                }
            }
            // 2. blends progress; states fully covered by a later one are dropped
            for e in rt.chain.iter_mut().skip(1) {
                if e.dur > 0.0 {
                    e.p = (e.p + cx.dt / e.dur).min(1.0);
                } else {
                    e.p = 1.0;
                }
            }
            if let Some(k) = (1..rt.chain.len()).rev().find(|k| rt.chain[*k].p >= 1.0) {
                rt.chain.drain(0..k);
            }
            rt.chain[0].p = 1.0;
            // 3. each state's share: its blend-in times what the later ones leave
            let n = rt.chain.len();
            let mut shares = vec![0.0; n];
            let mut left = 1.0;
            for k in (0..n).rev() {
                let c = rt.chain[k].curve.apply(rt.chain[k].p);
                let c = if k == 0 { 1.0 } else { c };
                shares[k] = left * c;
                left *= 1.0 - c;
            }
            // 4. evaluate oldest first and fold the poses
            let mut motion = Motion::default();
            let mut tmp = vec![];
            for (k, (e, share)) in rt.chain.iter_mut().zip(&shares).enumerate() {
                let c = if k == 0 { 1.0 } else { e.curve.apply(e.p) };
                let mk = eval(&m.states[e.state].1, &mut e.rt, cx, w * share, None, if k == 0 { &mut *out } else { &mut tmp });
                if k == 0 {
                    motion = mk;
                } else {
                    lerp_into(out, &tmp, c);
                    motion = motion.lerp(mk, c);
                }
            }
            rt.norm = rt.chain.last().map(|e| e.rt.norm).unwrap_or(0.0);
            rt.weights = shares;
            motion
        }
    }
}

/// Take the root's horizontal motion (and yaw) out of a pose, keeping it where it stands at rest.
pub fn strip_root(pose: &mut [Trs], rm: &RootMotion) {
    let Some(n) = pose.get_mut(rm.idx) else { return };
    let inv = rm.parent.inverse();
    let reference = rm.parent.transform_point3(rm.rest.t);
    let mut m = rm.parent.transform_point3(n.t);
    m.x = reference.x;
    m.z = reference.z;
    n.t = inv.transform_point3(m);
    if rm.yaw {
        let (_, pr, _) = rm.parent.to_scale_rotation_translation();
        let qm = pr * n.r;
        let tw = yaw_of(qm * (pr * rm.rest.r).inverse());
        n.r = (pr.inverse() * Quat::from_rotation_y(-tw) * qm).normalize();
    }
}

/// The state of a node for anim_graph_state.
pub fn node_json(n: &Node, rt: &Rt, g: &Graph, model: &Model, params: &[f32]) -> Value {
    match n {
        Node::Clip { idx, .. } => json!({"clip": model.clips[*idx].name, "weight": rt.weight, "time": rt.time, "normalized_time": rt.norm.rem_euclid(1.0), "loops": rt.norm.floor()}),
        Node::Blend1d { param, .. } => json!({
            "blend1d": g.params[*param].name, "value": params.get(*param), "weight": rt.weight, "phase": rt.time,
            "children": children(n).iter().zip(&rt.children).map(|(c, r)| node_json(c, r, g, model, params)).collect::<Vec<_>>(),
        }),
        Node::Blend2d { x, y, .. } => json!({
            "blend2d": [g.params[*x].name, g.params[*y].name], "value": [params.get(*x), params.get(*y)], "weight": rt.weight, "phase": rt.time,
            "children": children(n).iter().zip(&rt.children).map(|(c, r)| node_json(c, r, g, model, params)).collect::<Vec<_>>(),
        }),
        Node::Blend { base, top, over } => json!({
            "blend": if over.additive.is_some() { "additive" } else { "override" }, "weight": rt.weight, "top_weight": over.weight.get(params),
            "base": node_json(base, &rt.children[0], g, model, params), "top": node_json(top, &rt.children[1], g, model, params),
        }),
        Node::Machine(m) => {
            let cur = rt.chain.last();
            json!({
                "state": cur.map(|e| m.states[e.state].0.clone()),
                "weight": rt.weight,
                "normalized_time": rt.norm,
                "transition": if rt.chain.len() > 1 { json!({"from": m.states[rt.chain[rt.chain.len() - 2].state].0, "to": cur.map(|e| m.states[e.state].0.clone()), "progress": cur.map(|e| e.p)}) } else { Value::Null },
                "states": rt.chain.iter().map(|e| json!({"name": m.states[e.state].0, "weight": e.rt.weight, "normalized_time": e.rt.norm, "node": node_json(&m.states[e.state].1, &e.rt, g, model, params)})).collect::<Vec<_>>(),
            })
        }
    }
}

/// The current state path of a node ("locomotion", or "air/fall" in a nested machine; "" with no machine).
pub fn state_path(n: &Node, rt: &Rt) -> String {
    match n {
        Node::Machine(m) => match rt.chain.last() {
            Some(e) => {
                let inner = state_path(&m.states[e.state].1, &e.rt);
                if inner.is_empty() { m.states[e.state].0.clone() } else { format!("{}/{inner}", m.states[e.state].0) }
            }
            None => String::new(),
        },
        Node::Blend { base, .. } => state_path(base, &rt.children[0]),
        _ => String::new(),
    }
}
