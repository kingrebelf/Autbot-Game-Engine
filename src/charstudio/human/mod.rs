//! The character generator: profile in, rigged and skinned human out. Pure (no engine types), so it can be
//! tested and timed on its own.
//!
//! Steps: resolve the profile (profile.rs) -> shape MakeHuman's CC0 base mesh and place the skeleton (body.rs, data
//! from pack.rs) -> skin weights (rig.rs) -> clothes, hair, beard, eyes and teeth fitted to that body (wear.rs) ->
//! blend shapes (face.rs) -> level of detail (here). glb.rs writes the result as a glTF binary; the clips are the
//! engine's (clips.rs).

pub mod body;
pub mod bristles;
pub mod clips;
pub mod cut;
pub mod drape;
pub mod fabric;
pub mod face;
pub mod garments;
pub mod glb;
pub mod groom;
pub mod hats;
pub mod nails;
pub mod outfit;
pub mod pack;
pub mod profile;
pub mod rig;
/// Distance shapes: people no longer use them, the large animals (beasts.rs) are modelled from them.
pub mod sdf;
pub mod sandals;
pub mod soles;
pub mod strands;
pub mod tailor;
pub mod trim;
pub mod wear;

use glam::Vec3;
use rig::W;

/// What a piece is drawn as (glb.rs gives each a glTF material the renderer recognises by name).
#[derive(Clone, Debug, PartialEq)]
pub enum Mat {
    Skin,
    /// a finger's nail
    Nail,
    /// the eyeball, clear cornea included (the shader looks through it at the iris)
    Eye,
    Teeth,
    Tongue,
    Brow,
    Lash,
    /// a beard, moustache or stubble (cut-out strands)
    Beard,
    /// head hair (cut-out strands)
    HairCards,
    /// cloth of a garment kind (fabric sheen)
    Cloth(String),
    /// shoes, boots
    Leather(String),
    /// a smooth hard surface with this roughness (a hard hat, a cap's glossy peak)
    Plain(String, f32),
}

/// One mesh of the character (one glTF primitive).
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub mat: Mat,
    /// colour and normal pictures by their name in the pack (pack.rs; empty: none), and what tints the colour
    pub tex: String,
    pub nor: String,
    pub tint: [f32; 3],
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    pub uv: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
    pub weights: Vec<W>,
    /// the base-mesh vertices each vertex is bound to, and how much to each
    pub refs: Vec<[u16; 3]>,
    pub ref_w: Vec<[f32; 3]>,
    /// which vertex of the packed asset it was (seams split vertices)
    pub bound: Vec<u16>,
    /// in the face mesh (gets the blend shapes)
    pub morph: bool,
    /// pin weights for the cloth and hair simulation (1 follows the skin, 0 free); empty: not simulated
    pub pin: Vec<f32>,
    /// what the simulation treats it as: "cloth:<garment>" or "hair" (empty: not simulated)
    pub sim: String,
    /// what cloth or leather it is (fabric.rs), for the threads and patterns the renderer draws close up
    pub stuff: Option<fabric::Stuff>,
    /// occlusion per vertex, 0..1 (inside the mouth, under the lids, deep in the hair; written as the `_OCCLUSION`
    /// attribute, which the renderer multiplies into its ambient and specular light); empty: none
    pub occl: Vec<f32>,
    /// while clothes are put on: the pattern height of each vertex of hung cloth (garments.rs)
    pub high: Vec<f32>,
    /// while a garment is sewn: where each vertex lay in the picture before its threads were made to run true (tailor.rs)
    pub drawn: Vec<[f32; 2]>,
}

impl Piece {
    pub fn new(name: &str, mat: Mat) -> Piece {
        Piece { name: name.into(), mat, tex: String::new(), nor: String::new(), tint: [1.0; 3], pos: vec![], nrm: vec![], uv: vec![], tris: vec![], weights: vec![], refs: vec![], ref_w: vec![], bound: vec![], morph: false, pin: vec![], sim: String::new(), stuff: None, occl: vec![], high: vec![], drawn: vec![] }
    }

