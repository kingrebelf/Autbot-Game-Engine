//! Real lettering for signs: text as a mesh, from the outlines of the fonts in `assets/fonts`.
//!
//! `write` puts a line of text on any plane, flat or raised, centred or from the left, and shrinks it to a width.
//! `face_for` picks a typeface that suits the year and the place, so a tavern of 1450 is not signed in Helvetica.
//! Needs no engine and no GPU: tools/archlab builds signs with it too.

use super::kit::{Kb, Mat};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use ttf_parser::{Face as Ttf, GlyphId, OutlineBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Airport and road signs, most things today.
    Sans,
    /// Displays, stencilled numbers.
    Mono,
    /// Roman capitals.
    Roman,
    Blackletter,
    /// Printed and painted letters of 1500 to 1800.
    Old,
    /// Wooden type of the 19th century.
    Western,
    /// Heavy shop front serif.
    Fat,
    Deco,
    Script,
    /// Condensed capitals: hulls, containers, warehouses.
    Condensed,
    /// Wide letters of the jet age and after.
    Wide,
}

const FACES: [(Face, &[u8]); 11] = [
    (Face::Sans, include_bytes!("../../assets/fonts/Inter-Medium.otf")),
    (Face::Mono, include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf")),
    (Face::Roman, include_bytes!("../../assets/fonts/signs/Cinzel.ttf")),
    (Face::Blackletter, include_bytes!("../../assets/fonts/signs/UnifrakturCook-Bold.ttf")),
    (Face::Old, include_bytes!("../../assets/fonts/signs/IMFeENrm28P.ttf")),
    (Face::Western, include_bytes!("../../assets/fonts/signs/Rye-Regular.ttf")),
    (Face::Fat, include_bytes!("../../assets/fonts/signs/AbrilFatface-Regular.ttf")),
    (Face::Deco, include_bytes!("../../assets/fonts/signs/Limelight-Regular.ttf")),
    (Face::Script, include_bytes!("../../assets/fonts/signs/Pacifico-Regular.ttf")),
    (Face::Condensed, include_bytes!("../../assets/fonts/signs/BebasNeue-Regular.ttf")),
    (Face::Wide, include_bytes!("../../assets/fonts/signs/Michroma-Regular.ttf")),
];

/// Where the text stands on its origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// One line of text.
#[derive(Clone, Debug)]
pub struct Text<'a> {
    pub text: &'a str,
    pub face: Face,
    /// Height of the capitals in metres.
    pub height: f32,
    /// Shrink the line until it is no wider than this (0 = as it comes). It is squeezed by up to a fifth first.
    pub max_width: f32,
    /// How far the letters stand off the board; 0 = painted on.
    pub depth: f32,
    pub align: Align,
}

