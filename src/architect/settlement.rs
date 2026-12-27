//! Settlements: where a place sits, its roads, plots, buildings, walls, wells,
//! fields and street furniture, all from one RuleSet.
//!
//! Order of work (each step reads the rules, never constants):
//! 1. size from population and density; optionally move to a better site;
//! 2. the central space; 3. roads by pattern (exits are routed over the land);
//! 4. walls and gates; 5. civic buildings and landmarks, each placed where its
//! rule says (centre, main street, waterfront, high ground, edge, outside);
//! 6. plots along streets; 7. households by wealth tier, richest first, each
//! tier taking the plots it prefers; 8. houses on plots; 9. water points,
//! lights, stops, hydrants, fields; 10. validate and drop anything that fails.

use super::geom::{self, r2, Obb, Rng};
use super::grade;
use super::roads::{CostField, Road, Router};
use super::rules::{BuildingType, RuleSet};
use super::terrain::{Ground, HeightCache};
use super::validate;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Square {
    pub kind: String,
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub angle_deg: f32,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub obb: Obb,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Plot {
    pub id: usize,
    pub road: usize,
    pub side: i32,
    pub seq: usize,
    pub main_street: bool,
    pub tier: String,
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub angle_deg: f32,
    pub used: bool,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub obb: Obb,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub score: BTreeMap<String, f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    pub id: usize,
    pub building: String,
    /// What is written on its front ("" = nothing; shops make up their own signs).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The year it is set in (the typeface of its sign).
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub year: i32,
    /// Colour of the letters.
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub sign_rgb: [f32; 3],
    /// What the shop in it deals in (trades.json), "" for a building without one.
    pub trade: String,
    pub label: String,
    pub category: String,
    pub form: String,
    pub roof: String,
    pub tier: String,
    pub landmark: bool,
    pub plot: Option<usize>,
    /// Footprint centre [x, z], size [width, depth], heading (front faces the street).
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub angle_deg: f32,
    pub floors: u32,
    pub floor_height_m: f32,
    pub height_m: f32,
    /// Ground floor level and the ground range under the footprint.
    pub floor_y: f32,
    pub ground_min: f32,
    pub ground_max: f32,
    /// Level the ground is cut and filled to under and round the building (None: it stands on the land as it is).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad: Option<f32>,
    /// Heights of the land just outside the walls of a block or shop, side by side (0 = the front, as in `turned`), one
    /// for every few metres: it is only cut where it lies higher than the pad, and else runs on up to the walls.
    #[serde(default, skip_serializing_if = "crate::architect::brief")]
    pub land: [Vec<f32>; 4],
    pub door: [f32; 2],
    pub households: u32,
    pub occupants: u32,
    pub color: [f32; 3],
    pub roof_color: [f32; 3],
    pub party_wall: bool,
    pub stilts: bool,
    pub form_params: BTreeMap<String, f32>,
    pub seed: u64,
    /// What the walls and roof are made of (rules: the building's wall_material, else the era/region's).
    pub wall_material: String,
    pub roof_material: String,
    pub era: String,
    pub region: String,
    /// The city district this building belongs to ("" in a plain settlement).
    pub district: String,
    /// Workplace capacity: jobs the building offers (0 for homes). Estimated from its occupancy and floor area
    /// with the rules' `jobs` table.
    pub jobs: u32,
    /// The ground that goes with it: its plot, or the plots it was joined from. None for a building set on open ground.
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub lot: Option<Obb>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub obb: Obb,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Feature {
    pub kind: String,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub size: [f32; 3],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Wall {
    pub kind: String,
    pub points: Vec<[f32; 2]>,
    pub height_m: f32,
    pub thickness_m: f32,
    pub gates: Vec<[f32; 2]>,
    pub towers: Vec<[f32; 2]>,
    pub moat: bool,
    pub clear_zone_m: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    pub kind: String,
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub angle_deg: f32,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub obb: Obb,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SettlementPlan {
    /// The town's name, on the signs of its public buildings.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub town: String,
    /// How the land is shaped before anything else is built (`grade`).
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub discs: Vec<super::grade::Disc>,
    pub rules: String,
    pub label: String,
    pub year: i32,
    pub seed: u64,
    pub centre: [f32; 2],
    pub radius_m: f32,
    pub population: u32,
    pub households: u32,
    pub housed_households: u32,
    pub pattern: String,
    pub squares: Vec<Square>,
    pub roads: Vec<Road>,
    pub walls: Vec<Wall>,
    pub plots: Vec<Plot>,
    pub buildings: Vec<Site>,
    pub features: Vec<Feature>,
    pub fields: Vec<Field>,
    pub notes: Vec<String>,
    pub stats: Value,
    // ports, airports and industrial zones (`sites`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<super::sites::Pad>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paving: Vec<super::sites::Paving>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<super::sites::Mark>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dots: Vec<super::sites::Dot>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fences: Vec<super::sites::FenceRun>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<super::sites::Object>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facility: Option<super::sites::Facility>,
}

impl SettlementPlan {
    /// The year it stands in; plans that name only an era give a year of that era.
    pub fn year_or_era(&self) -> i32 {
        if self.year != 0 {
            return self.year;
        }
        let era = self.buildings.first().map(|b| b.era.as_str()).or_else(|| self.stats.get("era").and_then(|v| v.as_str()));
        super::epoch::year_in(era.unwrap_or("modern"))
    }

    /// A plan with nothing in it.
    pub fn empty() -> SettlementPlan {
        SettlementPlan {
            town: String::new(), discs: vec![], rules: String::new(), label: String::new(), year: 0, seed: 0, centre: [0.0; 2], radius_m: 0.0, population: 0, households: 0, housed_households: 0,
            pattern: String::new(), squares: vec![], roads: vec![], walls: vec![], plots: vec![], buildings: vec![], features: vec![], fields: vec![], notes: vec![],
            stats: Value::Null, pads: vec![], paving: vec![], marks: vec![], dots: vec![], fences: vec![], objects: vec![], facility: None,
        }
    }

    /// The land as this plan shapes it: its grading, then its level pads.
    pub fn ground<'a>(&'a self, land: &'a dyn Ground) -> super::sites::Shaped<'a> {
        super::sites::Shaped::new(land, &self.discs, &self.pads)
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub centre: Vec2,
    pub population: Option<u32>,
    pub seed: u64,
    pub find_site: bool,
    pub max_buildings: usize,
    /// Leave out fields and street furniture (faster, fewer entities).
    pub essentials_only: bool,
    /// The land is as the streets need it already (a city grades all of its districts at once).
    pub graded: bool,
    /// District name written on every building (city districts; "" for a plain settlement).
    pub district: String,
    /// Ground that belongs to somebody else (the other districts of a city, older towns): discs nothing is built in.
    pub taken: Vec<(Vec2, f32)>,
}

/// How far from the water a building that needs it may stand, in metres.
const WATERSIDE_M: f32 = 90.0;

impl Default for Options {
    fn default() -> Self {
        Options { centre: Vec2::ZERO, population: None, seed: 1, find_site: false, max_buildings: 1500, essentials_only: false, graded: false, district: String::new(), taken: vec![] }
    }
}

pub fn obb_from(c: Vec2, w: f32, d: f32, angle: f32) -> Obb {
    Obb { c, half: Vec2::new(w * 0.5, d * 0.5), angle }
}

pub(super) fn deg(a: f32) -> f32 {
    r2(a.to_degrees())
}

/// Height samples over a footprint: (min, max, any water).
pub fn footprint_ground(g: &dyn Ground, o: &Obb) -> (f32, f32, bool) {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    let mut wet = false;
    let wl = g.water_level();
    for i in 0..=2 {
        for j in 0..=2 {
            let l = Vec2::new((i as f32 - 1.0) * o.half.x, (j as f32 - 1.0) * o.half.y);
            let p = o.to_world(l);
            let h = g.height(p.x, p.y);
            lo = lo.min(h);
            hi = hi.max(h);
            wet |= h < wl;
        }
    }
    (lo, hi, wet)
}

/// Whether the ground falls off steeply somewhere under a lawn that is to lie on it as it is.
pub(super) fn over_a_cliff(height: impl Fn(Vec2) -> f32, o: &Obb) -> bool {
    const STEP_M: f32 = 6.0;
    let n = (o.half * 2.0 / STEP_M).ceil().max(Vec2::ONE);
    let at = |i: f32, j: f32| height(o.to_world((Vec2::new(i, j) / n * 2.0 - 1.0) * o.half));
    let steep = |i: f32, j: f32| {
        let h = at(i, j);
        i < n.x && (at(i + 1.0, j) - h).abs() > STEP_M || j < n.y && (at(i, j + 1.0) - h).abs() > STEP_M
    };
    (0..=n.x as i32).any(|i| (0..=n.y as i32).any(|j| steep(i as f32, j as f32)))
}

/// How much the ground may vary under a footprint before it is unbuildable.
pub fn allowed_relief(rs: &RuleSet, w: f32, d: f32) -> f32 {
    let small = rs.site.max_building_slope_deg.to_radians().tan() * w.min(d);
    let terrace = rs.site.max_terrace_slope_deg.to_radians().tan() * w.min(d).min(12.0);
    small.max(terrace).max(0.8)
}

pub(super) struct Gen<'a> {
    pub(super) g: &'a dyn Ground,
    pub(super) rs: &'a RuleSet,
    pub(super) rng: Rng,
    pub(super) plan: SettlementPlan,
    wall_poly: Vec<Vec2>,
    /// Ground spoken for by what stands round a public building (tanks, a prison's yard).
    grounds: Vec<Obb>,
    /// Ground that belongs to somebody else.
    taken: &'a [(Vec2, f32)],
    water_dist: Option<(Vec2, f32, usize, Vec<f32>)>,
}

/// Can a wall of this material have this colour? Brick is red, stone and plaster are not, bare timber is not white,
/// and the clay, lime and ochre of old walls are never blue or green.
pub(crate) fn colour_suits(material: &str, c: [f32; 3]) -> bool {
    let brick_red = c[0] > c[1] * 1.4 && c[0] > c[2] * 1.4 && c[0] < 0.79;
    let cool = c[1] > c[0] * 1.03 || c[2] > c[0] * 1.03;
    match material {
        "brick" => brick_red,
        "grey_brick" => c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]) < 0.1,
        "timber" | "log" => !brick_red && c[0] < 0.7,
        "timber_frame" | "wattle_daub" | "rubble" | "cob" | "adobe" => !brick_red && !cool,
        _ => !brick_red,
    }
}

/// Households to a building, over the whole mix of homes and workplaces.
fn households_to_a_building(rs: &RuleSet) -> f32 {
    let mean_hh = {
        let mut s = 0.0;
        let mut n = 0.0;
        for (t, w) in &rs.wealth_mix {
            if let Some(m) = rs.housing.get(t) {
                let tot: f32 = m.values().sum();
                // a rich home spreads over several plots
                let take = rs.tiers.get(t).map(|tr| tr.plot_scale.round().max(1.0)).unwrap_or(1.0);
                for (b, bw) in m {
                    let units = rs.buildings.get(b).map(|bt| households_per(bt)).unwrap_or(1) as f32;
                    let joined = rs.buildings.get(b).map(|bt| plots_for(rs, bt) as f32).unwrap_or(1.0);
                    s += w * bw / tot.max(1e-6) * units;
                    n += w * bw / tot.max(1e-6) * take.max(joined);
                }
            }
        }
        if n > 0.0 { (s / n).max(1.0) } else { 1.0 }
    };
    // a district with workplaces needs plots for them too: count them as plots that house nobody
    let wshare = if rs.district.workplaces.is_empty() { 0.0 } else { rs.district.workplace_share.clamp(0.0, 0.95) };
    mean_hh * (1.0 - wshare)
}

/// How far a place of `pop` people reaches when at most `max_buildings` are planned (the rest of it is left out).
pub(super) fn core_radius(rs: &RuleSet, pop: u32, max_buildings: usize) -> f32 {
    let mut fitted = rs.clone();
    super::skyline::settle(&mut fitted, pop);
    let homes = pop as f32 / rs.population.household_size.max(1.0);
    let part = (max_buildings as f32 * households_to_a_building(&fitted) / homes.max(1.0)).min(1.0);
    let mut r2 = pop as f32 * part / rs.population.density_per_ha.max(1.0) * 10_000.0 / std::f32::consts::PI;
    if !rs.district.workplaces.is_empty() {
        r2 /= 1.0 - rs.district.workplace_share.clamp(0.0, 0.95);
    }
    r2.sqrt()
}

pub fn generate(land: &dyn Ground, rs: &RuleSet, opt: &Options) -> SettlementPlan {
    // the tall building types fit the size of the place
    let mut fitted = rs.clone();
    super::skyline::settle(&mut fitted, opt.population.unwrap_or(rs.population.default));
    let rs = &fitted;
    let mut rng = Rng::new(opt.seed);
    let pop = opt.population.unwrap_or(rs.population.default).clamp(rs.population.range[0].max(1), rs.population.range[1].max(1));
    let households = (pop as f32 / rs.population.household_size.max(1.0)).ceil().max(1.0) as u32;
    let area_ha = pop as f32 / rs.population.density_per_ha.max(1.0);
    let mut radius = (area_ha * 10_000.0 / std::f32::consts::PI).sqrt().clamp(25.0, 9000.0);
    // a district's workplaces need ground beside the homes
    if !rs.district.workplaces.is_empty() {
        radius /= (1.0 - rs.district.workplace_share.clamp(0.0, 0.95)).sqrt();
    }
    let mut notes = vec![];
    // a big city is planned as its core when it would need more buildings than allowed
    let mean_hh = households_to_a_building(rs);
    let need_buildings = households as f32 / mean_hh;
    let all_households = households;
    let mut households = households;
    let mut core = false;
    if need_buildings > opt.max_buildings as f32 {
        let f = (opt.max_buildings as f32 / need_buildings).sqrt();
        radius *= f;
        // the core holds its share of the households; the rest live beyond the plan
        households = ((households as f32 * f * f).round() as u32).max(1);
        core = true;
        notes.push(format!("A place of {pop} people needs about {} buildings; this plan details the central {:.0} m and its main services, home to {households} of its {all_households} households. Raise max_buildings for more.", need_buildings as u32, radius));
    }
    let mut centre = opt.centre;
    if opt.find_site {
        centre = find_site(land, rs, centre, radius, &mut rng);
    }
    // the land is shaped first, as far as the place is likely to spread (density gives a first estimate)
    let mut shaped = None;
    if !opt.graded && radius > 60.0 {
        shaped = grade::plan(land, &[(centre, radius * 0.95)], grade::limit(&rs.roads.pattern), grade::most(&rs.roads.pattern));
    }
    let discs = shaped.as_ref().map(|s| s.discs.clone()).unwrap_or_default();
    let graded = grade::Graded::new(land, &discs);
    let ground: &dyn Ground = &graded;
    if let Some(s) = shaped.filter(|s| s.cut.max(s.fill) > 1.0) {
        notes.push(format!("The land was graded for the streets: up to {:.0} m of cut and {:.0} m of fill.", s.cut, s.fill));
    }
    let needs_airfield = rs.landmarks.iter().any(|l| rs.buildings.get(&l.building).map(|b| b.form_params.contains_key("runway_m")).unwrap_or(false) && pop >= l.min_population);
    let extra = if needs_airfield { 4200.0 } else { 0.0 };
    let half = (radius * 1.9 + 200.0).max(radius * 1.5 + extra);
    let cell = (half / 600.0).clamp(1.5, 20.0);
    let cache = HeightCache::new(ground, centre, half, cell);
    let plan = SettlementPlan {
        town: String::new(),
        rules: rs.id.clone(),
        label: rs.label.clone(),
        year: rs.year,
        seed: opt.seed,
        centre: [r2(centre.x), r2(centre.y)],
        radius_m: r2(radius),
        population: pop,
        households,
        housed_households: 0,
        pattern: rs.roads.pattern.clone(),
        squares: vec![],
        roads: vec![],
        walls: vec![],
        plots: vec![],
        buildings: vec![],
        features: vec![],
        fields: vec![],
        notes,
        stats: json!({}),
        discs: discs.clone(),
        ..SettlementPlan::empty()
    };
    let mut gn = Gen { g: &cache, rs, rng: rng.derive(7), plan, wall_poly: vec![], grounds: vec![], taken: &opt.taken, water_dist: None };
    gn.water_field(centre, half);
    let need = ((households as f32 / mean_hh) * 1.1) as usize + 4;
    if matches!(rs.roads.pattern.as_str(), "cluster" | "none") {
        gn.square(centre, radius);
        gn.road_network(centre, radius);
        for id in gn.plan.roads.iter().map(|r| r.id).collect::<Vec<_>>() {
            gn.join_ends(id);
        }
        gn.walls(centre, radius);
        gn.big_buildings(centre, radius, pop);
        gn.compounds(centre, radius, households);
        gn.housing(households);
    } else {
        // the density gives a first size; the land and the streets it allows decide the real one, so the
        // whole place is laid out again a little larger or smaller until it fits its people
        let blank = gn;
        let mut best: Option<(i64, f32, Gen)> = None;
        let mut r = radius;
        for round in 0..if radius > 1200.0 { 2 } else { 5 } {
            let mut g = Gen { g: blank.g, rs, rng: blank.rng.clone(), plan: blank.plan.clone(), wall_poly: vec![], grounds: vec![], taken: blank.taken, water_dist: blank.water_dist.clone() };
            g.plan.radius_m = r2(r);
            g.central_square(centre, r);
            g.street_network(centre, r);
            g.village_green(centre);
            g.walls(centre, r);
            g.big_buildings(centre, r, pop);
            let all = g.street_plots(centre, r);
            let mut want = need;
            let left = loop {
                let snap = (g.plan.clone(), g.rng.clone());
                g.plan.plots = all.iter().take(want).cloned().collect();
                let left = g.housing(households);
                if left <= 0 || want >= all.len() {
                    break left;
                }
                let got = (households as i64 - left).max(1) as f32;
                want = ((want as f32 * households as f32 / got) * 1.06) as usize + 2;
                (g.plan, g.rng) = snap;
            };
            let spare = all.len() as f32 / want.min(all.len()).max(1) as f32;
            if std::env::var_os("ARCH_DEBUG").is_some() {
                eprintln!("layout {round}: radius {r:.0}, {} roads, {} plots, {want} wanted, {left} unhoused", g.plan.roads.len(), all.len());
            }
            let k = if left > 0 { (households as f32 / (households as i64 - left).max(1) as f32).sqrt().clamp(1.06, 1.35) } else { (1.08 / spare).sqrt() };
            let better = best.as_ref().is_none_or(|b| if b.0.max(left) > 0 { left < b.0 } else { r < b.1 });
            if better {
                best = Some((left, r, g));
            }
            let next = (r * k).clamp(radius * 0.5, radius * if core { 1.1 } else { 1.7 });
            if (left <= 0 && spare < 1.25) || (next / r - 1.0).abs() < 0.03 {
                break;
            }
            r = next;
        }
        let (_, r, g) = best.unwrap();
        gn = g;
        radius = r;
        gn.trim_streets();
    }
    if !opt.essentials_only {
        gn.services(centre, radius, pop);
        // (the fields reach further out than the town's own heights, which repeat their edge beyond it)
        let around = HeightCache::new(ground, centre, radius * 2.2 + 540.0, 8.0);
        gn.fields(centre, radius, pop, &around);
    } else {
        gn.water_points();
    }
    // the planning cache is an approximation: seat every building on the true ground
    for b in gn.plan.buildings.iter_mut() {
        if b.pad.is_some() {
            continue; // the ground is made to fit
        }
        let (lo, hi, _) = footprint_ground(ground, &b.obb);
        if b.floor_y < hi + 0.15 {
            b.floor_y = hi + 0.3;
        }
        b.ground_min = b.ground_min.min(lo);
    }
    // repair: anything the validator rejects on the true ground is removed (never shipped broken)
    let mut rebuilt: Vec<usize> = vec![];
    for _ in 0..5 {
        let report = validate::settlement(&gn.plan, rs, ground);
        let bad: Vec<usize> = report.errors.iter().filter_map(|e| e.building).collect();
        let mut bad_roads: Vec<usize> = report.errors.iter().filter_map(|e| e.road).collect();
        // a road the coarse heights hid a stream from gets its bridge: without it the streets beyond are cut off
        let router = Router { g: ground, rs, seed: opt.seed };
        bad_roads.retain(|id| {
            if rebuilt.contains(id) {
                return true;
            }
            rebuilt.push(*id);
            let Some(r) = gn.plan.roads.iter_mut().find(|r| r.id == *id) else { return true };
            let Ok(new) = router.build_line(*id, &r.class.clone(), &r.xz(), &r.role.clone()) else { return true };
            *r = new;
            false
        });
        if report.errors.is_empty() {
            break;
        }
        if bad.is_empty() && bad_roads.is_empty() {
            continue; // (rebuilt roads are looked at again)
        }
        if std::env::var_os("ARCH_DEBUG").is_some() {
            report.errors.iter().for_each(|e| eprintln!("repair: {}", e.message));
        }
        let nb = bad.len();
        gn.plan.buildings.retain(|b| !bad.contains(&b.id));
        gn.plan.roads.retain(|r| !bad_roads.contains(&r.id));
        if !bad_roads.is_empty() {
            if gn.plan.pattern != "cluster" {
                gn.one_network(centre);
            }
            // nobody lives where the way in is gone
            let lines: Vec<Vec<Vec2>> = gn.plan.roads.iter().map(|r| r.xz()).collect();
            gn.plan.buildings.retain(|b| b.category != "residential" || lines.iter().any(|p| geom::dist_point_poly(b.obb.c, p).0 < 60.0 + b.obb.half.length()));
        }
        gn.plan.notes.push(format!("Removed {} building(s) and {} road(s) that broke a rule while planning.", nb, bad_roads.len()));
    }
    gn.plan.housed_households = gn.plan.buildings.iter().map(|b| b.households).sum();
    for b in gn.plan.buildings.iter_mut() {
        b.district = opt.district.clone();
    }
    // the same note many times over reads as one note with a count
    let mut seen: Vec<(String, usize)> = vec![];
    for n in std::mem::take(&mut gn.plan.notes) {
        match seen.iter_mut().find(|(m, _)| *m == n) {
            Some(e) => e.1 += 1,
            None => seen.push((n, 1)),
        }
    }
    gn.plan.notes = seen.into_iter().map(|(n, c)| if c > 1 { format!("{n} (x{c})") } else { n }).collect();
    super::junctions::reach_roads(&mut gn.plan.roads, &gn.plan.buildings, ground);
    // streets go on to others near their ends, and those that lead nowhere close in a turning place
    let solid = super::ends::solids(std::iter::once(&gn.plan));
    let id = gn.plan.roads.iter().map(|r| r.id + 1).max().unwrap_or(0);
    let more = super::ends::link(&gn.plan.roads, &|_| rs, &solid, ground, opt.seed, id);
    gn.plan.roads.extend(more);
    let mut was: Vec<_> = gn.plan.roads.iter().map(|r| r.finish).collect();
    super::ends::close(&mut gn.plan.roads, &[], &solid, ground);
    let mut roads = gn.plan.roads.iter();
    was.retain(|_| roads.next().is_some_and(|r| r.points.len() > 1));
    gn.plan.roads.retain(|r| r.points.len() > 1);
    super::grading::join(&mut gn.plan.roads.iter_mut().collect::<Vec<_>>());
    super::ends::follow_kerb(&mut gn.plan.features, &gn.plan.roads, &was);
    if !discs.is_empty() {
        gn.plan.discs = grade::follow(land, &discs, &gn.plan.roads.iter().collect::<Vec<_>>());
    }
    let new_discs = gn.plan.discs.clone();
    let followed = grade::Graded::new(land, &new_discs);
    let ground: &dyn Ground = if discs.is_empty() { ground } else { &followed };
    if !discs.is_empty() {
        gn.plan.roads.iter_mut().for_each(|r| r.reground(ground));
    }
    trim_lots(&mut gn.plan, ground);
    if !opt.essentials_only {
        super::open_ground::fill(&mut gn.plan, rs, ground);
    }
    seat(&mut gn.plan, ground);
    gn.stats();
    gn.plan
}

/// The car park round a big building is laid as one sheet before the streets fill up. Cut it back to what is reached from
/// the building without crossing a street, leave out the plots of the neighbours, and give it a way in.
fn trim_lots(plan: &mut SettlementPlan, g: &dyn Ground) {
    const CELL: f32 = 6.0;
    let (lots, rest): (Vec<Feature>, Vec<Feature>) = std::mem::take(&mut plan.features).into_iter().partition(|f| f.kind == "parking" && f.size[0].min(f.size[2]) > 30.0);
    plan.features = rest;
    for f in lots {
        let lot = obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians());
        let near = |c: Vec2, r: f32| lot.c.distance(c) < lot.half.length() + r;
        let mut blocked: Vec<Obb> = plan.plots.iter().filter(|p| p.used && near(p.obb.c, p.obb.half.length())).map(|p| p.obb.grow(1.0)).collect();
        for r in &plan.roads {
            for w in r.points.windows(2) {
                let (a, b) = (Vec2::new(w[0][0], w[0][2]), Vec2::new(w[1][0], w[1][2]));
                let d = b - a;
                if near((a + b) * 0.5, d.length()) && d.length() > 0.01 {
                    blocked.push(Obb { c: (a + b) * 0.5, half: Vec2::new(d.length() * 0.5, r.width_m * 0.5), angle: -d.y.atan2(d.x) });
                }
            }
        }
        let (nx, nz) = ((lot.half.x * 2.0 / CELL).round().max(1.0) as usize, (lot.half.y * 2.0 / CELL).round().max(1.0) as usize);
        let size = Vec2::new(lot.half.x * 2.0 / nx as f32, lot.half.y * 2.0 / nz as f32);
        let part = |i: usize, j: usize, w: usize, h: usize| Obb { c: lot.to_world(Vec2::new((i as f32 + w as f32 * 0.5) * size.x, (j as f32 + h as f32 * 0.5) * size.y) - lot.half), half: size * Vec2::new(w as f32, h as f32) * 0.5, angle: lot.angle };
        // 0 free, 1 taken, 2 reached from the middle
        let mut cells: Vec<u8> = (0..nx * nz).map(|k| { let c = part(k % nx, k / nx, 1, 1); blocked.iter().any(|b| b.overlaps(&c)) as u8 }).collect();
        let mut todo = vec![(nx / 2, nz / 2)];
        while let Some((i, j)) = todo.pop() {
            if i < nx && j < nz && cells[j * nx + i] == 0 {
                cells[j * nx + i] = 2;
                todo.extend([(i + 1, j), (i.wrapping_sub(1), j), (i, j + 1), (i, j.wrapping_sub(1))]);
            }
        }
        let mut sheets = vec![];
        // the fewest sheets that cover it: each as wide as it goes, then as deep
        for j in 0..nz {
            for i in 0..nx {
                if cells[j * nx + i] != 2 {
                    continue;
                }
                let w = (i..nx).take_while(|k| cells[j * nx + k] == 2).count();
                let h = (j..nz).take_while(|r| (i..i + w).all(|k| cells[r * nx + k] == 2)).count();
                for r in j..j + h {
                    cells[r * nx + i..r * nx + i + w].fill(1);
                }
                sheets.push(part(i, j, w, h));
            }
        }
        let park = super::open_ground::car_park(plan, &f, sheets, g);
        plan.features.extend(park);
    }
}

/// Builders cut into the bank and fill below it until the floor meets the street: every pad goes to the level
/// of the street at its door, as far as a cut of 3.4 m and a fill of 2 m allow.
/// Blocks and shops rise to a street on an embankment on a taller foot, or their ground floor would lie buried behind it.
pub(super) fn seat(plan: &mut SettlementPlan, g: &dyn Ground) {
    let roads: Vec<(Vec<Vec2>, f32)> = plan.roads.iter().map(|r| (r.xz(), r.width_m * 0.5)).collect();
    for b in plan.buildings.iter_mut().filter(|b| !b.stilts) {
        let (lo, hi, _) = footprint_ground(g, &b.obb);
        if b.pad.is_none() {
            // parks, fountains and stones lie on the ground as it is
            b.floor_y = r2(b.floor_y + hi - b.ground_max);
            (b.ground_min, b.ground_max) = (r2(lo), r2(hi));
            continue;
        }
        let d = b.obb.to_world(Vec2::new(0.0, -b.obb.half.y - 1.5));
        let near = roads.iter().enumerate().map(|(i, (p, w))| {
            let (dist, s) = geom::dist_point_poly(d, p);
            (dist - w, i, s)
        }).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|n| n.0 < 30.0);
        let want = match near {
            Some((_, i, s)) => {
                let r = &plan.roads[i];
                let st = super::grading::stations(&roads[i].0);
                let k = st.partition_point(|v| *v < s).clamp(1, st.len() - 1);
                let t = ((s - st[k - 1]) / (st[k] - st[k - 1]).max(1e-3)).clamp(0.0, 1.0);
                r.points[k - 1][1] + (r.points[k][1] - r.points[k - 1][1]) * t + 0.1
            }
            None => g.height(d.x, d.y),
        };
        let rise = if super::terraces::dense(b) { 10.0 } else { 2.0 };
        let pad = want.min(lo + rise).max(hi - 3.4);
        b.pad = Some(r2(pad));
        b.floor_y = r2(pad + 0.3);
        (b.ground_min, b.ground_max) = (r2(lo), r2(hi));
        if super::terraces::dense(b) {
            b.land = super::terraces::land_beside(g, &b.obb);
        }
    }
}

