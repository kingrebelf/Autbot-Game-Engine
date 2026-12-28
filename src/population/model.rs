//! The data of a persistent population: places people use and the people themselves.

use serde::{Deserialize, Serialize};

/// A building people live, work or spend time in (taken from an architect plan).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Place {
    /// plan name and building id in it: stable across saves
    pub plan: String,
    pub building: usize,
    pub kind: String,
    pub category: String,
    pub label: String,
    #[serde(default)]
    pub district: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub tier: String,
    /// front door [x, z] and its floor height
    pub door: [f32; 2],
    #[serde(default)]
    pub floor_y: f32,
    pub households: u32,
    pub occupants: u32,
    pub jobs: u32,
    /// open hours [from, to) for visitors (shops, bars); [0, 0] = never open to the public
    #[serde(default)]
    pub open: [f32; 2],
    /// where people stand when they have just come out: open ground in front of the door (None: the door itself)
    #[serde(default)]
    pub front: Option<[f32; 2]>,
    /// the footprint: centre, width and depth, angle in radians (the front is the side the door is on)
    #[serde(default)]
    pub centre: [f32; 2],
    #[serde(default)]
    pub size: [f32; 2],
    #[serde(default)]
    pub angle: f32,
    /// the year the plan was made for (None: today)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    /// what it offers, as bits (see `offer_bits`; 0 = not worked out yet)
    #[serde(skip)]
    pub mask: u16,
    /// in a big city: what is near (shared by the places of a few streets)
    #[serde(skip)]
    pub around: Option<std::sync::Arc<Around>>,
}

/// What there is near a few streets of a big city, looked up once: asking all of its ten thousand places each time
/// someone is hungry took most of the time the whole population takes.
#[derive(Debug, Default, PartialEq)]
pub struct Around {
    /// for each of `OFFERS` the nearest places that have it, nearest first
    pub offers: Vec<Vec<u32>>,
    /// places a few streets off, to walk past
    pub fronts: Vec<u32>,
}

/// From this many places on, places know what is near them.
const BIG: usize = 1200;
/// The streets that share an `Around`, m.
const BLOCK_M: f32 = 200.0;

/// Work out what is near each place (again, when places came or went).
pub fn index_around(places: &mut [Place]) {
    for p in places.iter_mut() {
        p.around = None;
        p.mask = p.offer_bits();
    }
    if places.len() < BIG {
        return;
    }
    let block = |p: &Place| ((p.door[0] / BLOCK_M).floor() as i32, (p.door[1] / BLOCK_M).floor() as i32);
    let mut blocks: std::collections::BTreeMap<(i32, i32), Vec<usize>> = Default::default();
    for (i, p) in places.iter().enumerate() {
        blocks.entry(block(p)).or_default().push(i);
    }
    let mut by_offer: Vec<Vec<u32>> = vec![vec![]; OFFERS.len()];
    for (i, p) in places.iter().enumerate() {
        for (k, l) in by_offer.iter_mut().enumerate() {
            if p.mask & 1 << k != 0 {
                l.push(i as u32);
            }
        }
    }
    let made: Vec<_> = blocks
        .iter()
        .map(|(b, _)| {
            let c = [(b.0 as f32 + 0.5) * BLOCK_M, (b.1 as f32 + 0.5) * BLOCK_M];
            let far = |i: u32| super::genesis::d2(places[i as usize].door, c);
            // (a centre has hundreds of small squares, which only draw from next door: they must not fill the list)
            let draws = |i: u32, d: f32| d.sqrt() < places[i as usize].draws_from().sqrt() + BLOCK_M * 0.71;
            let offers = by_offer
                .iter()
                .map(|l| {
                    let mut v: Vec<(f32, u32)> = l.iter().map(|i| (far(*i), *i)).filter(|x| x.0 < 3200.0 * 3200.0 && draws(x.1, x.0)).collect();
                    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    v.truncate(40);
                    v.into_iter().map(|x| x.1).collect()
                })
                .collect();
            // (from the blocks round it: what is in reach of a walk)
            let near: Vec<u32> = (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))).filter_map(|(x, z)| blocks.get(&(b.0 + x, b.1 + z))).flatten().map(|i| *i as u32).collect();
            let step = (near.len() / 96).max(1);
            std::sync::Arc::new(Around { offers, fronts: near.into_iter().step_by(step).collect() })
        })
        .collect();
    for (l, a) in blocks.values().zip(made) {
        for i in l {
            places[*i].around = Some(a.clone());
        }
    }
}

