//! Draws the picture of the clouds that lie below the camera, which the eye's
//! pass lays over the scene and its boats.

use bytemuck::{Pod, Zeroable};
use game::fog::{FOG_OCTAVES, fog_octave};
use rapier2d_f64::glamx::Vec2;
use simulation::WorldGeometry;

use crate::{
    OCCLUDER_FIELD_TEXELS, VISION_COLOR_FORMAT, VISION_LUMINANCE_FORMAT, fog::fog_in_view,
    noise_time_uniform, scud::ScudField,
};

/// Pixels of the scene along each side of one that the clouds are drawn with.
const SCALE: u32 = 3;
/// Six for each of the cells of SHRED_CELLS in cloud-layer.wgsl.
const SHRED_VERTICES: u32 = 6 * 8 * 4;
/// Room for the shreds of one view.
const MOST_SHREDS: usize = 2_048;
/// Six for each of FOG_CELLS in fog-layer.wgsl.
const FOG_VERTICES: u32 = 6 * 16 * 9;
const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShredInstance {
    offset_height_radius_m: [f32; 4],
    wind_m_s: [f32; 2],
    noise_time: [u32; 4],
    body: f32,
}

impl ShredInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Uint32x4, 3 => Float32];
}

/// `FogOctave` in fog-layer.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FogOctaveUniform {
    ages_s: [f32; 2],
    weights: [f32; 2],
    keys: [u32; 2],
    wavelength_m: f32,
    amplitude: f32,
}

struct Targets {
    scene_size: wgpu::Extent3d,
    color: wgpu::TextureView,
    luminance: wgpu::TextureView,
    picture: wgpu::BindGroup,
}

pub struct CloudLayerPass {
    scud: ScudField,
    shreds: wgpu::Buffer,
    shred_count: u32,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_layers: [wgpu::TextureView; 2],
    shadows: wgpu::BindGroup,
    no_shadows: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    fog_pipeline: wgpu::RenderPipeline,
    fog_octaves: wgpu::Buffer,
    evaluate_all_branches: bool,
    fogged: bool,
    picture_layout: wgpu::BindGroupLayout,
    targets: Option<Targets>,
}

