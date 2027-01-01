//! Character profiles: the JSON a person or an agent writes, checked and resolved into concrete numbers.
//!
//! Every field is optional. What a profile leaves out is drawn from its seed (plausible for the age and sex
//! it has), so `{"seed": 7}` is a whole person and `{"seed": 7, "age": 70}` is the same person grown old.
//! A `describe` sentence ("a tall, heavy-set bearded man in his fifties") sets fields by keyword; numbers
//! written in the profile win over words. `Resolved` is the full result, and `Resolved::to_json` writes it
//! back as a profile that regenerates the same character.

use serde_json::{json, Map, Value};

/// Face sliders, each -1 .. 1 (0 is the average face for the age and sex).
pub const FACE: &[&str] = &[
    "jaw_width", "chin", "cheekbones", "nose_length", "nose_width", "nose_bridge", "eye_size", "eye_spacing", "eye_tilt", "brow", "lip_fullness", "lip_width", "ear_size", "forehead",
];
/// Body proportion sliders, each -1 .. 1.
pub const BODY: &[&str] = &["shoulder_width", "hip_width", "leg_length", "arm_length", "head_size", "neck_length", "torso_length", "chest"];
pub const HAIR_STYLES: &[&str] = &["bald", "buzz", "short", "bob", "long", "ponytail", "fade", "curly", "afro", "bun"];
pub const FACIAL_HAIR: &[&str] = &["none", "stubble", "moustache", "goatee", "beard"];
pub const GARMENTS: &[&str] = &[
    "tshirt", "shirt", "jacket", "trousers", "jeans", "shorts", "dress", "shoes", "boots", "hat", "coat", "skirt", "suit", "vest", "leggings", "overalls", "cap", "hardhat", "police_cap",
    // today's others
    "polo", "blouse", "sweater", "turtleneck", "hoodie", "cardigan", "waistcoat", "chinos", "joggers", "tie", "scarf", "belt", "bag", "beanie", "flat_cap", "tech_jacket",
    // of other times and places
    "tunic", "hose", "robe", "kimono", "gown", "chemise", "breeches", "frock_coat", "cloak", "shawl", "apron", "coif", "headscarf", "bonnet", "straw_hat", "bowler", "top_hat", "sandals",
];
/// Whose faces a person takes after (shares that sum to one).
pub const ANCESTRY: &[&str] = &["caucasian", "african", "asian"];
pub const PATTERNS: &[&str] = &["plain", "stripes", "check", "denim", "knit", "pinstripe", "breton", "tartan", "herringbone", "dots", "floral", "windowpane", "fairisle", "print", "chest_band", "contrast_sleeves", "colour_block", "side_stripes", "tipped", "marl", "camo", "quilted"];
/// What a garment is made of (fabric.rs `STUFFS`; each garment has its usual one).
pub const FABRICS: &[&str] = &["cotton", "twill", "denim", "jersey", "knit", "wool", "leather", "satin", "corduroy", "linen", "suede"];
pub const DETAILS: &[&str] = &["crowd", "standard", "hero"];
const TOP: &[&str] = &["preset", "name", "seed", "describe", "sex", "age", "ancestry", "height", "weight", "muscle", "posture", "body", "face", "skin", "eyes", "hair", "facial_hair", "clothing", "detail", "year", "region", "cold"];

/// Named skin tones: (melanin, redness).
pub const TONES: &[(&str, f32, f32)] = &[
    ("pale", 0.04, 0.55),
    ("fair", 0.10, 0.5),
    ("light", 0.18, 0.45),
    ("medium", 0.32, 0.4),
    ("olive", 0.42, 0.3),
    ("tan", 0.5, 0.35),
    ("brown", 0.66, 0.35),
    ("dark", 0.82, 0.3),
    ("deep", 0.95, 0.3),
];
/// Named colours (linear rgb) for eyes, hair and clothes.
pub const COLORS: &[(&str, [f32; 3])] = &[
    ("black", [0.012, 0.011, 0.010]),
    ("dark_brown", [0.035, 0.020, 0.012]),
    ("brown", [0.09, 0.045, 0.02]),
    ("auburn", [0.20, 0.06, 0.025]),
    ("red", [0.35, 0.08, 0.03]),
    ("ginger", [0.265, 0.142, 0.086]),
    ("blonde", [0.47, 0.335, 0.185]),
    ("platinum", [0.75, 0.68, 0.55]),
    ("grey", [0.38, 0.37, 0.36]),
    ("white", [0.78, 0.78, 0.76]),
    ("blue", [0.10, 0.22, 0.42]),
    ("green", [0.12, 0.25, 0.12]),
    ("hazel", [0.22, 0.16, 0.06]),
    ("amber", [0.35, 0.18, 0.04]),
    ("navy", [0.014, 0.019, 0.040]),
    ("charcoal", [0.03, 0.03, 0.032]),
    ("khaki", [0.27, 0.222, 0.148]),
    ("olive_drab", [0.075, 0.078, 0.042]),
    ("burgundy", [0.070, 0.0080, 0.0215]),
    ("cream", [0.66, 0.60, 0.47]),
    ("sky", [0.33, 0.42, 0.53]),
    ("denim", [0.045, 0.066, 0.115]),
    ("tan_leather", [0.25, 0.12, 0.05]),
    ("undyed", [0.52, 0.44, 0.31]),
    ("off_white", [0.68, 0.65, 0.59]),
    ("oatmeal", [0.48, 0.41, 0.31]),
    ("madder", [0.17, 0.045, 0.032]),
    ("rust", [0.20, 0.072, 0.032]),
    ("russet", [0.115, 0.062, 0.037]),
    ("woad", [0.07, 0.115, 0.19]),
    ("weld", [0.33, 0.24, 0.10]),
    ("mustard", [0.29, 0.175, 0.045]),
    ("sage", [0.20, 0.235, 0.155]),
    ("forest", [0.022, 0.055, 0.032]),
    ("teal", [0.030, 0.085, 0.095]),
    ("slate", [0.085, 0.10, 0.125]),
    ("mauve", [0.19, 0.125, 0.175]),
    ("dusty_pink", [0.40, 0.235, 0.225]),
    ("yellow", [0.50, 0.36, 0.10]),
    ("pink", [0.50, 0.28, 0.30]),
    ("purple", [0.10, 0.05, 0.135]),
    ("orange", [0.42, 0.15, 0.045]),
    ("hi_vis_yellow", [0.62, 0.85, 0.04]),
    ("hi_vis_orange", [0.95, 0.20, 0.02]),
];

/// One piece of clothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Garment {
    pub kind: String,
    pub color: [f32; 3],
    pub pattern: String,
    pub pattern_color: [f32; 3],
    /// what it is made of (FABRICS; empty: what such a garment usually is)
    pub fabric: String,
}

/// Every number a character is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub name: String,
    pub seed: u64,
    /// 0 female .. 1 male
    pub sex: f32,
    pub age: f32,
    pub height: f32,
    /// 0 very thin .. 0.5 average .. 1 obese
    pub weight: f32,
    pub muscle: f32,
    /// 0 upright .. 1 stooped
    pub posture: f32,
    /// ANCESTRY shares, in that order
    pub ancestry: [f32; 3],
    /// BODY sliders, in that order
    pub body: Vec<f32>,
    /// FACE sliders, in that order
    pub face: Vec<f32>,
    pub melanin: f32,
    pub redness: f32,
    pub freckles: f32,
    pub weathering: f32,
    pub skin_roughness: f32,
    pub eye_color: [f32; 3],
    pub hair_style: String,
    pub hair_color: [f32; 3],
    pub facial_hair: String,
    pub facial_hair_color: [f32; 3],
    pub clothing: Vec<Garment>,
    /// the year (below 0: BC) and region this person lives in: what they wear if the profile does not say, and how it
    /// is cut
    pub year: f32,
    pub region: String,
    pub detail: String,
}

