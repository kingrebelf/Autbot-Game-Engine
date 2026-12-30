//! Expressions and lip shapes: each of the generator's blend shapes is a mix of MakeHuman's measured expression
//! units, so the lids, brows, lips, teeth and tongue move together the way the scanned faces did.

use super::pack::pack;
use glam::Vec3;

/// The cinematics' visemes in order (`sil`, the rest shape, has no blend shape).
pub const VISEMES: &[&str] = &["sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou"];

/// Which half of the face a unit acts on.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Both,
    Left,
}
use Side::*;

/// (blend shape, [(unit, weight, side)])
const RECIPES: &[(&str, &[(&str, f32, Side)])] = &[
    ("blink_l", &[("eye-left-closure", 1.0, Both)]),
    ("blink_r", &[("eye-right-closure", 1.0, Both)]),
    ("blink", &[("eye-left-closure", 1.0, Both), ("eye-right-closure", 1.0, Both)]),
    ("eyes_wide", &[("eye-left-opened-up", 0.9, Both), ("eye-right-opened-up", 0.9, Both)]),
    ("eyes_narrow", &[("eye-left-slit", 0.9, Both), ("eye-right-slit", 0.9, Both)]),
    ("brow_up", &[("eyebrows-left-up", 0.9, Both), ("eyebrows-right-up", 0.9, Both)]),
    ("brow_down", &[("eyebrows-left-down", 1.0, Both), ("eyebrows-right-down", 1.0, Both)]),
    ("brow_inner_up", &[("eyebrows-left-inner-up", 1.6, Both), ("eyebrows-right-inner-up", 1.6, Both)]),
    // a smile reaches the eyes
    ("smile", &[("mouth-corner-puller", 0.70, Both), ("mouth-retraction", 0.10, Both), ("eye-left-slit", 0.22, Both), ("eye-right-slit", 0.22, Both)]),
    ("smile_left", &[("mouth-corner-puller", 0.85, Left), ("eye-left-slit", 0.2, Both)]),
    ("frown", &[("mouth-depression", 0.8, Both), ("eyebrows-left-inner-up", 0.25, Both), ("eyebrows-right-inner-up", 0.25, Both)]),
    ("cheek_raise", &[("eye-left-slit", 0.55, Both), ("eye-right-slit", 0.55, Both), ("nose-left-elevation", 0.25, Both), ("nose-right-elevation", 0.25, Both)]),
    ("sneer", &[("nose-left-elevation", 0.9, Both), ("nose-right-elevation", 0.9, Both), ("mouth-upward-retraction", 0.3, Both), ("eyebrows-left-down", 0.3, Both), ("eyebrows-right-down", 0.3, Both)]),
    ("jaw_open", &[("mouth-open", 1.0, Both)]),
    ("PP", &[("mouth-compression", 0.9, Both)]),
    ("FF", &[("mouth-open", 0.10, Both), ("mouth-upward-retraction", 0.35, Both), ("mouth-compression", 0.35, Both)]),
    ("TH", &[("mouth-open", 0.24, Both), ("mouth-parling", 0.2, Both)]),
    ("DD", &[("mouth-open", 0.22, Both), ("mouth-retraction", 0.15, Both)]),
    ("kk", &[("mouth-open", 0.28, Both), ("mouth-retraction", 0.1, Both)]),
    ("CH", &[("mouth-open", 0.16, Both), ("mouth-protusion", 0.55, Both), ("mouth-eversion", 0.45, Both)]),
    ("SS", &[("mouth-open", 0.10, Both), ("mouth-parling", 0.35, Both), ("mouth-retraction", 0.35, Both)]),
    ("nn", &[("mouth-open", 0.17, Both), ("mouth-part-later", 0.2, Both)]),
    ("RR", &[("mouth-open", 0.18, Both), ("mouth-protusion", 0.4, Both), ("mouth-pursing", 0.15, Both)]),
    ("aa", &[("mouth-open", 0.62, Both), ("mouth-upward-retraction", 0.22, Both)]),
    ("E", &[("mouth-open", 0.30, Both), ("mouth-retraction", 0.45, Both), ("mouth-upward-retraction", 0.25, Both)]),
    ("ih", &[("mouth-open", 0.26, Both), ("mouth-retraction", 0.3, Both), ("mouth-parling", 0.15, Both)]),
    ("oh", &[("mouth-open", 0.5, Both), ("mouth-protusion", 0.35, Both), ("mouth-pursing", 0.35, Both)]),
    ("ou", &[("mouth-open", 0.24, Both), ("mouth-protusion", 0.45, Both), ("mouth-pursing", 0.7, Both)]),
];

