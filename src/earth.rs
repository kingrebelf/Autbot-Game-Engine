//! The Earth map: real elevation, coastlines and biomes for a planet that looks like Earth.
//!
//! Two images in `assets/earth/` cover the globe on a 4096 x 2048 latitude/longitude grid (about 10 km a pixel at
//! the equator). Pixel (x, y) is centred on longitude -180 + 360 (x + 0.5) / 4096 and latitude 90 - 180 (y + 0.5) / 2048.
//!
//! - `earth_height.png` (16-bit grey): elevation + 11000 m, from the AWS Terrain Tiles (SRTM, GMTED, ETOPO1 and
//!   other public sources, Terrarium encoding), averaged down to the grid. The sea floor is included.
//! - `earth_cover.png` (8-bit RGB): R = biome (`BIOME_IDS`, 0 = sea and lakes), G = relief (how mountainous the land
//!   around is, 0..255), B = 255 on land. Biomes come from RESOLVE Ecoregions 2017 (Dinerstein et al., CC-BY 4.0),
//!   each of the 846 ecoregions mapped to the nearest biome of the engine's library; the sea takes the biome of the
//!   nearest coast, so land that the detail noise lifts out of the water has one.
//!
//! `tools/earth/build_earth.py` rebuilds both from the sources.
//!
//! A body uses the map through three layer kinds of its terrain recipe (see procgen.rs `NoiseKind`): `earth`
//! (the map's elevation in metres), `earth_relief` (the relief, 0..1, as a mask for mountain layers) and
//! `earth_coast` (keeps land the map calls land above the sea, and the sea below it, so the detail noise cannot
//! move a coast by more than a few kilometres). Its climate then takes temperature and moisture from the map's
//! biomes (`Climate::point`), colder above the map's own height. The GPU reads the same numbers from one texture
//! (`earth_map` in shaders/planet.wgsl, `gpu_texels` here) with the same bilinear arithmetic.

use glam::Vec3;
use std::sync::OnceLock;

pub const W: usize = 4096;
pub const H: usize = 2048;
/// metres added to the elevation in the height image and the GPU texture
pub const OFFSET: f32 = 11000.0;
/// temperature (climate units, 0 polar .. 1 equatorial) lost per metre above the map's own height:
/// 6.5 degrees C per km over a scale of about 55 degrees
pub const LAPSE: f32 = 1.0 / 8500.0;

/// The biomes of the cover image, by index (0 = sea, lakes).
pub const BIOME_IDS: [&str; 21] = [
    "", "ice_sheet", "tundra", "taiga", "montane_conifer_forest", "temperate_broadleaf_forest", "temperate_mixed_forest",
    "temperate_rainforest", "prairie", "steppe", "heath", "mediterranean_scrub", "savanna", "tropical_dry_forest",
    "tropical_rainforest", "hot_desert", "rocky_desert", "semi_arid_shrubland", "canyonlands", "mangrove", "marsh",
];

const HEIGHT_PNG: &[u8] = include_bytes!("../assets/earth/earth_height.png");
const COVER_PNG: &[u8] = include_bytes!("../assets/earth/earth_cover.png");

/// A major city: where it is and how the architect should build it (`city` console command, world maps).
pub struct City {
    /// key for commands and plans (lower case, underscores)
    pub key: &'static str,
    pub name: &'static str,
    pub country: &'static str,
    /// centre (city hall or the historic core), degrees
    pub lat: f64,
    pub lon: f64,
    /// architect region (rules/architect/regions.json)
    pub region: &'static str,
    /// people in the urban area, millions (UN World Urbanization Prospects 2018, 2025 estimates, rounded)
    pub millions: f32,
}

/// Ten of the world's major cities, one or more on every inhabited continent.
pub const CITIES: [City; 10] = [
    City { key: "new_york", name: "New York", country: "United States", lat: 40.7128, lon: -74.0060, region: "north_america", millions: 19.2 },
    City { key: "mexico_city", name: "Mexico City", country: "Mexico", lat: 19.4326, lon: -99.1332, region: "latin_america", millions: 22.8 },
    City { key: "sao_paulo", name: "Sao Paulo", country: "Brazil", lat: -23.5505, lon: -46.6333, region: "latin_america", millions: 22.9 },
    City { key: "london", name: "London", country: "United Kingdom", lat: 51.5074, lon: -0.1278, region: "western_europe", millions: 9.8 },
    City { key: "cairo", name: "Cairo", country: "Egypt", lat: 30.0444, lon: 31.2357, region: "middle_east", millions: 23.1 },
    City { key: "lagos", name: "Lagos", country: "Nigeria", lat: 6.4550, lon: 3.3841, region: "sub_saharan_africa", millions: 16.5 },
    City { key: "mumbai", name: "Mumbai", country: "India", lat: 18.9388, lon: 72.8354, region: "south_asia", millions: 22.1 },
    City { key: "shanghai", name: "Shanghai", country: "China", lat: 31.2304, lon: 121.4737, region: "east_asia", millions: 30.5 },
    City { key: "tokyo", name: "Tokyo", country: "Japan", lat: 35.6895, lon: 139.6917, region: "east_asia", millions: 37.0 },
    City { key: "sydney", name: "Sydney", country: "Australia", lat: -33.8688, lon: 151.2093, region: "north_america", millions: 5.3 },
];

