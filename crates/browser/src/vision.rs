use wgpu::util::DeviceExt;

pub const VISION_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const VISION_LUMINANCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

pub struct VisionPass {
    input_layout: wgpu::BindGroupLayout,
    finish_layout: wgpu::BindGroupLayout,
    state_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    first_mip: wgpu::RenderPipeline,
    downsample: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    unfiltered: wgpu::RenderPipeline,
    no_boats: wgpu::BindGroup,
    no_clouds: wgpu::BindGroup,
}

pub struct VisionTargets {
    pub scene_size: (u32, u32),
    pub output_size: (u32, u32),
    pub color: wgpu::Texture,
    pub luminance: wgpu::Texture,
    pub color_view: wgpu::TextureView,
    pub luminance_view: wgpu::TextureView,
    /// The picture's blurred levels, from half the output's size down.
    pub blurred_color: wgpu::Texture,
    pub blurred_luminance: wgpu::Texture,
    mip_color: Vec<wgpu::TextureView>,
    mip_luminance: Vec<wgpu::TextureView>,
    inputs: Vec<wgpu::BindGroup>,
    all: wgpu::BindGroup,
}

impl VisionTargets {
    pub fn destroy(&self) {
        self.color.destroy();
        self.luminance.destroy();
        self.blurred_color.destroy();
        self.blurred_luminance.destroy();
    }
}

