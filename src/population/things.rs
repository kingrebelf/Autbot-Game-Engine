//! What residents have with them in the street (drawn and held by carry/): bags of their own, what they bought, an
//! umbrella when it rains, a coffee in the morning, and the phone that so many look at while they wait or walk.
//!
//! All of it follows from who they are, where they come from and the time, so the same person has the same bag all day
//! and nothing needs to be saved.

use super::model::*;
use super::sim::quirk;
use super::street::Stance;
use crate::carry::{Thing, IN_HAND};

/// The world round them, as far as it matters.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub hour: f32,
    /// engine time, s
    pub t: f64,
    /// how hard it rains, 0..1
    pub falling: f32,
}

/// The year somebody lives in.
pub fn year_of(r: &Resident, places: &[Place]) -> i32 {
    places.get(r.home).and_then(|p| p.year).unwrap_or(2025)
}

/// Whether they have an umbrella up. Not everybody owns one, and the young care less; some put it up at the first
/// drops, others when it pours.
pub fn umbrella(r: &Resident, year: i32, falling: f32) -> bool {
    if falling < 0.04 || year < 1780 || r.age < 7.0 || falling < 0.04 + 0.22 * quirk(r.id, 61) {
        return false;
    }
    let own = if year < 1900 { 0.35 } else { 0.70 } + if r.female { 0.08 } else { 0.0 } - if r.age < 30.0 { 0.14 } else { 0.0 } - if r.age < 13.0 { 0.2 } else { 0.0 };
    quirk(r.id, 62) < own
}

/// The bag they own and take along, if any.
fn bag(r: &Resident, year: i32) -> Option<Thing> {
    if r.age < 6.0 {
        return None;
    }
    let u = quirk(r.id, 63);
    let formal = matches!(r.occupation.as_str(), "manager" | "accountant" | "lawyer" | "doctor" | "clerk" | "office worker" | "teacher") || r.wealth == "elite";
    let pick = |l: &[(Thing, f32)]| {
        let mut u = u;
        l.iter().find(|(_, k)| { u -= k; u < 0.0 }).map(|x| x.0)
    };
    use Thing::*;
    match year {
        // (whoever fetches something has something to fetch it in)
        ..1850 if super::sim::strolling(r) => pick(&[(Basket, if r.female { 0.5 } else { 0.25 })]),
        ..1850 => pick(&[(Basket, if r.female { 0.22 } else { 0.07 })]),
        1850..1930 => pick(if r.female { &[(Handbag, 0.16), (Basket, 0.12)] } else if formal { &[(Briefcase, 0.30)] } else { &[(Basket, 0.03)] }),
        1930..1980 => pick(if r.occupation == "student" { &[(ShoulderBag, 0.45)] } else if r.female { &[(Handbag, 0.46), (ShoulderBag, 0.08), (Basket, 0.05)] } else if formal { &[(Briefcase, 0.36)] } else { &[(Briefcase, 0.07)] }),
        _ if r.age < 13.0 => pick(&[(Backpack, if r.activity == Activity::School { 0.85 } else { 0.18 })]),
        _ if r.occupation == "student" => pick(&[(Backpack, 0.70), (ShoulderBag, if r.female { 0.18 } else { 0.05 })]),
        _ if r.female => pick(&[(ShoulderBag, 0.38), (Handbag, 0.15), (Backpack, if r.age < 60.0 { 0.15 } else { 0.05 })]),
        _ => pick(&[(Briefcase, if formal { 0.18 } else { 0.03 }), (Backpack, if r.age < 65.0 { 0.27 } else { 0.10 }), (ShoulderBag, 0.05)]),
    }
}

/// On duty in the open: no bags.
fn on_duty(r: &Resident) -> bool {
    r.trip.is_none() && r.activity == Activity::Work
        && matches!(r.occupation.as_str(), "police officer" | "security guard" | "guard" | "nurse" | "orderly" | "firefighter" | "builder" | "foreman" | "cook" | "waiter" | "bartender" | "farmer" | "farmhand" | "groundskeeper" | "attendant")
}

/// Whether the place they set off from is one they have been shopping at.
pub fn from_shops(r: &Resident, from: Option<usize>, places: &[Place]) -> bool {
    let Some(p) = from.filter(|p| r.workplace != Some(*p)).and_then(|p| places.get(p)) else { return false };
    p.offer_bits() & 1 << 4 != 0 && quirk(r.id, 64 ^ (r.at.unwrap_or(0) as u64) << 8) < 0.78
}

