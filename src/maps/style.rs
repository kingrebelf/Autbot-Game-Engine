//! Map styles. Every map is drawn from one `Style`: a built-in preset (modern app, dark
//! app, satellite, topographic, old scroll, blueprint, hologram, pixel, minimal, sketch)
//! with any fields overridden. Agents reskin a map by overriding colours, line widths and
//! effects, or by giving a paper texture image and marker icons of their own.

use super::canvas::{hex, parse_color, Rgb};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A colour that reads "#rrggbb", a colour name or [r, g, b] (0-1 or 0-255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col(pub Rgb);

impl Serialize for Col {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex(self.0))
    }
}

impl<'de> Deserialize<'de> for Col {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Col, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        match &v {
            serde_json::Value::String(s) => parse_color(s).map(Col).map_err(serde::de::Error::custom),
            serde_json::Value::Array(a) if a.len() == 3 => {
                let f: Vec<f32> = a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
                let k = if f.iter().any(|x| *x > 1.0) { 1.0 / 255.0 } else { 1.0 };
                Ok(Col([f[0] * k, f[1] * k, f[2] * k]))
            }
            _ => Err(serde::de::Error::custom(format!("{v} is not a colour (use \"#rrggbb\" or [r,g,b])"))),
        }
    }
}

fn c(s: &str) -> Col {
    Col(parse_color(s).unwrap())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub name: String,
    // ---- ground
    /// "natural" (colours of the actual ground), "ramp" (the `land` colours by height) or "flat" (land[0])
    pub land_mode: String,
    pub land: Vec<Col>,
    pub water_shallow: Col,
    pub water_deep: Col,
    pub coast: Col,
    pub coast_width: f32,
    /// draw ripple lines along the coast (old maps)
    pub coast_ripples: u32,
    pub forest: Col,
    pub forest_opacity: f32,
    /// "fill", "dots", "trees" (little tree symbols) or "none"
    pub forest_symbols: String,
    pub hillshade: f32,
    /// metres between contour lines (0 = none)
    pub contour_interval: f32,
    pub contour: Col,
    /// mountains drawn as little peaks (old maps)
    pub mountain_symbols: bool,
    // ---- built things
    pub road: Col,
    pub road_casing: Col,
    pub road_width: f32,
    pub path: Col,
    pub building: Col,
    pub building_edge: Col,
    pub room: Col,
    pub wall: Col,
    pub door: Col,
    // ---- text and furniture
    pub ink: Col,
    pub halo: Option<Col>,
    pub label_scale: f32,
    pub title_scale: f32,
    /// metres between grid lines (0 = none)
    pub grid: f32,
    pub grid_color: Col,
    /// "none", "arrow" or "rose"
    pub compass: String,
    pub scale_bar: bool,
    /// "none", "line", "double" or "ornate"
    pub border: String,
    pub border_color: Col,
    pub legend: bool,
    // ---- overlays
    pub route: Col,
    pub route_width: f32,
    pub route_dash: Option<[f32; 2]>,
    pub marker: Col,
    pub player: Col,
    pub npc: Col,
    // ---- space maps
    pub space: Col,
    pub stars: Col,
    pub orbit: Col,
    pub glow: f32,
    // ---- finish
    /// paper grain and stains 0..1
    pub paper: f32,
    pub paper_color: Col,
    /// image tiled over the map (multiply), relative to the engine's folder
    pub paper_texture: Option<String>,
    /// darken the edges 0..1
    pub vignette: f32,
    /// hand-drawn line wobble, pixels
    pub wobble: f32,
    /// 0..1 towards sepia
    pub sepia: f32,
    /// colour levels per channel (0 = off): poster / retro look
    pub quantize: u32,
    /// blocky pixels of this size (0 = off)
    pub pixelate: u32,
    /// scan lines (hologram) 0..1
    pub scanlines: f32,
    /// round minimaps
    pub round: bool,
    /// colour buildings by what they are (medical, civic, shops, industry, worship, transit)
    pub kind_colors: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style::modern()
    }
}

pub const PRESETS: &[(&str, &str)] = &[
    ("modern", "Clean phone-app map: soft land colours, white roads with casings, pins and a route line."),
    ("dark", "Night-mode app map: dark land, glowing roads and route."),
    ("satellite", "The ground as seen from above, natural colours with hillshading, labels with halos."),
    ("topo", "Topographic: height colours, contour lines, hillshade, grid and scale bar."),
    ("scroll", "Old parchment scroll: sepia ink, hand-drawn coasts with ripples, little mountains and trees, compass rose, ornate border."),
    ("blueprint", "White lines on blue: floor plans and technical maps."),
    ("hologram", "Sci-fi holographic display: cyan lines on black, glow and scan lines. Good for space maps."),
    ("pixel", "Retro pixel-art map: big pixels, few colours."),
    ("minimal", "Flat and quiet: pale land, water, roads, you."),
    ("minimap", "The in-game minimap: mid-tone terrain by height, dark forests, blue water, clear roads, buildings coloured by use."),
    ("sketch", "Pencil sketch on white paper, ink only."),
];

