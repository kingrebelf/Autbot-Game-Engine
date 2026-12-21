//! Hair, brows, beards and clothes, made from the skin itself.
//!
//! Each is a shell: the skin triangles a garment (or hairstyle) covers, lifted along the skin's normals by the
//! garment's thickness, smoothed so cloth does not follow the navel or the ribs, and kept within a band of
//! offsets that puts every layer outside the one below it (a jacket over a shirt over the body), measured along
//! the same normal so the order holds at every vertex. A shell vertex keeps the weights of the skin vertex under
//! it, so cloth moves exactly with the body and never sinks into it in the rest pose. Open edges (hems, cuffs,
//! collars) get a strip folding back to the skin so no gap shows. Skin that a garment hides is taken out.
//!
//! Some pieces are not shells: skirts (a cone hanging from the hips), hat brims, the hair that hangs below the
//! scalp (curtains swept down from the cap's edge) and ponytails. No cloth simulation in this pass.

use super::body::{Body, G_ARM_L, G_ARM_R, G_HEAD, G_LEG_L, G_LEG_R, G_TORSO};
use super::profile::{Garment, Resolved};
use super::rig::{Region, W};
use super::tone::noise;
use super::{Mat, Piece};
use glam::Vec3;

/// The closed skin the shells are made from.
pub struct Skin<'a> {
    pub pos: &'a [Vec3],
    pub nrm: &'a [Vec3],
    pub tris: &'a [[u32; 3]],
    pub w: &'a [W],
    pub region: &'a [Region],
    pub col: &'a [[f32; 4]],
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A shell's description.
struct ShellSpec<'a> {
    name: &'a str,
    mat: Mat,
    /// coverage 0..1 of a skin vertex (included above 0.5)
    cover: &'a dyn Fn(usize) -> f32,
    /// wanted offset along the normal at a skin vertex (metres)
    offset: &'a dyn Fn(usize) -> f32,
    /// smoothing passes (cloth hides the body's small shapes)
    smooth: usize,
    /// allowed offsets beyond the wanted one: (lowest, highest) as fractions of it
    band: (f32, f32),
    /// colour of a shell vertex from (skin vertex, final position)
    color: &'a dyn Fn(usize, Vec3) -> [f32; 4],
    /// add folded hems on open edges
    hem: bool,
}

/// Per skin vertex: how far out the outermost layer so far reaches, and whether it is hidden.
pub struct Layers {
    pub reach: Vec<f32>,
    pub covered: Vec<f32>,
}

fn adjacency(n: usize, tris: &[[u32; 3]]) -> Vec<Vec<u32>> {
    let mut nb: Vec<Vec<u32>> = vec![vec![]; n];
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if !nb[a as usize].contains(&b) {
                nb[a as usize].push(b);
            }
            if !nb[b as usize].contains(&a) {
                nb[b as usize].push(a);
            }
        }
    }
    nb
}

