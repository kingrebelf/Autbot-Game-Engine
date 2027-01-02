//! What a person wears, layer by layer: which pattern each garment is cut to (tailor.rs), what it is made of
//! (fabric.rs), and what is sewn on it (trim.rs). Shoes, caps and hard hats are the packed models (wear.rs `put_on`);
//! other hats are made here.
//!
//! The order is from the skin outwards. Every layer hangs on the ones under it, and what it covers is taken out of
//! them, so nothing can come through when the body moves.

use super::cut::{self, Cloth, Cv, Zone};
use super::drape::Hand;
use super::fabric::{self, Stuff};
use super::pack::pack;
use super::profile::{Garment, Resolved, Rng};
use super::rig::{sstep, W};
use super::tailor::{self, Made, Pattern, Sheet};
use super::trim::{self, Bit, Collar, Flat};
use super::wear::{dyed, tint_for, Look, Wardrobe};
use super::{Mat, Piece};
use glam::{Vec2, Vec3};

/// How finely a detail level is made: the vertices of a garment, whether small things (buttons, pockets) are there.
#[derive(Clone, Copy)]
struct Fine {
    count: f32,
    small: bool,
    cols: usize,
    rounds: usize,
}

/// A garment being made: its cloth and everything sewn on it.
struct Sewn {
    piece: Piece,
    /// parts of other stuff or colour
    extra: Vec<Piece>,
    cover: Vec<bool>,
    /// base height of its lower edge: what hangs out below it stays
    hem: f32,
    /// itself as it hangs, for a belt to go round
    made: Option<Made>,
}

pub fn stuff_of(g: &Garment, usual: &str, sheet: &Sheet) -> Stuff {
    let kind = if !g.fabric.is_empty() { g.fabric.as_str() } else { match g.pattern.as_str() { "denim" => "denim", "knit" if g.kind != "shirt" => "knit", _ => usual } };
    Stuff::new(kind, &g.pattern, g.pattern_color, [sheet.w * 0.1, sheet.h * 0.1])
}

/// The dye of a garment whose picture is `cut`.
fn dye(cut: &str, color: [f32; 3]) -> Look {
    if cut.is_empty() {
        return Look { tint: color, ..Default::default() };
    }
    let tex = format!("cut_{cut}");
    Look { tint: tint_for(&tex, color), nor: format!("{tex}_n"), tex }
}

/// A small part of its own colour and stuff, uvs in decimetres.
fn part(name: &str, mat: Mat, color: [f32; 3], stuff: Option<Stuff>, b: Bit) -> Piece {
    let mut p = Piece::new(name, mat);
    p.tint = color;
    p.stuff = stuff.map(|s| Stuff { span: [0.1, 0.1], ..s });
    tailor::sew(&mut p, b, None);
    p
}
fn cloth(k: &str) -> Mat {
    Mat::Cloth(k.into())
}
fn solid(k: &str, rough: f32) -> Mat {
    Mat::Plain(k.into(), rough)
}

/// How a kind of garment is cut and made up.
#[derive(Clone, Default)]
struct Style {
    pat: Pattern,
    /// its picture (fabric.rs), its usual stuff
    cut: &'static str,
    stuff: &'static str,
    collar: Option<Collar>,
    /// buttons down the front: from, to (base height), how many; the front's strip stands off the cloth
    buttons: Option<(f32, f32, usize)>,
    lapel: bool,
    /// patch or flap pockets: place across and up (dm), size, flap
    pockets: Vec<([f32; 2], [f32; 2], bool)>,
    /// an edging: how wide
    edging: f32,
    thick: f32,
    /// how many vertices, against a plain top
    share: f32,
}

fn hand(stiff: f32) -> Hand {
    Hand { stiff, rounds: 90, gap: 0.0025, grip: 0.45, wraps: false, bare: false }
}

fn style(k: &str, man: bool, year: f32, rng: &mut Rng) -> Style {
    let mut j = |s: f32| (rng.f() - 0.5) * 2.0 * s;
    let shirt_collar = Collar { stand: [0.40, 0.30], fall: [0.46, 0.68], open: 0.012, spread: 0.48, thick: 0.0014, puff: 0.0016, steep: 0.74, hood: false };
    let wide = |a: f32, b: f32| if man { a } else { b };
    let top = Pattern::default();
    let full = 1.0f32;
    match k {
        "tshirt" => Style {
            pat: Pattern { neck: [0.70, 0.14 + j(0.05), 0.0], sleeve: 1.5 + j(0.2), hem: fabric::HEM_TEE, ease: wide(0.13, 0.09) + j(0.04), fall: wide(0.30, 0.42), hug: wide(0.12, 0.30), arm_r: [0.0, 0.82 + j(0.08), 0.8], slack: [0.05, 0.0, 0.05], ..top },
            cut: "tee", stuff: "jersey", thick: 0.0016, share: full,
            collar: Some(Collar { stand: [0.19, 0.19], fall: [0.0; 2], open: 0.0, spread: 0.0, thick: 0.0024, puff: -0.0012, steep: 0.0, hood: false }),
            ..Default::default()
        },
        "polo" => Style {
            pat: Pattern { neck: [0.67, 0.08, 0.0], sleeve: 1.55, hem: fabric::HEM_TEE, ease: wide(0.13, 0.09), fall: wide(0.28, 0.40), hug: 0.18, arm_r: [0.0, 0.84, 0.8], slack: [0.05, 0.0, 0.05], ..top },
            cut: "tee", stuff: "jersey", thick: 0.0016, share: full, collar: Some(Collar { stand: [0.24, 0.18], fall: [0.42, 0.55], spread: 0.12, open: 0.18, thick: 0.0020, puff: 0.0006, steep: 0.6, hood: false }),
            buttons: Some((5.0, 4.1, 3)), ..Default::default()
        },
        "shirt" | "blouse" => {
            let blouse = k == "blouse";
            Style {
                pat: Pattern { neck: [if blouse { 0.72 } else { 0.63 }, if blouse { 0.07 } else { 0.03 }, if blouse { 0.9 } else { 0.0 }], sleeve: 4.55, hem: 0.0, ease: if blouse { 0.13 } else { wide(0.13, 0.09) }, fall: wide(0.26, 0.38), hug: if blouse { 0.2 } else { wide(0.1, 0.25) }, arm_r: if blouse { [0.0, 0.66, 0.54] } else { [0.0, 0.55, 0.47] }, slack: [0.07, 0.0, 0.05], ..top },
                cut: "shirt", stuff: if blouse { "satin" } else { "cotton" }, thick: 0.0012, share: full, collar: (!blouse).then_some(shirt_collar), buttons: Some((if blouse { 4.4 } else { 5.15 }, 0.0, if blouse { 5 } else { 7 })), edging: if blouse { 0.22 } else { 0.0 },
                pockets: if !blouse && j(1.0) > 0.0 { vec![([1.15, 3.95], [0.95, 1.05], false)] } else { vec![] }, ..Default::default()
            }
        }
        "chemise" => Style {
            // a loose linen shirt gathered at the neck and wrists: under everything for six hundred years
            pat: Pattern { neck: [0.78, 0.14, 0.75], sleeve: 4.5, hem: -1.2, ease: 0.34, fall: 0.02, arm_r: [0.0, 0.98, 0.72], slack: [0.16, 0.0, 0.07], flare: 0.2, ..top },
            cut: "tunic", stuff: "linen", thick: 0.0014, share: full, collar: Some(Collar { stand: [0.24, 0.16], fall: [0.0; 2], open: 0.35, spread: 0.0, thick: 0.0018, puff: 0.001, steep: 0.0, hood: false }), ..Default::default()
        },
        "sweater" | "turtleneck" => {
            let roll = k == "turtleneck";
            Style {
                pat: Pattern { neck: [if roll { 0.64 } else { 0.72 }, 0.09, 0.0], sleeve: 4.68, hem: fabric::HEM_KNIT, ease: 0.15, fall: wide(0.24, 0.36), hug: wide(0.10, 0.2), arm_r: [0.0, 0.60, 0.42], tube: 0.45, slack: [0.045, 0.0, 0.045], tuck: true, band: [0.10, 0.6], ..top },
                cut: "knitwear", stuff: "knit", thick: 0.0040, share: full,
                collar: Some(if roll { Collar { stand: [0.85, 0.72], fall: [0.72, 0.62], open: 0.0, spread: 0.0, thick: 0.0035, puff: 0.0025, steep: 1.0, hood: false } } else { Collar { stand: [0.29, 0.24], fall: [0.0; 2], open: 0.0, spread: 0.0, thick: 0.0045, puff: -0.001, steep: 0.0, hood: false } }), ..Default::default()
            }
        }
        "hoodie" => Style {
            pat: Pattern { neck: [0.76, 0.10, 0.0], sleeve: 4.7, hem: fabric::HEM_HOODIE, ease: 0.20, fall: 0.16, arm_r: [0.0, 0.68, 0.45], tube: 0.7, slack: [0.055, 0.0, 0.05], tuck: true, band: [0.10, 0.6], ..top },
            cut: "hoodie", stuff: "jersey", thick: 0.0036, share: full,
            collar: Some(Collar { stand: [0.52, 0.12], fall: [2.1, 0.16], open: 0.0, spread: 0.0, thick: 0.0045, puff: 0.014, steep: 0.92, hood: true }),
            pockets: vec![([0.0, 1.38], [2.9, 1.42], false)], ..Default::default()
        },
        "cardigan" => Style {
            pat: Pattern { neck: [0.86, 0.08, 1.9], sleeve: 4.6, hem: -0.25, ease: 0.15, fall: 0.22, arm_r: [0.0, 0.62, 0.45], slack: [0.05, 0.0, 0.06], open: Some([3.75, -9.0, 0.03, 0.55 + j(0.35)]), ..top },
            cut: "knitwear", stuff: "knit", thick: 0.0038, share: full, edging: 0.30, pockets: vec![([1.75, 0.75], [1.15, 1.15], false)], ..Default::default()
        },
        "waistcoat" => Style {
            pat: Pattern { neck: [0.90, 0.05, if year < 1830.0 { 0.9 } else { 2.1 }], hem: if year < 1800.0 { -0.9 } else { 0.42 }, sleeve: 0.0, ease: 0.10, fall: 0.55, hug: 0.35, slack: [0.0, 0.0, 0.01], ..top },
            cut: "suit", stuff: "twill", thick: 0.0028, share: 0.8, buttons: Some((if year < 1830.0 { 4.6 } else { 3.3 }, 0.95, if year < 1830.0 { 9 } else { 5 })), edging: 0.0, pockets: vec![([1.35, 1.55], [0.85, 0.22], true)], ..Default::default()
        },
        "jacket" => Style {
            pat: Pattern { neck: [0.76, 0.06, 0.0], sleeve: 4.62, hem: fabric::HEM_JACKET, ease: 0.17, fall: 0.18, arm_r: [0.0, 0.56, 0.49], tube: 0.80, slack: [0.05, 0.0, 0.05], open: Some([5.7, -9.0, 0.25, 0.75 + j(0.2)]), ..top },
            cut: "jacket", stuff: "twill", thick: 0.0032, share: 1.1, collar: Some(Collar { stand: [0.32, 0.14], fall: [0.52, 0.62], open: 0.14, spread: 0.22, thick: 0.0030, puff: 0.001, steep: 0.62, hood: false }), edging: 0.26,
            pockets: vec![([1.75, 3.9], [1.15, 0.42], true)], ..Default::default()
        },
        "suit" => Style {
            pat: Pattern { neck: [0.71, 0.02, 0.0], sleeve: 4.48, hem: -0.50, ease: 0.10, fall: wide(0.62, 0.72), hug: wide(0.40, 0.5), arm_r: [0.0, 0.57, 0.46], tube: 0.8, slack: [0.035, 0.0, 0.02], open: Some([5.7, 2.15, 0.78, 0.02]), away: Some([1.0, 0.72]), flare: 0.05, ..top },
            cut: "suit", stuff: "twill", thick: 0.0034, share: 1.15, lapel: true, buttons: Some((2.0, 1.1, 2)), collar: Some(Collar { stand: [0.36, 0.22], fall: [0.50, 0.52], open: 0.80, spread: 0.0, thick: 0.0030, puff: 0.0005, steep: 0.55, hood: false }),
            pockets: vec![([1.75, 0.55], [1.45, 0.50], true), ([1.45, 4.0], [0.95, 0.22], true)], ..Default::default()
        },
        "coat" | "frock_coat" => {
            let frock = k == "frock_coat";
            Style {
                pat: Pattern { neck: [0.74, 0.02, 0.0], sleeve: 4.58, hem: if frock { -3.3 } else { -3.0 + j(0.8) }, ease: if frock { 0.16 } else { 0.18 }, fall: if frock { 0.55 } else { 0.24 }, hug: if frock { 0.3 } else { 0.12 }, arm_r: [0.0, 0.68, 0.56], tube: 0.8, slack: [0.07, 0.0, 0.02], open: Some([5.7, if frock && year < 1800.0 { -9.0 } else { 1.9 }, 0.78, 0.03]), flare: if frock { 0.9 } else { 0.35 }, swing: 0.85, ..top },
                cut: "coat", stuff: "wool", thick: 0.0042, share: 1.35, lapel: !(frock && year < 1800.0), buttons: Some(if frock && year < 1800.0 { (4.9, 0.8, 9) } else { (1.75, 0.0, 3) }), collar: Some(Collar { stand: [0.40, 0.24], fall: if frock && year < 1800.0 { [0.12, 0.12] } else { [0.62, 0.62] }, open: 0.92, spread: 0.0, thick: 0.0040, puff: 0.001, steep: 0.55, hood: false }),
                pockets: vec![([1.85, 0.35], [1.5, 0.55], true)], ..Default::default()
            }
        }
        "vest" => Style {
            pat: Pattern { neck: [0.86, 0.10, 1.2], sleeve: 0.0, hem: -0.2, ease: 0.27, fall: 0.10, slack: [0.0, 0.0, 0.03], open: Some([4.6, -9.0, 0.09, 0.20]), ..top },
            cut: "", stuff: "jersey", thick: 0.0020, share: 0.7, edging: 0.14, ..Default::default()
        },
        // --- from the hips down
        "trousers" | "chinos" | "jeans" | "joggers" | "leggings" | "hose" | "breeches" | "shorts" | "overalls" => {
            let (cut, stuff, r, slack, ease, stop, thick) = match k {
                "jeans" => ("jeans", "denim", if man { [0.95, 0.70, 0.62] } else { [0.91, 0.62, 0.54] }, 0.045, 0.045, -7.45, 0.0026),
                "overalls" => ("jeans", "denim", [1.12, 0.92, 0.84], 0.05, 0.12, -7.4, 0.0026),
                "chinos" => ("chinos", "twill", if man { [0.97, 0.70, 0.60] } else { [0.93, 0.64, 0.53] }, 0.04, 0.07, -7.4, 0.0022),
                "joggers" => ("joggers", "jersey", [1.02, 0.86, 0.62], 0.10, 0.12, -7.3, 0.0030),
                // (they end above the shoe: further down they lay over it, and the shoe came through)
                "leggings" => ("", "jersey", [0.0; 3], 0.0, 0.012, if year < 1960.0 { -7.25 } else { -6.85 }, 0.0012),
                "hose" => ("", "wool", [0.0; 3], 0.012, 0.03, -7.5, 0.0016),
                "breeches" => ("breeches", "twill", [1.12, 0.80, 0.62], 0.06, 0.14, -4.3, 0.0026),
                "shorts" => ("chinos", "twill", if man { [1.06, 0.93, 0.93] } else { [0.99, 0.83, 0.83] }, 0.05, 0.07, -2.9 + j(0.5), 0.0022),
                _ => ("trousers", "twill", if (1925.0..1957.0).contains(&year) { [1.18, 1.02, 0.95] } else if (1967.0..1980.0).contains(&year) { [0.98, 0.76, 1.05] } else if man { [1.01, 0.76, 0.67] } else { [0.97, 0.70, 0.62] }, 0.032, 0.08, -7.45, 0.0022),
            };
            let high = if (1830.0..1960.0).contains(&year) || k == "breeches" { 2.1 } else { 1.75 };
            Style {
                pat: Pattern { waist: if k == "hose" { 1.5 } else { high }, leg: Some(stop), ease, fall: 0.5, hug: if ease < 0.05 { 0.85 } else { 0.35 }, leg_r: r, slack: [0.0, slack, 0.01], tuck: false, ..top },
                cut, stuff, thick, share: 0.95, ..Default::default()
            }
        }
        "skirt" => Style {
            pat: Pattern { waist: 1.85, hem: if year < 1915.0 { -7.6 } else if year < 1926.0 { -4.6 } else if year < 1965.0 { -4.7 } else { -2.9 + j(0.9) }, ease: 0.03, fall: 0.5, hug: 0.6, flare: if year < 1915.0 { 2.5 } else if (1946.0..1965.0).contains(&year) { 2.6 } else { 0.7 }, gather: if year < 1965.0 { 14.0 } else { 7.0 }, slack: [0.0; 3], swing: 0.95, ..top },
            cut: "", stuff: "twill", thick: 0.0018, share: if year < 1965.0 { 1.3 } else { 0.9 }, ..Default::default()
        },
        // --- in one piece, or of another time
        "dress" => {
            let t20 = (1919.0..1932.0).contains(&year);
            let t50 = (1938.0..1965.0).contains(&year);
            Style {
                pat: Pattern { neck: [if t20 { 0.92 } else { 0.95 }, 0.35, if t50 { 0.8 } else { 0.0 }], sleeve: if t20 { 0.55 } else { 0.9 + j(0.5) }, hem: if t20 { -4.0 } else if t50 { -4.6 } else { -3.1 + j(0.7) }, ease: if t20 { 0.22 } else { 0.07 }, fall: if t20 { 0.0 } else { 0.65 }, hug: if t20 { 0.0 } else { 0.45 }, arm_r: [0.0, 0.8, 0.8], flare: if t20 { 0.45 } else if t50 { 2.3 } else { 1.2 }, gather: if t20 { 0.0 } else { 11.0 }, slack: [0.03, 0.0, 0.01], swing: 0.95, ..top },
                cut: if t20 { "gown" } else { "gown" }, stuff: "cotton", thick: 0.0014, share: 1.35, edging: 0.10, ..Default::default()
            }
        }
        "gown" => {
            // a long dress with a fitted body: from the high middle ages to 1914, the skirt's width follows the time
            let (flare, gather) = if year < 1500.0 { (1.9, 9.0) } else if year < 1700.0 { (3.2, 14.0) } else if year < 1795.0 { (4.2, 16.0) } else if year < 1825.0 { (1.3, 10.0) } else if year < 1870.0 { (5.2, 18.0) } else { (2.6, 12.0) };
            let square = (1500.0..1830.0).contains(&year);
            Style {
                pat: Pattern { neck: [if square { 1.02 } else if year < 1500.0 { 0.92 } else { 0.70 }, if square { 0.55 } else { 0.2 }, 0.0], sleeve: if (1700.0..1830.0).contains(&year) { 2.7 } else { 4.5 }, hem: -7.75, ease: 0.035, fall: 0.9, hug: 0.55, arm_r: if (1890.0..1900.0).contains(&year) { [1.4, 0.75, 0.45] } else { [0.0, 0.62, 0.46] }, flare, gather, slack: [0.05, 0.0, 0.0], swing: 0.85, hand: Hand { rounds: 110, ..hand(0.4) }, ..top },
                cut: "gown", stuff: if year < 1500.0 { "wool" } else { "cotton" }, thick: 0.0020, share: 2.0, edging: if year < 1500.0 { 0.16 } else { 0.20 }, buttons: (year >= 1830.0).then_some((5.1, 1.9, 9)), ..Default::default()
            }
        }
        "tunic" => Style {
            pat: Pattern { neck: [0.86, 0.12, 0.45], sleeve: if year < 500.0 { 1.7 } else { 4.4 }, hem: if year < 500.0 { -3.0 } else { -2.7 + j(0.5) }, ease: 0.28, fall: 0.03, arm_r: if year < 500.0 { [0.0, 1.15, 1.1] } else { [0.0, 0.90, 0.60] }, slack: [0.08, 0.0, 0.03], flare: 0.8, swing: 0.92, ..top },
            cut: "tunic", stuff: "linen", thick: 0.0022, share: 1.35, edging: 0.22, ..Default::default()
        },
        "robe" | "kimono" => {
            let k = k == "kimono";
            Style {
                pat: Pattern { neck: [0.84, 0.06, if k { wide(WRAP[0], WRAP[1]) } else { 0.5 }], sleeve: if k { 4.2 } else { 4.4 }, hem: -7.3, ease: 0.26, fall: 0.06, arm_r: if k { [1.1, 1.05, 1.15] } else { [1.0, 1.05, 1.15] }, bag: if k { 1.5 } else { 0.0 }, slack: [0.03, 0.0, 0.02], flare: if k { 0.15 } else { 1.3 }, swing: 0.85, hand: hand(0.35), ..top },
                cut: "tunic", stuff: if k { "cotton" } else { "wool" }, thick: 0.0026, share: 1.9, edging: if k { 0.55 } else { 0.24 }, ..Default::default()
            }
        }
        "tech_jacket" => Style {
            // (the near future: technical cloth, clean seams, a stand collar)
            pat: Pattern { neck: [0.74, 0.08, 0.0], sleeve: 4.6, hem: -0.45, ease: 0.14, fall: 0.35, hug: 0.2, arm_r: [0.0, 0.70, 0.52], slack: [0.09, 0.0, 0.04], open: Some([5.7, 4.2, 0.10, 0.02]), ..top },
            cut: "jacket", stuff: "satin", thick: 0.0026, share: 1.1, collar: Some(Collar { stand: [0.62, 0.50], fall: [0.0; 2], open: 0.16, spread: 0.0, thick: 0.0032, puff: 0.001, steep: 0.0, hood: false }), edging: 0.10, pockets: vec![([1.2, 3.9], [1.0, 0.16], true)], ..Default::default()
        },
        _ => Style { pat: top, cut: "tee", stuff: "jersey", thick: 0.0016, share: 1.0, ..Default::default() },
    }
}