impl Style {
    pub fn modern() -> Style {
        Style {
            name: "modern".into(),
            land_mode: "ramp".into(),
            land: vec![c("#eef1e6"), c("#e4ead5"), c("#dfe3cf"), c("#e9e2d2"), c("#f4f2ee")],
            water_shallow: c("#a8d4f2"),
            water_deep: c("#8cc2ec"),
            coast: c("#7fb3dc"),
            coast_width: 1.0,
            coast_ripples: 0,
            forest: c("#bfdcae"),
            forest_opacity: 0.85,
            forest_symbols: "fill".into(),
            hillshade: 0.25,
            contour_interval: 0.0,
            contour: c("#c9b99a"),
            mountain_symbols: false,
            road: c("#ffffff"),
            road_casing: c("#c9ccd2"),
            road_width: 1.0,
            path: c("#a3a39a"),
            building: c("#d9d4cc"),
            building_edge: c("#bcb5ab"),
            room: c("#f5f3ef"),
            wall: c("#6b6660"),
            door: c("#f5f3ef"),
            ink: c("#3c4043"),
            halo: Some(c("#ffffff")),
            label_scale: 1.5,
            title_scale: 2.5,
            grid: 0.0,
            grid_color: c("#d0d4d8"),
            compass: "arrow".into(),
            scale_bar: true,
            border: "none".into(),
            border_color: c("#9aa0a6"),
            legend: false,
            route: c("#1a73e8"),
            route_width: 5.0,
            route_dash: None,
            marker: c("#ea4335"),
            player: c("#1a73e8"),
            npc: c("#f29900"),
            space: c("#0b1020"),
            stars: c("#ffffff"),
            orbit: c("#9aa0a6"),
            glow: 0.6,
            paper: 0.0,
            paper_color: c("#ffffff"),
            paper_texture: None,
            vignette: 0.0,
            wobble: 0.0,
            sepia: 0.0,
            quantize: 0,
            pixelate: 0,
            scanlines: 0.0,
            round: false,
            kind_colors: false,
        }
    }

