//! Making a population from the buildings of a town or city: who lives where, who works where, who knows whom.
//!
//! Pure functions of the buildings and a seed, so the same city and seed give the same people on every machine.

use super::model::*;
use std::collections::BTreeMap;

/// A small deterministic random number generator (xorshift64*), seeded per purpose.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut s = seed ^ 0x9e37_79b9_7f4a_7c15;
        s = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        s = (s ^ (s >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Rng((s ^ (s >> 31)) | 1)
    }
    pub fn mix(a: u64, b: u64) -> u64 {
        a.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ b.wrapping_add(0x9e37_79b9_7f4a_7c15).rotate_left(29)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    /// 0..1
    pub fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
    /// Roughly normal (sum of three uniforms), mean m, spread s.
    pub fn normal(&mut self, m: f32, s: f32) -> f32 {
        m + (self.f() + self.f() + self.f() - 1.5) * 2.0 * s
    }
}

// ------------------------------------------------------------------ names

fn names(region: &str) -> (&'static [&'static str], &'static [&'static str], &'static [&'static str]) {
    match region {
        "east_asia" => (
            &["Haruto", "Ren", "Kenji", "Wei", "Jun", "Min-jun", "Hiroshi", "Takumi", "Li", "Daiki", "Sora", "Jian", "Yuto", "Seo-jun", "Akira", "Hao"],
            &["Yui", "Sakura", "Mei", "Hana", "Aiko", "Ji-woo", "Xiu", "Rin", "Yuna", "Lan", "Mio", "Seo-yeon", "Emi", "Ling", "Nanami", "Hina"],
            &["Sato", "Suzuki", "Takahashi", "Tanaka", "Watanabe", "Ito", "Wang", "Li", "Zhang", "Chen", "Kim", "Park", "Nakamura", "Kobayashi", "Yamamoto", "Liu"],
        ),
        "middle_east" | "north_africa" => (
            &["Omar", "Yusuf", "Ali", "Hassan", "Karim", "Tariq", "Samir", "Khalid", "Rami", "Faris", "Nabil", "Ziad", "Mahmoud", "Hamza", "Bilal", "Adel"],
            &["Layla", "Fatima", "Amira", "Noor", "Yasmin", "Salma", "Huda", "Rania", "Mariam", "Dina", "Leila", "Samira", "Hana", "Zainab", "Aisha", "Lina"],
            &["Haddad", "Khoury", "Nasser", "Saleh", "Mansour", "Aziz", "Farah", "Hamdan", "Karam", "Rahman", "Sabbagh", "Darwish", "Qasim", "Bakr", "Halabi", "Najjar"],
        ),
        "south_asia" => (
            &["Arjun", "Rahul", "Vikram", "Amit", "Rohan", "Sanjay", "Imran", "Kiran", "Ravi", "Anil", "Dev", "Farhan", "Nikhil", "Suresh", "Aditya", "Rajesh"],
            &["Priya", "Ananya", "Aisha", "Divya", "Kavya", "Neha", "Pooja", "Sana", "Meera", "Lakshmi", "Riya", "Isha", "Anjali", "Shreya", "Nisha", "Sunita"],
            &["Sharma", "Patel", "Singh", "Kumar", "Gupta", "Khan", "Reddy", "Iyer", "Das", "Mehta", "Rao", "Chowdhury", "Nair", "Joshi", "Bose", "Malik"],
        ),
        "latin_america" => (
            &["Mateo", "Santiago", "Diego", "Javier", "Luis", "Carlos", "Andres", "Miguel", "Pedro", "Rafael", "Joao", "Tomas", "Emilio", "Gabriel", "Ricardo", "Felipe"],
            &["Sofia", "Valentina", "Camila", "Lucia", "Isabella", "Maria", "Gabriela", "Daniela", "Ana", "Paula", "Mariana", "Elena", "Carolina", "Beatriz", "Rosa", "Julieta"],
            &["Garcia", "Rodriguez", "Martinez", "Lopez", "Gonzalez", "Perez", "Sanchez", "Ramirez", "Torres", "Flores", "Silva", "Santos", "Morales", "Ortiz", "Castro", "Herrera"],
        ),
        "sub_saharan_africa" => (
            &["Kwame", "Chinedu", "Tendai", "Juma", "Kofi", "Thabo", "Sipho", "Abdi", "Emeka", "Baraka", "Musa", "Tunde", "Kagiso", "Amani", "Jabari", "Olu"],
            &["Amara", "Nia", "Zola", "Ayana", "Chiamaka", "Wanjiru", "Thandiwe", "Fatou", "Imani", "Ama", "Nomvula", "Ngozi", "Aminata", "Zawadi", "Lerato", "Adaeze"],
            &["Okafor", "Mensah", "Banda", "Mwangi", "Diallo", "Nkosi", "Abubakar", "Otieno", "Adeyemi", "Moyo", "Kamau", "Traore", "Dlamini", "Osei", "Ndlovu", "Achieng"],
        ),
        "mediterranean" => (
            &["Marco", "Luca", "Giorgos", "Alessandro", "Nikos", "Matteo", "Pablo", "Antonio", "Dimitris", "Francesco", "Joan", "Stefano", "Kostas", "Lorenzo", "Andreu", "Paolo"],
            &["Giulia", "Maria", "Eleni", "Chiara", "Sofia", "Lucia", "Katerina", "Francesca", "Marta", "Alessia", "Anna", "Despina", "Carla", "Martina", "Ioanna", "Elena"],
            &["Rossi", "Russo", "Papadopoulos", "Ferrari", "Esposito", "Bianchi", "Georgiou", "Romano", "Fernandez", "Ricci", "Nikolaou", "Marino", "Puig", "Greco", "Bruno", "Costa"],
        ),
        _ => (
            &["James", "Liam", "Noah", "Oliver", "Ethan", "Lucas", "Mason", "Henry", "Jack", "Samuel", "Daniel", "Owen", "Leo", "Thomas", "Marcus", "Ryan"],
            &["Olivia", "Emma", "Ava", "Sophia", "Mia", "Amelia", "Grace", "Chloe", "Ella", "Lily", "Hannah", "Zoe", "Ruth", "June", "Claire", "Nora"],
            &["Smith", "Johnson", "Brown", "Miller", "Wilson", "Taylor", "Anderson", "Thomas", "Moore", "Martin", "Clark", "Walker", "Hall", "Young", "King", "Wright"],
        ),
    }
}

