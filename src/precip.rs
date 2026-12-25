//! Rain and snow drawn in the world (shaders/precip.wgsl): drops and flakes in boxes that wrap round the camera, the
//! splashes drops make where they land, and curtains far off. The GPU makes all of it from the instance number; here
//! are only how many of each to draw, and the few running sums (how far things have fallen, where the wind has
//! carried them) that must not jump when the weather changes.

use crate::renderer::Globals;
use glam::{DVec3, Vec3};

/// Everything repeats after this many metres: a whole number of times each box (8, 10, 16, 30, 60 and 90 m) and the splashes'
/// cells (0.24 m).
const WRAP: f64 = 1440.0;
/// Speeds are sixteenths of the fastest, so a fall wrapped at sixteen times `WRAP` fits every box at every speed.
const WRAP_FALL: f64 = WRAP * 16.0;
/// The clock of eddies and splashes (s): 8 pi.
const WRAP_CLOCK: f64 = 8.0 * std::f64::consts::PI;
/// m/s of the fastest drop and flake (precip.wgsl).
const DROP_V: f64 = 9.0;
const FLAKE_V: f64 = 1.6;
/// Most drops and flakes: a quarter in each of four boxes (precip.wgsl box_of, snow_box_of).
const DROPS: f32 = 44_000.0;
const FLAKES: f32 = 100_000.0;
/// Cells of splashes round the camera, a side (precip.wgsl CELLS).
const CELLS: u32 = 84;
/// Sides of a curtain's tube (precip.wgsl VEIL_SIDES).
const VEIL_SIDES: u32 = 48;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    off: [f32; 4],
    fall: [f32; 4],
    wind: [f32; 4],
    cam_v: [f32; 4],
    cam: [f32; 4],
}

/// How many of each to draw this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub rain: u32,
    pub snow: u32,
    pub splashes: u32,
    pub veils: u32,
}

impl Counts {
    pub fn any(&self) -> bool {
        self.rain + self.snow > 0
    }
}

/// The running sums.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    carried: DVec3,
    drop: f64,
    flake: f64,
    clock: f64,
    time: Option<f32>,
}

/// The wind (m/s) for the `wind` setting at `t` seconds: the direction the plants sway in (common.wgsl wind_gust), with
/// gusts that come and go.
fn wind_at(wind: f32, t: f64) -> Vec3 {
    let t = t as f32;
    let gust = 1.0 + 0.22 * (t * 0.53).sin() + 0.16 * (t * 1.27 + 1.3).sin() + 0.08 * (t * 2.9 + 0.4).sin();
    Vec3::new(0.9439, 0.0, 0.3304) * (2.1 * wind.max(0.0) * gust)
}

