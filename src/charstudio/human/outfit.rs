//! What people wear when their profile does not say: drawn from the seed for their year, region, sex and age.

use super::profile::{default_garment, named, pattern_color, Garment, Rng};

/// Regions whose dress differs before western clothes went round the world.
pub const REGIONS: &[&str] = &["europe", "east_asia", "middle_east", "africa", "americas"];
/// The year a profile lives in when it names none.
pub const TODAY: f32 = 2025.0;

/// Words for a time, and a year in the middle of it.
pub const PERIODS: &[(&str, f32)] = &[
    ("prehistoric", -8000.0), ("ancient", -100.0), ("roman", 100.0), ("viking", 900.0), ("medieval", 1300.0), ("renaissance", 1550.0), ("tudor", 1550.0), ("colonial", 1760.0), ("georgian", 1770.0),
    ("regency", 1815.0), ("victorian", 1870.0), ("edwardian", 1905.0), ("futuristic", 2060.0),
];

/// Who is being dressed.
pub struct Who<'a> {
    pub year: f32,
    pub region: &'a str,
    pub man: bool,
    pub age: f32,
    /// hair a hat would not sit on
    pub big_hair: bool,
    /// something warm goes over it
    pub cold: bool,
}

struct Draw<'r> {
    rng: &'r mut Rng,
    year: f32,
    out: Vec<Garment>,
}
impl Draw<'_> {
    fn chance(&mut self, p: f32) -> bool {
        self.rng.f() < p
    }
    /// One of these, in one of these colours (none: its usual ones).
    fn put(&mut self, kind: &str, colors: &[&str]) -> &mut Garment {
        let mut g = default_garment(kind, self.year, self.rng);
        if !colors.is_empty() {
            g.color = named(self.rng.pick(colors));
            g.pattern_color = pattern_color(&g.pattern, g.color, 0.0);
        }
        self.out.push(g);
        self.out.last_mut().expect("just pushed")
    }
    fn of(&mut self, kind: &str, colors: &[&str], fabric: &str) {
        let g = self.put(kind, colors);
        g.fabric = fabric.into();
        // (hide and cloth chosen for itself are neither printed nor quilted)
        if fabric != "satin" {
            g.pattern = "plain".into();
        }
    }
}

const HOMESPUN: &[&str] = &["russet", "brown", "woad", "madder", "charcoal", "sage", "undyed", "olive_drab"];
const SOBER: &[&str] = &["black", "charcoal", "dark_brown", "navy", "brown", "slate"];
const LEATHER: &[&str] = &["dark_brown", "brown", "tan_leather"];

pub fn dress(w: &Who, rng: &mut Rng) -> Vec<Garment> {
    // (from a stream of its own: nobody's other clothes change with it)
    let mut own = Rng(rng.0 ^ 0x5a4d_a15f_0071_e5e5);
    let mut out = everyday(w, rng);
    // bare feet in sandals where it is warm, and wherever Rome's roads went; of straw in Japan
    let often = match w.region {
        _ if w.cold || !(-1500.0..1900.0).contains(&w.year) => 0.0,
        "east_asia" => 0.85,
        "middle_east" | "africa" => 0.75,
        _ if w.year < 500.0 => 0.7,
        _ => 0.0,
    };
    let hose = out.iter().any(|g| matches!(g.kind.as_str(), "hose" | "trousers"));
    if let Some(g) = out.iter_mut().find(|g| g.kind == "shoes").filter(|_| !hose && own.f() < often) {
        g.kind = "sandals".into();
        if w.region == "east_asia" {
            g.color = named("oatmeal").map(|x| x * 0.7);
            g.fabric = "linen".into();
        }
    }
    if w.cold && !out.iter().any(|g| matches!(g.kind.as_str(), "coat" | "cloak" | "frock_coat")) {
        out.retain(|g| !matches!(g.kind.as_str(), "shawl" | "jacket" | "suit" | "cardigan" | "hoodie" | "tech_jacket" | "bag"));
        let kind = if w.year < 1830.0 { "cloak" } else { "coat" };
        let mut g = default_garment(kind, w.year, rng);
        g.color = named(rng.pick(&["russet", "charcoal", "dark_brown", "olive_drab", "navy"]));
        out.push(g);
    }
    out
}