    pub fn preset(name: &str) -> Option<Style> {
        let m = Style::modern();
        let s = match name {
            "modern" | "app" => m,
            "dark" | "night" => Style {
                name: "dark".into(),
                land: vec![c("#1f2430"), c("#232937"), c("#262c3a"), c("#2b3140"), c("#343a4a")],
                water_shallow: c("#17263c"),
                water_deep: c("#0f1c2e"),
                coast: c("#2c4566"),
                forest: c("#1e3328"),
                hillshade: 0.35,
                road: c("#5b6478"),
                road_casing: c("#1a1d26"),
                path: c("#4a5263"),
                building: c("#3a4050"),
                building_edge: c("#4c5366"),
                room: c("#2a2f3c"),
                wall: c("#9aa3b8"),
                door: c("#2a2f3c"),
                ink: c("#e8eaed"),
                halo: Some(c("#11141b")),
                route: c("#4da3ff"),
                marker: c("#ff6b5e"),
                player: c("#4da3ff"),
                npc: c("#ffcc66"),
                orbit: c("#5b6478"),
                ..m
            },
            "satellite" => Style {
                name: "satellite".into(),
                land_mode: "natural".into(),
                water_shallow: c("#2f6b7a"),
                water_deep: c("#123049"),
                coast: c("#d9cfa6"),
                coast_width: 0.0,
                forest: c("#1f3a1c"),
                forest_opacity: 0.75,
                hillshade: 0.6,
                road: c("#cfc6b4"),
                road_casing: c("#5a5446"),
                road_width: 0.8,
                building: c("#9c938a"),
                building_edge: c("#4a4540"),
                ink: c("#ffffff"),
                halo: Some(c("#000000")),
                compass: "arrow".into(),
                route: c("#ffd84d"),
                ..m
            },
            "topo" | "topographic" => Style {
                name: "topo".into(),
                land: vec![c("#a7c98f"), c("#d6e3a0"), c("#efe2a6"), c("#d9b98a"), c("#b98f6a"), c("#ffffff")],
                water_shallow: c("#b9dcf0"),
                water_deep: c("#7fb5db"),
                coast: c("#3f7fb5"),
                forest: c("#7cae6a"),
                forest_opacity: 0.45,
                hillshade: 0.45,
                contour_interval: 20.0,
                contour: c("#8a6a45"),
                road: c("#d8442f"),
                road_casing: c("#5a1f15"),
                road_width: 0.7,
                path: c("#5a1f15"),
                building: c("#3c3c3c"),
                building_edge: c("#000000"),
                ink: c("#1d1d1d"),
                grid: 1000.0,
                grid_color: c("#4f7fb5"),
                border: "line".into(),
                border_color: c("#1d1d1d"),
                legend: true,
                route: c("#c2185b"),
                route_dash: Some([10.0, 5.0]),
                ..m
            },
            "scroll" | "parchment" | "old" | "fantasy" | "treasure" => Style {
                name: "scroll".into(),
                land: vec![c("#e8d5a8"), c("#e2cc9b"), c("#d8bf8a"), c("#ccb07a"), c("#c2a26c")],
                water_shallow: c("#cdbf95"),
                water_deep: c("#bfae82"),
                coast: c("#4a3520"),
                coast_width: 1.8,
                coast_ripples: 3,
                forest: c("#5b5a32"),
                forest_opacity: 0.9,
                forest_symbols: "trees".into(),
                hillshade: 0.12,
                mountain_symbols: true,
                road: c("#6b4a2a"),
                road_casing: c("#e8d5a8"),
                road_width: 0.6,
                path: c("#6b4a2a"),
                building: c("#8a5a35"),
                building_edge: c("#3a2410"),
                room: c("#ead9b0"),
                wall: c("#3a2410"),
                door: c("#ead9b0"),
                ink: c("#3a2410"),
                halo: None,
                label_scale: 1.6,
                title_scale: 3.0,
                compass: "rose".into(),
                scale_bar: true,
                border: "ornate".into(),
                border_color: c("#4a3520"),
                route: c("#a3201c"),
                route_width: 3.0,
                route_dash: Some([9.0, 6.0]),
                marker: c("#a3201c"),
                player: c("#a3201c"),
                npc: c("#3a2410"),
                space: c("#d9c391"),
                stars: c("#3a2410"),
                orbit: c("#6b4a2a"),
                glow: 0.0,
                paper: 0.8,
                paper_color: c("#ecdcb4"),
                vignette: 0.55,
                wobble: 1.6,
                sepia: 0.35,
                ..m
            },
            "blueprint" => Style {
                name: "blueprint".into(),
                land_mode: "flat".into(),
                land: vec![c("#1d4f91")],
                water_shallow: c("#1a4585"),
                water_deep: c("#163b73"),
                coast: c("#dce9ff"),
                forest: c("#2a5c9e"),
                forest_opacity: 0.5,
                forest_symbols: "dots".into(),
                hillshade: 0.0,
                contour_interval: 25.0,
                contour: c("#5d88c7"),
                road: c("#dce9ff"),
                road_casing: c("#1d4f91"),
                road_width: 0.6,
                path: c("#9dbbeb"),
                building: c("#2a5c9e"),
                building_edge: c("#ffffff"),
                room: c("#215596"),
                wall: c("#ffffff"),
                door: c("#215596"),
                ink: c("#ffffff"),
                halo: None,
                grid: 100.0,
                grid_color: c("#2f63a8"),
                compass: "arrow".into(),
                border: "double".into(),
                border_color: c("#dce9ff"),
                route: c("#ffd84d"),
                route_dash: Some([8.0, 4.0]),
                marker: c("#ffd84d"),
                player: c("#ffd84d"),
                npc: c("#ffffff"),
                space: c("#143a6e"),
                stars: c("#dce9ff"),
                orbit: c("#9dbbeb"),
                glow: 0.2,
                ..m
            },
            "hologram" | "scifi" | "holo" => Style {
                name: "hologram".into(),
                land_mode: "flat".into(),
                land: vec![c("#04161c")],
                water_shallow: c("#020b10"),
                water_deep: c("#01060a"),
                coast: c("#36e2ff"),
                coast_width: 1.2,
                forest: c("#0b3a44"),
                forest_opacity: 0.6,
                forest_symbols: "dots".into(),
                hillshade: 0.0,
                contour_interval: 30.0,
                contour: c("#0f6d80"),
                road: c("#36e2ff"),
                road_casing: c("#04161c"),
                road_width: 0.5,
                path: c("#1fa7c0"),
                building: c("#07303a"),
                building_edge: c("#36e2ff"),
                room: c("#041c22"),
                wall: c("#36e2ff"),
                door: c("#041c22"),
                ink: c("#9ff3ff"),
                halo: None,
                grid: 250.0,
                grid_color: c("#08323c"),
                compass: "arrow".into(),
                border: "line".into(),
                border_color: c("#36e2ff"),
                route: c("#ff3bd4"),
                route_dash: None,
                marker: c("#ff3bd4"),
                player: c("#ffffff"),
                npc: c("#ffd84d"),
                space: c("#01060a"),
                stars: c("#9ff3ff"),
                orbit: c("#1fa7c0"),
                glow: 1.0,
                scanlines: 0.35,
                vignette: 0.4,
                ..m
            },
            "pixel" | "retro" => Style {
                name: "pixel".into(),
                land: vec![c("#5fa35a"), c("#7fbf5a"), c("#b5c76a"), c("#9a8a6a"), c("#f0f0f0")],
                water_shallow: c("#4aa3df"),
                water_deep: c("#2a6fb5"),
                coast: c("#e8d48a"),
                coast_width: 2.0,
                forest: c("#2f6f3a"),
                forest_opacity: 1.0,
                forest_symbols: "fill".into(),
                hillshade: 0.0,
                road: c("#c8a66a"),
                road_casing: c("#6a4a2a"),
                building: c("#b5523a"),
                building_edge: c("#3a1a10"),
                ink: c("#ffffff"),
                halo: Some(c("#000000")),
                compass: "none".into(),
                scale_bar: false,
                border: "line".into(),
                border_color: c("#000000"),
                route: c("#ff3b3b"),
                quantize: 6,
                pixelate: 4,
                ..m
            },
            "minimap" | "game" => Style {
                name: "minimap".into(),
                land_mode: "ramp".into(),
                // (mid tones: hillshade lifts level ground by a fifth, so a level clearing on the highest ground
                // of the window came out near white with the old top colour #cdc7bb)
                land: vec![c("#7f9463"), c("#86995f"), c("#93935f"), c("#968a6c"), c("#9c937f")],
                water_shallow: c("#5fa6da"),
                water_deep: c("#3577b3"),
                coast: c("#2a5a86"),
                coast_width: 1.0,
                forest: c("#3d6b3a"),
                forest_opacity: 0.85,
                hillshade: 0.7,
                road: c("#f6efda"),
                road_casing: c("#3e372c"),
                path: c("#efe3c3"),
                building: c("#e2dace"),
                building_edge: c("#2f2a24"),
                ink: c("#ffffff"),
                halo: Some(c("#151a20")),
                border_color: c("#151a20"),
                player: c("#ffcf33"),
                npc: c("#ff7a3d"),
                route: c("#ffcf33"),
                compass: "none".into(),
                scale_bar: false,
                kind_colors: true,
                ..m
            },
            "minimal" => Style {
                name: "minimal".into(),
                land: vec![c("#e8ebe3")],
                land_mode: "flat".into(),
                hillshade: 0.15,
                forest: c("#cfe2c2"),
                forest_opacity: 0.9,
                compass: "none".into(),
                scale_bar: false,
                ..m
            },
            "sketch" | "pencil" => Style {
                name: "sketch".into(),
                land_mode: "flat".into(),
                land: vec![c("#f7f5f0")],
                water_shallow: c("#eef1f2"),
                water_deep: c("#e2e7ea"),
                coast: c("#333333"),
                coast_width: 1.4,
                coast_ripples: 2,
                forest: c("#555555"),
                forest_opacity: 0.8,
                forest_symbols: "trees".into(),
                hillshade: 0.0,
                contour_interval: 25.0,
                contour: c("#b8b8b8"),
                mountain_symbols: true,
                road: c("#333333"),
                road_casing: c("#f7f5f0"),
                road_width: 0.5,
                path: c("#666666"),
                building: c("#d8d8d8"),
                building_edge: c("#222222"),
                room: c("#f7f5f0"),
                wall: c("#222222"),
                door: c("#f7f5f0"),
                ink: c("#222222"),
                halo: None,
                compass: "rose".into(),
                border: "line".into(),
                border_color: c("#222222"),
                route: c("#222222"),
                route_dash: Some([6.0, 5.0]),
                marker: c("#222222"),
                player: c("#222222"),
                space: c("#f7f5f0"),
                stars: c("#222222"),
                orbit: c("#555555"),
                glow: 0.0,
                paper: 0.35,
                paper_color: c("#f7f5f0"),
                wobble: 1.0,
                ..m
            },
            _ => return None,
        };
        Some(s)
    }