// ------------------------------------------------------------------ jobs

/// What people do in a building of this kind and category: (occupation, share of its jobs).
pub fn jobs_for(kind: &str, category: &str) -> &'static [(&'static str, f32)] {
    let k = kind;
    if k.contains("hospital") || k.contains("clinic") || k.contains("infirmary") {
        return &[("nurse", 0.5), ("doctor", 0.2), ("orderly", 0.2), ("receptionist", 0.1)];
    }
    if k.contains("school") || k.contains("university") || k.contains("college") || k.contains("academy") {
        return &[("teacher", 0.7), ("janitor", 0.15), ("administrator", 0.15)];
    }
    if k.contains("police") || k.contains("barracks") || k.contains("guard") {
        return &[("police officer", 0.85), ("dispatcher", 0.15)];
    }
    if k.contains("fire") {
        return &[("firefighter", 1.0)];
    }
    if k.contains("office") || k.contains("skyscraper") || k.contains("tower") && category == "commercial" || k.contains("bank") || k.contains("town_hall") || k.contains("city_hall") || k.contains("court") {
        return &[("office worker", 0.55), ("manager", 0.15), ("accountant", 0.15), ("security guard", 0.05), ("receptionist", 0.1)];
    }
    if k.contains("tavern") || k.contains("inn") || k.contains("pub") || k.contains("bar") || k.contains("restaurant") || k.contains("cafe") || k.contains("hotel") {
        return &[("waiter", 0.4), ("cook", 0.3), ("bartender", 0.2), ("manager", 0.1)];
    }
    if k.contains("mall") || k.contains("market") || k.contains("shop") || k.contains("store") || k.contains("supermarket") {
        return &[("shop assistant", 0.6), ("cashier", 0.25), ("manager", 0.1), ("security guard", 0.05)];
    }
    if k.contains("airport") || k.contains("terminal") || k.contains("hangar") {
        return &[("airport worker", 0.6), ("mechanic", 0.2), ("pilot", 0.1), ("security guard", 0.1)];
    }
    if k.contains("station") || k.contains("depot") || k.contains("rail") || k.contains("port") || k.contains("dock") || k.contains("marina") || k.contains("harbour") {
        return &[("transport worker", 0.5), ("driver", 0.3), ("mechanic", 0.2)];
    }
    if k.contains("construction") {
        return &[("builder", 0.8), ("foreman", 0.2)];
    }
    if k.contains("farm") || k.contains("barn") || k.contains("mill") || k.contains("granary") {
        return &[("farmer", 0.8), ("farmhand", 0.2)];
    }
    match category {
        "industrial" => &[("factory worker", 0.6), ("warehouse worker", 0.25), ("mechanic", 0.1), ("foreman", 0.05)],
        "commercial" => &[("shop assistant", 0.6), ("cashier", 0.25), ("manager", 0.15)],
        "civic" => &[("clerk", 0.7), ("administrator", 0.2), ("janitor", 0.1)],
        "religious" => &[("priest", 0.5), ("caretaker", 0.5)],
        "leisure" => &[("attendant", 0.5), ("groundskeeper", 0.3), ("coach", 0.2)],
        "transport" => &[("transport worker", 0.6), ("driver", 0.4)],
        "agricultural" => &[("farmer", 1.0)],
        "defensive" => &[("guard", 1.0)],
        _ => &[("worker", 1.0)],
    }
}