/// How many ordinary plots a building of this type needs side by side (blocks of flats take
/// several house plots, as they do when a developer buys a row of lots).
pub fn plots_for(rs: &RuleSet, bt: &BuildingType) -> usize {
    let l = &rs.layout;
    let plot = (l.frontage_m[0] + l.frontage_m[1]) * 0.5 * (l.depth_m[0] + l.depth_m[1]) * 0.5 * l.max_coverage.max(0.1);
    // enough ground for its floor and enough street for its front
    let wide = (bt.area_m2[0] * bt.aspect[0].clamp(0.05, 4.0)).sqrt() * 0.95 + 2.0 * l.setback_side_m;
    let front = if bt.aspect[0] > 1.0 && !l.party_walls { wide / ((l.frontage_m[0] + l.frontage_m[1]) * 0.5).max(1.0) } else { 0.0 };
    ((bt.area_m2[0] * 0.75) / plot.max(1.0)).max(front - 0.15).ceil().clamp(1.0, 8.0) as usize
}

pub fn households_per(bt: &BuildingType) -> u32 {
    if bt.category == "residential" && bt.occupancy == "none" { ((bt.bedrooms[0] + bt.bedrooms[1]) / 4).max(2) } else if bt.category == "residential" { 1 } else { 0 }
}

