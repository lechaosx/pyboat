use std::borrow::Cow;

use crate::{BED_LIGHT_MAP_SHADER, Caustics};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// The map spans the view times this. Keep synchronized with
/// `BED_LIGHT_MAP_MARGIN` in bed-light.wgsl.
const MARGIN: f32 = 1.25;
/// Scene pixels per map texel along each axis. Two pixels per texel more
/// than halve the map's cost on coastal views (1080p, Radeon 780M).
const PIXELS_PER_TEXEL: f32 = 2.0;
/// Map texels per grid cell along each axis. Compromise: soft caustics' cells
/// sample the shortest tiles coarsely, which fades the faint net of caustics
/// over shallow rock in light wind; detailed caustics' smaller cells keep it
/// for about twice the map's cost on coastal views.
const fn grid_step(caustics: Caustics) -> u32 {
    match caustics {
        Caustics::Detailed => 2,
        Caustics::Off | Caustics::Soft => 4,
    }
}
/// Grid rows per band. Keep synchronized with `BED_LIGHT_BAND_ROWS` in
/// bed-light-map-entry.wgsl.
const BAND_ROWS: u32 = 16;
/// Grid vertices along each side of a classified patch. Keep synchronized
/// with `BED_LIGHT_PATCH` in bed-light-map-entry.wgsl.
const PATCH: u32 = 4;
/// Map texels along each axis are a multiple of this, which whole bands of
/// grid rows at every grid step and every mip level divide.
const TEXEL_MULTIPLE: u32 = grid_step(Caustics::Soft) * BAND_ROWS;
const LEVELS: u32 = TEXEL_MULTIPLE.ilog2() + 1;
const DRAW_BYTES: u64 = 16;

/// The pipelines that gather the Sun's light on the bed into a `BedLightMap`
/// each frame, from the scene's uniforms, field grids, bake and wave tiles,
/// after the field passes.
pub struct BedLightPass {
    compute_layout: wgpu::BindGroupLayout,
    render_layout: wgpu::BindGroupLayout,
    mip_layout: wgpu::BindGroupLayout,
    frame_constants: wgpu::ComputePipeline,
    classify: wgpu::ComputePipeline,
    list_bands: wgpu::ComputePipeline,
    finish_draws: wgpu::ComputePipeline,
    level: wgpu::RenderPipeline,
    strip: wgpu::RenderPipeline,
    mip: wgpu::RenderPipeline,
    mip_sampler: wgpu::Sampler,
}

/// The Sun's light on the bed over the view and a margin about it, per unit
/// of the light level water passes, with tent mips. The scene reads it, and
/// whether any band holds caustics, through `SCENE_LAYOUT_ENTRIES`.
pub struct BedLightMap {
    scene_size: (u32, u32),
    caustics: Caustics,
    texels: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    mip_inputs: Vec<wgpu::BindGroup>,
    sampler: wgpu::Sampler,
    texel_uniform: wgpu::Buffer,
    frame: wgpu::Buffer,
    draws: wgpu::Buffer,
    band_marks: wgpu::Buffer,
    bands: wgpu::Buffer,
}

/// A map's bind groups for one set of scene resources.
pub struct BedLightInput {
    compute: wgpu::BindGroup,
    render: wgpu::BindGroup,
}