impl<'a> Text<'a> {
    pub fn new(text: &'a str, face: Face, height: f32) -> Text<'a> {
        Text { text, face, height, max_width: 0.0, depth: 0.0, align: Align::Centre }
    }
    pub fn fit(mut self, max_width: f32) -> Self {
        self.max_width = max_width;
        self
    }
    pub fn raised(mut self, depth: f32) -> Self {
        self.depth = depth;
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
}

/// The typeface of a sign put up in `year` in `region`. `kind` is a hint: "shop", "cafe", "freight", "airline",
/// "official", "wayfinding"...; `seed` picks between equals.
pub fn face_for(year: i32, region: &str, kind: &str, seed: u64) -> Face {
    use Face::*;
    let pick = |v: &[Face]| v[(super::geom::hash_str(kind) ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)).rotate_left(17) as usize % v.len()];
    let north = matches!(region, "western_europe" | "north_america" | "");
    match year {
        ..=900 => Roman,
        901..=1520 => if north { Blackletter } else { Roman },
        1521..=1790 => pick(&[Old, Old, Roman]),
        1791..=1915 => match kind {
            "freight" | "official" => pick(&[Fat, Old, Condensed]),
            _ if region == "north_america" => pick(&[Western, Fat, Western]),
            _ => pick(&[Fat, Old, Fat]),
        },
        1916..=1945 => match kind {
            "freight" => Condensed,
            "official" | "wayfinding" => pick(&[Roman, Condensed]),
            _ => pick(&[Deco, Fat, Condensed]),
        },
        1946..=1969 => match kind {
            "freight" => Condensed,
            "official" | "wayfinding" => Sans,
            "cafe" | "shop" => pick(&[Script, Deco, Sans, Condensed]),
            _ => pick(&[Script, Sans, Wide]),
        },
        1970..=2045 => match kind {
            "freight" => pick(&[Condensed, Sans, Wide]),
            "official" | "wayfinding" => Sans,
            "cafe" => pick(&[Script, Fat, Sans, Condensed]),
            _ => pick(&[Sans, Fat, Condensed, Sans, Wide]),
        },
        _ => match kind {
            "freight" | "official" | "wayfinding" => pick(&[Wide, Sans]),
            _ => pick(&[Wide, Sans, Wide]),
        },
    }
}

// ------------------------------------------------------------------ glyphs

/// A glyph in units of the cap height: triangles of its face and its outline (for the sides).
struct Glyph {
    advance: f32,
    pts: Vec<Vec2>,
    tris: Vec<[u32; 3]>,
    rings: Vec<Vec<Vec2>>,
}

fn ttf(face: Face) -> &'static (Ttf<'static>, f32) {
    static F: OnceLock<HashMap<Face, (Ttf<'static>, f32)>> = OnceLock::new();
    &F.get_or_init(|| {
        FACES.iter().map(|(f, b)| {
            let mut t = Ttf::parse(b, 0).expect("the built-in fonts are valid");
            if *f == Face::Roman {
                t.set_variation(ttf_parser::Tag::from_bytes(b"wght"), 600.0);
            }
            let cap = t.glyph_index('H').and_then(|g| t.glyph_bounding_box(g)).map_or(700.0, |b| b.y_max as f32);
            (*f, (t, cap))
        }).collect()
    })[&face]
}

struct Pen {
    rings: Vec<Vec<Vec2>>,
    scale: f32,
}

impl Pen {
    fn p(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y) * self.scale
    }
    fn to(&mut self, p: Vec2) {
        let r = self.rings.last_mut().expect("a ring is open");
        if r.last().is_none_or(|q| q.distance_squared(p) > 1e-7) {
            r.push(p);
        }
    }
    fn curve(&mut self, end: Vec2, f: impl Fn(f32) -> Vec2) {
        let a = *self.rings.last().and_then(|r| r.last()).expect("a ring is open");
        // segments by how far the curve bows out
        let bow = (f(0.5) - (a + end) * 0.5).length();
        let n = ((bow * 90.0).sqrt().ceil() as usize).clamp(1, 6);
        for i in 1..=n {
            self.to(f(i as f32 / n as f32));
        }
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.rings.push(vec![p]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.to(p);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let a = *self.rings.last().and_then(|r| r.last()).expect("a ring is open");
        let (b, c) = (self.p(x1, y1), self.p(x, y));
        self.curve(c, |t| a.lerp(b, t).lerp(b.lerp(c, t), t));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let a = *self.rings.last().and_then(|r| r.last()).expect("a ring is open");
        let (b, c, d) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.curve(d, |t| {
            let (p, q, r) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            p.lerp(q, t).lerp(q.lerp(r, t), t)
        });
    }
    fn close(&mut self) {
        if let Some(r) = self.rings.last_mut() {
            while r.len() > 1 && r[0].distance_squared(r[r.len() - 1]) < 1e-7 {
                r.pop();
            }
        }
    }
}

fn area(r: &[Vec2]) -> f32 {
    (0..r.len()).map(|i| r[i].perp_dot(r[(i + 1) % r.len()])).sum::<f32>() * 0.5
}

fn inside(p: Vec2, r: &[Vec2]) -> bool {
    let mut c = false;
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            c = !c;
        }
    }
    c
}

/// Which rings are holes: those wound against the biggest one (fonts wind them so; parts of a letter may overlap).
fn holes(rings: &[Vec<Vec2>]) -> Vec<bool> {
    let big = rings.iter().map(|r| area(r)).max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(1.0);
    rings.iter().map(|r| area(r) * big < 0.0).collect()
}