    /// Drop the vertices no triangle uses.
    pub fn compact(&mut self) {
        let mut new = vec![u32::MAX; self.pos.len()];
        let mut keep: Vec<usize> = vec![];
        for t in self.tris.iter_mut() {
            for i in t.iter_mut() {
                let n = &mut new[*i as usize];
                if *n == u32::MAX {
                    *n = keep.len() as u32;
                    keep.push(*i as usize);
                }
                *i = *n;
            }
        }
        fn pick<T: Clone>(v: &mut Vec<T>, keep: &[usize]) {
            if !v.is_empty() {
                *v = keep.iter().map(|&i| v[i].clone()).collect();
            }
        }
        pick(&mut self.pos, &keep);
        pick(&mut self.nrm, &keep);
        pick(&mut self.uv, &keep);
        pick(&mut self.weights, &keep);
        pick(&mut self.refs, &keep);
        pick(&mut self.ref_w, &keep);
        pick(&mut self.bound, &keep);
        pick(&mut self.pin, &keep);
        pick(&mut self.occl, &keep);
    }

    /// Fewer triangles, `error` metres off at most (meshoptimizer; vertices stay where they were).
    fn simplify(&mut self, target: usize, error: f32) {
        self.simplify_but(target, error, &[]);
    }

    /// The same, with vertices that stay whatever they cost (empty: none).
    fn simplify_but(&mut self, target: usize, error: f32, lock: &[bool]) {
        if self.tris.len() <= target {
            return;
        }
        let pos: Vec<[f32; 3]> = self.pos.iter().map(|p| p.to_array()).collect();
        let (lo, hi) = self.pos.iter().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(*p), a.1.max(*p)));
        let extent = (hi - lo).max_element().max(1e-3);
        let idx: Vec<u32> = self.tris.iter().flatten().copied().collect();
        let Ok(adapter) = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&pos), 12, 0) else { return };
        let (n, e, o) = (target * 3, error / extent, meshopt::SimplifyOptions::None);
        let out = if lock.is_empty() { meshopt::simplify(&idx, &adapter, n, e, o, None) } else { meshopt::simplify_with_locks(&idx, &adapter, lock, n, e, o, None) };
        self.tris = out.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
        self.compact();
    }

    /// Each triangle into four, the new vertices lifted onto the curve the normals describe (Phong tessellation).
    fn subdivide(&mut self) {
        self.refine(|_| true);
    }

    /// The same for the triangles `pick` chooses by their vertices; those beside them are split to match.
    fn refine(&mut self, pick: impl Fn([u32; 3]) -> bool) {
        let mut mids: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
        let old = std::mem::take(&mut self.tris);
        let mut tris = Vec::with_capacity(old.len() * 4);
        for t in old.iter().filter(|t| pick(**t)) {
            for k in 0..3 {
                let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                mids.entry((a, b)).or_insert_with(|| {
                    let (i, j) = (a as usize, b as usize);
                    let mid = (self.pos[i] + self.pos[j]) * 0.5;
                    let on = |p: Vec3, n: Vec3| mid - n * (mid - p).dot(n);
                    let curved = (on(self.pos[i], self.nrm[i]) + on(self.pos[j], self.nrm[j])) * 0.5;
                    self.pos.push(mid.lerp(curved, 0.6));
                    self.nrm.push((self.nrm[i] + self.nrm[j]).normalize_or(Vec3::Y));
                    self.uv.push([(self.uv[i][0] + self.uv[j][0]) * 0.5, (self.uv[i][1] + self.uv[j][1]) * 0.5]);
                    let mut w = W::default();
                    w.mix(&self.weights[i], 0.5);
                    w.mix(&self.weights[j], 0.5);
                    self.weights.push(w.limited());
                    // (only the skin is divided: its vertices are single base vertices, a midpoint is two)
                    if !self.occl.is_empty() {
                        self.occl.push((self.occl[i] + self.occl[j]) * 0.5);
                    }
                    self.refs.push([self.refs[i][0], self.refs[j][0], self.refs[j][0]]);
                    self.ref_w.push([0.5, 0.5, 0.0]);
                    (self.pos.len() - 1) as u32
                });
            }
        }
        for t in &old {
            let m: [Option<u32>; 3] = [0, 1, 2].map(|k| mids.get(&(t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))).copied());
            match m {
                [None, None, None] => tris.push(*t),
                [Some(a), Some(b), Some(c)] => tris.extend([[t[0], a, c], [a, t[1], b], [c, b, t[2]], [a, b, c]]),
                _ => {
                    // the corners and the split edges' middles in order, as a fan from a middle
                    let mut ring = vec![];
                    for k in 0..3 {
                        ring.push(t[k]);
                        ring.extend(m[k]);
                    }
                    let first = ring.iter().position(|i| !t.contains(i)).unwrap_or(0);
                    ring.rotate_left(first);
                    tris.extend((1..ring.len() - 1).map(|k| [ring[0], ring[k], ring[k + 1]]));
                }
            }
        }
        self.tris = tris;
    }
}