impl State {
    fn step(&mut self, g: &Globals) -> (Uniform, Counts) {
        let now = g.cam_pos[3];
        let dt = self.time.map_or(0.0, |t| now - t);
        let dt = if (0.0..0.25).contains(&dt) { dt as f64 } else { 1.0 / 60.0 };
        self.time = Some(now);
        // (above the clouds nothing falls)
        let below = 1.0 - ((g.space[0] - 1900.0) / 400.0).clamp(0.0, 1.0);
        let air = if g.misc[3] > 0.0 { 0.0 } else { (1.0 - g.space[3]) * below };
        let rain = (g.style[3] * air).clamp(0.0, 1.0);
        let snow = ((g.inertial[2][3].fract() / 0.9) * air).clamp(0.0, 1.0);
        let (rain, snow) = (if rain > 0.01 { rain } else { 0.0 }, if snow > 0.01 { snow } else { 0.0 });
        if rain + snow <= 0.0 {
            return Default::default();
        }
        let wind = wind_at(g.fog[3], self.clock);
        self.carried = (self.carried + wind.as_dvec3() * dt).map(|v| v.rem_euclid(WRAP));
        self.drop = (self.drop + DROP_V * dt).rem_euclid(WRAP_FALL);
        self.flake = (self.flake + FLAKE_V * dt).rem_euclid(WRAP_FALL);
        self.clock = (self.clock + dt).rem_euclid(WRAP_CLOCK);
        let cam = DVec3::new(g.cam_pos[0] as f64, g.cam_pos[1] as f64, g.cam_pos[2] as f64);
        let off = (self.carried - cam).map(|v| v.rem_euclid(WRAP)).as_vec3();
        let cam_v = if dt > 1e-4 { (Vec3::new(g.cam_delta[0], g.cam_delta[1], g.cam_delta[2]) / dt as f32).clamp_length_max(90.0) } else { Vec3::ZERO };
        let u = Uniform {
            off: [off.x, off.y, off.z, rain],
            fall: [self.drop as f32, self.flake as f32, self.clock as f32, snow],
            wind: [wind.x, wind.y, wind.z, if g.light[3] > 0.5 { 1.0 } else { 0.0 }],
            cam_v: [cam_v.x, cam_v.y, cam_v.z, 0.0],
            cam: [cam.x.rem_euclid(WRAP) as f32, cam.z.rem_euclid(WRAP) as f32, 0.0, 0.0],
        };
        let c = Counts {
            rain: (DROPS * rain.powf(0.8)) as u32,
            snow: (FLAKES * snow.powf(0.7)) as u32,
            splashes: if rain > 0.0 { CELLS * CELLS } else { 0 },
            veils: if rain > 0.2 || snow > 0.1 { 3 } else { 0 },
        };
        (u, c)
    }
}

pub struct Precip {
    state: State,
    pub counts: Counts,
    buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
    p_veil: wgpu::RenderPipeline,
    p_rain: wgpu::RenderPipeline,
    p_snow: wgpu::RenderPipeline,
    p_splash: wgpu::RenderPipeline,
}

