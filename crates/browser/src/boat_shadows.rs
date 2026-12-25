use bytemuck::{Pod, Zeroable};
use rapier2d_f64::glamx::{Mat4, Vec2, Vec3, Vec4};

pub const SHADOW_LIGHTS: usize = 2;
pub const SHADOW_TEXELS: u32 = 1024;
const COVERAGE_TEXELS: u32 = 512;
const COVERAGE_LEVELS: u32 = COVERAGE_TEXELS.ilog2() + 1;
const COVERAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;
// Lookups farther than this beyond the boats' shadow on the coverage plane
// read full light. A shadow of area A spread by any σ removes at most
// A / (e π r²) of the light r away. Near midday a dinghy's shadow of about
// 10 m², sail and hull, so loses under 0.5% of the bed's sunlight there,
// below the 1% step in luminance an eye discerns; under a Sun about 20° high,
// which lengthens the shadow two to three times, about 1%.
const COVERAGE_MARGIN_M: f32 = 16.0;
/// Points of the Sun's disc that cast each bird's shadow: 17 shares of 255
/// levels are 15 levels each, so all of them add up to full shadow exactly.
/// Keep synchronized with bird-shadow.wgsl.
const BIRD_SHADOW_SUNS: u32 = 17;
// Under a lower Sun a gull's shadow lies far from it, stretched and blurred
// past seeing.
const BIRD_SHADOW_LOWEST_SUN: f32 = 0.08;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct BoatShadowUniforms {
    pub matrices: [[[f32; 4]; 4]; SHADOW_LIGHTS],
    pub active: [f32; SHADOW_LIGHTS],
    /// Rounds the uniform up to its 16-byte alignment.
    _padding: [f32; 2],
    /// The Sun's coverage map's level plane: its origin's x and y, the inverse
    /// of its span, and its height; zero while the map is unused.
    pub coverage: [f32; 4],
    /// The wake field's corner from the view centre and its inverse width
    /// and height in metres; zero while it holds no foam.
    pub wake: [f32; 4],
    /// The Sun's direction while the coverage map holds birds, else zero.
    pub bird_sun: [f32; 4],
    /// The fish layer's corner from the view centre and its inverse width and
    /// height in metres; zero while it holds no fish.
    pub fish: [f32; 4],
    /// For the `surf` trial, as boat-shadows.wgsl has them; zero while no surf
    /// shows.
    pub surf_trial: [[f32; 4]; 3],
}

impl BoatShadowUniforms {
    /// Widens the coverage map over a view of `view_m` for birds' shadows.
    /// Compromise: it is sized for sea level, so high land at the view's edge
    /// can lie beyond it and lose a bird's shadow.
    pub fn cover_birds(&mut self, sun: [f32; 3], view_m: Vec2) {
        if sun[2] < BIRD_SHADOW_LOWEST_SUN {
            return;
        }
        self.bird_sun = [sun[0], sun[1], sun[2], 0.0];
        // Beams that enter beside the view reach beds within it.
        let half = 0.5 * view_m + Vec2::splat(2.0);
        let (mut minimum, mut maximum, mut height) = (-half, half, 0.0);
        let [x, y, inverse_span, boats_height] = self.coverage;
        if inverse_span > 0.0 {
            minimum = minimum.min(Vec2::new(x, y));
            maximum = maximum.max(Vec2::new(x, y) + inverse_span.recip());
            height = boats_height;
        }
        let span = (maximum - minimum).max_element();
        let origin = 0.5 * (minimum + maximum - Vec2::splat(span));
        self.coverage = [origin.x, origin.y, span.recip(), height];
    }
}