/// A blend shape: for each piece, (vertex, position delta, normal delta).
#[derive(Clone, Debug)]
pub struct Morph {
    pub name: String,
    pub deltas: Vec<Vec<(u32, Vec3, Vec3)>>,
}

/// A generated character.
pub struct Character {
    pub profile: profile::Resolved,
    pub body: body::Body,
    pub pieces: Vec<Piece>,
    pub morphs: Vec<Morph>,
    pub stats: Stats,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub ms_total: f32,
    /// vertices of the skin that shows
    pub body_vertices: usize,
    pub vertices: usize,
    pub triangles: usize,
    /// pictures it is drawn with (shared with everyone who uses the same)
    pub textures: usize,
    /// milliseconds per step
    pub stages: Vec<(&'static str, f32)>,
}

/// Where the skin of the head (neutral head) is divided once more on bodies that are seen up close.
pub(crate) fn fine_face(q: Vec3) -> bool {
    q.y > 6.15 && q.y < 7.75 && q.z > 0.3
}

/// Bumped whenever the output for a given profile changes (cache keys include it).
pub const GENERATOR_VERSION: &str = "charstudio-177";

/// Area-weighted vertex normals of a triangle mesh.
pub fn mesh_normals(pos: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut n = vec![Vec3::ZERO; pos.len()];
    for t in tris {
        let f = (pos[t[1] as usize] - pos[t[0] as usize]).cross(pos[t[2] as usize] - pos[t[0] as usize]);
        for &k in t {
            n[k as usize] += f;
        }
    }
    n.into_iter().map(|v| v.normalize_or(Vec3::Y)).collect()
}

/// The generator's own worker threads. Generation is waited for (a tool call, the resident pool), so it does
/// not share rayon's global pool, where a waiting thread would pick up unrelated jobs (engine.rs `frame_pool`).
pub fn pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        // (people are made in play too: two thirds of the cores stay free for the frame)
        let n = std::thread::available_parallelism().map_or(4, |n| n.get() / 3).clamp(2, 6);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("charstudio {i}")).start_handler(|_| crate::robust::step_back()).build().expect("charstudio thread pool")
    })
}

/// Skin's diffuse colour (linear) from what is in it: melanin, blood, and the dermis's own yellow (Beer-Lambert).
pub fn albedo(melanin: f32, blood: f32) -> [f32; 3] {
    let cm = 0.1 + 3.2 * melanin.clamp(0.0, 1.0).powf(1.3);
    let ch = 0.25 + 0.7 * blood.max(0.0);
    let cy = 0.5 * (1.0 - 0.5 * melanin.clamp(0.0, 1.0));
    let (sm, sh, sy) = ([0.47, 0.61, 0.73], [0.03, 0.55, 0.42], [0.0, 0.08, 0.55]);
    let base = [0.95, 0.9, 0.85];
    [0, 1, 2].map(|i| base[i] * (-(cm * sm[i] + ch * sh[i] + cy * sy[i])).exp() * 0.8)
}