/// Usual working hours [start, end) for an occupation, and whether it works weekends.
/// A night shift has start > end. `alt` picks one of the shifts for jobs that run round the clock.
pub fn shift_for(occupation: &str, alt: u32) -> ([f32; 2], bool) {
    match occupation {
        "nurse" | "doctor" | "orderly" | "police officer" | "dispatcher" | "firefighter" | "security guard" | "guard" => {
            [([7.0, 15.0], true), ([15.0, 23.0], true), ([23.0, 7.0], true)][(alt % 3) as usize]
        }
        "waiter" | "cook" | "bartender" => ([16.0, 24.0], true),
        "shop assistant" | "cashier" => [([9.0, 17.0], true), ([12.0, 20.0], true)][(alt % 2) as usize],
        "farmer" | "farmhand" => ([5.5, 15.0], true),
        "builder" | "foreman" => ([7.0, 15.5], false),
        "baker" => ([4.0, 12.0], true),
        "teacher" | "janitor" | "administrator" => ([7.5, 15.5], false),
        "airport worker" | "transport worker" | "driver" | "pilot" => [([6.0, 14.0], true), ([14.0, 22.0], true)][(alt % 2) as usize],
        "priest" | "caretaker" => ([8.0, 16.0], true),
        _ => ([8.5, 17.0], false),
    }
}

/// Hourly pay in the local currency, by occupation (rough, for the economy and moods).
pub fn wage(occupation: &str) -> f32 {
    match occupation {
        "doctor" | "pilot" => 70.0,
        "manager" | "accountant" => 40.0,
        "office worker" | "police officer" | "firefighter" | "teacher" | "nurse" | "administrator" | "foreman" => 28.0,
        "mechanic" | "builder" | "driver" | "transport worker" | "airport worker" | "clerk" | "dispatcher" | "priest" | "coach" => 22.0,
        "student" | "child" | "retired" | "unemployed" | "homemaker" | "visitor" => 0.0,
        _ => 16.0,
    }
}