/// Compromise: `directions`, the lights' at the view centre, stand for every
/// boat's, though they vary across wide views and small worlds.
pub fn boat_shadow_uniforms(
    positions: &[[f32; 3]],
    directions: [[f32; 3]; SHADOW_LIGHTS],
    world_size_m: [f32; 2],
) -> BoatShadowUniforms {
    let mut frame = BoatShadowUniforms::zeroed();
    if positions.is_empty() {
        return frame;
    }
    let mut minimum = Vec3::splat(f32::INFINITY);
    let mut maximum = Vec3::splat(f32::NEG_INFINITY);
    let mut angular_extent = 0.0_f32;
    for &position in positions {
        let point = Vec3::from_array(position);
        minimum = minimum.min(point);
        maximum = maximum.max(point);
        angular_extent = angular_extent.max(
            std::f32::consts::TAU * point.x.abs() / world_size_m[0]
                + std::f32::consts::PI * point.y.abs() / world_size_m[1],
        );
    }
    let highest = maximum.z.max(game::BROAD_LANDFORM_HIGHEST_M as f32);
    let horizon =
        game::earth_horizon_z_at_height(f64::from(highest)) as f32 - 0.00465 - angular_extent;
    for (index, &direction) in directions.iter().enumerate() {
        let light = Vec3::from_array(direction);
        if light.z > horizon {
            let corners: [Vec3; 8] = std::array::from_fn(|corner| {
                Vec3::new(
                    if corner & 1 == 0 {
                        minimum.x
                    } else {
                        maximum.x
                    },
                    if corner & 2 == 0 {
                        minimum.y
                    } else {
                        maximum.y
                    },
                    if corner & 4 == 0 {
                        minimum.z
                    } else {
                        maximum.z
                    },
                )
            });
            frame.matrices[index] = light_projection(&corners, light).to_cols_array_2d();
            frame.active[index] = 1.0;
            if index == 0 && light.z > 0.0 {
                frame.coverage = coverage_plane(&corners, light);
            }
        }
    }
    frame
}

fn light_projection(points: &[Vec3], light: Vec3) -> Mat4 {
    let forward = -light.normalize();
    let reference = if forward.z.abs() < 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(reference).normalize();
    let up = right.cross(forward);
    let x = right.extend(0.0);
    let y = up.extend(0.0);
    let depth = forward.extend(0.0);
    let w = Vec4::W;
    let mut minimum = Vec3::splat(f32::INFINITY);
    let mut maximum = Vec3::splat(f32::NEG_INFINITY);
    for point in points {
        let p = point.extend(1.0);
        let projected = Vec3::new(x.dot(p), y.dot(p), depth.dot(p));
        minimum = minimum.min(projected);
        maximum = maximum.max(projected);
    }
    // One border texel keeps the fitted silhouette inside the PCF footprint.
    let span = (maximum.truncate() - minimum.truncate()).max(Vec2::splat(1e-4));
    let padding = span / (SHADOW_TEXELS - 2) as f32;
    minimum -= padding.extend(0.0);
    maximum += padding.extend(0.0);
    let span = maximum - minimum;
    let x_clip = (x * 2.0 - w * (maximum.x + minimum.x)) / span.x;
    let y_clip = (y * 2.0 - w * (maximum.y + minimum.y)) / span.y;
    let z_clip = (depth - Vec4::W * (minimum.z - 1.0)) / (span.z + 2.0);
    Mat4::from_cols(x_clip, y_clip, z_clip, w).transpose()
}

// A square on the level plane through the lowest of `points`, around their
// shadow on it along `light`. A read is exact for points at or below the
// plane; above it, casters between the plane and the point also hide the
// point's beam, as another boat in a trough does for a crest beside it.
fn coverage_plane(points: &[Vec3], light: Vec3) -> [f32; 4] {
    let height = points
        .iter()
        .map(|point| point.z)
        .fold(f32::INFINITY, f32::min);
    let mut minimum = Vec2::splat(f32::INFINITY);
    let mut maximum = Vec2::splat(f32::NEG_INFINITY);
    for point in points {
        let shadow = point.truncate() - (point.z - height) / light.z * light.truncate();
        minimum = minimum.min(shadow);
        maximum = maximum.max(shadow);
    }
    let span = (maximum - minimum).max_element() + 2.0 * COVERAGE_MARGIN_M;
    let origin = 0.5 * (minimum + maximum - Vec2::splat(span));
    [origin.x, origin.y, 1.0 / span, height]
}