/// The scene's resources the pass reads, at the scene's bindings.
fn scene_input_entries() -> [wgpu::BindGroupLayoutEntry; 8] {
    let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let texture = |binding, filterable| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    let uniform = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let sampler = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    [
        uniform(0),
        texture(1, false),
        texture(2, true),
        sampler(3),
        texture(5, false),
        texture(11, true),
        sampler(12),
        uniform(13),
    ]
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if read_only {
            wgpu::ShaderStages::VERTEX
        } else {
            wgpu::ShaderStages::COMPUTE
        },
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texel_uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 23,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl BedLightPass {
    /// `constants` override the map shader's pipeline constants.
    pub fn new(device: &wgpu::Device, constants: &[(&str, f64)]) -> Self {
        let mut compute_entries = scene_input_entries().to_vec();
        compute_entries.extend([
            texel_uniform_entry(),
            storage_entry(24, false),
            storage_entry(25, false),
            storage_entry(26, false),
            storage_entry(27, false),
        ]);
        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bed light compute layout"),
            entries: &compute_entries,
        });
        let mut render_entries = scene_input_entries().to_vec();
        render_entries.extend([
            texel_uniform_entry(),
            storage_entry(28, true),
            storage_entry(29, true),
        ]);
        let render_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bed light render layout"),
            entries: &render_entries,
        });
        let mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bed light mip layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Bed light shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(BED_LIGHT_MAP_SHADER)),
        });
        let options = wgpu::PipelineCompilationOptions {
            constants,
            ..Default::default()
        };
        let compute_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Bed light compute pipeline layout"),
                bind_group_layouts: &[Some(&compute_layout)],
                immediate_size: 0,
            });
        let compute = |entry_point| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&compute_pipeline_layout),
                module: &shader,
                entry_point: Some(entry_point),
                compilation_options: options.clone(),
                cache: None,
            })
        };
        let render_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Bed light render pipeline layout"),
                bind_group_layouts: &[Some(&render_layout)],
                immediate_size: 0,
            });
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let additive = Some(wgpu::BlendState {
            color: additive,
            alpha: additive,
        });
        let render = |vertex, fragment, topology, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&render_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: options.clone(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::RED,
                    })],
                    compilation_options: options.clone(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // The boats' coverage map takes the same tent mips, whose spread
        // `boat_sun_coverage_level` matches.
        let mip_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Bed light mip shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!(concat!(
                env!("OUT_DIR"),
                "/boat-shadow-coverage.wgsl"
            )))),
        });
        let mip_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Bed light mip pipeline layout"),
            bind_group_layouts: &[Some(&mip_layout)],
            immediate_size: 0,
        });
        let mip = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Bed light mip"),
            layout: Some(&mip_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mip_shader,
                entry_point: Some("vertex_coverage"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &mip_shader,
                entry_point: Some("fragment_coverage_mip"),
                targets: &[Some(FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            frame_constants: compute("bed_light_frame_constants"),
            classify: compute("bed_light_classify"),
            list_bands: compute("bed_light_list_bands"),
            finish_draws: compute("bed_light_finish_draws"),
            // Level quads draw first, onto the cleared level, so they need no
            // blending.
            level: render(
                "vertex_bed_light_level",
                "fragment_bed_light_level",
                wgpu::PrimitiveTopology::TriangleList,
                None,
            ),
            strip: render(
                "vertex_bed_light_strip",
                "fragment_bed_light_strip",
                wgpu::PrimitiveTopology::TriangleStrip,
                additive,
            ),
            mip,
            mip_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Bed light mip sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            compute_layout,
            render_layout,
            mip_layout,
        }
    }

    /// `scene` holds the scene's uniforms, environment fields, occluder
    /// fields and their sampler, baked heights, and wave tiles at the scene's
    /// bindings.
    pub fn input<'a>(
        &self,
        device: &wgpu::Device,
        map: &'a BedLightMap,
        scene: &[wgpu::BindGroupEntry<'a>],
    ) -> BedLightInput {
        let with = |buffers: &[(u32, &'a wgpu::Buffer)]| {
            let mut entries = scene.to_vec();
            entries.push(wgpu::BindGroupEntry {
                binding: 23,
                resource: map.texel_uniform.as_entire_binding(),
            });
            entries.extend(
                buffers
                    .iter()
                    .map(|&(binding, buffer)| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    }),
            );
            entries
        };
        BedLightInput {
            compute: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Bed light compute input"),
                layout: &self.compute_layout,
                entries: &with(&[
                    (24, &map.frame),
                    (25, &map.draws),
                    (26, &map.band_marks),
                    (27, &map.bands),
                ]),
            }),
            render: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Bed light render input"),
                layout: &self.render_layout,
                entries: &with(&[(28, &map.frame), (29, &map.bands)]),
            }),
        }
    }

    /// Classifies the bands of grid rows, then, once any band holds caustics,
    /// draws the map's cells where they may show and level water's light
    /// elsewhere, then its mips. A map without caustics only zeroes its draws,
    /// so no band holds caustics and the scene reads none of the map.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        map: &BedLightMap,
        input: &BedLightInput,
    ) {
        if map.caustics == Caustics::Off {
            encoder.clear_buffer(&map.draws, 0, None);
            return;
        }
        let cells = map.texels.map(|texels| texels / grid_step(map.caustics));
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Bed light classification"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &input.compute, &[]);
            pass.set_pipeline(&self.frame_constants);
            pass.dispatch_workgroups(1, 1, 1);
            pass.set_pipeline(&self.classify);
            pass.dispatch_workgroups(
                (cells[0] + 1).div_ceil(PATCH).div_ceil(8),
                (cells[1] + 1).div_ceil(PATCH).div_ceil(8),
                1,
            );
            pass.set_pipeline(&self.list_bands);
            pass.dispatch_workgroups((cells[1] / BAND_ROWS).div_ceil(64), 1, 1);
            pass.set_pipeline(&self.finish_draws);
            pass.dispatch_workgroups(1, 1, 1);
        }
        for (level, target) in map.levels.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Bed light"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // While no band holds caustics, the mips keep what an
                        // earlier frame left, which the scene does not read.
                        load: if level == 0 {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if level == 0 {
                pass.set_bind_group(0, &input.render, &[]);
                pass.set_pipeline(&self.level);
                pass.draw_indirect(&map.draws, 0);
                pass.set_pipeline(&self.strip);
                pass.draw_indirect(&map.draws, DRAW_BYTES);
            } else {
                pass.set_pipeline(&self.mip);
                pass.set_bind_group(0, &map.mip_inputs[level - 1], &[]);
                pass.draw_indirect(&map.draws, 2 * DRAW_BYTES);
            }
        }
    }
}

