//! Things that move by themselves, for the temporal smoothing.
//!
//! The smoothing (postfx.wgsl `fs_taa`) blends each frame with the ones before it, and has to know where a point was
//! on screen. For the world that follows from its depth and the camera. A car or a person has moved as well: looked up
//! at the wrong place, its history smears into a trail and it never gets smooth. So the few hundred of them near
//! enough to matter are drawn once more, with this frame's place and the last one's, into the motion texture
//! (shaders/motion.wgsl). Limbs follow the body they belong to.

use crate::renderer::{EntityDraw, MeshRange};
use glam::{DMat3, DVec3, Mat3, Mat4, Vec3};
use std::sync::{Arc, OnceLock};

/// Most movers drawn in a frame, the nearest first.
const MOST: usize = 512;
/// Not beyond this many times its own radius (some 5 pixels across at 1080p).
const REACH: f32 = 400.0;
/// The radius taken for meshes that have none of their own because they change shape (people, cars).
const ALIVE: f32 = 2.0;

/// The two places, relative to this frame's camera.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MoverGpu {
    pub now: [[f32; 4]; 4],
    pub was: [[f32; 4]; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct Mover {
    pub mesh: MeshRange,
    pub gpu: MoverGpu,
}

impl Mover {
    fn radius(mesh: MeshRange, now: &Mat4) -> f32 {
        let size = Vec3::new(now.x_axis.truncate().length_squared(), now.y_axis.truncate().length_squared(), now.z_axis.truncate().length_squared()).max_element().sqrt();
        (if mesh.radius.is_finite() { mesh.radius } else { ALIVE }) * size
    }

    /// None when it has not moved, or is too far away for it to show.
    pub fn new(mesh: MeshRange, now: Mat4, was: Mat4) -> Option<Mover> {
        let r = Self::radius(mesh, &now);
        let step = (now.w_axis - was.w_axis).truncate().length();
        let turn = (now.x_axis - was.x_axis).length().max((now.y_axis - was.y_axis).length()).max((now.z_axis - was.z_axis).length());
        // (a jump of many metres in a frame is not a movement: it was put there)
        (step + turn * r > 1e-4 && step < 20.0 && now.w_axis.truncate().length() < REACH * r).then_some(Mover { mesh, gpu: MoverGpu { now: now.to_cols_array_2d(), was: was.to_cols_array_2d() } })
    }
}

/// What a tracked thing is, with its own number: cars, far traffic and the pieces of the player's body are not entities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Vehicle(u32),
    /// a wheel of a vehicle, or its driver
    Part(u32, u8),
    Traffic(u32),
    Player(u32),
    Resident(u32),
    /// something an entity carries (carry/)
    Carried(u32, u8),
}

/// Where a tracked thing is in this frame, and how it moved since the last.
pub struct Seen {
    key: Key,
    place: Place,
    mover: Option<Mover>,
}

/// Remembers where the tracked things were, on their body (the render axes change).
#[derive(Default)]
pub struct Tracker {
    last: Arc<Before>,
    next: Vec<(Key, Place)>,
    pub found: Vec<Mover>,
}

type Place = (DVec3, Mat3);
type Places = rustc_hash::FxHashMap<Key, Place>;

/// Where the things were in the last frame. Putting thousands of them into a map takes a third of a millisecond, so one
/// of the frame's threads does it while the frame goes on. Whoever asks before it has begun does it instead.
#[derive(Default)]
struct Before {
    list: Vec<(Key, Place)>,
    map: OnceLock<Places>,
}

impl Before {
    fn new(list: Vec<(Key, Place)>) -> Arc<Before> {
        let many = list.len() > 256;
        let made = Arc::new(Before { list, map: OnceLock::new() });
        if many {
            let b = made.clone();
            crate::engine::frame_pool().spawn(move || _ = b.places());
        }
        made
    }

    fn places(&self) -> &Places {
        self.map.get_or_init(|| self.list.iter().copied().collect())
    }
}

impl Tracker {
    /// `d` is drawn in this frame, on the body whose frame is at `b2r`, `center` relative to the camera.
    pub fn track(&mut self, key: Key, d: &EntityDraw, b2r: DMat3, center: DVec3) {
        if let Some(seen) = self.see(key, d, b2r, center) {
            self.keep(seen);
        }
    }

    /// The part of `track` that changes nothing, for many at once on several threads; `keep` what it returns. None when
    /// it is too far away for a movement to show.
    pub fn see(&self, key: Key, d: &EntityDraw, b2r: DMat3, center: DVec3) -> Option<Seen> {
        let now = Mat4::from_cols_array_2d(&d.gpu.model);
        // (a big city has thousands of cars and people under way, most of them too far off for their movement to show)
        if now.w_axis.truncate().length() > REACH * Mover::radius(d.mesh, &now) * 1.1 {
            return None;
        }
        let r2b = b2r.transpose();
        let place = (r2b * (now.w_axis.truncate().as_dvec3() - center), r2b.as_mat3() * Mat3::from_mat4(now));
        let mover = self.last.places().get(&key).and_then(|(p, m)| {
            let was = Mat4::from_translation((b2r * *p + center).as_vec3()) * Mat4::from_mat3(b2r.as_mat3() * *m);
            Mover::new(d.mesh, now, was)
        });
        Some(Seen { key, place, mover })
    }

    pub fn keep(&mut self, seen: Seen) {
        self.found.extend(seen.mover);
        self.next.push((seen.key, seen.place));
    }