/// The photographed skin nearest a person, its relief, and the tint that takes it to their tone.
pub fn skin_look(r: &profile::Resolved) -> (String, String, [f32; 3]) {
    // (weathered skin looks older than it is)
    let usual = ((r.age - 30.0) / 50.0).clamp(0.0, 1.0) * 0.8;
    let looks = r.age + (r.weathering - usual) * 22.0 * rig::sstep(18.0, 35.0, r.age);
    let age = if looks < 37.0 { "young" } else if looks < 60.0 { "middleage" } else { "old" };
    let race = if r.melanin > 0.7 { "african" } else if r.ancestry[2] > r.ancestry[0] { "asian" } else { "caucasian" };
    let sex = if r.sex >= 0.5 { "male" } else { "female" };
    let mut tex = format!("skin_{age}_{race}_{sex}");
    let (_, face, fore) = pack::pack().skin_mean(&tex);
    // (the face's colour as it is drawn, with its flush taken back: measured by the photograph's, old faces of a middling
    // tone came out as yellow as wax)
    let calm = if age == "young" { 0.0 } else { pack::calm(&tex) };
    let mean = [0, 1, 2].map(|i| face[i] + (fore[i] - face[i]) * calm);
    let want = albedo(r.melanin, blood(r));
    let tint = [0, 1, 2].map(|i| (want[i] / mean[i]).clamp(0.0, 1.0));
    // (without the hair MakeHuman's skins have painted on the scalp: it is another person's colour and hairline)
    tex += "|bald";
    if r.hair_style == "bald" && r.sex >= 0.5 {
        tex += "|shorn";
    }
    if r.freckles > 0.05 {
        tex += &format!("|f{:.1}", r.freckles);
    }
    (tex, format!("skin_{age}_{sex}_n"), tint)
}

/// The colour of a person's skin as a whole (what shows between the hairs of the head).
fn scalp_colour(r: &profile::Resolved) -> [f32; 3] {
    let (tex, _, tint) = skin_look(r);
    let mean = pack::pack().skin_mean(tex.split('|').next().unwrap_or(&tex)).1;
    [0, 1, 2].map(|i| mean[i] * tint[i])
}

/// How red a person's blood shows: old skin is paler than its owner's was, with less blood under it.
fn blood(r: &profile::Resolved) -> f32 {
    r.redness * (1.0 - 0.3 * rig::sstep(40.0, 78.0, r.age))
}