pub struct BoatShadowMaps {
    pub view: wgpu::TextureView,
    pub uniforms: wgpu::Buffer,
    texture: wgpu::Texture,
    layers: Vec<wgpu::TextureView>,
    projections: wgpu::Buffer,
    input: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    active: [bool; SHADOW_LIGHTS],
    occupied: bool,
    coverage: Coverage,
    coverage_pipeline: wgpu::RenderPipeline,
    coverage_layout: wgpu::BindGroupLayout,
    coverage_level_pipeline: wgpu::RenderPipeline,
    coverage_level_layout: wgpu::BindGroupLayout,
    coverage_level_sampler: wgpu::Sampler,
    coverage_sampler: wgpu::Sampler,
    coverage_smear_sampler: wgpu::Sampler,
    coverage_used: bool,
    bird_pipeline: wgpu::RenderPipeline,
    bird_input: wgpu::BindGroup,
    lanterns: crate::lantern_maps::LanternMaps,
    pub(crate) wake: crate::wake_field::WakeField,
    pub(crate) fish: crate::fish_pass::FishPass,
}

// The Sun's coverage map: the whole mip chain, each level as a render target,
// and the bind group the pass writing each level reads.
struct Coverage {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    inputs: Vec<wgpu::BindGroup>,
}

impl BoatShadowMaps {
    pub const SCENE_LAYOUT_ENTRIES: [wgpu::BindGroupLayoutEntry; 11] = [
        wgpu::BindGroupLayoutEntry {
            binding: 9,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 10,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 14,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 15,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 16,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        crate::lantern_maps::LanternMaps::ENTRIES[0],
        crate::lantern_maps::LanternMaps::ENTRIES[1],
        crate::lantern_maps::LanternMaps::ENTRIES[2],
        crate::lantern_maps::LanternMaps::ENTRIES[3],
        crate::wake_field::WakeField::SCENE_LAYOUT_ENTRIES[0],
        crate::wake_field::WakeField::SCENE_LAYOUT_ENTRIES[1],
    ];

    pub fn new(device: &wgpu::Device) -> Self {
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Boat shadow image layout"),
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
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Boat shadow frame"),
            size: size_of::<BoatShadowUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let projections = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Boat light projections"),
            size: SHADOW_LIGHTS as u64 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let input_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Boat light projection layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Boat light projections"),
            layout: &input_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &projections,
                    offset: 0,
                    size: std::num::NonZeroU64::new(64),
                }),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Boat shadow shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader/boat-shadow.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Boat shadow pipeline layout"),
            bind_group_layouts: &[Some(&input_layout), Some(&image_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Boat shadow"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[Some(crate::boat_sprites::Vertex::layout())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let (texture, view, layers) = shadow_texture(device, false);
        let coverage_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Boat shadow coverage shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/boat-shadow-coverage.wgsl")).into(),
            ),
        });
        let coverage_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Boat shadow coverage layout"),
            entries: &Self::SCENE_LAYOUT_ENTRIES[..2],
        });
        let coverage_level_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Boat shadow coverage level layout"),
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
        let coverage_pipeline = coverage_pass_pipeline(
            device,
            &coverage_shader,
            &coverage_layout,
            "fragment_coverage",
        );
        let coverage_level_pipeline = coverage_pass_pipeline(
            device,
            &coverage_shader,
            &coverage_level_layout,
            "fragment_coverage_mip",
        );
        let bird_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bird shadow layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                visibility: wgpu::ShaderStages::VERTEX,
                ..Self::SCENE_LAYOUT_ENTRIES[1]
            }],
        });
        let bird_input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Bird shadow input"),
            layout: &bird_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 10,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let taken = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::ReverseSubtract,
        };
        let bird_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Bird shadows"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Bird shadow pipeline layout"),
                    bind_group_layouts: &[Some(&bird_layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &coverage_shader,
                entry_point: Some("vertex_bird_shadow"),
                buffers: &[Some(crate::bird_sprites::BirdVertex::layout())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &coverage_shader,
                entry_point: Some("fragment_bird_shadow"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COVERAGE_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: taken,
                        alpha: taken,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let linear = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        };
        let coverage_level_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Boat shadow coverage level sampler"),
            ..linear.clone()
        });
        let coverage_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Boat shadow coverage sampler"),
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..linear.clone()
        });
        // Anisotropic filtering may read a single level, as RADV does, which
        // would break the level blend `boat_sun_coverage` matches its spread
        // with, so only smeared reads take it.
        let coverage_smear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Boat shadow coverage smear sampler"),
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..linear
        });
        let coverage = coverage_texture(
            device,
            false,
            &view,
            &uniforms,
            &coverage_layout,
            &coverage_level_layout,
            &coverage_level_sampler,
        );
        Self {
            view,
            uniforms,
            texture,
            layers,
            projections,
            input,
            pipeline,
            active: [false; SHADOW_LIGHTS],
            occupied: false,
            coverage,
            coverage_pipeline,
            coverage_layout,
            coverage_level_pipeline,
            coverage_level_layout,
            coverage_level_sampler,
            coverage_sampler,
            coverage_smear_sampler,
            coverage_used: false,
            bird_pipeline,
            bird_input,
            lanterns: crate::lantern_maps::LanternMaps::new(device, &input_layout),
            wake: crate::wake_field::WakeField::new(device),
            fish: crate::fish_pass::FishPass::new(device),
        }
    }

    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &BoatShadowUniforms,
    ) -> bool {
        self.active = frame.active.map(|active| active > 0.0);
        self.coverage_used = frame.coverage[2] > 0.0;
        let occupied = self.active.contains(&true) || self.coverage_used;
        let resized = self.occupied != occupied;
        if resized {
            self.texture.destroy();
            (self.texture, self.view, self.layers) = shadow_texture(device, occupied);
            self.coverage.texture.destroy();
            self.coverage = coverage_texture(
                device,
                occupied,
                &self.view,
                &self.uniforms,
                &self.coverage_layout,
                &self.coverage_level_layout,
                &self.coverage_level_sampler,
            );
            self.occupied = occupied;
        }
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(frame));
        let mut rows = [0u8; SHADOW_LIGHTS * 256];
        for (index, matrix) in frame.matrices.iter().enumerate() {
            rows[index * 256..index * 256 + 64].copy_from_slice(bytemuck::bytes_of(matrix));
        }
        queue.write_buffer(&self.projections, 0, &rows);
        resized
    }

    /// Whether the Sun's coverage map holds the boats' cover this frame.
    pub fn coverage_used(&self) -> bool {
        self.coverage_used
    }

    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        vertices: &wgpu::Buffer,
        indices: &wgpu::Buffer,
        batches: &[crate::boat_sprites::SpriteBatch],
        images: &[wgpu::BindGroup],
        birds: (&wgpu::Buffer, u32),
    ) {
        for (index, &active) in self.active.iter().enumerate() {
            // The coverage map reads the Sun's layer even when no boat casts.
            if !active && !(index == 0 && self.coverage_used) {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Boat light-space depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.layers[index],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.input, &[index as u32 * 256]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for batch in batches {
                pass.set_bind_group(1, &images[batch.image], &[]);
                batch.draw(&mut pass);
            }
        }
        if !self.coverage_used {
            return;
        }
        for (level, target) in self.coverage.levels.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Boat shadow coverage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(if level == 0 {
                &self.coverage_pipeline
            } else {
                &self.coverage_level_pipeline
            });
            pass.set_bind_group(0, &self.coverage.inputs[level], &[]);
            pass.draw(0..3, 0..1);
            if level == 0 && birds.1 > 0 {
                pass.set_pipeline(&self.bird_pipeline);
                pass.set_bind_group(0, &self.bird_input, &[]);
                pass.set_vertex_buffer(0, birds.0.slice(..));
                pass.draw(0..birds.1, 0..BIRD_SHADOW_SUNS);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_lanterns(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        vertex_buffer: &wgpu::Buffer,
        index_buffer: &wgpu::Buffer,
        vertices: &[crate::boat_sprites::Vertex],
        batches: &[crate::boat_sprites::SpriteBatch],
        images: &[wgpu::BindGroup],
        lights: &[crate::lantern::LanternSource],
        view_size: Vec2,
    ) -> bool {
        self.lanterns.encode(
            device,
            queue,
            encoder,
            &self.pipeline,
            vertex_buffer,
            index_buffer,
            vertices,
            batches,
            images,
            lights,
            view_size,
        )
    }

    pub fn scene_entries(&self) -> [wgpu::BindGroupEntry<'_>; 11] {
        let [
            lantern_sources,
            lantern_atlas,
            lantern_cells,
            lantern_sampler,
        ] = self.lanterns.scene_entries();
        let [wake_field, wake_field_sampler] = self.wake.scene_entries();
        [
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(&self.view),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: self.uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 14,
                resource: wgpu::BindingResource::TextureView(&self.coverage.view),
            },
            wgpu::BindGroupEntry {
                binding: 15,
                resource: wgpu::BindingResource::Sampler(&self.coverage_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 16,
                resource: wgpu::BindingResource::Sampler(&self.coverage_smear_sampler),
            },
            lantern_sources,
            lantern_atlas,
            lantern_cells,
            lantern_sampler,
            wake_field,
            wake_field_sampler,
        ]
    }
}

fn coverage_pass_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    fragment: &str,
) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Boat shadow coverage pipeline layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Boat shadow coverage"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vertex_coverage"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            targets: &[Some(COVERAGE_FORMAT.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn coverage_texture(
    device: &wgpu::Device,
    occupied: bool,
    shadow_maps: &wgpu::TextureView,
    uniforms: &wgpu::Buffer,
    layout: &wgpu::BindGroupLayout,
    level_layout: &wgpu::BindGroupLayout,
    level_sampler: &wgpu::Sampler,
) -> Coverage {
    let (texels, level_count) = if occupied {
        (COVERAGE_TEXELS, COVERAGE_LEVELS)
    } else {
        (1, 1)
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Boat shadow coverage"),
        size: wgpu::Extent3d {
            width: texels,
            height: texels,
            depth_or_array_layers: 1,
        },
        mip_level_count: level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COVERAGE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let levels: Vec<_> = (0..level_count)
        .map(|level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let mut inputs = vec![device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Boat shadow coverage input"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(shadow_maps),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: uniforms.as_entire_binding(),
            },
        ],
    })];
    inputs.extend(levels[..levels.len() - 1].iter().map(|finer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Boat shadow coverage level input"),
            layout: level_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(finer),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(level_sampler),
                },
            ],
        })
    }));
    Coverage {
        texture,
        view,
        levels,
        inputs,
    }
}