/// Triangles of outlines with holes, by cutting ears.
fn fill(rings: &[Vec<Vec2>]) -> (Vec<Vec2>, Vec<[u32; 3]>) {
    let hole = holes(rings);
    // a hole is cut from the smallest outline around it
    let home = |i: usize| (0..rings.len()).filter(|&j| !hole[j] && inside(rings[i][0], &rings[j])).min_by(|&a, &b| area(&rings[a]).abs().total_cmp(&area(&rings[b]).abs()));
    let homes: Vec<Option<usize>> = (0..rings.len()).map(|i| if hole[i] { home(i) } else { None }).collect();
    let (mut pts, mut tris) = (vec![], vec![]);
    for o in (0..rings.len()).filter(|&i| !hole[i]) {
        let mut ring = rings[o].clone();
        if area(&ring) < 0.0 {
            ring.reverse();
        }
        let mut holes: Vec<Vec<Vec2>> = (0..rings.len()).filter(|&i| homes[i] == Some(o)).map(|i| rings[i].clone()).collect();
        // join each hole to the outline by a bridge, the rightmost first
        let right = |h: &[Vec2]| h.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        holes.sort_by(|a, b| right(b).total_cmp(&right(a)));
        for mut h in holes {
            if area(&h) > 0.0 {
                h.reverse();
            }
            let hi = (0..h.len()).max_by(|&a, &b| h[a].x.total_cmp(&h[b].x)).unwrap_or(0);
            let p = h[hi];
            let crosses = |q: Vec2| {
                let hit = |a: Vec2, b: Vec2| {
                    let s = |u: Vec2, v: Vec2, w: Vec2| (v - u).perp_dot(w - u);
                    a != q && b != q && a != p && b != p && s(p, q, a) * s(p, q, b) < 0.0 && s(a, b, p) * s(a, b, q) < 0.0
                };
                (0..ring.len()).any(|i| hit(ring[i], ring[(i + 1) % ring.len()])) || (0..h.len()).any(|i| hit(h[i], h[(i + 1) % h.len()]))
            };
            // (the bridge must leave a corner into the letter, not along its outside)
            let opens = |i: usize| {
                let (a, b, c) = (ring[(i + ring.len() - 1) % ring.len()], ring[i], ring[(i + 1) % ring.len()]);
                let (l, r) = ((b - a).perp_dot(p - b) > 0.0, (c - b).perp_dot(p - b) > 0.0);
                if (b - a).perp_dot(c - b) >= 0.0 { l && r } else { l || r }
            };
            let mut order: Vec<usize> = (0..ring.len()).collect();
            order.sort_by(|&a, &b| ring[a].distance_squared(p).total_cmp(&ring[b].distance_squared(p)));
            let at = order.iter().copied().find(|&i| opens(i) && !crosses(ring[i])).unwrap_or(order[0]);
            let mut joined = ring[..=at].to_vec();
            joined.extend((0..=h.len()).map(|k| h[(hi + k) % h.len()]));
            joined.extend_from_slice(&ring[at..]);
            ring = joined;
        }
        let base = pts.len() as u32;
        let mut idx: Vec<usize> = (0..ring.len()).collect();
        let mut i = 0;
        let mut idle = 0;
        while idx.len() > 3 && idle <= idx.len() {
            let n = idx.len();
            let (a, b, c) = (idx[(i + n - 1) % n], idx[i % n], idx[(i + 1) % n]);
            let (pa, pb, pc) = (ring[a], ring[b], ring[c]);
            let turn = (pb - pa).perp_dot(pc - pb);
            let ear = turn > 1e-9
                && !idx.iter().any(|&k| {
                    let q = ring[k];
                    q != pa && q != pb && q != pc && (pb - pa).perp_dot(q - pa) >= 0.0 && (pc - pb).perp_dot(q - pb) >= 0.0 && (pa - pc).perp_dot(q - pc) >= 0.0
                });
            if ear || turn.abs() <= 1e-9 {
                if ear {
                    tris.push([base + a as u32, base + b as u32, base + c as u32]);
                }
                idx.remove(i % n);
                idle = 0;
            } else {
                i += 1;
                idle += 1;
            }
            i %= idx.len();
        }
        if idx.len() == 3 {
            tris.push([base + idx[0] as u32, base + idx[1] as u32, base + idx[2] as u32]);
        }
        pts.extend(ring);
    }
    (pts, tris)
}