fn shell(skin: &Skin, layers: &mut Layers, s: &ShellSpec) -> Piece {
    let n = skin.pos.len();
    let cov: Vec<f32> = (0..n).map(|i| (s.cover)(i)).collect();
    let tris: Vec<[u32; 3]> = skin.tris.iter().copied().filter(|t| t.iter().all(|&v| cov[v as usize] >= 0.5)).collect();
    let mut map = vec![u32::MAX; n];
    let mut src: Vec<u32> = vec![];
    for t in &tris {
        for &v in t {
            if map[v as usize] == u32::MAX {
                map[v as usize] = src.len() as u32;
                src.push(v);
            }
        }
    }
    let mut p = Piece::new(s.name, s.mat.clone());
    if src.is_empty() {
        return p;
    }
    let local: Vec<[u32; 3]> = tris.iter().map(|t| [map[t[0] as usize], map[t[1] as usize], map[t[2] as usize]]).collect();
    // offsets: the wanted one, tapered at the edges of the coverage, kept outside the layers below
    let off: Vec<f32> = src.iter().map(|&v| (s.offset)(v as usize) * (0.6 + 0.4 * sstep(0.5, 0.9, cov[v as usize]))).collect();
    let mut pos: Vec<Vec3> = src.iter().zip(&off).map(|(&v, o)| skin.pos[v as usize] + skin.nrm[v as usize] * *o).collect();
    let nb = adjacency(pos.len(), &local);
    let boundary: Vec<bool> = {
        let mut count = std::collections::HashMap::new();
        for t in &local {
            for k in 0..3 {
                let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                *count.entry((a, b)).or_insert(0) += 1;
            }
        }
        let mut b = vec![false; pos.len()];
        for ((a, c), k) in count {
            if k == 1 {
                b[a as usize] = true;
                b[c as usize] = true;
            }
        }
        b
    };
    for _ in 0..s.smooth {
        let old = pos.clone();
        for i in 0..pos.len() {
            if nb[i].is_empty() || boundary[i] {
                continue;
            }
            let avg = nb[i].iter().map(|&j| old[j as usize]).sum::<Vec3>() / nb[i].len() as f32;
            pos[i] = old[i] * 0.4 + avg * 0.6;
        }
    }
    // even out ragged edges: boundary vertices move towards their boundary neighbours
    {
        let mut bn: Vec<Vec<u32>> = vec![vec![]; pos.len()];
        let mut count = std::collections::HashMap::new();
        for t in &local {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        for ((a, b), c) in count {
            if c == 1 {
                bn[a as usize].push(b);
                bn[b as usize].push(a);
            }
        }
        for _ in 0..6 {
            let old = pos.clone();
            for i in 0..pos.len() {
                if bn[i].len() == 2 {
                    let avg = (old[bn[i][0] as usize] + old[bn[i][1] as usize]) * 0.5;
                    pos[i] = old[i] * 0.5 + avg * 0.5;
                }
            }
        }
    }
    // the band along the skin normal, outside what lies beneath
    for (i, &v) in src.iter().enumerate() {
        let (sp, sn) = (skin.pos[v as usize], skin.nrm[v as usize]);
        let below = layers.reach[v as usize];
        let lo = (off[i] * s.band.0).max(below + 0.0015);
        let hi = (off[i] * s.band.1).max(lo);
        let d = (pos[i] - sp).dot(sn);
        let side = pos[i] - sp - sn * d;
        pos[i] = sp + side + sn * d.clamp(lo, hi);
    }
    // (what lay beneath before this layer: hems fold onto it, not through it to the skin)
    let below: Vec<f32> = src.iter().map(|&v| layers.reach[v as usize]).collect();
    for (i, &v) in src.iter().enumerate() {
        let d = (pos[i] - skin.pos[v as usize]).dot(skin.nrm[v as usize]);
        layers.reach[v as usize] = layers.reach[v as usize].max(d);
    }
    // normals from the shell's own triangles
    let mut nrm = vec![Vec3::ZERO; pos.len()];
    for t in &local {
        let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        let f = (b - a).cross(c - a);
        for &k in t {
            nrm[k as usize] += f;
        }
    }
    for (i, nn) in nrm.iter_mut().enumerate() {
        *nn = nn.normalize_or(skin.nrm[src[i] as usize]);
    }
    for (i, &v) in src.iter().enumerate() {
        p.pos.push(pos[i]);
        p.nrm.push(nrm[i]);
        p.col.push((s.color)(v as usize, pos[i]));
        p.uv.push([0.0, 0.0]);
        p.weights.push(skin.w[v as usize]);
        p.source.push(v);
    }
    p.tris = local.clone();
    // hems: each open edge folds back to the skin, or to the layer beneath
    if s.hem {
        let mut count = std::collections::HashMap::new();
        for t in &local {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let mut inner = std::collections::HashMap::new();
        let mut strip_n: std::collections::HashMap<u32, Vec3> = std::collections::HashMap::new();
        for t in &local {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if count[&(a.min(b), a.max(b))] != 1 {
                    continue;
                }
                let mut fold = |x: u32, p: &mut Piece| -> u32 {
                    *inner.entry(x).or_insert_with(|| {
                        let v = src[x as usize] as usize;
                        let sp = p.pos[x as usize];
                        let d = (sp - skin.pos[v]).dot(skin.nrm[v]);
                        p.pos.push(sp - skin.nrm[v] * (d - below[x as usize] - 0.0006));
                        p.nrm.push(p.nrm[x as usize]);
                        // (the rolled edge is the garment's own cloth, a little shaded: it was 0.6 and drew a dark
                        // line round every neckline and cuff)
                        let c = p.col[x as usize];
                        p.col.push([c[0] * 0.88, c[1] * 0.88, c[2] * 0.88, c[3]]);
                        p.uv.push([0.0, 0.0]);
                        p.weights.push(skin.w[v]);
                        p.source.push(v as u32);
                        p.pos.len() as u32 - 1
                    })
                };
                let (ia, ib) = (fold(a, &mut p), fold(b, &mut p));
                p.tris.push([b, a, ia]);
                p.tris.push([b, ia, ib]);
                // the strip faces out of the opening (away from the shell's third vertex), not along the shell's
                // outer normal: lit that way its inner face read as a dark band at necklines
                let (pa, pb, pc) = (p.pos[a as usize], p.pos[b as usize], p.pos[t[(k + 2) % 3] as usize]);
                let out = ((pa + pb) * 0.5 - pc).normalize_or_zero();
                let mut f = (pa - pb).cross(p.pos[ia as usize] - pb).normalize_or_zero();
                if f.dot(out) < 0.0 {
                    f = -f;
                }
                for v in [ia, ib] {
                    *strip_n.entry(v).or_insert(Vec3::ZERO) += f;
                }
            }
        }
        for (v, f) in strip_n {
            let o = p.nrm[v as usize];
            p.nrm[v as usize] = (f.normalize_or_zero() * 0.8 + o * 0.2).normalize_or(o);
        }
    }
    for (i, c) in cov.iter().enumerate() {
        if map[i] != u32::MAX {
            layers.covered[i] = layers.covered[i].max(*c);
        }
    }
    p
}

/// Hair, brows, facial hair and clothes for a character.
pub fn dress(r: &Resolved, body: &Body, skin: &Skin) -> (Vec<Piece>, Layers, Vec<super::hair::Tex>) {
    let mut textures: Vec<super::hair::Tex> = vec![];
    let n = skin.pos.len();
    let mut layers = Layers { reach: vec![0.0; n], covered: vec![0.0; n] };
    let m = &body.marks;
    let hf = &m.head;
    let h = m.height;
    let seed = r.seed as u32;
    let mut out = vec![];
    let q: Vec<Vec3> = skin.pos.iter().map(|p| hf.local(*p)).collect();
    let grp = |i: usize| skin.region[i].group as usize;
    let tt = |i: usize| skin.region[i].t;
    let neck = body.at("neck_01");
    let pn = |i: usize| skin.pos[i];

    // ---------------- clothes, inside out
    let mut order: Vec<&Garment> = r.clothing.iter().collect();
    let rank = |k: &str| match k {
        "shirt" => 0,
        "trousers" | "jeans" | "shorts" | "dress" | "skirt" => 1,
        "tshirt" => 2,
        "shoes" | "boots" => 3,
        "jacket" | "coat" => 4,
        "hat" => 5,
        _ => 6,
    };
    order.sort_by_key(|g| rank(&g.kind));
    // A neckline: open round the neck (a ring a little wider than the neck), and in front a V (`vneck` > 0: its
    // depth below the neck in heights) or a scoop (`vneck` < 0). The V is widest at the collar and closes to a
    // point at its depth, as a V-neck does; the scoop is half an ellipse. Soft by a few millimetres, so the shell's
    // edge, which follows coverage 0.5, is a smooth line. (The V used to widen downwards from a pinch under the
    // ring, which made a deep teardrop.)
    let neck_hole = |i: usize, extra: f32, vneck: f32| -> f32 {
        let p = pn(i);
        let d = Vec3::new(p.x - neck.x, 0.0, p.z - neck.z).length();
        let ring = sstep(m.neck_r * (1.15 + extra), m.neck_r * (1.4 + extra), d).max(sstep(neck.y - 0.005 * h, neck.y - 0.03 * h, p.y));
        if vneck == 0.0 || p.z < neck.z {
            return ring;
        }
        let depth = neck.y - p.y;
        let soft = 0.004 * h;
        let open = if vneck > 0.0 {
            // half width at the collar (the ring's), closing linearly to nothing at the V's depth
            let deep = vneck * h;
            let w0 = m.neck_r * (1.45 + extra);
            let w = w0 * (1.0 - depth / deep);
            if depth < -0.01 * h { -1.0 } else { w - p.x.abs() }
        } else {
            let deep = -vneck * h;
            let w0 = m.neck_r * (1.5 + extra);
            let e = (p.x / w0).powi(2) + (depth.max(0.0) / deep).powi(2);
            if depth < -0.01 * h { -1.0 } else { (1.0 - e) * w0 * 0.5 }
        };
        ring.min(sstep(soft, -soft, open))
    };
    // pin weights of a shell's vertices for the cloth simulation, from the skin vertex under each (`rule`: group,
    // position along the limb, position)
    let pin_shell = |p: &mut Piece, rule: &dyn Fn(usize, f32, Vec3) -> f32| {
        p.pin = p.source.iter().zip(&p.pos).map(|(&sv, &v)| if sv == u32::MAX { 1.0 } else { rule(grp(sv as usize), tt(sv as usize), v).clamp(0.0, 1.0) }).collect();
    };
    for g in order {
        let kind = g.kind.as_str();
        let col = g.color;
        let pat = g.pattern.as_str();
        let pc = g.pattern_color;
        let pattern = move |p: Vec3, i: usize| -> [f32; 4] {
            let _ = i;
            let fine = noise(p, 0.004, seed + 11) - 0.5;
            let mut c = col;
            let mix = |c: [f32; 3], t: f32| [c[0] + (pc[0] - c[0]) * t, c[1] + (pc[1] - c[1]) * t, c[2] + (pc[2] - c[2]) * t];
            match pat {
                "stripes" => {
                    let s = ((p.y / 0.045 * std::f32::consts::TAU).sin() * 4.0).clamp(-1.0, 1.0) * 0.5 + 0.5;
                    c = mix(c, s);
                }
                "check" => {
                    let a = ((p.y / 0.06 * std::f32::consts::TAU).sin() * 3.0).clamp(-1.0, 1.0) * 0.5 + 0.5;
                    let b = (((p.x + p.z * 0.6) / 0.06 * std::f32::consts::TAU).sin() * 3.0).clamp(-1.0, 1.0) * 0.5 + 0.5;
                    c = mix(c, (a + b) * 0.45);
                }
                "denim" => {
                    let tw = noise(Vec3::new(p.x * 3.0 + p.y, p.y * 0.3, p.z * 3.0), 0.003, seed + 13);
                    let fade = noise(p, 0.05, seed + 17);
                    let k = 0.85 + 0.25 * tw + 0.25 * fade;
                    c = [c[0] * k, c[1] * k, c[2] * k];
                }
                "knit" => {
                    let rows = ((p.y / 0.006 * std::f32::consts::TAU).sin() * 0.5 + 0.5) * 0.12;
                    c = [c[0] * (0.92 + rows), c[1] * (0.92 + rows), c[2] * (0.92 + rows)];
                }
                _ => {}
            }
            let k = 1.0 + fine * 0.08;
            [c[0] * k, c[1] * k, c[2] * k, 1.0]
        };
        let ao = |i: usize| -> f32 {
            // the skin colour's darkness against its own albedo stands in for occlusion in creases
            let c = skin.col[i];
            let _ = c;
            1.0
        };
        let color = |i: usize, p: Vec3| -> [f32; 4] {
            let c = pattern(p, i);
            let a = ao(i);
            [c[0] * a, c[1] * a, c[2] * a, 1.0]
        };
        let leather = kind == "shoes" || kind == "boots" || (kind == "jacket" && (col == super::profile::named("tan_leather") || col == super::profile::named("brown") || col == super::profile::named("black")) && pat == "plain");
        let mat = if leather { Mat::Leather(kind.into()) } else { Mat::Cloth(if pat == "denim" { format!("{kind}_denim") } else { kind.into() }) };
        let piece = match kind {
            "tshirt" | "shirt" => {
                let long = kind == "shirt";
                let cover = |i: usize| -> f32 {
                    let g = grp(i);
                    let p = pn(i);
                    let bottom = sstep(m.hip_y - 0.03 * h, m.hip_y - 0.015 * h, p.y);
                    match g {
                        G_TORSO => bottom * neck_hole(i, if long { 0.0 } else { 0.1 }, if long { 0.06 } else { 0.0 }),
                        G_HEAD => 0.0,
                        G_ARM_L | G_ARM_R => {
                            let end = if long { 1.93 } else { 0.42 };
                            1.0 - sstep(end - 0.04, end + 0.04, tt(i))
                        }
                        _ => 0.0,
                    }
                };
                let off = |i: usize| if grp(i) == G_TORSO { 0.0045 } else { 0.004 + 0.003 * sstep(0.2, 0.45, tt(i)) * if long { 0.0 } else { 1.0 } };
                let mut p = shell(skin, &mut layers, &ShellSpec { name: kind, mat, cover: &cover, offset: &off, smooth: 8, band: (0.7, 2.2), color: &color, hem: true });
                // the shoulders and collar follow the body; the hem and the cuffs a little freer
                let end = if long { 1.93 } else { 0.42 };
                pin_shell(&mut p, &|g, t, v| match g {
                    G_ARM_L | G_ARM_R => 1.0 - 0.3 * sstep(end - 0.25, end, t),
                    _ => 1.0 - 0.45 * sstep(m.waist_y, m.hip_y - 0.03 * h, v.y),
                });
                p
            }
            "jacket" | "coat" => {
                let coat = kind == "coat";
                let cover = |i: usize| -> f32 {
                    let p = pn(i);
                    match grp(i) {
                        G_TORSO => sstep(m.crotch_y + 0.01 * h, m.crotch_y + 0.03 * h, p.y) * neck_hole(i, 0.15, 0.13),
                        G_ARM_L | G_ARM_R => 1.0 - sstep(1.88, 1.95, tt(i)),
                        _ => 0.0,
                    }
                };
                // (over the shoulders and the tops of the arms the cloth lies on the body: the same offset there as
                // over the chest made a jacket's or a cardigan's shoulders look padded and boxy, because the offset
                // grows the convex shoulder cap in every direction and the smoothing squares it off)
                let off = |i: usize| {
                    let base = if coat { 0.013 } else { 0.0095 };
                    let p = pn(i);
                    let cap = match grp(i) {
                        G_TORSO => sstep(m.chest_y, m.shoulder_y - 0.01 * h, p.y) * sstep(m.neck_r * 1.6, m.neck_r * 2.6, p.x.abs()),
                        G_ARM_L | G_ARM_R => 1.0 - sstep(0.25, 0.6, tt(i)),
                        _ => 0.0,
                    };
                    base * (1.0 - 0.35 * cap)
                };
                let mut p = shell(skin, &mut layers, &ShellSpec { name: kind, mat: mat.clone(), cover: &cover, offset: &off, smooth: 12, band: (0.8, 1.8), color: &color, hem: true });
                pin_shell(&mut p, &|g, t, v| match g {
                    G_ARM_L | G_ARM_R => 1.0 - 0.35 * sstep(1.5, 1.93, t),
                    _ => 1.0 - 0.6 * sstep(m.chest_y - 0.02 * h, m.crotch_y + 0.03 * h, v.y),
                });
                if coat {
                    // the coat's skirt: from the hips to below the knees, open at the front
                    skirt_sheet(body, &mut p, &color, 0.9, m.hip_y + 0.005 * h, m.knee_y - 0.06 * h, 0.022, 0.32);
                }
                p
            }
            "trousers" | "jeans" | "shorts" => {
                let end = if kind == "shorts" { 0.72 } else { 1.95 };
                let cover = |i: usize| -> f32 {
                    let p = pn(i);
                    match grp(i) {
                        G_TORSO => 1.0 - sstep(m.waist_y - 0.012 * h, m.waist_y + 0.0, p.y),
                        G_LEG_L | G_LEG_R => 1.0 - sstep(end - 0.03, end + 0.03, tt(i)),
                        _ => 0.0,
                    }
                };
                let off = |i: usize| if grp(i) == G_TORSO { 0.005 } else { 0.005 + 0.004 * sstep(0.2, 1.0, tt(i)) };
                let mut p = shell(skin, &mut layers, &ShellSpec { name: kind, mat, cover: &cover, offset: &off, smooth: 8, band: (0.8, 2.4), color: &color, hem: true });
                // the waist and seat follow the body; the legs loosen towards the hems
                pin_shell(&mut p, &|g, t, _| match g {
                    G_LEG_L | G_LEG_R => 1.0 - 0.45 * sstep(end * 0.45, end, t),
                    _ => 1.0,
                });
                p
            }
            "dress" | "skirt" => {
                let cover = |i: usize| -> f32 {
                    let p = pn(i);
                    match grp(i) {
                        G_TORSO => {
                            let strap = (0..2).map(|s| {
                                let sx = if s == 0 { 1.0 } else { -1.0 } * m.neck_r * 2.0;
                                1.0 - sstep(0.012 * h, 0.018 * h, (p.x - sx).abs())
                            });
                            if kind == "skirt" {
                                return 1.0 - sstep(m.waist_y - 0.012 * h, m.waist_y, p.y);
                            }
                            let top = 1.0 - sstep(m.chest_y + 0.035 * h, m.chest_y + 0.05 * h, p.y);
                            // in front, between the straps, the bodice rises to a scoop neckline (a straight edge
                            // across the bust read as a dark band under an open cardigan)
                            let sx = m.neck_r * 2.0;
                            let bodice = (1.0 - sstep(sx - 0.004 * h, sx + 0.004 * h, p.x.abs())) * sstep(neck.z - 0.02 * h, neck.z + 0.01 * h, p.z);
                            top.max(strap.fold(0.0, f32::max).max(bodice) * neck_hole(i, 0.3, -0.1))
                        }
                        G_LEG_L | G_LEG_R => 1.0 - sstep(0.05, 0.15, tt(i)),
                        _ => 0.0,
                    }
                };
                let off = |_: usize| 0.0045;
                let mut p = shell(skin, &mut layers, &ShellSpec { name: kind, mat: mat.clone(), cover: &cover, offset: &off, smooth: 8, band: (0.7, 2.2), color: &color, hem: true });
                pin_shell(&mut p, &|_, _, _| 1.0);
                skirt(body, &mut p, &color, 0.6);
                p
            }
            "shoes" | "boots" => {
                let start = if kind == "boots" { 1.55 } else { 1.9 };
                let cover = |i: usize| -> f32 {
                    match grp(i) {
                        G_LEG_L | G_LEG_R => sstep(start - 0.03, start + 0.03, tt(i)),
                        _ => 0.0,
                    }
                };
                let off = |i: usize| 0.006 + 0.01 * sstep(2.6, 3.0, tt(i));
                let mut p = shell(skin, &mut layers, &ShellSpec { name: kind, mat, cover: &cover, offset: &off, smooth: 6, band: (0.8, 2.5), color: &color, hem: true });
                // flat soles a little below the feet, a darker welt
                for (k, v) in p.pos.iter_mut().enumerate() {
                    if v.y < 0.014 * h {
                        let t = 1.0 - sstep(0.004 * h, 0.014 * h, v.y);
                        v.y -= (v.y + 0.008) * t;
                        if t > 0.5 {
                            let c = &mut p.col[k];
                            *c = [0.03, 0.025, 0.02, 1.0];
                        }
                    }
                }
                p
            }
            "hat" => hat(body, skin, &q, &color),
            _ => continue,
        };
        let mut piece = piece;
        if piece.pin.len() == piece.pos.len() && !piece.pin.is_empty() && piece.pin.iter().any(|w| *w < 0.999) {
            piece.sim = format!("cloth:{kind}");
        } else {
            piece.pin.clear();
        }
        if !piece.pos.is_empty() {
            out.push(piece);
        }
    }
    // (a shirt under a jacket or coat is not simulated: it cannot be seen to move)
    if r.wears("jacket").is_some() || r.wears("coat").is_some() {
        for p in out.iter_mut().filter(|p| p.name == "shirt" || p.name == "tshirt") {
            p.pin.clear();
            p.sim.clear();
        }
    }
    let hat_on = r.wears("hat").is_some();
    // (only clothes hide the skin under them)
    let cloth_cover = layers.covered.clone();

    // ---------------- hair on the head
    let hc = r.hair_color;
    let hair_col = move |p: Vec3, i: usize, flow: f32| -> [f32; 4] {
        let _ = i;
        // strands: noise stretched along the flow, lighter tips, darker roots
        let s = noise(Vec3::new(p.x * 6.0, p.y * 0.6 + flow, p.z * 6.0), 0.01, seed + 21);
        let k = 0.6 + 0.7 * s;
        [hc[0] * k, hc[1] * k, hc[2] * k, 1.0]
    };
    let hairline = |q: Vec3| -> f32 {
        // how far above the hairline (head units): forehead, temples, sideburns, nape; ears left bare
        let front = 0.2 + 0.03 * (q.x * 9.0).cos() - 0.04 * sstep(0.12, 0.25, q.x.abs());
        let line = front + (-0.4 - front) * sstep(-0.05, -0.42, q.z);
        let temple = sstep(0.24, 0.3, q.x.abs()) * sstep(-0.02, -0.18, q.z) * 0.22;
        let mut a = q.y - (line - temple);
        for sd in [1.0f32, -1.0] {
            let ear = Vec3::new(sd * 0.34, -0.05, -0.29);
            let d = ((q - ear) * Vec3::new(1.0, 0.6, 1.0)).length();
            a = a.min(d - 0.12);
        }
        // sideburns stop at the ears' middle; the nape at the top of the neck
        a = a.min(q.y + 0.12 + 2.0 * (-(q.z + 0.3)).max(0.0)).min(q.y + 0.48);
        a
    };
    let style = r.hair_style.as_str();
    // card styles: the shell is a thin dark base under the cards (which give the volume); under a hat, only
    // the shell shows below it
    let cards = super::hair::style(style).is_some() && !hat_on;
    if style != "bald" || r.age > 40.0 {
        let (thick, top) = match style {
            "buzz" => (0.0012, 0.0015),
            "fade" => (0.0008, 0.0025),
            _ if cards => (0.0022, 0.0035),
            "short" => (0.004, 0.011),
            "bob" | "long" | "curly" | "afro" => (0.006, 0.012),
            "ponytail" | "bun" => (0.0035, 0.005),
            _ => (0.002, 0.003),
        };
        let horseshoe = style == "bald";
        let cover = |i: usize| -> f32 {
            if grp(i) != G_HEAD {
                return 0.0;
            }
            let qq = q[i];
            let mut c = sstep(-0.005, 0.02, hairline(qq));
            if horseshoe {
                c *= 1.0 - sstep(0.05, 0.12, qq.y + 0.25 * qq.z.min(0.0));
            }
            if hat_on {
                // under a cap only the back and sides below it show
                c *= 1.0 - sstep(0.05, 0.12, qq.y);
            }
            c
        };
        let off = |i: usize| thick + (top - thick) * sstep(0.1, 0.45, q[i].y);
        let col = |i: usize, p: Vec3| {
            let c = hair_col(p, i, 0.0);
            let k = if cards { 0.5 } else { 1.0 };
            let c = [c[0] * k, c[1] * k, c[2] * k, 1.0];
            if style == "fade" {
                // a fade: the sides shaved down to the skin
                let s = 0.85 * (1.0 - sstep(0.02, 0.22, q[i].y));
                let sc = skin.col[i];
                return [c[0] + (sc[0] - c[0]) * s, c[1] + (sc[1] - c[1]) * s, c[2] + (sc[2] - c[2]) * s, 1.0];
            }
            c
        };
        let mut p = shell(skin, &mut layers, &ShellSpec { name: "hair", mat: Mat::Hair, cover: &cover, offset: &off, smooth: if matches!(style, "buzz" | "fade") { 1 } else { 6 }, band: (0.8, 2.0), color: &col, hem: !matches!(style, "buzz" | "fade") });
        hair_uv(&mut p, hf);
        if !p.pos.is_empty() && cards {
            let st = super::hair::style(style).unwrap();
            let grey = super::hair::grey_share(hc, r.age);
            let tex = textures.len();
            textures.push(super::hair::strand_texture("hair", hc, grey, st.wave, r.seed, 256, 512, 4));
            let c = super::hair::head_cards(r, body, &p, style, tex, hc);
            out.push(p);
            out.extend(c);
        } else if !p.pos.is_empty() {
            if matches!(style, "bob" | "long") && !hat_on {
                let len = if style == "bob" { 0.42 } else { 0.95 };
                curtain(body, &mut p, len, &hair_col);
            }
            if style == "ponytail" && !hat_on {
                ponytail(body, &mut p, &hair_col);
            }
            out.push(p);
        }
    }

    // ---------------- brows
    let bc = r.hair_color;
    let brow_cover = |i: usize| -> f32 {
        if grp(i) != G_HEAD {
            return 0.0;
        }
        let qq = q[i];
        let x = qq.x.abs();
        if qq.z < -0.02 || !(0.035..=0.3).contains(&x) {
            return 0.0;
        }
        let t = ((x - 0.04) / 0.25).clamp(0.0, 1.0);
        let yc = 0.095 + 0.035 * (std::f32::consts::PI * (t * 0.85 + 0.1)).sin() - 0.02 * t;
        let half = 0.022 * (1.0 - 0.55 * t) * (1.0 + 0.3 * r.sex);
        1.0 - sstep(half * 0.6, half, (qq.y - yc).abs())
    };
    let brow_col = |_: usize, p: Vec3| -> [f32; 4] {
        let s = noise(Vec3::new(p.x * 0.5, p.y * 5.0, p.z), 0.002, seed + 31);
        let k = 0.5 + 0.6 * s;
        [bc[0] * k, bc[1] * k, bc[2] * k, 1.0]
    };
    let mut brows = shell(skin, &mut layers, &ShellSpec { name: "brows", mat: Mat::Brow, cover: &brow_cover, offset: &|_| 0.0011, smooth: 0, band: (0.8, 1.5), color: &brow_col, hem: true });
    hair_uv(&mut brows, hf);
    brows.morph = true;
    if !brows.pos.is_empty() {
        out.push(brows);
    }

    // ---------------- facial hair
    let fstyle = r.facial_hair.as_str();
    if matches!(fstyle, "beard" | "moustache" | "goatee" | "stubble") && r.sex > 0.3 {
        let fc = r.facial_hair_color;
        let mv = m.mouth_v;
        let mw = m.mouth_half;
        let cover = |i: usize| -> f32 {
            if grp(i) != G_HEAD {
                return 0.0;
            }
            let qq = q[i];
            let dy = qq.y - mv;
            // lips stay bare
            let lips = (1.0 - sstep(mw * 0.85, mw * 1.05, qq.x.abs())) * (1.0 - sstep(0.03, 0.05, dy)) * (1.0 - sstep(0.045, 0.07, -dy));
            let front = sstep(-0.3, -0.18, qq.z);
            let mous = (1.0 - sstep(0.075, 0.095, dy)) * sstep(0.025, 0.04, dy) * (1.0 - sstep(mw * 1.1, mw * 1.35, qq.x.abs())) * sstep(0.0, 0.05, qq.z);
            let chin = (1.0 - sstep(0.1, 0.13, qq.x.abs())) * (1.0 - sstep(-0.05, -0.02, dy)) * sstep(-0.62, -0.55, qq.y);
            // a full beard: everything below the mouth, and the cheeks below a line rising from beside the
            // nose to the sideburns (the nose and the upper cheeks stay bare)
            let ax = qq.x.abs();
            let below = 1.0 - sstep(-0.02, 0.0, dy);
            let line = -0.25 + 0.5 * (ax - 0.1).max(0.0);
            let cheek = (1.0 - sstep(line - 0.02, line + 0.01, qq.y)) * sstep(0.09, 0.13, ax);
            let full = below.max(cheek) * front * sstep(-0.7, -0.6, qq.y) * (1.0 - sstep(0.31, 0.34, ax));
            let c = match fstyle {
                "moustache" => mous,
                "goatee" => mous.max(chin),
                _ => full.max(mous),
            };
            (c * (1.0 - lips)).clamp(0.0, 1.0)
        };
        let off = |i: usize| -> f32 {
            match fstyle {
                "beard" => 0.004 + 0.006 * sstep(-0.3, -0.5, q[i].y),
                _ => 0.003,
            }
        };
        let col = |_: usize, p: Vec3| -> [f32; 4] {
            let s = noise(Vec3::new(p.x * 4.0, p.y * 0.8, p.z * 4.0), 0.003, seed + 41);
            let k = 0.55 + 0.7 * s;
            [fc[0] * k, fc[1] * k, fc[2] * k, 1.0]
        };
        if fstyle == "stubble" {
            // a layer of short hairs a fraction of a millimetre off the skin, cut out by its texture (the skin's
            // own shadow of stubble is tone.rs's)
            let tex = textures.len();
            textures.push(super::hair::stubble_texture(fc, r.seed));
            let white = |_: usize, _: Vec3| [fc[0], fc[1], fc[2], 1.0];
            let mut b = shell(skin, &mut layers, &ShellSpec { name: "stubble", mat: Mat::Stubble(tex), cover: &cover, offset: &|_| 0.0004, smooth: 0, band: (0.8, 1.5), color: &white, hem: false });
            let tile = 0.02;
            for (i, v) in b.pos.iter().enumerate() {
                let l = hf.local(*v);
                b.uv[i] = [l.x.atan2(l.z) * 0.36 * hf.hh / tile, -l.y * hf.hh / tile];
            }
            b.morph = true;
            if !b.pos.is_empty() {
                out.push(b);
            }
        } else {
            let mut b = shell(skin, &mut layers, &ShellSpec { name: "beard", mat: Mat::Beard, cover: &cover, offset: &off, smooth: 2, band: (0.8, 1.8), color: &col, hem: true });
            hair_uv(&mut b, hf);
            b.morph = true;
            if !b.pos.is_empty() {
                let tex = textures.len();
                textures.push(super::hair::strand_texture("beard", fc, super::hair::grey_share(fc, r.age), 0.6, r.seed ^ 77, 128, 128, 4));
                let cards = super::hair::beard_cards(r, body, &b, fstyle, tex, fc);
                // the shell is the dense base under the cards
                for c in b.col.iter_mut() {
                    *c = [c[0] * 0.6, c[1] * 0.6, c[2] * 0.6, 1.0];
                }
                out.push(b);
                if !cards.tris.is_empty() {
                    out.push(cards);
                }
            }
        }
    }
    layers.covered = cloth_cover;
    // the last word on poking through: where smoothing has pulled cloth into another part of the body (an
    // armpit, between the legs), it is pushed back out along the field's gradient; each layer keeps a little
    // more room than the one beneath, so the order holds
    let mut layer = 0;
    for p in out.iter_mut() {
        if !matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_)) {
            continue;
        }
        let clear = 0.0012 + 0.0015 * layer as f32;
        layer += 1;
        use rayon::prelude::*;
        p.pos.par_iter_mut().for_each(|v| {
            let d = body.dist_with(*v, None);
            if d >= clear {
                return;
            }
            let e = 0.0005;
            let g = Vec3::new(
                body.dist_with(*v + Vec3::X * e, None) - body.dist_with(*v - Vec3::X * e, None),
                body.dist_with(*v + Vec3::Y * e, None) - body.dist_with(*v - Vec3::Y * e, None),
                body.dist_with(*v + Vec3::Z * e, None) - body.dist_with(*v - Vec3::Z * e, None),
            )
            .normalize_or_zero();
            *v += g * (clear - d);
        });
    }
    (out, layers, textures)
}

