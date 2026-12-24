//! Breakable things: objects and building parts that crack, shatter, splinter, topple and collapse.
//!
//! [`hit_entity`] is the one door everything goes through: cars, falling objects, axes, bullets and blasts
//! call it with the energy (joules) they put in, where, and with what push.

use crate::engine::Engine;
use glam::DVec3;

/// What the engine keeps about breakable things (`Engine::breakables`).
#[derive(Default)]
pub struct Breakables {}

/// Put `energy_j` joules into the live entity `id` at `point`, pushed with `impulse` (N s).
///
/// `point` and `impulse` are in the site frame of the body the entity is on (the frame of
/// `Entity::position`). `cause` is one of `destruction::CAUSES`; the active destruction profile decides whether
/// that cause may break things. Damage adds up over hits. Returns true if the entity broke: it (or the part of
/// it that was hit) is then gone from the live list, with fragments in its place, so do not keep using the id.
/// False: it is not breakable, not allowed to break, or only damaged.
pub fn hit_entity(e: &mut Engine, id: u32, energy_j: f64, point: DVec3, impulse: DVec3, cause: &str) -> bool {
    let _ = (e, id, energy_j, point, impulse, cause);
    false
}