fn glyph(face: Face, ch: char) -> Arc<Glyph> {
    static G: OnceLock<Mutex<HashMap<(Face, char), Arc<Glyph>>>> = OnceLock::new();
    let cache = G.get_or_init(Default::default);
    if let Some(g) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(face, ch)) {
        return g.clone();
    }
    let (t, cap) = ttf(face);
    let id = glyph_id(t, ch);
    let mut pen = Pen { rings: vec![], scale: 1.0 / cap };
    t.outline_glyph(id, &mut pen);
    pen.rings.retain(|r| r.len() > 2);
    let (pts, tris) = fill(&pen.rings);
    // rings wound with the letter on their left, so the sides know which way is out
    let mut rings = pen.rings;
    let hole = holes(&rings);
    for (r, h) in rings.iter_mut().zip(hole) {
        if (area(r) > 0.0) == h {
            r.reverse();
        }
    }
    let g = Arc::new(Glyph { advance: t.glyph_hor_advance(id).unwrap_or(0) as f32 / cap, pts, tris, rings });
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert((face, ch), g.clone());
    g
}

/// The glyph of a character; letters a font lacks fall back to the plain letter, then to a question mark.
fn glyph_id(t: &Ttf, ch: char) -> GlyphId {
    let plain = match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'É' | 'È' => 'E',
        'Ö' | 'Ø' => 'O',
        'Ü' => 'U',
        'Ä' | 'Å' => 'A',
        '\u{2019}' => '\'',
        '\u{2013}' | '\u{2014}' => '-',
        c => c,
    };
    t.glyph_index(ch).or_else(|| t.glyph_index(plain)).or_else(|| t.glyph_index('?')).unwrap_or(GlyphId(0))
}

fn kern(t: &Ttf, a: char, b: char) -> f32 {
    let (a, b) = (glyph_id(t, a), glyph_id(t, b));
    t.tables().kern.and_then(|k| k.subtables.into_iter().filter(|s| s.horizontal && !s.variable).find_map(|s| s.glyphs_kerning(a, b))).unwrap_or(0) as f32
}

/// (character, x of its origin) and the total width, in cap heights.
fn layout(text: &str, face: Face) -> (Vec<(char, f32)>, f32) {
    let (t, cap) = ttf(face);
    let mut x = 0.0;
    let mut out = vec![];
    let mut last = None;
    // (heavy letters cut from sheet stand further apart than printed ones, or a name runs together across the street)
    let apart = match face {
        Face::Fat => 0.08,
        Face::Deco => 0.04,
        // (narrow capitals run together across the street)
        Face::Condensed => 0.1,
        _ => 0.0,
    };
    for ch in text.chars() {
        if let Some(l) = last {
            x += kern(t, l, ch) / cap + apart;
        }
        out.push((ch, x));
        x += glyph(face, ch).advance;
        last = Some(ch);
    }
    (out, x)
}

/// The width of a line in metres, before any shrinking.
pub fn width(text: &str, face: Face, height: f32) -> f32 {
    layout(text, face).1 * height
}