/// Hair uv: u around the head, v down from the crown (the strand direction the hair shading reads).
fn hair_uv(p: &mut Piece, hf: &super::body::HeadFrame) {
    for (i, v) in p.pos.iter().enumerate() {
        let q = hf.local(*v);
        p.uv[i] = [q.x.atan2(q.z) / std::f32::consts::TAU + 0.5, (0.55 - q.y) * 2.0];
    }
}

/// Weights for a point of a hanging piece: the head above the jaw, then the neck and the upper back.
pub(super) fn hang_weights(body: &Body, y: f32) -> W {
    let m = &body.marks;
    let (head, neck, chest) = (body.bone("head"), body.bone("neck_01"), body.bone("spine_03"));
    let a = sstep(m.chin_y + 0.02, m.chin_y - 0.04, y);
    let b = sstep(m.shoulder_y + 0.02, m.shoulder_y - 0.08, y);
    let mut w = W::default();
    w.add(head, 1.0 - a);
    w.add(neck, a * (1.0 - b));
    w.add(chest, a * b);
    w
}

/// Push a point out of the body to at least `gap` from it (a few steps along the field's gradient).
pub(super) fn clear_of(body: &Body, mut p: Vec3, gap: f32) -> Vec3 {
    for _ in 0..4 {
        let d = body.dist_with(p, None);
        if d >= gap {
            break;
        }
        let e = 0.002;
        let g = Vec3::new(
            body.dist_with(p + Vec3::X * e, None) - d,
            body.dist_with(p + Vec3::Y * e, None) - d,
            body.dist_with(p + Vec3::Z * e, None) - d,
        )
        .normalize_or(Vec3::Z);
        p += g * (gap - d);
    }
    p
}

