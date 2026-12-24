//! The marched clouds of the sky dome at half the resolution (`clouds_half` in sky.wgsl).
//!
//! The march is most of what the sky costs, and nothing in it is finer than a pixel and a half (`g_cl_pix`), so a
//! quarter of the rays carry all of it. The half-size pixels sit on another corner of their 2x2 block each frame and the
//! temporal anti-aliasing puts the four together. Pixels that last frame's depth pyramid says are hidden behind trees or
//! hills are left out and marked; a sky pixel that finds a marked one beside it marches its own ray, so a mistaken guess
//! costs a little time and never shows.

use crate::skyatmo::out_entry;

pub struct SkyClouds {
    pipeline: wgpu::ComputePipeline,
    bgl_out: wgpu::BindGroupLayout,
    /// Group 2 of the sky dome's pipeline.
    pub bgl_read: wgpu::BindGroupLayout,
    bg_out: wgpu::BindGroup,
    pub bg_read: wgpu::BindGroup,
    size: (u32, u32),
}

/// Size of the half-resolution target of a `w` x `h` picture: one pixel per 2x2 block, broken blocks at the edge too.
fn half(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(2).max(1), h.div_ceil(2).max(1))
}

impl SkyClouds {
    /// `module`: sky.wgsl for the globals without ray tracing (`bgl_globals`), `bgl_hiz`: `HiZ::bgl_cull`.
    pub fn new(device: &wgpu::Device, module: &wgpu::ShaderModule, bgl_globals: &wgpu::BindGroupLayout, bgl_hiz: &wgpu::BindGroupLayout, w: u32, h: u32) -> Self {
        let bgl_out = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("half clouds out"), entries: &[out_entry(0)] });
        let bgl_read = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("half clouds"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("half clouds"), bind_group_layouts: &[Some(bgl_globals), Some(&bgl_out), Some(bgl_hiz)], immediate_size: 0 });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("half clouds"),
            layout: Some(&layout),
            module,
            entry_point: Some("clouds_half"),
            compilation_options: Default::default(),
            cache: None,
        });
        let size = half(w, h);
        let (bg_out, bg_read) = Self::target(device, &bgl_out, &bgl_read, size);
        SkyClouds { pipeline, bgl_out, bgl_read, bg_out, bg_read, size }
    }

    fn target(device: &wgpu::Device, bgl_out: &wgpu::BindGroupLayout, bgl_read: &wgpu::BindGroupLayout, (w, h): (u32, u32)) -> (wgpu::BindGroup, wgpu::BindGroup) {
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("half clouds"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let bg = |layout, binding| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("half clouds bg"), layout, entries: &[wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&view) }] });
        (bg(bgl_out, 0), bg(bgl_read, 2))
    }

    /// The scene is now drawn at `w` x `h`.
    pub fn resize(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        let size = half(w, h);
        if size != self.size {
            self.size = size;
            (self.bg_out, self.bg_read) = Self::target(device, &self.bgl_out, &self.bgl_read, size);
        }
    }

    pub fn march(&self, pass: &mut wgpu::ComputePass, globals: &wgpu::BindGroup, hiz: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, &self.bg_out, &[]);
        pass.set_bind_group(2, hiz, &[]);
        pass.dispatch_workgroups(self.size.0.div_ceil(8), self.size.1.div_ceil(8), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_has_a_half_size_one() {
        for (w, h) in [(2560, 1440), (1281, 721), (1, 1), (16, 17)] {
            let (a, b) = half(w, h);
            assert!(a * 2 >= w && b * 2 >= h && a * 2 <= w + 1 && b * 2 <= h + 1, "{w}x{h}");
        }
    }
}
