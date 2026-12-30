use wgpu::util::DeviceExt;

use crate::ADAPTING_FIELD_BLUR_SHADER;
use crate::exposure::EyeState;
use crate::{SURFACE_HEIGHT_FORMAT, VISION_COLOR_FORMAT, VISION_LUMINANCE_FORMAT};

/// Texels along each axis of the illumination sampled over the view and of
/// the adapting field blurred from it; adapting-field.wgsl mirrors them.
pub const ILLUMINATION_TEXELS: u32 = 32;
pub const ADAPTING_FIELD_TEXELS: u32 = 32;

/// The field's first third stores the view's reflectance and adapting white;
/// its second rod/cone neural luminances and available pigments; its last the
/// light the air sends to the camera and the share of light it passes.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// The eye's adapting field over the view: the scene's illumination, rendered
/// by a caller, then pooled over the field's extent and adapted to over the
/// seconds the scene uniforms give. The scene's own pipeline draws both the
/// illumination and the luminance the view returns, in pictures of the same
/// texels, because another pipeline holding the scene's shader would lengthen
/// startup by seconds. The scene reads `view` at binding 7 of its first group.
pub struct AdaptingField {
    /// `ILLUMINATION_TARGETS`, as `IlluminationFragment` orders them.
    illumination_views: [wgpu::TextureView; 3],
    /// The scene pipeline's targets: colour, surface height and luminance.
    picture_views: [wgpu::TextureView; 3],
    pub view: wgpu::TextureView,
    blur_pipeline: wgpu::RenderPipeline,
    blur_input: wgpu::BindGroup,
    field: wgpu::Texture,
    previous_field: wgpu::Texture,
    device: wgpu::Device,
}

impl AdaptingField {
    /// The formats the illumination is drawn into: those of the scene's own
    /// pipeline.
    pub const ILLUMINATION_TARGETS: [wgpu::TextureFormat; 3] = [
        VISION_COLOR_FORMAT,
        SURFACE_HEIGHT_FORMAT,
        VISION_LUMINANCE_FORMAT,
    ];
    /// The quad instance with which a scene pipeline draws the view's picture;
    /// vertex.wgsl widens its footprint.
    pub const PICTURE_INSTANCE: std::ops::Range<u32> = 1..2;

