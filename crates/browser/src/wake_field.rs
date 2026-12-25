use crate::surf_trial::surf_trial_on;
use crate::wake::{WakeFieldFrame, WakeVertex};

/// The shares of the water's surface the boats' dense foam and thin film
/// cover over the view, which the scene reads through
/// `SCENE_LAYOUT_ENTRIES`. Once fish have shown, a second layer holds them
/// (`FishPass`): the boats' pipelines have no room for another texture.
pub struct WakeField {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
}

impl WakeField {
    pub const SCENE_LAYOUT_ENTRIES: [wgpu::BindGroupLayoutEntry; 2] = [
        wgpu::BindGroupLayoutEntry {
            binding: 31,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ];

    pub(crate) fn format() -> wgpu::TextureFormat {
        if surf_trial_on() {
            crate::surf_trial::FIELD_FORMAT
        } else {
            wgpu::TextureFormat::Rg8Unorm
        }
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Wake field shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader/wake-field.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Wake field pipeline layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Wake field"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_wake"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<WakeVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32,
                        2 => Float32,
                        3 => Float32x2,
                        4 => Float32x2,
                        5 => Float32,
                        6 => Float32x2,
                        7 => Float32,
                        8 => Float32,
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_wake"),
                // White water passes the white water beneath it in the share
                // of light it does not hide, its alpha.
                targets: &[Some(wgpu::ColorTargetState {
                    format: Self::format(),
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let (texture, view) = field_texture(device, [1, 1], 1);
        Self {
            texture,
            view,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Wake field sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipeline,
            vertices: vertex_buffer(device, 0),
        }
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub fn scene_entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            wgpu::BindGroupEntry {
                binding: 31,
                resource: wgpu::BindingResource::TextureView(&self.view),
            },
            wgpu::BindGroupEntry {
                binding: 32,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
        ]
    }

    /// Draws `frame` into the field, which keeps its texture while nothing
    /// shows. Returns whether the texture was replaced.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &WakeFieldFrame,
    ) -> bool {
        if frame.vertices.is_empty() {
            return false;
        }
        let replaced = self.make_room(device, frame.texels, 1);
        let bytes = std::mem::size_of_val(frame.vertices.as_slice()) as u64;
        if bytes > self.vertices.size() {
            self.vertices = vertex_buffer(device, bytes.next_power_of_two());
        }
        queue.write_buffer(&self.vertices, 0, bytemuck::cast_slice(&frame.vertices));
        let mut pass = self.begin_layer(encoder, "Wake field", 0, frame.texels);
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertices.slice(..bytes));
        pass.draw(0..frame.vertices.len() as u32, 0..1);
        drop(pass);
        replaced
    }

    /// Replaces the texture, unless it holds `texels` in `layers` already,
    /// and returns whether it did.
    pub(crate) fn make_room(
        &mut self,
        device: &wgpu::Device,
        texels: [u32; 2],
        layers: u32,
    ) -> bool {
        let size = self.texture.size();
        let holds = size.width >= texels[0]
            && size.height >= texels[1]
            && size.depth_or_array_layers >= layers;
        if !holds {
            self.texture.destroy();
            (self.texture, self.view) = field_texture(device, texels, layers);
        }
        !holds
    }

    /// Clears a layer and draws into its first `texels`.
    pub(crate) fn begin_layer<'encoder>(
        &self,
        encoder: &'encoder mut wgpu::CommandEncoder,
        label: &str,
        layer: u32,
        texels: [u32; 2],
    ) -> wgpu::RenderPass<'encoder> {
        let view = self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: layer,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, texels[0] as f32, texels[1] as f32, 0.0, 1.0);
        pass
    }

    /// The corner of a layer drawn from `corner_m` on at `texel_m`, then the
    /// texture's inverse width and height in metres.
    pub(crate) fn mapping(&self, corner_m: [f32; 2], texel_m: f32) -> [f32; 4] {
        let size = self.texture.size();
        [
            corner_m[0],
            corner_m[1],
            (size.width as f32 * texel_m).recip(),
            (size.height as f32 * texel_m).recip(),
        ]
    }
}

fn field_texture(
    device: &wgpu::Device,
    texels: [u32; 2],
    layers: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Wake field"),
        size: wgpu::Extent3d {
            width: texels[0],
            height: texels[1],
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: WakeField::format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | if surf_trial_on() {
                wgpu::TextureUsages::STORAGE_BINDING
            } else {
                wgpu::TextureUsages::empty()
            },
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

fn vertex_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Wake ribbons"),
        size: bytes.max(size_of::<WakeVertex>() as u64),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
