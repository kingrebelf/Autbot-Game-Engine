//! The character generator: profile in, rigged and skinned human out. Pure (no engine types), so it can be
//! tested and timed on its own.
//!
//! Steps: resolve the profile (profile.rs) -> joints and distance-field parts (body.rs) -> a closed surface
//! (mesher.rs) -> skin weights (rig.rs) -> eyes, teeth, lashes, brows, blend shapes (face.rs) -> skin colour
//! (tone.rs) -> hair and clothes (dress.rs) -> clips (clips.rs). glb.rs writes the result as a glTF binary.

pub mod bake;
pub mod body;
pub mod clips;
pub mod dress;
pub mod face;
pub mod glb;
pub mod hair;
pub mod mesher;
pub mod profile;
pub mod rig;
pub mod sdf;
pub mod tone;
pub mod uv;

use glam::Vec3;
use rig::W;

/// What a piece is drawn as (glb.rs gives each a glTF material the renderer recognises by name).
#[derive(Clone, Debug, PartialEq)]
pub enum Mat {
    Skin,
    Eye,
    Cornea,
    Teeth,
    Hair,
    Brow,
    Lash,
    Beard,
    /// cloth of a garment kind (fabric sheen)
    Cloth(String),
    /// shoes, boots, leather jackets
    Leather(String),
    /// head hair cards (alpha-tested, the texture `Character::textures[i]`)
    HairCards(usize),
    /// beard, moustache and goatee cards
    BeardCards(usize),
    /// a stubble layer (alpha-tested, tiling texture)
    Stubble(usize),
}

/// One mesh of the character (one glTF primitive).
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub mat: Mat,
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    /// linear rgb and alpha
    pub col: Vec<[f32; 4]>,
    pub uv: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
    /// skin weights per vertex (empty: `bone` instead)
    pub weights: Vec<W>,
    /// one bone per vertex, for rigid pieces
    pub bone: Vec<usize>,
    /// how the face's blend shapes move each vertex (empty: the piece has no blend shapes)
    pub surf: Vec<face::Surf>,
    /// for pieces made from the skin (clothes, hair shells): the skin vertex under each vertex
    pub source: Vec<u32>,
    /// in the face mesh (gets the blend shapes)
    pub morph: bool,
    /// pin weights for the cloth and hair simulation (1 follows the skin, 0 free); empty: not simulated
    pub pin: Vec<f32>,
    /// what the simulation treats it as: "cloth:<garment>" or "hair" (empty: not simulated)
    pub sim: String,
    /// occlusion per vertex, 0..1 (hair cards: the strands above and the root's depth in the hair; written as the
    /// `_OCCLUSION` attribute, which the renderer multiplies into its ambient and specular light); empty: none
    pub occl: Vec<f32>,
}

