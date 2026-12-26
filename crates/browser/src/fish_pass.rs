//! Draws the fish into the wake field's second layer, which the scene's water
//! reads.

use bytemuck::{Pod, Zeroable};
use rapier2d_f64::glamx::Vec2;

use crate::{
    fish::{DRAWN_SHARE, SeenFish},
    wake_field::WakeField,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    clip: [f32; 2],
    clip_per_m: [f32; 2],
    forward: [f32; 2],
    body: [f32; 4],
    look: [f32; 3],
}

pub(crate) struct FishPass {
    pipeline: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
}

/// The texels across and down that fish take over a view of `view_m` at
/// `texel_m`. A share of the view's whole pixels keeps the count, and so the
/// texture, through a zoom.
pub(crate) fn texels(view_m: Vec2, texel_m: f32) -> [u32; 2] {
    (DRAWN_SHARE * (view_m / texel_m).round())
        .ceil()
        .to_array()
        .map(|count| count as u32)
}

impl FishPass {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Fish shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader/fish.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Fish pipeline layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Fish"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_fish"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Float32x2,
                        3 => Float32x4,
                        4 => Float32x3,
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_fish"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: WakeField::format(),
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            instances: instance_buffer(device, 0),
        }
    }

    /// Draws `fish` into `field`, which has room for `texels` in two layers,
    /// over a view of `view_m` at `texel_m`. Returns their layer's corner from
    /// the view centre and its inverse width and height in metres, zero without
    /// fish.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        field: &WakeField,
        fish: &[SeenFish],
        view_m: Vec2,
        texel_m: f32,
    ) -> [f32; 4] {
        if fish.is_empty() {
            return [0.0; 4];
        }
        let texels = texels(view_m, texel_m);
        let size_m = Vec2::from(texels.map(|count| count as f32)) * texel_m;
        let clip_per_m = Vec2::new(2.0, -2.0) / size_m;
        let instances: Vec<_> = fish
            .iter()
            .map(|SeenFish { at_m, fish }| {
                // A fish rolls in a hard turn, and its silver flank shows.
                let roll = ((fish.turn_rad_s.abs() - 2.0) / 3.5).clamp(0.0, 1.0);
                Instance {
                    clip: (*at_m * clip_per_m).to_array(),
                    clip_per_m: clip_per_m.to_array(),
                    forward: fish.forward.to_array(),
                    body: [
                        fish.length_m,
                        0.4 * fish.turn_rad_s / fish.speed_m_s.max(0.4),
                        fish.beat_rad,
                        (0.25 + fish.speed_m_s / fish.length_m / 6.0).min(1.2),
                    ],
                    look: [0.09 + 0.06 * fish.shade + 0.7 * roll, roll, texel_m],
                }
            })
            .collect();
        let bytes = size_of_val(instances.as_slice()) as u64;
        if bytes > self.instances.size() {
            self.instances = instance_buffer(device, bytes.next_power_of_two());
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        let mut pass = field.begin_layer(encoder, "Fish", 1, texels);
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.instances.slice(..bytes));
        pass.draw(0..4, 0..instances.len() as u32);
        drop(pass);
        field.mapping((-0.5 * size_m).to_array(), texel_m)
    }
}

fn instance_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Fish"),
        size: bytes.max(size_of::<Instance>() as u64),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