/// What people do who work in the next town or the city, with shares that add up to 1. (Nobody the town itself would
/// call in an emergency.)
const ELSEWHERE: [(&str, f32); 12] = [
    ("office worker", 0.28), ("factory worker", 0.12), ("warehouse worker", 0.1), ("shop assistant", 0.1), ("builder", 0.09), ("manager", 0.08),
    ("accountant", 0.06), ("mechanic", 0.05), ("teacher", 0.04), ("clerk", 0.04), ("cook", 0.03), ("janitor", 0.01),
];
/// Trades worked at home, before there were factories to go to.
const AT_HOME: [&str; 6] = ["weaver", "carpenter", "tailor", "servant", "potter", "labourer"];

/// Work for those the town's own buildings have none for. Few adults do nothing: today they drive or take the bus
/// to a job elsewhere, before cars they worked the land or a trade at home; some keep house. Returns who goes by car.
fn work_elsewhere(places: &[Place], people: &mut [Resident], idle: &[usize], seed: u64) -> Vec<usize> {
    let ways = |kind: &str| -> Vec<usize> { places.iter().enumerate().filter(|(_, p)| p.kind == kind).map(|(i, _)| i).collect() };
    let (stops, roads, fields) = ([ways(BUS_OUT), ways(TRAIN_OUT)].concat(), ways(ROAD_OUT), ways(FARMLAND));
    let mut by_car = vec![];
    if stops.is_empty() && roads.is_empty() && fields.is_empty() {
        return by_car;
    }
    let mut small_children: std::collections::HashSet<u64> = people.iter().filter(|r| r.age < 12.0).map(|r| r.household).collect();
    let mut rng = Rng::new(Rng::mix(seed, 0xc0_44));
    let nearest = |l: &[usize], from: [f32; 2]| l.iter().copied().min_by(|a, b| d2(places[*a].door, from).total_cmp(&d2(places[*b].door, from)));
    for &i in idle {
        let r = &mut people[i];
        let home = &places[r.home];
        let tier = tier_factor(&r.wealth);
        // (one of the parents, now and then)
        if small_children.contains(&r.household) && rng.chance(0.25) {
            small_children.remove(&r.household);
            r.occupation = "homemaker".into();
            continue;
        }
        if rng.chance((0.07 / tier).clamp(0.03, 0.17)) {
            continue; // out of work
        }
        if home.year.is_some_and(|y| y < CARS_FROM) {
            match nearest(&fields, home.door).filter(|_| rng.chance(0.6)) {
                Some(f) => {
                    (r.workplace, r.occupation) = (Some(f), if rng.chance(0.7) { "farmhand".into() } else { "farmer".into() });
                    (r.shift, r.weekend_work) = shift_for(&r.occupation, 0);
                }
                None => {
                    (r.workplace, r.occupation) = (Some(r.home), rng.pick(&AT_HOME).to_string());
                    (r.shift, r.weekend_work) = ([7.0, 17.0], false);
                }
            }
            continue;
        }
        let stop = nearest(&stops, home.door).filter(|s| d2(places[*s].door, home.door) < 1000.0 * 1000.0);
        let drives = stop.is_none() || !roads.is_empty() && rng.chance((0.3 + 0.35 * tier).min(0.85));
        let Some(way) = (if drives { nearest(&roads, home.door).or(stop) } else { stop }) else { continue };
        let mut at = rng.f();
        let occ = ELSEWHERE.iter().find(|(_, s)| { at -= s; at < 0.0 }).unwrap_or(&ELSEWHERE[0]).0;
        let (s, we) = shift_for(occ, rng.below(3) as u32);
        // the hours they are gone: work and the way there and back. Buses leave on the ten minutes; not every firm
        // starts at the same time
        let ride = if drives { rng.range(0.2, 0.75) } else { (2 + rng.below(5)) as f32 / 6.0 };
        let early = (rng.below(5) as f32 - 2.0) * 0.25;
        r.workplace = Some(way);
        r.occupation = occ.into();
        r.shift = [(s[0] + early - ride).rem_euclid(24.0), (s[1] + early + ride).rem_euclid(24.0)];
        r.weekend_work = we;
        if drives {
            by_car.push(i);
        }
    }
    by_car
}