impl Resolved {
    pub fn b(&self, name: &str) -> f32 {
        BODY.iter().position(|n| *n == name).map(|i| self.body[i]).unwrap_or(0.0)
    }
    pub fn f(&self, name: &str) -> f32 {
        FACE.iter().position(|n| *n == name).map(|i| self.face[i]).unwrap_or(0.0)
    }

    /// The profile again, with every field written out (regenerates the same character).
    pub fn to_json(&self) -> Value {
        let r3 = |x: f32| (x * 1000.0).round() / 1000.0;
        let c3 = |c: [f32; 3]| json!([r3(c[0]), r3(c[1]), r3(c[2])]);
        let body: Map<String, Value> = BODY.iter().zip(&self.body).map(|(k, v)| (k.to_string(), json!(r3(*v)))).collect();
        let face: Map<String, Value> = FACE.iter().zip(&self.face).map(|(k, v)| (k.to_string(), json!(r3(*v)))).collect();
        json!({
            "name": self.name, "seed": self.seed, "sex": r3(self.sex), "age": r3(self.age), "height": r3(self.height),
            "weight": r3(self.weight), "muscle": r3(self.muscle), "posture": r3(self.posture),
            "ancestry": {"european": r3(self.ancestry[0]), "african": r3(self.ancestry[1]), "asian": r3(self.ancestry[2])},
            "body": body, "face": face,
            "skin": {"melanin": r3(self.melanin), "redness": r3(self.redness), "freckles": r3(self.freckles), "weathering": r3(self.weathering), "roughness": r3(self.skin_roughness)},
            "eyes": {"color": c3(self.eye_color)},
            "hair": {"style": self.hair_style, "color": c3(self.hair_color)},
            "facial_hair": {"style": self.facial_hair, "color": c3(self.facial_hair_color)},
            "clothing": self.clothing.iter().map(|g| json!({"garment": g.kind, "color": c3(g.color), "pattern": g.pattern, "pattern_color": c3(g.pattern_color), "fabric": if g.fabric.is_empty() { Value::Null } else { json!(g.fabric) }})).collect::<Vec<_>>(),
            "year": r3(self.year), "region": self.region,
            "detail": self.detail,
        })
    }

    /// A short hash of everything that shapes the character (cache key).
    pub fn hash(&self) -> u64 {
        let s = self.to_json().to_string();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in s.bytes().chain(super::GENERATOR_VERSION.bytes()) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        h
    }
}

/// A small deterministic random generator (splitmix64).
#[derive(Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    pub fn u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// 0 .. 1
    pub fn f(&mut self) -> f32 {
        (self.u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// roughly normal (sum of three uniforms), mean 0, deviation `sd`
    pub fn normal(&mut self, sd: f32) -> f32 {
        (self.f() + self.f() + self.f() - 1.5) * 2.0 * sd
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[(self.u64() % v.len() as u64) as usize]
    }
}

fn suggest<'a>(word: &str, options: impl Iterator<Item = &'a str>) -> String {
    fn lev(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push((prev[j] + (ca != *cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1));
            }
            prev = cur;
        }
        prev[b.len()]
    }
    let best = options.map(|o| (lev(word, o), o)).min();
    match best {
        Some((d, o)) if d <= 3 && d < word.len().max(2) => format!(" (did you mean '{o}'?)"),
        _ => String::new(),
    }
}

fn check_keys(v: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    for k in v.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("{what}: unknown field '{k}'{}; fields: {}", suggest(k, allowed.iter().copied()), allowed.join(", ")));
        }
    }
    Ok(())
}

fn num(v: &Value, what: &str, lo: f32, hi: f32) -> Result<f32, String> {
    let x = v.as_f64().ok_or(format!("{what} must be a number from {lo} to {hi}"))? as f32;
    if !x.is_finite() || x < lo || x > hi {
        return Err(format!("{what} must be from {lo} to {hi} (got {x})"));
    }
    Ok(x)
}