fn everyday(w: &Who, rng: &mut Rng) -> Vec<Garment> {
    let y = w.year;
    let child = w.age < 13.0;
    let mut d = Draw { rng, year: y, out: vec![] };
    // dress of other parts of the world, as long as it was everyday dress there
    if (-1500.0..1900.0).contains(&y) {
        match w.region {
            "east_asia" => {
                let c: &[&str] = if w.man { &["slate", "charcoal", "woad", "dark_brown", "navy"] } else { &["woad", "mauve", "dusty_pink", "sage", "madder", "navy"] };
                // (cotton and hemp on the street: silk was for feast days and for the few)
                let fabric = if d.chance(0.06) { "satin" } else { "cotton" };
                let print = !w.man && d.chance(0.4);
                let g = d.put("kimono", c);
                g.fabric = fabric.into();
                if print {
                    g.pattern = "floral".into();
                }
                d.of("shoes", &["dark_brown", "black"], "suede");
                return d.out;
            }
            "middle_east" => {
                d.of("robe", &["undyed", "oatmeal", "off_white", "russet", "woad", "brown"], "linen");
                d.of("shoes", LEATHER, "suede");
                if !child {
                    d.of("headscarf", &["off_white", "undyed", "madder", "black"], "linen");
                }
                if w.man && d.chance(0.3) {
                    d.put("cloak", &["brown", "dark_brown", "charcoal"]);
                }
                return d.out;
            }
            "africa" => {
                let bright: &[&str] = &["off_white", "woad", "mustard", "madder", "undyed", "rust"];
                let print = d.chance(0.4);
                let g = d.put(if w.man { "robe" } else { "gown" }, bright);
                g.fabric = "cotton".into();
                if print {
                    g.pattern = "stripes".into();
                }
                d.of("shoes", LEATHER, "suede");
                if !w.man && !child {
                    d.of("headscarf", bright, "cotton");
                }
                return d.out;
            }
            _ => {}
        }
    }
    if y < -3000.0 {
        // hides, sewn
        d.of("tunic", &["tan_leather", "brown", "russet", "dark_brown"], "suede");
        d.of("hose", &["brown", "dark_brown", "tan_leather"], "suede");
        d.of("boots", LEATHER, "suede");
        if d.chance(0.5) {
            d.of("cloak", &["dark_brown", "brown", "grey"], "wool");
        }
    } else if y < 500.0 {
        if w.man || child {
            d.of("tunic", &["undyed", "off_white", "oatmeal", "madder", "weld", "russet"], "linen");
        } else {
            d.of("robe", &["undyed", "off_white", "weld", "madder", "sage", "woad"], "linen");
        }
        d.of("shoes", LEATHER, "suede");
        if d.chance(0.35) {
            d.put(if w.man { "cloak" } else { "shawl" }, &["madder", "russet", "undyed", "woad"]);
        }
    } else if y < 1500.0 {
        if w.man {
            let f = if d.chance(0.5) { "wool" } else { "linen" };
            d.of("tunic", HOMESPUN, f);
            d.put("hose", &["brown", "charcoal", "russet", "undyed", "woad"]);
            let k = if d.chance(0.35) { "boots" } else { "shoes" };
            d.of(k, LEATHER, "suede");
            if !child && d.chance(0.35) {
                d.put("cloak", &["russet", "charcoal", "woad", "olive_drab", "brown"]);
            }
            if d.chance(0.3) {
                d.of("coif", &["undyed", "off_white"], "linen");
            }
        } else {
            d.of("gown", HOMESPUN, "wool");
            d.of("shoes", LEATHER, "suede");
            if !child {
                d.of("headscarf", &["off_white", "undyed", "oatmeal"], "linen");
                if d.chance(0.45) {
                    d.of("apron", &["undyed", "off_white"], "linen");
                } else if d.chance(0.35) {
                    d.put("cloak", &["russet", "charcoal", "woad", "brown"]);
                }
            }
            d.put("belt", LEATHER);
        }
    } else if y < 1830.0 {
        if w.man {
            d.of("chemise", &["off_white", "undyed", "white"], "linen");
            d.of("breeches", &["dark_brown", "charcoal", "khaki", "russet", "black"], "wool");
            let k = if d.chance(0.3) { "boots" } else { "shoes" };
            d.of(k, &["black", "dark_brown"], "leather");
            let rich = d.chance(0.4);
            if !child || d.chance(0.5) {
                d.of("waistcoat", if rich { &["mustard", "madder", "cream", "slate"] } else { &["russet", "brown", "sage", "charcoal", "madder"] }, if rich { "satin" } else { "wool" });
            }
            if y >= 1660.0 && !child && d.chance(0.6) {
                d.put("frock_coat", &["dark_brown", "navy", "burgundy", "slate", "forest", "russet"]);
            } else if d.chance(0.2) {
                d.put("cloak", SOBER);
            }
            if y > 1795.0 && !child && d.chance(0.45) {
                d.put("top_hat", &["black", "black", "dark_brown"]);
            }
        } else {
            let print = y > 1700.0 && d.chance(0.35);
            let g = d.put("gown", if y > 1795.0 { &["off_white", "cream", "dusty_pink", "sky", "sage"] } else { &["woad", "madder", "sage", "russet", "dusty_pink", "slate", "mustard"] });
            if print {
                g.pattern = "floral".into();
            }
            d.put("shoes", &["black", "dark_brown"]);
            if !child && d.chance(0.55) {
                d.of("coif", &["off_white", "white"], "linen");
            } else if y > 1780.0 && d.chance(0.4) {
                d.put("bonnet", &["oatmeal", "cream", "black"]);
            }
            if d.chance(0.4) && y < 1795.0 {
                d.of("apron", &["off_white", "undyed"], "linen");
            } else if d.chance(0.4) {
                d.put("shawl", &["madder", "cream", "woad", "mustard"]);
            }
        }
    } else if y < 1915.0 {
        if w.man {
            d.put("shirt", &["off_white", "white", "cream"]).pattern = "plain".into();
            d.of(if child { "breeches" } else { "trousers" }, SOBER, "wool");
            let k = if d.chance(0.35) { "boots" } else { "shoes" };
            d.put(k, &["black", "black", "dark_brown"]);
            let rich = d.chance(0.45);
            d.of("waistcoat", if rich { &["burgundy", "slate", "charcoal", "forest"] } else { &["brown", "charcoal", "dark_brown", "olive_drab"] }, if rich { "satin" } else { "wool" });
            if !child {
                d.put("tie", &["black", "burgundy", "navy"]);
                if rich {
                    d.put("frock_coat", &["black", "charcoal", "dark_brown"]);
                    if d.chance(0.6) {
                        d.put("top_hat", &["black"]);
                    }
                } else {
                    if d.chance(0.6) {
                        d.of("suit", &["brown", "charcoal", "dark_brown", "slate"], "wool");
                    }
                    let hat = if d.chance(0.5) { "flat_cap" } else { "bowler" };
                    if d.chance(0.65) {
                        d.put(hat, &["black", "brown", "charcoal"]);
                    }
                }
            } else if d.chance(0.6) {
                d.put("flat_cap", &["brown", "charcoal", "grey"]);
            }
        } else if d.chance(0.6) || child {
            d.put("gown", &["burgundy", "slate", "forest", "brown", "mauve", "navy", "charcoal", "woad"]);
            d.put("boots", &["black", "dark_brown"]);
            if d.chance(0.4) {
                d.put("shawl", &["burgundy", "charcoal", "cream", "forest"]).pattern = "tartan".into();
            } else if d.chance(0.35) {
                d.of("apron", &["off_white", "white"], "cotton");
            }
            if d.chance(0.45) && !w.big_hair {
                d.put("bonnet", &["black", "cream", "brown", "slate"]);
            }
        } else {
            d.of("blouse", &["off_white", "white", "cream"], "cotton");
            d.of("skirt", &["black", "charcoal", "navy", "dark_brown", "forest"], "wool");
            d.put("belt", &["black", "dark_brown"]);
            d.put("boots", &["black", "dark_brown"]);
            if d.chance(0.35) {
                d.put("shawl", &["burgundy", "charcoal", "forest"]);
            } else if d.chance(0.4) && !w.big_hair {
                d.put("straw_hat", &["oatmeal", "cream"]);
            }
        }
    } else if y < 1965.0 {
        let fifties = y >= 1938.0;
        if w.man {
            d.put("shirt", &["off_white", "white", "sky", "cream"]);
            let jeans = fifties && w.age < 30.0 && d.chance(0.45);
            if jeans {
                d.put("jeans", &["denim"]);
            } else {
                d.of(if child { "shorts" } else { "trousers" }, &["charcoal", "brown", "slate", "khaki", "navy", "grey"], "wool");
            }
            d.put("shoes", &["black", "dark_brown", "brown"]);
            if child {
                d.put("sweater", &["forest", "burgundy", "navy", "grey"]);
                if d.chance(0.5) {
                    d.put("flat_cap", &["grey", "brown"]);
                }
            } else {
                match (d.rng.f() * 4.0) as usize {
                    0 | 1 if !jeans => {
                        d.put("tie", &["burgundy", "navy", "forest", "mustard"]);
                        let c = ["charcoal", "brown", "slate", "navy", "grey"][(d.rng.f() * 5.0) as usize % 5];
                        if !fifties {
                            d.of("waistcoat", &[c], "wool");
                        }
                        d.of("suit", &[c], "wool");
                    }
                    2 => {
                        d.put("cardigan", &["oatmeal", "burgundy", "forest", "slate"]);
                    }
                    _ if jeans => {
                        d.of("jacket", &["black", "dark_brown"], "leather");
                    }
                    _ => {
                        d.of("waistcoat", &["brown", "charcoal", "slate"], "wool");
                    }
                }
                if d.chance(0.5) && !jeans {
                    let h = if fifties { "hat" } else { ["flat_cap", "hat", "straw_hat", "flat_cap"][(d.rng.f() * 4.0) as usize % 4] };
                    d.put(h, if h == "straw_hat" { &["oatmeal"] } else { &["brown", "charcoal", "grey", "dark_brown"] });
                }
            }
        } else {
            if d.chance(0.65) || child || !fifties {
                let pat = if fifties { ["dots", "floral", "plain", "check"] } else { ["plain", "plain", "floral", "plain"] }[(d.rng.f() * 4.0) as usize % 4];
                let g = d.put("dress", if fifties { &["madder", "navy", "sky", "mustard", "teal", "dusty_pink", "cream"] } else { &["mauve", "cream", "teal", "burgundy", "black", "sage", "dusty_pink"] });
                g.pattern = pat.into();
                if !fifties {
                    g.fabric = "satin".into();
                }
            } else {
                d.put("blouse", &["off_white", "cream", "sky", "dusty_pink"]);
                d.of("skirt", &["charcoal", "navy", "burgundy", "forest", "slate"], "wool");
                d.put("belt", &["black", "brown"]);
            }
            d.put("shoes", &["black", "dark_brown", "burgundy"]);
            if d.chance(0.35) {
                d.put("cardigan", &["cream", "dusty_pink", "sky", "oatmeal", "navy"]);
            } else if d.chance(0.3) && !child {
                d.put("coat", &["burgundy", "khaki", "charcoal", "forest"]);
            }
        }
    } else if y < 1990.0 {
        let eighties = y >= 1977.0;
        let loud: &[&str] = if eighties { &["red", "teal", "purple", "yellow", "white", "blue", "pink", "black"] } else { &["mustard", "rust", "brown", "cream", "forest", "burgundy"] };
        match (d.rng.f() * 4.0) as usize {
            0 => {
                let k = if eighties { "sweater" } else { "turtleneck" };
                d.put(k, loud);
            }
            1 => {
                d.put("shirt", loud).pattern = if eighties { "check" } else { "floral" }.into();
            }
            2 if !w.man && !child => {
                d.put("blouse", loud);
            }
            _ => {
                d.put("tshirt", loud);
            }
        }
        if !w.man && d.chance(0.3) {
            d.put(if eighties { "leggings" } else { "skirt" }, &["black", "navy", "brown"]);
        } else {
            let k = if d.chance(0.65) { "jeans" } else { "chinos" };
            d.put(k, &["denim", "denim", "navy", "khaki"]);
        }
        d.put("shoes", if eighties { &["white", "white", "red", "black"] } else { &["brown", "tan_leather", "dark_brown"] });
        if d.chance(0.5) {
            let f = if d.chance(0.5) { "denim" } else if eighties { "leather" } else { "corduroy" };
            let c = if f == "denim" { "denim" } else if eighties { "black" } else { "brown" };
            d.of("jacket", &[c], f);
        }
    } else if y < 2036.0 {
        modern(w, &mut d);
    } else {
        // plain technical cloth, clean seams, few colours
        let c: &[&str] = &["slate", "charcoal", "off_white", "sage", "grey", "teal"];
        let k = if d.chance(0.5) { "tshirt" } else { "turtleneck" };
        d.put(k, &["off_white", "charcoal", "grey"]).pattern = "plain".into();
        d.of("tech_jacket", c, "satin");
        d.of("joggers", &["charcoal", "slate", "black"], "satin");
        d.put("shoes", &["white", "black", "grey"]);
        if d.chance(0.25) {
            d.of("bag", &["black", "charcoal"], "satin");
        }
    }
    d.out
}

