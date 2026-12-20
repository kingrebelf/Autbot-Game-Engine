//! BeamNG vehicle materials (`*.materials.json`) turned into what the engine draws: a colour per vertex
//! (sampled from the material's textures at the vertex's uv, with the configuration's paint laid over the
//! painted parts), ambient occlusion, and a surface kind (paint, plastic, metal, glass, rubber, lamp).
//!
//! Both material versions are read. Version 0 (`colorMap`, `diffuseColor`, stage 3 `instanceDiffuse` with a
//! `_c` mask) and version 1.5 PBR (`baseColorMap`, `baseColorFactor`, `colorPaletteMap` whose red, green and
//! blue say where paints 1, 2 and 3 go, and an `opacityMap` for how much of the paint layer shows). Textures
//! are DDS (any BC format), PNG or JPG; like BeamNG, a `.png` reference also finds a `.dds` of the same name,
//! and a file missing from its folder is looked for anywhere in the mounted mods.

use super::jbeam;
use super::vfs::Vfs;
use glam::Vec2;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Engine material ids (shaders/entity.wgsl). The texture layer byte carries roughness for paint and metal.
pub const M_VEH: u32 = 59; // dielectric: paint, plastic, fabric, rubber (roughness in the layer byte)
pub const M_VEH_GLASS: u32 = 60;
pub const M_VEH_METAL: u32 = 61; // metal (roughness in the layer byte)
pub const M_VEH_LAMP: u32 = 62; // light lenses and bulbs: glow when the lights are on

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paint,
    Plastic,
    Metal,
    Glass,
    Rubber,
    Lamp,
    /// damage stand-ins (`_dmg`) and dashboard indicator states: not drawn
    Hidden,
}

/// A decoded texture, at most 512 pixels across (colours are sampled per vertex, so that is plenty).
pub struct Tex {
    pub w: usize,
    pub h: usize,
    /// linear RGBA (sRGB decoded unless the texture holds data)
    pub px: Vec<[f32; 4]>,
}

impl Tex {
    pub fn sample(&self, uv: Vec2) -> [f32; 4] {
        // bilinear, wrapping
        let x = uv.x * self.w as f32 - 0.5;
        let y = uv.y * self.h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |xi: f32, yi: f32| {
            let xi = (xi as i64).rem_euclid(self.w as i64) as usize;
            let yi = (yi as i64).rem_euclid(self.h as i64) as usize;
            self.px[yi * self.w + xi]
        };
        let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        let mut o = [0.0; 4];
        for k in 0..4 {
            o[k] = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
        }
        o
    }
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// What one material does at a vertex.
#[derive(Clone)]
pub struct VMat {
    pub name: String,
    pub kind: Kind,
    pub base: [f32; 3],
    pub base_map: Option<Arc<Tex>>,
    pub ao_map: Option<Arc<Tex>>,
    /// version 1.5 paint layer: palette (which paint) and opacity (how much)
    pub palette: Option<Arc<Tex>>,
    pub paint_opacity: Option<Arc<Tex>>,
    /// version 0 paint layer: a mask in the alpha (and a tint in the colour) of the `instanceDiffuse` stage
    pub paint_mask: Option<Arc<Tex>>,
    /// the material is painted all over (an `instanceDiffuse` stage without a usable mask)
    pub painted: bool,
    pub rough: f32,
    pub emissive: bool,
    /// the textured material (pbr.rs) with the full-size normal, roughness, metal and (unpainted) colour maps,
    /// where the GPU draws them
    pub pbr: Option<u32>,
}

pub struct Shaded {
    pub color: [f32; 3],
    pub ao: f32,
    pub material: u32,
    pub layer: u32,
}

impl VMat {
    /// Colour and surface at a vertex. `paints` are linear RGBA (alpha unused) from the configuration.
    #[allow(dead_code)]
    pub fn shade(&self, uv: Vec2, paints: &[[f32; 4]]) -> Shaded {
        self.shade_with(uv, paints, &[])
    }