impl CloudLayerPass {
    /// `scene_uniforms_layout` holds the scene's uniforms alone, and
    /// `scene_layout` all that the scene reads. `evaluate_all_branches` draws fog
    /// where there is none, for benchmarks.
    pub fn new(
        device: &wgpu::Device,
        scene_uniforms_layout: &wgpu::BindGroupLayout,
        scene_layout: &wgpu::BindGroupLayout,
        evaluate_all_branches: bool,
    ) -> Self {
        let layer_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cloud layer"),
            source: wgpu::ShaderSource::Wgsl(crate::surf_trial_shader(
                crate::night_trial::night_trial_shader(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/cloud-layer.wgsl"
                ))),
            )),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Cloud layer"),
            entries: &[
                texture_entry(0, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shadow_layout = cloud_shadow_layout(device);
        let (shadow_layers, shadows) = cloud_shadows(device, &shadow_layout, OCCLUDER_FIELD_TEXELS);
        let (_, no_shadows) = cloud_shadows(device, &shadow_layout, 1);
        let added = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let shadow_target = wgpu::ColorTargetState {
            format: SHADOW_FORMAT,
            blend: Some(wgpu::BlendState {
                color: added,
                alpha: added,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let layer_targets = [VISION_COLOR_FORMAT, VISION_LUMINANCE_FORMAT].map(|format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })
        });
        let instances = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<ShredInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &ShredInstance::ATTRIBUTES,
        })];
        let pipeline = |label, entries: [_; 2], layouts: &[_], targets: &[_], consts, buffers| {
            let compilation_options = wgpu::PipelineCompilationOptions {
                constants: consts,
                ..Default::default()
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: layouts,
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &layer_shader,
                    entry_point: Some(entries[0]),
                    buffers,
                    compilation_options: compilation_options.clone(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &layer_shader,
                    entry_point: Some(entries[1]),
                    targets,
                    compilation_options,
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            scud: ScudField::default(),
            shreds: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shreds of scud"),
                size: (MOST_SHREDS * size_of::<ShredInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            pipeline: pipeline(
                "Cloud layer",
                ["vertex_shred", "fragment_shred"],
                &[Some(scene_layout), Some(&layout)],
                &layer_targets,
                &[("IGNORE_SCUD_SHADOW", 1.0)],
                &instances[..],
            ),
            fog_pipeline: pipeline(
                "Fog",
                ["vertex_fog", "fragment_fog"],
                &[Some(scene_layout), Some(&layout)],
                &layer_targets,
                &[(
                    "EVALUATE_ALL_BRANCHES",
                    f64::from(u8::from(evaluate_all_branches)),
                )],
                &[],
            ),
            fog_octaves: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Fog octaves"),
                size: size_of::<[FogOctaveUniform; FOG_OCTAVES]>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            evaluate_all_branches,
            fogged: false,
            shadow_pipeline: pipeline(
                "Shadows of clouds below the camera",
                ["vertex_shred_shadow", "fragment_shred_shadow"],
                &[Some(scene_uniforms_layout)],
                &[Some(shadow_target)],
                &[],
                &instances[..],
            ),
            shadow_layers,
            shadows,
            no_shadows,
            shred_count: 0,
            layout,
            picture_layout: cloud_picture_layout(device),
            targets: None,
        }
    }

    fn targets(&self, device: &wgpu::Device, scene_size: wgpu::Extent3d) -> Targets {
        let texture = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Clouds below the camera"),
                    size: wgpu::Extent3d {
                        width: scene_size.width.div_ceil(SCALE),
                        height: scene_size.height.div_ceil(SCALE),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let (color, luminance) = (
            texture(VISION_COLOR_FORMAT),
            texture(VISION_LUMINANCE_FORMAT),
        );
        let picture = cloud_picture(device, &self.picture_layout, &color, &luminance);
        Targets {
            scene_size,
            color,
            luminance,
            picture,
        }
    }

    /// Finds this frame's clouds and draws their shadows, which the occluder
    /// field pass then reads.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_uniforms: &wgpu::BindGroup,
        world_geometry: WorldGeometry,
        match_seed: u64,
        camera_m: [f32; 2],
        view_m: [f32; 2],
        time_seconds: f64,
    ) {
        let shreds: Vec<_> = self
            .scud
            .drawn(
                world_geometry,
                match_seed,
                Vec2::from(camera_m).as_dvec2(),
                view_m.into(),
                time_seconds,
            )
            .into_iter()
            .take(MOST_SHREDS)
            .map(|shred| ShredInstance {
                offset_height_radius_m: [
                    shred.offset_m.x,
                    shred.offset_m.y,
                    shred.height_m,
                    shred.radius_m,
                ],
                wind_m_s: shred.wind_m_s.to_array(),
                noise_time: noise_time_uniform(shred.noise_time),
                body: shred.body,
            })
            .collect();
        self.fogged = self.evaluate_all_branches
            || fog_in_view(world_geometry, match_seed, camera_m, view_m, time_seconds);
        if self.fogged {
            let octaves: [_; FOG_OCTAVES] = std::array::from_fn(|octave| {
                let octave = fog_octave(match_seed, octave, time_seconds);
                FogOctaveUniform {
                    ages_s: octave.ages_s,
                    weights: octave.weights,
                    keys: octave.keys,
                    wavelength_m: octave.wavelength_m,
                    amplitude: octave.amplitude,
                }
            });
            queue.write_buffer(&self.fog_octaves, 0, bytemuck::cast_slice(&octaves));
        }
        self.shred_count = shreds.len() as u32;
        if self.shred_count == 0 {
            return;
        }
        queue.write_buffer(&self.shreds, 0, bytemuck::cast_slice(&shreds));
        for (source, view) in (0..).zip(&self.shadow_layers) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Shadows of clouds below the camera"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, scene_uniforms, &[]);
            pass.set_vertex_buffer(0, self.shreds.slice(..));
            pass.draw(6 * source..6 * (source + 1), 0..self.shred_count);
        }
    }

    /// The shadows the last `prepare` drew, for the occluder field pass.
    pub fn shadows(&self) -> &wgpu::BindGroup {
        if self.shred_count > 0 {
            &self.shadows
        } else {
            &self.no_shadows
        }
    }

    /// Draws the clouds that `prepare` found. `surface_height` is the scene's.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::BindGroup,
        surface_height: &wgpu::TextureView,
    ) {
        if self.shred_count == 0 && !self.fogged {
            return;
        }
        let scene_size = surface_height.texture().size();
        if self
            .targets
            .as_ref()
            .is_none_or(|targets| targets.scene_size != scene_size)
        {
            self.targets = Some(self.targets(device, scene_size));
        }
        let targets = self.targets.as_ref().unwrap();
        let layer = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cloud layer"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(surface_height),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.fog_octaves.as_entire_binding(),
                },
            ],
        });
        let attachments = [&targets.color, &targets.luminance].map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Clouds below the camera"),
            color_attachments: &attachments,
            ..Default::default()
        });
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &layer, &[]);
        // Scud hangs above the fog.
        if self.fogged {
            pass.set_pipeline(&self.fog_pipeline);
            pass.draw(0..FOG_VERTICES, 0..1);
        }
        if self.shred_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.shreds.slice(..));
        pass.draw(0..SHRED_VERTICES, 0..self.shred_count);
    }

    /// The clouds the last `encode` drew, for `VisionPass::encode`.
    pub fn picture(&self) -> Option<&wgpu::BindGroup> {
        self.targets
            .as_ref()
            .filter(|_| self.shred_count > 0 || self.fogged)
            .map(|targets| &targets.picture)
    }
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub fn cloud_shadow_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Shadows of clouds below the camera"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        }],
    })
}

/// The Sun's and the Moon's layer to draw shadows in, and both for the occluder
/// field pass. Layers of one empty texel stand for no shadows.
///
/// The layers are apart from the occluder fields because on an AMD Radeon 780M
/// the scene reads those about 1 ms a frame slower, clouds or not, once their
/// texture can be drawn to.
pub fn cloud_shadows(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texels: u32,
) -> ([wgpu::TextureView; 2], wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Shadows of clouds below the camera"),
        size: wgpu::Extent3d {
            width: texels,
            height: texels,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHADOW_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let layers = [0, 1].map(|source| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: source,
            array_layer_count: Some(1),
            ..Default::default()
        })
    });
    let shadows = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Shadows of clouds below the camera"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&texture.create_view(
                &wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                },
            )),
        }],
    });
    (layers, shadows)
}

pub fn cloud_picture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Cloud picture"),
        entries: &[texture_entry(0, true), texture_entry(1, true)],
    })
}

pub fn cloud_picture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    color: &wgpu::TextureView,
    luminance: &wgpu::TextureView,
) -> wgpu::BindGroup {
    let entries = [color, luminance].map(wgpu::BindingResource::TextureView);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Cloud picture"),
        layout,
        entries: &[0, 1].map(|binding| wgpu::BindGroupEntry {
            binding,
            resource: entries[binding as usize].clone(),
        }),
    })
}