/// Hair hanging from the head: a sheet around the back and sides, from above the ears down `len` (head units).
fn curtain(body: &Body, p: &mut Piece, len: f32, col: &dyn Fn(Vec3, usize, f32) -> [f32; 4]) {
    let hf = &body.marks.head;
    let hh = hf.hh;
    let cols = 40;
    let rows = 14;
    let base = p.pos.len() as u32;
    // the sheet starts on a ring around the head at temple height, open at the face
    for i in 0..=cols {
        let a = -2.3 + 4.6 * i as f32 / cols as f32; // angle from the back (0) round to the front sides
        let dir = Vec3::new(a.sin(), 0.0, -a.cos());
        let mut prev = hf.p(0.0, 0.18, -0.3) + hf.dir(dir) * 0.36 * hh;
        prev = clear_of(body, prev, 0.012);
        for j in 0..=rows {
            let t = j as f32 / rows as f32;
            let y = 0.18 - (len + 0.2 * (1.0 - a.cos()) * 0.0) * t;
            let target = hf.p(0.0, y, -0.3) + hf.dir(dir) * (0.36 + 0.06 * t) * hh;
            let pt = clear_of(body, if j == 0 { prev } else { target }, 0.01 + 0.006 * t);
            prev = pt;
            p.pos.push(pt);
            p.nrm.push(hf.dir(dir));
            let mut c = col(pt, 0, a * 3.0);
            let tip = 1.0 + 0.15 * t;
            c = [c[0] * tip, c[1] * tip, c[2] * tip, 1.0];
            p.col.push(c);
            p.uv.push([i as f32 / cols as f32, t * len * 2.0 + 0.6]);
            p.weights.push(hang_weights(body, pt.y));
            p.source.push(u32::MAX);
        }
    }
    let row = rows as u32 + 1;
    for i in 0..cols as u32 {
        for j in 0..rows as u32 {
            let (a, b, c, d) = (base + i * row + j, base + i * row + j + 1, base + (i + 1) * row + j + 1, base + (i + 1) * row + j);
            // both faces
            p.tris.push([a, b, c]);
            p.tris.push([a, c, d]);
            p.tris.push([a, c, b]);
            p.tris.push([a, d, c]);
        }
    }
}