/// The cloth of the bands round the neck of kimonos.
const BANDS: [[f32; 3]; 4] = [[0.016, 0.016, 0.018], [0.56, 0.52, 0.44], [0.020, 0.025, 0.040], [0.60, 0.57, 0.50]];

/// How deep a kimono's two fronts cross below the throat (dm; men, women).
const WRAP: [f32; 2] = [1.35, 1.25];

/// What makes a kimono one: its left front lies over the right. The band of the neck's left edge runs on over the other to
/// the side of the sash (first), and below that the front's own edge goes down to the hem (second). Without them it was a
/// jumper with a bib.
fn crossed(flat: &Flat, neck: [f32; 3], wide: f32, hem: f32, fine: Fine) -> (Bit, Bit) {
    let tip = Vec2::new(0.0, 5.55 - neck[2]);
    let way = Vec2::new(-neck[0] * 0.92, -neck[2]).normalize();
    let side = Vec2::new(-way.y, way.x);
    let (from, to) = (if fine.small { -0.5 } else { 0.12 - (neck[0] * 0.92).hypot(neck[2]) }, (tip.y - 2.85) / -way.y);
    let off = if fine.small { 0.0 } else { 0.0085 };
    // (side by side and laid flat the two filled the whole neck like a bib)
    let wide = if fine.small { wide } else { wide * 0.74 };
    let (nu, nv) = if fine.small { (6, 24) } else { (2, 12) };
    let mut band = flat.patch(
        nu, nv,
        |s, t| {
            let along = from + (to - from) * t;
            // (it widens out from under the edge of the neck: cut off square there, its end was a step)
            let q = tip + way * along + side * if fine.small { wide * s * (0.12 + 0.88 * sstep(from, 0.1, along)) } else { 0.04 + (wide - 0.04) * s };
            cut::front(q.x, q.y)
        },
        // (out of the band round the neck, and in under the sash)
        |s, t| off + 0.0046 + 0.0022 * sstep(0.0, 0.14, t) * (1.0 - 0.35 * s),
    );
    if !fine.small {
        // (of few triangles the band sewn on along the neck's own edge had teeth in front: there both sides are laid on
        // straight, the right one in under the left)
        band.add(flat.patch(
            2, 7,
            |s, t| {
                let q = tip + way * (from + (0.25 - from) * t) + side * (0.04 + (wide - 0.04) * s);
                cut::front(-q.x, q.y)
            },
            |_, _| off + 0.0016,
        ));
    }
    let low = hem + 0.03;
    let edge = flat.patch(
        3, if fine.cols > 40 { 60 } else { 40 },
        |s, t| cut::front(-1.05 - 0.25 * t + 0.20 * s, 1.95 + (low - 1.95) * t),
        // (only the edge itself shows: the rest goes down into the front it belongs to)
        |s, _| 0.0080 * (1.0 - s).powi(2) - 0.0040,
    );
    (band, edge)
}

/// Zones for the flat view of a garment's front, back and what hangs from them.
fn trunk(z: Zone, b: Vec3) -> Option<Zone> {
    (z == Zone::Torso || b.y > 0.0 && cut::arm(b) <= 0.0).then_some(Zone::Torso)
}