impl VisionPass {
    /// An SDR `output_format` must be 8-bit without sRGB conversion: the finish
    /// pass encodes sRGB itself to dither in the encoded steps.
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let input_entries = [
            texture_entry(0),
            texture_entry(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            uniform_entry(3),
            texture_entry(4),
            texture_entry(5),
        ];
        let input_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Vision mip inputs"),
            entries: &input_entries[..4],
        });
        let finish_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Vision output inputs"),
            entries: &input_entries,
        });
        let mut field_entry = texture_entry(7);
        field_entry.ty = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let state_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Vision scene and eye state"),
            entries: &[uniform_entry(0), field_entry],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Whole-view vision"),
            source: wgpu::ShaderSource::Wgsl(crate::night_trial::night_trial_shader(
                crate::VISION_SHADER,
            )),
        });
        let boat_picture_layout = crate::boat_sprites::boat_picture_layout(device);
        let cloud_picture_layout = crate::cloud_layer::cloud_picture_layout(device);
        let pipeline = |entry_point,
                        inputs,
                        targets: &[Option<wgpu::ColorTargetState>],
                        constants: &[(&str, f64)]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Whole-view vision layout"),
                bind_group_layouts: &[
                    Some(&state_layout),
                    Some(inputs),
                    Some(&boat_picture_layout),
                    Some(&cloud_picture_layout),
                ],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vision_vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    targets,
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let nothing = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("No boats or clouds"),
                size: wgpu::Extent3d::default(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let no_window = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("No boat window"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let mip_targets = [
            Some(VISION_COLOR_FORMAT.into()),
            Some(VISION_LUMINANCE_FORMAT.into()),
        ];
        let first_mip = pipeline(
            "vision_downsample",
            &input_layout,
            &mip_targets,
            &[("FIRST_VISION_MIP", 1.0)],
        );
        let downsample = pipeline("vision_downsample", &input_layout, &mip_targets, &[]);
        let bright_trial = ("BRIGHT_TRIAL", f64::from(crate::bright_trial::on()));
        let finish = pipeline(
            "vision_finish",
            &finish_layout,
            &[Some(output_format.into())],
            &[bright_trial],
        );
        let unfiltered = pipeline(
            "vision_finish",
            &finish_layout,
            &[Some(output_format.into())],
            &[("APPLY_ACUITY", 0.0), bright_trial],
        );
        let no_boats = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("No boats"),
            layout: &boat_picture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&nothing),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: no_window.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&nothing),
                },
            ],
        });
        let no_clouds =
            crate::cloud_layer::cloud_picture(device, &cloud_picture_layout, &nothing, &nothing);
        Self {
            input_layout,
            finish_layout,
            state_layout,
            sampler,
            first_mip,
            downsample,
            finish,
            unfiltered,
            no_boats,
            no_clouds,
        }
    }

    pub fn state_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
        field: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Vision scene and eye"),
            layout: &self.state_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(field),
                },
            ],
        })
    }

    /// Targets for a scene of `scene_size` shown on an output of `output_size`.
    pub fn targets(
        &self,
        device: &wgpu::Device,
        scene_size: (u32, u32),
        output_size: (u32, u32),
    ) -> VisionTargets {
        let blurred_size = ((output_size.0 / 2).max(1), (output_size.1 / 2).max(1));
        let levels = blurred_size.0.max(blurred_size.1).ilog2() + 1;
        let texture = |label, (width, height), mip_level_count, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let color = texture("Vision linear color", scene_size, 1, VISION_COLOR_FORMAT);
        let luminance = texture(
            "Vision physical luminance",
            scene_size,
            1,
            VISION_LUMINANCE_FORMAT,
        );
        let blurred_color = texture(
            "Vision blurred color",
            blurred_size,
            levels,
            VISION_COLOR_FORMAT,
        );
        let blurred_luminance = texture(
            "Vision blurred luminance",
            blurred_size,
            levels,
            VISION_LUMINANCE_FORMAT,
        );
        let mip_views = |texture: &wgpu::Texture| {
            (0..levels)
                .map(|level| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect::<Vec<_>>()
        };
        let mip_color = mip_views(&blurred_color);
        let mip_luminance = mip_views(&blurred_luminance);
        let color_view = color.create_view(&Default::default());
        let luminance_view = luminance.create_view(&Default::default());
        let output_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vision output size"),
            contents: bytemuck::cast_slice(&[output_size.0 as f32, output_size.1 as f32]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let all_color = blurred_color.create_view(&Default::default());
        let all_luminance = blurred_luminance.create_view(&Default::default());
        let input = |layout, [color, luminance]: [&wgpu::TextureView; 2], finish: bool| {
            let entries = [
                wgpu::BindingResource::TextureView(color),
                wgpu::BindingResource::TextureView(luminance),
                wgpu::BindingResource::Sampler(&self.sampler),
                output_uniform.as_entire_binding(),
                wgpu::BindingResource::TextureView(&all_color),
                wgpu::BindingResource::TextureView(&all_luminance),
            ];
            let entries: Vec<_> = (0..)
                .zip(entries)
                .take(if finish { 6 } else { 4 })
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Vision image inputs"),
                layout,
                entries: &entries,
            })
        };
        let scene = [&color_view, &luminance_view];
        let inputs = std::iter::once(scene)
            .chain(
                mip_color
                    .iter()
                    .zip(&mip_luminance)
                    .map(|(color, luminance)| [color, luminance]),
            )
            .take(mip_color.len())
            .map(|source| input(&self.input_layout, source, false))
            .collect();
        let all = input(&self.finish_layout, scene, true);
        VisionTargets {
            scene_size,
            output_size,
            color,
            luminance,
            color_view,
            luminance_view,
            blurred_color,
            blurred_luminance,
            mip_color,
            mip_luminance,
            inputs,
            all,
        }
    }

    /// Shows the scene in `targets` with `boats`, the `BoatSprites::picture`,
    /// and above them `clouds`, the `CloudLayerPass::picture`, on `output`,
    /// which can be finer than the scene.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        state: &wgpu::BindGroup,
        targets: &VisionTargets,
        boats: Option<&wgpu::BindGroup>,
        clouds: Option<&wgpu::BindGroup>,
        output: &wgpu::TextureView,
        acuity: bool,
        timestamps: Option<(&wgpu::QuerySet, Option<u32>, u32)>,
    ) {
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let boats = boats.unwrap_or(&self.no_boats);
        let clouds = clouds.unwrap_or(&self.no_clouds);
        let mut first = true;
        for level in 0..if acuity { targets.mip_color.len() } else { 0 } {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Vision mip"),
                color_attachments: &[
                    attachment(&targets.mip_color[level]),
                    attachment(&targets.mip_luminance[level]),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: timestamps
                    .filter(|(_, start, _)| first && start.is_some())
                    .map(|(query_set, start, _)| wgpu::RenderPassTimestampWrites {
                        query_set,
                        beginning_of_pass_write_index: start,
                        end_of_pass_write_index: None,
                    }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(if first {
                &self.first_mip
            } else {
                &self.downsample
            });
            pass.set_bind_group(0, state, &[]);
            pass.set_bind_group(1, &targets.inputs[level], &[]);
            pass.set_bind_group(2, boats, &[]);
            pass.set_bind_group(3, clouds, &[]);
            pass.draw(0..3, 0..1);
            first = false;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Vision output"),
            color_attachments: &[attachment(output)],
            depth_stencil_attachment: None,
            timestamp_writes: timestamps.map(|(query_set, start, end)| {
                wgpu::RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: if first { start } else { None },
                    end_of_pass_write_index: Some(end),
                }
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(if acuity {
            &self.finish
        } else {
            &self.unfiltered
        });
        pass.set_bind_group(0, state, &[]);
        pass.set_bind_group(1, &targets.all, &[]);
        pass.set_bind_group(2, boats, &[]);
        pass.set_bind_group(3, clouds, &[]);
        pass.draw(0..3, 0..1);
    }
}