/// The `plan_settlement` call that builds a city: its modern core, at the city's own site frame (0, 0), moved to
/// the best nearby ground (flat, dry, by the water).
pub fn city_plan(c: &City) -> serde_json::Value {
    serde_json::json!({
        "name": c.key, "x": 0.0, "z": 0.0, "find_site": true, "seed": 7, "build": true, "nav": true,
        "era": "modern", "region": c.region, "settlement": "city", "wealth": "middle",
        "population": 120000, "max_buildings": 900, "max_entities": 9000,
    })
}

/// A city by key or name, ignoring case, spaces, underscores and accents (`new york`, `NewYork`, `sao_paulo`).
pub fn find_city(q: &str) -> Option<&'static City> {
    let norm = |s: &str| s.to_lowercase().replace('ã', "a").chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let q = norm(q);
    CITIES.iter().find(|c| norm(c.key) == q || norm(c.name) == q).or_else(|| CITIES.iter().find(|c| !q.is_empty() && norm(c.name).starts_with(&q)))
}

pub struct EarthMap {
    /// per pixel: elevation (m), temperature, moisture (climate units), relief 0..1
    pub px: Vec<[f32; 4]>,
    /// per pixel: biome index (`BIOME_IDS`), land (1) or water (0)
    pub cover: Vec<[u8; 2]>,
}

static MAP: OnceLock<EarthMap> = OnceLock::new();

/// The map, decoded on first use (about a second).
pub fn map() -> &'static EarthMap {
    MAP.get_or_init(|| {
        let hi = image::load_from_memory(HEIGHT_PNG).expect("earth height map").into_luma16();
        let co = image::load_from_memory(COVER_PNG).expect("earth cover map").into_rgb8();
        assert!(hi.width() as usize == W && hi.height() as usize == H && co.width() as usize == W && co.height() as usize == H, "earth maps must be {W} x {H}");
        let tm: Vec<(f32, f32)> = BIOME_IDS.iter().map(|n| climate_of(n)).collect();
        let mut px = Vec::with_capacity(W * H);
        let mut cover = Vec::with_capacity(W * H);
        for (h, c) in hi.pixels().zip(co.pixels()) {
            let b = (c.0[0] as usize).min(BIOME_IDS.len() - 1);
            let (t, m) = tm[b];
            // (stored exactly as the GPU texture holds them: see gpu_texels)
            px.push([h.0[0] as f32 - OFFSET, q16(t), q16(m), q16(c.0[1] as f32 / 255.0)]);
            cover.push([b as u8, (c.0[2] > 127) as u8]);
        }
        EarthMap { px, cover }
    })
}

fn q16(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 65535.0).round() / 65535.0
}

/// The climate point (temperature, moisture) that gives a biome of the library on a planet with every biome
/// ("all"): the centre of the climate cell it holds that is nearest to its own climate. Mangroves and marshes
/// follow the lie of the land (azonal rows): they get the climate of the forest they border, and the coast does
/// the rest.
pub fn climate_of(name: &str) -> (f32, f32) {
    use crate::biomes::{find, zonal_count, BIOMES, GRID};
    let name = match name {
        "" => "temperate_broadleaf_forest",
        "mangrove" | "marsh" => "tropical_rainforest",
        n => n,
    };
    let Some(want) = find(name) else { return (0.5, 0.5) };
    let nz = zonal_count();
    let d = &BIOMES[want];
    let mut best: Option<(f32, (f32, f32))> = None;
    for iy in 0..GRID {
        for ix in 0..GRID {
            let (t, m) = ((ix as f32 + 0.5) / GRID as f32, (iy as f32 + 0.5) / GRID as f32);
            // the same nearest-climate rule as Climate::build for "all"
            let owner = (0..nz).min_by(|a, b| {
                let s = |i: usize| ((t - BIOMES[i].temp.0) / 0.25).powi(2) + ((m - BIOMES[i].moist.0) / 0.25).powi(2);
                s(*a).total_cmp(&s(*b))
            });
            if owner == Some(want) {
                let dist = (t - d.temp.0).powi(2) + (m - d.moist.0).powi(2);
                if best.is_none_or(|b| dist < b.0) {
                    best = Some((dist, (t, m)));
                }
            }
        }
    }
    best.map(|b| b.1).unwrap_or((d.temp.0, d.moist.0))
}