/// People who live elsewhere and come into the city for the day: to the jobs its own people do not fill, and to see
/// it. Home is where they arrive: the metro or railway station or the bus stop nearest to where they work, else the
/// road into town.
fn come_in(places: &[Place], people: &mut Vec<Resident>, seats: &[(usize, &'static str, [f32; 2], bool)], opt: &GenOptions, mut next: u32) {
    let ways = |walk: bool| -> Vec<usize> { places.iter().enumerate().filter(|(_, p)| p.way_out() && (p.kind != ROAD_OUT) == walk).map(|(i, _)| i).collect() };
    let (stops, roads) = (ways(true), ways(false));
    // (a village with a job too many is not a city)
    let n = seats.len().min(opt.incomers);
    if n < 200 || stops.is_empty() && roads.is_empty() || places.iter().any(|p| p.year.is_some_and(|y| y < CARS_FROM)) {
        return;
    }
    let mut rng = Rng::new(Rng::mix(opt.seed, 0x1_4c03));
    let mut nearest: std::collections::HashMap<usize, Option<usize>> = Default::default();
    // (those of one workplace together: neighbours in the list are looked after together)
    let mut seats: Vec<_> = seats[..n].to_vec();
    seats.sort_by_key(|s| s.0);
    for (work, occ, shift, we) in seats {
        let at = places[work].door;
        // a train is worth a longer walk than a bus
        let far = |i: usize| d2(places[i].door, at).sqrt() - if places[i].kind == TRAIN_OUT { 250.0 } else { 0.0 };
        let near = *nearest.entry(work).or_insert_with(|| stops.iter().copied().filter(|s| far(*s) < 900.0).min_by(|a, b| far(*a).total_cmp(&far(*b))));
        let drives = near.is_none() || !roads.is_empty() && rng.chance(0.25);
        let Some(way) = (if drives { roads.iter().copied().min_by(|a, b| d2(places[*a].door, at).total_cmp(&d2(places[*b].door, at))).or(near) } else { near }) else { continue };
        let (male, female, surnames) = names(&places[work].region);
        let female_ = rng.chance(0.5);
        let name = format!("{} {}", if female_ { rng.pick(female) } else { rng.pick(male) }, rng.pick(surnames));
        // one in eight has no job here: a customer, a visitor
        let visitor = rng.chance(0.125);
        let early = (rng.below(7) as f32 - 3.0) * 0.25;
        people.push(Resident {
            id: next,
            name,
            female: female_,
            age: rng.range(20.0, 66.0).round(),
            home: way,
            household: Rng::mix(Rng::mix(opt.seed, 0x1_4c04), next as u64),
            workplace: (!visitor).then_some(work),
            occupation: if visitor { "visitor".into() } else { occ.to_string() },
            shift: if visitor { [0.0; 2] } else { [(shift[0] + early).rem_euclid(24.0), (shift[1] + early).rem_euclid(24.0)] },
            weekend_work: we && !visitor,
            personality: Personality { openness: rng.f(), conscientiousness: rng.f(), extraversion: rng.f(), agreeableness: rng.f(), neuroticism: rng.f() },
            likes: vec![],
            money: 0.0,
            wealth: ["working", "middle", "middle", "middle", "affluent"][rng.below(5)].into(),
            owns_car: false,
            looks: Looks { skin: rng.f(), height_m: if female_ { rng.normal(1.63, 0.06) } else { rng.normal(1.77, 0.07) }, clothes: [rng.f(), rng.f(), rng.f()] },
            relations: vec![],
            needs: Needs { energy: rng.range(0.6, 1.0), hunger: rng.range(0.0, 0.4), social: rng.range(0.2, 0.8), fun: rng.range(0.2, 0.8) },
            mood: Mood::default(),
            memory: vec![],
            opinion_of_player: 0.0,
            activity: Activity::Sleep,
            at: Some(way),
            trip: None,
            until: 0.0,
            plan_day: -1,
            status: Status::Ok,
            spot: None,
            walk: None,
            with: None,
        });
        next += 1;
    }
}

/// The year from which ordinary people have cars.
const CARS_FROM: i32 = 1920;

// ------------------------------------------------------------------ generation

pub struct GenOptions {
    pub seed: u64,
    /// cap on residents (0 = everyone the homes hold)
    pub max: usize,
    /// first id to hand out
    pub first_id: u32,
    /// at most this many come in from outside to work or to look round, when the city has more jobs than people
    pub incomers: usize,
}

/// Make the people of these places. Homes come from `households` / `occupants`, workplaces from `jobs`.
pub fn populate(places: &[Place], opt: &GenOptions) -> Vec<Resident> {
    let mut rng = Rng::new(Rng::mix(opt.seed, 0x5e7_71e));
    let homes: Vec<usize> = places.iter().enumerate().filter(|(_, p)| p.households > 0).map(|(i, _)| i).collect();
    let mut people: Vec<Resident> = vec![];
    let mut next = opt.first_id;
    // 1. households
    'homes: for &hi in &homes {
        let h = &places[hi];
        let (male, female, surnames) = names(&h.region);
        let per = (h.occupants as f32 / h.households.max(1) as f32).max(1.0);
        for hh in 0..h.households {
            let size = ((per + rng.normal(0.0, 0.8)).round() as i32).clamp(1, 7) as usize;
            let surname = rng.pick(surnames).to_string();
            let household = Rng::mix(Rng::mix(opt.seed, hi as u64), hh as u64);
            let mut members: Vec<usize> = vec![];
            for m in 0..size {
                if opt.max > 0 && people.len() >= opt.max {
                    break 'homes;
                }
                // first one or two are adults; the rest children, a grandparent now and then
                let age = if m == 0 {
                    rng.range(19.0, 82.0)
                } else if m == 1 {
                    (people[members[0]].age + rng.normal(0.0, 4.0)).clamp(18.0, 90.0)
                } else if rng.chance(0.12) {
                    rng.range(62.0, 92.0)
                } else {
                    rng.range(0.5, (people[members[0]].age - 17.0).clamp(1.0, 22.0))
                };
                let female_ = if m == 1 { !people[members[0]].female || rng.chance(0.08) } else { rng.chance(0.5) };
                let first = if female_ { rng.pick(female) } else { rng.pick(male) };
                let id = next;
                next += 1;
                let tone = rng.f();
                let r = Resident {
                    id,
                    name: format!("{first} {surname}"),
                    female: female_,
                    age: age.round(),
                    home: hi,
                    household,
                    workplace: None,
                    occupation: if age < 5.0 { "toddler".into() } else if age < 18.0 { "student".into() } else if age >= 67.0 { "retired".into() } else { "unemployed".into() },
                    shift: [0.0, 0.0],
                    weekend_work: false,
                    personality: Personality {
                        openness: rng.f(),
                        conscientiousness: rng.f(),
                        extraversion: rng.f(),
                        agreeableness: rng.f(),
                        neuroticism: rng.f(),
                    },
                    likes: vec![],
                    money: 0.0,
                    wealth: h.tier.clone(),
                    owns_car: false,
                    looks: Looks { skin: tone, height_m: if age < 18.0 { 0.75 + age / 18.0 * (if female_ { 0.9 } else { 1.02 }) } else if female_ { rng.normal(1.63, 0.06) } else { rng.normal(1.76, 0.07) }, clothes: [rng.f(), rng.f(), rng.f()] },
                    relations: vec![],
                    needs: Needs { energy: rng.range(0.6, 1.0), hunger: rng.range(0.0, 0.4), social: rng.range(0.2, 0.8), fun: rng.range(0.2, 0.8) },
                    mood: Mood::default(),
                    memory: vec![],
                    opinion_of_player: 0.0,
                    activity: Activity::Sleep,
                    at: Some(hi),
                    trip: None,
                    until: 0.0,
                    plan_day: -1,
                    status: Status::Ok,
                    spot: None,
                    walk: None,
                    with: None,
                };
                members.push(people.len());
                people.push(r);
            }
            // family ties
            for a in 0..members.len() {
                for b in 0..members.len() {
                    if a != b {
                        let kind = if a < 2 && b < 2 { "partner" } else { "family" };
                        let rid = people[members[b]].id;
                        people[members[a]].relations.push(Relation { id: rid, kind: kind.into(), affinity: rng.range(0.4, 0.95) });
                    }
                }
            }
        }
    }
    // 2. jobs: fill workplaces from working-age people, nearest homes first is too costly; random but district-biased
    let mut seats: Vec<(usize, &'static str, [f32; 2], bool)> = vec![];
    for (pi, p) in places.iter().enumerate() {
        if p.jobs == 0 {
            continue;
        }
        let mix = jobs_for(&p.kind, &p.category);
        let mut left = p.jobs as usize;
        for (k, (occ, share)) in mix.iter().enumerate() {
            let n = if k + 1 == mix.len() { left } else { ((p.jobs as f32 * share).round() as usize).min(left) };
            left -= n;
            for s in 0..n {
                let (sh, we) = shift_for(occ, s as u32);
                seats.push((pi, occ, sh, we));
            }
        }
    }
    // every workplace gets its share of the workers there are: order seats by how far down their own
    // building's list they are (a hospital's first nurse before a mall's hundredth shop assistant)
    let mut keyed: Vec<(f32, usize)> = vec![];
    {
        let mut k_in: std::collections::HashMap<usize, (usize, u32)> = std::collections::HashMap::new();
        for (i, s) in seats.iter().enumerate() {
            let e = k_in.entry(s.0).or_insert((0, places[s.0].jobs.max(1)));
            keyed.push(((e.0 as f32 + rng.f()) / e.1 as f32, i));
            e.0 += 1;
        }
    }
    // within a building, mix the trades so its first seats are not all one occupation
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut seats: Vec<(usize, &'static str, [f32; 2], bool)> = keyed.into_iter().map(|(_, i)| seats[i]).collect();
    {
        // interleave each building's trades (they were laid out trade by trade)
        let mut by_place: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for (i, s) in seats.iter().enumerate() {
            by_place.entry(s.0).or_default().push(i);
        }
        for idxs in by_place.values() {
            let mut list: Vec<(usize, &'static str, [f32; 2], bool)> = idxs.iter().map(|&i| seats[i]).collect();
            for i in (1..list.len()).rev() {
                let j = rng.below(i + 1);
                list.swap(i, j);
            }
            for (k, &i) in idxs.iter().enumerate() {
                seats[i] = list[k];
            }
        }
    }
    let mut workers: Vec<usize> = (0..people.len()).filter(|&i| people[i].occupation == "unemployed").collect();
    for i in (1..workers.len()).rev() {
        let j = rng.below(i + 1);
        workers.swap(i, j);
    }
    // ~88% of adults of working age work when there are jobs for them
    let employable = (workers.len() as f32 * 0.88).round() as usize;
    for (k, &w) in workers.iter().take(employable).enumerate() {
        let Some(&(pi, occ, sh, we)) = seats.get(k) else { break };
        let r = &mut people[w];
        r.workplace = Some(pi);
        r.occupation = occ.to_string();
        r.shift = sh;
        r.weekend_work = we;
    }
    let idle: Vec<usize> = workers.iter().copied().filter(|w| people[*w].workplace.is_none()).collect();
    let drivers = work_elsewhere(places, &mut people, &idle, opt.seed);
    come_in(places, &mut people, &seats[employable.min(seats.len())..], opt, next);
    // students go to the nearest school if there is one
    let schools: Vec<usize> = places.iter().enumerate().filter(|(_, p)| p.kind.contains("school") || p.kind.contains("academy")).map(|(i, _)| i).collect();
    for r in people.iter_mut().filter(|r| r.occupation == "student") {
        let home = places[r.home].door;
        r.workplace = schools.iter().copied().min_by(|a, b| d2(places[*a].door, home).total_cmp(&d2(places[*b].door, home)));
        r.shift = [8.0, 15.0];
    }
    // 3. money, cars, likes
    for r in people.iter_mut() {
        let tier = tier_factor(&r.wealth);
        r.money = (wage(&r.occupation).max(8.0) * rng.range(20.0, 160.0) * tier).round();
        r.owns_car = r.age >= 18.0 && rng.chance(0.25 + 0.5 * tier.min(1.5) / 1.5) && places[r.home].year.is_none_or(|y| y >= CARS_FROM);
        let mut likes: Vec<String> = vec![];
        let pers = r.personality;
        for (thing, w) in [
            ("park", 0.4 + pers.openness * 0.3),
            ("cafe", 0.3 + pers.extraversion * 0.4),
            ("bar", if r.age >= 18.0 { 0.2 + pers.extraversion * 0.5 - pers.conscientiousness * 0.2 } else { 0.0 }),
            ("shopping", 0.3 + (tier - 1.0).max(0.0) * 0.3),
            ("worship", 0.15 + (r.age / 100.0) * 0.4),
            ("sport", if r.age < 55.0 { 0.2 + pers.extraversion * 0.3 } else { 0.05 }),
            ("reading", 0.2 + pers.openness * 0.4 - pers.extraversion * 0.2),
        ] {
            if rng.chance(w) {
                likes.push(thing.into());
            }
        }
        r.likes = likes;
    }
    for i in drivers {
        people[i].owns_car = true;
    }
    // 4. coworkers, neighbours and friends
    let mut by_work: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, r) in people.iter().enumerate() {
        if let Some(w) = r.workplace {
            by_work.entry(w).or_default().push(i);
        }
    }
    for list in by_work.values() {
        for &a in list {
            for _ in 0..2.min(list.len().saturating_sub(1)) {
                let b = list[rng.below(list.len())];
                if a != b {
                    let id = people[b].id;
                    add_relation(&mut people[a], id, "coworker", rng.range(-0.2, 0.6));
                }
            }
        }
    }
    let mut by_home: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, r) in people.iter().enumerate() {
        by_home.entry(r.home).or_default().push(i);
    }
    let n = people.len();
    let mut near_home: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for a in 0..n {
        let friends = (people[a].personality.extraversion * 4.0).round() as usize + 1;
        for _ in 0..friends {
            // a friend from a home nearby most of the time
            let b = if rng.chance(0.7) {
                let me = places[people[a].home].door;
                let near = near_home.entry(people[a].home).or_insert_with(|| homes.iter().copied().filter(|&h| d2(places[h].door, me) < 400.0 * 400.0).collect::<Vec<usize>>());
                let h = *rng.pick(if near.is_empty() { &homes } else { &*near });
                match by_home.get(&h) {
                    Some(v) if !v.is_empty() => v[rng.below(v.len())],
                    _ => continue,
                }
            } else {
                rng.below(n)
            };
            if b == a || (people[b].age - people[a].age).abs() > 25.0 || people[b].household == people[a].household {
                continue;
            }
            let (ida, idb) = (people[a].id, people[b].id);
            let aff = rng.range(0.3, 0.9);
            add_relation(&mut people[a], idb, "friend", aff);
            add_relation(&mut people[b], ida, "friend", aff);
        }
    }
    people
}

fn add_relation(r: &mut Resident, id: u32, kind: &str, affinity: f32) {
    if r.relations.iter().any(|x| x.id == id) || r.relations.len() >= 16 {
        return;
    }
    r.relations.push(Relation { id, kind: kind.into(), affinity });
}

pub fn d2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

pub fn tier_factor(t: &str) -> f32 {
    match t {
        "poor" => 0.35,
        "working" => 0.7,
        "affluent" => 1.6,
        "elite" => 2.6,
        _ => 1.0,
    }
}
