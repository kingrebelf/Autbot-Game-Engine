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
    /// leaves of its carriage's doors that slide together: the side they are on and the way they open, along the
    /// model's x and y
    pub leaf: Option<(f32, f32)>,
}

impl Unit {
    /// Do people travel in it?
    pub fn carriage(&self) -> bool {
        self.leaf.is_none() && self.kind.starts_with("coach:")
    }
    pub fn build(&self) -> wheeled::coaches::Build {
        use wheeled::coaches::Build;
        if self.kind.contains("wood") { Build::Wood } else if self.kind.contains("steel") { Build::Steel } else { Build::Unit }
    }
}

/// What a train of the line is made up of, the first vehicle at the end of the line. A train goes back as it came: a
/// steam engine pushes then, and is driven from the last carriage. The leaves of the doors come after the vehicles.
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
    let mut out: Vec<Unit> = l
        .into_iter()
        .map(|(kind, size, back)| {
            at -= size[2];
            Unit { kind, size, at: at + size[2] * 0.5, back, leaf: None }
        })
        .collect();
    if build == Build::Unit {
        let leaves: Vec<Unit> = out
            .iter()
            .flat_map(|u| {
                [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(side, way): (f32, f32)| {
                    let sign = |v: f32| if v < 0.0 { '-' } else { '+' };
                    let cab = if u.kind.ends_with(":cab") { ":cab" } else { "" };
                    Unit { kind: format!("coach:unit:leaf:{}{}{cab}", sign(side), sign(way)), leaf: Some((side, way)), ..u.clone() }
                })
            })
            .collect();
        out.extend(leaves);
    }
    out
}