    /// `uniform_layout` holds the scene uniforms alone at binding 0;
    /// `scene_color` is the scene pipeline's first target.
    pub fn new(
        device: &wgpu::Device,
        uniform_layout: &wgpu::BindGroupLayout,
        scene_color: wgpu::TextureFormat,
    ) -> Self {
        let texture = |label, width, height, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
            })
        };
        let picture = |label, formats: [_; 3]| {
            formats.map(|format| {
                texture(
                    label,
                    ILLUMINATION_TEXELS,
                    ILLUMINATION_TEXELS,
                    format,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                )
                .create_view(&wgpu::TextureViewDescriptor::default())
            })
        };
        let illumination_views = picture("Scene illumination", Self::ILLUMINATION_TARGETS);
        let picture_views = picture(
            "View picture",
            [scene_color, SURFACE_HEIGHT_FORMAT, VISION_LUMINANCE_FORMAT],
        );
        let field = texture(
            "Adapting field",
            3 * ADAPTING_FIELD_TEXELS,
            ADAPTING_FIELD_TEXELS,
            FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
        );
        let previous_field = texture(
            "Previous adapting field",
            3 * ADAPTING_FIELD_TEXELS,
            ADAPTING_FIELD_TEXELS,
            FORMAT,
            wgpu::TextureUsages::COPY_DST,
        );
        let input_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let input_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Adapting field input layout"),
            entries: &[
                input_entry(0),
                input_entry(1),
                input_entry(2),
                input_entry(3),
                input_entry(4),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Adapting field shader"),
            source: wgpu::ShaderSource::Wgsl(crate::surf_trial_shader(
                crate::night_trial::night_trial_shader(ADAPTING_FIELD_BLUR_SHADER),
            )),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Adapting field pipeline layout"),
            bind_group_layouts: &[Some(uniform_layout), Some(&input_layout)],
            immediate_size: 0,
        });
        let blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Adapting field pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("blur_adapting_field"),
                targets: &[Some(FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            blur_input: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Adapting field input"),
                layout: &input_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&illumination_views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &previous_field.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&picture_views[2]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&illumination_views[2]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&illumination_views[1]),
                    },
                ],
            }),
            illumination_views,
            picture_views,
            view: field.create_view(&wgpu::TextureViewDescriptor::default()),
            blur_pipeline,
            field,
            previous_field,
            device: device.clone(),
        }
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.field
    }

    /// Renders the illumination that `draw_illumination` records and the view's
    /// picture that `draw_picture` records, then blurs the illumination into
    /// the field's target and adapts the field toward it. Before anything is
    /// drawn the illumination holds daylight in the display's white and clear
    /// air.
    /// Timestamps, when given as a query set and a beginning index, mark the
    /// start of the first pass.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        uniforms: &wgpu::BindGroup,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
        draw_illumination: impl FnOnce(&mut wgpu::RenderPass<'_>),
        draw_picture: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        let attachment = |view, clear| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        {
            let [light, lanterns, air] = &self.illumination_views;
            // `STORED_ILLUMINATION_SCALE` in display.wgsl times white.
            let daylight = wgpu::Color {
                r: 4096.0,
                g: 4096.0,
                b: 4096.0,
                a: 1.0,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Scene illumination pass"),
                color_attachments: &[
                    attachment(light, daylight),
                    attachment(lanterns, wgpu::Color::TRANSPARENT),
                    attachment(air, wgpu::Color::TRANSPARENT),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: timestamps.map(|(query_set, beginning)| {
                    wgpu::RenderPassTimestampWrites {
                        query_set,
                        beginning_of_pass_write_index: Some(beginning),
                        end_of_pass_write_index: None,
                    }
                }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            draw_illumination(&mut pass);
        }
        draw_picture(
            &mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("View picture pass"),
                color_attachments: &self
                    .picture_views
                    .each_ref()
                    .map(|view| attachment(view, wgpu::Color::WHITE)),
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            }),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Adapting field pass"),
            color_attachments: &[attachment(&self.view, wgpu::Color::WHITE)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.blur_pipeline);
        pass.set_bind_group(0, uniforms, &[]);
        pass.set_bind_group(1, &self.blur_input, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        encoder.copy_texture_to_texture(
            self.field.as_image_copy(),
            self.previous_field.as_image_copy(),
            self.field.size(),
        );
    }

    /// Adapts the whole view to a 20% grey under `light`, in scene light, of the
    /// colour `white` at unit luminance, in place of the field `encode` pools.
    pub fn encode_uniform(&self, encoder: &mut wgpu::CommandEncoder, light: f32, white: [f32; 3]) {
        let field = [1.0, white[0], white[1], white[2]];
        let mut state = EyeState::settled(light).0;
        let rod_white = (0.8451 * white[1] + 0.1459 * white[2]) / 0.991;
        state[0] *= rod_white;
        state[2] = 0.04 / (0.04 + state[0]);
        let mut texels = Vec::with_capacity((3 * ADAPTING_FIELD_TEXELS.pow(2)) as usize);
        for _ in 0..ADAPTING_FIELD_TEXELS {
            texels.extend(std::iter::repeat_n(field, ADAPTING_FIELD_TEXELS as usize));
            texels.extend(std::iter::repeat_n(state, ADAPTING_FIELD_TEXELS as usize));
            texels.extend(std::iter::repeat_n(
                [0.0, 0.0, 0.0, 1.0],
                ADAPTING_FIELD_TEXELS as usize,
            ));
        }
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Uniform eye state"),
                contents: bytemuck::cast_slice(&texels),
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(3 * ADAPTING_FIELD_TEXELS * 16),
                    rows_per_image: None,
                },
            },
            self.field.as_image_copy(),
            self.field.size(),
        );
    }
}