/// Whether they walk under an umbrella of their own: two who walk close together share one.
pub fn under_own(r: &Resident, lead: Option<&Resident>, year: i32, falling: f32) -> bool {
    umbrella(r, year, falling) && !lead.is_some_and(|l| quirk(r.id, 32) < 0.5 && umbrella(l, year, falling))
}

/// What they have with them, but for the phone. `lead`: whoever they walk beside. `shopped`: see `from_shops`.
pub fn has(r: &Resident, lead: Option<&Resident>, year: i32, n: &Now, shopped: bool) -> u16 {
    let mut set = 0;
    let up = under_own(r, lead, year, n.falling);
    if up {
        set |= Thing::Umbrella.bit();
    }
    if on_duty(r) {
        return set;
    }
    let own = bag(r, year);
    let stay = r.at.unwrap_or(0) as u64;
    let roll = quirk(r.id, 65 ^ stay << 8);
    let bought = shopped || r.age >= 14.0 && matches!(r.activity, Activity::Shopping | Activity::Leisure | Activity::Socialise | Activity::Home) && roll < 0.11;
    let home = r.activity == Activity::Home && r.trip.is_some() && r.age > 17.0 && !up;
    if home && year >= 1900 && roll > 0.975 {
        set |= Thing::Parcel.bit();
    } else if bought && r.age >= 9.0 {
        set |= if year >= 1900 { Thing::ShoppingBag } else { Thing::Basket }.bit();
    }
    if let Some(b) = own {
        // (one bag in a hand is enough)
        if set & IN_HAND & !Thing::Umbrella.bit() == 0 || b == Thing::ShoulderBag || b == Thing::Backpack {
            set |= b.bit();
        }
    }
    let coffee = if (6.5..10.5).contains(&n.hour) { 0.11 } else if (12.0..16.0).contains(&n.hour) { 0.055 } else { 0.015 };
    if year >= 1990 && r.age >= 16.0 && quirk(r.id, 66 ^ stay << 8) < coffee && hands(set) < 2 {
        set |= Thing::Cup.bit();
    }
    set
}

fn hands(set: u16) -> u32 {
    (set & IN_HAND).count_ones() + (set & Thing::Parcel.bit() != 0) as u32
}