impl Piece {
    pub fn new(name: &str, mat: Mat) -> Piece {
        Piece { name: name.into(), mat, pos: vec![], nrm: vec![], col: vec![], uv: vec![], tris: vec![], weights: vec![], bone: vec![], surf: vec![], source: vec![], morph: false, pin: vec![], sim: String::new(), occl: vec![] }
    }
    pub fn vertex_weights(&self, i: usize) -> W {
        if let Some(w) = self.weights.get(i) {
            *w
        } else {
            W::one(self.bone.get(i).copied().unwrap_or(0))
        }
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
    pub clips: Vec<clips::Clip>,
    /// baked textures (bake.rs): skin albedo, normal and ORM; the eyes; the lashes
    pub images: Vec<bake::Image>,
    /// strand textures of the hair cards, beard cards and stubble (hair.rs), written as PNG after `images`
    pub textures: Vec<hair::Tex>,
    pub stats: Stats,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub ms_total: f32,
    pub ms_mesh: f32,
    pub raw_vertices: usize,
    pub body_vertices: usize,
    pub vertices: usize,
    pub triangles: usize,
    /// edges of the closed skin (before covered parts are hidden) used by other than two triangles
    pub open_edges: usize,
    pub skin_edges: usize,
    /// time spent laying out the uvs and baking the textures, and the atlas sides
    pub ms_textures: f32,
    pub texture_size: u32,
    pub eye_texture_size: u32,
    /// bytes of the encoded images
    pub texture_bytes: usize,
    /// islands in the skin's uv layout
    pub uv_islands: usize,
    /// milliseconds per step
    pub stages: Vec<(&'static str, f32)>,
}

/// Bumped whenever the output for a given profile changes (cache keys include it).
pub const GENERATOR_VERSION: &str = "charstudio-12";

/// Grid spacings for a level of detail: (coarse, face, mouth, hands), metres for a 1.75 m person.
pub fn spacings(detail: &str) -> (f32, f32, f32, f32) {
    let m = match detail {
        "crowd" => 2.0,
        "hero" => 0.75,
        _ => 1.0,
    };
    (0.01 * m, 0.0021 * m, 0.0008 * m.min(1.5), 0.0028 * m)
}

/// The grid for a body: fine over the head (finest along the mouth line) and the hands, coarse elsewhere.
/// Each layer of the grid has its own x and z spacing, so the fine columns stay where they are needed.
pub fn grid(b: &body::Body, detail: &str) -> mesher::Grid {
    let m = &b.marks;
    let k = m.height / 1.75;
    let (coarse, face, mouth, hands) = spacings(detail);
    let (coarse, face, mouth, hands) = (coarse * k, face * k, mouth * k, hands * k);
    let hf = &m.head;
    let hh = hf.hh;
    let o = hf.origin;
    let mouth_y = hf.p(0.0, m.mouth_v, 0.0).y;
    let hl = b.at("hand_l");
    let tip = b.at("middle_03_l");
    let hc = (hl + tip) * 0.5;
    let hr = (hl - tip).length() * 0.65 + 0.03 * k;
    let w = tip.x.abs() + 0.07 * k;
    // how much of the head's and the hands' fine spacing a height gets (fading over a few cm)
    let head_lo = m.chin_y - 0.14 * hh;
    let fade = 0.05 * k;
    let head_s = |y: f32| ((y - (head_lo - fade)) / fade).clamp(0.0, 1.0);
    let hand_s = |y: f32| (1.0 - ((y - hc.y).abs() - hr) / fade).clamp(0.0, 1.0);
    let band = |x: f32, a: f32, b2: f32, h: f32| -> f32 {
        let d = if x < a { a - x } else if x > b2 { x - b2 } else { 0.0 };
        h + 0.35 * d
    };
    let mix = |a: f32, b2: f32, t: f32| a + (b2 - a) * t;
    let hx = move |x: f32, y: f32| -> f32 {
        let mut h = coarse;
        let s = head_s(y);
        if s > 0.0 {
            h = h.min(mix(coarse, band(x, -0.42 * hh, 0.42 * hh, face), s));
        }
        let t = hand_s(y);
        if t > 0.0 {
            h = h.min(mix(coarse, band(x.abs(), hc.x.abs() - hr, hc.x.abs() + hr, hands), t));
        }
        h
    };
    let hz = move |z: f32, y: f32| -> f32 {
        let mut h = coarse;
        let s = head_s(y);
        if s > 0.0 {
            h = h.min(mix(coarse, band(z, o.z - 0.55 * hh, o.z + 0.35 * hh, face), s));
        }
        let t = hand_s(y);
        if t > 0.0 {
            h = h.min(mix(coarse, band(z, hc.z - hr, hc.z + hr, hands), t));
        }
        h
    };
    let yb: Vec<mesher::Band> = vec![(head_lo, m.crown_y, face), (mouth_y - 0.035 * hh, mouth_y + 0.035 * hh, mouth), (hc.y - hr, hc.y + hr, hands)];
    let pad = 0.03 * k;
    let ys = mesher::axis(-pad, m.crown_y + pad, coarse, &yb);
    let (zlo, zhi) = (-0.22 * m.height, 0.22 * m.height);
    let nx = ys.iter().map(|&y| mesher::count(-w, w, &|x| hx(x, y))).max().unwrap_or(2);
    let nz = ys.iter().map(|&y| mesher::count(zlo, zhi, &|z| hz(z, y))).max().unwrap_or(2);
    let xs = ys.iter().map(|&y| mesher::spread(-w, w, nx, &|x| hx(x, y))).collect();
    let zs = ys.iter().map(|&y| mesher::spread(zlo, zhi, nz, &|z| hz(z, y))).collect();
    mesher::Grid { ys, xs, zs }
}

/// Edges used by other than exactly two triangles (0 for a closed, manifold surface), and the edge count.
pub fn open_edges(tris: &[[u32; 3]]) -> (usize, usize) {
    let mut count: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::with_capacity(tris.len() * 2);
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    (count.values().filter(|c| **c != 2).count(), count.len())
}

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
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 16);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("charstudio {i}")).build().expect("charstudio thread pool")
    })
}