/// What is on any street today.
fn modern(w: &Who, d: &mut Draw) {
    let child = w.age < 13.0;
    let young = w.age < 32.0;
    let old = w.age > 62.0;
    let r = d.rng.f();
    if !w.man && r < if child { 0.3 } else { 0.17 } {
        d.put("dress", &[]);
        if d.chance(0.4) {
            let k = if d.chance(0.6) { "cardigan" } else { "jacket" };
            d.put(k, &["denim", "cream", "oatmeal", "navy", "sage"]);
        }
        d.put("shoes", &["white", "black", "brown", "oatmeal"]);
    } else if !child && !old && r > 0.88 {
        // on the way to work
        let c = ["charcoal", "navy", "slate", "grey"][(d.rng.f() * 4.0) as usize % 4];
        d.put("shirt", &["white", "sky", "off_white"]);
        d.put("trousers", &[c]);
        d.put("suit", &[c]);
        d.put("shoes", &["black", "dark_brown", "brown"]);
        if w.man && d.chance(0.5) {
            d.put("tie", &["burgundy", "navy", "forest", "slate"]);
        }
        if d.chance(0.3) {
            d.of("bag", &["black", "dark_brown"], "leather");
        }
        return;
    } else {
        let top = d.rng.f();
        match () {
            _ if child => {
                d.put(if top < 0.65 { "tshirt" } else { "polo" }, &[]);
            }
            _ if !w.man && top < 0.18 => {
                d.put("blouse", &[]);
            }
            _ if top < 0.62 => {
                d.put("tshirt", &[]);
            }
            _ if old && top < 0.75 || w.man && top < 0.70 => {
                d.put("polo", &[]);
            }
            _ => {
                d.put("shirt", &[]);
            }
        }
        let l = d.rng.f();
        let legs = match () {
            _ if !w.man && l < 0.12 => "leggings",
            _ if !w.man && l < 0.22 => "skirt",
            _ if (child || young) && l < 0.30 => "joggers",
            // (one grown-up in ten: this is a street, not a beach)
            _ if !old && l < if child { 0.40 } else { [[0.28, 0.12], [0.38, 0.40]][young as usize][w.man as usize] } => "shorts",
            _ if old && l < 0.45 => "trousers",
            _ if l < 0.62 => "chinos",
            _ => "jeans",
        };
        d.put(legs, &[]);
        let m = d.rng.f();
        if legs != "shorts" || m < 0.2 {
            match () {
                _ if m < if young { 0.26 } else { 0.10 } => {
                    d.put("hoodie", &[]);
                }
                _ if m < 0.36 => {
                    d.put("sweater", &[]);
                }
                _ if m < if w.man { 0.42 } else { 0.50 } => {
                    d.put("cardigan", &[]);
                }
                _ if m < 0.72 => {
                    d.put("jacket", &[]);
                }
                _ if m < 0.80 && !child => {
                    d.put("coat", &[]);
                }
                _ => {}
            }
            if d.chance(0.10) {
                d.put("scarf", &[]);
            }
        }
        let k = if !child && legs != "shorts" && d.chance(0.16) { "boots" } else { "shoes" };
        d.put(k, &[]);
        if d.chance(0.12) && !w.big_hair {
            let k = if d.chance(0.6) { "cap" } else { "beanie" };
            d.put(k, &[]);
        }
        if !child && d.chance(0.14) {
            d.of("bag", &["black", "dark_brown", "tan_leather"], "leather");
        }
        set_apart(d);
    }
}