/// Every blend shape the generator makes, in order (`sil`, the rest shape, has none).
pub fn morph_names() -> Vec<&'static str> {
    RECIPES.iter().map(|r| r.0).collect()
}

/// Other names the same shapes go by (the cinematics' expression names; the common viseme spellings).
pub fn alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "brow_raise" => "brow_up",
        "eyes_closed" | "eyesclosed" => "blink",
        "mbp" | "pp" | "m" | "b" | "p" => "PP",
        "fv" | "ff" | "f" | "v" => "FF",
        "th" => "TH",
        "dd" | "d" | "t" => "DD",
        "kk" | "k" | "g" => "kk",
        "ch" | "sh" | "j" => "CH",
        "ss" | "s" | "z" => "SS",
        "nn" | "n" | "l" => "nn",
        "rr" | "r" => "RR",
        "a" | "ah" => "aa",
        "e" | "ee" => "E",
        "i" | "ih" => "ih",
        "o" | "oh" => "oh",
        "u" | "oo" | "ou" | "w" => "ou",
        _ => return None,
    })
}

/// How far a blend shape moves every base-mesh vertex (MakeHuman units).
pub fn movement(name: &str) -> Vec<Vec3> {
    movement_from(name, [0.0; 2])
}

/// The same on a face whose lids already rest partly closed (`lids`, body.rs): a blink only goes the rest of the way.
pub fn movement_from(name: &str, lids: [f32; 2]) -> Vec<Vec3> {
    let p = pack();
    let mut d = vec![Vec3::ZERO; p.base.len()];
    let Some((_, units)) = RECIPES.iter().find(|r| r.0 == name) else { return d };
    for (u, w, side) in *units {
        if *u == "mouth-corner-puller" {
            for (i, o) in smile().iter().enumerate() {
                d[i] += *o * *w * if matches!(side, Left) { super::rig::sstep(-0.10, 0.12, p.base[i].x) } else { 1.0 };
            }
            continue;
        }
        let w = w * match *u {
            "eye-left-closure" => 1.0 - lids[0],
            "eye-right-closure" => 1.0 - lids[1],
            _ => 1.0,
        };
        match side {
            Both => p.add(&format!("e/{u}"), w, &mut d),
            Left => {
                let mut one = vec![Vec3::ZERO; d.len()];
                p.add(&format!("e/{u}"), w, &mut one);
                for (i, o) in one.iter().enumerate() {
                    // (fading over the middle of the lips)
                    d[i] += *o * super::rig::sstep(-0.10, 0.12, p.base[i].x);
                }
            }
        }
    }
    d
}

/// `mouth-corner-puller` with a cheek that gives way: as it comes, the skin a finger's breadth beside the mouth stays where
/// it is and all of the pull folds up in one short hard line at each corner. The lips move as they did; the skin beside them
/// takes the movement of its surroundings, more of it the further out.
pub fn smile() -> &'static [Vec3] {
    static SMILE: std::sync::OnceLock<Vec<Vec3>> = std::sync::OnceLock::new();
    SMILE.get_or_init(|| {
        const REACH: f32 = 0.11; // decimetres
        let p = pack();
        let mut pull = vec![Vec3::ZERO; p.base.len()];
        p.add("e/mouth-corner-puller", 1.0, &mut pull);
        let red: Vec<Vec3> = movement("ou").iter().zip(&p.base).filter(|(m, _)| m.length() > 0.05).map(|(_, b)| *b).collect();
        let (lo, hi) = red.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), q| (a.min(*q), b.max(*q)));
        let round: Vec<usize> = (0..p.base.len()).filter(|&i| p.base[i].cmpge(lo - 0.6).all() && p.base[i].cmple(hi + 0.6).all()).collect();
        let mut out = pull.clone();
        for &i in &round {
            let b = p.base[i];
            let off = red.iter().map(|q| q.distance_squared(b)).fold(f32::MAX, f32::min).sqrt();
            let k = super::rig::sstep(0.0, 0.07, off);
            if k == 0.0 {
                continue;
            }
            let (mut sum, mut all) = (Vec3::ZERO, 0.0);
            for &j in &round {
                let g = (-p.base[j].distance_squared(b) / (REACH * REACH)).exp();
                sum += pull[j] * g;
                all += g;
            }
            out[i] = pull[i].lerp(sum / all.max(1e-6), k);
        }
        out
    })
}

/// The base vertices a talking, blinking face cannot do without: the lids' edges and the lips.
pub fn lids_and_lips() -> &'static [bool] {
    static KEEP: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| {
        let (lids, lips) = (movement("blink"), movement("ou"));
        // (decimetres)
        lids.iter().zip(&lips).map(|(a, b)| a.length() > 0.01 || b.length() > 0.05).collect()
    })
}