/// Make a character from a resolved profile (on the generator's pool).
pub fn generate(r: &profile::Resolved) -> Character {
    pool().install(|| generate_here(r))
}

fn generate_here(r: &profile::Resolved) -> Character {
    let t0 = std::time::Instant::now();
    let body = body::build(r);
    let g = grid(&body, &r.detail);
    let raw = mesher::mesh(&body, &g);
    let ms_mesh = t0.elapsed().as_secs_f32() * 1000.0;
    let mut stages: Vec<(&'static str, f32)> = vec![("mesh", ms_mesh)];
    let mut lap = std::time::Instant::now();
    // keep the eyelids and the lips as fine as they were meshed
    let m = &body.marks;
    let lock: Vec<bool> = raw
        .pos
        .iter()
        .map(|p| {
            let q = m.head.local(*p);
            // the front of the face keeps its full density (brows, lids, lips, nose)
            // (and the ears, whose rims and folds a coarser mesh loses)
            (q.z > -0.12 && q.y > -0.62 && q.y < 0.32 && q.x.abs() < 0.3) || (q.x.abs() > 0.28 && q.x.abs() < 0.45 && (q.y + 0.05).abs() < 0.2 && (q.z + 0.29).abs() < 0.14)
        })
        .collect();
    let (target, err) = match r.detail.as_str() {
        "crowd" => (14_000, 0.0006),
        "hero" => (90_000, 0.00012),
        _ => (40_000, 0.00025),
    };
    let s = mesher::simplify(&raw, target, err * m.height / 1.75, &lock);
    stages.push(("simplify", lap.elapsed().as_secs_f32() * 1000.0));
    lap = std::time::Instant::now();
    // skin weights and where each vertex is
    let ((open, edges), wr) = rayon::join(|| open_edges(&s.tris), || rig::weights(&body, &s.pos));
    let mut w: Vec<rig::W> = wr.iter().map(|x| x.0).collect();
    let region: Vec<rig::Region> = wr.iter().map(|x| x.1).collect();
    rig::smooth(&mut w, &s.tris, 3, 0.5);
    let w: Vec<rig::W> = w.iter().map(|x| x.limited()).collect();
    stages.push(("weights", lap.elapsed().as_secs_f32() * 1000.0));
    lap = std::time::Instant::now();
    let (col, ao) = rayon::join(|| tone::skin_colors(r, &body, &s.pos, &s.nrm), || bake::concavity(&s.pos, &s.nrm, &s.tris));
    let mut pieces = vec![];
    let (dressed, layers, textures) = {
        let skin = dress::Skin { pos: &s.pos, nrm: &s.nrm, tris: &s.tris, w: &w, region: &region, col: &col };
        dress::dress(r, &body, &skin)
    };
    // the skin, without what clothes hide (a vertex is hidden when it and its neighbours are covered)
    let hidden: Vec<bool> = {
        let cov: Vec<bool> = layers.covered.iter().map(|c| *c >= 0.5).collect();
        let mut h = cov.clone();
        for t in &s.tris {
            for k in 0..3 {
                if !cov[t[(k + 1) % 3] as usize] || !cov[t[(k + 2) % 3] as usize] {
                    h[t[k] as usize] = false;
                }
            }
        }
        h
    };
    stages.push(("dress", lap.elapsed().as_secs_f32() * 1000.0));
    lap = std::time::Instant::now();
    let mut skin = Piece::new("skin", Mat::Skin);
    skin.pos = s.pos.clone();
    skin.nrm = s.nrm.clone();
    skin.col = col;
    skin.uv = vec![[0.0, 0.0]; s.pos.len()];
    skin.tris = s.tris.iter().copied().filter(|t| !t.iter().all(|&v| hidden[v as usize])).collect();
    skin.weights = w.clone();
    skin.surf = vec![face::Surf::Skin; s.pos.len()];
    skin.morph = true;
    pieces.push(skin);
    let (eyes, cornea) = face::eyes(&body, r.eye_color, r.age);
    let mut teeth = face::mouth(&body, r.age);
    teeth.morph = true;
    let mut lashes = face::lashes(&body, r.hair_color);
    lashes.morph = true;
    pieces.push(teeth);
    pieces.push(lashes);
    pieces.push(eyes);
    pieces.push(cornea);
    pieces.push(face::tear_line(&body));
    pieces.extend(dressed);
    // blend shapes over every piece in the face mesh
    let fields = face::Fields { m: &body.marks };
    let names = face::morph_names();
    let skin_tris = &s.tris;
    let make_morphs = || -> Vec<Morph> {
        use rayon::prelude::*;
        names
            .par_iter()
            .map(|name| {
                // the skin first; shells made from it copy its movement
                let skin_d: Vec<Vec3> = s.pos.iter().map(|p| fields.delta(name, *p, face::Surf::Skin)).collect();
                let moved: Vec<Vec3> = s.pos.iter().zip(&skin_d).map(|(p, d)| *p + *d).collect();
                let touched: Vec<bool> = skin_d.iter().map(|d| d.length_squared() > 1e-12).collect();
                let tris: Vec<[u32; 3]> = skin_tris.iter().copied().filter(|t| t.iter().any(|&v| touched[v as usize])).collect();
                let n0 = mesh_normals(&s.pos, &tris);
                let n1 = mesh_normals(&moved, &tris);
                let deltas = pieces
                    .iter()
                    .map(|p| {
                        if !p.morph {
                            return vec![];
                        }
                        let mut out = vec![];
                        for i in 0..p.pos.len() {
                            let (dp, dn) = if p.name == "skin" {
                                (skin_d[i], if touched[i] { n1[i] - n0[i] + face::expression_normal(&body, name, s.pos[i], n1[i]) } else { Vec3::ZERO })
                            } else if let Some(&src) = p.source.get(i).filter(|v| **v != u32::MAX) {
                                (skin_d[src as usize], Vec3::ZERO)
                            } else {
                                (fields.delta(name, p.pos[i], p.surf.get(i).copied().unwrap_or(face::Surf::Skin)), Vec3::ZERO)
                            };
                            // (movements under a tenth of a millimetre are left out: the fields' tails would double the data)
                            if dp.length_squared() > 1e-8 {
                                out.push((i as u32, dp, dn));
                            }
                        }
                        out
                    })
                    .collect();
                Morph { name: name.to_string(), deltas }
            })
            .collect()
    };
    // ---- the skin's uv layout and baked textures; eyes and lashes
    stages.push(("face", lap.elapsed().as_secs_f32() * 1000.0));
    lap = std::time::Instant::now();
    let t_tex = std::time::Instant::now();
    let (skin_size, eye_size) = bake::sizes(&r.detail);
    let mut images = vec![];
    {
        let groups: Vec<u8> = region.iter().map(|x| x.group).collect();
        let (un, morphs) = rayon::join(
            || uv::unwrap(&s.pos, &pieces[0].tris, &groups, &body.marks.head, skin_size),
            make_morphs,
        );
        let islands = un.islands.len();
        stages.push(("uv layout and morphs", lap.elapsed().as_secs_f32() * 1000.0));
        lap = std::time::Instant::now();
        let old = &pieces[0];
        let mut sk = Piece::new("skin", Mat::Skin);
        sk.pos = un.remap.iter().map(|&v| old.pos[v as usize]).collect();
        sk.nrm = un.remap.iter().map(|&v| old.nrm[v as usize]).collect();
        sk.col = un.remap.iter().map(|&v| old.col[v as usize]).collect();
        sk.weights = un.remap.iter().map(|&v| old.weights[v as usize]).collect();
        sk.surf = un.remap.iter().map(|&v| old.surf[v as usize]).collect();
        sk.uv = un.uv.clone();
        sk.tris = un.tris.clone();
        sk.morph = true;
        let ao_n: Vec<f32> = un.remap.iter().map(|&v| ao[v as usize]).collect();
        // the blend shapes follow the split vertices
        let mut news: Vec<Vec<u32>> = vec![vec![]; old.pos.len()];
        for (n, &v) in un.remap.iter().enumerate() {
            news[v as usize].push(n as u32);
        }
        let mut morphs = morphs;
        for mo in morphs.iter_mut() {
            let mut d: Vec<(u32, Vec3, Vec3)> = mo.deltas[0].iter().flat_map(|&(i, dp, dn)| news[i as usize].iter().map(move |&n| (n, dp, dn))).collect();
            d.sort_by_key(|x| x.0);
            mo.deltas[0] = d;
        }
        images.extend(bake::bake_skin(r, &body, &bake::SkinIn { pos: &sk.pos, col: &sk.col, ao: &ao_n }, &un));
        pieces[0] = sk;
        stages.push(("bake skin", lap.elapsed().as_secs_f32() * 1000.0));
        lap = std::time::Instant::now();
        images.push(bake::bake_eye(r.eye_color, r.age, r.seed as u32, eye_size));
        images.push(bake::bake_lashes(r.hair_color, r.seed as u32));
        stages.push(("bake eyes", lap.elapsed().as_secs_f32() * 1000.0));
        finish(r, body, pieces, morphs, images, textures, t0, t_tex, ms_mesh, raw.pos.len(), s.pos.len(), open, edges, skin_size, eye_size, islands, stages)
    }
}

#[allow(clippy::too_many_arguments)]
fn finish(r: &profile::Resolved, body: body::Body, pieces: Vec<Piece>, morphs: Vec<Morph>, images: Vec<bake::Image>, textures: Vec<hair::Tex>, t0: std::time::Instant, t_tex: std::time::Instant, ms_mesh: f32, raw: usize, body_vertices: usize, open: usize, edges: usize, skin_size: u32, eye_size: u32, uv_islands: usize, stages: Vec<(&'static str, f32)>) -> Character {
    let ms_textures = t_tex.elapsed().as_secs_f32() * 1000.0;
    let clips = clips::make(&body, r.posture, r.age);
    let vertices = pieces.iter().map(|p| p.pos.len()).sum();
    let triangles = pieces.iter().map(|p| p.tris.len()).sum();
    let texture_bytes = images.iter().map(|i| i.bytes.len()).sum();
    let stats = Stats { ms_total: t0.elapsed().as_secs_f32() * 1000.0, ms_mesh, raw_vertices: raw, body_vertices, vertices, triangles, open_edges: open, skin_edges: edges, ms_textures, texture_size: skin_size, eye_texture_size: eye_size, texture_bytes, uv_islands, stages };
    Character { profile: r.clone(), body, pieces, morphs, clips, images, textures, stats }
}

/// Distance from a point to the body (tests and clothing checks).
#[cfg_attr(not(test), allow(dead_code))]
pub fn body_distance(b: &body::Body, p: Vec3) -> f32 {
    b.dist_with(p, None)
}