impl Precip {
    /// `scene`: the layouts of the scene's globals and pass uniform (groups 0 and 1).
    pub fn new(device: &wgpu::Device, m: &wgpu::ShaderModule, scene: [&wgpu::BindGroupLayout; 2], depth: Option<wgpu::DepthStencilState>, multisample: wgpu::MultisampleState, cache: Option<&wgpu::PipelineCache>) -> Precip {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("precip"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("precip"), size: std::mem::size_of::<Uniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("precip"), layout: &bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }] });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("precip"), bind_group_layouts: &[Some(scene[0]), Some(scene[1]), Some(&bgl)], immediate_size: 0 });
        use wgpu::{BlendComponent, BlendFactor as F, BlendOperation::Add};
        let blend = wgpu::BlendState {
            color: BlendComponent { src_factor: F::One, dst_factor: F::OneMinusSrcAlpha, operation: Add },
            // (what is covered is marked in the target's alpha for fs_taa)
            alpha: BlendComponent { src_factor: F::Zero, dst_factor: F::OneMinusSrcAlpha, operation: Add },
        };
        let pipe = |name: &str, marks: bool| {
            let (vs, fs) = (format!("vs_{name}"), format!("fs_{name}"));
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: m, entry_point: Some(&vs), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: depth.clone(),
                multisample,
                fragment: Some(wgpu::FragmentState {
                    module: m,
                    entry_point: Some(&fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: crate::renderer::HDR_FORMAT, blend: Some(blend), write_mask: if marks { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::COLOR } })],
                }),
                multiview_mask: None,
                cache,
            })
        };
        Precip { state: State::default(), counts: Counts::default(), buf, bg, p_veil: pipe("veil", false), p_rain: pipe("rain", true), p_snow: pipe("snow", true), p_splash: pipe("splash", true) }
    }

    /// Before the frame's passes, with its finished globals.
    pub fn prepare(&mut self, queue: &wgpu::Queue, g: &Globals) {
        let (u, c) = self.state.step(g);
        self.counts = c;
        if c.any() {
            queue.write_buffer(&self.buf, 0, bytemuck::bytes_of(&u));
        }
    }

    /// Into the pass that draws the particles; groups 0 and 1 are the scene's.
    pub fn draw(&self, pass: &mut wgpu::RenderPass) -> u32 {
        let c = self.counts;
        if !c.any() {
            return 0;
        }
        pass.set_bind_group(2, &self.bg, &[]);
        let mut draws = 0;
        for (p, verts, n) in [(&self.p_veil, 6 * VEIL_SIDES, c.veils), (&self.p_splash, 6, c.splashes), (&self.p_rain, 6, c.rain), (&self.p_snow, 6, c.snow)] {
            if n > 0 {
                pass.set_pipeline(p);
                pass.draw(0..verts, 0..n);
                draws += 1;
            }
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn globals(rain: f32, snow: f32, t: f32) -> Globals {
        let mut g: Globals = bytemuck::Zeroable::zeroed();
        g.style[3] = rain;
        g.inertial[2][3] = 30.0 + snow * 0.9;
        g.cam_pos = [120.0, 45.0, -3300.0, t];
        g.fog[3] = 1.0;
        g
    }

    /// Dry weather draws nothing; harder weather draws more; under water, in space and over the clouds nothing falls.
    #[test]
    fn counts_follow_the_weather() {
        let count = |g: &Globals| State::default().step(g).1;
        assert_eq!(count(&globals(0.0, 0.0, 1.0)), Counts::default());
        let (a, b) = (count(&globals(0.2, 0.0, 1.0)), count(&globals(1.0, 0.0, 1.0)));
        assert!(a.rain > 0 && b.rain > 2 * a.rain && b.snow == 0 && b.splashes > 0);
        let s = count(&globals(0.0, 1.0, 1.0));
        assert!(s.snow > 0 && s.rain == 0 && s.splashes == 0);
        let set: [fn(&mut Globals); 3] = [|g| g.misc[3] = 2.0, |g| g.space[3] = 1.0, |g| g.space[0] = 3000.0];
        for f in set {
            let mut g = globals(1.0, 1.0, 1.0);
            f(&mut g);
            assert!(!count(&g).any());
        }
    }

    /// The wrapped sums fit the shader's boxes, cells and speeds, and a change of wind moves nothing by a jump.
    #[test]
    fn sums_wrap_without_a_jump() {
        for b in [8.0, 10.0, 16.0, 30.0, 60.0, 90.0, 0.24] {
            assert!((WRAP / b - (WRAP / b).round()).abs() < 1e-9, "{b}");
        }
        for k in 8..=16 {
            for b in [8.0, 10.0, 16.0, 30.0, 60.0, 90.0, 2.5] {
                let n = WRAP_FALL * k as f64 / 16.0 / b;
                assert!((n - n.round()).abs() < 1e-9, "{k} {b}");
            }
        }
        let mut s = State::default();
        let mut last = s.step(&globals(1.0, 0.0, 0.0)).0;
        for i in 1..600 {
            let mut g = globals(1.0, 0.0, i as f32 / 60.0);
            g.fog[3] = if i > 300 { 4.0 } else { 0.5 };
            let u = s.step(&g).0;
            for k in 0..3 {
                let d = (u.off[k] - last.off[k]).abs();
                assert!(d.min(WRAP as f32 - d) < 0.35, "{i}: {d}");
            }
            last = u;
        }
    }

    #[test]
    fn shader_shares_the_numbers() {
        let s = include_str!("../shaders/precip.wgsl");
        for t in [format!("DROP_V: f32 = {DROP_V:.1}"), format!("FLAKE_V: f32 = {FLAKE_V:.1}"), format!("CELLS: u32 = {CELLS}u"), format!("VEIL_SIDES: u32 = {VEIL_SIDES}u")] {
            assert!(s.contains(&t), "{t}");
        }
    }
}