/// What the renderer adds to the photographed skin close up (entity.wgsl `skin_close`), each 0..1: how dark it is, how
/// old and how weathered it looks, how red its blood shows, how much shaved beard shades the jaw, how oily it is, and
/// a number of its own that moves its spots and blotches.
pub fn skin_traits(r: &profile::Resolved) -> serde_json::Value {
    let mut rng = profile::Rng::new(r.seed ^ 0x51c1);
    let dark = 1.0 - (r.facial_hair_color.iter().sum::<f32>() / 3.0 * 3.0).clamp(0.0, 0.85);
    let grown = rig::sstep(15.0, 21.0, r.age) * rig::sstep(0.55, 0.9, r.sex);
    let beard = match r.facial_hair.as_str() {
        "none" => 0.30 + 0.5 * rng.f(),
        // (under a beard the skin lies in its shade altogether)
        "beard" | "goatee" => 1.4,
        _ => 0.7,
    } * dark * grown;
    let old = rig::sstep(28.0, 80.0, r.age);
    // (teenagers' skin is the oiliest, children's and old people's dry)
    let oil = (0.35 + 0.4 * rng.f() + 0.2 * rig::sstep(11.0, 16.0, r.age) * (1.0 - rig::sstep(20.0, 30.0, r.age)) - 0.25 * old) * (0.5 + 0.5 * rig::sstep(8.0, 15.0, r.age));
    let v = |x: f32| (x.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    serde_json::json!({"melanin": v(r.melanin), "age": v(old), "weathering": v(r.weathering), "redness": v(blood(r)), "beard": v(beard), "oil": v(oil), "own": v(rng.f())})
}

/// The cloth up to a hand's breadth from a garment's edges, facing in. What is turned in at the hem faces in already.
fn near_its_edges(x: &Piece) -> Vec<[u32; 3]> {
    use std::collections::HashMap;
    const FAR: f32 = 0.15;
    const TURNED: f32 = 0.026;
    // (seams are two vertices in one place)
    let mut place: HashMap<[u32; 3], u32> = HashMap::new();
    let id: Vec<u32> = x.pos.iter().map(|q| { let n = place.len() as u32; *place.entry(q.to_array().map(f32::to_bits)).or_insert(n) }).collect();
    let mut uses: HashMap<(u32, u32), (u32, f32)> = HashMap::new();
    for t in &x.tris {
        for k in 0..3 {
            let (i, j) = (t[k] as usize, t[(k + 1) % 3] as usize);
            let (a, b) = (id[i].min(id[j]), id[i].max(id[j]));
            if a != b {
                uses.entry((a, b)).or_insert((0, (x.pos[i] - x.pos[j]).length())).0 += 1;
            }
        }
    }
    let mut edges: Vec<(u32, u32, f32, bool)> = uses.into_iter().map(|((a, b), (n, l))| (a, b, l, n == 1)).collect();
    edges.sort_unstable_by_key(|e| (e.0, e.1));
    let mut far = vec![f32::MAX; place.len()];
    edges.iter().filter(|e| e.3).for_each(|e| (far[e.0 as usize], far[e.1 as usize]) = (0.0, 0.0));
    for _ in 0..40 {
        let mut any = false;
        for &(a, b, l, _) in &edges {
            let (a, b) = (a as usize, b as usize);
            let (p, q) = (far[a].min(far[b] + l), far[b].min(far[a] + l));
            any |= p < far[a] || q < far[b];
            (far[a], far[b]) = (p, q);
        }
        if !any {
            break;
        }
    }
    // which way the cloth faces round about: where it has folded over on itself its inside looks out, and drawn there it was
    // a dark rag on the back of a cardigan
    let own: Vec<[usize; 3]> = x.tris.iter().filter(|t| t.iter().any(|&i| far[id[i as usize] as usize] > TURNED)).map(|t| t.map(|i| i as usize)).collect();
    let face = |t: &[usize; 3]| (x.pos[t[1]] - x.pos[t[0]]).cross(x.pos[t[2]] - x.pos[t[0]]);
    let mut out = vec![Vec3::ZERO; place.len()];
    own.iter().for_each(|t| t.iter().for_each(|&i| out[id[i] as usize] += face(t)));
    for _ in 0..8 {
        let was = out.clone();
        own.iter().for_each(|t| {
            let sum: Vec3 = t.iter().map(|&i| was[id[i] as usize]).sum();
            t.iter().for_each(|&i| out[id[i] as usize] += sum * 0.15);
        });
    }
    own.iter()
        .filter(|t| t.iter().all(|&i| far[id[i] as usize] < FAR))
        .filter(|t| face(t).normalize_or_zero().dot(t.iter().map(|&i| out[id[i] as usize].normalize_or_zero()).sum::<Vec3>()) > 0.6)
        .map(|t| [t[0] as u32, t[2] as u32, t[1] as u32])
        .collect()
}

/// Make a character from a resolved profile (on the generator's pool).
pub fn generate(r: &profile::Resolved) -> Character {
    pool().install(|| generate_here(r))
}

fn generate_here(r: &profile::Resolved) -> Character {
    use rayon::prelude::*;
    let t0 = std::time::Instant::now();
    let mut lap = t0;
    let mut stages: Vec<(&'static str, f32)> = vec![];
    let mut mark = |name: &'static str| {
        stages.push((name, lap.elapsed().as_secs_f32() * 1000.0));
        lap = std::time::Instant::now();
    };
    let p = pack::pack();
    let mut body = body::build(r);
    mark("body");
    let w = rig::base_weights(&body, &body.v);
    mark("weights");
    let (mut pieces, covered, under, nrm) = {
        let mut ward = wear::Wardrobe::new(&body, &w);
        let clothes = garments::dress(r, &mut ward);
        let mut all = wear::face_parts(r, &ward);
        all.extend(bristles::beard(r, &ward));
        all.extend(groom::hair(r, &ward, &clothes));
        all.extend(clothes);
        (all, ward.covered, ward.under, ward.nrm)
    };
    mark("clothes and hair");
    // --- the skin that shows
    let mut skin = Piece::new("skin", Mat::Skin);
    (skin.tex, skin.nor, skin.tint) = skin_look(r);
    // (the last strip of skin that goes in under a neckline or a hem lies a little deeper there: cloth is coarser than
    // skin, and a collar bone or a shoulder came through beside the ribbing)
    let sunk = 0.0035 * r.height / 1.75;
    // (nor does anybody see how thick a calf is under a robe down to the shoes: thinner, it stays off the cloth in a stride,
    // where now and then it stood out through the back)
    let long = pieces.iter().any(|x| matches!(x.sim.as_str(), "cloth:coat" | "cloth:dress") && x.pos.iter().any(|q| q.y < body.at("foot_l").y + 0.12 * body.marks.height));
    let slim = |v: usize| if long { 0.019 * r.height / 1.75 * rig::sstep(-7.1, -6.4, p.base[v].y) * (1.0 - rig::sstep(-4.6, -3.8, p.base[v].y)) } else { 0.0 };
    skin.pos = p.body_v.iter().map(|&v| v as usize).map(|v| if under[v] { body.v[v] - nrm[v] * sunk.max(slim(v)) } else { body.v[v] - nrm[v] * slim(v) }).collect();
    skin.nrm = p.body_v.iter().map(|&v| nrm[v as usize]).collect();
    skin.uv = p.body_uv.clone();
    skin.weights = p.body_v.iter().map(|&v| w[v as usize].limited()).collect();
    skin.refs = p.body_v.iter().map(|&v| [v; 3]).collect();
    skin.ref_w = vec![[1.0, 0.0, 0.0]; skin.pos.len()];
    skin.bound = p.body_v.clone();
    // (nostrils, lids, the lips' line and behind the ears: what little sky they see)
    // (the head keeps half the sky from the throat: strongest right under the jaw, gone at the collar bones. The measured
    // openness is that of a head held high, and only knows the skin's own folds)
    let throat = |q: glam::Vec3| {
        let round = q.y - 0.32 * (q.z - 0.55).clamp(-0.6, 0.5);
        1.0 - 0.42 * rig::sstep(5.45, 5.98, q.y) * (1.0 - rig::sstep(6.10, 6.30, round)) * (0.35 + 0.65 * rig::sstep(-0.5, 0.5, q.z))
    };
    skin.occl = p.body_v.iter().map(|&v| pack::skin_ao()[v as usize] * throat(p.base[v as usize])).collect();
    let shows: Vec<u32> = (0..p.body_tri.len() as u32).filter(|&k| !p.body_tri[k as usize].iter().all(|&i| covered[p.body_v[i as usize] as usize])).collect();
    skin.tris = shows.iter().map(|&k| p.body_tri[k as usize]).collect();
    // (nobody sees them on people in a crowd)
    let nails = if r.detail == "crowd" { None } else { nails::part(r, &mut skin, &shows) };
    skin.morph = true;
    skin.compact();
    // --- level of detail
    let size = r.height / 1.75;
    match r.detail.as_str() {
        "crowd" => {
            // (the lids and the lips keep their vertices, so that a face in a crowd can still blink and talk)
            let lock = face::lids_and_lips();
            let lock: Vec<bool> = skin.bound.iter().map(|&v| lock[v as usize]).collect();
            skin.simplify_but(4_000, 0.0035 * size, &lock);
            // (a scalp with fewer corners cuts through the shade of the hair, which follows every one: it stands back there)
            let hid = groom::hides(r);
            for (i, &v) in skin.bound.iter().enumerate() {
                let n = skin.nrm[i];
                skin.pos[i] -= n * (hid(v as usize) * 0.005 * size);
            }
            pieces.par_iter_mut().for_each(|x| {
                let (n, e) = match (&x.mat, x.name.as_str()) {
                    (Mat::Teeth, _) => (500, 0.003),
                    (Mat::Tongue, _) => (120, 0.003),
                    (Mat::Eye, _) => (500, 0.0004),
                    // (hair is grown for its level of detail: groom.rs)
                    (Mat::HairCards | Mat::Beard | Mat::Brow, _) => return,
                    (Mat::Lash, _) => (200, 0.001),
                    // (hung cloth was made as coarse as it should be)
                    _ if x.stuff.is_some() && !matches!(x.name.as_str(), "shoes" | "boots" | "socks") => return,
                    _ => (1_300, 0.004),
                };
                x.simplify(n, e * size);
            });
        }
        "hero" => skin.subdivide(),
        _ => {
            // the face and the ears twice as fine: their outlines are what a close view sees
            let face: Vec<bool> = skin
                .bound
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let (q, uv) = (p.base[v as usize], skin.uv[i]);
                    // (not the inside of the mouth and the sockets: islands of their own in the picture)
                    // (and all of a bare skull: its outline had corners)
                    fine_face(q) && uv[0] > 0.6 && uv[1] < 0.86 || r.hair_style == "bald" && q.y > 6.6 && uv[0] > 0.57 && uv[1] < 0.91
                })
                .collect();
            skin.refine(|t| t.iter().all(|&i| face[i as usize]));
            if let Some(t) = pieces.iter_mut().find(|x| x.mat == Mat::Teeth) {
                t.simplify(1_900, 0.0008 * size);
            }
        }
    }
    pieces.retain(|x| !x.tris.is_empty());
    pieces.insert(0, skin);
    pieces.extend(nails);
    mark("detail");
    // --- soles on the ground
    let low = pieces.iter().flat_map(|x| &x.pos).map(|q| q.y).fold(f32::MAX, f32::min);
    body.lift(-low);
    for x in pieces.iter_mut() {
        x.pos.iter_mut().for_each(|q| q.y -= low);
    }
    // --- the inside of what hangs open
    // (faces turned away from the camera are not drawn: under a robe lifted by the wind the far side was missing but for its
    // turned-in hem, which hung there like a wire. The same corners the other way round; the shader turns their light round,
    // shaders/entity.wgsl. A cloak has a lining of its own, garments.rs)
    for x in pieces.iter_mut().filter(|x| matches!(x.sim.as_str(), "cloth:coat" | "cloth:dress" | "cloth:skirt")) {
        let inside: Vec<[u32; 3]> = x.tris.iter().filter(|t| t.iter().all(|&i| x.pin[i as usize] < 0.8)).map(|t| [t[0], t[2], t[1]]).collect();
        x.tris.extend(inside);
    }
    // (and of every hem that stands off: behind the lifted thigh of somebody in shorts, and under the hem of a shirt, the
    // turned-in strip hung in the air by itself)
    if r.detail != "crowd" {
        for x in pieces.iter_mut().filter(|x| x.sim.is_empty() && matches!(profile::slot(&x.name), "top" | "mid" | "outer" | "legs") && matches!(x.mat, Mat::Cloth(_))) {
            let inside = near_its_edges(x);
            x.tris.extend(inside);
        }
    }
    // --- blend shapes
    // (the tongue lies on the floor of the mouth: it goes where the lower front teeth go, its root less)
    let jaw = face::movement("jaw_open");
    let lower: Vec<usize> = pieces.iter().filter(|x| x.mat == Mat::Teeth).flat_map(|x| x.refs.iter().map(|q| q[0] as usize)).filter(|&v| jaw[v].y < -0.11).collect();
    let morphs: Vec<Morph> = face::morph_names()
        .par_iter()
        .map(|name| {
            let mut d = face::movement_from(name, body.lids);
            d.iter_mut().for_each(|x| *x *= body.unit);
            // the skin's normals turn with it
            let touched: Vec<[u32; 3]> = p.skin_tri.iter().copied().filter(|t| t.iter().any(|&v| d[v as usize].length_squared() > 1e-12)).collect();
            let moved: Vec<Vec3> = body.v.iter().zip(&d).map(|(a, b)| *a + *b).collect();
            let mut turn = vec![Vec3::ZERO; d.len()];
            for t in &touched {
                let f = |v: &[Vec3]| (v[t[1] as usize] - v[t[0] as usize]).cross(v[t[2] as usize] - v[t[0] as usize]);
                let (a, b) = (f(&body.v), f(&moved));
                for &k in t {
                    // (weighted by area on both sides: the change of the summed normal)
                    turn[k as usize] += b - a;
                }
            }
            let mut size = vec![0.0f32; d.len()];
            for t in &p.skin_tri {
                let a = (body.v[t[1] as usize] - body.v[t[0] as usize]).cross(body.v[t[2] as usize] - body.v[t[0] as usize]);
                for &k in t {
                    size[k as usize] += a.dot(nrm[k as usize]);
                }
            }
            for i in 0..turn.len() {
                if turn[i] != Vec3::ZERO {
                    let n = (nrm[i] + turn[i] / size[i].max(1e-9)).normalize_or(nrm[i]);
                    turn[i] = n - nrm[i];
                }
            }
            let floor = lower.iter().map(|&v| d[v]).sum::<Vec3>() / lower.len().max(1) as f32;
            let deltas = pieces
                .iter()
                .map(|x| {
                    if !x.morph {
                        return vec![];
                    }
                    if x.mat == Mat::Tongue {
                        let (lo, hi) = x.pos.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.z), a.1.max(q.z)));
                        let moved = |q: &Vec3| floor * (0.6 + 0.6 * (q.z - lo) / (hi - lo).max(1e-6));
                        return if floor.length_squared() > 1e-8 { x.pos.iter().enumerate().map(|(i, q)| (i as u32, moved(q), Vec3::ZERO)).collect() } else { vec![] };
                    }
                    let on_skin = matches!(x.mat, Mat::Skin | Mat::Beard);
                    (0..x.pos.len())
                        .filter_map(|i| {
                            let mix = |v: &[Vec3]| (0..3).map(|k| v[x.refs[i][k] as usize] * x.ref_w[i][k]).sum::<Vec3>();
                            let dp = mix(&d);
                            // (movements under a tenth of a millimetre are left out)
                            (dp.length_squared() > 1e-8).then(|| (i as u32, dp, if on_skin { mix(&turn) } else { Vec3::ZERO }))
                        })
                        .collect()
                })
                .collect();
            Morph { name: name.to_string(), deltas }
        })
        .collect();
    mark("blend shapes");
    let mut names: Vec<&str> = pieces.iter().flat_map(|x| [x.tex.as_str(), x.nor.as_str()]).filter(|n| !n.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    let stats = Stats {
        ms_total: t0.elapsed().as_secs_f32() * 1000.0,
        body_vertices: pieces[0].pos.len(),
        vertices: pieces.iter().map(|x| x.pos.len()).sum(),
        triangles: pieces.iter().map(|x| x.tris.len()).sum(),
        textures: names.len(),
        stages,
    };
    Character { profile: r.clone(), body, pieces, morphs, stats }
}