    /// `shade` with a finish per paint slot (metallic, roughness, clear coat) for the painted areas.
    pub fn shade_with(&self, uv: Vec2, paints: &[[f32; 4]], finish: &[super::flex::Finish]) -> Shaded {
        let mut c = self.base;
        let mut slot = 0usize;
        if let Some(t) = &self.base_map {
            let s = t.sample(uv);
            c = [c[0] * s[0], c[1] * s[1], c[2] * s[2]];
        }
        let paint = |i: usize| paints.get(i).or(paints.first()).map(|p| [p[0], p[1], p[2]]).unwrap_or([0.55, 0.56, 0.58]);
        let mut paint_w = 0.0;
        let mut pc = paint(0);
        if let Some(pal) = &self.palette {
            let p = pal.sample(uv);
            let sum = p[0] + p[1] + p[2];
            if sum > 0.02 {
                slot = if p[1] > p[0] && p[1] >= p[2] { 1 } else if p[2] > p[0] && p[2] > p[1] { 2 } else { 0 };
                let (a, b, d) = (paint(0), paint(1), paint(2));
                pc = [(a[0] * p[0] + b[0] * p[1] + d[0] * p[2]) / sum, (a[1] * p[0] + b[1] * p[1] + d[1] * p[2]) / sum, (a[2] * p[0] + b[2] * p[1] + d[2] * p[2]) / sum];
            }
            paint_w = match &self.paint_opacity {
                Some(o) => o.sample(uv)[0],
                None => sum.min(1.0),
            };
        } else if let Some(m) = &self.paint_mask {
            let v = m.sample(uv);
            paint_w = v[3];
            pc = [pc[0] * v[0].max(0.6), pc[1] * v[1].max(0.6), pc[2] * v[2].max(0.6)];
        } else if self.painted {
            paint_w = 1.0;
        }
        for k in 0..3 {
            c[k] = c[k] * (1.0 - paint_w) + pc[k] * paint_w;
        }
        let ao = self.ao_map.as_ref().map(|t| t.sample(uv)[0]).unwrap_or(1.0).clamp(0.0, 1.0);
        let fin = finish.get(slot).or(finish.first()).copied();
        let (material, rough) = match self.kind {
            Kind::Glass => (M_VEH_GLASS, 0.03),
            Kind::Metal => (M_VEH_METAL, self.rough),
            Kind::Lamp => (M_VEH_LAMP, 0.1),
            Kind::Paint | Kind::Plastic | Kind::Rubber | Kind::Hidden => match fin {
                Some(f) if paint_w > 0.5 && f.metallic >= 0.5 => {
                    // metallic paint: the metal shader darkens its albedo to 35 %, so lift the colour to keep
                    // the hue's brightness; flakes under a clear coat stay fairly glossy
                    for k in 0..3 {
                        c[k] = (c[k] / 0.35 * (0.45 + 0.25 * (1.0 - f.metallic))).min(1.0);
                    }
                    (M_VEH_METAL, (f.roughness * (1.0 - f.clearcoat * 0.6)).clamp(0.05, 1.0))
                }
                // painted areas get the clear coat's gloss (or the finish's roughness)
                Some(f) => (M_VEH, self.rough * (1.0 - paint_w) + (f.roughness * (1.0 - f.clearcoat * 0.7)).clamp(0.04, 1.0) * paint_w),
                None => (M_VEH, self.rough * (1.0 - paint_w) + 0.12 * paint_w),
            },
        };
        if let Some(pi) = self.pbr
            && !matches!(self.kind, Kind::Glass | Kind::Lamp)
        {
            // (layer: the material index, 12 bits; flex.rs spreads it over the layer byte and LOD nibble)
            return Shaded { color: c, ao, material: crate::pbr::M_PBR, layer: pi };
        }
        Shaded { color: c, ao, material, layer: (rough.clamp(0.0, 1.0) * 255.0) as u32 }
    }
}

/// Every material the mounted mods define, by name (and by `mapTo`), with a texture cache.
#[derive(Default)]
pub struct MatLib {
    defs: HashMap<String, Value>,
    tex: HashMap<String, Option<Arc<Tex>>>,
    pub missing_textures: Vec<String>,
}

impl MatLib {
    pub fn load(vfs: &Vfs, files: &[String]) -> MatLib {
        let mut lib = MatLib::default();
        // BeamNG binds a Collada material to the definition whose `mapTo` names it; the JSON key (or `name`)
        // is only a fallback. When several map to one name, the newest material version wins (a model can
        // keep an old version 0 entry beside its version 1.5 one, e.g. the Covet's "covet" -> "covet_old").
        let mut by_map: HashMap<String, (bool, f64, Value)> = HashMap::new();
        let mut by_name: HashMap<String, Value> = HashMap::new();
        for f in files {
            let shared = f.starts_with("vehicles/common/");
            let Ok(text) = vfs.read_text(f) else { continue };
            let Ok(v) = jbeam::parse(&text) else { continue };
            let Some(map) = v.as_object() else { continue };
            for (k, m) in map {
                if !m.is_object() {
                    continue;
                }
                let name = m.get("name").and_then(|x| x.as_str()).unwrap_or(k).to_lowercase();
                // later files do not replace a definition (the model's own folder is listed first)
                by_name.entry(name).or_insert_with(|| m.clone());
                if let Some(to) = m.get("mapTo").and_then(|x| x.as_str()) {
                    let ver = m.get("version").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let e = by_map.entry(to.to_lowercase()).or_insert((shared, ver, m.clone()));
                    // the model's own definitions beat shared ones; among equals the newer version wins
                    if e.0 == shared && ver > e.1 {
                        *e = (shared, ver, m.clone());
                    }
                }
            }
        }
        for (k, (_, _, m)) in by_map {
            lib.defs.insert(k, m);
        }
        for (k, m) in by_name {
            lib.defs.entry(k).or_insert(m);
        }
        lib
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    fn texture(&mut self, vfs: &Vfs, model: &str, path: &str, data: bool) -> Option<Arc<Tex>> {
        let key = format!("{}|{data}", path.to_lowercase());
        if let Some(t) = self.tex.get(&key) {
            return t.clone();
        }
        let t = load_texture(vfs, model, path, data);
        if t.is_none() && !path.to_lowercase().contains("null.dds") {
            self.missing_textures.push(path.to_string());
        }
        let t = t.map(Arc::new);
        self.tex.insert(key, t.clone());
        t
    }

    /// The material named `name` as the vehicle draws it.
    pub fn get(&mut self, vfs: &Vfs, model: &str, name: &str) -> VMat {
        let lname = name.to_lowercase();
        let def = self.defs.get(&lname).cloned();
        let mut m = VMat { name: name.to_string(), kind: guess_kind(&lname, def.as_ref()), base: [0.5; 3], base_map: None, ao_map: None, palette: None, paint_opacity: None, paint_mask: None, painted: false, rough: 0.6, emissive: false, pbr: None };
        m.rough = match m.kind {
            Kind::Metal => 0.3,
            Kind::Rubber => 0.9,
            Kind::Plastic => 0.6,
            _ => 0.4,
        };
        let Some(def) = def else {
            m.base = fallback_colour(&lname, m.kind);
            return m;
        };
        let stages: Vec<Value> = def.get("Stages").and_then(|s| s.as_array()).cloned().unwrap_or_default();
        let get_s = |st: &Value, k: &str| st.get(k).and_then(|x| x.as_str()).map(|x| x.to_string()).filter(|x| !x.is_empty());
        let get_c = |st: &Value, k: &str| -> Option<[f32; 3]> {
            let a = st.get(k)?.as_array()?;
            (a.len() >= 3).then(|| [a[0].as_f64().unwrap_or(1.0) as f32, a[1].as_f64().unwrap_or(1.0) as f32, a[2].as_f64().unwrap_or(1.0) as f32])
        };
        let mut base_set = false;
        let mut any_tex_missing = false;
        for (si, st) in stages.iter().enumerate() {
            if !st.is_object() || st.as_object().is_some_and(|o| o.is_empty()) {
                continue;
            }
            let instance = st.get("instanceDiffuse").and_then(|x| x.as_bool()).unwrap_or(false);
            let color_map = get_s(st, "baseColorMap").or_else(|| get_s(st, "colorMap")).or_else(|| get_s(st, "diffuseMap"));
            let colour = get_c(st, "baseColorFactor").or_else(|| get_c(st, "diffuseColor"));
            if st.get("glow").and_then(|x| x.as_bool()).unwrap_or(false) || get_s(st, "emissiveMap").is_some() || st.get("emissive").and_then(|x| x.as_bool()).unwrap_or(false) {
                m.emissive = true;
            }
            if let Some(r) = st.get("roughnessFactor").and_then(|x| x.as_f64()) {
                if si == 0 {
                    m.rough = (r as f32).clamp(0.05, 1.0);
                }
            }
            if instance {
                // the paint layer
                if let Some(p) = get_s(st, "colorPaletteMap") {
                    m.palette = self.texture(vfs, model, &p, true);
                    if let Some(o) = get_s(st, "opacityMap") {
                        m.paint_opacity = self.texture(vfs, model, &o, true);
                    }
                    if m.palette.is_none() {
                        m.painted = true;
                    }
                } else if let Some(cm) = color_map.as_ref().filter(|c| !c.contains("null.dds")) {
                    m.paint_mask = self.texture(vfs, model, cm, false);
                    if m.paint_mask.is_none() {
                        // the stock mask is not here: the parts using a paint layer are mostly body panels
                        m.painted = true;
                    }
                } else {
                    m.painted = true;
                }
                if m.kind == Kind::Plastic {
                    m.kind = Kind::Paint;
                }
                continue;
            }
            if !base_set {
                if let Some(cm) = color_map.as_ref().filter(|c| !c.to_lowercase().contains("null.dds")) {
                    let t = self.texture(vfs, model, cm, false);
                    if t.is_some() {
                        m.base_map = t;
                        m.base = colour.unwrap_or([1.0; 3]);
                        base_set = true;
                    } else {
                        any_tex_missing = true;
                    }
                } else if let Some(c) = colour {
                    if si > 0 || color_map.is_none() {
                        m.base = c;
                        base_set = c != [1.0; 3] || color_map.is_none();
                    }
                }
            }
            if m.ao_map.is_none() {
                if let Some(a) = get_s(st, "ambientOcclusionMap") {
                    m.ao_map = self.texture(vfs, model, &a, true);
                }
            }
        }
        if !base_set || (any_tex_missing && m.base_map.is_none()) {
            m.base = fallback_colour(&lname, m.kind);
        }
        if m.kind == Kind::Lamp {
            m.emissive = true;
        }
        m.pbr = self.pbr_material(vfs, model, &lname, &stages, &m);
        m
    }

    /// The full-size maps of a material's first stage as a textured material (pbr.rs). The colour map is used
    /// only where no paint layer covers the material (the vertex colours carry the paint); occlusion stays in the
    /// vertex colours.
    fn pbr_material(&mut self, vfs: &Vfs, model: &str, lname: &str, stages: &[Value], m: &VMat) -> Option<u32> {
        if !crate::pbr::supported() || matches!(m.kind, Kind::Glass | Kind::Lamp | Kind::Hidden) {
            return None;
        }
        let st = stages.iter().find(|st| st.is_object() && !st.get("instanceDiffuse").and_then(|x| x.as_bool()).unwrap_or(false))?;
        let get_s = |k: &str| st.get(k).and_then(|x| x.as_str()).map(|x| x.to_string()).filter(|x| !x.is_empty() && !x.to_lowercase().contains("null.dds"));
        let get_f = |k: &str| st.get(k).and_then(|x| x.as_f64()).map(|x| x as f32);
        let mut lib = crate::pbr::lib();
        let mut tex = |path: Option<String>, role: crate::pbr::Role| -> u32 {
            let Some(path) = path else { return crate::pbr::NO_TEX };
            let Some((found, bytes)) = find_file(vfs, model, &path) else { return crate::pbr::NO_TEX };
            lib.texture(&format!("beamng:{found}"), role, move || Some(crate::pbr::Source::Encoded { bytes: Arc::new(bytes), name: found.clone() }))
        };
        let painted = m.palette.is_some() || m.paint_mask.is_some() || m.painted;
        let base = if painted || m.base_map.is_none() { crate::pbr::NO_TEX } else { tex(get_s("baseColorMap").or_else(|| get_s("colorMap")).or_else(|| get_s("diffuseMap")), crate::pbr::Role::Color) };
        let normal = tex(get_s("normalMap"), crate::pbr::Role::Normal);
        let rough = tex(get_s("roughnessMap"), crate::pbr::Role::Mask);
        let metal = tex(get_s("metallicMap"), crate::pbr::Role::Mask);
        let mut flags = crate::pbr::F_NORMAL_DX | crate::pbr::F_ROUGH_RED;
        if base == crate::pbr::NO_TEX {
            flags |= crate::pbr::F_BASE_FROM_VERTEX;
        }
        let metallic = get_f("metallicFactor").unwrap_or(if m.kind == Kind::Metal { 1.0 } else { 0.0 });
        let r = if painted { 0.12 } else { m.rough };
        let mut gm = crate::pbr::GpuMaterial {
            base: [m.base[0], m.base[1], m.base[2], 1.0],
            emissive: [0.0; 4],
            pbr: [metallic, r, get_f("normalMapStrength").unwrap_or(1.0), 1.0],
            tex: [base, normal, rough, crate::pbr::NO_TEX],
            tex2: [crate::pbr::NO_TEX, flags, metal, 0],
            ..Default::default()
        };
        // car paint has a clear coat over it (Settings::material_layers); only on a material that has maps, so
        // which parts are textured stays as it was
        if painted && gm.has_textures() {
            gm.tex2[3] = crate::pbr::SHADE_COAT;
            gm.layer = [1.0, 0.04, 0.0, 0.0];
        }
        lib.material(&format!("beamng:{model}:{lname}"), gm)
    }
}

fn guess_kind(name: &str, def: Option<&Value>) -> Kind {
    let has = |w: &str| name.contains(w);
    if has("_dmg") || name.ends_with("_start") || name.ends_with("_on") && !has("light") {
        return Kind::Hidden;
    }
    // dashboard warning lamps (abs, checkengine, oil...) are tiny quads lit by the game's logic
    if matches!(name, "abs" | "checkengine" | "highbeam" | "lowbeam" | "lowfuel" | "lowpressure" | "oil" | "parkingbrake" | "temp" | "signal_l" | "signal_r" | "battery" | "hazard") {
        return Kind::Hidden;
    }
    let translucent = def.and_then(|d| d.get("translucent")).and_then(|x| x.as_bool()).unwrap_or(false);
    if has("glass") || has("window") || has("windshield") {
        return Kind::Glass;
    }
    if has("light") || has("lamp") || has("signal") || has("brake") && !has("brakedisc") && !has("caliper") || has("glow") {
        return Kind::Lamp;
    }
    if has("chrome") || has("alumin") || has("metal") || has("steel") || has("exhaust") || has("rotor") || has("disc") {
        return Kind::Metal;
    }
    if has("tire") || has("tyre") || has("rubber") {
        return Kind::Rubber;
    }
    if translucent {
        return Kind::Glass;
    }
    Kind::Plastic
}

/// A colour for a material whose textures are not available (stock BeamNG textures a mod relies on).
fn fallback_colour(name: &str, kind: Kind) -> [f32; 3] {
    match kind {
        Kind::Glass => [0.02, 0.025, 0.03],
        Kind::Metal => [0.55, 0.56, 0.58],
        Kind::Rubber => [0.03, 0.03, 0.03],
        Kind::Lamp => {
            if name.contains("tail") || name.contains("brake") {
                [0.5, 0.02, 0.02]
            } else if name.contains("signal") {
                [0.6, 0.3, 0.02]
            } else {
                [0.8, 0.8, 0.8]
            }
        }
        _ => {
            if name.contains("carbon") {
                [0.03, 0.03, 0.035]
            } else if name.contains("fabric") || name.contains("carpet") || name.contains("seat") || name.contains("interior") {
                [0.06, 0.06, 0.065]
            } else {
                [0.08, 0.08, 0.085]
            }
        }
    }
}

/// Find a texture file the way BeamNG does (see load_texture): its path in the mods and its bytes.
fn find_file(vfs: &Vfs, model: &str, path: &str) -> Option<(String, Vec<u8>)> {
    let p = path.trim().trim_start_matches('/').replace('\\', "/");
    let stem = match p.rfind('.') {
        Some(i) if p.len() - i <= 5 => p[..i].to_string(),
        _ => p.clone(),
    };
    let mut tries = vec![p.clone()];
    for ext in ["dds", "png", "jpg", "jpeg"] {
        tries.push(format!("{stem}.{ext}"));
    }
    let prefer = format!("vehicles/{model}/");
    for t in &tries {
        let found = if vfs.exists(t) { Some(t.clone()) } else { vfs.find_name(t, &prefer) };
        if let Some(f) = found
            && let Ok(bytes) = vfs.read(&f)
        {
            return Some((f, bytes));
        }
    }
    None
}

/// Find and decode a texture the way BeamNG does: the path as written, then the same name with another
/// extension (`.png` and `.dds` stand for each other), then the file name anywhere in the mounted mods.
fn load_texture(vfs: &Vfs, model: &str, path: &str, data: bool) -> Option<Tex> {
    let p = path.trim().trim_start_matches('/').replace('\\', "/");
    let stem = match p.rfind('.') {
        Some(i) if p.len() - i <= 5 => p[..i].to_string(),
        _ => p.clone(),
    };
    let mut tries = vec![p.clone()];
    for ext in ["dds", "png", "jpg", "jpeg"] {
        tries.push(format!("{stem}.{ext}"));
    }
    let prefer = format!("vehicles/{model}/");
    for t in &tries {
        let found = if vfs.exists(t) { Some(t.clone()) } else { vfs.find_name(t, &prefer) };
        if let Some(f) = found {
            if let Ok(bytes) = vfs.read(&f) {
                if let Some(img) = decode(&bytes, &f) {
                    return Some(to_tex(img, data || f.contains(".data.") || f.contains(".normal.")));
                }
            }
        }
    }
    None
}

fn decode(bytes: &[u8], name: &str) -> Option<image::RgbaImage> {
    if name.to_lowercase().ends_with(".dds") || bytes.starts_with(b"DDS ") {
        let dds = image_dds::ddsfile::Dds::read(std::io::Cursor::new(bytes)).ok()?;
        // the first mip level no wider than 512 pixels
        let (w, levels) = (dds.get_width().max(1), dds.get_num_mipmap_levels().max(1));
        let mut mip = 0;
        while mip + 1 < levels && (w >> mip) > 512 {
            mip += 1;
        }
        return image_dds::image_from_dds(&dds, mip).ok().or_else(|| image_dds::image_from_dds(&dds, 0).ok());
    }
    image::load_from_memory(bytes).ok().map(|i| i.to_rgba8())
}

fn to_tex(img: image::RgbaImage, data: bool) -> Tex {
    let img = if img.width() > 512 || img.height() > 512 {
        let s = 512.0 / img.width().max(img.height()) as f32;
        image::imageops::resize(&img, ((img.width() as f32 * s) as u32).max(1), ((img.height() as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img
        .pixels()
        .map(|p| {
            let f = |c: u8| c as f32 / 255.0;
            if data {
                [f(p[0]), f(p[1]), f(p[2]), f(p[3])]
            } else {
                [srgb_to_linear(f(p[0])), srgb_to_linear(f(p[1])), srgb_to_linear(f(p[2])), f(p[3])]
            }
        })
        .collect();
    Tex { w, h, px }
}

/// One line about a material (tests and `vehicle_info`).
#[allow(dead_code)]
pub fn describe(m: &VMat) -> String {
    format!(
        "{} {:?} base {:?} map {} palette {} opacity {} mask {} painted {} rough {:.2}",
        m.name, m.kind, m.base.map(|x| (x * 100.0).round() / 100.0), m.base_map.is_some(), m.palette.is_some(), m.paint_opacity.is_some(), m.paint_mask.is_some(), m.painted, m.rough
    )
}

#[cfg(test)]
mod map_to_tests {
    #[test]
    fn collada_material_binds_by_map_to_and_newest_version() {
        let dir = std::env::temp_dir().join(format!("autbot-mapto-{}", std::process::id()));
        let model = dir.join("vehicles/covet");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::write(
            model.join("main.materials.json"),
            r#"{
              "covet": {"name": "covet", "mapTo": "covet_old", "Stages": [{"colorMap": "vehicles/covet/covet_d.dds"}]},
              "covet_main": {"name": "covet_main", "mapTo": "covet", "version": 1.5, "Stages": [{"baseColorFactor": [0.9, 0.1, 0.1, 1]}]},
              "covet_main_v0": {"name": "covet_main_v0", "mapTo": "covet", "Stages": [{"diffuseColor": [0.1, 0.9, 0.1, 1]}]}
            }"#,
        )
        .unwrap();
        let mut vfs = super::Vfs::default();
        vfs.mount(&dir).unwrap();
        let lib = super::MatLib::load(&vfs, &vfs.list("vehicles/covet"));
        let d = lib.defs.get("covet").unwrap();
        assert_eq!(d.get("name").and_then(|x| x.as_str()), Some("covet_main"));
        assert_eq!(lib.defs.get("covet_old").and_then(|d| d.get("name")).and_then(|x| x.as_str()), Some("covet"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