/// Cut, hang and sew one garment, and put it on.
/// (`alone`: nothing is worn over it)
fn make(ward: &mut Wardrobe, g: &Garment, st: &Style, fine: Fine, tucked: Option<f32>, alone: bool, r: &Resolved) -> Sewn {
    let k = g.kind.as_str();
    let mut pat = st.pat.clone();
    let sheet = if st.cut.is_empty() { tailor::LONG } else { fabric::sheet(st.cut) };
    let mut stuff = stuff_of(g, st.stuff, &sheet);
    stuff.design = if (11..=16).contains(&stuff.pattern) {
        ((r.seed ^ (r.seed >> 7)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 41) as u32 & 63
    } else {
        fabric::worn_as(g, &r.clothing)
    };
    pat.hand.stiff = stuff.stiff();
    // (a child's arms are thinner for their length)
    let slim = (0.68 + 0.021 * r.age).min(1.0);
    pat.arm_r = [pat.arm_r[0], pat.arm_r[1] * 0.82 * slim, pat.arm_r[2] * 0.86 * slim];
    pat.hand.rounds = (pat.hand.rounds * fine.rounds / 90).max(24);
    pat.hand.bare = pat.sleeve <= 0.0 && pat.waist > 6.0;
    pat.hand.gap = 0.0012 + st.thick * 0.5;
    if !fine.small && matches!(super::profile::slot(k), "mid" | "outer") {
        // (large triangles need more room over the layer below)
        pat.ease += 0.06;
        pat.hand.gap += 0.003;
    }
    if let Some(waist) = tucked {
        pat.hem = waist - 0.24;
        pat.flare = 0.0;
        pat.tuck = true;
        // (flat under the waistband, full above it)
        pat.band = [0.34, 1.0];
        if alone {
            // (pulled up a little as it is worn: it stands out over the waistband and falls back on it)
            pat.band[0] = 0.30;
            pat.full = 0.24;
            pat.ease += 0.09;
            pat.fall *= 0.5;
            pat.hug = 0.0;
            pat.slack[2] = pat.slack[2].max(0.085);
        } else {
            pat.ease *= 0.75;
        }
    }
    if pat.leg.is_some() && pat.waist < 6.0 && pat.cinch == 0.0 {
        // (a waistband is as wide as the waist, whatever the legs are cut to)
        pat.cinch = pat.waist;
        // (a bib goes on straight from the edge)
        pat.dip = if k == "overalls" { 0.0 } else { 0.10 };
        if alone {
            // (its edge lies under the shirt that hangs over it)
            pat.waist -= 0.05;
        }
    }
    ward.stand();
    let mut m = tailor::make(ward, &pat, (fine.count * st.share) as usize, r.seed ^ k.len() as u64 * 7919);
    ward.wore(&m, tucked.map_or(-9.0, |w| w + 0.02));
    let legs = pat.leg.is_some();
    let skirt = (pat.gather > 0.0).then(|| {
        // the width of the hem, in whole turns of the stuff
        let low: Vec<Vec3> = m.cloth.v.iter().filter(|v| v.hang > 0.0 && v.b.y < pat.hem + 0.3).map(|v| v.p).collect();
        let r = low.iter().map(|p| p.x.hypot(p.z - 0.35 * ward.body.unit)).sum::<f32>() / low.len().max(1) as f32;
        (r * std::f32::consts::TAU / ward.body.unit).round().max(8.0)
    });
    // --- flat pieces are laid on before the edges are turned in
    let color = g.color;
    let trim_color = if st.edging > 0.0 && !matches!(k, "cardigan" | "jacket" | "dress" | "blouse" | "gown" | "vest" | "tech_jacket") { g.pattern_color } else { color };
    // (a kimono's band is of another cloth, dark against wear or the pale one of what is under it: dyed like the rest, it did
    // not show a few metres off, and the kimono was a jumper again)
    let trim_color = if k == "kimono" && g.pattern_color == super::profile::pattern_color(&g.pattern, g.color, 0.0) { BANDS[(r.seed >> 5) as usize % BANDS.len()] } else { trim_color };
    let (mut own, mut matched) = (Bit::default(), Bit::default());
    let mut other: Vec<Piece> = vec![];
    let mut edging = false;
    if fine.cols > 12 || matches!(k, "suit" | "coat" | "overalls" | "vest" | "kimono") {
        let flat = Flat::new(&m, trunk);
        let nv = if fine.cols > 40 { 22usize } else if fine.small { 14 } else { 6 };
        if st.edging > 0.0 && (fine.small || k == "kimono") {
            let front = pat.open;
            let mut edge = trim::facing(
                &m,
                |v| {
                    let neck = tailor::neck_field(v.b, pat.neck).abs() < 0.03;
                    let opening = front.is_some_and(|o| v.b.z > 0.2 && v.b.x.abs() < o[2].max(o[3]) + 0.04 && v.b.y < o[0] + 0.05 && v.hang < 9.0) && v.b.y > pat.hem + 0.02;
                    let hem = matches!(k, "tunic" | "robe") && (v.b.y - pat.hem).abs() < 0.03;
                    (neck && st.collar.is_none()) || opening || hem
                },
                // (a wide band bends over the top of the shoulder: in few columns the cloth under it came through there)
                // (a kimono's stands at the nape as a strip two fingers wide: as wide as in front it lay on the back like a bib)
                |v| st.edging * if k == "kimono" { 1.0 - 0.46 * sstep(0.55, -0.25, v.b.z) } else { 1.0 }, if fine.small { (st.edging / if st.edging > 0.4 { 0.07 } else { 0.14 }).ceil() as usize } else { 3 }, 0.0014 + st.thick * if !fine.small { 2.0 } else if st.edging > 0.4 { 1.3 } else { 0.55 },
            );
            if k == "kimono" {
                let (band, front) = crossed(&flat, pat.neck, st.edging, pat.hem, fine);
                edge.add(band);
                if fine.small {
                    own.add(front);
                }
            }
            if trim_color == color {
                own.add(edge);
            } else {
                let design = if k == "kimono" { fabric::AS_IT_IS } else { stuff.design };
                other.push(part(k, cloth(k), trim_color, Some(Stuff { pattern: 0, design, ..stuff }), edge));
                edging = true;
            }
        }
        if matches!(k, "suit" | "coat" | "jacket") && fine.cols > 12 {
            own.add(trim::armholes(&m));
        }
        if st.lapel {
            let open = pat.open.unwrap_or([5.7, 2.1, 0.78, 0.0]);
            let low = open[1].max(1.0) + 0.04;
            let notched = fine.cols > 12;
            own.add(trim::facing(
                &m,
                |v| v.b.z > 0.35 && v.b.y > low && v.b.y < 5.66 && v.b.x.abs() < open[2] + 0.1 && v.hang == 0.0 && tailor::neck_field(v.b, pat.neck) > 0.02,
                move |v| {
                    // (the notch: the collar's end and the lapel's top edge run apart, with the front of the coat between them)
                    if notched && v.b.y > 5.00 {
                        let y = v.b.y;
                        return if y < 5.09 { 0.80 - 0.37 * (y - 5.00) / 0.09 } else if y < 5.23 { 0.43 + 0.15 * (y - 5.09) / 0.14 } else { 0.58 - 0.18 * ((y - 5.23) / 0.3).min(1.0) };
                    }
                    // from the notch, where it is widest, a long curve down to the button
                    let t = ((5.05 - v.b.y) / (5.05 - low)).clamp(0.0, 1.0);
                    if v.b.y > 5.05 { 0.40 } else { 0.80 * (1.0 - t.powf(1.8)) + 0.03 }
                },
                if fine.cols > 12 { 5 } else { 2 },
                0.0056,
            ));
        }
        if let Some((a, z, n)) = st.buttons
            && fine.small
        {
            let double = k == "coat" && r.sex >= 0.5 && r.seed % 3 == 0;
            let plain = !matches!(k, "gown" | "waistcoat" | "coat" | "suit" | "frock_coat");
            let low = if let Some(w) = tucked { w - 0.16 } else if k == "gown" { z - 0.1 } else if let Some([y, _]) = pat.away { y + 0.02 } else if pat.hem > z { pat.hem + 0.02 } else if k == "polo" { z - 0.15 } else { pat.hem.max(-6.0) + 0.01 };
            if pat.open.is_none() || st.lapel {
                let w = if plain { 0.17 } else { 0.02 };
                let mut from = if st.lapel { a + 0.12 } else { a + 0.22 };
                if k == "shirt" {
                    // (right up to the neckline, under the collar: a strip that ends below it is a torn tab)
                    let on = |v: f32| [-0.04, 0.0, 0.04].iter().all(|&u| flat.at(Vec2::from(cut::front(u, v))).is_some_and(|p| flat.at(Vec2::from(cut::front(u, v - 0.06))).is_some_and(|q| (p.p - q.p).length() > 0.003)));
                    while from < a + 0.7 && on(from + 0.03) {
                        from += 0.03;
                    }
                }
                // (where the neckline narrows the front, the strip narrows with it)
                let broad: Vec<f32> = (0..=40).map(|i| {
                    let v = from - i as f32 * 0.02;
                    (1..=6).rev().map(|k| w * k as f32 / 6.0).find(|&u| [-u, u].iter().all(|&u| flat.at(Vec2::from(cut::front(u, v))).is_some())).unwrap_or(w / 6.0)
                }).collect();
                let broad = |v: f32| {
                    let x = ((from - v) / 0.02).clamp(0.0, 39.99);
                    broad[x as usize] + (broad[x as usize + 1] - broad[x as usize]) * x.fract()
                };
                // the front edge that lies on top, and its strip
                (if matches!(k, "shirt" | "polo") { &mut matched } else { &mut own }).add(flat.patch(if plain { 4 } else { 3 }, nv * 2, |s, t| cut::front(if plain { (s - 0.5) * 2.0 * broad(from + (low - from) * t) } else { -0.10 + s * 0.35 }, from + (low - from) * t), |s, t| {
                    if plain {
                        return 0.0011;
                    }
                    // (only its edge shows: to the side and at both ends it goes down into the front it is a part of. Standing
                    // off all round it was a tab sewn on)
                    let ends = sstep(0.0, 0.10, t) * sstep(0.0, 0.06, 1.0 - t);
                    0.0056 * (1.0 - s).powi(2) * ends - 0.0030
                }));
            }
            let (size, c) = match k {
                "coat" | "frock_coat" => (0.0105, if year_brass(r) { [0.75, 0.55, 0.25] } else { [0.03, 0.028, 0.026] }),
                "suit" => (0.0095, color.map(|x| x * 0.45 + 0.008)),
                "waistcoat" => (0.0070, if year_brass(r) { [0.75, 0.55, 0.25] } else { color.map(|x| x * 0.4 + 0.01) }),
                _ => (0.0055, if color.iter().sum::<f32>() > 0.9 { [0.72, 0.70, 0.66] } else { color.map(|x| x * 0.5 + 0.02) }),
            };
            // (horn and mother of pearl, hardly the colour of the cloth: residents wear the same shirt in other dyes, and a grey
            // one had red buttons)
            let c = if year_brass(r) { c } else { c.map(|x| x * 0.15 + 0.85 * (0.2 * c[0] + 0.7 * c[1] + 0.1 * c[2])) };
            let mut b = Bit::default();
            for i in 0..n {
                let v = a + (z - a) * i as f32 / (n - 1).max(1) as f32;
                if v < low + 0.05 {
                    continue;
                }
                let u = if pat.open.is_some() && !st.lapel { 0.22 } else if double { 0.55 } else { 0.0 };
                // (a coat's are large enough to show their corners)
                let sides = if fine.cols > 40 { 20 } else if matches!(k, "coat" | "frock_coat") { 14 } else if fine.small { 12 } else { 8 };
                b.add(flat.button([u, v], size, sides));
                if double {
                    b.add(flat.button([-u, v], size, sides));
                }
            }
            if !b.tris.is_empty() {
                let brass = year_brass(r) && matches!(k, "coat" | "frock_coat" | "waistcoat");
                other.push(part(if brass { "button_brass" } else { "button" }, solid(if brass { "button_brass" } else { "button" }, 0.32), c, None, b));
            }
        }
        for &(at, size, flap) in &st.pockets {
            if !fine.small {
                break;
            }
            let pouch = k == "hoodie";
            for side in [1.0f32, -1.0] {
                if (pouch || k == "shirt" || size[1] < 0.23) && side < 0.0 {
                    continue;
                }
                let th = if flap { 0.0012 + st.thick * 0.7 } else { st.thick * 0.8 + 0.0006 };
                (if k == "shirt" { &mut matched } else { &mut own }).add(flat.patch(
                    if flap { 12 } else { 6 }, if flap { 3 } else { 6 },
                    |s, t| {
                        let x = (s - 0.5) * size[0];
                        // (a pouch narrows upwards; a flap's corners are rounded, a pocket's point is low)
                        let narrow = if pouch { 1.0 - 0.38 * (1.0 - t) } else { 1.0 };
                        let round = if flap { -0.13 * (2.0 * s - 1.0).abs().powi(5) } else { 0.0 };
                        [side * (at[0] + x * narrow), at[1] + (0.5 - t) * size[1] - round * t]
                    },
                    // (the edges a hand goes in by are double and stand off)
                    |s, t| if pouch { th + 0.0030 * (((s - 0.5).abs() - 0.36) / 0.10).clamp(0.0, 1.0) } else { th * if flap { 1.0 + 0.5 * t } else { 1.0 } },
                ));
            }
        }
        if k == "jacket" && fine.small {
            // the slanted pockets hands go into: a welt each, its open edge standing off
            for side in [1.0f32, -1.0] {
                own.add(flat.patch(
                    3, 8,
                    |s, t| [side * (1.72 + 0.50 * t + (s - 0.5) * 0.24), 1.55 - 1.45 * t + 0.07 * (s - 0.5)],
                    |s, _| 0.0016 + st.thick * 0.7 + 0.0022 * s,
                ));
            }
        }
        if k == "hoodie" && fine.small {
            // the cord's two ends
            let mut b = Bit::default();
            for (x, l) in [(0.42f32, 1.25f32), (-0.42, 1.12)] {
                b.add(flat.patch(2, 10, |s, t| cut::front(x + (s - 0.5) * 0.055 + 0.03 * (t * 5.0 + x).sin(), 5.12 - l * t), |s, _| 0.002 + 0.004 * (s * 3.1416).sin()));
            }
            other.push(part("hoodie_cord", cloth("cord"), [0.6, 0.6, 0.58], None, b));
        }
        if k == "vest" {
            let tape = Stuff { kind: 8, pattern: 0, ..stuff };
            let mut b = Bit::default();
            for v in [2.6, 1.2] {
                for s in [1.0f32, -1.0] {
                    b.add(flat.patch(24, 2, |a, t| [s * (0.25 + a * 4.95), v + 0.25 - t * 0.5], |_, _| 0.0016));
                }
            }
            for s in [1.0f32, -1.0] {
                b.add(flat.band(2, 8, |a, t| [s * (1.35 + (a - 0.5) * 0.5), 5.0 - t * 2.2], |_, _| 0.0028, |_| 0.05));
                b.add(flat.band(2, 8, |a, t| [s * (3.85 + (a - 0.5) * 0.5), 5.0 - t * 2.2], |_, _| 0.0028, |_| 0.05));
            }
            other.push(part("vest", cloth("vest"), [0.55, 0.57, 0.60], Some(tape), b));
        }
    }
    if fine.small && matches!(k, "jeans" | "chinos" | "trousers") {
        // the row of stitches that holds the fly: down beside the middle seam and round to it, on one side. On both it was a
        // patch sewn on
        const FLY: [[f32; 2]; 7] = [[0.37, 1.44], [0.37, 1.00], [0.36, 0.62], [0.32, 0.42], [0.25, 0.27], [0.15, 0.17], [0.03, 0.10]];
        let flat = Flat::new(&m, trunk);
        let side = if r.sex >= 0.5 { 1.0f32 } else { -1.0 };
        let on = |t: f32| {
            let x = (t * 6.0).clamp(0.0, 5.999);
            let (i, f) = (x as usize, x.fract());
            Vec2::from(FLY[i]).lerp(Vec2::from(FLY[i + 1]), f)
        };
        let mut b = Bit::default();
        for off in if k == "jeans" { &[0.0f32, 0.055][..] } else { &[0.0][..] } {
            b.add(flat.patch(1, 24, |s, t| {
                let way = (on((t + 0.03).min(1.0)) - on((t - 0.03).max(0.0))).normalize_or(Vec2::NEG_Y);
                let q = on(t) + Vec2::new(way.y, -way.x) * ((s - 0.5) * 0.022 + *off);
                [side * q.x, q.y]
            }, |_, _| 0.0003));
        }
        // (darker than the cloth: as pale as it, its raised edge was a white cord in the sun)
        other.push(part(k, cloth(k), color.map(|c| c * 0.55), Some(Stuff { pattern: 0, ..stuff }), b));
    }
    if let Some(c) = &st.collar {
        let bit = trim::collar(ward, &m, pat.neck, c, fine.cols);
        if g.kind == "polo" || g.kind == "sweater" || !matches!(k, "kimono") {
            ward.out_add(&bit, c.thick + c.puff + 0.009);
            own.add(bit);
        }
    }
    let cover = m.cover.clone();
    if matches!(k, "shirt" | "blouse") {
        trim::cuffs(&mut m, pat.sleeve);
    }
    trim::hem(&mut m, st.thick, if fine.small { 0.016 } else { 0.010 }, pat.leg.is_none() && pat.hem < -1.9);
    let look = dye(st.cut, color);
    let mat = if k.contains("leather") || g.fabric == "leather" { Mat::Leather(k.into()) } else { cloth(if k == "jeans" { "denim" } else { k }) };
    let upper = |c: &Cloth, t: &[u32; 3]| skirt.is_none() || t.iter().all(|&i| c.v[i as usize].hang <= 1e-4);
    let mut piece = tailor::piece(&m, k, mat.clone(), &look, &sheet, legs, upper, None);
    piece.stuff = Some(stuff);
    tailor::sew(&mut piece, own, Some(&sheet));
    tailor::sew_matched(&mut piece, matched, &sheet);
    if let Some(w) = skirt {
        let mut s = tailor::piece(&m, k, mat, &Look { tint: color, ..Default::default() }, &sheet, false, |c, t| !upper(c, t), Some(w));
        s.stuff = Some(Stuff { span: [0.1, 0.1], design: stuff.design | if st.cut.is_empty() { 0 } else { fabric::BELOW }, ..stuff });
        pin(&mut s, &m, ward, pat.hem);
        if piece.tris.is_empty() {
            piece = s;
        } else {
            other.push(s);
        }
    } else if pat.leg.is_none() && pat.hem < -1.9 {
        pin(&mut piece, &m, ward, pat.hem);
        if edging {
            // (it goes with the cloth it is sewn on: left to the bones alone, a tunic's border hung in the air as a ring)
            let e = &mut other[0];
            e.pin = vec![1.0; e.pos.len()];
            e.sim = "cloth:edging".into();
        }
    }
    // the folds hide the light from themselves
    Sewn { piece, extra: other, cover, hem: if legs { -9.0 } else { pat.hem }, made: Some(m) }
}

fn year_brass(r: &Resolved) -> bool {
    r.year < 1830.0
}

/// Skirts, robes and coat tails are simulated near the camera (src/cloth): held at the hips, free towards the hem.
fn pin(p: &mut Piece, m: &Made, ward: &Wardrobe, hem: f32) {
    let b = ward.body;
    let (top, low) = (b.at("pelvis").y, p.pos.iter().map(|v| v.y).fold(f32::MAX, f32::min));
    let _ = (m, hem);
    p.pin = p.pos.iter().map(|v| 1.0 - sstep(0.0, (top - low).max(0.05) * 0.55, top - 0.03 * b.marks.height - v.y)).collect();
    let kind = match p.name.as_str() {
        "coat" | "frock_coat" | "robe" | "kimono" => "coat",
        "cloak" => "cloak",
        "skirt" => "skirt",
        "apron" => "apron",
        _ => "dress",
    };
    if matches!(p.name.as_str(), "robe" | "kimono") {
        // a wide sleeve hangs from the arm wherever that goes: what lies on the arm stays with it, what is away from it is
        // free (bound to the arm alone, it stuck out from a raised elbow as a stiff bag)
        let arms = ["l", "r"].map(|s| [b.at(&format!("upperarm_{s}")), b.at(&format!("lowerarm_{s}")), b.at(&format!("hand_{s}"))]);
        let of_arm: Vec<bool> = b.bones.iter().map(|x| x.name.contains("arm") || x.name.contains("hand")).collect();
        for (k, v) in p.pos.iter().enumerate() {
            let w = &p.weights[k];
            if (0..w.n as usize).filter(|&i| of_arm[w.b[i] as usize]).map(|i| w.w[i]).sum::<f32>() < 0.7 {
                continue;
            }
            let j = &arms[(v.x < 0.0) as usize];
            // (how far down the arm: 1 the elbow, 2 the wrist; how far from it)
            let to = |a: Vec3, c: Vec3| {
                let d = c - a;
                let t = ((*v - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                (t, (*v - a - d * t).length())
            };
            let (up, low) = (to(j[0], j[1]), to(j[1], j[2]));
            let (t, off) = if up.1 < low.1 { up } else { (1.0 + low.0, low.1) };
            // (what lies over the arm stays on it: free as well, it was drawn round the arm by the bag and folded over in teeth)
            let along = (j[2] - j[1]).normalize();
            let from = (*v - j[1]).reject_from_normalized(along);
            let down = Vec3::NEG_Y.reject_from_normalized(along).normalize_or(Vec3::NEG_Y);
            let under = sstep(-0.6, 0.2, from.dot(down) / from.length().max(1e-4));
            let free = sstep(0.55, 1.05, off / b.unit) * sstep(0.35, 0.95, t) * under;
            p.pin[k] = 1.0 - free;
        }
    }
    p.sim = format!("cloth:{kind}");
}

/// The inside of a cloak shows between the legs and as it swings: the same cloth once more, facing in.
fn line_inside(p: &mut Piece) {
    let mut new = std::collections::HashMap::<u32, u32>::new();
    let low: Vec<[u32; 3]> = p.tris.iter().copied().filter(|t| t.iter().all(|&i| p.high[i as usize] < 3.6)).collect();
    for t in low {
        let t = t.map(|i| {
            *new.entry(i).or_insert_with(|| {
                let k = i as usize;
                p.pos.push(p.pos[k]);
                p.nrm.push(-p.nrm[k]);
                p.uv.push(p.uv[k]);
                p.high.push(p.high[k]);
                p.bound.push(p.pos.len() as u16 - 1);
                p.weights.push(p.weights[k]);
                p.refs.push(p.refs[k]);
                p.ref_w.push(p.ref_w[k]);
                p.pin.push(p.pin[k]);
                if !p.occl.is_empty() {
                    p.occl.resize(p.pos.len() - 1, 1.0);
                    p.occl.push(p.occl[k] * 0.55);
                }
                p.pos.len() as u32 - 1
            })
        });
        p.tris.push([t[0], t[2], t[1]]);
    }
}

/// Everything worn, from the skin outwards.
pub fn dress(r: &Resolved, ward: &mut Wardrobe) -> Vec<Piece> {
    let man = r.sex >= 0.5;
    let mut rng = Rng::new(r.seed ^ 0xc107);
    let fine = match r.detail.as_str() {
        "crowd" => Fine { count: 430.0, small: false, cols: 11, rounds: 40 },
        "hero" => Fine { count: if r.clothing.iter().any(|g| matches!(super::profile::slot(&g.kind), "mid" | "outer")) { 17_000.0 } else { 18_500.0 }, small: true, cols: 72, rounds: 150 },
        // (three layers share what two may have: standard stays within 45,000 vertices in all)
        _ if r.clothing.iter().any(|g| matches!(super::profile::slot(&g.kind), "mid" | "outer")) => Fine { count: 3_700.0, small: true, cols: 34, rounds: 90 },
        _ => Fine { count: 5_300.0, small: true, cols: 36, rounds: 90 },
    };
    let find = |k: &[&str]| r.clothing.iter().find(|g| k.contains(&g.kind.as_str()));
    let slot = |s: &str| r.clothing.iter().find(|g| super::profile::slot(&g.kind) == s);
    let spare = |color: [f32; 3], kind: &str| Garment { kind: kind.into(), color, pattern: "plain".into(), pattern_color: color, fabric: String::new() };
    let whole = slot("dress");
    let mid = slot("mid");
    let outer = slot("outer");
    // nobody goes without: what a profile leaves out is filled in
    let (spare_top, spare_legs) = if r.year < 1880.0 { (spare([0.55, 0.51, 0.42], "chemise"), spare([0.10, 0.08, 0.06], "breeches")) } else { (spare([0.6, 0.6, 0.58], "tshirt"), spare([0.05, 0.06, 0.09], "trousers")) };
    let closed_mid = mid.is_some_and(|g| matches!(g.kind.as_str(), "sweater" | "hoodie" | "turtleneck"));
    let top = if whole.is_some() { None } else { slot("top").or((!closed_mid).then_some(&spare_top)) };
    let long_whole = whole.is_some_and(|g| matches!(g.kind.as_str(), "robe" | "kimono" | "gown"));
    let legs = if whole.is_some() { slot("legs").filter(|_| true) } else { Some(slot("legs").unwrap_or(&spare_legs)) };
    let feet = slot("feet");

    let mut pieces: Vec<(Piece, Vec<[u16; 3]>, usize)> = vec![];
    // which skin each layer covers, to thin out the layers below it
    let mut covers: Vec<Vec<bool>> = vec![];
    let hems = std::cell::RefCell::new(Vec::<f32>::new());
    let add = |pieces: &mut Vec<(Piece, Vec<[u16; 3]>, usize)>, covers: &mut Vec<Vec<bool>>, s: Sewn| {
        for p in std::iter::once(s.piece).chain(s.extra) {
            let near = p.refs.clone();
            pieces.push((p, near, covers.len()));
        }
        hems.borrow_mut().push(s.hem);
        covers.push(s.cover);
    };
    let packed = |ward: &mut Wardrobe, pieces: &mut Vec<(Piece, Vec<[u16; 3]>, usize)>, covers: &mut Vec<Vec<bool>>, name: &str, label: &str, mat: Mat, look: Look, gap: f32, stuff: Option<Stuff>| {
        let (mut p, m) = ward.put_on(name, label, mat, &look, gap);
        p.stuff = stuff;
        pieces.push((p, m.near, covers.len()));
        hems.borrow_mut().push(-9.0);
        covers.push(m.cover);
    };
    // (of the shoe that went on last)
    let sole = |pieces: &mut Vec<(Piece, Vec<[u16; 3]>, usize)>, name: &str, thick: f32, laces: bool, color: [f32; 3]| {
        let Some((shoe, _, layer)) = pieces.last() else { return };
        let (b, layer) = (super::soles::under(shoe, fine.small, thick, laces && fine.small), *layer);
        if !b.tris.is_empty() {
            let p = part(name, solid("sole", 0.72), color, None, b);
            let near = p.refs.clone();
            pieces.push((p, near, layer));
        }
    };
    // --- feet
    let short_legs = matches!(legs.map(|g| g.kind.as_str()), Some("shorts" | "skirt" | "breeches") | None);
    let hide = |k: &str, second: [f32; 3]| Some(Stuff::new(k, "plain", second, [0.36, 0.36]));
    if short_legs && !long_whole && feet.is_some_and(|f| f.kind != "sandals") && (r.year >= 1500.0) && whole.is_none_or(|_| r.year < 1960.0) {
        // stockings under breeches and old skirts, socks today
        if r.year < 1960.0 {
            let c = if man { [0.55, 0.53, 0.47] } else if r.year < 1915.0 { [0.05, 0.045, 0.045] } else { [0.42, 0.27, 0.18] };
            let mut st = style("leggings", man, r.year, &mut rng);
            st.stuff = "satin";
            let mut g = spare(c, "stockings");
            g.fabric = "jersey".into();
            let s = make(ward, &g, &st, Fine { count: fine.count * 0.35, ..fine }, None, false, r);
            add(&mut pieces, &mut covers, s);
        } else if legs.is_none_or(|l| l.kind != "skirt") {
            packed(ward, &mut pieces, &mut covers, "socks", "socks", cloth("socks"), Look { tint: [0.62, 0.62, 0.6], ..Default::default() }, 0.02, Some(Stuff::new("jersey", "plain", [0.0; 3], [0.48, 0.48])));
        }
    }
    if let Some(g) = feet {
        if g.kind == "boots" {
            let lum = g.color.iter().sum::<f32>() / 3.0;
            let g = &Garment { color: g.color.map(|x| (x * 0.65 + lum * 0.20).min(x.max(lum))), ..g.clone() };
            packed(ward, &mut pieces, &mut covers, "boot_shaft", "boots", Mat::Leather("boots".into()), dyed("leather", g), 0.05, hide("leather", [0.0; 3]));
            packed(ward, &mut pieces, &mut covers, "shoes_boot", "boots", Mat::Leather("boots".into()), dyed("shoes_boot", g), 0.02, hide("leather", [0.0; 3]));
            if r.year > 1500.0 {
                sole(&mut pieces, "boots", 0.95, r.year > 1850.0, [0.022, 0.018, 0.015]);
            }
        } else if g.kind == "sandals" {
            let (straps, under) = super::sandals::pair(ward, fine.small, (r.seed % 3) as u32);
            // (hide is never as bright as the dye it was asked for; straw has a colour of its own)
            let straw = g.fabric == "linen";
            let c = if straw { g.color } else { g.color.map(|x| x * 0.8) };
            add(&mut pieces, &mut covers, Sewn {
                piece: part("sandals", Mat::Leather("sandals".into()), c, hide(if straw { "linen" } else { "suede" }, [0.0; 3]), straps),
                extra: vec![part("sandals", solid("sole", 0.85), c.map(|x| x * 0.75), None, under)],
                cover: vec![false; ward.out.len()],
                hem: -9.0,
                made: None,
            });
            // (the hem of a robe clears the straps)
            for (o, b) in ward.out.iter_mut().zip(&pack().base) {
                if b.y < -6.85 && b.x.abs() > 1.0 {
                    *o += 0.004;
                }
            }
        } else {
            let smart = r.year < 1960.0 || g.kind == "loafers" || outer.is_some_and(|o| o.kind == "suit") || legs.is_some_and(|l| l.kind == "trousers") && r.age > 30.0;
            let lum = g.color.iter().sum::<f32>() / 3.0;
            let mut kind = if g.kind != "sneakers" && (smart && lum < 0.4 || r.year < 1960.0) { "shoes_leather" } else if rng.f() < 0.5 { "shoes_trainer" } else { "shoes_runner" };
            // (nobody makes running shoes all in brown)
            if g.kind != "sneakers" && lum < 0.3 && g.color[0] > 1.6 * g.color[2] {
                kind = "shoes_leather";
            }
            let leather = kind == "shoes_leather";
            let mat = if leather { Mat::Leather("shoes".into()) } else { cloth("shoes") };
            // (polished leather is never as bright as the dye it was asked for)
            let c = g.color;
            let g = &Garment { color: if leather { c.map(|x| (x * 0.65 + lum * 0.20).min(x.max(lum))) } else { c }, ..g.clone() };
            let mut look = dyed(kind, g);
            if leather && lum < 0.03 {
                // (black shoes: the black pair's own polish)
                look = Look { tex: "shoes_formal".into(), nor: "shoes_formal_n".into(), tint: tint_for("shoes_formal", [0.02, 0.02, 0.022]) };
            }
            packed(ward, &mut pieces, &mut covers, kind, "shoes", mat, look, 0.02, if leather { hide(if r.year < 1500.0 { "suede" } else { "leather" }, [0.0; 3]) } else { None });
            if !leather {
                // white rubber under most, black under some
                let dark = r.seed % 4 == 0 && lum < 0.4;
                sole(&mut pieces, "shoes", 1.0, true, if dark { [0.03, 0.03, 0.032] } else { [0.62, 0.60, 0.55] });
            } else if r.year > 1500.0 {
                sole(&mut pieces, "shoes", 0.55, false, [0.020, 0.015, 0.012]);
            }
        }
    }
    // --- shirt and legs: a shirt that is tucked in goes on first
    let formal = outer.is_some_and(|o| matches!(o.kind.as_str(), "suit" | "frock_coat")) || mid.is_some_and(|m| m.kind == "waistcoat");
    let legs_tuck = legs.is_some_and(|l| matches!(l.kind.as_str(), "trousers" | "chinos" | "skirt" | "breeches" | "overalls"));
    let tuck = top.is_some_and(|t| match t.kind.as_str() {
        "shirt" | "blouse" => formal || slot("waist").is_some() || legs_tuck && (r.year < 1970.0 || rng.f() < 0.65),
        "chemise" => true,
        "polo" | "tshirt" => slot("waist").is_some() || legs_tuck && (r.year < 1970.0 && r.year > 1900.0) || legs.is_some_and(|l| l.kind == "overalls") || legs.is_some_and(|l| l.kind == "skirt"),
        _ => false,
    });
    let year = r.year;
    let belted = slot("waist").cloned().or_else(|| match () {
        _ if whole.is_some_and(|g| matches!(g.kind.as_str(), "tunic" | "robe")) => Some(spare([0.10, 0.055, 0.03], "belt")),
        _ if whole.is_some_and(|g| g.kind == "kimono") => Some(Garment { color: whole.map_or([0.1; 3], |g| g.pattern_color), ..spare([0.1; 3], "sash") }),
        _ if tuck && year > 1920.0 && legs.is_some_and(|l| matches!(l.kind.as_str(), "trousers" | "chinos")) && (man || r.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40 & 7 < 3) => Some(spare([0.035, 0.022, 0.014], "belt")),
        _ => None,
    });
    let waist = legs.map(|g| style(&g.kind, man, year, &mut Rng::new(r.seed)).pat.waist).filter(|w| *w < 6.0).unwrap_or(1.75);
    let on = |ward: &mut Wardrobe, g: &Garment, tuck: bool, rng: &mut Rng| {
        let mut st = style(&g.kind, man, year, rng);
        if (outer.is_some() || mid.is_some()) && slot("top").is_some_and(|t| t.kind == g.kind) {
            // (a pocket nobody sees only shows at its edge)
            st.pockets.clear();
            if mid.is_some_and(|m| matches!(m.kind.as_str(), "sweater" | "turtleneck")) {
                // (nor its buttons and their strip under a sweater: they came through the knit)
                st.buttons = None;
            }
            if let Some(c) = st.collar.as_mut().filter(|c| c.fall[1] > 0.0) {
                // (its collar goes in under the other's lapels)
                (c.fall, c.spread) = ([c.fall[0] * 0.85, c.fall[1] * 0.95], c.spread * 0.9);
                if mid.is_some_and(|m| matches!(m.kind.as_str(), "sweater" | "turtleneck")) {
                    // (all but its upper edge is inside a round neck: long points came through the knit)
                    // (and a finger's breadth of it behind: a hand's breadth of shirt stood in the scoop of the knit there)
                    (c.stand[0], c.fall, c.spread, c.steep) = (0.30, [0.26, 0.40], 0.10, 0.62);
                }
            }
        }
        if matches!(g.kind.as_str(), "sweater" | "turtleneck") && legs.is_some_and(|l| l.kind == "skirt") {
            (st.cut, st.pat.hem) = ("knitwear_short", fabric::HEM_SHORT);
        }
        if g.kind == "leggings" && year < 1960.0 {
            st.stuff = "wool";
        }
        if let Some(b) = belted.as_ref().filter(|_| super::profile::slot(&g.kind) == "dress") {
            st.pat.cinch = if b.kind == "sash" { 2.35 } else { 1.95 };
        }
        // (no crinoline goes under a coat)
        if matches!(g.kind.as_str(), "skirt" | "dress") && outer.is_some_and(|o| matches!(o.kind.as_str(), "coat" | "frock_coat")) {
            st.pat.flare *= 0.3;
            st.pat.gather = 0.0;
        }
        make(ward, g, &st, fine, tuck.then_some(waist), mid.is_none() && outer.is_none(), r)
    };
    // (what a belt goes round)
    let mut round: Option<Made> = None;
    // (what a tie or a bib lies on)
    let mut chest: Option<Made> = None;
    for turn in 0..2 {
        if (turn == 0) == tuck {
            if let Some(g) = top {
                let mut s = on(ward, g, tuck, &mut rng);
                chest = s.made.take();
                add(&mut pieces, &mut covers, s);
            }
        } else if let Some(g) = legs {
            let mut s = on(ward, g, false, &mut rng);
            round = s.made.take();
            // (a part of the trousers, not worn over them: what lies under another layer is pressed in)
            if let (Some(m), true) = (&round, tuck && fine.small && belted.is_none() && matches!(g.kind.as_str(), "trousers" | "chinos" | "jeans")) {
                let band = waistband(m, g, waist);
                s.extra.push(band.piece);
                s.extra.extend(band.extra);
            }
            add(&mut pieces, &mut covers, s);
        }
    }
    if let Some(g) = whole {
        let mut s = on(ward, g, false, &mut rng);
        round = s.made.take();
        add(&mut pieces, &mut covers, s);
    }
    // --- what goes round the waist and the neck, and over it all
    if let Some(g) = legs.filter(|g| g.kind == "overalls") {
        let s = bib(ward, chest.as_ref(), g, fine);
        add(&mut pieces, &mut covers, s);
    }
    if let (Some(g), Some(m)) = (&belted, &round)
        && (fine.small || g.kind == "sash")
        // (an apron's own band goes over it)
        && find(&["apron"]).is_none()
    {
        let s = belt(m, g, whole.is_some(), waist, r, fine);
        add(&mut pieces, &mut covers, s);
    }
    if let (Some(g), Some(m)) = (find(&["tie"]), &chest) {
        let s = tie(m, g, fine, ward.body.unit);
        add(&mut pieces, &mut covers, s);
    }
    for g in [mid, outer].into_iter().flatten() {
        let s = on(ward, g, false, &mut rng);
        add(&mut pieces, &mut covers, s);
    }
    if let Some(g) = find(&["apron"]) {
        let s = apron(ward, g, r, fine, &pieces);
        add(&mut pieces, &mut covers, s);
    }
    if let Some(g) = slot("neck") {
        let s = scarf(ward, g, r, fine);
        add(&mut pieces, &mut covers, s);
    }
    if let Some(g) = slot("over") {
        let s = over(ward, g, r, fine);
        add(&mut pieces, &mut covers, s);
    }
    if let Some(g) = slot("carry")
        && fine.small
    {
        let s = bag(ward, g, r, fine, &pieces);
        add(&mut pieces, &mut covers, s);
    }
    // --- hats
    if let Some(g) = slot("head") {
        let k = match g.kind.as_str() {
            "hat" if year < 1960.0 => "fedora",
            "hat" if r.age < 42.0 || rng.f() < 0.35 => "cap",
            "hat" => "fedora",
            k => k,
        };
        match k {
            "fedora" => {
                let tex = pack().asset(k).tex.clone();
                packed(ward, &mut pieces, &mut covers, k, "hat", cloth("hat"), dyed(&tex, g), 0.08, Some(Stuff::new("wool", "plain", [0.0; 3], [0.29, 0.29])));
            }
            _ => {
                let s = super::hats::make(ward, g, k, r, fine.small);
                add(&mut pieces, &mut covers, Sewn { piece: s.0, extra: s.1, cover: s.2, hem: 0.0, made: None });
            }
        }
    }
    // --- what outer layers hide of the inner ones
    let n = covers.len();
    let hems = hems.into_inner();
    let mut over = vec![vec![false; ward.body.v.len()]; n];
    // (for what is stiff and stands off the body, a belt: hidden nearer to the edge, or it comes through)
    let mut tight = over.clone();
    // (a button under cloth is gone up to its edge: it stands out further than the cloth it is sewn to)
    let mut any = over.clone();
    // (how far down cloth above hangs over each layer)
    let mut low = vec![9.0f32; n];
    let mut acc = vec![false; ward.body.v.len()];
    for k in (0..n).rev() {
        // (inside the edges of all of it together: a shirt that ends in a skirt leaves no strip between them. No further
        // in than an opening shows, for two layers over a bent shoulder come through one another)
        over[k] = ward.inside(&acc, if fine.cols > 40 { 2 } else { fine.small as usize });
        tight[k] = ward.inside(&acc, fine.small as usize);
        any[k].clone_from(&acc);
        low[k] = (k + 1..n).filter(|&j| !covers[j].is_empty()).map(|j| hems[j]).fold(9.0, f32::min);
        if !covers[k].is_empty() {
            for (a, c) in acc.iter_mut().zip(&covers[k]) {
                *a |= *c;
            }
        }
    }
    // (how high the trousers' edge is, all the way round: what bulges out over it is still seen, though the skin it is nearest
    // to is well inside them. Cut off there, a tucked blouse ended above the belt in a row of teeth)
    const SIDES: usize = 32;
    let side = |q: Vec3| ((q.x.atan2(q.z - 0.35 * ward.body.unit) / std::f32::consts::TAU + 1.0) * SIDES as f32) as usize % SIDES;
    let mut brim = [f32::MAX; SIDES];
    if fine.small && tuck {
        for (p, ..) in pieces.iter().filter(|(p, ..)| super::profile::slot(&p.name) == "legs") {
            let mut top = [f32::MIN; SIDES];
            p.pos.iter().for_each(|q| top[side(*q)] = top[side(*q)].max(q.y));
            brim = std::array::from_fn(|i| brim[i].min(top[i]));
        }
    }
    let mut out: Vec<Piece> = vec![];
    let mut layers = vec![];
    for (mut p, near, layer) in pieces {
        if !near.is_empty() {
            if p.high.is_empty() {
                let stiff = matches!(p.name.as_str(), "belt" | "buckle");
                if p.name.starts_with("button") {
                    let mut hid: Vec<bool> = p.bound.iter().map(|&v| near[v as usize].iter().any(|&s| any[layer][s as usize])).collect();
                    // (all of it or nothing: no half buttons at a jacket's edge)
                    for _ in 0..8 {
                        for t in &p.tris {
                            let any = t.iter().any(|&i| hid[i as usize]);
                            t.iter().for_each(|&i| hid[i as usize] |= any);
                        }
                    }
                    p.tris.retain(|t| !t.iter().any(|&i| hid[i as usize]));
                }
                let low: Option<Vec<bool>> = (super::profile::slot(&p.name) == "top").then(|| p.pos.iter().map(|q| q.y < brim[side(*q)] - 0.022 || q.y > brim[side(*q)] + 0.10).collect());
                ward.hide_under(&mut p, &near, if stiff { &tight[layer] } else { &over[layer] }, |i| low.as_ref().is_none_or(|l| l[i]));
            } else {
                let high = std::mem::take(&mut p.high);
                ward.hide_under(&mut p, &near, &over[layer], |i| high.get(i).is_none_or(|y| *y > low[layer] + 0.5));
            }
        }
        p.compact();
        if !p.tris.is_empty() {
            out.push(p);
            layers.push(layer);
        }
    }
    // (a shirt's cuffs look out of the sleeves: pressed under those, corner by corner, their rings tore)
    let rings: Vec<(String, usize, Vec<(usize, Vec3)>)> = out
        .iter()
        .filter(|p| matches!(p.name.as_str(), "shirt" | "blouse") && p.refs.len() == p.pos.len())
        .map(|p| {
            let on = |i: &usize| {
                let b = (0..3).map(|k| pack().base[p.refs[*i][k] as usize] * p.ref_w[*i][k]).sum::<Vec3>();
                cut::arm(b) > 0.0 && cut::arm_at(b).0 > cut::T_WRIST - 0.4
            };
            (p.name.clone(), p.pos.len(), (0..p.pos.len()).filter(on).map(|i| (i, p.pos[i])).collect())
        })
        .collect();
    // (a light body's pieces lose what is hidden below, and their numbers with it; they are pressed in hardly at all)
    let sewn = if fine.small { seams(&out) } else { vec![] };
    let mut room: Vec<Vec<f32>> = vec![vec![]; out.len()];
    {
        let worn = |p: &Piece| !["shoes", "boots", "sandals", "socks"].contains(&p.name.as_str()) && !p.name.starts_with("hat");
        for l in (0..n).rev() {
            // (a scarf lies loosely on what it is worn over: pressed in by it, a sweater went down through the shirt)
            // (and so does the strap of a bag: a jacket pressed in under it let the shirt out beside the collar)
            let above: Vec<[Vec3; 3]> = out.iter().zip(&layers).filter(|(p, k)| **k > l && worn(p) && !matches!(p.name.as_str(), "scarf" | "bag")).flat_map(|(p, _)| p.tris.iter().map(|t| t.map(|i| p.pos[i as usize]))).collect();
            for ((p, _), room) in out.iter_mut().zip(&layers).zip(&mut room).filter(|((p, k), _)| **k == l && worn(p)) {
                if !fine.small {
                    super::drape::drop_under(p, &above, &ward.nrm);
                }
                *room = super::drape::press_under(p, &above, &ward.nrm, fine.small);
            }
        }
    }
    let (mut out, room): (Vec<Piece>, Vec<Vec<f32>>) = out.into_iter().zip(room).filter(|(p, _)| !p.tris.is_empty()).unzip();
    for (name, n, ring) in &rings {
        if let Some(p) = out.iter_mut().find(|p| p.name == *name && p.pos.len() == *n) {
            ring.iter().for_each(|&(i, q)| p.pos[i] = q);
        }
    }
    let bare = super::drape::Form::new(&ward.body.v, ward.w, &vec![0.0; ward.body.v.len()], super::drape::at_ease(ward.body));
    for (p, room) in out.iter_mut().zip(&room).filter(|(p, _)| !["shoes", "boots", "sandals", "socks"].contains(&p.name.as_str()) && !p.name.starts_with("hat")) {
        bare.clear(p, &ward.covered, room);
    }
    sew_up(&mut out, &sewn);
    heels_in(&mut out);
    // (only what is tucked in is led in there: a T-shirt that hangs over the trousers was torn open across the belly)
    if !fine.small || tuck {
        even_waists(&mut out, fine.small);
    }
    if fine.small && tuck {
        // (led in under the trousers, and never far into the skin for it: a round belly's edge is narrower than what is below)
        for p in out.iter_mut().filter(|p| super::profile::slot(&p.name) == "top") {
            bare.clear(p, &ward.covered, &[]);
        }
    }
    out
}

/// Where a skirt's two pieces meet, what lies on the hips and what hangs from it: the corners they share, as their numbers in
/// the first and in the second.
fn seams(out: &[Piece]) -> Vec<(u32, u32)> {
    let Some(hangs) = out.iter().find(|p| p.sim == "cloth:skirt") else { return vec![] };
    let Some(band) = out.iter().find(|p| p.name == hangs.name && p.sim.is_empty()) else { return vec![] };
    let at: std::collections::HashMap<[u32; 3], u32> = band.pos.iter().enumerate().map(|(i, q)| (q.to_array().map(f32::to_bits), i as u32)).collect();
    hangs.pos.iter().enumerate().filter_map(|(i, q)| Some((*at.get(&q.to_array().map(f32::to_bits))?, i as u32))).collect()
}

/// The two pieces of a skirt are one cloth again. What is worn over the upper one pressed it in by itself: it stood a step
/// inside the lower one, with slits between them. The lower one goes along, less and less down to a hand below the seam.
fn sew_up(out: &mut [Piece], seams: &[(u32, u32)]) {
    const FADES: f32 = 0.08;
    let Some(h) = out.iter().position(|p| p.sim == "cloth:skirt") else { return };
    let Some(b) = out.iter().position(|p| p.name == out[h].name && p.sim.is_empty()) else { return };
    let to: Vec<(Vec3, Vec3)> = seams.iter().map(|&(i, j)| (out[h].pos[j as usize], out[b].pos[i as usize] - out[h].pos[j as usize])).collect();
    if to.is_empty() {
        return;
    }
    for q in &mut out[h].pos {
        let near = to.iter().map(|(p, _)| p.distance(*q)).fold(f32::MAX, f32::min);
        if near < FADES {
            // (on the seam itself it is that corner's own way; further down the smooth course of those above)
            let (mut go, mut all) = (Vec3::ZERO, 0.0);
            for (p, d) in &to {
                let g = (-((p.distance(*q) - near) / (0.0001 + 0.5 * near)).powi(2)).exp();
                (go, all) = (go + *d * g, all + g);
            }
            *q += go / all * (1.0 - sstep(0.0, FADES, near));
        }
    }
}

/// The upper edge of trousers and skirts runs round the waist in one line. On a light body its few corners stood a centimetre
/// above or below each other. And a shirt that is tucked in goes in over that edge: bulging out above it, it came back in through
/// the large triangles of the trousers a hand below, along a row of notches.
/// `fine`: with its many corners the trousers' edge is even already, and only the shirt is led in.
fn even_waists(out: &mut [Piece], fine: bool) {
    const ROUND: usize = 64;
    // (the smooth course of what was gathered in each of its directions, over so many of them)
    let along = |by: &[(f32, f32); ROUND], t: f32, wide: f32| {
        let (mut y, mut w) = (0.0, 0.0);
        for (k, (h, n)) in by.iter().enumerate().filter(|x| x.1.1 > 0.0) {
            let d = (t - k as f32).rem_euclid(ROUND as f32);
            let d = d.min(ROUND as f32 - d) / wide;
            let g = (-d * d).exp();
            (y, w) = (y + h / n * g, w + g);
        }
        y / f32::max(w, 1e-9)
    };
    let turn = |q: Vec3, mid: Vec3| (q.x - mid.x).atan2(q.z - mid.z) / std::f32::consts::TAU * ROUND as f32 + ROUND as f32;
    let mut edges = vec![];
    // (a skirt is two pieces, what lies on the hips and what hangs from it. Evened as a waist each by itself, the seam between
    // them opened, and the street showed through in white slivers)
    let bits = |q: &Vec3| q.to_array().map(f32::to_bits);
    let mut seam: std::collections::HashMap<[u32; 3], usize> = Default::default();
    for (i, p) in out.iter().enumerate().filter(|(_, p)| super::profile::slot(&p.name) == "legs") {
        for q in &p.pos {
            let e = seam.entry(bits(q)).or_insert(i);
            *e = if *e == i { i } else { usize::MAX };
        }
    }
    seam.retain(|_, e| *e == usize::MAX);
    let hangs = |p: &Piece| p.sim == "cloth:skirt" && p.pos.iter().any(|q| seam.contains_key(&bits(q)));
    for p in out.iter_mut().filter(|p| super::profile::slot(&p.name) == "legs" && !hangs(p)) {
        // (where the pattern's pieces meet there are two corners in one place)
        let mut same: std::collections::HashMap<[u32; 3], u32> = Default::default();
        let id: Vec<u32> = p.pos.iter().enumerate().map(|(i, q)| *same.entry(q.to_array().map(f32::to_bits)).or_insert(i as u32)).collect();
        let mut uses: std::collections::BTreeMap<(u32, u32), u32> = Default::default();
        for t in &p.tris {
            for k in 0..3 {
                let (a, b) = (id[t[k] as usize], id[t[(k + 1) % 3] as usize]);
                *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let top = p.pos.iter().map(|q| q.y).fold(f32::MIN, f32::max);
        let inner: std::collections::BTreeSet<u32> = uses.iter().filter(|(e, n)| **n == 1 && ![e.0, e.1].iter().any(|&i| seam.contains_key(&bits(&p.pos[i as usize]))) && p.pos[e.0 as usize].y.min(p.pos[e.1 as usize].y) > top - 0.07).flat_map(|(e, _)| [e.0, e.1]).collect();
        // (the cloth is turned in there: what one sees is the fold, a step up from where the cloth ends)
        let fold: std::collections::BTreeSet<u32> = uses.keys().flat_map(|e| [(e.0, e.1), (e.1, e.0)]).filter(|(a, b)| inner.contains(a) && !inner.contains(b) && p.pos[*b as usize].y > p.pos[*a as usize].y - 0.002).map(|x| x.1).collect();
        let edge = if fold.len() < 8 { &inner } else { &fold };
        let rim: Vec<(u32, u32)> = uses.keys().copied().filter(|e| edge.contains(&e.0) && edge.contains(&e.1)).collect();
        if rim.len() < 8 {
            continue;
        }
        let n = rim.len() as f32 * 2.0;
        let mid = rim.iter().map(|e| p.pos[e.0 as usize] + p.pos[e.1 as usize]).sum::<Vec3>() / n;
        // how high it is, all the way round
        let (mut high, mut wide) = ([(0.0f32, 0.0f32); ROUND], [(0.0f32, 0.0f32); ROUND]);
        for (a, b) in &rim {
            let (a, b) = (p.pos[*a as usize], p.pos[*b as usize]);
            for k in 0..=8 {
                let q = a.lerp(b, k as f32 / 8.0);
                let (at, w) = (turn(q, mid).round() as usize % ROUND, (a - b).length());
                high[at] = (high[at].0 + q.y * w, high[at].1 + w);
                wide[at] = (wide[at].0 + (q.x - mid.x).hypot(q.z - mid.z) * w, wide[at].1 + w);
            }
        }
        // (a sixth of the way round decides: the waist is lower over the hips and behind, but has no corner)
        for i in 0..if fine { 0 } else { p.pos.len() } {
            let q = p.pos[i];
            if seam.contains_key(&bits(&q)) {
                continue;
            }
            let want = along(&high, turn(q, mid), 5.0);
            if edge.contains(&id[i]) {
                p.pos[i].y += (want - q.y).clamp(-0.03, 0.03);
            } else if inner.contains(&id[i]) {
                p.pos[i].y = q.y.min(want - 0.008);
            }
        }
        edges.push((mid, high, wide));
    }
    for (mid, high, wide) in &mut edges {
        for at in (0..out.len()).filter(|&i| super::profile::slot(&out[i].name) == "top").collect::<Vec<_>>() {
            // (what hangs over the trousers ends well below their edge)
            // (the cuffs beside the hips are not its hem)
            let girth = wide.iter().filter(|w| w.1 > 0.0).map(|w| w.0 / w.1).fold(0.0, f32::max) + 0.05;
            if out[at].pos.iter().filter(|q| (q.x - mid.x).hypot(q.z - mid.z) < girth).map(|q| q.y).fold(f32::MAX, f32::min) < mid.y - 0.075 {
                continue;
            }
            // (overalls end on the chest)
            if out.iter().all(|p| p.name != "overalls") {
                draw_in(out, at, *mid, &|t| along(high, t, 5.0), wide, &turn, &|by, t| along(by, t, 1.2));
            }
            let p = &mut out[at];
            if fine {
                // (below the edge it is well inside: a body that turns at the waist moved the two against each other, and the
                // shirt came out through the trousers between their edge and the belt)
                for q in p.pos.iter_mut() {
                    let (t, r) = (turn(*q, *mid), (q.x - mid.x).hypot(q.z - mid.z));
                    let deep = (along(high, t, 5.0) - q.y) / 0.010;
                    if r < girth && (0.0..8.0).contains(&deep) {
                        let most = along(wide, t, 1.2) - 0.004 - 0.008 * deep.min(1.0);
                        if r > most {
                            let k = most / r;
                            (q.x, q.z) = (mid.x + (q.x - mid.x) * k, mid.z + (q.z - mid.z) * k);
                        }
                    }
                }
            }
            for _ in 0..12 {
                let mut to = vec![0.0f32; p.pos.len()];
                for t in &p.tris {
                    for k in 0..3 {
                        let (i, j) = (t[k] as usize, t[(k + 1) % 3] as usize);
                        let (a, b) = (p.pos[i], p.pos[j]);
                        let over = |q: Vec3| q.y - along(high, turn(q, *mid), 5.0);
                        let (u, v) = (over(a), over(b));
                        if u * v > 0.0 || (u - v).abs() < 1e-6 || !(-0.2..0.2).contains(&u) || !(-0.2..0.2).contains(&v) {
                            continue;
                        }
                        // where it goes in over the edge, and how far too far out
                        let q = a.lerp(b, u / (u - v));
                        let far = (q.x - mid.x).hypot(q.z - mid.z) - along(wide, turn(q, *mid), 1.2) + 0.005;
                        // (a cuff beside the hip is as high)
                        if far > 0.07 {
                            continue;
                        }
                        to[i] = to[i].max(far);
                        to[j] = to[j].max(far);
                    }
                }
                if to.iter().all(|d| *d < 1e-4) {
                    break;
                }
                let mut place: std::collections::HashMap<[u32; 3], f32> = Default::default();
                p.pos.iter().zip(&to).for_each(|(q, d)| { let m = place.entry(q.to_array().map(f32::to_bits)).or_default(); *m = m.max(*d); });
                for q in &mut p.pos {
                    let d = place[&q.to_array().map(f32::to_bits)].min(0.02);
                    let r = Vec3::new(q.x - mid.x, 0.0, q.z - mid.z);
                    *q -= r.normalize_or_zero() * d;
                }
            }
        }
    }
}

/// The waistband lies against the shirt that goes in under it. At the sides it stood off by two centimetres, and the street
/// showed between the two. `at`: the shirt; `high`: the height of the trousers' edge in a direction; `wide`: how far out that
/// edge is (sums and weights), put right here.
fn draw_in(out: &mut [Piece], at: usize, mid: Vec3, high: &dyn Fn(f32) -> f32, wide: &mut [(f32, f32); 64], turn: &dyn Fn(Vec3, Vec3) -> f32, along: &dyn Fn(&[(f32, f32); 64], f32) -> f32) {
    let girth = wide.iter().filter(|w| w.1 > 0.0).map(|w| w.0 / w.1).fold(0.0, f32::max) + 0.03;
    // how far out the shirt is where it goes in
    let mut shirt = [0.0f32; 64];
    for t in &out[at].tris {
        for k in 0..3 {
            let (a, b) = (out[at].pos[t[k] as usize], out[at].pos[t[(k + 1) % 3] as usize]);
            let (u, v) = (a.y - high(turn(a, mid)), b.y - high(turn(b, mid)));
            if u * v <= 0.0 && (u - v).abs() > 1e-6 {
                let q = a.lerp(b, u / (u - v));
                let r = (q.x - mid.x).hypot(q.z - mid.z);
                let i = turn(q, mid).round() as usize % 64;
                if r < girth {
                    shirt[i] = shirt[i].max(r);
                }
            }
        }
    }
    let gap: [(f32, f32); 64] = std::array::from_fn(|i| {
        let w = if shirt[i] > 0.0 && wide[i].1 > 0.0 { 1.0 } else { 0.0 };
        ((wide[i].0 / wide[i].1.max(1e-9) - shirt[i] - 0.005).clamp(0.0, 0.03) * w, w)
    });
    if gap.iter().filter(|g| g.1 > 0.0).count() < 16 {
        return;
    }
    // (and it goes where that goes: with the hips alone, it stood off again at each step)
    let goes: Vec<(Vec3, W)> = out[at].pos.iter().zip(&out[at].weights).filter(|(q, _)| (q.x - mid.x).hypot(q.z - mid.z) < girth && (q.y - high(turn(**q, mid))).abs() < 0.03).map(|(q, w)| (*q, *w)).collect();
    for p in out.iter_mut().filter(|p| super::profile::slot(&p.name) == "legs" || p.name == "belt" || p.name == "buckle") {
        for (q, w) in p.pos.iter_mut().zip(&mut p.weights) {
            let (t, r) = (turn(*q, mid), (q.x - mid.x).hypot(q.z - mid.z));
            let k = sstep(-0.10, -0.03, q.y - high(t));
            if k > 0.0 && r < girth + 0.03 {
                let level = Vec3::new(q.x, high(t), q.z);
                if let Some(near) = goes.iter().min_by(|a, b| a.0.distance_squared(level).total_cmp(&b.0.distance_squared(level))) {
                    let mut with = w.scaled(1.0 - 0.8 * k);
                    with.mix(&near.1, 0.8 * k);
                    *w = with.limited();
                }
                let to = (r - along(&gap, t) * k) / r.max(1e-4);
                (q.x, q.z) = (mid.x + (q.x - mid.x) * to, mid.z + (q.z - mid.z) * to);
            }
        }
    }
    let was = *wide;
    for (i, w) in wide.iter_mut().enumerate() {
        w.0 -= along(&gap, i as f32) * was[i].1;
    }
}

/// Where a line from `o` along `d` goes through a triangle, in lengths of `d`.
fn meets(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let (a, b) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(b);
    let det = a.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = o - t[0];
    let u = s.dot(p) / det;
    let q = s.cross(a);
    let v = d.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| b.dot(q) / det).filter(|x| *x > 0.0)
}

/// The heel of a shoe and the tab on it stay inside the trouser leg that hangs over them, its tongue and laces under it.
fn heels_in(out: &mut [Piece]) {
    let legs: Vec<[Vec3; 3]> = out.iter().filter(|p| ["trousers", "chinos", "jeans", "joggers", "overalls"].contains(&p.name.as_str())).flat_map(|p| p.tris.iter().map(|t| t.map(|i| p.pos[i as usize]))).collect();
    if legs.is_empty() {
        return;
    }
    for p in out.iter_mut().filter(|p| ["shoes", "boots"].contains(&p.name.as_str())) {
        let ground = p.pos.iter().map(|v| v.y).fold(f32::MAX, f32::min);
        for side in [1.0f32, -1.0] {
            let long = {
                let z = p.pos.iter().filter(|v| v.x * side > 0.0).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v.z), a.1.max(v.z)));
                z.1 - z.0
            };
            let near: Vec<[Vec3; 3]> = legs.iter().filter(|t| t[0].x * side > 0.0 && t.iter().any(|v| v.y < ground + 1.2 * long)).copied().collect();
            let ring: Vec<Vec3> = near.iter().flatten().filter(|v| v.y < ground + 0.6 * long).copied().collect();
            if ring.is_empty() {
                continue;
            }
            let mid = ring.iter().sum::<Vec3>() / ring.len() as f32;
            for v in p.pos.iter_mut().filter(|v| v.x * side > 0.0) {
                let c = mid.with_y(v.y);
                let d = *v - c;
                if d.z > -0.5 * d.x.abs() {
                    // (the instep goes down under the cloth that lies on it, and its laces and tongue with it)
                    let foot = v.with_y(ground);
                    let up = *v - foot;
                    let room = 0.020 * long / up.y.max(1e-6);
                    let on = near.iter().filter_map(|t| meets(foot, up, t)).filter(|x| *x < 1.0 + room).fold(0.0, f32::max);
                    let down = if on > 0.0 { up.y * (1.0 + room - on) } else { f32::MAX };
                    // (a boot's shaft stands: it goes back from the cloth, whichever way is shorter)
                    let c = c - Vec3::Z * 0.1 * long;
                    let d = *v - c;
                    let back = 0.024 * long / d.length().max(1e-6);
                    let on = near.iter().filter_map(|t| meets(c, d, t)).filter(|x| *x < 1.0 + back).fold(0.0, f32::max);
                    let aside = if on > 0.0 { d.length() * (1.0 + back - on) } else { f32::MAX };
                    if down.min(aside) < 0.20 * long {
                        *v = if down < aside { v.with_y(v.y - down) } else { c + d * (on - back) };
                    }
                    continue;
                }
                // (how far out the cloth is that way, in parts of the way to the shoe)
                let cloth = near.iter().filter_map(|t| meets(c, d, t)).fold(0.0, f32::max);
                let room = 0.012 * long / d.length().max(1e-6);
                if cloth > 0.7 && cloth < 1.0 + room {
                    *v = c + d * (cloth - room).min(1.0);
                }
            }
        }
    }
}
/// What a set of flat pieces is laid on: the skin with everything worn so far, seen flat.
fn worn_flat(ward: &mut Wardrobe, low: f32) -> Made {
    ward.stand();
    let b = ward.body;
    let mut c = Cloth::from_skin(b, |q| (-cut::arm(q)).min(5.9 - q.y).min(q.y - low));
    c.refine(0.03);
    c.score(|v| v.b.x);
    let mix = |v: &Cv, f: &dyn Fn(usize) -> Vec3| (0..3).map(|j| f(v.r[j] as usize) * v.w[j]).sum::<Vec3>();
    for v in &mut c.v {
        let n = mix(v, &|i| ward.soft_n[i]).normalize_or(Vec3::Y);
        let o: f32 = (0..3).map(|j| ward.out[v.r[j] as usize] * v.w[j]).sum();
        v.p = mix(v, &|i| ward.soft[i]) + n * o;
    }
    // (tight over hollows, as a strap is)
    let near = c.near();
    for _ in 0..6 {
        let p: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        let n = c.normals();
        for i in 0..p.len() {
            let m = near[i].iter().map(|&j| p[j as usize]).sum::<Vec3>() / near[i].len().max(1) as f32;
            c.v[i].p += n[i] * (m - p[i]).dot(n[i]).max(0.0) * 0.8;
        }
    }
    let ws: Vec<W> = c.v.iter().map(|v| cut::weights(v, ward.w, b, 0.6)).collect();
    let touch = vec![None; c.v.len()];
    Made { cloth: c, touch, ws, cover: vec![false; b.v.len()] }
}

fn plain_part(k: &str, g: &Garment, usual: &str, b: Bit) -> Piece {
    let s = stuff_of(g, usual, &tailor::LONG);
    let mat = if s.name() == "leather" { Mat::Leather(k.into()) } else { cloth(k) };
    part(k, mat, g.color, Some(s), b)
}

/// Without a belt one sees how trousers are made at the top: a band of doubled cloth, the loops on it and its button.
fn waistband(m: &Made, g: &Garment, waist: f32) -> Sewn {
    let f = Flat::new(m, trunk);
    let low = |x: f32| { let a = x.abs() / 5.2; 0.10 * sstep(0.12, 0.42, a) * sstep(0.88, 0.58, a) };
    let (y, h) = (waist - 0.22, 0.34);
    let mut b = Bit::default();
    for s in [1.0f32, -1.0] {
        // (many corners: they follow the cloth, where a few are lifted clear of its folds and stand off like a belt)
        b.add(f.patch(72, 5, |a, t| [s * (a * 5.2), y - low(a * 5.2) + h * (0.5 - t)], |_, _| 0.0024));
    }
    for x in [0.95f32, 2.5, 4.1] {
        for s in [1.0f32, -1.0] {
            let x = x * s;
            b.add(f.patch(2, 4, |a, t| [x + (a - 0.5) * 0.10, y - low(x) + (h + 0.02) * (0.5 - t)], |_, t| 0.0036 + 0.0016 * (t * 3.1416).sin()));
        }
    }
    let mut k = Bit::default();
    k.add(f.button([0.03, y], if g.kind == "jeans" { 0.0085 } else { 0.0075 }, 12));
    let jean = g.kind == "jeans";
    let c = if jean { [0.42, 0.30, 0.17] } else { g.color.map(|c| c * 0.45 + 0.01) };
    let extra = vec![part(if jean { "button_brass" } else { "button" }, solid(if jean { "button_brass" } else { "button" }, 0.32), c, None, k)];
    Sewn { piece: plain_part(&g.kind, g, if jean { "denim" } else { "twill" }, b), extra, cover: vec![], hem: 0.0, made: None }
}

fn belt(m: &Made, g: &Garment, over_all: bool, waist: f32, r: &Resolved, fine: Fine) -> Sewn {
    let f = Flat::new(m, trunk);
    let sash = g.kind == "sash";
    let y = if sash { 2.35 } else if over_all { 1.95 } else { waist - 0.31 };
    let h = if sash { 1.35 } else if over_all { 0.42 } else { 0.32 };
    let mut b = Bit::default();
    let n = if fine.small { 26 } else { 10 };
    // (it goes with the edge of the trousers, lower over the hips: tailor.rs `waist_at`)
    let low = |a: f32| if over_all { 0.0 } else { 0.10 * sstep(0.12, 0.42, a) * sstep(0.88, 0.58, a) };
    if sash {
        // (one length of cloth, closed behind under its knot: in two halves it had a seam down the front)
        b.add(f.patch(2 * n, 5, |a, t| [(a * 2.0 - 1.0) * 5.2, y + h * (0.5 - t)], |_, t| 0.007 + 0.004 * (t * 3.1416).sin()));
    }
    for s in if sash { &[][..] } else { &[1.0f32, -1.0][..] } {
        b.add(f.patch(n, 3, |a, t| [s * (a * 5.2), y - low(a) + h * (0.5 - t)], |_, _| 0.0045 + 0.0012));
    }
    if !sash && !over_all {
        // (over the spine the cloth's own rows sag to a point: a strap runs evenly round there)
        let step = 5.2 / n as f32;
        let mut mid = vec![(0.0f32, 0.0f32); n + 1];
        for (p, q) in b.pos.iter().zip(&b.uv) {
            let m = &mut mid[((q[0].abs() / step).round() as usize).min(n)];
            *m = (m.0 + p.y, m.1 + 1.0);
        }
        let mid: Vec<f32> = mid.iter().map(|m| m.0 / m.1.max(1.0)).collect();
        // (both sides are one curve that turns round at the spine)
        let near = |i: i32| mid[if i > n as i32 { 2 * n as i32 - i } else { i.abs() } as usize];
        let reach = (1.6 / step).ceil() as i32;
        let up: Vec<f32> = (0..=n as i32)
            .map(|i| {
                let (sum, all) = (-reach..=reach).fold((0.0, 0.0), |(s, a), k| {
                    let w = (-(k as f32 * step / 0.7).powi(2)).exp();
                    (s + w * near(i + k), a + w)
                });
                (sum / all - mid[i as usize]) * sstep(2.8, 3.8, i as f32 * step)
            })
            .collect();
        for (p, q) in b.pos.iter_mut().zip(&b.uv) {
            p.y += up[((q[0].abs() / step).round() as usize).min(n)];
        }
    }
    let mut extra = vec![];
    if !sash && fine.small {
        // the buckle, and the end of the belt past it (all of it on the waistband: past the cloth's edge it crumples)
        let mut k = Bit::default();
        // (bent from round wire: flat and as wide as a finger it was a frame cut from white card)
        let round = |t: f32| 0.0060 + 0.0032 * (t * 3.1416).sin();
        for (x0, x1, y0, y1) in [(-0.20, 0.20, 0.205, 0.160), (-0.20, 0.20, -0.160, -0.205)] {
            // (no corner in the middle, where the cloth under it has a ridge)
            k.add(f.patch(3, 4, |a, t| [x0 + (x1 - x0) * a, y + y0 + (y1 - y0) * t], |_, t| round(t)));
        }
        for (x0, x1) in [(-0.20, -0.155), (0.155, 0.20)] {
            k.add(f.patch(4, 4, |a, t| [x0 + (x1 - x0) * a, y + 0.19 - 0.38 * t], |a, _| round(a)));
        }
        // the prong, from one side of it to the other
        k.add(f.patch(4, 3, |a, t| [-0.17 + 0.35 * a, y + 0.030 * (0.5 - t)], |a, t| 0.0070 + 0.0020 * (t * 3.1416).sin() + 0.0020 * (2.0 * a - 1.0).powi(2)));
        extra.push(part("buckle", solid("buckle", 0.30), if r.year < 1900.0 { [0.55, 0.38, 0.16] } else { [0.24, 0.235, 0.225] }, None, k));
        if over_all {
            b.add(f.patch(3, 10, |a, t| [0.45 + (a - 0.5) * 0.30 + t * 0.10, y - 0.05 - t * 1.3], |_, _| 0.009));
        } else {
            b.add(f.patch(4, 3, |a, t| [0.22 + a * 0.85, y - low((0.22 + a * 0.85) / 5.2) + h * 0.95 * (0.5 - t)], |_, _| 0.0085));
        }
    } else if sash {
        b.add(f.patch(6, 6, |a, t| [2.0f32.mul_add(a, 4.2), y + 0.9 * (0.5 - t)], |a, t| 0.02 + 0.045 * (a * 3.1416).sin() * (t * 3.1416).sin()));
    }
    Sewn { piece: plain_part("belt", g, if !sash { "leather" } else if g.fabric == "satin" { "satin" } else { "cotton" }, b), extra, cover: vec![], hem: 0.0, made: None }
}

fn tie(m: &Made, g: &Garment, fine: Fine, unit: f32) -> Sewn {
    let f = Flat::new(m, trunk);
    let mut b = Bit::default();
    let (nu, nv) = if fine.small { (4, 26) } else { (2, 8) };
    // the blade, and the knot over its top
    let w = |t: f32| if t < 0.93 { 0.15 + 0.17 * t } else { 0.31 * (1.0 - t) / 0.07 + 0.005 };
    b.add(f.band(nu, nv, |s, t| cut::front((s - 0.5) * 2.0 * w(t), 5.12 - 3.35 * t), |s, t| 0.003 + 0.005 * (1.0 - (2.0 * s - 1.0).powi(2)) * (1.0 - 0.6 * t), |t| 2.0 * w(t) * unit));
    b.add(f.patch(nu + 2, 5, |s, t| cut::front((s - 0.5) * (0.46 - 0.14 * t), 5.40 - 0.40 * t), |s, t| 0.004 + 0.012 * (s * 3.1416).sin().max(0.0).sqrt() * (0.6 + 0.4 * (t * 3.1416).sin())));
    Sewn { piece: plain_part("tie", g, "satin", b), extra: vec![], cover: vec![], hem: 0.0, made: None }
}

fn apron(ward: &mut Wardrobe, g: &Garment, r: &Resolved, fine: Fine, worn: &[(Piece, Vec<[u16; 3]>, usize)]) -> Sewn {
    // a panel hung from the waist, as a narrow skirt open at the back, and its ties
    let mut st = style("skirt", false, r.year, &mut Rng::new(r.seed));
    st.pat.waist = 1.95;
    st.pat.hem = if r.year < 1915.0 { -6.3 } else { -2.6 };
    st.pat.flare = if r.year < 1500.0 { 1.4 } else if r.year < 1800.0 { 3.2 } else if r.year < 1915.0 { 2.0 } else { 0.7 };
    st.pat.gather = 9.0;
    ward.stand();
    let mut m = tailor::make(ward, &st.pat, (fine.count * 1.1) as usize, r.seed ^ 77);
    m.trim(|v| (v.b.z - 0.45).max(v.b.x.abs() - 1.35));
    let skirts: Vec<&Piece> = worn.iter().map(|x| &x.0).filter(|p| matches!(p.name.as_str(), "skirt" | "gown" | "dress" | "tunic" | "robe" | "kimono" | "chemise")).collect();
    if skirts.is_empty() {
        m.cloth.v.iter_mut().for_each(|v| v.p.z += 0.04 * ward.body.unit);
    } else {
        m.lie_over(&skirts, 0.35 * ward.body.unit, ward.body.at("thigh_l").y);
    }
    trim::hem(&mut m, 0.0016, 0.012, false);
    let stuff = stuff_of(g, "linen", &tailor::LONG);
    let mut piece = tailor::piece(&m, "apron", cloth("apron"), &Look { tint: g.color, ..Default::default() }, &tailor::LONG, false, |_, _| true, Some(18.0));
    piece.stuff = Some(Stuff { span: [0.1, 0.1], ..stuff });
    let w = worn_flat(ward, 0.6);
    let f = Flat::new(&w, trunk);
    let mut b = Bit::default();
    for s in [1.0f32, -1.0] {
        b.add(f.patch(if fine.small { 22 } else { 8 }, 2, |a, t| [s * a * 5.2, 2.02 - 0.24 * t], |_, _| 0.0105));
    }
    tailor::sew(&mut piece, b, None);
    pin(&mut piece, &m, ward, st.pat.hem);
    Sewn { piece, extra: vec![], cover: vec![], hem: 0.0, made: None }
}

/// The front of overalls and their straps.
fn bib(ward: &mut Wardrobe, top: Option<&Made>, g: &Garment, fine: Fine) -> Sewn {
    let skin;
    let m = match top {
        Some(m) => m,
        None => {
            skin = worn_flat(ward, 0.6);
            &skin
        }
    };
    let f = Flat::new(m, trunk);
    let mut b = Bit::default();
    let (nu, nv) = if fine.small { (12, 14) } else { (4, 5) };
    // (coarse cloth cuts corners: further off it)
    let off = if fine.small { 0.0 } else { 0.009 };
    b.add(f.patch(nu, nv, |s, t| [(s - 0.5) * (2.2 + 1.5 * t * t), 3.95 - 2.35 * t], |_, _| 0.0045 + off));
    b.add(f.patch(nu, nv / 2, |s, t| [(s - 0.5) * 1.5, 3.55 - 1.05 * t], |_, _| 0.0065 + off));
    b.add(f.patch(nu, nv, |s, t| [5.2 - (s - 0.5) * (1.4 + 3.2 * t * t), 2.9 - 1.3 * t], |_, _| 0.0045 + off));
    for s in [1.0f32, -1.0] {
        let line = move |q: Vec3| q.x * s - if q.z > 0.0 { 1.14 - 0.12 * (5.6 - q.y) } else { 1.14 - 0.20 * (5.6 - q.y) };
        b.add(f.strap(line, |q| q.x * s > 0.0 && q.y > if q.z > 0.0 { 3.75 } else { 2.75 }, 3.6, if fine.small { 26 } else { 9 }, 0.034, 0.0055 + off));
    }
    let mut extra = vec![];
    if fine.small {
        let mut k = Bit::default();
        for s in [1.0f32, -1.0] {
            k.add(f.patch(3, 3, |a, t| [s * (0.92 + (a - 0.5) * 0.42), 3.86 - 0.34 * t], |_, _| 0.0085));
        }
        extra.push(part("buckle", solid("buckle", 0.32), [0.55, 0.45, 0.28], None, k));
    }
    ward.out_add(&b, 0.006);
    Sewn { piece: plain_part("overalls", g, "denim", b), extra, cover: vec![], hem: 0.0, made: None }
}

fn scarf(ward: &mut Wardrobe, g: &Garment, r: &Resolved, fine: Fine) -> Sewn {
    let mut m = worn_flat(ward, 0.6);
    let neck = [0.80, 0.18, 0.0];
    m.cloth.trim(|v| tailor::neck_field(v.b, neck));
    m.ws = m.cloth.v.iter().map(|v| cut::weights(v, ward.w, ward.body, 0.6)).collect();
    m.touch = vec![None; m.cloth.v.len()];
    let mut b = Bit::default();
    for (st, fl, puff) in [(0.72, 0.62, 0.013), (0.42, 0.70, 0.016)] {
        b.add(trim::collar(ward, &m, neck, &Collar { stand: [st, st * 0.72], fall: [fl, fl + 0.12], open: 0.0, spread: 0.0, thick: 0.0045, puff, steep: 0.75, hood: false }, fine.cols));
    }
    let f = Flat::new(&m, trunk);
    let side = if r.seed % 2 == 0 { 1.0f32 } else { -1.0 };
    for (x, long) in [(0.55f32, 2.9f32), (-0.35, 2.3)] {
        let own = |k: i32| super::fabric::rnd(k, 3, r.seed as u32 ^ long.to_bits()) * std::f32::consts::TAU;
        // (soft folds that wander and run out, thin at the borders; one end lies on the other)
        let high = |s: f32, t: f32| {
            let folds = 0.0060 * (s * 9.5 + own(1) + 0.9 * (t * 2.6 + own(2)).sin()).cos() * (1.0 - 0.35 * t) + 0.0028 * (s * 21.0 + own(3) - 1.3 * (t * 3.4 + own(4)).sin()).cos();
            let border = 1.0 - (2.0 * s - 1.0).abs().powi(4);
            0.0065 + if x > 0.0 { 0.005 } else { 0.0 } + (0.0060 + folds + 0.009 * (1.0 - t)) * (0.25 + 0.75 * border)
        };
        // (they come out from under the loop, gathered there: beginning below it, they were a bib with a straight upper edge)
        let from = 5.45;
        let at = |s: f32, t: f32| {
            let wide = 0.74 + 0.41 * sstep(0.0, 0.45, t);
            [side * (x * (0.70 + 0.30 * sstep(0.0, 0.4, t)) + (s - 0.5) * wide + 0.045 * t * (t * 5.0 + own(5)).sin()), from - (from - 4.95 + long) * t]
        };
        b.add(f.patch(if fine.small { 14 } else { 3 }, if fine.small { 24 } else { 7 }, at, high));
        if fine.small {
            // the warp hangs out at the end, knotted in tassels, no two of one length: cut off straight it was paper
            const TASSELS: usize = 15;
            for i in 0..TASSELS {
                let q = |k: u32| super::fabric::rnd(i as i32, k as i32, r.seed as u32 ^ long.to_bits());
                let (s0, drop, sway) = ((i as f32 + 0.5) / TASSELS as f32, 0.42 + 0.16 * q(1), (q(2) - 0.5) * 0.07);
                b.add(f.patch(1, 3, |s, t| {
                    // (drawn in at the knot, then spreading a little)
                    let wide = 0.050 * (0.62 + 0.38 * ((t - 0.22) / 0.3).abs().min(1.0));
                    [at(s0 * 0.97 + 0.015, 1.0)[0] + side * ((s - 0.5) * wide + sway * t * t), 4.97 - long - drop * t]
                }, |_, t| high(s0, 1.0) * (1.0 - 0.45 * t)));
            }
        }
    }
    Sewn { piece: plain_part("scarf", g, "knit", b), extra: vec![], cover: vec![], hem: 0.0, made: None }
}

fn over(ward: &mut Wardrobe, g: &Garment, r: &Resolved, fine: Fine) -> Sewn {
    let shawl = g.kind == "shawl";
    ward.stand();
    let stuff = stuff_of(g, if shawl { "knit" } else { "wool" }, &tailor::LONG);
    let h = Hand { stiff: stuff.stiff() * 0.8, rounds: fine.rounds * 3 / 2, gap: 0.004, grip: 0.4, wraps: true, bare: false };
    let (hem, gap, wide) = if shawl { (1.6, [0.35, 1.05], 0.3) } else { (-5.6, [0.62, 1.7], 1.1) };
    let mut m = tailor::cloak(ward, hem, gap, wide, &h, (fine.count * if shawl { 0.7 } else { 1.05 }) as usize, r.seed);
    trim::hem(&mut m, 0.0040, 0.02, false);
    let mut piece = tailor::piece(&m, &g.kind, cloth(&g.kind), &Look { tint: g.color, ..Default::default() }, &tailor::LONG, false, |_, _| true, Some(24.0));
    piece.stuff = Some(Stuff { span: [0.1, 0.1], ..stuff });
    let mut extra = vec![];
    if !shawl {
        pin(&mut piece, &m, ward, hem);
        line_inside(&mut piece);
        if fine.small {
            // a round brooch at the throat
            let w = worn_flat(ward, 0.6);
            let f = Flat::new(&w, trunk);
            extra.push(part("buckle", solid("buckle", 0.3), [0.60, 0.42, 0.18], None, f.button([0.0, 4.95], 0.018, 14)));
        }
    }
    Sewn { piece, extra, cover: vec![], hem: 0.0, made: None }
}

/// A piece as it is kept while a person is dressed: with the skin it covers and its layer.
type Worn = (Piece, Vec<[u16; 3]>, usize);

/// Lifts a strap (rows of `per` places across) out of the clothes it lies on, each side of it by what stands out there: it is laid on
/// a smoothed outline of them, and a jacket's collar tore its edge.
fn over_the_clothes(strap: &mut Bit, per: usize, pieces: &[Worn]) {
    let rows = strap.pos.len() / per;
    let (lo, hi) = strap.pos.iter().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
    let by: Vec<(Vec3, &W)> = pieces.iter().flat_map(|p| p.0.pos.iter().zip(&p.0.weights)).filter(|(q, _)| q.cmpge(lo - 0.04).all() && q.cmple(hi + 0.04).all()).map(|(q, w)| (*q, w)).collect();
    // (and it goes with the cloth on either side of it: bound to the skin below the middle, a jacket's shoulder came through it
    // whenever the arms went forward)
    for c in 0..rows {
        let ends = [1, per - 2].map(|j| {
            let p = strap.pos[c * per + j];
            let mut w = W::default();
            for (q, o) in &by {
                let d = p.distance_squared(*q);
                if d < 0.0012 {
                    w.mix(o, (-d / 0.0002).exp());
                }
            }
            w.limited()
        });
        if ends.iter().any(|w| w.n == 0) {
            continue;
        }
        for j in 0..per {
            let t = j as f32 / (per - 1) as f32;
            let mut w = W::default();
            w.mix(&ends[0], 1.0 - t);
            w.mix(&ends[1], t);
            strap.ws[c * per + j] = w.limited();
        }
    }
    let near: Vec<Vec3> = by.iter().map(|b| b.0).collect();
    let mid = |c: usize| strap.pos[c * per + per / 2];
    let mut lift: Vec<[f32; 2]> = (0..rows)
        .map(|c| {
            let row = &strap.pos[c * per..(c + 1) * per];
            let p = mid(c);
            let across = row[per - 2] - row[1];
            let half = across.length() * 0.5;
            let side = across.normalize_or(Vec3::X);
            let along = (mid((c + 1).min(rows - 1)) - mid(c.max(1) - 1)).normalize_or(Vec3::Y);
            let up = (row[per / 2] - (row[0] + row[per - 1]) * 0.5).reject_from_normalized(side).normalize_or(Vec3::Z);
            let mut need = [0.0f32; 2];
            for d in near.iter().map(|q| *q - p).filter(|d| d.length_squared() < 0.0012) {
                let (x, h) = (d.dot(side), d.dot(up) + 0.0038);
                if x.abs() < half + 0.005 && d.dot(along).abs() < 0.018 && h < 0.022 {
                    // (a place in the middle lifts both sides)
                    (0..2).filter(|k| x * (*k as f32 * 2.0 - 1.0) > -half * 0.35).for_each(|k| need[k] = need[k].max(h));
                }
            }
            need
        })
        .collect();
    for _ in 0..5 {
        let o = lift.clone();
        for c in 0..rows {
            for k in 0..2 {
                let even = (o[c.max(1) - 1][k] + o[(c + 1).min(rows - 1)][k]) * 0.5;
                lift[c][k] = if even > o[c][k] { even } else { o[c][k] * 0.85 + even * 0.15 };
            }
        }
    }
    for c in 0..rows {
        let row = &mut strap.pos[c * per..(c + 1) * per];
        let side = (row[per - 2] - row[1]).normalize_or(Vec3::X);
        let up = (row[per / 2] - (row[0] + row[per - 1]) * 0.5).reject_from_normalized(side).normalize_or(Vec3::Z);
        for (j, p) in row.iter_mut().enumerate() {
            let t = j as f32 / (per - 1) as f32;
            *p += up * (lift[c][0] * (1.0 - t) + lift[c][1] * t);
        }
    }
}

fn bag(ward: &mut Wardrobe, g: &Garment, r: &Resolved, fine: Fine, pieces: &[Worn]) -> Sewn {
    let m = worn_flat(ward, -0.3);
    let f = Flat::new(&m, trunk);
    let s = if r.seed % 2 == 0 { 1.0f32 } else { -1.0 };
    let mut b = Bit::default();
    // the strap: over one shoulder, across chest and back, to the bag on the other hip
    let n = if fine.small { 30 } else { 8 };
    let mut strap = f.strap(|q| q.x * s - (0.95 - 0.54 * (5.6 - q.y)), |q| q.y > 0.55, 2.4, n * 2, 0.032, 0.0075);
    if fine.small && !strap.pos.is_empty() {
        let per = strap.pos.len() / (n * 2 + 1);
        over_the_clothes(&mut strap, per, pieces);
    }
    // the bag is a thing of its own shape that hangs beside the hip, not a sheet on it: laid on the body it was warped like one
    if let (Some(at), false) = (f.at(Vec2::new(-s * 2.5, 0.95)), strap.pos.is_empty()) {
        let k = ward.body.unit / 0.1;
        let out = at.n.with_y(0.0).normalize_or(Vec3::X * -s);
        let along = Vec3::Y.cross(out);
        // (as wide as the two ends of its strap are apart, which go down behind it)
        let per = strap.pos.len() / (n * 2 + 1);
        let ends = [&strap.pos[..per], &strap.pos[strap.pos.len() - per..]].map(|e| e.iter().sum::<Vec3>() / per as f32);
        let (a, c) = (along.dot(ends[0]), along.dot(ends[1]));
        let mid = (a + c) * 0.5;
        let wide = ((a - c).abs() * 0.5 + 0.022 * k).clamp(0.115 * k, 0.165 * k);
        let (top, high, deep) = (ends[0].y.max(ends[1].y) + 0.030 * k, 0.23 * k, 0.036 * k);
        // (clear of the widest place behind it)
        let back = (0..=8).flat_map(|i| (0..=8).map(move |j| [-s * (1.5 + 0.25 * i as f32), 0.9 - 0.15 * j as f32])).filter_map(|q| f.at(Vec2::from(q))).filter(|q| (along.dot(q.p) - mid).abs() < wide).map(|q| out.dot(q.p)).fold(out.dot(at.p), f32::max) + 0.004;
        // (the strap leaves the body for the bag over its last hand's breadth: it ended on the jacket, a gap away from it)
        let rows = strap.pos.len() / per;
        let tail = rows / 6;
        for (end, x) in [(0, a), (rows - 1, c)] {
            let to = along * (mid + (x - mid).signum() * wide * 0.62) + out * (back + deep * 0.9) + Vec3::Y * (top - 0.012 * k);
            let by = to - ends[(end > 0) as usize];
            for i in 0..tail {
                let row = if end == 0 { i } else { end - i };
                let w = (1.0 - i as f32 / tail as f32).powi(2);
                strap.pos[row * per..(row + 1) * per].iter_mut().for_each(|q| *q += by * w);
            }
        }
        let round = if fine.small { 28 } else { 12 };
        let bow = |x: f32| x.signum() * x.abs().powf(0.42);
        // (how far down, how deep, how wide)
        let keys = [(0.0f32, 0.0f32, 0.0f32), (0.0, 0.45, 0.90), (0.03, 0.62, 0.95), (0.25, 0.86, 0.98), (0.60, 1.0, 1.0), (0.92, 1.0, 1.0), (0.985, 0.86, 0.96), (1.0, 0.70, 0.90), (1.0, 0.0, 0.0)];
        let place = |t: f32, a: f32, more: f32| {
            let i = keys[1..8].windows(2).position(|k| t <= k[1].0).unwrap_or(5) + 1;
            let (p, q) = (keys[i], keys[i + 1]);
            let u = ((t - p.0) / (q.0 - p.0).max(1e-4)).clamp(0.0, 1.0);
            let (d, w) = (deep * (p.1 + (q.1 - p.1) * u) + more, wide * (p.2 + (q.2 - p.2) * u) + more);
            along * (mid + bow(a.cos()) * w) + out * (back + deep + bow(a.sin()) * d) + Vec3::Y * (top - t * high)
        };
        let mut case = Bit::default();
        for (i, key) in keys.iter().enumerate() {
            for j in 0..=round {
                let a = j as f32 / round as f32 * std::f32::consts::TAU;
                let p = if i == 0 || i == 8 { along * mid + out * (back + deep) + Vec3::Y * (top - key.0 * high) } else { place(key.0, a, 0.0) };
                case.push(p, [a * wide * 6.0, key.0 * high * 10.0 + if i == 0 { -0.3 } else if i == 8 { 0.3 } else { 0.0 }], &at, if a.sin() < -0.3 { 0.55 } else { 1.0 });
            }
        }
        let row = round as u32 + 1;
        for i in 0..8 {
            for j in 0..row - 1 {
                let (a, c) = (i * row + j, (i + 1) * row + j);
                case.tris.extend([[a, a + 1, c + 1], [a, c + 1, c]]);
            }
        }
        // the flap: over the top and down the front, rounded at its corners
        let (nu, nv) = if fine.small { (18u32, 9u32) } else { (8, 4) };
        let mut flap = Bit::default();
        for j in 0..=nv + 1 {
            for i in 0..=nu {
                let x = i as f32 / nu as f32;
                let t = (j.min(nv) as f32 / nv as f32) * (0.60 - 0.10 * (2.0 * x - 1.0).abs().powi(6));
                // (its edge is as thick as the leather)
                let p = place(t.max(0.002), std::f32::consts::PI * (0.06 + 0.88 * x), if j > nv { 0.0002 } else { 0.0042 });
                flap.push(p, [x * wide * 20.0, t * high * 10.0 + if j > nv { 0.04 } else { 0.0 }], &at, if j > nv { 0.6 } else { 1.0 });
            }
        }
        for j in 0..=nv {
            for i in 0..nu {
                let (a, c) = (j * (nu + 1) + i, (j + 1) * (nu + 1) + i);
                flap.tris.extend([[a, a + 1, c + 1], [a, c + 1, c]]);
            }
        }
        // (whichever way round that came out: a face looks away from the middle of the bag)
        let heart = along * mid + out * (back + deep) + Vec3::Y * (top - high * 0.5);
        for part in [&mut case, &mut flap] {
            for t in &mut part.tris {
                let [a, b, c] = t.map(|i| part.pos[i as usize]);
                if (b - a).cross(c - a).dot((a + b + c) / 3.0 - heart) < 0.0 {
                    t.swap(1, 2);
                }
            }
        }
        b.add(case);
        b.add(flap);
    }
    b.add(strap);
    Sewn { piece: plain_part("bag", g, "leather", b), extra: vec![], cover: vec![], hem: 0.0, made: None }
}
