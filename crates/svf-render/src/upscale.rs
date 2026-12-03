//! The enlarging pass of dynamic resolution (see `pace` for when it is used): the scene is drawn into the top-left
//! corner of a full-size texture at a fraction of the size, and this pass stretches that corner over the frame.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Region {
    uv_max: [f32; 2],
    half_texel: [f32; 2],
}

/// The pipeline, sampler and layout shared by every size.
pub(crate) struct Upscaler {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// A full-size colour texture the scaled scene is drawn into, with what is needed to enlarge it.
pub(crate) struct ScaleTarget {
    pub(crate) size: [u32; 2],
    _texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    region: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// The pixel size of the picture drawn at `scale` of a `size` frame (at least one pixel each way).
pub(crate) fn scaled_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    size.map(|side| ((side as f32 * scale).round() as u32).clamp(1, side.max(1)))
}

impl Upscaler {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("svf-upscale-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("upscale.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("svf-upscale-bind-group-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("svf-upscale-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("svf-upscale-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("svf-upscale-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, layout, sampler }
    }

    pub(crate) fn target(&self, device: &wgpu::Device, format: wgpu::TextureFormat, size: [u32; 2]) -> ScaleTarget {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("svf-scale-target"),
            size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let region = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-upscale-region"),
            contents: bytemuck::bytes_of(&Region { uv_max: [1.0; 2], half_texel: [0.0; 2] }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("svf-upscale-bind-group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: region.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        ScaleTarget { size, _texture: texture, view, region, bind_group }
    }

    /// Enlarge the `picture` pixels at the top-left of `target` over all of `final_view`.
    pub(crate) fn encode(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &ScaleTarget, picture: [u32; 2], final_view: &wgpu::TextureView) {
        let full = target.size.map(|side| side.max(1) as f32);
        let region = Region {
            uv_max: [picture[0] as f32 / full[0], picture[1] as f32 / full[1]],
            half_texel: [0.5 / full[0], 0.5 / full[1]],
        };
        queue.write_buffer(&target.region, 0, bytemuck::bytes_of(&region));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("svf-upscale-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: final_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &target.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scaled_picture_is_a_fraction_of_the_frame_and_never_empty() {
        assert_eq!(scaled_size([1920, 1080], 1.0), [1920, 1080]);
        assert_eq!(scaled_size([1920, 1080], 0.5), [960, 540]);
        assert_eq!(scaled_size([1920, 1080], 0.7), [1344, 756]);
        assert_eq!(scaled_size([3, 1], 0.25), [1, 1]);
        assert_eq!(scaled_size([100, 100], 2.0), [100, 100]);
    }
}