/// Latitude and longitude (degrees) of a direction in body space (+Y north). Same as universe::latlon_from_dir.
fn grid_xy(up: Vec3) -> (f32, f32) {
    let lat = up.y.clamp(-1.0, 1.0).asin();
    let lon = (-up.z).atan2(up.x);
    // (pixel coordinates, pixel centres at whole numbers)
    let x = (lon * (1.0 / std::f32::consts::TAU) + 0.5) * W as f32 - 0.5;
    let y = (0.5 - lat * std::f32::consts::FRAC_1_PI) * H as f32 - 0.5;
    (x, y)
}

/// (elevation m, temperature, moisture, relief) at a direction, bilinear between the four nearest pixels.
/// Twin of `earth_sample` in planet.wgsl.
pub fn sample(up: Vec3) -> [f32; 4] {
    let m = map();
    let (x, y) = grid_xy(up);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let xi0 = (x0 as i32).rem_euclid(W as i32) as usize;
    let xi1 = (xi0 + 1) % W;
    let yi0 = (y0 as i32).clamp(0, H as i32 - 1) as usize;
    let yi1 = (y0 as i32 + 1).clamp(0, H as i32 - 1) as usize;
    let a = m.px[yi0 * W + xi0];
    let b = m.px[yi0 * W + xi1];
    let c = m.px[yi1 * W + xi0];
    let d = m.px[yi1 * W + xi1];
    let mut o = [0.0f32; 4];
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bot = c[k] + (d[k] - c[k]) * fx;
        o[k] = top + (bot - top) * fy;
    }
    o
}

/// The biome index (`BIOME_IDS`) and land flag of the nearest pixel.
pub fn cover_at(up: Vec3) -> (usize, bool) {
    let (x, y) = grid_xy(up);
    let xi = (x.round() as i32).rem_euclid(W as i32) as usize;
    let yi = (y.round() as i32).clamp(0, H as i32 - 1) as usize;
    let c = map().cover[yi * W + xi];
    (c[0] as usize, c[1] != 0)
}

/// The texels of the GPU texture (Rgba16Uint, W x H): elevation + OFFSET, temperature, moisture, relief (0..65535).
pub fn gpu_texels() -> Vec<u16> {
    let m = map();
    let mut out = Vec::with_capacity(W * H * 4);
    for p in &m.px {
        out.push((p[0] + OFFSET).round().clamp(0.0, 65535.0) as u16);
        for v in &p[1..] {
            out.push((v * 65535.0).round() as u16);
        }
    }
    out
}

/// The share of the land the detail noise may not move: `band` metres either side of the sea in the map. Above
/// it the ground keeps at least 2 m above the sea, below it at least 2 m under it; between the two the noise
/// draws the coast. Returns the change to the height. Twin of `earth_coast` in planet.wgsl.
pub fn coast(e: f32, h: f32, sea: f32, band: f32) -> f32 {
    let up = crate::procgen::smoothstep(band, band * 2.0, e);
    let down = crate::procgen::smoothstep(band, band * 2.0, -e);
    let lift = ((sea + 2.0) - h).max(0.0) * up;
    let drop = (h - (sea - 2.0)).max(0.0) * down;
    lift - drop
}