fn shadow_texture(
    device: &wgpu::Device,
    occupied: bool,
) -> (wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>) {
    let texels = if occupied { SHADOW_TEXELS } else { 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Boat light-space depth"),
        size: wgpu::Extent3d {
            width: texels,
            height: texels,
            depth_or_array_layers: SHADOW_LIGHTS as u32,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let layers = (0..SHADOW_LIGHTS)
        .map(|index| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: index as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    (texture, view, layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected(matrix: Mat4, point: Vec3) -> Vec3 {
        let p = matrix * point.extend(1.0);
        p.truncate() / p.w
    }

    #[test]
    fn directional_shadow_depth_orders_points_along_the_same_light_ray() {
        let light = Vec3::new(0.6, 0.0, 0.8);
        let points = [Vec3::new(-2.0, -1.0, 0.0), Vec3::new(2.0, 1.0, 5.0)];
        let matrix = light_projection(&points, light);
        let caster = Vec3::new(0.0, 0.0, 3.0);
        let receiver = caster - light * 3.0;
        let a = projected(matrix, caster);
        let b = projected(matrix, receiver);
        assert!((a.truncate() - b.truncate()).length() < 1e-5);
        assert!(a.z < b.z);
        for p in points {
            let p = projected(matrix, p);
            assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0 && (0.0..=1.0).contains(&p.z));
        }
    }
}