/// A ponytail: a tapering tube from the back of the head, hanging down.
fn ponytail(body: &Body, p: &mut Piece, col: &dyn Fn(Vec3, usize, f32) -> [f32; 4]) {
    let hf = &body.marks.head;
    let hh = hf.hh;
    let segs = 10;
    let rings = 12;
    let base = p.pos.len() as u32;
    let root = hf.p(0.0, 0.05, -0.72);
    for j in 0..=rings {
        let t = j as f32 / rings as f32;
        let c = root + hf.dir(Vec3::new(0.0, -0.9 * t, -0.15 * t.sqrt())) * hh;
        let c = clear_of(body, c, 0.03 * (1.0 - t * 0.5));
        let r = hh * (0.07 + 0.05 * (std::f32::consts::PI * t.min(0.6) / 0.6).sin()) * (1.0 - 0.7 * t * t);
        for i in 0..=segs {
            let a = std::f32::consts::TAU * i as f32 / segs as f32;
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let pt = c + d * r;
            p.pos.push(pt);
            p.nrm.push(d);
            p.col.push(col(pt, 0, a));
            p.uv.push([i as f32 / segs as f32, t * 2.0 + 1.0]);
            p.weights.push(hang_weights(body, pt.y.max(body.marks.chin_y - 0.03 * (1.0 - t))));
            p.source.push(u32::MAX);
        }
    }
    let row = segs as u32 + 1;
    for j in 0..rings as u32 {
        for i in 0..segs as u32 {
            let (a, b, c, d) = (base + j * row + i, base + j * row + i + 1, base + (j + 1) * row + i + 1, base + (j + 1) * row + i);
            p.tris.push([a, c, b]);
            p.tris.push([a, d, c]);
        }
    }
}