    /// The frame's movers, the nearest where there are too many.
    pub fn finish(&mut self) -> Vec<Mover> {
        let n = self.next.len();
        self.last = Before::new(std::mem::replace(&mut self.next, Vec::with_capacity(n + 64)));
        let mut all = std::mem::take(&mut self.found);
        if all.len() > MOST {
            let d = |m: &Mover| Vec3::from_slice(&m.gpu.now[3][..3]).length_squared();
            all.select_nth_unstable_by(MOST, |a, b| d(a).total_cmp(&d(b)));
            all.truncate(MOST);
        }
        all
    }
}

/// The pass that draws them.
pub struct MotionPass {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

impl MotionPass {
    pub fn new(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout, vertex: wgpu::VertexBufferLayout, depth: &wgpu::TextureView) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("movers"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("movers"), bind_group_layouts: &[Some(bgl_globals), Some(&bgl)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("movers"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[Some(vertex)] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: crate::postfx::MOTION, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("movers"), size: (MOST * size_of::<MoverGpu>()) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bg = Self::bind(device, &bgl, &buf, depth);
        MotionPass { pipeline, bgl, buf, bg }
    }

    fn bind(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, buf: &wgpu::Buffer, depth: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("movers"),
            layout: bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth) }],
        })
    }

    /// The scene's depth is another texture now.
    pub fn resize(&mut self, device: &wgpu::Device, depth: &wgpu::TextureView) {
        self.bg = Self::bind(device, &self.bgl, &self.buf, depth);
    }

    pub fn upload(&self, queue: &wgpu::Queue, movers: &[Mover]) {
        let list: Vec<MoverGpu> = movers.iter().take(MOST).map(|m| m.gpu).collect();
        if !list.is_empty() {
            queue.write_buffer(&self.buf, 0, bytemuck::cast_slice(&list));
        }
    }

    /// Draw into the open motion pass (group 0 holds the globals).
    pub fn draw(&self, pass: &mut wgpu::RenderPass, vertices: &wgpu::Buffer, indices: &wgpu::Buffer, movers: &[Mover]) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.bg, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for (i, m) in movers.iter().take(MOST).enumerate() {
            let r = &m.mesh;
            pass.draw_indexed(r.first_index..r.first_index + r.index_count, r.base_vertex, i as u32..i as u32 + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::EntGpu;
    use bytemuck::Zeroable;

    fn car(at: Vec3) -> EntityDraw {
        EntityDraw { mesh: MeshRange { first_index: 0, index_count: 3, base_vertex: 0, radius: f32::INFINITY }, gpu: EntGpu { model: Mat4::from_translation(at).to_cols_array_2d(), ..EntGpu::zeroed() } }
    }

    /// The camera moves and the axes turn: what stands still on its body has not moved, what drives has, by its own
    /// step and not the camera's.
    #[test]
    fn only_what_moves_by_itself_is_a_mover() {
        let mut t = Tracker::default();
        let (stands, drives) = (DVec3::new(10.0, 0.0, -30.0), DVec3::new(-4.0, 0.0, -20.0));
        let mut found = vec![];
        for f in 0..2 {
            let b2r = DMat3::from_rotation_y(0.3 * f as f64);
            let center = DVec3::new(0.0, -1.7, 0.5 * f as f64);
            let step = DVec3::new(0.0, 0.0, 0.2 * f as f64);
            for (id, p) in [(1, stands), (2, drives + step)] {
                let d = EntityDraw { gpu: EntGpu { model: (Mat4::from_translation((b2r * p + center).as_vec3()) * Mat4::from_mat3(b2r.as_mat3())).to_cols_array_2d(), ..EntGpu::zeroed() }, ..car(Vec3::ZERO) };
                t.track(Key::Vehicle(id), &d, b2r, center);
            }
            found = t.finish();
            assert_eq!(found.len(), f);
        }
        let (now, was) = (Mat4::from_cols_array_2d(&found[0].gpu.now), Mat4::from_cols_array_2d(&found[0].gpu.was));
        assert!(((now.w_axis - was.w_axis).truncate().length() - 0.2).abs() < 1e-4);
    }

    /// Many at once: their places come from another thread, or from whoever asks first.
    #[test]
    fn a_crowd_is_followed_from_frame_to_frame() {
        let mut t = Tracker::default();
        for frame in 0..4 {
            for i in 0..1000u32 {
                t.track(Key::Resident(i), &car(Vec3::new(i as f32 * 0.01, 0.0, 5.0 + frame as f32 * 0.1)), DMat3::IDENTITY, DVec3::ZERO);
            }
            assert_eq!(t.finish().len(), if frame == 0 { 0 } else { MOST });
        }
    }

    #[test]
    fn far_ones_and_jumps_are_left_out() {
        let mesh = car(Vec3::ZERO).mesh;
        let at = |x: f32, z: f32| Mat4::from_translation(Vec3::new(x, 0.0, z));
        assert!(Mover::new(mesh, at(0.1, -50.0), at(0.0, -50.0)).is_some());
        assert!(Mover::new(mesh, at(0.1, -5000.0), at(0.0, -5000.0)).is_none());
        assert!(Mover::new(mesh, at(100.0, -50.0), at(0.0, -50.0)).is_none());
        assert!(Mover::new(mesh, at(0.0, -50.0), at(0.0, -50.0)).is_none());
    }
}