    /// A preset by name, or {preset, ...overrides}.
    pub fn resolve(v: &serde_json::Value) -> Result<Style, String> {
        let names = || PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ");
        match v {
            serde_json::Value::Null => Ok(Style::modern()),
            serde_json::Value::String(s) => Style::preset(s).ok_or_else(|| format!("unknown map style '{s}'. Styles: {}", names())),
            serde_json::Value::Object(m) => {
                let base_name = m.get("preset").and_then(|x| x.as_str()).unwrap_or("modern");
                let base = Style::preset(base_name).ok_or_else(|| format!("unknown map style '{base_name}'. Styles: {}", names()))?;
                let mut j = serde_json::to_value(&base).unwrap();
                for (k, val) in m {
                    if k == "preset" {
                        continue;
                    }
                    if j.get(k).is_none() {
                        let fields: Vec<String> = j.as_object().unwrap().keys().cloned().collect();
                        return Err(format!("unknown style field '{k}'. Fields: {}", fields.join(", ")));
                    }
                    j[k] = val.clone();
                }
                serde_json::from_value(j).map_err(|e| format!("style: {e}"))
            }
            _ => Err("style must be a name or an object".into()),
        }
    }

    pub fn catalogue() -> serde_json::Value {
        serde_json::json!({
            "presets": PRESETS.iter().map(|(n, d)| serde_json::json!({"name": n, "about": d})).collect::<Vec<_>>(),
            "fields": serde_json::to_value(Style::modern()).unwrap(),
            "usage": "style: \"scroll\" or {\"preset\": \"scroll\", \"route\": \"#2050a0\", \"paper_texture\": \"art/paper.png\"}"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_resolves_and_round_trips() {
        for (n, _) in PRESETS {
            let s = Style::preset(n).unwrap();
            let j = serde_json::to_value(&s).unwrap();
            let back: Style = serde_json::from_value(j).unwrap();
            assert_eq!(s, back, "{n}");
        }
    }

    #[test]
    fn overrides_and_errors() {
        let s = Style::resolve(&serde_json::json!({"preset": "scroll", "route": "#2050a0", "wobble": 0})).unwrap();
        assert_eq!(s.name, "scroll");
        assert_eq!(hex(s.route.0), "#2050a0");
        assert_eq!(s.wobble, 0.0);
        assert!(Style::resolve(&serde_json::json!({"rout": "red"})).unwrap_err().contains("unknown style field 'rout'"));
        assert!(Style::resolve(&serde_json::json!({"route": "reddish"})).unwrap_err().contains("not a colour"));
        assert!(Style::resolve(&serde_json::json!("vaporwave")).unwrap_err().contains("Styles: modern"));
        let s = Style::resolve(&serde_json::json!({"ink": [255, 0, 0]})).unwrap();
        assert_eq!(s.ink.0, [1.0, 0.0, 0.0]);
    }
}

/// What a building is used for, from its `kind`: the group used for colours and minimap labels.
pub fn building_group(kind: &str) -> &'static str {
    let k = kind.to_ascii_lowercase().replace(['-', ' '], "_");
    let has = |w: &[&str]| w.iter().any(|x| k.contains(x));
    if has(&["hospital", "clinic", "pharmacy", "doctor", "medical", "dentist", "infirmary", "surgery"]) {
        "medical"
    } else if has(&["police", "fire", "town_hall", "city_hall", "hall", "court", "post", "library", "school", "college", "university", "government", "civic", "embassy", "prison", "barracks", "museum"]) {
        "civic"
    } else if has(&["temple", "church", "chapel", "mosque", "shrine", "cathedral", "synagogue", "monastery", "abbey"]) {
        "worship"
    } else if has(&["station", "depot", "airport", "port", "terminal", "garage", "parking", "dock", "harbour", "harbor"]) {
        "transit"
    } else if has(&["shop", "store", "market", "tavern", "inn", "pub", "bar", "restaurant", "cafe", "bank", "hotel", "office", "mall", "bakery", "butcher", "commercial", "retail", "supermarket"]) {
        "commercial"
    } else if has(&["workshop", "factory", "warehouse", "mill", "smithy", "forge", "farm", "barn", "industrial", "plant", "mine", "quarry", "stable"]) {
        "industrial"
    } else {
        "residential"
    }
}

/// The colour a `kind_colors` map gives a building group (None = the style's building colour).
pub fn building_group_color(group: &str) -> Option<Rgb> {
    let h = |s: &str| parse_color(s).ok();
    match group {
        "medical" => h("#ef6b6b"),
        "civic" => h("#79a6e0"),
        "worship" => h("#b59be0"),
        "transit" => h("#6fd0c4"),
        "commercial" => h("#f2b65a"),
        "industrial" => h("#a88f80"),
        _ => None,
    }
}