/// A skirt hanging from the hips to `drop` of the way to the knees and past them.
fn skirt(body: &Body, p: &mut Piece, col: &dyn Fn(usize, Vec3) -> [f32; 4], flare: f32) {
    let m = &body.marks;
    skirt_sheet(body, p, col, flare, m.hip_y + 0.01 * m.height, m.knee_y - 0.02 * m.height, 0.008, 0.0);
}

/// A hanging sheet round the hips from `top` to `bottom` (heights), `clear` off the body, open at the front by
/// `open` radians either side (0: closed, a skirt; a coat's tails are open). The top row is pinned for the
/// cloth simulation, the hem is free.
#[allow(clippy::too_many_arguments)]
fn skirt_sheet(body: &Body, p: &mut Piece, col: &dyn Fn(usize, Vec3) -> [f32; 4], flare: f32, top: f32, bottom: f32, clear: f32, open: f32) {
    let m = &body.marks;
    let h = m.height;
    let segs = 40;
    let rows = 10;
    let base = p.pos.len() as u32;
    if p.pin.len() < p.pos.len() {
        p.pin.resize(p.pos.len(), 1.0);
    }
    let (pel, tl, tr) = (body.bone("pelvis"), body.bone("thigh_l"), body.bone("thigh_r"));
    for j in 0..=rows {
        let t = j as f32 / rows as f32;
        let y = top + (bottom - top) * t;
        for i in 0..=segs {
            let a = open + (std::f32::consts::TAU - 2.0 * open) * i as f32 / segs as f32;
            let d = Vec3::new(a.sin(), 0.0, a.cos());
            // start on the body, then widen; keep clear of hips and thighs
            let start = clear_of(body, Vec3::new(0.0, y, -0.01 * h) + d * 0.05, 0.0);
            let _ = start;
            let mut r = 0.06 * h;
            while body.dist_with(Vec3::new(0.0, y, -0.01 * h) + d * r, None) < clear && r < 0.4 * h {
                r += 0.004;
            }
            let r = r + flare * 0.05 * h * t * t;
            let pt = Vec3::new(0.0, y, -0.01 * h) + d * r;
            p.pos.push(pt);
            p.nrm.push(d);
            p.col.push(col(0, pt));
            p.uv.push([0.0, 0.0]);
            // pelvis at the waist, more of the thigh on its side lower down
            let side = (d.x * 1.4).clamp(-1.0, 1.0);
            let f = t * 0.75;
            let mut w = W::default();
            w.add(pel, 1.0 - f);
            w.add(tl, f * (0.5 + 0.5 * side));
            w.add(tr, f * (0.5 - 0.5 * side));
            p.weights.push(w);
            p.source.push(u32::MAX);
            p.pin.push(1.0 - sstep(0.0, 0.35, t));
        }
    }
    let row = segs as u32 + 1;
    for j in 0..rows as u32 {
        for i in 0..segs as u32 {
            let (a, b, c, d) = (base + j * row + i, base + j * row + i + 1, base + (j + 1) * row + i + 1, base + (j + 1) * row + i);
            p.tris.push([a, b, c]);
            p.tris.push([a, c, d]);
            p.tris.push([a, c, b]);
            p.tris.push([a, d, c]);
        }
    }
}