/// Temperature and moisture of an Earth body at a place: the map's biome climate, colder above the map's own
/// height (the hills and peaks the detail adds), frayed a little so borders are not the map's straight lines.
/// Twin of `earth_tm` in planet.wgsl.
pub fn earth_tm(e: [f32; 4], alt: f32, d1: f32, d2: f32, d3: f32) -> (f32, f32) {
    let t = e[1] - (alt - e[0].max(0.0)) * LAPSE + 0.018 * d3 + 0.012 * d1;
    let m = e[2] + 0.018 * d2 - 0.012 * d3;
    (t, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::universe::dir_from_latlon;

    fn at(lat: f64, lon: f64) -> [f32; 4] {
        sample(dir_from_latlon(lat, lon).as_vec3())
    }

    /// Places everybody knows are where they should be: land, sea, mountains and the biome.
    #[test]
    fn known_places() {
        // (name, lat, lon, land, biome)
        let places = [
            ("Sahara", 23.0, 12.0, true, "hot_desert"),
            ("Amazon", -4.0, -62.0, true, "tropical_rainforest"),
            ("Siberia", 62.0, 100.0, true, "taiga"),
            ("Greenland", 75.0, -40.0, true, "ice_sheet"),
            ("Antarctica", -80.0, 30.0, true, "ice_sheet"),
            ("Kansas", 38.5, -98.0, true, "prairie"),
            ("Kazakh steppe", 50.0, 70.0, true, "steppe"),
            ("Germany", 51.0, 10.0, true, "temperate_broadleaf_forest"),
            ("Poland", 52.5, 20.0, true, "temperate_mixed_forest"),
            ("Pacific", 0.0, -150.0, false, ""),
            ("Atlantic", 30.0, -40.0, false, ""),
            ("Mediterranean", 35.0, 18.0, false, ""),
            ("Hudson Bay", 60.0, -85.0, false, ""),
        ];
        for (name, lat, lon, land, biome) in places {
            let e = at(lat, lon);
            let (b, l) = cover_at(dir_from_latlon(lat, lon).as_vec3());
            assert_eq!(l, land, "{name}: land {l}, elevation {}", e[0]);
            assert_eq!(e[0] > 0.0, land, "{name}: elevation {}", e[0]);
            if land {
                assert_eq!(BIOME_IDS[b], biome, "{name}");
            }
        }
        // the highest ground is in the Himalaya and Tibet, the deepest sea near the Marianas
        assert!(at(32.0, 88.0)[0] > 4000.0, "Tibet {}", at(32.0, 88.0)[0]);
        assert!(at(-15.5, -70.0)[0] > 3000.0, "Altiplano {}", at(-15.5, -70.0)[0]);
        assert!(at(11.3, 142.2)[0] < -7000.0, "Mariana trench {}", at(11.3, 142.2)[0]);
        assert!(at(-80.0, 30.0)[0] > 1500.0, "Antarctic ice {}", at(-80.0, 30.0)[0]);
        assert!(at(-89.9, 0.0)[0] > 2000.0, "South Pole {}", at(-89.9, 0.0)[0]);
    }

    /// Every city stands on land, at a sensible height, by name or key.
    #[test]
    fn cities_on_land() {
        for c in &CITIES {
            let e = at(c.lat, c.lon);
            let (_, land) = cover_at(dir_from_latlon(c.lat, c.lon).as_vec3());
            assert!(land || e[0] > 0.0, "{} is in the water ({} m)", c.name, e[0]);
            assert!(find_city(c.name).map(|x| x.key) == Some(c.key) && find_city(c.key).map(|x| x.key) == Some(c.key), "{}", c.name);
        }
        assert_eq!(find_city("Sao Paulo").map(|c| c.key), Some("sao_paulo"));
        assert_eq!(find_city("tok").map(|c| c.key), Some("tokyo"));
        // Mexico City stands high, London low
        assert!(at(19.4326, -99.1332)[0] > 1800.0 && at(51.5074, -0.1278)[0] < 150.0);
    }

    /// Each biome of the map gets a climate that the "all" table really gives to it.
    #[test]
    fn biome_climates_land_in_their_cells() {
        use crate::biomes::{find, zonal_count, BIOMES, GRID};
        for name in BIOME_IDS.iter().skip(1) {
            let (t, m) = climate_of(name);
            let ix = ((t * GRID as f32) as usize).min(GRID - 1);
            let iy = ((m * GRID as f32) as usize).min(GRID - 1);
            let (ct, cm) = ((ix as f32 + 0.5) / GRID as f32, (iy as f32 + 0.5) / GRID as f32);
            let owner = (0..zonal_count()).min_by(|a, b| {
                let s = |i: usize| ((ct - BIOMES[i].temp.0) / 0.25).powi(2) + ((cm - BIOMES[i].moist.0) / 0.25).powi(2);
                s(*a).total_cmp(&s(*b))
            });
            let expect = match *name {
                "mangrove" | "marsh" => "tropical_rainforest",
                n => n,
            };
            assert_eq!(owner.map(|o| BIOMES[o].name), find(expect).map(|i| BIOMES[i].name), "{name} at ({t}, {m})");
        }
    }
}