/// Look round for a better site: dry, buildable, near water and high ground as the era likes.
pub fn find_site(g: &dyn Ground, rs: &RuleSet, around: Vec2, radius: f32, rng: &mut Rng) -> Vec2 {
    let search = rs.site.search_radius_m.max(radius * 3.0);
    let wl = g.water_level();
    let mut best = (f32::MIN, around);
    let n = 260;
    let limit = grade::limit(&rs.roads.pattern);
    for i in 0..n {
        let a = i as f32 * 2.399_963 + rng.f() * 0.1;
        let r = search * ((i as f32 + 0.5) / n as f32).sqrt();
        let c = around + Vec2::new(a.cos(), a.sin()) * r;
        let hc = g.height(c.x, c.y);
        if hc < wl + rs.site.flood_freeboard_m {
            continue;
        }
        // buildable share, the heart of the place counting most (the square, church and
        // market go there)
        let (mut ok, mut wsum) = (0.0f32, 0.0f32);
        let mut tot = 0;
        let mut hsum = 0.0;
        for k in 0..24 {
            let b = k as f32 * std::f32::consts::TAU / 24.0;
            for rr in [0.1f32, 0.3, 0.6, 0.9] {
                let p = c + Vec2::new(b.cos(), b.sin()) * radius * rr;
                let w = 1.6 - rr;
                tot += 1;
                wsum += w;
                let h = g.height(p.x, p.y);
                hsum += h;
                if h > wl + rs.site.flood_freeboard_m && g.slope_deg(p.x, p.y) <= rs.site.max_building_slope_deg {
                    ok += w;
                }
            }
        }
        let buildable = ok / wsum.max(1e-6);
        // how much earth would have to move: what is left of the heights beside an even slope the streets can take
        let (mut gx, mut gz, mut s2) = (0.0f32, 0.0f32, 0.0f32);
        const M: i32 = 4;
        let q: Vec<(Vec2, f32)> = (-M..=M).flat_map(|j| (-M..=M).map(move |i| Vec2::new(i as f32, j as f32) * radius / M as f32)).filter(|o| o.length() <= radius * 1.05).map(|o| (o, g.height(c.x + o.x, c.y + o.y))).collect();
        let mean = q.iter().map(|v| v.1).sum::<f32>() / q.len() as f32;
        for (o, h) in &q {
            gx += o.x * (h - mean);
            gz += o.y * (h - mean);
            s2 += o.length_squared() * 0.5;
        }
        let tilt = Vec2::new(gx, gz) / s2.max(1.0);
        let keep = tilt.clamp_length_max(limit * 0.8);
        let earth = (q.iter().map(|(o, h)| (h - mean - keep.dot(*o)).powi(2)).sum::<f32>() / q.len() as f32).sqrt();
        // water distance by rays
        let mut wd = 3000.0f32;
        for k in 0..16 {
            let b = k as f32 * std::f32::consts::TAU / 16.0;
            let dir = Vec2::new(b.cos(), b.sin());
            let mut s = 20.0;
            while s < 2500.0 {
                let p = c + dir * s;
                if g.height(p.x, p.y) < wl {
                    wd = wd.min(s);
                    break;
                }
                s += 25.0;
            }
        }
        let [wlo, whi] = rs.site.water_distance;
        let wscore = if wd < wlo { wd / wlo.max(1.0) } else if wd <= whi { 1.0 } else { (1.0 - (wd - whi) / 2000.0).max(0.0) };
        let high = ((hc - hsum / tot as f32) / 20.0).clamp(-1.0, 1.0);
        let score = buildable * 3.0 * rs.site.flat_weight + wscore * rs.site.water_weight + high * rs.site.high_ground_weight - r / search * 0.3 - (earth / 8.0).min(6.0);
        if score > best.0 {
            best = (score, c);
        }
    }
    best.1
}

/// Plots by place, so a new one is only held against its neighbours.
#[derive(Default)]
struct PlotIndex {
    cells: std::collections::HashMap<(i32, i32), Vec<Obb>>,
}

impl PlotIndex {
    const CELL: f32 = 40.0;
    fn cells(o: &Obb) -> impl Iterator<Item = (i32, i32)> + use<> {
        let r = o.half.length();
        let lo = ((o.c - Vec2::splat(r)) / Self::CELL).floor().as_ivec2();
        let hi = ((o.c + Vec2::splat(r)) / Self::CELL).floor().as_ivec2();
        (lo.x..=hi.x).flat_map(move |x| (lo.y..=hi.y).map(move |y| (x, y)))
    }
    fn add(&mut self, o: Obb) {
        for c in Self::cells(&o) {
            self.cells.entry(c).or_default().push(o);
        }
    }
    fn free(&self, o: &Obb) -> bool {
        let g = o.grow(-0.05);
        Self::cells(o).all(|c| self.cells.get(&c).is_none_or(|v| !v.iter().any(|q| q.grow(-0.05).overlaps(&g))))
    }
}

/// How far behind the kerb the middle of a hydrant stands.
const HYDRANT_KERB_M: f32 = 0.45;