/// A cap: a crown over the top of the head and a brim at the front.
fn hat(body: &Body, skin: &Skin, q: &[Vec3], color: &dyn Fn(usize, Vec3) -> [f32; 4]) -> Piece {
    let hf = &body.marks.head;
    let hh = hf.hh;
    let head = body.bone("head");
    let mut p = Piece::new("hat", Mat::Cloth("hat".into()));
    // crown: the head above the band, offset
    let mut map = vec![u32::MAX; skin.pos.len()];
    for t in skin.tris {
        if t.iter().all(|&v| skin.region[v as usize].group as usize == G_HEAD && q[v as usize].y > 0.12 + 0.1 * q[v as usize].z.max(0.0)) {
            let mut tri = [0u32; 3];
            for (k, &v) in t.iter().enumerate() {
                if map[v as usize] == u32::MAX {
                    map[v as usize] = p.pos.len() as u32;
                    let pt = skin.pos[v as usize] + skin.nrm[v as usize] * 0.016;
                    p.pos.push(pt);
                    p.nrm.push(skin.nrm[v as usize]);
                    p.col.push(color(v as usize, pt));
                    p.uv.push([0.0, 0.0]);
                    p.bone.push(head);
                }
                tri[k] = map[v as usize];
            }
            p.tris.push(tri);
        }
    }
    // brim: a curved half disc at the front of the band
    let segs = 16;
    let base = p.pos.len() as u32;
    for i in 0..=segs {
        let a = -1.3 + 2.6 * i as f32 / segs as f32;
        for (k, rr) in [(0, 0.3f32), (1, 0.62)] {
            let d = Vec3::new(a.sin() * 0.95, -0.05 * k as f32, a.cos());
            let pt = hf.p(d.x * rr, 0.16 - 0.02 * k as f32, -0.18 + d.z * rr * 1.15);
            p.pos.push(pt);
            p.nrm.push(hf.dir(Vec3::Y));
            p.col.push(color(0, pt));
            p.uv.push([0.0, 0.0]);
            p.bone.push(head);
        }
    }
    for i in 0..segs as u32 {
        let (a, b, c, d) = (base + 2 * i, base + 2 * i + 1, base + 2 * i + 3, base + 2 * i + 2);
        p.tris.push([a, b, c]);
        p.tris.push([a, c, d]);
        p.tris.push([a, c, b]);
        p.tris.push([a, d, c]);
    }
    let _ = hh;
    p
}