/// Every kind of thing a place can offer, in the order of the bits in `Place::mask`.
pub const OFFERS: [&str; 12] = ["eat", "bar", "socialise", "cafe", "shopping", "park", "sport", "reading", "culture", "worship", "errand", "outdoor"];

/// Kinds of places that are not buildings (genesis.rs hands them out as workplaces, mod.rs makes them): the stop where
/// the bus to work leaves, the road out of town, and the fields.
pub const BUS_OUT: &str = "bus_out";
pub const ROAD_OUT: &str = "road_out";
/// a metro or railway station: the train out of town
pub const TRAIN_OUT: &str = "train_out";
pub const FARMLAND: &str = "farmland";

impl Place {
    /// Whoever is here has left town: gone by bus or by car.
    pub fn way_out(&self) -> bool {
        self.kind == BUS_OUT || self.kind == ROAD_OUT || self.kind == TRAIN_OUT
    }

    /// Out in front of the door, where trips start and end.
    pub fn front(&self) -> [f32; 2] {
        self.front.unwrap_or(self.door)
    }

    /// The way out of the door (unit vector), when the footprint is known.
    pub fn outward(&self) -> [f32; 2] {
        let d = [self.door[0] - self.centre[0], self.door[1] - self.centre[1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if self.size == [0.0; 2] || l < 0.1 { [0.0, 1.0] } else { [-self.angle.sin(), -self.angle.cos()] }
    }

    /// `offers()` and `outdoor()` as bits (bit 15: worked out).
    pub fn offer_bits(&self) -> u16 {
        if self.mask != 0 {
            return self.mask;
        }
        let mut m = 1 << 15;
        for o in self.offers() {
            if let Some(i) = OFFERS.iter().position(|x| x == o) {
                m |= 1 << i;
            }
        }
        if self.outdoor() {
            m |= 1 << 11;
        }
        m
    }

    /// What visitors come here for, if anything.
    pub fn offers(&self) -> &'static [&'static str] {
        let k = self.kind.as_str();
        let has = |s: &str| k.contains(s);
        if has("tavern") || has("pub") || has("bar") || has("inn") {
            &["eat", "bar", "socialise"]
        } else if has("restaurant") || has("cafe") {
            &["eat", "cafe", "socialise"]
        } else if has("mall") || has("market") || has("shop") || has("store") {
            &["shopping", "eat"]
        } else if has("park") || has("garden") || has("plaza") || has("square") {
            &["park", "socialise", "sport"]
        } else if has("sports") || has("stadium") || has("pitch") || has("gym") || has("pool") {
            &["sport"]
        } else if has("library") || has("museum") || has("theatre") || has("cinema") {
            &["reading", "culture"]
        } else if self.category == "religious" {
            &["worship"]
        } else if self.category == "commercial" && !(has("office") || has("bank") || has("tower") || has("hotel")) {
            &["shopping"]
        } else if self.category == "leisure" {
            &["park", "sport", "socialise"]
        } else if self.category == "civic" {
            &["errand"]
        } else {
            &[]
        }
    }

    /// People spend time here in the open air (and so can be seen there), not indoors.
    pub fn outdoor(&self) -> bool {
        let k = self.kind.as_str();
        ["park", "plaza", "square", "garden", "sports", "pitch", "market", "stadium", FARMLAND].iter().any(|s| k.contains(s))
    }

    /// A square or small park of a town plan, which is no building.
    pub fn square(&self) -> bool {
        self.category == "away" && self.outdoor() && self.kind != FARMLAND
    }

    /// From how far (squared) people come here on their own. A square holds as many as its size, so it draws from a
    /// round that grows with it: with one square in a whole centre everybody would go there, and most would find no room.
    pub fn draws_from(&self) -> f32 {
        // (and the smallest still from the doors round it: from its own size alone it drew on one building or none, and
        // stood empty at noon among towers)
        if self.square() { 70.0 * 70.0 + 6.0 * self.size[0] * self.size[1] } else { f32::MAX }
    }

    /// Of about the same time as another place. Worlds may hold towns of different ages side by side: people keep to
    /// those of their own (villagers in robes went shopping in the modern suburb next door).
    pub fn same_time(&self, o: &Place) -> bool {
        const TODAY: i32 = 2025;
        (self.year.unwrap_or(TODAY) - o.year.unwrap_or(TODAY)).abs() <= 75
    }

    /// In a town from before there were cars.
    pub fn before_cars(&self) -> bool {
        self.year.is_some_and(|y| y < crate::roadnet::CARS_FROM)
    }

    pub fn is_open(&self, hour: f32) -> bool {
        let [a, b] = self.open;
        if a == b {
            return false;
        }
        if a < b { hour >= a && hour < b } else { hour >= a || hour < b }
    }
}

/// Opening hours by what a place offers.
pub fn default_open(p: &Place) -> [f32; 2] {
    let o = p.offers();
    if o.contains(&"bar") {
        [16.0, 2.0]
    } else if o.contains(&"cafe") {
        [7.0, 20.0]
    } else if o.contains(&"eat") && !o.contains(&"shopping") {
        [11.0, 23.0]
    } else if o.contains(&"shopping") {
        [9.0, 21.0]
    } else if o.contains(&"park") || o.contains(&"sport") {
        [6.0, 22.0]
    } else if o.contains(&"worship") {
        [7.0, 20.0]
    } else if o.contains(&"errand") || o.contains(&"reading") || o.contains(&"culture") {
        [9.0, 17.0]
    } else {
        [0.0, 0.0]
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Personality {
    pub openness: f32,
    pub conscientiousness: f32,
    pub extraversion: f32,
    pub agreeableness: f32,
    pub neuroticism: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Needs {
    /// 1 = rested, 0 = exhausted
    pub energy: f32,
    /// 0 = fed, 1 = starving
    pub hunger: f32,
    /// 0 = had enough company, 1 = lonely
    pub social: f32,
    /// 0 = entertained, 1 = bored
    pub fun: f32,
}

/// How someone feels: valence (-1 miserable .. 1 happy), arousal (0 calm .. 1 agitated), fear and anger (0..1).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mood {
    pub valence: f32,
    pub arousal: f32,
    pub fear: f32,
    pub anger: f32,
}

impl Default for Mood {
    fn default() -> Self {
        Mood { valence: 0.2, arousal: 0.2, fear: 0.0, anger: 0.0 }
    }
}

impl Mood {
    pub fn label(&self) -> &'static str {
        if self.fear > 0.5 {
            "scared"
        } else if self.anger > 0.5 {
            "angry"
        } else if self.arousal > 0.6 && self.valence < -0.1 {
            "stressed"
        } else if self.valence < -0.35 {
            "sad"
        } else if self.valence > 0.45 {
            "happy"
        } else if self.arousal > 0.6 {
            "excited"
        } else {
            "calm"
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Relation {
    pub id: u32,
    /// partner, family, friend, coworker, neighbour, rival
    pub kind: String,
    /// -1 hate .. 1 love
    pub affinity: f32,
}

/// Something a resident saw, heard or did that they remember.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Memory {
    /// game day and hour
    pub day: i64,
    pub hour: f32,
    /// what happened: "saw gunshot", "witnessed accident", "met friend", "was robbed"...
    pub what: String,
    /// who it was about: "player", a resident id as a string, or ""
    #[serde(default)]
    pub who: String,
    pub at: [f32; 2],
    /// how strongly it was felt (fades with time; forgotten under 0.05)
    pub strength: f32,
    /// -1 bad .. 1 good
    #[serde(default)]
    pub feeling: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Looks {
    /// 0 light .. 1 dark
    pub skin: f32,
    pub height_m: f32,
    pub clothes: [f32; 3],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Sleep,
    Home,
    Work,
    School,
    Eat,
    Shopping,
    Socialise,
    Leisure,
    Worship,
    Errand,
    /// reacting to something (an event, the player): fleeing, watching, helping
    React,
}

impl Activity {
    pub fn name(&self) -> &'static str {
        match self {
            Activity::Sleep => "sleep",
            Activity::Home => "home",
            Activity::Work => "work",
            Activity::School => "school",
            Activity::Eat => "eat",
            Activity::Shopping => "shopping",
            Activity::Socialise => "socialise",
            Activity::Leisure => "leisure",
            Activity::Worship => "worship",
            Activity::Errand => "errand",
            Activity::React => "react",
        }
    }
    pub const ALL: [Activity; 11] = [Activity::Sleep, Activity::Home, Activity::Work, Activity::School, Activity::Eat, Activity::Shopping, Activity::Socialise, Activity::Leisure, Activity::Worship, Activity::Errand, Activity::React];
}

/// On the way from one place to another.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Trip {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// absolute game hours (day * 24 + hour)
    pub start: f64,
    pub arrive: f64,
    pub by_car: bool,
    /// running (fleeing, rushing to help)
    #[serde(default)]
    pub hurry: bool,
}

impl Trip {
    pub fn pos(&self, now: f64) -> [f32; 2] {
        let f = if self.arrive > self.start { ((now - self.start) / (self.arrive - self.start)).clamp(0.0, 1.0) as f32 } else { 1.0 };
        [self.from[0] + (self.to[0] - self.from[0]) * f, self.from[1] + (self.to[1] - self.from[1]) * f]
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Ok,
    Injured,
    Dead,
    Arrested,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Resident {
    pub id: u32,
    pub name: String,
    pub female: bool,
    pub age: f32,
    /// index into the population's places
    pub home: usize,
    pub household: u64,
    pub workplace: Option<usize>,
    pub occupation: String,
    /// working (or school) hours [start, end); night shifts wrap past midnight
    pub shift: [f32; 2],
    pub weekend_work: bool,
    pub personality: Personality,
    /// preferred activities: park, cafe, bar, shopping, worship, sport, reading
    pub likes: Vec<String>,
    pub money: f32,
    pub wealth: String,
    pub owns_car: bool,
    pub looks: Looks,
    pub relations: Vec<Relation>,
    pub needs: Needs,
    pub mood: Mood,
    pub memory: Vec<Memory>,
    /// what this person thinks of the player, -1..1 (their reputation with them)
    pub opinion_of_player: f32,
    pub activity: Activity,
    /// the place they are in, or on their way to
    pub at: Option<usize>,
    pub trip: Option<Trip>,
    /// absolute game hour the current activity ends
    pub until: f64,
    /// the last game day a daily plan was made
    pub plan_day: i64,
    #[serde(default)]
    pub status: Status,
    /// where they stand when out in the open away from a door (after fleeing or going to watch something)
    #[serde(default)]
    pub spot: Option<[f32; 2]>,
    /// the walk of the current trip (routed only for people near the player; made again after loading)
    #[serde(skip)]
    pub walk: Option<std::sync::Arc<crate::nav::walk::Path>>,
    /// walking with this resident
    #[serde(skip)]
    pub with: Option<u32>,
}

/// How much detail a resident is simulated in, by distance from the player.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// near the player: an entity on the pavements with full steering, perception and reactions
    Full,
    /// the neighbourhood: an entity walking the pavements, with less looking around
    Near,
    /// the same town or city: places and schedules only
    District,
    /// far away: updated rarely, in bulk
    Remote,
}

impl Tier {
    pub fn name(&self) -> &'static str {
        match self {
            Tier::Full => "full",
            Tier::Near => "near",
            Tier::District => "district",
            Tier::Remote => "remote",
        }
    }
}