impl Gen<'_> {
    fn next_id(&self) -> usize {
        self.plan.buildings.iter().map(|b| b.id + 1).max().unwrap_or(0)
    }

    fn water_field(&mut self, centre: Vec2, half: f32) {
        let cell = (half / 120.0).max(10.0);
        let n = ((2.0 * half / cell) as usize + 1).min(400);
        let origin = centre - Vec2::splat(half);
        let wl = self.g.water_level();
        let mut d = vec![f32::MAX; n * n];
        let mut q = std::collections::VecDeque::new();
        for j in 0..n {
            for i in 0..n {
                let p = origin + Vec2::new(i as f32, j as f32) * cell;
                if self.g.height(p.x, p.y) < wl {
                    d[j * n + i] = 0.0;
                    q.push_back((i, j));
                }
            }
        }
        while let Some((i, j)) = q.pop_front() {
            let v = d[j * n + i];
            for (di, dj, c) in [(1i32, 0i32, 1.0f32), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0), (1, 1, 1.414), (-1, -1, 1.414), (1, -1, 1.414), (-1, 1, 1.414)] {
                let (ni, nj) = (i as i32 + di, j as i32 + dj);
                if ni < 0 || nj < 0 || ni >= n as i32 || nj >= n as i32 {
                    continue;
                }
                let k = nj as usize * n + ni as usize;
                if v + c * cell < d[k] {
                    d[k] = v + c * cell;
                    q.push_back((ni as usize, nj as usize));
                }
            }
        }
        self.water_dist = Some((origin, cell, n, d));
    }

    fn water_distance(&self, p: Vec2) -> f32 {
        match &self.water_dist {
            Some((o, c, n, d)) => {
                let l = (p - *o) / *c;
                let (i, j) = (l.x.round() as i32, l.y.round() as i32);
                if i < 0 || j < 0 || i >= *n as i32 || j >= *n as i32 {
                    return 5000.0;
                }
                d[j as usize * n + i as usize].min(5000.0)
            }
            None => 5000.0,
        }
    }

    fn square(&mut self, centre: Vec2, radius: f32) {
        let l = &self.rs.layout;
        if l.centre == "none" {
            return;
        }
        let s = self.rng.range(l.centre_size_m).min(radius * 0.6).max(8.0);
        let shape = if l.centre == "market_square" { self.rng.range([0.6, 1.0]) } else { 1.0 };
        let angle = self.rng.f() * 0.3;
        let obb = obb_from(centre, s, s * shape, angle);
        self.plan.squares.push(Square { kind: l.centre.clone(), centre: [r2(centre.x), r2(centre.y)], size: [r2(s), r2(s * shape)], angle_deg: deg(angle), obb });
    }

    pub(super) fn router(&self) -> Router<'_> {
        Router { g: self.g, rs: self.rs, seed: self.plan.seed }
    }

    fn add_road(&mut self, class: &str, raw: &[Vec2], role: &str) -> Option<usize> {
        let id = self.plan.roads.iter().map(|r| r.id + 1).max().unwrap_or(0);
        match self.router().build(id, class, raw, role) {
            Ok(r) => {
                self.plan.roads.push(r);
                Some(id)
            }
            Err(_) => None,
        }
    }

    /// A road that leaves some places alone, its own building and the runways for an airport, and uses the streets
    /// there are. It sets out along `from`.
    fn route_round(&mut self, class: &str, from: [Vec2; 2], to: Vec2, role: &str, keep_off: &[Obb]) -> Option<usize> {
        let hw = self.rs.roads.classes.get(class).map_or(6.0, |c| c.width_m * 0.5);
        let mut field = CostField { avoid: self.plan.squares.iter().map(|s| (Vec2::from(s.centre), s.size[0].max(s.size[1]) * 0.5)).collect(), reuse: self.plan.roads.iter().map(|r| r.xz()).collect() };
        for o in keep_off {
            // a row of circles along the longer side
            let (long, short) = (o.half.x.max(o.half.y), o.half.x.min(o.half.y));
            let n = ((long / short.max(1.0)).ceil() as i32).max(1);
            for k in 0..n {
                let t = ((k as f32 + 0.5) / n as f32 * 2.0 - 1.0) * long;
                let at = if o.half.x >= o.half.y { Vec2::new(t, 0.0) } else { Vec2::new(0.0, t) };
                field.avoid.push((o.to_world(at), short + hw));
            }
        }
        let mut raw = self.router().route(class, from[1], to, &field)?;
        raw.insert(0, from[0]);
        self.add_road(class, &raw, role)
    }

    /// Whether a point is this place's own ground, `clear` metres inside it.
    pub(super) fn own(&self, p: Vec2, clear: f32) -> bool {
        self.taken.iter().all(|(c, r)| c.distance(p) >= r + clear)
    }

    pub(super) fn route_road(&mut self, class: &str, a: Vec2, b: Vec2, role: &str, reuse: bool) -> Option<usize> {
        let mut field = CostField { avoid: self.taken.to_vec(), ..Default::default() };
        for s in &self.plan.squares {
            field.avoid.push((Vec2::from(s.centre), s.size[0].max(s.size[1]) * 0.5));
        }
        if reuse {
            field.reuse = self.plan.roads.iter().map(|r| r.xz()).collect();
        }
        let raw = self.router().route(class, a, b, &field)?;
        if !geom::resample(&raw, 10.0).iter().all(|p| self.own(*p, 0.0)) {
            return None;
        }
        self.add_road(class, &raw, role)
    }

    /// A road end that stops short of another road (a side street started beside its parent, a branch
    /// that ran out a few metres before the street it was heading for) is carried on to that road's
    /// centreline, so streets meet at junctions instead of ending in the grass.
    fn join_ends(&mut self, id: usize) {
        for at_end in [false, true] {
            let Some(r) = self.plan.roads.iter().find(|r| r.id == id) else { return };
            let pts = r.xz();
            if pts.len() < 2 || geom::poly_len(&pts) < 4.0 {
                return;
            }
            let (e, prev) = if at_end { (pts[pts.len() - 1], pts[pts.len() - 2]) } else { (pts[0], pts[1]) };
            let out = (e - prev).normalize_or_zero();
            let hw = r.width_m * 0.5;
            let (class, role) = (r.class.clone(), r.role.clone());
            let mut best: Option<(f32, Vec2)> = None;
            let mut stubs: Vec<(bool, f32, Vec2)> = vec![];
            let mut inside = false;
            for o in self.plan.roads.iter().filter(|o| o.id != id) {
                let op = o.xz();
                let (d, s) = geom::dist_point_poly(e, &op);
                let ohw = o.width_m * 0.5;
                if d <= ohw * 0.6 {
                    inside = true;
                    break;
                }
                if d > hw + ohw + 12.0 {
                    continue;
                }
                let (q, _) = geom::poly_at(&op, s);
                // ahead of the end, or right beside it (a side street started next to its parent)
                let dot = (q - e).normalize_or_zero().dot(out);
                if dot < -0.3 && d < 30.0 {
                    // the street already crossed this road and runs on a little way into nothing: cut it
                    // back to the crossing (a stub past a junction reads as a road that missed)
                    let (dc, sc) = geom::dist_point_poly(q, &pts);
                    let len = geom::poly_len(&pts);
                    let stub = if at_end { len - sc } else { sc };
                    if dc < ohw * 0.6 && stub < 30.0 && len - stub > 20.0 {
                        stubs.push((at_end, sc, q));
                        continue;
                    }
                }
                if dot < 0.2 && d > hw + ohw + 1.5 {
                    if std::env::var("ARCH_DEBUG").is_ok() {
                        eprintln!("join_ends: road {id} end at {e:?}: road {} {:.1} m away is not ahead (dot {:.2})", o.id, d - hw - ohw, (q - e).normalize_or_zero().dot(out));
                    }
                    continue;
                }
                if best.map(|b| d < b.0).unwrap_or(true) {
                    best = Some((d, q));
                }
            }
            if !inside && best.is_none() {
                // the stub nearest its own end is cut
                let pick = stubs.iter().copied().max_by(|a, b| if at_end { a.1.partial_cmp(&b.1).unwrap() } else { b.1.partial_cmp(&a.1).unwrap() });
                if let Some((_, sc, q)) = pick {
                    let len = geom::poly_len(&pts);
                    let keep: Vec<Vec2> = if at_end {
                        let mut v: Vec<Vec2> = geom::resample(&pts, 2.0).into_iter().take_while(|p| geom::dist_point_poly(*p, &pts).1 < sc - 0.5).collect();
                        v.push(q);
                        v
                    } else {
                        let mut v = vec![q];
                        v.extend(geom::resample(&pts, 2.0).into_iter().filter(|p| geom::dist_point_poly(*p, &pts).1 > sc + 0.5));
                        v
                    };
                    let _ = len;
                    if keep.len() >= 2 {
                        if let Ok(nr) = self.router().build(id, &class, &keep, &role) {
                            if let Some(slot) = self.plan.roads.iter_mut().find(|r| r.id == id) {
                                *slot = nr;
                            }
                        }
                    }
                }
                continue;
            }
            let Some((_, q)) = best.filter(|_| !inside) else { continue };
            if self.plan.buildings.iter().any(|b| b.obb.hits_segment(e, q, hw)) {
                if std::env::var("ARCH_DEBUG").is_ok() {
                    eprintln!("join_ends: road {id} end at {e:?}: a building is in the way");
                }
                continue;
            }
            let mut raw = pts.clone();
            if at_end {
                raw.push(q);
            } else {
                raw.insert(0, q);
            }
            if let Ok(nr) = self.router().build(id, &class, &raw, &role) {
                if let Some(slot) = self.plan.roads.iter_mut().find(|r| r.id == id) {
                    *slot = nr;
                }
            } else if std::env::var("ARCH_DEBUG").is_ok() {
                eprintln!("join_ends: road {id} ({role}) could not be carried {:.1} m to the road ahead", e.distance(q));
            }
        }
    }

    /// Edge of the central square in a direction (roads start there).
    fn square_edge(&self, centre: Vec2, dir: Vec2) -> Vec2 {
        match self.plan.squares.first() {
            Some(s) => centre + dir * (s.size[0].min(s.size[1]) * 0.5 - 1.0).max(0.0),
            None => centre,
        }
    }

    pub(super) fn exits(&mut self, centre: Vec2, radius: f32) -> Vec<(Vec2, Vec2)> {
        let [lo, hi] = self.rs.roads.exits;
        let n = self.rng.int(lo as i64, hi.max(lo) as i64).max(1) as usize;
        let base = self.rng.f() * std::f32::consts::TAU;
        let wl = self.g.water_level();
        let mut out = vec![];
        for k in 0..n {
            let mut best: Option<(f32, Vec2)> = None;
            let a0 = base + k as f32 * std::f32::consts::TAU / n as f32;
            for t in -3..=3 {
                let a = a0 + t as f32 * 0.12 + self.rng.f() * 0.05;
                let dir = Vec2::new(a.cos(), a.sin());
                let end = centre + dir * radius * 1.7;
                let h = self.g.height(end.x, end.y);
                if h < wl + 0.5 {
                    continue;
                }
                let score = -self.g.slope_deg(end.x, end.y) - (t as f32).abs();
                if best.map(|b| score > b.0).unwrap_or(true) {
                    best = Some((score, end));
                }
            }
            if let Some((_, end)) = best {
                let dir = (end - centre).normalize();
                out.push((dir, end));
            }
        }
        out
    }

    /// Places without streets (camps, clusters of compounds): only the ways in.
    fn road_network(&mut self, centre: Vec2, radius: f32) {
        let exits = self.exits(centre, radius);
        if self.rs.roads.pattern == "cluster" {
            let art = self.rs.roads.arterial_class.clone();
            for (_, end) in exits {
                self.route_road(&art, centre, end, "exit", true);
            }
        }
    }

    fn walls(&mut self, centre: Vec2, radius: f32) {
        let f = self.rs.fortification.clone();
        if f.kind == "none" || self.plan.population < f.min_population {
            return;
        }
        let rw = radius * f.radius_fraction;
        let n = if f.kind == "bastion" { (f.bastions.max(4) * 2) as usize } else { 48 };
        let mut pts = vec![];
        for k in 0..n {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            let r = if f.kind == "bastion" { if k % 2 == 0 { rw * 1.18 } else { rw * 0.92 } } else { rw * (1.0 + 0.1 * (geom::value_noise(a.cos() * 2.0 + 5.0, a.sin() * 2.0 + 5.0, self.plan.seed) - 0.5)) };
            pts.push(centre + Vec2::from_angle(a) * r);
        }
        let mut closed = pts.clone();
        closed.push(pts[0]);
        // gates where roads cross
        let mut gates = vec![];
        // the way in at each gate and the width of its street
        let mut ways: Vec<(Vec2, f32)> = vec![];
        for r in &self.plan.roads {
            let rp = r.xz();
            for w in rp.windows(2) {
                for e in closed.windows(2) {
                    if let Some((x, _, _)) = geom::seg_intersect(w[0], w[1], e[0], e[1]) {
                        if gates.iter().all(|g: &Vec2| g.distance(x) > 15.0) {
                            gates.push(x);
                            let d = (w[1] - w[0]).normalize_or(Vec2::Y);
                            ways.push((if d.dot(centre - x) < 0.0 { -d } else { d }, r.width_m));
                        }
                    }
                }
            }
        }
        let mut towers = vec![];
        if f.tower_spacing_m > 0.0 {
            let len = geom::poly_len(&closed);
            let mut s = 0.0;
            while s < len {
                let (p, _) = geom::poly_at(&closed, s);
                if gates.iter().all(|g| g.distance(p) > 12.0) {
                    towers.push([r2(p.x), r2(p.y)]);
                }
                s += f.tower_spacing_m;
            }
        } else if f.kind == "bastion" {
            towers = pts.iter().step_by(2).map(|p| [r2(p.x), r2(p.y)]).collect();
        }
        self.wall_poly = closed.clone();
        self.plan.walls.push(Wall {
            kind: f.kind.clone(),
            points: closed.iter().map(|p| [r2(p.x), r2(p.y)]).collect(),
            height_m: f.wall_height_m,
            thickness_m: f.wall_thickness_m,
            gates: gates.iter().map(|p| [r2(p.x), r2(p.y)]).collect(),
            towers,
            moat: f.moat,
            clear_zone_m: f.clear_zone_m,
        });
        for (gpt, (way, street)) in gates.into_iter().zip(ways) {
            if f.kind == "stone_wall" || f.kind == "bastion" {
                // gatehouses are features drawn on the wall
                let h = self.g.height(gpt.x, gpt.y);
                self.plan.features.push(Feature { kind: "gatehouse".into(), pos: [gpt.x, h, gpt.y], yaw_deg: way.x.atan2(way.y).to_degrees(), size: [street.clamp(4.0, 9.0) + 8.0, f.wall_height_m + 4.0, 8.0] });
            }
        }
    }

    fn inside_wall(&self, p: Vec2) -> bool {
        if self.wall_poly.len() < 3 {
            return true;
        }
        let mut inside = false;
        let v = &self.wall_poly;
        let mut j = v.len() - 1;
        for i in 0..v.len() {
            if (v[i].y > p.y) != (v[j].y > p.y) && p.x < (v[j].x - v[i].x) * (p.y - v[i].y) / (v[j].y - v[i].y) + v[i].x {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    /// Is a footprint free of roads, squares, walls, water and other buildings?
    fn free(&self, o: &Obb, gap: f32, ignore_road: Option<usize>) -> bool {
        self.blocker(o, gap, ignore_road).is_none()
    }

    fn blocker(&self, o: &Obb, gap: f32, ignore_road: Option<usize>) -> Option<&'static str> {
        if self.taken.iter().any(|(c, r)| o.distance(*c) < *r) {
            return Some("neighbour");
        }
        for r in &self.plan.roads {
            if Some(r.id) == ignore_road {
                continue;
            }
            let hw = r.width_m * 0.5 + 0.5;
            let reach = Vec2::splat(o.half.length() + hw + 0.1);
            let (lo, hi) = (o.c - reach, o.c + reach);
            for w in r.points.windows(2) {
                let (a, b) = (Vec2::new(w[0][0], w[0][2]), Vec2::new(w[1][0], w[1][2]));
                // (a stretch whose box is clear of the plot's cannot touch it)
                if a.min(b).cmpgt(hi).any() || a.max(b).cmplt(lo).any() {
                    continue;
                }
                if o.hits_segment(a, b, hw) {
                    return Some("road");
                }
            }
        }
        for s in &self.plan.squares {
            if o.overlaps(&s.obb) {
                return Some("square");
            }
        }
        let wide = o.grow(gap * 0.5);
        for b in &self.plan.buildings {
            let other = b.obb.grow(gap * 0.5);
            if wide.c.distance(other.c) < wide.half.length() + other.half.length() && wide.overlaps(&other) {
                return Some("building");
            }
        }
        if self.grounds.iter().any(|g| o.overlaps(g)) {
            return Some("grounds");
        }
        for f in &self.plan.fields {
            if o.overlaps(&f.obb) {
                return Some("field");
            }
        }
        if self.wall_poly.len() > 2 {
            let w = &self.rs.fortification;
            let hw = w.wall_thickness_m * 0.5 + 2.0;
            for s in self.wall_poly.windows(2) {
                if o.hits_segment(s[0], s[1], hw) {
                    return Some("wall");
                }
            }
            // clear zone outside
            if !self.inside_wall(o.c) && w.clear_zone_m > 0.0 {
                let d = self.wall_poly.windows(2).map(|s| geom::dist_point_seg(o.c, s[0], s[1]).0).fold(f32::MAX, f32::min);
                if d < w.clear_zone_m + o.half.length() {
                    return Some("wall_zone");
                }
            }
        }
        None
    }

    fn nearest_road(&self, p: Vec2) -> Option<(usize, f32, Vec2, f32)> {
        let mut best: Option<(usize, f32, Vec2, f32)> = None;
        for r in &self.plan.roads {
            let pts = r.xz();
            let (d, s) = geom::dist_point_poly(p, &pts);
            if best.map(|b| d < b.1).unwrap_or(true) {
                let (q, _) = geom::poly_at(&pts, s);
                best = Some((r.id, d, q, r.width_m));
            }
        }
        best
    }

    /// Make a site record for a building type at an oriented footprint.
    fn make_site(&mut self, key: &str, bt: &BuildingType, o: Obb, tier: &str, plot: Option<usize>, landmark: bool, floors: u32, households: u32) -> Option<Site> {
        let (lo, hi, wet) = footprint_ground(self.g, &o);
        let wl = self.g.water_level();
        let free = self.rs.site.flood_freeboard_m;
        let stilts = (lo < wl + free || wet) && self.rs.site.stilts_allowed;
        if (lo < wl + free || wet) && !stilts {
            return None;
        }
        if hi - lo > allowed_relief(self.rs, o.half.x * 2.0, o.half.y * 2.0) && !landmark_terrace_ok(self.rs, bt, hi - lo) {
            return None;
        }
        // a plinth of 0.3 m (damp courses sit at least 0.15 m up), which also covers the
        // planning height cache being a little off the true ground
        let pad = (!stilts && !matches!(bt.form.as_str(), "park" | "stone_circle" | "mound" | "fountain")).then_some(hi.min(lo + 1.5).max(hi - 2.4));
        let floor_y = if stilts { hi.max(wl + free) } else { pad.unwrap_or(hi) } + 0.3;
        let height = floors as f32 * bt.floor_height_m.max(2.0) + roof_height(bt, o.half.x * 2.0);
        let door = o.to_world(Vec2::new(0.0, -o.half.y));
        let mut color = bt.color;
        let mut roof_color = bt.roof_color;
        if bt.category == "residential" || bt.category == "commercial" {
            let pal = self.rs.tiers.get(tier).map(|t| t.palette.clone()).unwrap_or_default();
            let mats = &self.rs.materials.wall_colors;
            if !mats.is_empty() && self.rng.chance(0.7) {
                color = mats[self.rng.int(0, mats.len() as i64 - 1) as usize];
            } else if !pal.is_empty() {
                color = pal[self.rng.int(0, pal.len() as i64 - 1) as usize];
            }
            let rc = &self.rs.materials.roof_colors;
            if !rc.is_empty() {
                roof_color = rc[self.rng.int(0, rc.len() as i64 - 1) as usize];
            }
        }
        let occupants = if bt.m2_per_occupant > 0.0 { (o.area() * floors as f32 / bt.m2_per_occupant) as u32 } else { (households as f32 * self.rs.population.household_size).round() as u32 };
        let roof = if bt.category == "residential" && bt.roof == "gable" && !self.rs.materials.roof.is_empty() { self.rs.materials.roof.clone() } else { bt.roof.clone() };
        // materials: houses and shops follow the place (era, region); other buildings their own type
        let walls = &self.rs.materials.walls;
        let wall_material = if (bt.category == "residential" || bt.category == "commercial" || bt.wall_material.is_empty()) && !walls.is_empty() {
            walls[self.rng.int(0, walls.len() as i64 - 1) as usize].clone()
        } else {
            bt.wall_material.clone()
        };
        if (bt.category == "residential" || bt.category == "commercial") && !colour_suits(&wall_material, color) {
            // no brick-red stone and no white timber: another of the place's colours, by where the
            // building stands, so that the plan's random numbers stay as they were
            let tier = self.rs.tiers.get(tier).map(|t| t.palette.as_slice()).unwrap_or_default();
            let fit: Vec<[f32; 3]> = self.rs.materials.wall_colors.iter().chain(tier).copied().filter(|c| colour_suits(&wall_material, *c)).collect();
            if !fit.is_empty() {
                color = fit[(o.c.x * 7.3 + o.c.y * 3.1).abs() as usize % fit.len()];
            }
        }
        let roofs = &self.rs.materials.roofs;
        let roof_material = if roof == "thatch" { "thatch".to_string() } else if roofs.is_empty() { String::new() } else { roofs[self.rng.int(0, roofs.len() as i64 - 1) as usize].clone() };
        let mut form_params = bt.form_params.clone();
        if let Some(v) = form_params.get_mut("variants") {
            *v = self.rng.int(0, (*v as i64 - 1).max(0)) as f32;
        }
        if super::skyline::is_tall(bt) {
            // a design of its time that the towers round it do not have
            let others: Vec<(Vec2, usize)> = self.plan.buildings.iter().filter_map(|b| Some((b.obb.c, *b.form_params.get("design")? as usize))).collect();
            let (built, design) = super::skyline::choose(self.rs, floors, bt.category == "residential", o.c, &others, &mut self.rng);
            form_params.insert("design".into(), design as f32);
            form_params.insert("built".into(), built as f32);
        }
        if bt.form == "skyscraper" {
            form_params.insert("taper".into(), self.rng.range([0.0, 0.5]));
            form_params.insert("setbacks".into(), self.rng.int(0, 4) as f32);
            form_params.insert("spire_m".into(), if self.rng.chance(0.4) { self.rng.range([20.0, 120.0]) } else { 0.0 });
        }
        Some(Site {
            id: self.next_id(),
            building: key.to_string(),
            name: String::new(),
            year: self.rs.year,
            trade: String::new(),
            label: bt.label.clone(),
            category: bt.category.clone(),
            form: bt.form.clone(),
            roof,
            tier: tier.to_string(),
            landmark,
            plot,
            centre: [r2(o.c.x), r2(o.c.y)],
            size: [r2(o.half.x * 2.0), r2(o.half.y * 2.0)],
            angle_deg: deg(o.angle),
            floors,
            floor_height_m: bt.floor_height_m,
            height_m: r2(height),
            floor_y: r2(floor_y),
            ground_min: r2(lo),
            ground_max: r2(hi),
            land: Default::default(),
            pad,
            door: [r2(door.x), r2(door.y)],
            households,
            occupants,
            color,
            roof_color,
            party_wall: false,
            stilts,
            form_params,
            seed: self.rng.next_u64() >> 12,
            wall_material,
            roof_material,
            era: self.rs.era.clone(),
            region: self.rs.region.clone(),
            district: String::new(),
            jobs: self.rs.jobs.estimate(key, &bt.category, &bt.occupancy, o.area() * floors.max(1) as f32),
            lot: None,
            sign_rgb: [0.0; 3],
            obb: o,
        })
    }

    fn footprint(&mut self, bt: &BuildingType, scale: f32) -> (f32, f32) {
        let area = self.rng.range(bt.area_m2) * scale;
        let aspect = self.rng.range(bt.aspect).clamp(0.05, 4.0);
        if bt.footprint == "round" {
            let d = (area / std::f32::consts::FRAC_PI_4 * aspect.max(0.5)).sqrt();
            return (d, d / aspect.max(0.5));
        }
        let w = (area * aspect).sqrt();
        (w, area / w)
    }

    fn candidates(&mut self, placement: &str, centre: Vec2, radius: f32, d: f32) -> Vec<(Vec2, f32)> {
        // (position of the footprint centre, heading); front faces the road
        let mut c = vec![];
        let road_pts = |s: &Self, filter: &dyn Fn(&Road) -> bool| -> Vec<(Vec2, Vec2, f32)> {
            let mut v = vec![];
            for r in s.plan.roads.iter().filter(|r| filter(r)) {
                let pts = r.xz();
                let len = geom::poly_len(&pts);
                let mut t = 6.0;
                while t < len {
                    let (p, tan) = geom::poly_at(&pts, t);
                    v.push((p, tan, r.width_m));
                    t += 12.0;
                }
            }
            v
        };
        let off = |p: Vec2, tan: Vec2, w: f32, side: f32| -> (Vec2, f32) {
            let n = Vec2::new(-tan.y, tan.x) * side;
            let setback = 2.0;
            (p + n * (w * 0.5 + setback + d * 0.5 + 0.6), geom::seg_angle(n))
        };
        let art = self.rs.roads.arterial_class.clone();
        match placement {
            "centre" => {
                if let Some(s) = self.plan.squares.first() {
                    let sc = Vec2::from(s.centre);
                    let rr = s.size[0].max(s.size[1]) * 0.5;
                    for k in 0..32 {
                        let a = k as f32 / 32.0 * std::f32::consts::TAU;
                        let dir = Vec2::from_angle(a);
                        c.push((sc + dir * (rr + d * 0.5 + 3.0), geom::seg_angle(dir)));
                    }
                }
                let mut v = road_pts(self, &|_| true);
                v.sort_by(|a, b| a.0.distance(centre).partial_cmp(&b.0.distance(centre)).unwrap());
                for (p, t, w) in v.into_iter().take(200) {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
            "main_street" => {
                let mut v = road_pts(self, &|r: &Road| r.class == art && r.role != "exit" || r.role == "main_street" || r.role == "grid" && r.class == art);
                v.extend(road_pts(self, &|r: &Road| r.class == art));
                v.retain(|(p, _, _)| p.distance(centre) < radius);
                self.shuffle(&mut v);
                for (p, t, w) in v {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
            "edge" => {
                let mut v = road_pts(self, &|_| true);
                v.retain(|(p, _, _)| (radius * 0.55..radius * 1.15).contains(&p.distance(centre)));
                self.shuffle(&mut v);
                for (p, t, w) in v {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
            "waterfront" | "waterside" => {
                let mut v = road_pts(self, &|_| true);
                v.retain(|(p, _, _)| p.distance(centre) < radius * 1.3);
                if placement == "waterside" {
                    v.retain(|(p, _, _)| self.water_distance(*p) < WATERSIDE_M);
                }
                v.sort_by(|a, b| self.water_distance(a.0).partial_cmp(&self.water_distance(b.0)).unwrap());
                for (p, t, w) in v.into_iter().take(300) {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
            "high_ground" => {
                let mut pts = vec![];
                for k in 0..400 {
                    let a = k as f32 * 2.399_963;
                    let rr = radius * 1.1 * ((k as f32 + 0.5) / 400.0).sqrt();
                    let p = centre + Vec2::from_angle(a) * rr;
                    pts.push((self.g.height(p.x, p.y), p));
                }
                pts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
                for (_, p) in pts.into_iter().take(80) {
                    let ang = match self.nearest_road(p) {
                        Some((_, _, q, _)) => geom::seg_angle((p - q).normalize_or_zero()),
                        None => 0.0,
                    };
                    c.push((p, ang));
                }
            }
            "outside_wall" | "outside" => {
                let mut v = road_pts(self, &|_| true);
                v.retain(|(p, _, _)| (radius * 1.05..radius * 1.9).contains(&p.distance(centre)));
                self.shuffle(&mut v);
                for (p, t, w) in v {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
            _ => {
                let mut v = road_pts(self, &|_| true);
                v.retain(|(p, _, _)| p.distance(centre) < radius);
                self.shuffle(&mut v);
                for (p, t, w) in v {
                    c.push(off(p, t, w, 1.0));
                    c.push(off(p, t, w, -1.0));
                }
            }
        }
        c
    }

    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.rng.int(0, i as i64) as usize;
            v.swap(i, j);
        }
    }

    /// Civic buildings and landmarks, each where its rule says.
    fn big_buildings(&mut self, centre: Vec2, radius: f32, pop: u32) {
        let mut list: Vec<(String, String, bool)> = vec![];
        for l in self.rs.landmarks.clone() {
            if pop < l.min_population || !(l.wealth.is_empty() || l.wealth.contains(&self.rs.wealth)) {
                continue;
            }
            if !self.rng.chance(l.chance) {
                continue;
            }
            let n = (1.0 + (pop as f32 / l.min_population.max(1) as f32).log2().max(0.0)).floor() as u32;
            for _ in 0..n.clamp(1, l.max.max(1)) {
                list.push((l.building.clone(), l.placement.clone(), true));
            }
        }
        for c in self.rs.civic.clone() {
            if pop < c.min_population {
                continue;
            }
            let extra = if c.per_population > 0 { (pop - c.min_population) / c.per_population } else { 0 };
            for _ in 0..(1 + extra).min(c.max.max(1)) {
                list.push((c.building.clone(), c.placement.clone(), false));
            }
        }
        // metro stations along the main roads
        let s = &self.rs.services;
        if s.metro_min_population > 0 && pop >= s.metro_min_population && self.rs.buildings.contains_key("metro_station") {
            let art_len: f32 = self.plan.roads.iter().filter(|r| r.class == self.rs.roads.arterial_class).map(|r| r.length_m.min(radius * 2.0)).sum();
            let n = (art_len / s.metro_station_spacing_m.max(200.0)).ceil() as u32;
            for _ in 0..n.min(40) {
                list.push(("metro_station".into(), "main_street".into(), false));
            }
        }
        // biggest first, so they get the good spots
        list.sort_by(|a, b| {
            let ar = self.rs.buildings.get(&a.0).map(|x| x.area_m2[1]).unwrap_or(0.0);
            let br = self.rs.buildings.get(&b.0).map(|x| x.area_m2[1]).unwrap_or(0.0);
            br.partial_cmp(&ar).unwrap().then(b.2.cmp(&a.2))
        });
        let mut placed: BTreeMap<String, u32> = BTreeMap::new();
        for (key, placement, landmark) in list {
            let Some(bt) = self.rs.buildings.get(&key).cloned() else { continue };
            if let Some(rw) = bt.form_params.get("runway_m").copied() {
                if self.place_airfield(&key, &bt, centre, radius, rw) {
                    *placed.entry(key).or_default() += 1;
                }
                continue;
            }
            // a lighthouse, a marina or a watermill is nothing without its water: no water, no building
            if placement == "waterfront" && (matches!(bt.form.as_str(), "lighthouse" | "marina") || matches!(key.as_str(), "watermill" | "boathouse")) {
                if self.place_big(&key, &bt, "waterside", centre, radius, landmark, false) {
                    *placed.entry(key).or_default() += 1;
                }
                continue;
            }
            // where the rule wants it, else anywhere it fits, else on the edge of town
            let tries: Vec<&str> = [placement.as_str(), "any", "edge"].into_iter().fold(vec![], |mut v, p| {
                if !v.contains(&p) {
                    v.push(p);
                }
                v
            });
            // a sewage works wants room for its tanks and a prison for its wall; without, they still come
            let grounds = key == "prison" || !super::grounds::plant(&key, &self.rs.era).is_empty();
            if (grounds && tries.iter().any(|p| self.place_big(&key, &bt, p, centre, radius, landmark, true))) || tries.iter().any(|p| self.place_big(&key, &bt, p, centre, radius, landmark, false)) {
                *placed.entry(key).or_default() += 1;
            } else {
                self.plan.notes.push(format!("No room for a {} on this terrain.", bt.label.to_lowercase()));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_big(&mut self, key: &str, bt: &BuildingType, placement: &str, centre: Vec2, radius: f32, landmark: bool, roomy: bool) -> bool {
        for attempt in 0..3 {
            let scale = 1.0 - attempt as f32 * 0.25;
            let (w, d) = self.footprint(bt, scale);
            // set back from the road by what stands in front of it
            let back = if matches!(bt.form.as_str(), "stadium" | "arena") { 36.0 } else if roomy && key == "prison" { 23.0 } else { 0.0 };
            let cands = self.candidates(placement, centre, radius, d + back * 2.0);
            let gap = self.rs.layout.min_building_gap_m + bt.open_ground_m;
            for (p, ang) in cands.into_iter().take(600) {
                let o = obb_from(p, w, d, ang);
                if !self.free(&o, gap.max(2.0), None) {
                    continue;
                }
                if placement != "outside" && placement != "outside_wall" && placement != "edge" && !self.inside_wall(o.c) && self.wall_poly.len() > 2 {
                    continue;
                }
                if (placement == "outside" || placement == "outside_wall") && self.inside_wall(o.c) && self.wall_poly.len() > 2 {
                    continue;
                }
                // reachable: door near a road
                // (a stadium is entered through its main stand, a prison through the gate in its wall)
                let stand = matches!(bt.form.as_str(), "stadium" | "arena").then(|| self.main_stand(&o)).flatten();
                let yard = (key == "prison").then(|| self.prison_yard(&o)).flatten();
                if roomy && if key == "prison" { yard.is_none() } else { self.plant_spots(key, &o).len() < 3 } {
                    continue;
                }
                let front = o.half.y + stand.as_ref().map_or(0.0, |s| s.half.y * 2.0 + 0.6) + yard.map_or(0.0, |out| out + 1.0);
                let door = o.to_world(Vec2::new(0.0, -front));
                let Some((_, dist, q, rw)) = self.nearest_road(door) else { continue };
                let (fmin, fmax) = (bt.floors[0], bt.floors[1].max(bt.floors[0]));
                let floors = if super::skyline::is_tall(bt) { super::skyline::storeys(self.rs, bt, o.c.distance(centre), radius, landmark, &mut self.rng) } else { self.rng.int(fmin as i64, fmax as i64) as u32 };
                let Some(site) = self.make_site(key, bt, o, "", None, landmark, floors, if bt.category == "residential" { households_per(bt) } else { 0 }) else { continue };
                if dist > rw * 0.5 + 30.0 {
                    // a drive to the nearest road
                    let lane = self.rs.roads.lane_class.clone();
                    let lw = self.rs.roads.classes.get(&lane).map(|c| c.total_width()).unwrap_or(3.0);
                    let start = o.to_world(Vec2::new(0.0, -front - lw * 0.5 - 1.0));
                    if self.add_road(&lane, &[start, q], "drive").is_none() {
                        continue;
                    }
                }
                self.plan.buildings.push(site);
                if let Some(b) = stand {
                    let floors = 2 + (o.half.y > 70.0) as u32;
                    let block = BuildingType { label: format!("{} main stand", bt.label), category: "civic".into(), form: "main_stand".into(), roof: "flat".into(), floor_height_m: 4.2, ..bt.clone() };
                    if let Some(site) = self.make_site(key, &block, b, "", None, false, floors, 0) {
                        self.plan.buildings.push(site);
                    }
                }
                self.lay_grounds(key, &o, yard);
                if bt.open_ground_m > 0.0 && (bt.form_params.contains_key("parking_spaces") || bt.category == "leisure") {
                    let lot = o.grow(bt.open_ground_m * 0.6);
                    let h = self.g.height(lot.c.x, lot.c.y);
                    self.plan.features.push(Feature { kind: "parking".into(), pos: [lot.c.x, h, lot.c.y], yaw_deg: deg(o.angle), size: [lot.half.x * 2.0, 0.05, lot.half.y * 2.0] });
                    self.grounds.push(lot);
                }
                return true;
            }
        }
        false
    }

    /// Where the block with the rooms of a stadium or arena stands (changing rooms, ticket hall, boxes, control room):
    /// against the middle of the front, where the outer wall of the bowl is all but straight.
    fn main_stand(&self, bowl: &Obb) -> Option<Obb> {
        let w = (bowl.half.x * 0.9).clamp(48.0, 96.0);
        let d = (2250.0 / w).clamp(20.0, 34.0);
        let o = Obb { c: bowl.to_world(Vec2::new(0.0, -bowl.half.y - d * 0.5 - 0.3)), half: Vec2::new(w, d) * 0.5, angle: bowl.angle };
        self.free(&o, 2.0, None).then_some(o)
    }

    /// How far out the wall round a prison can stand.
    fn prison_yard(&self, o: &Obb) -> Option<f32> {
        [20.0f32, 13.0, 9.0].into_iter().find(|out| {
            let yard = o.grow(*out);
            let (lo, hi, wet) = footprint_ground(self.g, &yard);
            !wet && hi - lo < 9.0 && self.free(&yard, 2.0, None)
        })
    }

    /// The tanks and beds a water or sewage works has room for: rows behind the building, then its sides.
    fn plant_spots(&self, key: &str, o: &Obb) -> Vec<(&'static str, Obb)> {
        let kinds = super::grounds::plant(key, &self.rs.era);
        if kinds.is_empty() {
            return vec![];
        }
        let mut spots = vec![];
        for row in 0..2 {
            for col in [0.0f32, 1.0, -1.0, 2.0, -2.0] {
                spots.push(Vec2::new(col * 28.0, o.half.y + 18.0 + row as f32 * 27.0));
            }
        }
        for side in [1.0f32, -1.0] {
            spots.push(Vec2::new(side * (o.half.x + 19.0), 0.0));
        }
        // (every spot takes the largest of them)
        let size = Vec2::new(25.0, 22.0) * 0.5;
        let good = spots.into_iter().map(|s| Obb { c: o.to_world(s), half: size, angle: o.angle }).filter(|b| {
            let (lo, hi, wet) = footprint_ground(self.g, b);
            !wet && lo > self.g.water_level() + 0.5 && hi - lo < 1.8 && self.free(b, 2.0, None)
        });
        kinds.iter().copied().zip(good).collect()
    }

    /// The tanks and beds behind a water or sewage works; the wall and corner towers round a prison.
    fn lay_grounds(&mut self, key: &str, o: &Obb, yard: Option<f32>) {
        use super::grounds;
        let yaw = deg(o.angle);
        for (kind, b) in self.plant_spots(key, o) {
            let [w, d] = grounds::footprint(kind);
            self.plan.features.push(Feature { kind: kind.into(), pos: [r2(b.c.x), self.g.height(b.c.x, b.c.y), r2(b.c.y)], yaw_deg: yaw, size: [w, 2.0, d] });
            self.grounds.push(b);
        }
        let Some(out) = yard else { return };
        let yard = o.grow(out);
        let gate = 4.5;
        let (hx, hz) = (yard.half.x, yard.half.y);
        for (a, b, turn) in [(Vec2::new(-hx, -hz), Vec2::new(-gate, -hz), 0.0), (Vec2::new(gate, -hz), Vec2::new(hx, -hz), 0.0), (Vec2::new(hx, -hz), Vec2::new(hx, hz), 90.0), (Vec2::new(-hx, hz), Vec2::new(hx, hz), 0.0), (Vec2::new(-hx, -hz), Vec2::new(-hx, hz), 90.0)] {
            let len = a.distance(b);
            let n = (len / grounds::WALL_PIECE_M).ceil().max(1.0);
            let half = (grounds::WALL_PIECE_M * 0.5).min(len * 0.5) / len;
            for i in 0..n as usize {
                // (whole pieces: where they do not come out even they overlap a little)
                let t = if n > 1.0 { half + (1.0 - 2.0 * half) * i as f32 / (n - 1.0) } else { 0.5 };
                let q = yard.to_world(a.lerp(b, t));
                self.plan.features.push(Feature { kind: "prison_wall".into(), pos: [r2(q.x), self.g.height(q.x, q.y), r2(q.y)], yaw_deg: yaw + turn, size: [grounds::WALL_PIECE_M, 5.4, 0.6] });
            }
        }
        for (x, z) in [(-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz)] {
            let q = yard.to_world(Vec2::new(x, z));
            self.plan.features.push(Feature { kind: "watch_tower".into(), pos: [r2(q.x), self.g.height(q.x, q.y), r2(q.y)], yaw_deg: yaw, size: [3.6, 9.1, 3.6] });
        }
        // the way from the gate to the door
        let q = o.to_world(Vec2::new(0.0, -o.half.y - out * 0.5));
        self.plan.features.push(Feature { kind: "apron".into(), pos: [r2(q.x), self.g.height(q.x, q.y), r2(q.y)], yaw_deg: yaw, size: [7.0, 0.1, out] });
        self.grounds.push(yard.grow(2.0));
    }

    /// Airfields need a long flat strip: search outside the town for one.
    fn place_airfield(&mut self, key: &str, bt: &BuildingType, centre: Vec2, radius: f32, len: f32) -> bool {
        let width = bt.form_params.get("runway_width_m").copied().unwrap_or(30.0);
        let gmax = self.rs.services.runway_max_grade_pct.max(0.5) / 100.0;
        let mut routes = 0;
        let wl = self.g.water_level();
        for k in 0..240 {
            let a = k as f32 * 2.399_963;
            let rr = radius * 1.15 + len * 0.55 + (k as f32 / 240.0) * (len * 1.2 + 1500.0);
            let c = centre + Vec2::from_angle(a) * rr;
            for h in 0..12 {
                let ang = h as f32 / 12.0 * std::f32::consts::PI;
                let dir = Vec2::from_angle(ang);
                let rw = Obb { c, half: Vec2::new(width * 0.5 + 40.0, len * 0.5 + 60.0), angle: geom::seg_angle(dir) };
                // flat enough end to end?
                let mut ok = true;
                let mut prev = None;
                let n = (len / 30.0) as i32;
                for i in 0..=n {
                    let p = c + dir * (i as f32 / n as f32 - 0.5) * len;
                    let hh = self.g.height(p.x, p.y);
                    if hh < wl + 1.0 {
                        ok = false;
                        break;
                    }
                    if let Some(pv) = prev {
                        if ((hh - pv) as f32).abs() / (len / n as f32) > gmax * 2.5 {
                            ok = false;
                            break;
                        }
                    }
                    prev = Some(hh);
                }
                if !ok {
                    continue;
                }
                let h0 = self.g.height((c - dir * len * 0.5).x, (c - dir * len * 0.5).y);
                let h1 = self.g.height((c + dir * len * 0.5).x, (c + dir * len * 0.5).y);
                if (h1 - h0).abs() / len > gmax || !self.free(&rw, 5.0, None) || rw.contains(centre) {
                    continue;
                }
                // the buildings stand between the runway and the town
                let side = Vec2::new(-dir.y, dir.x);
                let side = if side.dot(centre - c) < 0.0 { -side } else { side };
                // no stream through the runway, the apron or the ground between them
                let mut strips = vec![(c, len + 60.0, -width * 0.5 - 10.0, width * 0.5 + 10.0), (c, len * 0.4, width * 0.5 + 10.0, width * 0.5 + 125.0)];
                if bt.form_params.get("runways").copied().unwrap_or(1.0) >= 2.0 {
                    strips.push((c - side * (width + 300.0), len + 60.0, -width * 0.5 - 10.0, width * 0.5 + 10.0));
                }
                let step = 8.0;
                let wet = strips.iter().any(|&(m, long, from, to)| {
                    let (n, k) = ((long / step).ceil() as i32, ((to - from) / 20.0).ceil() as i32);
                    (0..=n).any(|i| {
                        (0..=k).any(|j| {
                            let q = m + dir * ((i as f32 / n as f32 - 0.5) * long) + side * (from + (to - from) * j as f32 / k as f32);
                            let (h, w) = self.g.height_water(q.x, q.y);
                            h < w + 0.5
                        })
                    })
                });
                if wet {
                    continue;
                }
                // terminal beside the runway's middle, its front to the town side
                let (tw, td) = self.footprint(bt, 1.0);
                let tc = c + side * (width * 0.5 + 40.0 + 90.0 + td * 0.5);
                let to = obb_from(tc, tw, td, geom::seg_angle(-side));
                if !self.free(&to, 10.0, None) {
                    continue;
                }
                let floors = bt.floors[0];
                let Some(site) = self.make_site(key, bt, to, "", None, true, floors, 0) else { continue };
                // the way to town leaves from in front of the door and goes round the building and the runways
                let main = self.rs.roads.arterial_class.clone();
                let hw = self.rs.roads.classes.get(&main).map_or(6.0, |c| c.width_m * 0.5);
                let start = to.to_world(Vec2::new(0.0, -to.half.y - hw - 3.0));
                let forecourt = to.to_world(Vec2::new(0.0, -to.half.y - hw - 28.0));
                let Some((_, _, q, _)) = self.nearest_road(forecourt) else { continue };
                let mut keep_off = vec![rw, to.grow(1.0)];
                if bt.form_params.get("runways").copied().unwrap_or(1.0) >= 2.0 {
                    keep_off.push(Obb { c: c - side * (width + 300.0), ..rw });
                }
                routes += 1;
                if routes > 12 {
                    self.plan.notes.push(format!("No way to town from the {} without crossing its runway.", bt.label.to_lowercase()));
                    return false;
                }
                let Some(id) = self.route_round(&main, [start, forecourt], q, "airport_access", &keep_off) else { continue };
                let way = self.plan.roads.iter().find(|r| r.id == id).unwrap();
                let (line, hw) = (way.xz(), way.width_m * 0.5);
                let clear = !line.windows(2).any(|w| keep_off.iter().any(|o| o.hits_segment(w[0], w[1], hw)));
                let joined = self.plan.roads.iter().any(|r| r.id != id && geom::dist_point_poly(line[line.len() - 1], &r.xz()).0 < 2.0);
                if !clear || !joined {
                    self.plan.roads.retain(|r| r.id != id);
                    continue;
                }
                let runway_y = (h0 + h1) * 0.5;
                self.plan.features.push(Feature { kind: "runway".into(), pos: [c.x, runway_y, c.y], yaw_deg: deg(geom::seg_angle(dir)), size: [width, 0.3, len] });
                if bt.form_params.get("runways").copied().unwrap_or(1.0) >= 2.0 {
                    let c2 = c - side * (width + 300.0);
                    self.plan.features.push(Feature { kind: "runway".into(), pos: [c2.x, runway_y, c2.y], yaw_deg: deg(geom::seg_angle(dir)), size: [width, 0.3, len] });
                }
                let apron = c + side * (width * 0.5 + 40.0 + 45.0);
                self.plan.features.push(Feature { kind: "apron".into(), pos: [apron.x, runway_y, apron.y], yaw_deg: deg(geom::seg_angle(dir)), size: [80.0, 0.2, len * 0.4] });
                self.plan.buildings.push(site);
                return true;
            }
        }
        self.plan.notes.push(format!("No flat strip of {:.0} m for the {} within reach.", len, bt.label.to_lowercase()));
        false
    }

    /// Every plot the streets offer, the best placed first (near the centre, main streets before side streets).
    fn street_plots(&mut self, centre: Vec2, radius: f32) -> Vec<Plot> {
        let l = self.rs.layout.clone();
        let art = self.rs.roads.arterial_class.clone();
        let mut order: Vec<usize> = (0..self.plan.roads.len()).collect();
        // corner plots go to the more important street
        order.sort_by_key(|&i| {
            let r = &self.plan.roads[i];
            (if r.class == art { 0 } else if r.class == self.rs.roads.street_class { 1 } else { 2 }, (geom::dist_point_poly(centre, &r.xz()).0) as i64)
        });
        let mut index = PlotIndex::default();
        let mut out: Vec<Plot> = vec![];
        let min_d = l.setback_front_m[1] + l.setback_rear_m + 6.0;
        let mut seq = 0usize;
        for i in order {
            let r = self.plan.roads[i].clone();
            let cls = self.rs.roads.classes.get(&r.class).cloned().unwrap_or_default();
            if !cls.frontage || r.role == "drive" || r.role == "airport_access" {
                continue;
            }
            let main = r.class == art;
            let pts = r.xz();
            let len = geom::poly_len(&pts);
            for side in [1.0f32, -1.0] {
                let mut s = 2.0;
                let mut f = self.rng.range(l.frontage_m) * if main { l.main_street_frontage_scale } else { 1.0 };
                let mut d = self.rng.range(l.depth_m);
                while s + f < len + 2.0 {
                    let (p, t) = geom::poly_at(&pts, s + f * 0.5);
                    let nrm = Vec2::new(-t.y, t.x) * side;
                    let front = p + nrm * (r.width_m * 0.5 + 0.5);
                    // a plot cut short by the street behind or a neighbour is still a plot, down to the depth a
                    // house and its yard need (as burgage plots were)
                    let mut fit = None;
                    for k in [1.0f32, 0.88, 0.75, 0.62, 0.5, 0.4, 0.3] {
                        let dk = d * k;
                        if k < 1.0 && dk < min_d {
                            break;
                        }
                        let o = obb_from(front + nrm * dk * 0.5, f, dk, geom::seg_angle(nrm));
                        if index.free(&o) && self.free(&o.grow(-0.05), 0.0, Some(r.id)) {
                            fit = Some((o, dk));
                            break;
                        }
                    }
                    let own = |o: &Obb| pts.windows(2).any(|w| o.grow(-0.3).hits_segment(w[0], w[1], r.width_m * 0.5));
                    let Some((o, dk)) = fit.filter(|(o, _)| o.c.distance(centre) < radius * 1.2 && !own(o) && self.g.height(front.x, front.y) > self.g.water_level() + 0.3) else {
                        // slide along to where the next one fits, so plots stand shoulder to shoulder
                        s += (f * 0.25).clamp(1.0, 4.0);
                        seq += 2;
                        continue;
                    };
                    seq += 1;
                    index.add(o);
                    out.push(Plot { id: 0, road: r.id, side: side as i32, seq, main_street: main, tier: String::new(), centre: [r2(o.c.x), r2(o.c.y)], size: [r2(f), r2(dk)], angle_deg: deg(o.angle), used: false, obb: o, score: BTreeMap::new() });
                    s += f;
                    f = self.rng.range(l.frontage_m) * if main { l.main_street_frontage_scale } else { 1.0 };
                    d = self.rng.range(l.depth_m);
                }
                seq += 1000;
            }
        }
        if l.alley_m > 0.0 {
            self.alley_plots(centre, radius, &mut index, &mut out);
        }
        // a town fills up from its centre, and along its main streets first
        let backs = self.rs.roads.pattern == "cul_de_sac";
        out.sort_by(|a, b| {
            // and behind its walls before anyone settles outside them
            // (a planned suburb turns its back on the main road: only the shops near its middle front it)
            let d = |p: &Plot| p.obb.c.distance(centre);
            let main = |p: &Plot| if !p.main_street { 1.0 } else if !backs || d(p) < 220.0 { 0.85 } else { 2.2 };
            let k = |p: &Plot| d(p) * main(p) * if self.inside_wall(p.obb.c) { 1.0 } else { 1.5 };
            k(a).total_cmp(&k(b))
        });
        for (i, p) in out.iter_mut().enumerate() {
            p.id = i;
        }
        self.score_plots(centre, radius, &mut out);
        out
    }

    /// What each plot offers.
    fn score_plots(&self, centre: Vec2, radius: f32, plots: &mut [Plot]) {
        let hs: Vec<f32> = plots.iter().map(|p| self.g.height(p.obb.c.x, p.obb.c.y)).collect();
        let (hmin, hmax) = hs.iter().fold((f32::MAX, f32::MIN), |a, h| (a.0.min(*h), a.1.max(*h)));
        let wl = self.g.water_level();
        for (p, h) in plots.iter_mut().zip(hs) {
            p.score.insert("centre".into(), 1.0 - (p.obb.c.distance(centre) / radius).min(1.0));
            p.score.insert("high_ground".into(), if hmax > hmin { (h - hmin) / (hmax - hmin) } else { 0.0 });
            p.score.insert("flood".into(), if h - wl < 3.0 { 1.0 } else { 0.0 });
            p.score.insert("main_street".into(), if p.main_street { 1.0 } else { 0.0 });
            p.score.insert("quiet".into(), if p.main_street { 0.0 } else { 1.0 });
            p.score.insert("water".into(), (-self.water_distance(p.obb.c) / 150.0).exp());
        }
    }

    /// Plots packed between the streets, each reached by an alley: pairs of small plots back
    /// to back on a grid, each facing the nearest street, kept clear of roads, plots and buildings.
    fn alley_plots(&mut self, centre: Vec2, radius: f32, index: &mut PlotIndex, out: &mut Vec<Plot>) {
        let l = self.rs.layout.clone();
        let f = (l.frontage_m[0] + l.frontage_m[1]) * 0.5;
        let d = (l.depth_m[0] + l.depth_m[1]) * 0.5;
        let a = l.alley_m.max(1.0);
        let (sx, sz) = (f + 0.2, 2.0 * d + a);
        let nx = (radius / sx).ceil() as i32 + 1;
        let nz = (radius / sz).ceil() as i32 + 1;
        let mut seq = 500_000usize;
        let wl = self.g.water_level();
        for j in -nz..=nz {
            for i in -nx..=nx {
                let p0 = centre + Vec2::new(i as f32 * sx, j as f32 * sz);
                if p0.distance(centre) > radius {
                    continue;
                }
                let Some((rid, _, _, _)) = self.nearest_road(p0) else { continue };
                for side in [-1.0f32, 1.0] {
                    // fronts on the alleys above and below the pair
                    // self-built rows are never quite straight
                    let c = p0 + Vec2::new(self.rng.range([-0.4, 0.4]), side * d * 0.5 + self.rng.range([-0.3, 0.3]));
                    let face = Vec2::new(0.0, -side); // the plot frame faces away from its front
                    let o = obb_from(c, f * 0.97, d * 0.97, geom::seg_angle(face) + self.rng.range([-0.07, 0.07]));
                    if !index.free(&o) || !self.free(&o.grow(-0.05), 0.0, None) || self.g.height(c.x, c.y) < wl + 0.3 {
                        continue;
                    }
                    seq += 2;
                    index.add(o);
                    out.push(Plot { id: 0, road: rid, side: side as i32, seq, main_street: false, tier: String::new(), centre: [r2(c.x), r2(c.y)], size: [r2(f), r2(d)], angle_deg: deg(o.angle), used: false, obb: o, score: BTreeMap::new() });
                }
            }
        }
    }

    /// Compounds round shared yards (cluster pattern), joined by paths.
    fn compounds(&mut self, centre: Vec2, radius: f32, households: u32) {
        let [cmin, cmax] = self.rs.layout.cluster_size;
        let cr = self.rs.layout.cluster_radius_m.max(6.0);
        let mut yards: Vec<Vec2> = vec![];
        let n_need = (households as f32 / ((cmin + cmax) as f32 * 0.5)).ceil() as usize;
        for k in 0..n_need * 30 {
            if yards.len() >= n_need {
                break;
            }
            let a = self.rng.f() * std::f32::consts::TAU;
            let rr = radius * (self.rng.f()).sqrt() * (1.0 + k as f32 / (n_need * 30) as f32);
            let p = centre + Vec2::from_angle(a) * rr;
            if yards.iter().any(|y| y.distance(p) < cr * 2.6) || self.plan.squares.iter().any(|s| s.obb.grow(cr).contains(p)) {
                continue;
            }
            let o = obb_from(p, cr * 2.0, cr * 2.0, 0.0);
            let (lo, hi, wet) = footprint_ground(self.g, &o);
            if wet || lo < self.g.water_level() + self.rs.site.flood_freeboard_m || hi - lo > allowed_relief(self.rs, cr, cr) * 1.5 {
                continue;
            }
            if !self.free(&o, 2.0, None) {
                continue;
            }
            yards.push(p);
        }
        // paths: each yard to the nearest of (centre, earlier yards)
        let path = self.rs.roads.path_class.clone();
        let mut joined = vec![self.plan.squares.first().map(|s| Vec2::from(s.centre)).unwrap_or(centre)];
        let mut order = yards.clone();
        order.sort_by(|a, b| a.distance(centre).partial_cmp(&b.distance(centre)).unwrap());
        for y in &order {
            let to = *joined.iter().min_by(|a, b| a.distance(*y).partial_cmp(&b.distance(*y)).unwrap()).unwrap();
            let start = *y + (to - *y).normalize_or_zero() * (cr + 1.5);
            let end = to + (*y - to).normalize_or_zero() * (cr * 0.5);
            self.add_road(&path, &[start, end], "path");
            joined.push(*y);
        }
        // each yard becomes a ring of plots facing it
        for (yi, y) in yards.iter().enumerate() {
            let n = self.rng.int(cmin as i64, cmax.max(cmin) as i64) as usize;
            for k in 0..n {
                let a = k as f32 / n as f32 * std::f32::consts::TAU + self.rng.f() * 0.3;
                let dir = Vec2::from_angle(a);
                let c = *y + dir * cr;
                let s = (cr * std::f32::consts::TAU / n as f32 * 0.8).clamp(5.0, 14.0);
                let o = obb_from(c, s, s, geom::seg_angle(dir));
                let id = self.plan.plots.len();
                self.plan.plots.push(Plot { id, road: usize::MAX, side: 0, seq: yi * 100 + k, main_street: false, tier: String::new(), centre: [r2(c.x), r2(c.y)], size: [r2(s), r2(s)], angle_deg: deg(o.angle), used: false, obb: o, score: BTreeMap::new() });
            }
            self.plan.squares.push(Square { kind: "yard".into(), centre: [r2(y.x), r2(y.y)], size: [r2(cr), r2(cr)], angle_deg: 0.0, obb: obb_from(*y, cr * 0.9, cr * 0.9, 0.0) });
        }
        for p in self.plan.plots.iter_mut() {
            p.score.insert("centre".into(), 1.0 - (p.obb.c.distance(centre) / radius).min(1.0));
        }
    }

    /// Homes for every household, richest first within fair shares. Returns the households left.
    fn housing(&mut self, households: u32) -> i64 {
        let tiers: Vec<String> = super::TIERS.iter().rev().map(|s| s.to_string()).collect();
        let mut left = households as i64;
        if self.plan.plots.is_empty() {
            return households as i64;
        }
        self.workplaces();
        let total_plots = if self.rs.district.workplaces.is_empty() { self.plan.plots.len() } else { self.plan.plots.iter().filter(|p| !p.used).count() };
        if total_plots == 0 {
            return households as i64;
        }
        let l = self.rs.layout.clone();
        // households per tier
        let mut want: BTreeMap<String, i64> = BTreeMap::new();
        for t in &tiers {
            let share = self.rs.wealth_mix.get(t).copied().unwrap_or(0.0);
            want.insert(t.clone(), (share * households as f32).round() as i64);
        }
        // each tier's fair share of the plots: the rich choose first but cannot take the plots
        // the rest of the town needs
        let mut need_t: BTreeMap<String, f32> = BTreeMap::new();
        for t in &tiers {
            let Some(mix) = self.rs.housing.get(t) else { continue };
            let tot: f32 = mix.values().sum::<f32>().max(1e-6);
            let take = self.rs.tiers.get(t).map(|tr| tr.plot_scale.round().max(1.0)).unwrap_or(1.0);
            let mut plots_per_hh = 0.0;
            for (b, w) in mix {
                if let Some(bt) = self.rs.buildings.get(b) {
                    plots_per_hh += w / tot * take.max(plots_for(self.rs, bt) as f32) / households_per(bt).max(1) as f32;
                }
            }
            need_t.insert(t.clone(), want[t] as f32 * plots_per_hh);
        }
        let need_sum: f32 = need_t.values().sum::<f32>().max(1e-6);
        let scale = (total_plots as f32 / need_sum).min(1.0);
        for t in &tiers {
            let tr = self.rs.tiers.get(t).cloned().unwrap_or_default();
            let mut hh_left = want[t];
            if hh_left <= 0 {
                continue;
            }
            let mut plot_budget = (need_t.get(t).copied().unwrap_or(0.0) * scale).ceil() as i64 + 1;
            let Some(mix) = self.rs.housing.get(t).cloned() else { continue };
            let items: Vec<(String, f32)> = mix.into_iter().collect();
            // rank free plots by what this tier wants
            let mut ranked: Vec<(f32, usize)> = self.plan.plots.iter().filter(|p| !p.used).map(|p| {
                let mut s = 0.0;
                for (k, w) in &tr.prefers {
                    s += w * p.score.get(k).copied().unwrap_or(0.0);
                }
                (s, p.id)
            }).collect();
            for r in ranked.iter_mut() {
                r.0 += self.rng.f() * 0.25;
            }
            ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            for (_, pid) in ranked {
                if hh_left <= 0 || left <= 0 || plot_budget <= 0 {
                    break;
                }
                if self.plan.plots[pid].used {
                    continue;
                }
                // rich households take neighbouring plots too, and so do blocks of flats
                let Some(first) = self.rng.weighted(&items).map(|s| s.to_string()) else { break };
                let joined = self.rs.buildings.get(&first).map(|bt| plots_for(self.rs, bt)).unwrap_or(1);
                let take = (tr.plot_scale.round().max(1.0) as usize).max(joined);
                let (o, taken) = self.join_plots(pid, take);
                if let Some(site) = self.try_house(&items, Some(first), o, t, pid, &tr, &l) {
                    hh_left -= site.households as i64;
                    left -= site.households as i64;
                    plot_budget -= taken.len() as i64;
                    for q in &taken {
                        self.plan.plots[*q].used = true;
                        self.plan.plots[*q].tier = t.clone();
                    }
                    self.plan.buildings.push(site);
                }
            }
        }
        // whoever is still unhoused takes what is left
        if left > 0 {
            let poorest = tiers.iter().rev().find(|t| self.rs.housing.get(*t).map(|m| !m.is_empty()).unwrap_or(false)).cloned();
            if let Some(t) = poorest {
                let tr = self.rs.tiers.get(&t).cloned().unwrap_or_default();
                let items: Vec<(String, f32)> = self.rs.housing[&t].clone().into_iter().collect();
                let free: Vec<usize> = self.plan.plots.iter().filter(|p| !p.used).map(|p| p.id).collect();
                for pid in free {
                    if left <= 0 {
                        break;
                    }
                    let o = self.plan.plots[pid].obb;
                    if let Some(site) = self.try_house(&items, None, o, &t, pid, &tr, &l) {
                        left -= site.households as i64;
                        self.plan.plots[pid].used = true;
                        self.plan.plots[pid].tier = t.clone();
                        self.plan.buildings.push(site);
                    }
                }
            }
        }
        let without_lodgers = left;
        // still short: households share houses (lodgers, tenements, subdivided homes), at most
        // doubling up, poorest homes first, as crowded towns always have
        if left > 0 {
            let mut homes: Vec<usize> = (0..self.plan.buildings.len()).filter(|&i| self.plan.buildings[i].households > 0 && matches!(self.plan.buildings[i].tier.as_str(), "poor" | "working" | "middle")).collect();
            let rank = |t: &str| super::TIERS.iter().position(|x| *x == t).unwrap_or(0);
            homes.sort_by_key(|&i| rank(&self.plan.buildings[i].tier));
            let mut shared = 0i64;
            'fill: for _ in 0..2 {
                for &i in &homes {
                    if left <= 0 {
                        break 'fill;
                    }
                    let base = self.rs.buildings.get(&self.plan.buildings[i].building).map(households_per).unwrap_or(1).max(1);
                    let b = &mut self.plan.buildings[i];
                    let cap = base * 2;
                    if b.households < cap {
                        b.households += 1;
                        b.occupants += self.rs.population.household_size.round() as u32;
                        left -= 1;
                        shared += 1;
                    }
                }
            }
            if shared > 0 {
                self.plan.notes.push(format!("{shared} households share a house with another (lodgers and subdivided homes)."));
            }
        }
        if std::env::var_os("ARCH_DEBUG").is_some() {
            let used = self.plan.plots.iter().filter(|p| p.used).count();
            eprintln!("housing: {} plots, {used} used, {left} households left, want {:?}", self.plan.plots.len(), want);
        }
        if left > 0 {
            self.plan.notes.push(format!("{left} households could not be housed on the buildable land in this radius."));
        }
        self.plan.plots.retain(|p| p.used);
        // what the plots alone could not house (lodgers are the last resort, not the plan)
        without_lodgers
    }

    /// A home of the tier's mix on a plot: the type the dice pick first, then the others from
    /// smallest up, and last with a smaller back yard and fuller plot (as crowded towns build).
    #[allow(clippy::too_many_arguments)]
    /// A plot and up to `take - 1` free neighbours along the same side of its street, as one lot.
    fn join_plots(&self, pid: usize, take: usize) -> (Obb, Vec<usize>) {
        let mut o = self.plan.plots[pid].obb;
        let mut taken = vec![pid];
        if take > 1 {
            let (road, side, seq) = (self.plan.plots[pid].road, self.plan.plots[pid].side, self.plan.plots[pid].seq);
            for k in 1..take {
                if let Some(q) = self.plan.plots.iter().find(|q| !q.used && q.road == road && q.side == side && q.seq == seq + k) {
                    let a = o.to_local(q.obb.c);
                    if a.y.abs() < 1.0 {
                        let lo = (-o.half.x).min(a.x - q.obb.half.x);
                        let hi = o.half.x.max(a.x + q.obb.half.x);
                        let nc = o.to_world(Vec2::new((lo + hi) * 0.5, 0.0));
                        o = Obb { c: nc, half: Vec2::new((hi - lo) * 0.5, o.half.y.max(q.obb.half.y)), angle: o.angle };
                        taken.push(q.id);
                    }
                }
            }
        }
        (o, taken)
    }

    /// City districts: workplaces (offices, shops, warehouses, hangars...) take their share of the plots before
    /// the homes, the plots they like best first. Their buildings house nobody (a shop house keeps its flat).
    fn workplaces(&mut self) {
        let d = self.rs.district.clone();
        let items: Vec<(String, f32)> = d.workplaces.iter().filter(|(k, w)| **w > 0.0 && self.rs.buildings.contains_key(*k)).map(|(k, w)| (k.clone(), *w)).collect();
        if items.is_empty() || d.workplace_share <= 0.0 {
            return;
        }
        let tier = if d.tier.is_empty() { self.rs.wealth.clone() } else { d.tier.clone() };
        let tr = self.rs.tiers.get(&tier).cloned().unwrap_or_default();
        let l = self.rs.layout.clone();
        let free: Vec<usize> = self.plan.plots.iter().filter(|p| !p.used).map(|p| p.id).collect();
        let mut budget = (free.len() as f32 * d.workplace_share.clamp(0.0, 0.95)).round() as i64;
        let mut ranked: Vec<(f32, usize)> = free
            .iter()
            .map(|&pid| {
                let p = &self.plan.plots[pid];
                let s: f32 = d.prefers.iter().map(|(k, w)| w * p.score.get(k).copied().unwrap_or(0.0)).sum();
                (s, pid)
            })
            .collect();
        for r in ranked.iter_mut() {
            r.0 += self.rng.f() * 0.25;
        }
        ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let mut placed = 0u32;
        for (_, pid) in ranked {
            if budget <= 0 {
                break;
            }
            if self.plan.plots[pid].used {
                continue;
            }
            if d.max_workplaces > 0 && placed >= d.max_workplaces {
                break;
            }
            // the kind drawn, else one more draw: falling back to whatever fits would fill a district with its
            // smallest workplace (a petrol station on every plot)
            let mut got = None;
            for _ in 0..2 {
                let Some(first) = self.rng.weighted(&items).map(|s| s.to_string()) else { break };
                let take = self.rs.buildings.get(&first).map(|bt| plots_for(self.rs, bt)).unwrap_or(1);
                let (o, taken) = self.join_plots(pid, take);
                let w = items.iter().find(|(k, _)| *k == first).map(|x| x.1).unwrap_or(1.0);
                if let Some(site) = self.try_house(&[(first.clone(), w)], Some(first), o, &tier, pid, &tr, &l) {
                    got = Some((site, taken));
                    break;
                }
            }
            if let Some((mut site, taken)) = got {
                placed += 1;
                if site.category != "residential" && site.building != "shop_house" {
                    site.households = 0;
                    if let Some(bt) = self.rs.buildings.get(&site.building) {
                        site.occupants = if bt.m2_per_occupant > 0.0 { (site.size[0] * site.size[1] * site.floors as f32 / bt.m2_per_occupant) as u32 } else { 0 };
                    }
                }
                budget -= taken.len() as i64;
                for q in &taken {
                    self.plan.plots[*q].used = true;
                    self.plan.plots[*q].tier = tier.clone();
                }
                self.plan.buildings.push(site);
            }
        }
    }

    fn try_house(&mut self, items: &[(String, f32)], first: Option<String>, o: Obb, tier: &str, pid: usize, tr: &super::rules::TierRules, l: &super::rules::LayoutRules) -> Option<Site> {
        let first = match first {
            Some(f) => f,
            None => self.rng.weighted(items).map(|s| s.to_string())?,
        };
        let mut keys: Vec<String> = items.iter().map(|(k, _)| k.clone()).filter(|k| *k != first && self.rs.buildings.contains_key(k)).collect();
        keys.sort_by(|a, b| self.rs.buildings[a].area_m2[0].partial_cmp(&self.rs.buildings[b].area_m2[0]).unwrap());
        keys.insert(0, first);
        for relaxed in [false, true] {
            for key in &keys {
                let Some(bt) = self.rs.buildings.get(key).cloned() else { continue };
                if let Some(site) = self.house_on(key, &bt, o, tier, pid, tr, l, relaxed) {
                    return Some(site);
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn house_on(&mut self, key: &str, bt: &BuildingType, plot: Obb, tier: &str, pid: usize, tr: &super::rules::TierRules, l: &super::rules::LayoutRules, relaxed: bool) -> Option<Site> {
        let front = self.rng.range(l.setback_front_m);
        let side = if l.party_walls { 0.0 } else { l.setback_side_m };
        let aw = plot.half.x * 2.0 - 2.0 * side;
        let (mut w, mut d) = self.footprint(bt, tr.house_scale);
        // a short plot keeps a smaller yard
        let rear = if relaxed { l.setback_rear_m.min((plot.half.y * 2.0 - front - d).max(l.setback_rear_m.min(3.0))) } else { l.setback_rear_m };
        let ad = plot.half.y * 2.0 - front - rear;
        if aw < 3.0 || ad < 3.0 {
            if std::env::var("ARCH_DEBUG").as_deref() == Ok("2") { eprintln!("house_fail {} {}", key, "small_plot"); }
            return None;
        }
        if l.party_walls && bt.category == "residential" && bt.plan != "single" {
            w = aw;
        }
        w = w.min(aw);
        d = d.min(ad);
        let cap = if relaxed { l.max_coverage.max(0.7) } else { l.max_coverage } * plot.area();
        if w * d > cap {
            let f = (cap / (w * d)).sqrt();
            w *= f;
            d *= f;
        }
        if w * d < bt.area_m2[0] * 0.55 || w < 3.0 || d < 3.0 {
            if std::env::var("ARCH_DEBUG").as_deref() == Ok("2") { eprintln!("house_fail {} {}", key, "too_small"); }
            return None;
        }
        let local = Vec2::new(0.0, -plot.half.y + front + d * 0.5);
        let o = obb_from(plot.to_world(local), w, d, plot.angle);
        let gap = if l.party_walls { 0.0 } else { self.rs.layout.min_building_gap_m };
        // its own street is checked on its own: the front may sit on the plot line, which
        // follows the street only approximately where it bends
        let road = self.plan.plots[pid].road;
        let own = self.plan.roads.iter().find(|r| r.id == road).map(|r| (r.xz(), r.width_m * 0.5));
        if let Some((pts, hw)) = &own {
            if pts.windows(2).any(|w| o.grow(-0.3).hits_segment(w[0], w[1], *hw)) {
                return None;
            }
        }
        if !self.free_except_party(&o, gap, l.party_walls, Some(road)) {
            if std::env::var("ARCH_DEBUG").as_deref() == Ok("2") { eprintln!("house_fail {} {}", key, self.blocker(&o, gap, Some(road)).unwrap_or("party")); }
            return None;
        }
        let floors = if super::skyline::is_tall(bt) {
            super::skyline::storeys(self.rs, bt, o.c.distance(Vec2::from(self.plan.centre)), self.plan.radius_m, false, &mut self.rng)
        } else {
            (self.rng.int(bt.floors[0] as i64, bt.floors[1].max(bt.floors[0]) as i64) + tr.extra_floors as i64).clamp(1, (bt.floors[1] + 1) as i64) as u32
        };
        let hh = households_per(bt).max(1) * if bt.occupancy == "none" { floors.max(1) / bt.floors[0].max(1) } else { 1 }.max(1);
        let Some(mut site) = self.make_site(key, bt, o, tier, Some(pid), false, floors, hh) else {
            if std::env::var("ARCH_DEBUG").as_deref() == Ok("2") { eprintln!("house_fail {} {}", key, "site"); }
            return None;
        };
        site.party_wall = l.party_walls && side == 0.0;
        site.lot = Some(plot);
        Some(site)
    }

    fn free_except_party(&self, o: &Obb, gap: f32, party: bool, ignore_road: Option<usize>) -> bool {
        if party {
            // terraces may touch side by side but not overlap
            let shrunk = Obb { c: o.c, half: o.half - Vec2::new(0.05, 0.05), angle: o.angle };
            self.free(&shrunk, 0.0, ignore_road)
        } else {
            self.free(o, gap, ignore_road)
        }
    }

    fn water_points(&mut self) {
        let s = self.rs.services.clone();
        if s.water_walk_m <= 0.0 {
            return;
        }
        let kind = match s.water.as_str() {
            "aqueduct" => "fountain",
            "standpipe" => "standpipe",
            "river" => "well",
            _ => "well",
        };
        let homes: Vec<Vec2> = self.plan.buildings.iter().filter(|b| b.households > 0).map(|b| Vec2::from(b.door)).collect();
        let mut points: Vec<Vec2> = vec![];
        if let Some(sq) = self.plan.squares.first() {
            points.push(Vec2::from(sq.centre));
        }
        for h in &homes {
            // a river close enough counts as the water point
            if s.water == "river" && self.water_distance(*h) <= s.water_walk_m {
                continue;
            }
            if points.iter().any(|p| p.distance(*h) <= s.water_walk_m * 0.95) {
                continue;
            }
            if let Some((_, _, q, w)) = self.nearest_road(*h) {
                let dir = (*h - q).normalize_or_zero();
                let p = q + dir * (w * 0.5 + 0.8);
                if p.distance(*h) <= s.water_walk_m * 0.95 {
                    points.push(p);
                    continue;
                }
            }
            points.push(*h + Vec2::new(2.0, 0.0));
        }
        let need = (self.plan.population as f32 / s.people_per_water_point.max(1.0)).ceil() as usize;
        let mut extra = need.saturating_sub(points.len());
        let roads: Vec<Vec<Vec2>> = self.plan.roads.iter().filter(|r| r.role != "exit").map(|r| r.xz()).collect();
        'outer: for r in roads {
            let len = geom::poly_len(&r);
            let mut t = 40.0;
            while t < len {
                if extra == 0 {
                    break 'outer;
                }
                let (p, _) = geom::poly_at(&r, t);
                if points.iter().all(|q| q.distance(p) > 40.0) {
                    points.push(p);
                    extra -= 1;
                }
                t += 60.0;
            }
        }
        for (i, p) in points.into_iter().enumerate() {
            // (the one on the square stands in its middle, if that is not somebody's doorstep)
            let open = i == 0 && !self.plan.squares.is_empty() && self.plan.buildings.iter().all(|b| Vec2::from(b.door).distance(p) > 4.0);
            let p = if open { p } else { self.beside_street(p) };
            let h = self.g.height(p.x, p.y);
            self.plan.features.push(Feature { kind: kind.into(), pos: [p.x, h, p.y], yaw_deg: 0.0, size: [1.6, 1.2, 1.6] });
        }
    }

    /// The place at the edge of the street nearest to `p` that is not in front of someone's door, in a house or in
    /// the way of the traffic.
    fn beside_street(&self, p: Vec2) -> Vec2 {
        let Some((_, _, q, _)) = self.nearest_road(p) else { return p };
        let clear = |c: Vec2| self.plan.buildings.iter().all(|b| Vec2::from(b.door).distance(c) > 4.0 && !b.obb.grow(1.4).contains(c)) && self.plan.roads.iter().all(|r| geom::dist_point_poly(c, &r.xz()).0 > r.width_m * 0.5 + 0.4);
        let mut best: Option<(f32, Vec2)> = None;
        for r in &self.plan.roads {
            let line = r.xz();
            if geom::dist_point_poly(q, &line).0 > 30.0 {
                continue;
            }
            let len = geom::poly_len(&line);
            let mut t = 2.0;
            while t < len {
                let (c, tan) = geom::poly_at(&line, t);
                t += 2.0;
                if c.distance(p) > 45.0 {
                    continue;
                }
                for side in [-1.0f32, 1.0] {
                    let s = c + tan.perp() * side * (r.width_m * 0.5 + 0.9);
                    let d = s.distance(p);
                    if best.is_none_or(|b| d < b.0) && clear(s) {
                        best = Some((d, s));
                    }
                }
            }
        }
        best.map_or(p, |b| b.1)
    }

    fn services(&mut self, centre: Vec2, radius: f32, _pop: u32) {
        self.water_points();
        let s = self.rs.services.clone();
        let art = self.rs.roads.arterial_class.clone();
        let along = |me: &mut Self, kind: &str, spacing: f32, only_art: bool, size: [f32; 3]| {
            if spacing <= 0.0 {
                return;
            }
            let roads: Vec<_> = me.plan.roads.iter().filter(|r| (!only_art || r.class == art) && r.role != "path").map(|r| (r.id, r.xz(), r.width_m, r.drawn_sidewalk())).collect();
            // every road with the box round it: nothing stands in the lanes or on the pavement of another street
            let all: Vec<(usize, Vec<Vec2>, f32, Vec2, Vec2)> = me
                .plan
                .roads
                .iter()
                .map(|r| {
                    let l = r.xz();
                    let reach = r.width_m * 0.5 + 0.3;
                    let (lo, hi) = l.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
                    (r.id, l, reach, lo - reach, hi + reach)
                })
                .collect();
            // (a hydrant on the pavement stays out of the rounded corner as well)
            let round = if kind == "hydrant" { 3.0 } else { 0.0 };
            let clear = |id: usize, q: Vec2| all.iter().all(|(k, l, reach, lo, hi)| *k == id || q.cmplt(*lo - round).any() || q.cmpgt(*hi + round).any() || geom::dist_point_poly(q, l).0 > *reach + round);
            let mut flip = 1.0;
            for (id, pts, w, walk) in roads {
                let len = geom::poly_len(&pts);
                // hydrants stand on the pavement, just behind the kerb; the rest at its back
                let off = if kind == "hydrant" && walk > 0.0 { w * 0.5 - walk + HYDRANT_KERB_M.min(walk * 0.5) } else { w * 0.5 + 0.6 };
                let place = |t: f32, flip: f32| {
                    let (p, tan) = geom::poly_at(&pts, t);
                    let n = Vec2::new(-tan.y, tan.x) * flip;
                    (p, n, p + n * off)
                };
                let mut t = spacing * 0.5;
                while t < len {
                    let mut at = t;
                    t += spacing;
                    // a bus needs its length of kerb: not in the mouth of a side street
                    if kind == "bus_stop" {
                        let free = |t: f32| {
                            let p = geom::poly_at(&pts, t).0;
                            t > 14.0 && t < len - 14.0 && me.plan.roads.iter().filter(|r| r.id != id && r.role != "path").all(|r| geom::dist_point_poly(p, &r.xz()).0 > r.width_m * 0.5 + 13.0)
                        };
                        let near = [0.0f32, 8.0, -8.0, 16.0, -16.0, 24.0, -24.0, 32.0, -32.0].into_iter().map(|d| at + d).find(|t| free(*t));
                        at = near.unwrap_or(at);
                    }
                    // in the mouth of another street: further along, or not at all
                    let room = (0..=16).map(|k| at + if k % 2 == 0 { k as f32 } else { -(k as f32) - 1.0 }).find(|t| (0.0..=len).contains(t) && clear(id, place(*t, flip).2));
                    let Some(at) = room else {
                        flip = -flip;
                        continue;
                    };
                    let (p, n, q) = place(at, flip);
                    if p.distance(centre) > radius * 1.05 {
                        continue;
                    }
                    flip = -flip;
                    let h = me.g.height(q.x, q.y);
                    if h < me.g.water_level() {
                        continue;
                    }
                    // (a lamp's arm is at its +z and reaches over the road; everything else has its back there)
                    let face = if kind == "street_light" { -n } else { n };
                    me.plan.features.push(Feature { kind: kind.into(), pos: [q.x, h, q.y], yaw_deg: deg(geom::seg_angle(face)), size });
                }
            }
        };
        along(self, "street_light", s.street_light_spacing_m, false, [0.3, 7.0, 0.3]);
        along(self, "hydrant", s.hydrant_spacing_m, false, [0.3, 0.8, 0.3]);
        along(self, "bus_stop", s.bus_stop_spacing_m, true, [3.0, 2.6, 1.5]);
        // the square's centrepiece
        if let Some(sq) = self.plan.squares.first().cloned() {
            let c = Vec2::from(sq.centre);
            let h = self.g.height(c.x, c.y);
            let kind = match sq.kind.as_str() {
                "market_square" => "market_cross",
                "forum" => "statue",
                "plaza" => "fountain",
                "green" => "tree",
                "compound_yard" => "fire_pit",
                _ => "",
            };
            if !kind.is_empty() {
                self.plan.features.push(Feature { kind: kind.into(), pos: [c.x, h, c.y], yaw_deg: 0.0, size: [3.0, 3.5, 3.0] });
            }
            if sq.kind == "market_square" || sq.kind == "forum" {
                for k in 0..6 {
                    let a = k as f32 / 6.0 * std::f32::consts::TAU;
                    let p = c + Vec2::from_angle(a) * sq.size[0].min(sq.size[1]) * 0.32;
                    self.plan.features.push(Feature { kind: "market_stall".into(), pos: [p.x, self.g.height(p.x, p.y), p.y], yaw_deg: deg(a), size: [2.5, 2.2, 1.5] });
                }
            }
        }
        // cemetery by the edge
        if s.cemetery && self.plan.population > 60 {
            let size = (self.plan.population as f32 * 0.4).sqrt().clamp(15.0, 120.0);
            for (p, ang) in self.candidates("edge", centre, radius, size) {
                let o = obb_from(p, size, size, ang);
                if self.free(&o, 3.0, None) {
                    let (lo, hi, wet) = footprint_ground(self.g, &o);
                    if !wet && hi - lo < size * 0.15 && !over_a_cliff(|q| self.g.height(q.x, q.y), &o) {
                        self.plan.features.push(Feature { kind: "cemetery".into(), pos: [p.x, lo, p.y], yaw_deg: deg(ang), size: [size, 0.1, size] });
                        self.plan.fields.push(Field { kind: "cemetery".into(), centre: [r2(p.x), r2(p.y)], size: [r2(size), r2(size)], angle_deg: deg(ang), obb: o });
                        break;
                    }
                }
            }
        }
    }

    fn fields(&mut self, centre: Vec2, radius: f32, pop: u32, land: &dyn Ground) {
        let s = self.rs.services.clone();
        if s.farmland_ha_per_person <= 0.0 {
            return;
        }
        let want = pop as f32 * s.farmland_ha_per_person * 10_000.0;
        let (fw, fd, max_slope) = match s.farmland.as_str() {
            "strips" => (22.0, 200.0, 8.0),
            "open_field" => (90.0, 140.0, 8.0),
            "gardens" => (25.0, 35.0, 10.0),
            "grid" => (100.0, 100.0, 6.0),
            "terraces" => (14.0, 80.0, 25.0),
            "paddies" => (35.0, 50.0, 3.0),
            _ => (60.0, 80.0, 8.0),
        };
        let mut got = 0.0;
        let start = radius * if self.wall_poly.is_empty() { 1.02 } else { 1.0 } + 10.0;
        let mut tries = 0;
        let wl = land.water_level();
        while got < want && tries < 6000 && self.plan.fields.len() < 400 {
            tries += 1;
            let a = self.rng.f() * std::f32::consts::TAU;
            let rr = start + self.rng.f() * (radius * 1.2 + 400.0);
            let c = centre + Vec2::from_angle(a) * rr;
            let mut ang = a + std::f32::consts::FRAC_PI_2;
            if s.farmland == "terraces" {
                let e = 8.0;
                let dx = land.height(c.x + e, c.y) - land.height(c.x - e, c.y);
                let dz = land.height(c.x, c.y + e) - land.height(c.x, c.y - e);
                ang = dz.atan2(dx);
            }
            let o = obb_from(c, fw, fd, ang);
            // (looked at every 20 m or so: a long strip must not cross a stream or a ledge between its ends)
            let (nx, nz) = ((fw / 20.0).ceil() as i32 + 1, (fd / 20.0).ceil() as i32 + 1);
            let (mut lo, mut hi, mut wet) = (f32::MAX, f32::MIN, false);
            for k in 0..(nx + 1) * (nz + 1) {
                let l = Vec2::new((k % (nx + 1)) as f32 / nx as f32 - 0.5, (k / (nx + 1)) as f32 / nz as f32 - 0.5) * Vec2::new(fw, fd);
                let p = o.to_world(l);
                let (h, w) = land.height_water(p.x, p.y);
                (lo, hi, wet) = (lo.min(h), hi.max(h), wet || h < w);
            }
            if wet || lo < wl + 0.5 {
                continue;
            }
            let rel = (hi - lo) / fw.min(fd).max(1.0);
            if rel.atan().to_degrees() > max_slope * 2.0 {
                continue;
            }
            if !self.free(&o, 2.0, None) {
                continue;
            }
            got += o.area();
            self.plan.fields.push(Field { kind: s.farmland.clone(), centre: [r2(c.x), r2(c.y)], size: [fw, fd], angle_deg: deg(ang), obb: o });
        }
    }

    fn stats(&mut self) {
        let mut by_type: BTreeMap<String, u32> = BTreeMap::new();
        let mut by_tier: BTreeMap<String, u32> = BTreeMap::new();
        super::trades::deal(self.rs, &mut self.plan.buildings);
        let mut by_trade: BTreeMap<String, u32> = BTreeMap::new();
        for b in self.plan.buildings.iter().filter(|b| !b.trade.is_empty()) {
            *by_trade.entry(b.trade.clone()).or_default() += 1;
        }
        let mut by_feature: BTreeMap<String, u32> = BTreeMap::new();
        for b in &self.plan.buildings {
            *by_type.entry(b.building.clone()).or_default() += 1;
            if !b.tier.is_empty() {
                *by_tier.entry(b.tier.clone()).or_default() += b.households;
            }
        }
        for f in &self.plan.features {
            *by_feature.entry(f.kind.clone()).or_default() += 1;
        }
        let road_len: f32 = self.plan.roads.iter().map(|r| r.length_m).sum();
        let bridges = self.plan.roads.iter().flat_map(|r| r.structures.iter()).filter(|s| s.kind == "bridge").count();
        let tunnels = self.plan.roads.iter().flat_map(|r| r.structures.iter()).filter(|s| s.kind == "tunnel").count();
        let landmarks: Vec<&str> = self.plan.buildings.iter().filter(|b| b.landmark).map(|b| b.label.as_str()).collect();
        self.plan.stats = json!({
            "buildings": self.plan.buildings.len(),
            "roads": self.plan.roads.len(),
            "road_km": r2(road_len / 1000.0),
            "bridges": bridges,
            "tunnels": tunnels,
            "plots": self.plan.plots.len(),
            "fields": self.plan.fields.len(),
            "by_type": by_type,
            "shops": by_trade,
            "households_by_tier": by_tier,
            "features": by_feature,
            "landmarks": landmarks,
        });
        // runways and aprons, as circles no road between towns runs through
        let strips = self.plan.features.iter().filter(|f| matches!(f.kind.as_str(), "runway" | "apron"));
        let clear: Vec<[f32; 3]> = strips
            .flat_map(|f| {
                let (a, r) = (f.yaw_deg.to_radians(), f.size[0] * 0.5 + 15.0);
                let n = (f.size[2] / r).ceil().max(1.0) as i32;
                (0..=n).map(move |i| {
                    let t = (i as f32 / n as f32 - 0.5) * f.size[2];
                    [r2(f.pos[0] + a.sin() * t), r2(f.pos[2] + a.cos() * t), r2(r)]
                })
            })
            .collect();
        if !clear.is_empty() {
            self.plan.stats["keep_clear"] = json!(clear);
        }
    }
}

fn landmark_terrace_ok(rs: &RuleSet, bt: &BuildingType, relief: f32) -> bool {
    // big buildings get a graded platform up to a sensible depth
    let _ = rs;
    bt.area_m2[1] > 2000.0 && relief < 10.0
}

pub fn roof_height(bt: &BuildingType, w: f32) -> f32 {
    match bt.roof.as_str() {
        "gable" | "hip" | "thatch" => w * 0.35,
        "cone" | "pagoda" => w * 0.5,
        "dome" => w * 0.3,
        "flat" | "none" | "membrane" | "green" | "pads" => 0.6,
        _ => w * 0.15,
    }
}

/// Name the town and its public buildings ("Ashford Public Library"). `town` "" = made up from `seed`; `plan` is the name
/// the plan is kept under, so that the lore book can name one building: `sites: {"<plan>/<id>": "Holt Memorial"}`.
pub fn name_sites(p: &mut SettlementPlan, region: &str, year: i32, town: &str, seed: u64, plan: &str) {
    use super::names::{company, Place};
    p.town = if town.is_empty() { company("town", seed, &Place::new(region, year, "")).name } else { town.into() };
    let mut taken = std::collections::HashSet::new();
    for b in p.buildings.iter_mut().filter(|b| super::civic::has(&b.building)) {
        let at = Place::new(region, year, &p.town).at(&format!("{plan}/{}", b.id));
        // the second school of a town is not called what the first one is
        let mut own = false;
        for k in 0..24u64 {
            let n = company(&b.building, b.seed.wrapping_add(k * 7919), &at);
            own = taken.insert(n.name.clone()) || n.lore;
            b.name = n.name;
            if own {
                break;
            }
        }
        // out of names: a number, as school boards and fire brigades do
        if !own {
            b.name = (2..).map(|k| format!("{} No. {k}", b.name)).find(|n| taken.insert(n.clone())).unwrap_or_default();
        }
    }
}
