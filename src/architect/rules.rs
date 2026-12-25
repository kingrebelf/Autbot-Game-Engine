//! The rule schema. A `RuleSet` is what one combination of era, region,
//! wealth and settlement kind resolves to: every number the generators and the
//! validator use comes from here, and nothing is hard-coded in them.
//!
//! The JSON in `rules/architect/` is a stack of partial layers (base, era,
//! region, wealth, settlement, then caller overrides). They are deep-merged in
//! that order and the result is deserialised into these types, so a layer only
//! states what it changes. Every field has a default, so a partial file is valid.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Range = [f32; 2];

fn r(a: f32, b: f32) -> Range {
    [a, b]
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RuleSet {
    pub id: String,
    pub label: String,
    pub era: String,
    pub region: String,
    pub wealth: String,
    pub settlement: String,
    /// Calendar years the era covers (negative = BCE).
    pub years: [i32; 2],
    /// The year and the technology level (0 to 10) of this place (`epoch`).
    pub year: i32,
    pub technology: f32,
    /// 0 = nothing follows a code (self-built), 1 = full modern code. Scales how
    /// strictly the interior rules are enforced (the rules themselves are already
    /// relaxed by the era and wealth layers; this is reported for agents).
    pub code_compliance: f32,
    pub notes: Vec<String>,
    pub site: SiteRules,
    pub roads: RoadRules,
    pub layout: LayoutRules,
    pub fortification: FortRules,
    pub services: ServiceRules,
    pub population: PopulationRules,
    /// Housing mix per wealth tier: building type -> weight.
    pub housing: BTreeMap<String, BTreeMap<String, f32>>,
    /// Share of households per wealth tier in this settlement.
    pub wealth_mix: BTreeMap<String, f32>,
    /// What each wealth tier wants from a plot.
    pub tiers: BTreeMap<String, TierRules>,
    /// Ordinary non-residential buildings and how many per population.
    pub civic: Vec<CivicRule>,
    /// Unique landmarks that may appear (cathedral, amphitheatre, stadium, skyscraper...).
    pub landmarks: Vec<Landmark>,
    pub buildings: BTreeMap<String, BuildingType>,
    pub rooms: BTreeMap<String, RoomType>,
    /// What shops deal in (rules/architect/trades.json): each becomes the room kind `shop_<trade>`.
    pub trades: BTreeMap<String, Trade>,
    pub furniture: BTreeMap<String, Furniture>,
    pub interior: InteriorRules,
    pub materials: Materials,
    /// Swap one building type for another (a region's church is a temple or mosque).
    pub substitute: BTreeMap<String, String>,
    /// Workplaces mixed in among the homes (a city district's offices, shops, warehouses). Empty in plain
    /// settlements, where shops and services come from `civic` and `landmarks`.
    pub district: DistrictRules,
    /// How tall the place builds and what its towers look like.
    pub skyline: super::skyline::SkylineRules,
    /// How many jobs a building of each kind offers (for population simulation): floor area per job.
    pub jobs: JobRules,
}

// ------------------------------------------------------------------ districts and jobs

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DistrictRules {
    /// Building type -> weight, placed on plots along the streets beside the homes.
    pub workplaces: BTreeMap<String, f32>,
    /// Share of the plots that go to workplaces (0..0.95).
    pub workplace_share: f32,
    /// What workplaces want from a plot (same scores as the wealth tiers: centre, main_street, water, quiet...).
    pub prefers: BTreeMap<String, f32>,
    /// Wealth tier used for the workplaces' finish and colours ("" = the place's wealth).
    pub tier: String,
    /// Most workplaces in the district (0 = no limit beyond the share of plots).
    pub max_workplaces: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct JobRules {
    /// Gross floor area per job by occupancy group (business, mercantile, factory, storage...).
    pub m2_per_job: BTreeMap<String, f32>,
    /// Fallback by building category when the occupancy has no entry.
    pub category_m2_per_job: BTreeMap<String, f32>,
    /// Building types with a fixed job count (a lighthouse keeper, a park's staff).
    pub fixed: BTreeMap<String, u32>,
    /// Every workplace offers at least this many jobs.
    pub min_jobs: u32,
}

impl Default for JobRules {
    fn default() -> Self {
        let m = |v: &[(&str, f32)]| v.iter().map(|(k, x)| (k.to_string(), *x)).collect();
        JobRules {
            m2_per_job: m(&[("business", 20.0), ("mercantile", 40.0), ("restaurant", 20.0), ("bar", 25.0), ("factory", 60.0), ("storage", 150.0), ("educational", 50.0), ("assembly", 90.0), ("worship", 300.0), ("stadium", 600.0), ("hotel", 70.0), ("dormitory", 120.0)]),
            category_m2_per_job: m(&[("civic", 40.0), ("commercial", 40.0), ("industrial", 80.0), ("transport", 120.0), ("leisure", 150.0), ("religious", 400.0), ("agricultural", 400.0), ("defensive", 120.0)]),
            fixed: BTreeMap::new(),
            min_jobs: 1,
        }
    }
}

impl JobRules {
    /// Jobs in a building: 0 for homes, else floor area over the area per job of its occupancy (or category).
    pub fn estimate(&self, building: &str, category: &str, occupancy: &str, floor_area_m2: f32) -> u32 {
        if let Some(n) = self.fixed.get(building) {
            return *n;
        }
        if category == "residential" {
            return 0;
        }
        let per = self.m2_per_job.get(occupancy).or_else(|| self.category_m2_per_job.get(category)).copied().unwrap_or(100.0).max(1.0);
        ((floor_area_m2 / per).round() as u32).max(self.min_jobs)
    }
}

// ------------------------------------------------------------------ site

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteRules {
    /// Steepest ground a building may stand on without terracing.
    pub max_building_slope_deg: f32,
    /// Steeper ground than this is never built on.
    pub max_terrace_slope_deg: f32,
    /// Ideal distance from fresh water [near, far] in metres.
    pub water_distance: Range,
    pub water_weight: f32,
    /// Lowest floor must sit this far above the water level (flood freeboard).
    pub flood_freeboard_m: f32,
    /// Buildings may stand on stilts over flood-prone ground (lake/river villages).
    pub stilts_allowed: bool,
    /// Preference for high ground (defence, views): 0 none, 1 strong.
    pub high_ground_weight: f32,
    pub flat_weight: f32,
    /// How far around a requested centre to look for a better site.
    pub search_radius_m: f32,
}

impl Default for SiteRules {
    fn default() -> Self {
        SiteRules { max_building_slope_deg: 12.0, max_terrace_slope_deg: 25.0, water_distance: r(50.0, 800.0), water_weight: 0.6, flood_freeboard_m: 1.5, stilts_allowed: false, high_ground_weight: 0.2, flat_weight: 1.0, search_radius_m: 1500.0 }
    }
}

// ------------------------------------------------------------------ roads

/// How a road picks its line across the land. These are the knobs that make a
/// Roman road, an English lane, an alpine pass and an interstate look different.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Alignment {
    pub label: String,
    /// Cost per metre of length (always 1; kept for clarity).
    pub length_cost: f32,
    /// Extra cost per metre per percent of natural grade above `comfort_grade_pct`.
    pub grade_cost: f32,
    pub comfort_grade_pct: f32,
    /// Cost per degree of heading change at a node: high = straight roads.
    pub turn_cost: f32,
    /// Cost per metre of earthwork (cut or fill) needed to hold max grade: low = carve through hills.
    pub earthwork_cost: f32,
    /// Deepest cut or highest fill allowed before a tunnel or bridge is needed.
    pub max_cut_m: f32,
    pub max_fill_m: f32,
    /// Cost per metre over water. Bridges (or fords, if not allowed) otherwise.
    pub water_cost: f32,
    pub bridges: bool,
    pub tunnels: bool,
    pub tunnel_cost: f32,
    /// 0..1: low-frequency noise added to the cost field, so lanes wander.
    pub wander: f32,
    /// Wavelength of that wander in metres.
    pub wander_scale_m: f32,
    /// Hairpin bends allowed (mountain roads climb in switchbacks).
    pub switchbacks: bool,
    /// Radius of a hairpin bend, which may be below the design radius.
    pub hairpin_radius_m: f32,
    /// Keep the road straight between widely spaced control points (Roman roads, section-line roads).
    pub straight_segments: bool,
    /// Snap headings to a grid (degrees from north), 0 = free.
    pub snap_heading_deg: f32,
}

impl Default for Alignment {
    fn default() -> Self {
        Alignment { label: String::new(), length_cost: 1.0, grade_cost: 0.3, comfort_grade_pct: 4.0, turn_cost: 0.02, earthwork_cost: 0.4, max_cut_m: 6.0, max_fill_m: 6.0, water_cost: 40.0, bridges: true, tunnels: false, tunnel_cost: 60.0, wander: 0.1, wander_scale_m: 300.0, switchbacks: true, hairpin_radius_m: 12.0, straight_segments: false, snap_heading_deg: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadClass {
    pub label: String,
    pub lanes: u32,
    pub lane_width_m: f32,
    pub shoulder_m: f32,
    pub sidewalk_m: f32,
    /// Total width when there are no lanes (paths, medieval streets).
    pub width_m: f32,
    pub design_speed_kmh: f32,
    pub max_grade_pct: f32,
    pub surface: String,
    /// Name of an entry in `RoadRules::alignments`.
    pub alignment: String,
    /// Building frontage along this class: true = plots face it.
    pub frontage: bool,
    pub color: [f32; 3],
}

impl Default for RoadClass {
    fn default() -> Self {
        RoadClass { label: String::new(), lanes: 2, lane_width_m: 3.0, shoulder_m: 0.5, sidewalk_m: 0.0, width_m: 0.0, design_speed_kmh: 40.0, max_grade_pct: 10.0, surface: "gravel".into(), alignment: "contour".into(), frontage: true, color: [0.45, 0.42, 0.38] }
    }
}

impl RoadClass {
    pub fn total_width(&self) -> f32 {
        if self.lanes == 0 || self.width_m > 0.0 { self.width_m.max(0.8) } else { self.lanes as f32 * self.lane_width_m + 2.0 * (self.shoulder_m + self.sidewalk_m) }
    }
    /// Minimum horizontal radius from the design speed: R = V^2 / (127 (e + f)),
    /// with e = 6 % superelevation and AASHTO-like side friction.
    pub fn min_radius_m(&self) -> f32 {
        let v = self.design_speed_kmh.max(5.0);
        let f = (0.19 - v / 1600.0).clamp(0.08, 0.32) + if v < 30.0 { 0.06 } else { 0.0 };
        v * v / (127.0 * (0.06 + f))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadRules {
    /// organic | grid | radial | linear | cul_de_sac | cluster | none
    pub pattern: String,
    pub classes: BTreeMap<String, RoadClass>,
    pub alignments: BTreeMap<String, Alignment>,
    /// Class of the main roads: through the centre, and the roads that leave the settlement.
    pub arterial_class: String,
    /// Class of the roads that leave a grid town from its edge (country roads); empty = `arterial_class`.
    pub exit_class: String,
    pub street_class: String,
    pub lane_class: String,
    pub path_class: String,
    /// Number of roads leaving the settlement [min, max].
    pub exits: [u32; 2],
    /// Grid street spacing [along, across] in metres (block size plus street).
    pub grid_spacing_m: Range,
    /// grid orientation: north | river | contour | random
    pub grid_orientation: String,
    /// Distance between side streets along a main street (organic/linear).
    pub branch_spacing_m: Range,
    /// Length of side streets [min, max].
    pub branch_length_m: Range,
    /// Rings for radial plans (fraction of radius).
    pub rings: Vec<f32>,
    /// Grid cell size used by the router, metres.
    pub router_cell_m: f32,
}

impl Default for RoadRules {
    fn default() -> Self {
        RoadRules {
            pattern: "organic".into(),
            classes: BTreeMap::new(),
            alignments: BTreeMap::new(),
            arterial_class: "main".into(),
            exit_class: String::new(),
            street_class: "street".into(),
            lane_class: "lane".into(),
            path_class: "path".into(),
            exits: [2, 4],
            grid_spacing_m: r(90.0, 90.0),
            grid_orientation: "north".into(),
            branch_spacing_m: r(50.0, 110.0),
            branch_length_m: r(60.0, 220.0),
            rings: vec![],
            router_cell_m: 8.0,
        }
    }
}

// ------------------------------------------------------------------ layout

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutRules {
    pub frontage_m: Range,
    pub depth_m: Range,
    pub setback_front_m: Range,
    pub setback_side_m: f32,
    pub setback_rear_m: f32,
    /// Largest share of a plot a building may cover.
    pub max_coverage: f32,
    /// Smallest gap between two buildings that are not a terrace (fire spacing).
    pub min_building_gap_m: f32,
    /// Buildings share side walls (terraces, row houses, medieval street fronts).
    pub party_walls: bool,
    /// Central open space: market_square | forum | plaza | green | compound_yard | none
    pub centre: String,
    pub centre_size_m: Range,
    /// Building orientation: road | south | courtyard | random
    pub orientation: String,
    /// Clusters (compounds) for the cluster pattern: buildings per cluster.
    pub cluster_size: [u32; 2],
    pub cluster_radius_m: f32,
    /// Plot frontage multiplier on main streets (shops crowd the high street).
    pub main_street_frontage_scale: f32,
    /// Share of main-street plots used by shops or workshops.
    pub main_street_commercial: f32,
    /// Fill the land between streets with plots off narrow alleys, not only along street
    /// frontage (informal settlements, crowded old quarters). Alley width in metres; 0 = off.
    pub alley_m: f32,
}

impl Default for LayoutRules {
    fn default() -> Self {
        LayoutRules { frontage_m: r(8.0, 14.0), depth_m: r(20.0, 40.0), setback_front_m: r(2.0, 5.0), setback_side_m: 1.5, setback_rear_m: 3.0, max_coverage: 0.5, min_building_gap_m: 3.0, party_walls: false, centre: "green".into(), centre_size_m: r(30.0, 50.0), orientation: "road".into(), cluster_size: [3, 7], cluster_radius_m: 14.0, main_street_frontage_scale: 1.0, main_street_commercial: 0.3, alley_m: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FortRules {
    /// none | palisade | ditch_bank | stone_wall | bastion | fence
    pub kind: String,
    /// Settlements of at least this population are walled.
    pub min_population: u32,
    pub wall_height_m: f32,
    pub wall_thickness_m: f32,
    pub tower_spacing_m: f32,
    pub moat: bool,
    /// Clear ground kept outside the wall (no buildings).
    pub clear_zone_m: f32,
    /// Fraction of the settlement radius the wall encloses.
    pub radius_fraction: f32,
    pub bastions: u32,
}

impl Default for FortRules {
    fn default() -> Self {
        FortRules { kind: "none".into(), min_population: 0, wall_height_m: 0.0, wall_thickness_m: 0.0, tower_spacing_m: 50.0, moat: false, clear_zone_m: 0.0, radius_fraction: 0.8, bastions: 0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceRules {
    /// Water: wells | river | aqueduct | piped | standpipe
    pub water: String,
    /// Every dwelling must be within this walk of a water point (0 = piped).
    pub water_walk_m: f32,
    pub people_per_water_point: f32,
    /// Sanitation: none | pit | privy | latrine | sewer
    pub sanitation: String,
    /// Farmland per person in hectares, placed outside the built area (0 = none).
    pub farmland_ha_per_person: f32,
    /// Farmland pattern: strips | open_field | terraces | paddies | grid | gardens
    pub farmland: String,
    pub cemetery: bool,
    /// Street lighting spacing in metres (0 = none).
    pub street_light_spacing_m: f32,
    /// Bus stops along main streets at this spacing (0 = none).
    pub bus_stop_spacing_m: f32,
    /// Fire hydrants along streets at this spacing (0 = none).
    pub hydrant_spacing_m: f32,
    /// Underground or metro stations from this population (0 = never), spaced this far apart.
    pub metro_min_population: u32,
    pub metro_station_spacing_m: f32,
    /// Runway length for the settlement's airfield or airport (0 = none); see the airport landmarks.
    pub runway_m: f32,
    /// Largest runway gradient allowed (FAA AC 150/5300-13: about 1 to 2 %).
    pub runway_max_grade_pct: f32,
    /// Car parking spaces per dwelling (drives parking lots at shops and offices).
    pub parking_per_dwelling: f32,
}

impl Default for ServiceRules {
    fn default() -> Self {
        ServiceRules { water: "wells".into(), water_walk_m: 150.0, people_per_water_point: 150.0, sanitation: "privy".into(), farmland_ha_per_person: 0.0, farmland: "strips".into(), cemetery: true, street_light_spacing_m: 0.0, bus_stop_spacing_m: 0.0, hydrant_spacing_m: 0.0, metro_min_population: 0, metro_station_spacing_m: 900.0, runway_m: 0.0, runway_max_grade_pct: 1.5, parking_per_dwelling: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PopulationRules {
    pub default: u32,
    pub range: [u32; 2],
    pub household_size: f32,
    /// Built-area density in people per hectare (drives the settlement radius).
    pub density_per_ha: f32,
}

impl Default for PopulationRules {
    fn default() -> Self {
        PopulationRules { default: 500, range: [20, 20000], household_size: 4.5, density_per_ha: 60.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TierRules {
    pub label: String,
    /// Plot size multiplier.
    pub plot_scale: f32,
    /// Floor area multiplier for the house programme.
    pub house_scale: f32,
    pub extra_bedrooms: i32,
    /// Bathrooms per bedroom (rounded up, at least the building's minimum).
    pub bathrooms_per_bedroom: f32,
    pub extra_floors: i32,
    /// Plot preferences, each roughly -1..1: near water, flood-prone ground,
    /// near the centre, high ground/views, on a main street, quiet back streets.
    pub prefers: BTreeMap<String, f32>,
    /// Self-built: smaller doors and steeper stairs allowed, fewer fixtures.
    pub informal: bool,
    pub finish: String,
    pub palette: Vec<[f32; 3]>,
}

impl Default for TierRules {
    fn default() -> Self {
        TierRules { label: String::new(), plot_scale: 1.0, house_scale: 1.0, extra_bedrooms: 0, bathrooms_per_bedroom: 0.0, extra_floors: 0, prefers: BTreeMap::new(), informal: false, finish: "plain".into(), palette: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CivicRule {
    pub building: String,
    /// At least this many people before the first one appears.
    pub min_population: u32,
    /// One more per this many people (0 = only one).
    pub per_population: u32,
    pub max: u32,
    /// centre | main_street | edge | outside_wall | waterfront | high_ground | any
    pub placement: String,
}

impl Default for CivicRule {
    fn default() -> Self {
        CivicRule { building: String::new(), min_population: 0, per_population: 0, max: 1, placement: "any".into() }
    }
}

/// A one-off or rare building that gives a place character.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Landmark {
    pub building: String,
    pub min_population: u32,
    /// Probability that a settlement big enough has it.
    pub chance: f32,
    pub max: u32,
    pub placement: String,
    /// Only for these wealth levels of the settlement (empty = all).
    pub wealth: Vec<String>,
}

impl Default for Landmark {
    fn default() -> Self {
        Landmark { building: String::new(), min_population: 0, chance: 0.5, max: 1, placement: "centre".into(), wealth: vec![] }
    }
}

// ------------------------------------------------------------------ buildings

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramItem {
    pub room: String,
    /// Base count.
    pub count: f32,
    /// One more per this many occupants.
    pub per_occupants: f32,
    /// This many per bedroom (bathrooms, wardrobes).
    pub per_bedroom: f32,
    pub max: u32,
    /// Dropped first when space runs out.
    pub optional: bool,
    /// ground | upper | any | every (one on every floor)
    pub floor: String,
    /// Area multiplier on the room's target area (a big hall in a palace).
    pub scale: f32,
}

impl Default for ProgramItem {
    fn default() -> Self {
        ProgramItem { room: String::new(), count: 1.0, per_occupants: 0.0, per_bedroom: 0.0, max: 999, optional: false, floor: "any".into(), scale: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildingType {
    pub label: String,
    /// residential | civic | religious | commercial | industrial | agricultural | defensive | leisure | transport
    pub category: String,
    pub description: String,
    pub floors: [u32; 2],
    pub floor_height_m: f32,
    /// Plan: corridor | hall | courtyard | single | open | tower
    pub plan: String,
    /// Shape drawn in the world: box | round | cross | tower | dome | bowl | tiered | spire | twisted | stepped
    pub form: String,
    /// rect | round (the floor plan of a round building uses the inscribed square)
    pub footprint: String,
    /// Footprint area range in m2 when the programme does not set it.
    pub area_m2: Range,
    /// Width/depth ratio range.
    pub aspect: Range,
    /// Occupant load: m2 of floor per person (0 = residential, uses bedrooms).
    pub m2_per_occupant: f32,
    pub bedrooms: [u32; 2],
    /// Plumbing occupancy group for fixture counts: residential | business |
    /// assembly | restaurant | worship | educational | mercantile | factory | stadium | hotel | none
    pub occupancy: String,
    pub program: Vec<ProgramItem>,
    pub roof: String,
    pub wall_material: String,
    pub color: [f32; 3],
    pub roof_color: [f32; 3],
    /// Built across several plots (needs a bigger lot).
    pub plot_scale: f32,
    /// For landmarks: extra parameters for the procedural form (height range, twist, taper, setbacks).
    pub form_params: BTreeMap<String, f32>,
    /// Needs an open area of this radius around it (stadium car parks, castle bailey).
    pub open_ground_m: f32,
}

impl Default for BuildingType {
    fn default() -> Self {
        BuildingType {
            label: String::new(),
            category: "residential".into(),
            description: String::new(),
            floors: [1, 1],
            floor_height_m: 2.8,
            plan: "corridor".into(),
            form: "box".into(),
            footprint: "rect".into(),
            area_m2: r(40.0, 120.0),
            aspect: r(0.6, 1.0),
            m2_per_occupant: 0.0,
            bedrooms: [1, 3],
            occupancy: "residential".into(),
            program: vec![],
            roof: "gable".into(),
            wall_material: "timber".into(),
            color: [0.75, 0.7, 0.62],
            roof_color: [0.45, 0.25, 0.18],
            plot_scale: 1.0,
            form_params: BTreeMap::new(),
            open_ground_m: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FurnItem {
    pub item: String,
    pub count: f32,
    /// One more per this many m2 of room.
    pub per_m2: f32,
    pub max: u32,
    pub required: bool,
    /// Instead of `item`: one of these, picked by the building's seed.
    pub any: Vec<String>,
    /// How often a room has it at all (1 = always).
    pub chance: f32,
    /// First and last era it is found in ("" = no limit).
    pub from: String,
    pub to: String,
}

impl Default for FurnItem {
    fn default() -> Self {
        FurnItem { item: String::new(), count: 1.0, per_m2: 0.0, max: 99, required: false, any: vec![], chance: 1.0, from: String::new(), to: String::new() }
    }
}

/// A trade a shop can carry on.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Trade {
    pub label: String,
    /// First and last era it exists in ("" = no limit).
    pub from: String,
    pub to: String,
    /// How common it is against the others.
    pub weight: f32,
    /// More or less of it per wealth tier (1 when not listed).
    pub tiers: BTreeMap<String, f32>,
    /// More or less of it per region.
    pub regions: BTreeMap<String, f32>,
    /// tiles | boards | stone: what its floor is laid with.
    pub floor: String,
    pub furniture: Vec<FurnItem>,
}

impl Default for Trade {
    fn default() -> Self {
        Trade { label: String::new(), from: String::new(), to: String::new(), weight: 1.0, tiers: BTreeMap::new(), regions: BTreeMap::new(), floor: String::new(), furniture: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RoomType {
    pub label: String,
    pub min_area_m2: f32,
    pub target_area_m2: f32,
    /// Shortest side.
    pub min_width_m: f32,
    pub min_ceiling_m: f32,
    /// Maintained illuminance target in lux (EN 12464 / IES style).
    pub lux: f32,
    /// Needs a window to the outside.
    pub daylight: bool,
    /// Glazing area as a share of floor area.
    pub window_ratio: f32,
    /// Bathrooms, kitchens: plumbing; they prefer to stack.
    pub wet: bool,
    /// public | private | service | circulation
    pub privacy: String,
    /// Door kind used to enter it.
    pub door: String,
    /// Open to the corridor without a door (open-plan living, lobbies).
    pub open: bool,
    pub furniture: Vec<FurnItem>,
    /// A wheelchair turning circle must fit (accessible washrooms).
    pub turning_circle: bool,
    /// This slot is a whole dwelling or suite: its inside is planned with that
    /// building type's programme (apartments in a block, rooms in a hotel).
    pub unit: String,
    /// Open to the sky (courtyards): no ceiling lights, no roof.
    pub outdoor: bool,
    pub color: [f32; 3],
}

impl Default for RoomType {
    fn default() -> Self {
        RoomType { label: String::new(), min_area_m2: 6.0, target_area_m2: 12.0, min_width_m: 2.4, min_ceiling_m: 2.3, lux: 150.0, daylight: true, window_ratio: 0.1, wet: false, privacy: "private".into(), door: "interior".into(), open: false, furniture: vec![], turning_circle: false, unit: String::new(), outdoor: false, color: [0.85, 0.83, 0.78] }
    }
}

/// Furniture, fixtures, decor and lights. Sizes in metres; clearances are the
/// free floor a person needs to use it (Neufert, NKBA, ADA, IRC figures).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Furniture {
    pub label: String,
    /// furniture | fixture | appliance | decor | light | hearth
    pub kind: String,
    /// width (along the wall), depth (out from the wall), height
    pub size: [f32; 3],
    /// Free floor needed [front, back, left, right]. Front is where you stand to use it.
    pub clear: [f32; 4],
    /// Must stand against a wall (beds head-on, wardrobes, WCs).
    pub wall: bool,
    /// Wall-mounted at this height (pictures, mirrors, sconces); takes no floor.
    pub mount_height_m: f32,
    /// Light output in lumens (lights, hearths).
    pub lumens: f32,
    pub color: [f32; 3],
    /// Optional parts for drawing: [x along width, z out from the wall, width, depth, height].
    pub parts: Vec<[f32; 5]>,
}

impl Default for Furniture {
    fn default() -> Self {
        Furniture { label: String::new(), kind: "furniture".into(), size: [1.0, 0.6, 0.8], clear: [0.75, 0.0, 0.0, 0.0], wall: true, mount_height_m: 0.0, lumens: 0.0, color: [0.55, 0.4, 0.28], parts: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DoorKind {
    /// Clear opening width in metres.
    pub width_m: f32,
    pub height_m: f32,
    /// Free wall beside the latch side (pull-side manoeuvring room).
    pub latch_clear_m: f32,
}

impl Default for DoorKind {
    fn default() -> Self {
        DoorKind { width_m: 0.8, height_m: 2.0, latch_clear_m: 0.1 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct StairRules {
    pub max_riser_m: f32,
    pub min_tread_m: f32,
    /// Comfort rule 2R + T within this range (Blondel).
    pub stride_m: Range,
    pub min_width_m: f32,
    pub min_headroom_m: f32,
    /// Highest rise of one flight before a landing is needed.
    pub max_flight_rise_m: f32,
    /// Landings at least as deep as the stair is wide, and not less than this.
    pub min_landing_m: f32,
    /// Handrail needed from this many risers.
    pub handrail_min_risers: u32,
    pub handrail_height: Range,
    /// Handrails on both sides when the stair is at least this wide.
    pub both_sides_width_m: f32,
    /// A guard is needed where the floor drops more than this.
    pub guard_drop_m: f32,
    pub guard_height_m: f32,
    /// Largest gap between balusters.
    pub baluster_gap_m: f32,
    /// ladder | straight | u
    pub kind: String,
    pub slab_m: f32,
}

impl Default for StairRules {
    fn default() -> Self {
        StairRules { max_riser_m: 0.196, min_tread_m: 0.254, stride_m: r(0.58, 0.66), min_width_m: 0.914, min_headroom_m: 2.032, max_flight_rise_m: 3.66, min_landing_m: 0.914, handrail_min_risers: 4, handrail_height: r(0.864, 0.965), both_sides_width_m: 1.12, guard_drop_m: 0.762, guard_height_m: 0.914, baluster_gap_m: 0.1, kind: "u".into(), slab_m: 0.3 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LightSource {
    pub item: String,
    /// Utilisation x maintenance factor: how much of the lamp's output reaches the work plane.
    pub efficiency: f32,
}

impl Default for LightSource {
    fn default() -> Self {
        LightSource { item: "led_ceiling".into(), efficiency: 0.4 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct InteriorRules {
    pub doors: BTreeMap<String, DoorKind>,
    pub corridor_width_m: f32,
    pub public_corridor_width_m: f32,
    /// Main walking route through a room (to doors and between them).
    pub main_path_m: f32,
    /// Route to reach a piece of furniture.
    pub access_path_m: f32,
    pub stairs: StairRules,
    pub light: LightSource,
    /// Lux targets are multiplied by this (pre-industrial rooms were lit far less).
    pub lux_factor: f32,
    /// No room needs more than this many light fixtures (a sanity cap for candles).
    pub max_lights_per_room: u32,
    pub ceiling_height_m: f32,
    pub exterior_wall_m: f32,
    pub interior_wall_m: f32,
    pub window_sill_m: f32,
    pub window_head_m: f32,
    /// Accessible design: turning circles, wide doors, lifts in public buildings.
    pub accessible: bool,
    pub turning_circle_m: f32,
    /// Public buildings with more floors than this get a lift.
    pub lift_above_floors: u32,
    /// Floors over this occupant load need a second stair.
    pub second_stair_occupants: u32,
    /// Longest walk from any room door to a stair or exit.
    pub max_travel_m: f32,
    /// Light switch height (0 = no switches; pre-electric).
    pub switch_height_m: f32,
    /// Separate washrooms by sex above this many WCs.
    pub separate_washrooms_from_wc: u32,
}

impl Default for InteriorRules {
    fn default() -> Self {
        InteriorRules {
            doors: BTreeMap::new(),
            corridor_width_m: 0.914,
            public_corridor_width_m: 1.83,
            main_path_m: 0.9,
            access_path_m: 0.6,
            stairs: StairRules::default(),
            light: LightSource::default(),
            lux_factor: 1.0,
            max_lights_per_room: 24,
            ceiling_height_m: 2.4,
            exterior_wall_m: 0.3,
            interior_wall_m: 0.12,
            window_sill_m: 0.9,
            window_head_m: 2.1,
            accessible: true,
            turning_circle_m: 1.525,
            lift_above_floors: 1,
            second_stair_occupants: 49,
            max_travel_m: 60.0,
            switch_height_m: 1.2,
            separate_washrooms_from_wc: 2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Materials {
    pub walls: Vec<String>,
    pub roofs: Vec<String>,
    pub roads: String,
    pub wall_colors: Vec<[f32; 3]>,
    pub roof_colors: Vec<[f32; 3]>,
    /// Roof form for ordinary houses: gable | hip | flat | thatch | cone | pagoda | dome | shed
    pub roof: String,
}

/// Plumbing fixture ratios (IBC Table 2902.1 style): WCs per occupants, in bands.
pub fn fixture_ratio(occupancy: &str) -> (f32, f32) {
    // (people per WC, people per lavatory), for each sex combined approximately.
    match occupancy {
        "business" => (25.0, 40.0),
        "assembly" => (90.0, 200.0),
        "restaurant" => (75.0, 200.0),
        "bar" => (40.0, 75.0),
        "worship" => (100.0, 200.0),
        "educational" => (50.0, 50.0),
        "mercantile" => (500.0, 750.0),
        "factory" | "storage" => (100.0, 100.0),
        "stadium" => (60.0, 175.0),
        "dormitory" => (10.0, 8.0),
        _ => (0.0, 0.0),
    }
}