/// A colour: [r, g, b] (0..1, linear) or a name from COLORS.
pub fn color(v: &Value, what: &str) -> Result<[f32; 3], String> {
    if let Some(s) = v.as_str() {
        let k = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        return COLORS.iter().find(|(n, _)| *n == k).map(|c| c.1).ok_or(format!("{what}: unknown colour '{s}'{}; use [r, g, b] or one of {}", suggest(&k, COLORS.iter().map(|c| c.0)), COLORS.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")));
    }
    let a = v.as_array().filter(|a| a.len() == 3).ok_or(format!("{what} must be [r, g, b] (0..1) or a colour name"))?;
    let mut c = [0.0; 3];
    for i in 0..3 {
        c[i] = num(&a[i], what, 0.0, 1.0)?;
    }
    Ok(c)
}

fn name_in(v: &Value, what: &str, list: &[&str]) -> Result<String, String> {
    let s = v.as_str().ok_or(format!("{what} must be one of {}", list.join(", ")))?.trim().to_ascii_lowercase();
    if !list.contains(&s.as_str()) {
        return Err(format!("{what}: unknown '{s}'{}; one of {}", suggest(&s, list.iter().copied()), list.join(", ")));
    }
    Ok(s)
}

/// Which body slot a garment fills (two garments may not share one).
pub fn slot(kind: &str) -> &'static str {
    match kind {
        "tshirt" | "shirt" | "polo" | "blouse" | "chemise" => "top",
        "sweater" | "turtleneck" | "hoodie" | "cardigan" | "waistcoat" => "mid",
        "jacket" | "coat" | "suit" | "vest" | "frock_coat" | "tech_jacket" => "outer",
        "trousers" | "jeans" | "shorts" | "skirt" | "leggings" | "overalls" | "chinos" | "joggers" | "hose" | "breeches" => "legs",
        "dress" | "gown" | "tunic" | "robe" | "kimono" => "dress",
        "shoes" | "boots" | "sandals" => "feet",
        "hat" | "cap" | "hardhat" | "police_cap" | "beanie" | "flat_cap" | "coif" | "headscarf" | "bonnet" | "straw_hat" | "bowler" | "top_hat" => "head",
        "tie" => "tie",
        "scarf" => "neck",
        "belt" => "waist",
        "bag" => "carry",
        "apron" => "apron",
        "cloak" | "shawl" => "over",
        _ => "other",
    }
}

/// Two garments that cannot be worn together (a tunic and a robe go over hose or trousers).
fn clash(a: &str, b: &str) -> bool {
    let (x, y) = (slot(a), slot(b));
    let one = |d: &str, k: &str, s: &str| slot(d) == "dress" && (s == "legs" && !matches!(d, "tunic" | "robe" | "kimono") || s == "top" && matches!(d, "dress" | "gown" | "kimono")) && slot(k) == s;
    x == y || one(a, b, "legs") || one(b, a, "legs") || one(a, b, "top") || one(b, a, "top")
}

/// Adult height (m) for a sex blend, and the growth and shrinking with age.
pub fn default_height(sex: f32, age: f32) -> f32 {
    let adult = 1.63 + 0.14 * sex;
    // fraction of adult height by age (between the boys' and girls' curves)
    let curve: &[(f32, f32)] = &[(2.0, 0.50), (4.0, 0.59), (6.0, 0.67), (8.0, 0.74), (10.0, 0.80), (12.0, 0.87 - 0.03 * sex), (14.0, 0.95 - 0.06 * sex), (16.0, 0.99 - 0.03 * sex), (18.0, 1.0), (60.0, 1.0), (80.0, 0.975), (100.0, 0.955)];
    let mut f = curve[0].1;
    for w in curve.windows(2) {
        if age >= w[0].0 && age <= w[1].0 {
            let t = (age - w[0].0) / (w[1].0 - w[0].0);
            f = w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    if age > 100.0 {
        f = 0.955;
    }
    adult * f
}

/// Profile words: each sets fields that the profile does not give itself.
fn apply_words(text: &str, o: &mut Map<String, Value>) {
    let t = text.to_ascii_lowercase();
    let words: Vec<String> = t.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').filter(|w| !w.is_empty()).map(|w| w.to_string()).collect();
    let has = |w: &str| words.iter().any(|x| x == w);
    let set = |o: &mut Map<String, Value>, k: &str, v: Value| {
        o.entry(k.to_string()).or_insert(v);
    };
    let set_in = |o: &mut Map<String, Value>, sec: &str, k: &str, v: Value| {
        let s = o.entry(sec.to_string()).or_insert(json!({}));
        if let Some(m) = s.as_object_mut() {
            m.entry(k.to_string()).or_insert(v);
        }
    };
    if ["woman", "female", "girl", "lady", "she", "her", "grandmother", "mother"].iter().any(|w| has(w)) {
        set(o, "sex", json!(0.0));
    }
    if ["man", "male", "boy", "gentleman", "he", "his", "grandfather", "father", "guy"].iter().any(|w| has(w)) {
        set(o, "sex", json!(1.0));
    }
    // "72", "in his fifties", "elderly", "teenage"
    for w in &words {
        if let Ok(n) = w.trim_end_matches("s").parse::<f32>()
            && (2.0..=100.0).contains(&n) {
                set(o, "age", json!(n));
            }
    }
    for (w, a) in [("twenties", 25.0), ("thirties", 35.0), ("forties", 45.0), ("fifties", 55.0), ("sixties", 65.0), ("seventies", 75.0), ("eighties", 85.0), ("nineties", 92.0)] {
        if has(w) {
            set(o, "age", json!(a));
        }
    }
    for (ws, a) in [(&["child", "kid", "boy", "girl"][..], 8.0), (&["toddler"][..], 3.0), (&["teen", "teenage", "teenager", "adolescent"][..], 15.0), (&["young"][..], 24.0), (&["middle-aged"][..], 48.0), (&["old", "elderly", "aged", "senior", "grandmother", "grandfather"][..], 74.0)] {
        if ws.iter().any(|w| has(w)) {
            set(o, "age", json!(a));
        }
    }
    for (ws, k, v) in [
        (&["tall"][..], "height_add", 0.1),
        (&["short", "petite", "small"][..], "height_add", -0.1),
        (&["heavy", "fat", "obese", "overweight", "heavy-set", "stout", "portly", "chubby", "plump"][..], "weight", 0.82),
        (&["thin", "skinny", "slim", "slender", "gaunt", "lean", "wiry"][..], "weight", 0.2),
        (&["muscular", "athletic", "strong", "burly", "brawny", "fit"][..], "muscle", 0.85),
        (&["frail", "weak", "soft"][..], "muscle", 0.1),
        (&["stooped", "hunched", "bent"][..], "posture", 0.8),
        (&["upright", "straight-backed"][..], "posture", 0.0),
    ] {
        if ws.iter().any(|w| has(w)) {
            if k == "height_add" {
                set(o, "_height_add", json!(v));
            } else {
                set(o, k, json!(v));
            }
        }
    }
    for (ws, k, v) in [(&["weathered", "wrinkled", "lined", "sun-worn", "worn"][..], "weathering", 0.85), (&["freckled", "freckles"][..], "freckles", 0.7), (&["ruddy", "flushed"][..], "redness", 0.85)] {
        if ws.iter().any(|w| has(w)) {
            set_in(o, "skin", k, json!(v));
        }
    }
    for (n, _, _) in TONES {
        if has(n) || has(&format!("{n}-skinned")) {
            set_in(o, "skin", "tone", json!(n));
        }
    }
    for st in HAIR_STYLES {
        if has(st) {
            set_in(o, "hair", "style", json!(st));
        }
    }
    if has("curly-haired") {
        set_in(o, "hair", "style", json!("curly"));
    }
    if has("long-haired") {
        set_in(o, "hair", "style", json!("long"));
    }
    for (w, c) in [("grey-haired", "grey"), ("gray-haired", "grey"), ("white-haired", "white"), ("blonde", "blonde"), ("blond", "blonde"), ("redhead", "ginger"), ("ginger", "ginger"), ("brunette", "brown"), ("black-haired", "black")] {
        if has(w) {
            set_in(o, "hair", "color", json!(c));
        }
    }
    for st in ["stubble", "moustache", "mustache", "goatee", "beard", "bearded", "clean-shaven"] {
        if has(st) {
            let s = match st {
                "mustache" => "moustache",
                "bearded" => "beard",
                "clean-shaven" => "none",
                s => s,
            };
            set_in(o, "facial_hair", "style", json!(s));
        }
    }
    for (w, c) in [("blue-eyed", "blue"), ("green-eyed", "green"), ("brown-eyed", "brown"), ("hazel-eyed", "hazel")] {
        if has(w) {
            set_in(o, "eyes", "color", json!(c));
        }
    }
    for (w, y) in super::outfit::PERIODS {
        if has(w) {
            set(o, "year", json!(y));
        }
    }
    for w in &words {
        if let Ok(n) = w.trim_end_matches('s').parse::<u32>()
            && (1000..=2200).contains(&n)
        {
            set(o, "year", json!(n));
        }
    }
    // clothes named in the text
    let mut outfit: Vec<Value> = vec![];
    for g in GARMENTS {
        let plural = format!("{g}s");
        let g = &g.replace('_', "-");
        if has(g) || has(&plural) || (g == "tshirt" && (has("t-shirt") || has("tee"))) || (g == "trousers" && (has("pants") || has("slacks"))) || (g == "jacket" && has("blazer")) || (g == "coat" && (has("overcoat") || has("trench") || has("raincoat"))) || (g == "hat" && has("cap")) {
            outfit.push(json!({"garment": g.replace('-', "_")}));
        }
    }
    if !outfit.is_empty() {
        set(o, "clothing", Value::Array(outfit));
    }
    if has("warm") {
        set_in(o, "skin", "redness", json!(0.6));
    }
}

/// Check a profile and fill in what it leaves out. Errors name the field and what it takes.
pub fn resolve(p: &Value) -> Result<Resolved, String> {
    let mut o = match p {
        Value::Object(m) => m.clone(),
        Value::Null => Map::new(),
        _ => return Err("a character profile must be a JSON object, e.g. {\"seed\": 7, \"age\": 40}".into()),
    };
    check_keys(&o, TOP, "profile")?;
    // a preset is the starting point; the profile's own fields go over it
    if let Some(pv) = o.remove("preset") {
        let want = pv.as_str().ok_or("preset must be a preset name (character_presets)")?.to_ascii_lowercase();
        let list = presets();
        let Some((_, _, base)) = list.iter().find(|(n, _, _)| *n == want) else {
            let names: Vec<&str> = list.iter().map(|x| x.0).collect();
            let hint = suggest(&want, names.iter().copied());
            return Err(format!("unknown preset '{want}'{hint}; presets: {}", names.join(", ")));
        };
        let mut merged = base.as_object().cloned().unwrap_or_default();
        merge(&mut merged, &o);
        o = merged;
    }
    if let Some(d) = o.get("describe").cloned() {
        let d = d.as_str().ok_or("describe must be text, e.g. \"a weathered old woman with grey hair\"")?.to_string();
        apply_words(&d, &mut o);
    }
    let name = match o.get("name") {
        Some(v) => v.as_str().ok_or("name must be text")?.trim().to_string(),
        None => String::new(),
    };
    if name.len() > 64 || name.contains(['/', '\\', ':', '\0']) {
        return Err("name must be at most 64 characters, without / \\ or :".into());
    }
    let seed = match o.get("seed") {
        Some(v) => v.as_u64().ok_or("seed must be a whole number 0 or above")?,
        None => name.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211)) % 1_000_000,
    };
    let mut rng = Rng::new(seed);
    let get = |o: &Map<String, Value>, k: &str| o.get(k).filter(|v| !v.is_null()).cloned();

    // --- sex and age first: everything else is drawn for them
    let sex = match get(&o, "sex") {
        Some(Value::String(s)) => match s.to_ascii_lowercase().as_str() {
            "female" | "f" | "woman" => 0.0,
            "male" | "m" | "man" => 1.0,
            _ => return Err(format!("sex must be a number from 0 (female) to 1 (male), or \"female\" / \"male\" (got '{s}')")),
        },
        Some(v) => num(&v, "sex (0 female .. 1 male)", 0.0, 1.0)?,
        None => {
            let base = if rng.f() < 0.5 { 0.0 } else { 1.0 };
            (base + rng.normal(0.04)).clamp(0.0, 1.0)
        }
    };
    let age = match get(&o, "age") {
        Some(v) => num(&v, "age (years)", 2.0, 100.0)?,
        None => {
            let a = rng.f();
            18.0 + a * a * 0.0 + a * 62.0
        }
    };
    let adult = ((age - 10.0) / 8.0).clamp(0.0, 1.0);
    let height_add = o.get("_height_add").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let h_jitter = rng.normal(0.035);
    let height = match get(&o, "height") {
        Some(v) => num(&v, "height (metres)", 0.8, 2.3)?,
        None => default_height(sex, age) * (1.0 + h_jitter + height_add * 0.6),
    };
    let w_r = rng.normal(0.13);
    let weight = match get(&o, "weight") {
        Some(v) => num(&v, "weight (0 thin .. 0.5 average .. 1 obese)", 0.0, 1.0)?,
        None => (0.42 + 0.1 * ((age - 25.0) / 40.0).clamp(0.0, 1.0) + w_r).clamp(0.05, 0.95),
    };
    let m_r = rng.normal(0.15);
    let muscle = match get(&o, "muscle") {
        Some(v) => num(&v, "muscle (0..1)", 0.0, 1.0)?,
        None => ((0.3 + 0.2 * sex + m_r) * adult * (1.0 - 0.5 * ((age - 50.0) / 40.0).clamp(0.0, 1.0))).clamp(0.0, 1.0),
    };
    let posture = match get(&o, "posture") {
        Some(v) => num(&v, "posture (0 upright .. 1 stooped)", 0.0, 1.0)?,
        None => (((age - 55.0) / 35.0).clamp(0.0, 1.0) * 0.7 + rng.normal(0.05)).clamp(0.0, 1.0),
    };

    // --- sliders
    let mut body = vec![0.0; BODY.len()];
    let bo = match get(&o, "body") {
        Some(Value::Object(m)) => m,
        Some(_) => return Err(format!("body must be an object of sliders (-1..1): {}", BODY.join(", "))),
        None => Map::new(),
    };
    check_keys(&bo, BODY, "body")?;
    for (i, k) in BODY.iter().enumerate() {
        let r = rng.normal(0.22);
        body[i] = match bo.get(*k) {
            Some(v) => num(v, &format!("body.{k}"), -1.0, 1.0)?,
            None => r.clamp(-0.6, 0.6),
        };
    }
    let mut face = vec![0.0; FACE.len()];
    let fo = match get(&o, "face") {
        Some(Value::Object(m)) => m,
        Some(_) => return Err(format!("face must be an object of sliders (-1..1): {}", FACE.join(", "))),
        None => Map::new(),
    };
    check_keys(&fo, FACE, "face")?;
    for (i, k) in FACE.iter().enumerate() {
        let r = rng.normal(0.3) * if matches!(*k, "jaw_width" | "chin" | "nose_width" | "nose_length" | "lip_fullness" | "lip_width") { 1.35 } else { 1.0 };
        face[i] = match fo.get(*k) {
            Some(v) => num(v, &format!("face.{k}"), -1.0, 1.0)?,
            None => r.clamp(-0.85, 0.85),
        };
    }

    // --- skin
    let so = match get(&o, "skin") {
        Some(Value::Object(m)) => m,
        Some(_) => return Err("skin must be an object: {tone, melanin, redness, freckles, weathering, roughness}".into()),
        None => Map::new(),
    };
    check_keys(&so, &["tone", "melanin", "redness", "freckles", "weathering", "roughness"], "skin")?;
    let tone_r = rng.f();
    let (mut melanin, mut redness) = {
        let t = TONES[((tone_r * TONES.len() as f32) as usize).min(TONES.len() - 1)];
        (t.1 + rng.normal(0.03), t.2 + rng.normal(0.05))
    };
    // (who is said to be of African, Asian or European descent and nothing of their skin has one that goes with it)
    let share = match get(&o, "ancestry") {
        Some(Value::String(s)) => ["european", "african", "asian"].map(|n| (n == s) as u8 as f32),
        Some(Value::Object(m)) => ["european", "african", "asian"].map(|n| m.get(n).and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as f32),
        _ => [0.0; 3],
    };
    let all: f32 = share.iter().sum();
    if all > 1e-3 {
        let of = |a: [f32; 2]| a[0] + (a[1] - a[0]) * tone_r;
        melanin = (share[0] * of([0.03, 0.24]) + share[1] * of([0.62, 0.95]) + share[2] * of([0.12, 0.40])) / all;
        redness += (0.40 - redness) * 0.7;
    }
    if let Some(t) = so.get("tone") {
        let n = name_in(t, "skin.tone", &TONES.iter().map(|t| t.0).collect::<Vec<_>>())?;
        let t = TONES.iter().find(|x| x.0 == n).unwrap();
        melanin = t.1;
        redness = t.2;
    }
    if let Some(v) = so.get("melanin") {
        melanin = num(v, "skin.melanin", 0.0, 1.0)?;
    }
    if let Some(v) = so.get("redness") {
        redness = num(v, "skin.redness", 0.0, 1.0)?;
    }
    let melanin = melanin.clamp(0.0, 1.0);
    let redness = redness.clamp(0.0, 1.0);
    let fr = rng.f();
    let freckles = match so.get("freckles") {
        Some(v) => num(v, "skin.freckles", 0.0, 1.0)?,
        None => {
            if melanin < 0.2 && fr < 0.3 {
                fr * 2.0
            } else {
                0.0
            }
        }
    };
    let weathering = match so.get("weathering") {
        Some(v) => num(v, "skin.weathering", 0.0, 1.0)?,
        None => (((age - 30.0) / 50.0).clamp(0.0, 1.0) * 0.8 + rng.normal(0.08)).clamp(0.0, 1.0),
    };
    let skin_roughness = match so.get("roughness") {
        Some(v) => num(v, "skin.roughness", 0.0, 1.0)?,
        None => 0.45 + 0.2 * weathering,
    };

    // --- ancestry: given, or likely for the skin (drawn on its own, so other draws stay as they were)
    let ancestry = {
        let mut rng = Rng::new(seed ^ 0xa9ce);
        match get(&o, "ancestry") {
            Some(Value::String(s)) => {
                let n = name_in(&json!(s), "ancestry", &["european", "african", "asian"])?;
                [(n == "european") as u8 as f32, (n == "african") as u8 as f32, (n == "asian") as u8 as f32]
            }
            Some(Value::Object(m)) => {
                check_keys(&m, &["european", "african", "asian"], "ancestry")?;
                let mut a = [0.0; 3];
                for (i, k) in ["european", "african", "asian"].iter().enumerate() {
                    if let Some(v) = m.get(*k) {
                        a[i] = num(v, &format!("ancestry.{k}"), 0.0, 1.0)?;
                    }
                }
                let s: f32 = a.iter().sum();
                if s < 1e-3 {
                    return Err("ancestry needs at least one share above 0, e.g. {\"asian\": 1}".into());
                }
                a.map(|x| x / s)
            }
            Some(_) => return Err("ancestry must be \"european\", \"african\" or \"asian\", or shares like {\"european\": 0.5, \"asian\": 0.5}".into()),
            None => {
                let (t, u) = (rng.f(), rng.f());
                let african = ((melanin - 0.42) / 0.3).clamp(0.0, 1.0) * (0.75 + 0.25 * u);
                let asian = if melanin < 0.14 { 0.0 } else if t < 0.4 { 0.75 + 0.25 * u } else { 0.25 * u };
                let rest = 1.0 - african;
                [rest * (1.0 - asian), african, rest * asian]
            }
        }
    };

    // --- eyes
    let eo = match get(&o, "eyes") {
        Some(Value::Object(m)) => m,
        Some(_) => return Err("eyes must be an object: {color}".into()),
        None => Map::new(),
    };
    check_keys(&eo, &["color"], "eyes")?;
    let er = rng.f();
    let asked_eyes = eo.get("color").map(|v| color(v, "eyes.color")).transpose()?;
    let which = if asked_eyes.is_none() { *rng.pick(&[0usize, 1, 2]) } else { 0 };

    // --- hair
    let ho = match get(&o, "hair") {
        Some(Value::Object(m)) => m,
        Some(Value::String(s)) => {
            let mut m = Map::new();
            m.insert("style".into(), json!(s));
            m
        }
        Some(_) => return Err(format!("hair must be an object: {{style ({}), color}}", HAIR_STYLES.join(", "))),
        None => Map::new(),
    };
    check_keys(&ho, &["style", "color"], "hair")?;
    let hr = rng.f();
    let mut hair_style = match ho.get("style") {
        Some(v) => name_in(v, "hair.style", HAIR_STYLES)?,
        None => {
            let bald_chance = if sex > 0.5 { ((age - 35.0) / 50.0).clamp(0.0, 0.5) } else { 0.0 };
            if hr < bald_chance {
                "bald".into()
            } else if sex > 0.5 {
                rng.pick(&["short", "short", "buzz", "short", "ponytail"][..4 + (age < 40.0) as usize]).to_string()
            } else {
                rng.pick(&["long", "bob", "ponytail", "long", "short"]).to_string()
            }
        }
    };
    let natural = {
        let names: &[&str] = if melanin > 0.4 { &["black", "dark_brown", "black"] } else { &["dark_brown", "brown", "blonde", "auburn", "brown", "black", "ginger"] };
        named(rng.pick(names))
    };
    // half grey at about 65, white by 85, and many women under 66 colour it
    let dyed = sex < 0.5 && age < 66.0 && (seed ^ seed >> 5).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 63 == 1;
    let grey = (((age - 38.0) / 45.0).clamp(0.0, 1.0).powf(1.3) + rng.normal(0.1)).clamp(0.0, 1.0) * if dyed { 0.15 } else { 1.0 };
    let greyed = |c: [f32; 3]| -> [f32; 3] {
        let g = [0.42, 0.41, 0.40];
        [c[0] + (g[0] - c[0]) * grey, c[1] + (g[1] - c[1]) * grey, c[2] + (g[2] - c[2]) * grey]
    };
    let hair_color = match ho.get("color") {
        Some(v) => color(v, "hair.color")?,
        None => greyed(natural),
    };
    // (the eyes go with the hair and the skin: pale ones are common only under fair hair)
    let eye_color = asked_eyes.unwrap_or_else(|| {
        let dark = if ho.contains_key("color") && grey < 0.3 { hair_color } else { natural }.iter().sum::<f32>();
        let brown = if melanin > 0.3 { 1.0 } else if dark < 0.09 { 0.86 } else if dark < 0.2 { 0.66 } else { 0.30 };
        let names = if er < brown { ["brown", "dark_brown", "brown"] } else if er < brown + (1.0 - brown) * 0.55 { ["blue", "grey", "blue"] } else { ["green", "hazel", "amber"] };
        named(names[which])
    });
    let fo2 = match get(&o, "facial_hair") {
        Some(Value::Object(m)) => m,
        Some(Value::String(s)) => {
            let mut m = Map::new();
            m.insert("style".into(), json!(s));
            m
        }
        Some(_) => return Err(format!("facial_hair must be an object: {{style ({}), color}}", FACIAL_HAIR.join(", "))),
        None => Map::new(),
    };
    check_keys(&fo2, &["style", "color"], "facial_hair")?;
    let fh = rng.f();
    let facial_hair = match fo2.get("style") {
        Some(v) => name_in(v, "facial_hair.style", FACIAL_HAIR)?,
        None => {
            if sex > 0.6 && age >= 17.0 && fh < 0.45 {
                rng.pick(&["stubble", "stubble", "beard", "moustache", "goatee"]).to_string()
            } else {
                "none".into()
            }
        }
    };
    let facial_hair_color = match fo2.get("color") {
        Some(v) => color(v, "facial_hair.color")?,
        None => {
            // (a beard is of the hair's own colour, unless that is no colour hair grows in)
            let given = ho.contains_key("color") && hair_color[0] >= hair_color[1] * 0.98 && hair_color[1] >= hair_color[2] * 0.98;
            let (natural, g) = if given { (hair_color, grey * 0.4) } else { (natural, (grey * 1.15).min(1.0)) };
            [natural[0] + (0.45 - natural[0]) * g, natural[1] + (0.44 - natural[1]) * g, natural[2] + (0.43 - natural[2]) * g]
        }
    };

    // --- when and where
    let year = match get(&o, "year") {
        Some(Value::String(w)) => {
            let k = w.trim().to_ascii_lowercase();
            let names: Vec<&str> = super::outfit::PERIODS.iter().map(|x| x.0).collect();
            match super::outfit::PERIODS.iter().find(|x| x.0 == k) {
                Some(x) => x.1,
                None => return Err(format!("year must be a number (below 0: BC) or a period: {}{}", names.join(", "), suggest(&k, names.iter().copied()))),
            }
        }
        Some(v) => num(&v, "year (below 0: BC)", -100_000.0, 3000.0)?,
        None => super::outfit::TODAY,
    };
    let region = match get(&o, "region") {
        Some(v) => name_in(&v, "region", super::outfit::REGIONS)?,
        None => "europe".into(),
    };
    let cold = match get(&o, "cold") {
        Some(Value::Bool(b)) => b,
        None => false,
        Some(_) => return Err("cold must be true or false (something warm over the clothes of that year)".into()),
    };
    // --- clothes
    let mut clothing: Vec<Garment> = vec![];
    match get(&o, "clothing") {
        Some(Value::Array(list)) => {
            for (i, g) in list.iter().enumerate() {
                let what = format!("clothing[{i}]");
                let (kind, gm) = match g {
                    Value::String(s) => (name_in(&json!(s), &format!("{what}.garment"), GARMENTS)?, Map::new()),
                    Value::Object(m) => {
                        check_keys(m, &["garment", "color", "pattern", "pattern_color", "fabric"], &what)?;
                        (name_in(m.get("garment").ok_or(format!("{what} needs a garment ({})", GARMENTS.join(", ")))?, &format!("{what}.garment"), GARMENTS)?, m.clone())
                    }
                    _ => return Err(format!("{what} must be a garment name or {{garment, color, pattern, fabric}}")),
                };
                if let Some(other) = clothing.iter().find(|c| clash(&c.kind, &kind)) {
                    return Err(format!("{what}: {kind} and {} cover the same part of the body; keep one", other.kind));
                }
                let mut g = default_garment(&kind, year, &mut rng);
                if let Some(v) = gm.get("color") {
                    g.color = color(v, &format!("{what}.color"))?;
                }
                if let Some(v) = gm.get("pattern") {
                    g.pattern = name_in(v, &format!("{what}.pattern"), PATTERNS)?;
                } else if gm.contains_key("color") {
                    // (who asks for a black jacket gets a black jacket)
                    g.pattern = "plain".into();
                }
                if gm.contains_key("color") || gm.contains_key("pattern") {
                    g.pattern_color = pattern_color(&g.pattern, g.color, 0.0);
                }
                if let Some(v) = gm.get("pattern_color") {
                    g.pattern_color = color(v, &format!("{what}.pattern_color"))?;
                }
                if let Some(v) = gm.get("fabric").filter(|v| !v.is_null()) {
                    g.fabric = name_in(v, &format!("{what}.fabric"), FABRICS)?;
                }
                clothing.push(g);
            }
        }
        Some(_) => return Err(format!("clothing must be a list like [\"tshirt\", {{\"garment\": \"jeans\", \"color\": \"denim\"}}]; garments: {}", GARMENTS.join(", "))),
        None => {
            let who = super::outfit::Who { year, region: &region, man: sex >= 0.5, age, big_hair: matches!(hair_style.as_str(), "long" | "afro" | "bun" | "ponytail" | "curly"), cold };
            clothing = super::outfit::dress(&who, &mut rng);
        }
    }
    // (long hair is put up under a scarf: left down, it came through the cloth at the neck)
    if !ho.contains_key("style") && clothing.iter().any(|g| g.kind == "headscarf") && matches!(hair_style.as_str(), "long" | "bob" | "ponytail" | "curly" | "afro") {
        hair_style = "bun".into();
    }
    let detail = match get(&o, "detail") {
        Some(v) => name_in(&v, "detail", DETAILS)?,
        None => "standard".into(),
    };
    Ok(Resolved {
        name,
        seed,
        sex,
        age,
        height,
        weight,
        muscle,
        posture,
        ancestry,
        body,
        face,
        melanin,
        redness,
        freckles,
        weathering,
        skin_roughness,
        eye_color,
        hair_style,
        hair_color,
        facial_hair,
        facial_hair_color,
        clothing,
        year,
        region,
        detail,
    })
}

/// A colour by its name in COLORS (grey if unknown).
pub fn named(n: &str) -> [f32; 3] {
    COLORS.iter().find(|c| c.0 == n).map(|c| c.1).unwrap_or([0.5; 3])
}

/// A pattern's second colour where none is given: lighter on dark cloth, darker on light.
fn second_color(c: [f32; 3]) -> [f32; 3] {
    let l = c[0] * 0.3 + c[1] * 0.6 + c[2] * 0.1;
    if l > 0.30 { [c[0] * 0.20 + 0.01, c[1] * 0.20 + 0.02, c[2] * 0.22 + 0.05] } else { [c[0] * 0.45 + 0.30, c[1] * 0.45 + 0.29, c[2] * 0.45 + 0.26] }
}

/// Patterns whose second colour is meant to be seen from across the street.
const BOLD: &[&str] = &["print", "chest_band", "contrast_sleeves", "colour_block", "side_stripes", "tipped"];

/// The second colour of a pattern on cloth of colour `c`; `roll` (0..1) draws among those that stand out from it.
pub fn pattern_color(pattern: &str, c: [f32; 3], roll: f32) -> [f32; 3] {
    let l = c[0] * 0.3 + c[1] * 0.6 + c[2] * 0.1;
    if pattern == "camo" {
        return c.map(|x| if l > 0.12 { x * 0.28 } else { x * 0.6 + 0.16 });
    }
    if pattern == "marl" {
        return c.map(|x| if l > 0.12 { x * 0.45 } else { x * 0.7 + 0.12 });
    }
    if !BOLD.contains(&pattern) {
        return second_color(c);
    }
    // (whole parts of a garment go with its colour; lines and prints may be brighter)
    let large = matches!(pattern, "chest_band" | "contrast_sleeves" | "colour_block");
    let among: &[&str] = if large && l > 0.18 { &["navy", "charcoal", "navy", "black", "forest", "burgundy", "slate"] } else if large { &["grey", "slate", "off_white", "grey", "oatmeal", "charcoal"] } else if l > 0.18 { &["black", "navy", "navy", "madder", "teal", "forest", "burgundy", "charcoal", "woad"] } else { &["white", "off_white", "white", "oatmeal", "grey", "mustard", "sky", "dusty_pink", "sage"] };
    named(among[(roll.clamp(0.0, 0.999) * among.len() as f32) as usize])
}

/// A garment in one of its usual colours, drawn from the seed (dyes of its time).
pub fn default_garment(kind: &str, year: f32, rng: &mut Rng) -> Garment {
    // (how far into its share the draw fell chooses the second colour: no further number is drawn)
    let mut roll = 0.0;
    let mut plain = |names: &[&str], patterns: &[(&'static str, f32)]| {
        let c = named(rng.pick(names));
        let mut x = rng.f();
        let mut p = "plain";
        for (n, share) in patterns {
            if x < *share {
                p = n;
                roll = x / share;
                break;
            }
            x -= share;
        }
        (c, p)
    };
    // printed, blocked and striped sportswear, and quilted jackets, are of their time
    let since = |y: f32, share: f32| if year >= y && year < 2036.0 { share } else { 0.0 };
    let (color, pattern) = match kind {
        "jeans" => plain(&["denim", "denim", "denim", "navy", "charcoal", "black"], &[]),
        "trousers" => plain(&["charcoal", "khaki", "navy", "black", "slate", "brown", "grey"], &[("windowpane", if year < 1970.0 { 0.15 } else { 0.05 })]),
        "chinos" => plain(&["khaki", "khaki", "navy", "olive_drab", "oatmeal", "slate", "russet"], &[]),
        "joggers" => plain(&["grey", "charcoal", "black", "navy"], &[("side_stripes", since(1960.0, 0.35)), ("marl", 0.25)]),
        "shorts" => plain(&["khaki", "navy", "olive_drab", "slate", "oatmeal"], &[("side_stripes", since(1960.0, 0.12)), ("camo", since(1980.0, 0.05))]),
        "tshirt" => plain(&["white", "white", "off_white", "black", "black", "black", "grey", "grey", "navy", "navy", "charcoal", "slate", "oatmeal", "olive_drab", "burgundy", "sage"], &[("breton", 0.13), ("print", since(1965.0, 0.30)), ("chest_band", since(1960.0, 0.07)), ("contrast_sleeves", since(1960.0, 0.06)), ("marl", since(1960.0, 0.12))]),
        "polo" => plain(&["navy", "navy", "white", "black", "burgundy", "forest", "slate", "sky", "grey"], &[("breton", 0.1), ("tipped", 0.22), ("chest_band", since(1960.0, 0.12)), ("colour_block", since(1975.0, 0.08))]),
        "shirt" => plain(&["white", "white", "white", "sky", "sky", "off_white", "slate", "navy", "black", "grey", "sage"], &[("check", 0.18), ("stripes", 0.18), ("tartan", if year > 1950.0 { 0.10 } else { 0.0 })]),
        "blouse" => plain(&["white", "off_white", "off_white", "cream", "black", "navy", "slate", "dusty_pink", "sage", "burgundy"], &[("floral", 0.25), ("dots", 0.15)]),
        "sweater" | "turtleneck" => plain(&["grey", "grey", "navy", "navy", "charcoal", "black", "oatmeal", "oatmeal", "cream", "slate", "burgundy", "forest", "olive_drab"], &[("breton", 0.08), ("fairisle", if kind == "sweater" { 0.10 } else { 0.0 }), ("marl", 0.22), ("tipped", if kind == "sweater" { 0.07 } else { 0.0 }), ("chest_band", if kind == "sweater" { since(1960.0, 0.08) } else { 0.0 }), ("colour_block", if kind == "sweater" { since(1975.0, 0.08) } else { 0.0 })]),
        "hoodie" => plain(&["grey", "grey", "charcoal", "black", "black", "navy", "navy", "oatmeal", "burgundy", "olive_drab"], &[("print", since(1965.0, 0.28)), ("marl", 0.22), ("contrast_sleeves", since(1970.0, 0.07)), ("colour_block", since(1975.0, 0.09)), ("side_stripes", since(1970.0, 0.05))]),
        "cardigan" => plain(&["oatmeal", "grey", "navy", "burgundy", "sage", "charcoal", "dusty_pink"], &[("marl", 0.25), ("tipped", 0.12)]),
        "waistcoat" => plain(&["charcoal", "navy", "brown", "slate"], &[("windowpane", 0.1)]),
        "jacket" => plain(&["black", "black", "black", "navy", "navy", "charcoal", "grey", "olive_drab", "khaki", "brown", "slate"], &[("quilted", since(1975.0, 0.26)), ("colour_block", since(1975.0, 0.13)), ("side_stripes", since(1965.0, 0.09)), ("contrast_sleeves", since(1950.0, 0.06)), ("camo", since(1985.0, 0.02))]),
        "tech_jacket" => plain(&["slate", "charcoal", "off_white", "grey"], &[]),
        "dress" => plain(&["black", "black", "navy", "navy", "cream", "slate", "burgundy", "forest", "dusty_pink", "rust"], &[("floral", 0.3), ("dots", 0.12), ("stripes", 0.08)]),
        "gown" => plain(&["burgundy", "slate", "forest", "woad", "russet", "mauve"], &[]),
        "tunic" | "robe" => plain(&["undyed", "russet", "woad", "madder", "oatmeal"], &[]),
        "kimono" => plain(&["woad", "charcoal", "mauve", "slate", "madder"], &[]),
        "chemise" => plain(&["off_white", "undyed"], &[]),
        "hose" | "breeches" => plain(&["brown", "charcoal", "russet", "dark_brown"], &[]),
        "suit" => plain(&["charcoal", "navy", "slate", "grey", "brown"], &[("pinstripe", if year < 1995.0 { 0.25 } else { 0.10 }), ("herringbone", if year < 1970.0 { 0.25 } else { 0.05 })]),
        "frock_coat" => plain(&["black", "charcoal", "navy", "dark_brown"], &[]),
        "vest" => plain(&["hi_vis_yellow", "hi_vis_orange"], &[]),
        "leggings" => plain(&["black", "charcoal", "navy"], &[]),
        "overalls" => plain(&["denim", "denim", "navy", "khaki"], &[]),
        "cap" => plain(&["black", "navy", "khaki", "burgundy", "grey"], &[]),
        "beanie" => plain(&["charcoal", "navy", "burgundy", "mustard", "grey", "oatmeal"], &[]),
        "flat_cap" => plain(&["brown", "grey", "charcoal", "olive_drab"], &[("herringbone", 0.6)]),
        "bowler" | "top_hat" => plain(&["black", "black", "dark_brown"], &[]),
        "straw_hat" => plain(&["oatmeal", "cream"], &[]),
        "bonnet" | "coif" | "headscarf" => plain(&["off_white", "cream", "undyed"], &[]),
        "hardhat" => plain(&["yellow", "white", "orange"], &[]),
        "police_cap" => plain(&["navy"], &[]),
        "shoes" => plain(&["black", "black", "white", "white", "brown", "dark_brown", "grey", "tan_leather"], &[]),
        "sandals" => plain(&["brown", "tan_leather", "dark_brown"], &[]),
        "boots" => plain(&["black", "brown", "tan_leather", "dark_brown"], &[]),
        "hat" => plain(&["black", "navy", "khaki", "brown", "grey"], &[]),
        "coat" => plain(&["black", "black", "charcoal", "navy", "grey", "khaki", "oatmeal", "brown"], &[("herringbone", 0.2)]),
        "skirt" => plain(&["black", "black", "navy", "charcoal", "grey", "khaki", "burgundy", "forest"], &[("tartan", 0.18), ("floral", if year > 1965.0 { 0.12 } else { 0.0 })]),
        "tie" => plain(&["burgundy", "navy", "forest", "slate"], &[("stripes", 0.4), ("dots", 0.2)]),
        "scarf" | "shawl" => plain(&["burgundy", "oatmeal", "charcoal", "navy", "mustard", "forest"], &[("tartan", 0.4)]),
        "belt" | "bag" => plain(&["black", "dark_brown", "brown"], &[]),
        "cloak" => plain(&["russet", "charcoal", "woad", "brown", "forest"], &[]),
        "apron" => plain(&["off_white", "undyed"], &[]),
        _ => ([0.5; 3], "plain"),
    };
    Garment { kind: kind.into(), color, pattern: pattern.into(), pattern_color: pattern_color(pattern, color, roll), fabric: String::new() }
}

/// Deep-merge `over` into `base` (objects merge key by key; anything else replaces).
pub fn merge(base: &mut Map<String, Value>, over: &Map<String, Value>) {
    for (k, v) in over {
        match (base.get_mut(k), v) {
            (Some(Value::Object(b)), Value::Object(o)) => merge(b, o),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// The built-in presets: profiles with a name and a line about them.
pub fn presets() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        ("ruth", "Ruth, 72: warm, weathered, slight stoop, grey bob, cardigan-and-dress look", json!({"name": "Ruth", "seed": 72, "sex": 0.0, "age": 72, "weight": 0.58, "muscle": 0.15, "posture": 0.45, "skin": {"tone": "fair", "weathering": 0.85, "redness": 0.6}, "hair": {"style": "bob", "color": "grey"}, "eyes": {"color": "blue"}, "ancestry": "european", "face": {"cheekbones": 0.3, "lip_fullness": -0.3}, "clothing": [{"garment": "dress", "color": "navy", "pattern": "plain"}, {"garment": "cardigan", "color": "oatmeal"}, {"garment": "shoes", "color": "brown"}]})),
        ("marcus", "Marcus, 34: tall, athletic, short black hair, stubble, jacket and jeans", json!({"name": "Marcus", "seed": 34, "ancestry": {"african": 0.85, "european": 0.15}, "sex": 1.0, "age": 34, "height": 1.88, "weight": 0.45, "muscle": 0.8, "skin": {"tone": "brown"}, "hair": {"style": "buzz", "color": "black"}, "facial_hair": "stubble", "face": {"jaw_width": 0.4, "chin": 0.3}, "clothing": [{"garment": "tshirt", "color": "off_white"}, {"garment": "jacket", "color": "black"}, {"garment": "jeans", "color": "denim"}, {"garment": "boots", "color": "black"}]})),
        ("lena", "Lena, 26: slim, long auburn hair, freckles, shirt and jeans", json!({"name": "Lena", "seed": 26, "ancestry": "european", "sex": 0.0, "age": 26, "weight": 0.32, "muscle": 0.35, "skin": {"tone": "pale", "freckles": 0.7}, "hair": {"style": "long", "color": "auburn"}, "eyes": {"color": "green"}, "face": {"eye_size": 0.3, "lip_fullness": 0.3, "nose_length": -0.2}, "clothing": [{"garment": "shirt", "color": "sky", "pattern": "check"}, {"garment": "jeans", "color": "denim"}, {"garment": "shoes", "color": "white"}]})),
        ("hector", "Hector, 58: heavy-set, bald, full grey beard, shirt and trousers", json!({"name": "Hector", "seed": 58, "ancestry": {"european": 0.8, "asian": 0.2}, "sex": 1.0, "age": 58, "height": 1.74, "weight": 0.85, "muscle": 0.45, "skin": {"tone": "olive", "weathering": 0.6}, "hair": {"style": "bald"}, "facial_hair": {"style": "beard", "color": "grey"}, "face": {"nose_width": 0.4, "jaw_width": 0.3}, "clothing": [{"garment": "shirt", "color": "white", "pattern": "stripes"}, {"garment": "trousers", "color": "charcoal"}, {"garment": "shoes", "color": "black"}]})),
        ("amara", "Amara, 41: average build, ponytail, t-shirt and trousers", json!({"name": "Amara", "seed": 41, "ancestry": "african", "sex": 0.0, "age": 41, "weight": 0.5, "muscle": 0.45, "skin": {"tone": "deep"}, "hair": {"style": "ponytail", "color": "black"}, "face": {"cheekbones": 0.5, "lip_fullness": 0.5, "nose_width": 0.3}, "clothing": [{"garment": "tshirt", "color": "burgundy"}, {"garment": "trousers", "color": "khaki"}, {"garment": "shoes", "color": "white"}]})),
        ("kenji", "Kenji, 19: slight, short hair, hoodie-style jacket, shorts", json!({"name": "Kenji", "seed": 19, "ancestry": "asian", "sex": 1.0, "age": 19, "height": 1.72, "weight": 0.3, "muscle": 0.35, "skin": {"tone": "light"}, "hair": {"style": "short", "color": "black"}, "eyes": {"color": "dark_brown"}, "clothing": [{"garment": "tshirt", "color": "grey"}, {"garment": "shorts", "color": "navy"}, {"garment": "shoes", "color": "white"}, {"garment": "hat", "color": "red"}]})),
        ("maya", "Maya, 8: a child, bob haircut, dress", json!({"name": "Maya", "seed": 8, "ancestry": {"european": 0.5, "african": 0.25, "asian": 0.25}, "sex": 0.0, "age": 8, "skin": {"tone": "medium"}, "hair": {"style": "bob", "color": "dark_brown"}, "clothing": [{"garment": "dress", "color": "yellow"}, {"garment": "shoes", "color": "pink"}]})),
        ("walter", "Walter, 84: frail, stooped, white hair, moustache, jacket and trousers", json!({"name": "Walter", "seed": 84, "ancestry": "european", "sex": 1.0, "age": 84, "weight": 0.35, "muscle": 0.1, "posture": 0.85, "skin": {"tone": "fair", "weathering": 1.0}, "hair": {"style": "short", "color": "white"}, "facial_hair": {"style": "moustache", "color": "white"}, "clothing": [{"garment": "shirt", "color": "cream"}, {"garment": "suit", "color": "brown", "pattern": "herringbone", "fabric": "wool"}, {"garment": "trousers", "color": "grey"}, {"garment": "shoes", "color": "brown"}]})),
        ("officer", "A uniformed police officer, 30s, navy shirt and trousers, cap", json!({"name": "Officer", "seed": 101, "skin": {"tone": "light"}, "ancestry": "european", "sex": 1.0, "age": 36, "weight": 0.55, "muscle": 0.65, "hair": {"style": "buzz"}, "clothing": [{"garment": "shirt", "color": "navy"}, {"garment": "trousers", "color": "navy"}, {"garment": "boots", "color": "black"}, {"garment": "police_cap", "color": "navy"}]})),
        ("builder", "A site worker, 40s, hi-vis vest, hard hat, boots", json!({"name": "Builder", "seed": 203, "sex": 1.0, "age": 44, "weight": 0.62, "muscle": 0.65, "skin": {"tone": "tan", "weathering": 0.6}, "hair": {"style": "short"}, "facial_hair": "stubble", "clothing": [{"garment": "tshirt", "color": "navy"}, {"garment": "jeans", "color": "denim"}, {"garment": "vest", "color": "hi_vis_yellow"}, {"garment": "boots", "color": "tan_leather"}, {"garment": "hardhat", "color": "yellow"}]})),
        ("claire", "Claire, 38: an office worker, bun, suit jacket, shirt and trousers", json!({"name": "Claire", "seed": 38, "sex": 0.0, "age": 38, "weight": 0.42, "skin": {"tone": "light"}, "hair": {"style": "bun", "color": "dark_brown"}, "clothing": [{"garment": "shirt", "color": "white"}, {"garment": "suit", "color": "charcoal"}, {"garment": "trousers", "color": "charcoal"}, {"garment": "shoes", "color": "black"}]})),
    ]
}
