//! What the trains are made up of: engines and carriages by technology.

use super::super::sitekit::SiteItem;
use super::super::wheeled;
use super::Rail;
use crate::architect::kit::Kb;

/// The carriages: the models of `wheeled` under their names.
pub fn item(k: &mut Kb, s: &SiteItem) -> bool {
    s.kind.starts_with("coach:") && {
        wheeled::coach(k, s);
        true
    }
}

/// One vehicle of a train: its model, size, the middle of it from the middle of the train, and whether it runs back to
/// front.
#[derive(Clone, Debug)]
pub struct Unit {
    pub kind: String,
    pub size: [f32; 3],
    pub at: f32,
    pub back: bool,
}

/// What a train of the line is made up of, the first vehicle at the end of the line. A train goes back as it came: a
/// steam engine pushes then, and is driven from the last carriage.
pub fn make_up(r: &Rail) -> Vec<Unit> {
    use wheeled::coaches::{size, Build};
    let (build, name, cars) = match r.technology {
        t if t < 6.2 => (Build::Wood, "wood", 4),
        t if t < 7.9 => (Build::Steel, "steel", 4),
        _ => (Build::Unit, "unit", 5),
    };
    let mut l: Vec<(String, [f32; 3], bool)> = vec![];
    if build == Build::Wood {
        l.push(("engine".into(), wheeled::engine_size(false), false));
    }
    for i in 0..cars {
        let (first, last) = (i == 0 && build != Build::Wood, i == cars - 1);
        l.push((format!("coach:{name}{}", if first || last { ":cab" } else { "" }), size(build), last));
    }
    let long: f32 = l.iter().map(|x| x.1[2]).sum();
    let mut at = long * 0.5;
    l.into_iter()
        .map(|(kind, size, back)| {
            at -= size[2];
            Unit { kind, size, at: at + size[2] * 0.5, back }
        })
        .collect()
}
