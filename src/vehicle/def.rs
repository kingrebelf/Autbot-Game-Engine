//! A vehicle as the importer hands it to the simulation: nodes, beams and the rest, in BeamNG's frame
//! (metres; +X to the vehicle's left, +Y to its back, +Z up), with every option already resolved.

use glam::DVec3;
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct NodeDef {
    pub id: String,
    pub pos: DVec3,
    pub mass: f64,
    pub friction: f64,
    pub sliding_friction: f64,
    pub collision: bool,
    pub self_collision: bool,
    pub groups: Vec<String>,
    /// tread node of a generated tyre
    pub tire: bool,
    /// which wheel generated it (tyre and hub nodes), for the drivetrain
    pub wheel: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeamKind {
    Normal,
    /// pushes only: no force while longer than its rest length
    Support,
    /// a damper with stops: free (only its own spring and damping) between the bounds, the limit spring outside
    Bounded,
    /// rest length driven by an input (steering)
    Hydro,
    /// a different spring and damping when stretched than when compressed
    Anisotropic,
    /// tyre sidewall: like Normal
    Pressured,
}

#[derive(Clone, Debug)]
pub struct BeamDef {
    pub a: usize,
    pub b: usize,
    pub kind: BeamKind,
    pub spring: f64,
    pub damp: f64,
    pub deform: f64,
    pub strength: f64,
    /// rest length = spawn length * precompression + range
    pub precompression: f64,
    pub precompression_range: f64,
    /// fractions of the rest length a Bounded beam may shorten or lengthen (or metres when `*_range`)
    pub short_bound: f64,
    pub long_bound: f64,
    pub short_range: Option<f64>,
    pub long_range: Option<f64>,
    pub limit_spring: f64,
    pub limit_damp: f64,
    pub limit_damp_rebound: f64,
    /// damping when stretching (rebound); `damp` is when compressing
    pub damp_rebound: f64,
    pub damp_fast: f64,
    pub damp_rebound_fast: f64,
    /// speed (m/s) where the fast damping takes over
    pub damp_split: f64,
    pub spring_expansion: f64,
    pub damp_expansion: f64,
    /// largest permanent shortening / lengthening, as fractions of the length (infinite if none)
    pub deform_limit: f64,
    pub deform_limit_expansion: f64,
    pub break_group: String,
    /// breakGroupType 1: broken when its group breaks, but its own breaking leaves the group whole
    pub break_group_passive: bool,
    pub deform_group: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct HydroDef {
    pub beam: usize,
    /// relative change of length at full input (+1)
    pub factor: f64,
    pub input: String,
    /// how fast the length may change, in input units per second
    pub in_rate: f64,
    pub out_rate: f64,
    pub in_limit: f64,
    pub out_limit: f64,
}

#[derive(Clone, Debug)]
pub struct TorsionDef {
    pub n: [usize; 4],
    pub spring: f64,
    pub damp: f64,
    pub deform: f64,
    pub strength: f64,
}

#[derive(Clone, Debug)]
pub struct SlideDef {
    pub node: usize,
    pub rail: Vec<usize>,
    pub spring: f64,
    pub strength: f64,
    pub capped: bool,
}

#[derive(Clone, Debug)]
pub struct TriangleDef {
    pub n: [usize; 3],
    pub drag: f64,
    pub lift: f64,
    pub collision: bool,
}

#[derive(Clone, Debug)]
pub struct WheelDef {
    pub name: String,
    pub node1: usize,
    pub node2: usize,
    pub arm: Option<usize>,
    pub torque_arm: Option<usize>,
    pub torque_coupling: Option<usize>,
    pub dir: f64,
    pub radius: f64,
    pub width: f64,
    pub hub_radius: f64,
    pub hub_nodes: Vec<usize>,
    pub tire_nodes: Vec<usize>,
    pub brake_torque: f64,
    pub parking_torque: f64,
    pub pressure_psi: f64,
    pub has_tire: bool,
    /// tyre triangles (closed volume, normals outward) the air pressure pushes on
    pub pressure_tris: Vec<[usize; 3]>,
    /// beams whose breaking cuts the drive (half shafts)
    pub axle_beams: Vec<String>,
    pub speedo: bool,
}

#[derive(Clone, Debug)]
pub struct FlexDef {
    pub mesh: String,
    pub groups: Vec<String>,
    pub pos: DVec3,
    /// degrees about x, y, z
    pub rot: DVec3,
    pub scale: DVec3,
    pub non_flex: Vec<String>,
    pub deform_group: String,
    pub part: String,
}

#[derive(Clone, Debug)]
pub struct PropDef {
    pub func: String,
    pub mesh: String,
    pub id_ref: usize,
    pub id_x: usize,
    pub id_y: usize,
    pub base_rotation: DVec3,
    pub rotation: DVec3,
    pub translation: DVec3,
    pub base_translation: DVec3,
    pub min: f64,
    pub max: f64,
    pub offset: f64,
    pub multiplier: f64,
    /// the whole row with its options (lightRange, lightColor, lightBrightness... for SPOTLIGHT props)
    pub data: Value,
}

/// A tuning variable a part declares (`variables`: `$spring_F`, `$springheight_F`...), with the value this
/// configuration resolved it to. Changing one means assembling the vehicle again (`vehicle_tune {vars}`).
#[derive(Clone, Debug, serde::Serialize)]
pub struct VarDef {
    pub name: String,
    pub value: f64,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    pub category: String,
    pub sub_category: String,
    pub title: String,
    pub description: String,
}

/// One powertrain device (`[type, name, inputName, inputIndex, {options}]`), options merged with the part
/// section named after the device.
#[derive(Clone, Debug)]
pub struct DeviceDef {
    pub kind: String,
    pub name: String,
    pub input: String,
    pub input_index: i64,
    pub data: Value,
}

#[derive(Clone, Debug, Default)]
pub struct VehicleDef {
    pub model: String,
    pub config: String,
    pub name: String,
    pub nodes: Vec<NodeDef>,
    pub beams: Vec<BeamDef>,
    pub hydros: Vec<HydroDef>,
    pub torsion: Vec<TorsionDef>,
    pub slides: Vec<SlideDef>,
    pub triangles: Vec<TriangleDef>,
    pub wheels: Vec<WheelDef>,
    pub flexbodies: Vec<FlexDef>,
    pub props: Vec<PropDef>,
    pub devices: Vec<DeviceDef>,
    /// merged named sections of every part (mainEngine, gearbox, differential_R...)
    pub sections: serde_json::Map<String, Value>,
    /// ref, back, left, up nodes (orientation)
    pub ref_nodes: [Option<usize>; 4],
    pub camera: Value,
    /// paint colours (linear RGB) from the configuration
    pub paints: Vec<[f32; 4]>,
    /// the parts used, slot -> part
    pub parts: Vec<(String, String)>,
    /// parts the configuration asks for that are not in the mod (and what stands in for them)
    pub missing: Vec<String>,
    pub substitutes: Vec<String>,
    pub warnings: Vec<String>,
    /// the files the vehicle's meshes come from
    pub mesh_files: Vec<String>,
    pub material_files: Vec<String>,
    /// door, bonnet and boot latches made from the parts' couplers (closed at spawn)
    pub latches: usize,
    pub info: Value,
    /// `glowMap` of every part merged: mesh material -> {simpleFunction: {electric: weight}, off, on, on_intense}
    pub glow_map: serde_json::Map<String, Value>,
    /// the tuning variables of the parts used (see `VarDef`)
    pub variables: Vec<VarDef>,
    /// `camerasInternal` rows (driver, hood...): type, x, y, z in vehicle space
    pub cameras_internal: Vec<(String, DVec3)>,
}

impl VehicleDef {
    pub fn mass(&self) -> f64 {
        self.nodes.iter().map(|n| n.mass).sum()
    }
}