/// Fit what they have to what they do now, and the clip to what they hold. `clip` is what they would do with empty
/// hands; `stance` where they stand, None on the way; `alone`: nobody walks with them.
pub fn settle(r: &Resident, set: &mut u16, clip: &'static str, stance: Option<Stance>, year: i32, n: &Now, alone: bool) -> &'static str {
    if matches!(stance, Some(Stance::Work | Stance::Dance | Stance::Play | Stance::Cower)) || clip.starts_with("crouch") || matches!(clip, "fix_kneel" | "dance" | "jump") {
        *set = 0;
        return clip;
    }
    if stance == Some(Stance::Sit) {
        *set &= Thing::Umbrella.bit() | Thing::Cup.bit() | Thing::Backpack.bit();
    }
    if stance == Some(Stance::Eat) && year >= 1990 && hands(*set) < 2 && quirk(r.id, 67) < 0.7 {
        *set |= Thing::Cup.bit();
    }
    let phase = (n.t * (0.03 + 0.015 * quirk(r.id, 68) as f64) + quirk(r.id, 69) as f64 * 60.0) as u64;
    let roll = quirk(r.id, 0x9_0000 + phase);
    // (to look at: from about 2008. The young more than the old, hardly anybody in company or in the rain)
    let keen = if r.age < 11.0 { 0.0 } else if r.age < 35.0 { 1.4 } else if r.age < 60.0 { 0.9 } else { 0.35 } * if alone { 1.0 } else { 0.3 } * if n.falling > 0.1 { 0.6 } else { 1.0 };
    let (calls, reads) = (year >= 1995 && r.age >= 11.0, year >= 2008 && r.age >= 11.0);
    let free = hands(*set) < 2;
    let rest = || if roll < 0.35 { "idle_shift" } else if roll < 0.55 { "idle_look" } else { "idle" };
    let mut out = clip;
    match clip {
        "idle_phone" => {
            // (mostly a look at the screen, sometimes a call)
            let how = quirk(r.id, 0xa_0000 + phase);
            if free && (reads && how < 0.78) {
                *set |= Thing::Phone.bit();
                out = if roll < 0.4 { "idle_shift" } else { "idle" };
            } else if free && calls || stance == Some(Stance::Report) && calls {
                *set |= Thing::Call.bit();
                out = "idle";
            } else {
                out = "idle_fold_arms";
            }
        }
        "sit_idle" if reads && free && roll < 0.30 * keen => *set |= Thing::Phone.bit(),
        "walk" | "walk_slow" | "walk_fast" | "walk_formal" if free => {
            if reads && roll < 0.17 * keen {
                *set |= Thing::Phone.bit();
            } else if calls && roll > 1.0 - 0.055 * keen {
                *set |= Thing::Call.bit();
            }
        }
        "jog" | "run" | "sprint" => {
            *set &= !Thing::Cup.bit();
            if r.mood.fear > 0.4 {
                *set &= !IN_HAND;
            }
        }
        _ => {}
    }
    // folded arms and hands on hips want both hands
    if *set & IN_HAND != 0 && matches!(out, "idle_fold_arms" | "idle_hip" | "idle_clasp" | "idle_back" | "yes") {
        out = rest();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(l: &[Resident], f: impl Fn(&Resident) -> bool) -> f32 {
        l.iter().filter(|r| f(r)).count() as f32 / l.len().max(1) as f32
    }

    fn adults() -> Vec<Resident> {
        super::super::tests::some_people(3000).into_iter().filter(|r| r.age >= 18.0).collect()
    }

    #[test]
    fn umbrellas_come_with_the_rain_and_the_century() {
        let l = adults();
        assert_eq!(share(&l, |r| umbrella(r, 2025, 0.0)), 0.0);
        let (drizzle, pours) = (share(&l, |r| umbrella(r, 2025, 0.12)), share(&l, |r| umbrella(r, 2025, 0.8)));
        assert!(drizzle > 0.1 && drizzle < pours && (0.55..0.85).contains(&pours), "{drizzle} {pours}");
        assert_eq!(share(&l, |r| umbrella(r, 1250, 0.8)), 0.0);
    }

    #[test]
    fn a_street_has_bags_phones_and_empty_hands() {
        let l = adults();
        let now = |t: f64| Now { hour: 12.0, t, falling: 0.0 };
        let worn = Thing::ShoulderBag.bit() | Thing::Backpack.bit() | Thing::Handbag.bit() | Thing::Briefcase.bit();
        let bags = share(&l, |r| has(r, None, 2025, &now(0.0), false) & worn != 0);
        assert!((0.3..0.7).contains(&bags), "{bags}");
        assert!(share(&l, |r| has(r, None, 2025, &now(0.0), true) & Thing::ShoppingBag.bit() != 0) > 0.8);
        let walk = |year: i32, bit: u16| share(&l, |r| { let mut s = has(r, None, year, &now(50.0), false); settle(r, &mut s, "walk", None, year, &now(50.0), true); s & bit != 0 });
        let reads = walk(2025, Thing::Phone.bit());
        assert!((0.08..0.26).contains(&reads), "{reads}");
        for y in [1250, 1960] {
            assert_eq!(walk(y, Thing::Phone.bit() | Thing::Call.bit() | if y < 1900 { Thing::Umbrella.bit() | Thing::Cup.bit() | Thing::ShoppingBag.bit() } else { 0 }), 0.0, "{y}");
        }
    }

    #[test]
    fn nobody_has_three_hands_or_folds_arms_round_a_bag() {
        for r in adults() {
            for t in 0..30 {
                let n = Now { hour: 9.0, t: t as f64 * 20.0, falling: 0.5 };
                for clip in ["idle_phone", "walk", "idle_fold_arms", "sit_idle"] {
                    let mut s = has(&r, None, 2025, &n, t % 2 == 0);
                    let c = settle(&r, &mut s, clip, None, 2025, &n, true);
                    assert!(hands(s) <= 2, "{:?}", crate::carry::names(s));
                    assert!(s & IN_HAND == 0 || c != "idle_fold_arms");
                }
            }
        }
    }
}
