//! Navigation: pathfinding and wayfinding for NPCs, animals and vehicles, everywhere the
//! engine has rules for: open terrain and forest, water, roads and cities, and the
//! insides of buildings. See docs/NAVIGATION.md.

pub mod agents;
pub mod crowd;
pub mod grid;
pub mod ground;
pub mod plan;
pub mod profile;
pub mod walk;
pub mod world;

pub use ground::{BodyProbe, Ground};
pub use plan::Planner;
pub use profile::Profile;
pub use world::NavWorld;
