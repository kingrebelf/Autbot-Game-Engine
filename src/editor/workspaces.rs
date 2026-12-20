//! Workspaces: named branches of work by one agent, optionally owning a region of the world.
//!
//! Every journaled change carries the workspace it was made in. A workspace with a claimed region
//! refuses edits inside that region by other authors (entity positions before and after the change,
//! and terrain edit centres), unless they pass the workspace's name as `_workspace`. Claims are
//! cooperative: authors name themselves with `_agent`, so a claim is a guard against accidents between
//! agents that work together, not a security boundary.

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Region {
    Circle { x: f32, z: f32, radius: f32 },
    Rect { min: [f32; 2], max: [f32; 2] },
}

impl Region {
    /// `{x, z, radius}` or `{min: [x, z], max: [x, z]}` (3-number points are read as [x, y, z]).
    pub fn parse(v: &Value) -> Result<Region, String> {
        let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32);
        if let (Some(x), Some(z)) = (f("x"), f("z")) {
            let radius = f("radius").ok_or("region {x, z} needs a radius")?;
            if !(radius > 0.0 && radius.is_finite() && x.is_finite() && z.is_finite()) {
                return Err("region radius must be a positive number".into());
            }
            return Ok(Region::Circle { x, z, radius });
        }
        let pt = |k: &str| -> Result<[f32; 2], String> {
            let a = v.get(k).and_then(|a| a.as_array()).ok_or_else(|| format!("region needs {{x, z, radius}} or {{min: [x, z], max: [x, z]}} (no '{k}')"))?;
            let n: Vec<f32> = a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
            match n.len() {
                2 => Ok([n[0], n[1]]),
                3 => Ok([n[0], n[2]]),
                _ => Err(format!("region '{k}' must be [x, z] or [x, y, z]")),
            }
        };
        let (a, b) = (pt("min")?, pt("max")?);
        Ok(Region::Rect { min: [a[0].min(b[0]), a[1].min(b[1])], max: [a[0].max(b[0]), a[1].max(b[1])] })
    }

    pub fn contains(&self, p: [f32; 2]) -> bool {
        match self {
            Region::Circle { x, z, radius } => (p[0] - x).powi(2) + (p[1] - z).powi(2) <= radius * radius,
            Region::Rect { min, max } => p[0] >= min[0] && p[0] <= max[0] && p[1] >= min[1] && p[1] <= max[1],
        }
    }

    fn bbox(&self) -> ([f32; 2], [f32; 2]) {
        match self {
            Region::Circle { x, z, radius } => ([x - radius, z - radius], [x + radius, z + radius]),
            Region::Rect { min, max } => (*min, *max),
        }
    }

    pub fn overlaps(&self, o: &Region) -> bool {
        match (self, o) {
            (Region::Circle { x, z, radius }, Region::Circle { x: x2, z: z2, radius: r2 }) => (x - x2).powi(2) + (z - z2).powi(2) < (radius + r2).powi(2),
            (Region::Circle { x, z, radius }, Region::Rect { min, max }) | (Region::Rect { min, max }, Region::Circle { x, z, radius }) => {
                let cx = x.clamp(min[0], max[0]);
                let cz = z.clamp(min[1], max[1]);
                (x - cx).powi(2) + (z - cz).powi(2) < radius * radius
            }
            _ => {
                let ((a0, a1), (b0, b1)) = (self.bbox(), o.bbox());
                a0[0] < b1[0] && b0[0] < a1[0] && a0[1] < b1[1] && b0[1] < a1[1]
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Workspace {
    pub name: String,
    pub owner: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub region: Option<Region>,
    pub claimed: bool,
    /// "open" or "merged".
    pub status: String,
    pub created: f64,
    /// The journal seq when it was created.
    pub created_seq: u64,
}

impl Workspace {
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }
}

/// The first claimed workspace (not `own`, and not owned by `author`) whose region holds one of `points`.
pub fn violation<'a>(wss: &'a [Workspace], author: &str, own: &str, points: &[[f32; 2]]) -> Option<(&'a Workspace, [f32; 2])> {
    for w in wss.iter().filter(|w| w.claimed && w.is_open() && w.owner != author && w.name != own) {
        if let Some(r) = &w.region
            && let Some(p) = points.iter().find(|p| r.contains(**p)) {
                return Some((w, *p));
            }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn regions_parse_contain_and_overlap() {
        let c = Region::parse(&json!({"x": 0, "z": 0, "radius": 10})).unwrap();
        assert!(c.contains([3.0, 4.0]) && !c.contains([8.0, 8.0]));
        let r = Region::parse(&json!({"min": [20, 0, 20], "max": [5, 0, 5]})).unwrap();
        assert_eq!(r, Region::Rect { min: [5.0, 5.0], max: [20.0, 20.0] });
        assert!(r.contains([10.0, 10.0]) && !r.contains([0.0, 0.0]));
        assert!(c.overlaps(&r)); // corner (5,5) is 7.07 from the centre
        assert!(!Region::parse(&json!({"x": 100, "z": 0, "radius": 5})).unwrap().overlaps(&c));
        assert!(Region::parse(&json!({"x": 1})).is_err());
        assert!(Region::parse(&json!({"x": 1, "z": 1, "radius": -1})).is_err());
    }
}