/// Write a line of text. `o` is the point on its baseline that `align` names, `right` and `up` are unit vectors along
/// and across the line as the reader sees it, so the letters face `right x up`. Returns the width in metres.
pub fn write(k: &mut Kb, o: Vec3, right: Vec3, up: Vec3, t: &Text, m: &Mat) -> f32 {
    let (chars, w) = layout(t.text, t.face);
    if w <= 0.0 || t.height <= 0.0 {
        return 0.0;
    }
    let (mut sx, mut sy) = (t.height, t.height);
    if t.max_width > 0.0 && w * sx > t.max_width {
        sx = t.max_width / w;
        sy = (sx / 0.8).min(t.height);
    }
    let n = right.cross(up).normalize_or_zero();
    let x0 = match t.align {
        Align::Left => 0.0,
        Align::Centre => -w * 0.5,
        Align::Right => -w,
    };
    let at = |p: Vec2, x: f32, d: f32| o + right * ((x0 + x + p.x) * sx) + up * (p.y * sy) + n * d;
    // painted letters stand just clear of their board
    let front = t.depth.max(0.004);
    let wind = if m.tint { 1.0 } else { 0.0 };
    let mesh = &mut k.m;
    // (the edges of raised letters are darker than their faces, which keeps neighbours apart seen from the side)
    let mut vert = |mesh: &mut crate::treegen::Mesh, p: Vec3, nn: Vec3, uv: Vec2| mesh.vert_ex(p, nn, if nn == n { m.col } else { m.col * 0.25 }, wind, uv.to_array(), m.id, 1.0, m.layer >> 8, m.layer);
    for (ch, x) in chars {
        let g = glyph(t.face, ch);
        let base: Vec<u32> = g.pts.iter().map(|p| vert(mesh, at(*p, x, front), n, Vec2::new((x + p.x) * sx, p.y * sy))).collect();
        for q in &g.tris {
            mesh.tri(base[q[0] as usize], base[q[1] as usize], base[q[2] as usize]);
        }
        if t.depth <= 0.0 {
            continue;
        }
        for r in &g.rings {
            let mut run = 0.0;
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let e = b - a;
                let side = (right * (e.y / sy.max(1e-6)) - up * (e.x / sx.max(1e-6))).normalize_or_zero();
                let len = (e * Vec2::new(sx, sy)).length();
                let v = [(a, 0.0, run), (b, 0.0, run + len), (b, front, run + len), (a, front, run)].map(|(p, d, u)| vert(mesh, at(p, x, d), side, Vec2::new(u, d)));
                mesh.quad(v[0], v[1], v[2], v[3]);
                run += len;
            }
        }
    }
    w * sx
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789&'.,-/!?@%";

    #[test]
    fn letters_fill_their_outlines() {
        for (f, _) in FACES {
            for ch in ALL.chars() {
                let g = glyph(f, ch);
                let want: f32 = g.rings.iter().map(|r| area(r)).sum();
                let got: f32 = g.tris.iter().map(|t| (g.pts[t[1] as usize] - g.pts[t[0] as usize]).perp_dot(g.pts[t[2] as usize] - g.pts[t[0] as usize]) * 0.5).sum();
                assert!((want - got).abs() < 0.03 * want.max(0.05), "{f:?} '{ch}': outline {want:.4}, triangles {got:.4}");
            }
        }
    }

    #[test]
    fn a_line_fits_its_board_and_faces_the_reader() {
        let mut k = Kb::default();
        let m = Mat::new(super::super::kit::M_PAINT, [1.0; 3]);
        let w = write(&mut k, Vec3::ZERO, Vec3::X, Vec3::Y, &Text::new("Northwind Air Cargo", Face::Sans, 0.5).fit(3.0).raised(0.05), &m);
        assert!((w - 3.0).abs() < 1e-3, "{w}");
        let (lo, hi) = k.m.bounds();
        assert!(lo.x > -1.6 && hi.x < 1.6 && lo.y > -0.2 && hi.y < 0.6 && hi.z <= 0.0501, "{lo} {hi}");
        for t in k.m.indices.chunks(3) {
            let v = [0, 1, 2].map(|i| &k.m.vertices[t[i] as usize]);
            let p = v.map(|v| Vec3::from(v.pos));
            let n = (p[1] - p[0]).cross(p[2] - p[0]);
            let packed = v[0].normal;
            let vn = Vec3::from([packed, packed >> 8, packed >> 16].map(|b| (b & 255) as u8 as i8 as f32));
            assert!(n.length() < 1e-9 || n.dot(vn) > 0.0, "a face is wound against its normal");
        }
        assert!(k.m.triangles() < 6000, "{} triangles", k.m.triangles());
    }

    #[test]
    fn faces_follow_the_centuries() {
        assert_eq!(face_for(100, "mediterranean", "shop", 1), Face::Roman);
        assert_eq!(face_for(1350, "western_europe", "shop", 1), Face::Blackletter);
        assert_eq!(face_for(2025, "north_america", "wayfinding", 5), Face::Sans);
        assert_eq!(face_for(1935, "western_europe", "freight", 5), Face::Condensed);
    }
}