/// Nobody goes out in one light grey from the collar to the shoes: what lies on or beside something of its own shade
/// takes another one (dark on dark is an outfit).
fn set_apart(d: &mut Draw) {
    let tone = |c: [f32; 3]| c.map(|x| x.max(0.0).cbrt());
    let same = |a: [f32; 3], b: [f32; 3]| {
        let (p, q) = (tone(a), tone(b));
        a.iter().sum::<f32>() > 0.24 && (0..3).map(|i| (p[i] - q[i]).abs()).sum::<f32>() < 0.42
    };
    // (from the legs up: jeans stay blue)
    let mut order: Vec<usize> = vec![];
    for slot in ["dress", "legs", "top", "mid", "outer"] {
        order.extend((0..d.out.len()).filter(|&i| super::profile::slot(&d.out[i].kind) == slot));
    }
    for k in 1..order.len() {
        let worn: Vec<[f32; 3]> = order[..k].iter().map(|&i| d.out[i].color).collect();
        let i = order[k];
        // (checks and stripes are two shades already)
        let one = matches!(d.out[i].pattern.as_str(), "plain" | "camo" | "marl" | "quilted" | "print" | "side_stripes" | "tipped");
        if !one || !worn.iter().any(|&c| same(d.out[i].color, c)) {
            continue;
        }
        const OTHER: [&str; 8] = ["navy", "white", "charcoal", "burgundy", "forest", "sky", "black", "oatmeal"];
        let from = d.rng.f() * 8.0;
        if let Some(c) = (0..8).map(|n| named(OTHER[(from as usize + n) % 8])).find(|&c| !worn.iter().any(|&w| same(c, w))) {
            d.out[i].color = c;
            if d.out[i].pattern != "plain" {
                d.out[i].pattern_color = pattern_color(&d.out[i].pattern, c, d.rng.f());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::profile;
    use serde_json::json;

    #[test]
    fn nobody_wears_one_light_shade_all_over() {
        for seed in 0..400 {
            let r = profile::resolve(&json!({"seed": seed, "age": 20 + seed % 50, "year": 2020})).unwrap();
            let of = |s: &str| r.clothing.iter().find(|g| profile::slot(&g.kind) == s);
            // (a suit is one cloth)
            if r.clothing.iter().any(|g| g.kind == "suit") {
                continue;
            }
            let (Some(legs), Some(over)) = (of("legs"), of("outer").or(of("mid")).or(of("top"))) else { continue };
            let light = legs.color.iter().sum::<f32>() > 0.6 && over.color.iter().sum::<f32>() > 0.6;
            let near = (0..3).all(|i| (legs.color[i] - over.color[i]).abs() < 0.03);
            assert!(!(light && near && over.pattern == "plain"), "{seed}: {} and {} are both {:?}", legs.kind, over.kind, legs.color);
        }
    }
}
