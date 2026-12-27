// Minimal stand-ins for the engine types the architect's drawing code uses.
pub mod treegen {
    use glam::Vec3;
    #[derive(Clone, Copy, Debug)]
    pub struct Vertex { pub pos: [f32; 3], pub normal: u32, pub color: u32, pub uv: [f32; 2], pub flags: u32 }
    pub(crate) fn pack_snorm(v: Vec3) -> u32 {
        let f = |x: f32| ((x.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8 as u32;
        f(v.x) | (f(v.y) << 8) | (f(v.z) << 16)
    }
    fn pack_unorm(c: [f32; 4]) -> u32 { let f = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32; f(c[0]) | (f(c[1]) << 8) | (f(c[2]) << 16) | (f(c[3]) << 24) }
    #[derive(Default, Clone)]
    pub struct Mesh { pub vertices: Vec<Vertex>, pub indices: Vec<u32> }
    #[allow(clippy::too_many_arguments)]
    impl Mesh {
        pub fn vert(&mut self, p: Vec3, n: Vec3, col: Vec3, wind: f32, uv: [f32; 2], mat: u32, ao: f32) -> u32 { self.vert_ex(p, n, col, wind, uv, mat, ao, 0, 0) }
        pub fn vert_ex(&mut self, p: Vec3, n: Vec3, col: Vec3, wind: f32, uv: [f32; 2], mat: u32, ao: f32, lod: u32, layer: u32) -> u32 {
            self.vertices.push(Vertex { pos: p.to_array(), normal: pack_snorm(n.normalize_or_zero()), color: pack_unorm([col.x, col.y, col.z, wind]), uv, flags: mat | (((ao.clamp(0.0, 1.0) * 255.0) as u32) << 8) | ((lod & 15) << 16) | ((layer & 255) << 20) });
            (self.vertices.len() - 1) as u32
        }
        pub fn tri(&mut self, a: u32, b: u32, c: u32) { self.indices.extend_from_slice(&[a, b, c]); }
        pub fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) { self.indices.extend_from_slice(&[a, b, c, a, c, d]); }
        pub fn triangles(&self) -> usize { self.indices.len() / 3 }
        pub fn bounds(&self) -> (Vec3, Vec3) { let mut lo = Vec3::splat(f32::MAX); let mut hi = Vec3::splat(f32::MIN); for v in &self.vertices { let p = Vec3::from(v.pos); lo = lo.min(p); hi = hi.max(p); } (lo, hi) }
        pub fn append(&mut self, o: &Mesh) { let base = self.vertices.len() as u32; self.vertices.extend_from_slice(&o.vertices); self.indices.extend(o.indices.iter().map(|i| i + base)); }
    }
}
pub mod scene {
    #[derive(Clone, Debug, Default)]
    pub struct Entity { pub id: u32, pub name: String, pub mesh: String, pub position: [f32; 3], pub rotation: [f32; 3], pub scale: [f32; 3], pub color: [f32; 3], pub emissive: f32, pub tags: Vec<String>, pub data: serde_json::Value, pub collider: bool, pub body: String, pub interior: String, pub stream: Option<bool>, pub light: Option<crate::lights::EntityLight> }
}
pub mod lights {
    #[derive(Clone, Debug, Default)]
    pub struct EntityLight { pub color: String, pub brightness: f32, pub range: f32, pub spot: f32, pub direction: [f32; 3], pub offset: [f32; 3], pub flicker: f32, pub on: bool, pub dusk: bool, pub shadows: bool, pub size: f32, pub room: Option<Box<crate::roomlight::RoomLight>> }
}
pub mod roomlight {
    pub const MAX_LAMPS: usize = 12;
    pub const MAX_BOXES: usize = 32;
    #[derive(Clone, Debug, Default)]
    pub struct RoomLight { pub centre: [f32; 3], pub half: [f32; 3], pub flux: f32, pub round: f32, pub lamps: Vec<[f32; 6]>, pub windows: Vec<[f32; 5]>, pub boxes: Vec<[f32; 5]>, pub colors: [[f32; 3]; 3], pub open: bool, pub fire: f32, pub fire_at: Option<[f32; 2]> }
    impl RoomLight { pub fn set_lamps(&mut self, all: &[[f32; 5]]) { self.lamps = all.iter().take(MAX_LAMPS).map(|l| [l[0], l[1], l[2], 1.0, l[3], l[4]]).collect(); } pub fn set_windows(&mut self, all: Vec<[f32; 5]>) { self.windows = all; } }
}
pub mod engine {
    pub fn frame_pool() -> &'static rayon::ThreadPool {
        static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().build().unwrap())
    }
    #[derive(Clone, Debug, Default)]
    pub struct StampDef { pub road_end: Option<[f32; 3]>, pub x: f32, pub z: f32, pub radius: f32, pub height: f32, pub kind: f32, pub falloff: f32, pub body: String }
}
pub mod nav { pub mod world {
    #[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
    pub struct RoadSpec { pub points: Vec<[f32; 2]>, pub kind: Option<String>, pub width: Option<f32>, pub speed: Option<f32>, pub oneway: bool, pub bridge: bool, pub name: String }
    pub struct RoadKind { pub width: f32, pub speed: f32 }
    impl RoadKind { pub fn named(_: &str) -> Option<RoadKind> { None } }
} }

/// The prop library's models are the engine's business.
pub mod propmesh {
    pub const NEAR_TRIS: usize = 0;
    pub fn load(_: &std::path::Path, _: usize, _: bool) -> Option<crate::treegen::Mesh> {
        None
    }
}

/// Pieces of broken things are the engine's business.
pub mod breakables {
    pub fn mesh_from_data(_: &serde_json::Value) -> Option<crate::treegen::Mesh> {
        None
    }
}
pub mod world { pub mod snapshot { pub fn short(_: &mut serde_json::Value) {} } }