impl BedLightMap {
    pub const SCENE_LAYOUT_ENTRIES: [wgpu::BindGroupLayoutEntry; 3] = [
        wgpu::BindGroupLayoutEntry {
            binding: 21,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 22,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 30,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ];

    /// A map for a scene of `scene_size` pixels, `PIXELS_PER_TEXEL` of them
    /// to a texel along each axis over the view, that gathers `caustics`.
    pub fn new(
        device: &wgpu::Device,
        pass: &BedLightPass,
        scene_size: (u32, u32),
        caustics: Caustics,
    ) -> Self {
        let texels = [scene_size.0, scene_size.1].map(|pixels| {
            ((MARGIN * pixels as f32 / (PIXELS_PER_TEXEL * TEXEL_MULTIPLE as f32)).ceil() as u32)
                .max(1)
                * TEXEL_MULTIPLE
        });
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Bed light"),
            size: wgpu::Extent3d {
                width: texels[0],
                height: texels[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let levels: Vec<_> = (0..LEVELS)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let mip_inputs = levels[..levels.len() - 1]
            .iter()
            .map(|finer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Bed light mip input"),
                    layout: &pass.mip_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(finer),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pass.mip_sampler),
                        },
                    ],
                })
            })
            .collect();
        let grid_step = grid_step(caustics);
        let bands = u64::from(texels[1] / (grid_step * BAND_ROWS));
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let texel_uniform = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Bed light texels"),
                contents: bytemuck::cast_slice(&[texels[0], texels[1], grid_step, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        Self {
            scene_size,
            caustics,
            view: texture.create_view(&Default::default()),
            texture,
            levels,
            mip_inputs,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Bed light sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            texel_uniform,
            frame: buffer("Bed light frame", 32, wgpu::BufferUsages::STORAGE),
            draws: buffer(
                "Bed light draws",
                3 * DRAW_BYTES + 4,
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::COPY_DST,
            ),
            band_marks: buffer(
                "Bed light band marks",
                4 * bands,
                wgpu::BufferUsages::STORAGE,
            ),
            bands: buffer("Bed light bands", 4 * bands, wgpu::BufferUsages::STORAGE),
            texels,
        }
    }

    /// The scene size the map was made for.
    pub fn scene_size(&self) -> (u32, u32) {
        self.scene_size
    }

    pub fn caustics(&self) -> Caustics {
        self.caustics
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub fn scene_entries(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry {
                binding: 21,
                resource: wgpu::BindingResource::TextureView(&self.view),
            },
            wgpu::BindGroupEntry {
                binding: 22,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 30,
                resource: self.draws.as_entire_binding(),
            },
        ]
    }
}
