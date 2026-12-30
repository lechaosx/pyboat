#[cfg(all(feature = "playground", any(target_arch = "wasm32", test)))]
#[path = "brig_mesh.rs"]
pub(crate) mod brig_mesh;

use std::{borrow::Cow, mem};

use bytemuck::{Pod, Zeroable};
use game::{DINGHY_BOOM_ABOVE_SHEER_M, Waterplane};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::WorldGeometry;
use wgpu::util::{BufferInitDescriptor, DeviceExt};

use crate::boat_asset::{
    BOAT_HULL_DRAFT_M, BOAT_SHEER_ABOVE_KEEL_M, COCKPIT_FLOOR_BELOW_SHEER_M, QUAD_INDICES,
    SAIL_GRID_VERTEX_COUNT, SAIL_INDICES, indexed_boat_mesh,
};

use crate::{
    BOAT_IMAGES, BoatScene, BoatSpriteVertex, ClothPose, FOUNDERING_SECONDS, Flotsam,
    boat_asset::drawn_hull_pose,
    cargo_mesh::{cargo_mesh, gap_mesh, hole_mesh, oar_mesh},
    drawn_boat_pose, hull_sprite_mesh,
    lantern::LANTERN_REACH_M,
    sprite_mip_chain, tilted_by_deck, windsock_mesh_with_cloth,
};

/// The scene pass's second target: the height above mean sea level of the
/// surface each pixel shows, which boats hide behind. Half precision steps
/// by 1/1024 to 1/2048 of the height, so it resolves millimetres where boats
/// meet the water and shore, near sea level, and coarsens only on high land.
pub const SURFACE_HEIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// Clears a surface height target to the lowest half-precision height, which
/// hides nothing. Keep synchronized with `drawn_surface_height_m` in
/// scene-state.wgsl.
pub const SURFACE_HEIGHT_CLEAR: wgpu::Color = wgpu::Color {
    r: -65504.0,
    ..wgpu::Color::TRANSPARENT
};

/// A surface height target for a scene of `size`.
pub fn surface_height_texture(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Surface height"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SURFACE_HEIGHT_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

const INITIAL_VERTEX_CAPACITY: usize = 32768;

// How far a foundering wreck sinks where the bed lets it, enough to take the
// masthead under, and the steepest slope its bow dips by before it levels out.
const FOUNDERED_DEPTH_M: f32 = 5.0;
const FOUNDERING_TRIM: f32 = 0.35;
// The share of its foundering after which a wreck starts to fade.
// Compromise: the fade stands in for a wreck that stays on the bed, where
// clear shallows would keep showing it.
const FOUNDERING_FADE_START: f32 = 0.7;
pub(crate) const AFLOAT: [f32; 2] = [1.0, 2.0];
/// Tells the shader that a surface is water in a boat.
const BILGE_SHADE: f32 = 1.75;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub(crate) position: [f32; 3],
    color: [f32; 3],
    coverage_or_projected_sheer_m: f32,
    /// Negative where a foundering wreck casts no shadow, then the share of it
    /// still drawn; `AFLOAT` for other boats.
    foundering: [f32; 2],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Float32x2];

    pub(crate) fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

pub(crate) struct SpriteBatch {
    pub(crate) image: usize,
    // Each sail batch contains one fixed cloth grid.
    pub(crate) sail: bool,
    pub(crate) quads: bool,
    pub(crate) vertices: std::ops::Range<u32>,
}

impl SpriteBatch {
    fn indices(&self) -> Option<std::ops::Range<u32>> {
        let sail_end = SAIL_INDICES.len() as u32;
        if self.sail {
            debug_assert_eq!(self.vertices.len(), SAIL_GRID_VERTEX_COUNT);
            Some(0..sail_end)
        } else if self.quads {
            debug_assert!(self.vertices.len().is_multiple_of(4));
            Some(sail_end..sail_end + (self.vertices.len() / 4 * QUAD_INDICES.len()) as u32)
        } else {
            None
        }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(indices) = self.indices() {
            pass.draw_indexed(indices, self.vertices.start as i32, 0..1);
        } else {
            pass.draw(self.vertices.clone(), 0..1);
        }
    }
}

/// In views taller than this a gull is a few pixels, and its coverage map would
/// blur the boats' shadows.
/// Compromise: a view that shrinks below this, as at the end of a long pan,
/// starts its gulls inside itself, where they appear about ten pixels wide.
const GULL_VIEW_M: f32 = 150.0;
/// In views taller than this a fish is a few pixels, and many schools would be
/// near.
const FISH_VIEW_M: f32 = 80.0;

/// Hulls, rigging, sails and windsocks, drawn at output resolution with the
/// scene's first bind group.
pub struct BoatSprites {
    pub shadows: crate::boat_shadows::BoatShadowMaps,
    wake_tracks: crate::wake::WakeTracks,
    surf_trial: Option<crate::surf_trial::SurfTrial>,
    /// The cargo adrift that `prepare_shadows` draws among the boats.
    pub flotsam: Vec<Flotsam>,
    pub(crate) gulls: crate::birds::Gulls,
    birds: crate::bird_sprites::BirdPass,
    schools: crate::fish::Schools,
    prepared: Option<(Vec<Vertex>, Vec<SpriteBatch>)>,
    sprite_pipeline: wgpu::RenderPipeline,
    sail_depth_pipeline: wgpu::RenderPipeline,
    sail_pipeline: wgpu::RenderPipeline,
    bind_groups: Vec<wgpu::BindGroup>,
    surface_height_layout: wgpu::BindGroupLayout,
    targets: Option<BoatTargets>,
    target_buffer: wgpu::Buffer,
    composite_layout: wgpu::BindGroupLayout,
    /// Lays the boats over a view, or into the birds' picture.
    composite_pipeline: wgpu::RenderPipeline,
    /// Made for the first bird and then kept, because gulls at the view's edge
    /// come and go several times a minute.
    bird_picture: Option<BirdPicture>,
    format: wgpu::TextureFormat,
    vision: bool,
    vertex_buffer: wgpu::Buffer,
    indices: wgpu::Buffer,
    vertex_capacity: usize,
}

struct BoatTargets {
    size: (u32, u32),
    color: wgpu::TextureView,
    resolved: wgpu::TextureView,
    auxiliary: Option<(wgpu::TextureView, wgpu::TextureView)>,
    depth: wgpu::TextureView,
    sail_depth: wgpu::TextureView,
    composite: wgpu::BindGroup,
}

/// The output's boats with the birds over them, for the eye's pass. Birds need
/// no multisampling, and a boat window that reached them would hold four samples
/// of all the sea between.
struct BirdPicture {
    size: (u32, u32),
    color: wgpu::TextureView,
    auxiliary: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

impl BoatSprites {
    /// Pipelines for `output_format` that read the scene's first group
    /// through `scene_layout`.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene_layout: &wgpu::BindGroupLayout,
        output_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        Self::with_images(
            device,
            queue,
            scene_layout,
            output_format,
            BOAT_IMAGES,
            false,
        )
    }

    /// `new` drawing the PNG `images` in place of `BOAT_IMAGES`, the light
    /// worked out at the boats' corners or in every pixel.
    pub fn with_images(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene_layout: &wgpu::BindGroupLayout,
        output_format: wgpu::TextureFormat,
        images: [&[u8]; 5],
        light_every_pixel: bool,
    ) -> Result<Self, String> {
        let vision = output_format == crate::VISION_COLOR_FORMAT;
        let sprite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Boat sprite layout"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Boat sprite sampler"),
            anisotropy_clamp: 8,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let mut bind_groups = Vec::new();
        for image in images {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(image));
            decoder
                .set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
            let mut pixels = vec![
                0;
                reader
                    .output_buffer_size()
                    .ok_or("boat sprite is too large")?
            ];
            let info = reader
                .next_frame(&mut pixels)
                .map_err(|error| error.to_string())?;
            let mips = sprite_mip_chain(info.width, info.height, &pixels[..info.buffer_size()]);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Wooden dinghy sprite"),
                size: wgpu::Extent3d {
                    width: mips[0].width,
                    height: mips[0].height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (level, mip) in mips.iter().enumerate() {
                let mut destination = texture.as_image_copy();
                destination.mip_level = level as u32;
                queue.write_texture(
                    destination,
                    &mip.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(mip.width * 4),
                        rows_per_image: Some(mip.height),
                    },
                    wgpu::Extent3d {
                        width: mip.width,
                        height: mip.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
            let view = texture.create_view(&Default::default());
            bind_groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Boat sprite bind group"),
                layout: &sprite_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            }));
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Boat sprite shader"),
            source: wgpu::ShaderSource::Wgsl(crate::surf_trial_shader(
                crate::night_trial::night_trial_shader(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/boat-sprite.wgsl"
                ))),
            )),
        });
        let surface_height_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Surface height layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: true,
                        },
                        count: None,
                    },
                ]
                .into_iter()
                .chain([0].map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }))
                .collect::<Vec<_>>(),
            });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Boat sprite pipeline layout"),
            bind_group_layouts: &[
                Some(scene_layout),
                Some(&sprite_layout),
                Some(&surface_height_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = |entry_point, sail, write_mask: wgpu::ColorWrites, depth_stencil| {
            // Passes keep the auxiliary slot even without vision, so the
            // pipelines declare it too: native wgpu compares trailing empty
            // slots, which WebGPU ignores.
            let targets = [
                Some(wgpu::ColorTargetState {
                    format: output_format,
                    blend: None,
                    write_mask,
                }),
                vision.then(|| wgpu::TextureFormat::Rg16Float.into()),
            ];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex_boat_sprite"),
                    buffers: &[Some(Vertex::layout())],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    targets: if write_mask.is_empty() { &[] } else { &targets },
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[
                            ("IS_SAIL", if sail { 1.0 } else { 0.0 }),
                            ("VISION_INTERMEDIATE", f64::from(vision)),
                            ("LIGHT_EVERY_PIXEL", f64::from(light_every_pixel)),
                        ],
                        ..Default::default()
                    },
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil,
                multisample: wgpu::MultisampleState {
                    count: 4,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let depth = |write, compare| {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let target_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Boat target bounds"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let composite_layout = boat_picture_layout(device);
        let composite_pipeline = {
            let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Boat composite shader"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/boat-composite.wgsl"
                )))),
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Boat composite"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: &[Some(&composite_layout)],
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &composite_shader,
                    entry_point: Some("vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &composite_shader,
                    entry_point: Some(if vision {
                        "fragment_vision"
                    } else {
                        "fragment"
                    }),
                    targets: &[
                        Some(output_format),
                        vision.then_some(wgpu::TextureFormat::Rg16Float),
                    ]
                    .map(|format| {
                        format.map(|format| wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })
                    }),
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let birds = crate::bird_sprites::BirdPass::new(
            device,
            &shader,
            scene_layout,
            output_format,
            vision,
        );
        Ok(Self {
            gulls: Default::default(),
            schools: Default::default(),
            birds,
            shadows: crate::boat_shadows::BoatShadowMaps::new(device),
            wake_tracks: Default::default(),
            surf_trial: crate::surf_trial::surf_trial_on()
                .then(|| crate::surf_trial::SurfTrial::new(device)),
            prepared: None,
            sprite_pipeline: pipeline(
                if vision {
                    "fragment_boat_vision"
                } else {
                    "fragment_boat_sprite"
                },
                false,
                wgpu::ColorWrites::ALL,
                depth(true, wgpu::CompareFunction::LessEqual),
            ),
            sail_depth_pipeline: pipeline(
                "fragment_sail_depth",
                true,
                wgpu::ColorWrites::empty(),
                depth(true, wgpu::CompareFunction::LessEqual),
            ),
            sail_pipeline: pipeline(
                if vision {
                    "fragment_sail_vision"
                } else {
                    "fragment_sail"
                },
                true,
                wgpu::ColorWrites::ALL,
                depth(true, wgpu::CompareFunction::LessEqual),
            ),
            bind_groups,
            surface_height_layout,
            targets: None,
            target_buffer,
            composite_layout,
            composite_pipeline,
            format: output_format,
            flotsam: Vec::new(),
            bird_picture: None,
            vision,
            vertex_buffer: vertex_buffer(device, INITIAL_VERTEX_CAPACITY),
            indices: index_buffer(device, 0),
            vertex_capacity: INITIAL_VERTEX_CAPACITY,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_shadows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scenes: &[BoatScene],
        cloth: &[ClothPose],
        world_geometry: WorldGeometry,
        match_seed: u64,
        camera_m: Vector,
        output_size: (u32, u32),
        view_height_m: f32,
        camera_height_m: f32,
        scene_footprint_m: f32,
        time_seconds: f64,
        draw_lanterns: bool,
    ) -> bool {
        let mut lights = Vec::new();
        let (mut vertices, mut batches) = sprite_vertices(
            scenes,
            cloth,
            world_geometry,
            match_seed,
            camera_m,
            output_size,
            view_height_m,
            camera_height_m,
            scene_footprint_m,
            time_seconds,
            draw_lanterns.then_some(&mut lights),
        );
        flotsam_vertices(
            &self.flotsam,
            world_geometry,
            match_seed,
            camera_m,
            scene_footprint_m,
            time_seconds,
            &mut vertices,
            &mut batches,
        );
        let conditions = game::world_celestial_conditions(world_geometry, time_seconds, camera_m);
        let directions = game::celestial_directions_at_height(
            world_geometry,
            game::celestial_orbit(conditions),
            conditions,
            0.0,
        );
        let positions: Vec<_> = vertices.iter().map(|v| v.position).collect();
        let mut frame = crate::boat_shadows::boat_shadow_uniforms(
            &positions,
            [directions.0, directions.1],
            [
                world_geometry.width_m() as f32,
                world_geometry.height_m() as f32,
            ],
        );
        let keys: Vec<_> = scenes
            .iter()
            .enumerate()
            .map(|(index, scene)| scene.id.clone().unwrap_or_else(|| format!("#{index}")))
            .collect();
        let boats: Vec<_> = scenes
            .iter()
            .map(|scene| {
                crate::wake::WakeBoat::of_scene(scene, world_geometry, match_seed, time_seconds)
            })
            .collect();
        self.wake_tracks
            .update(world_geometry, time_seconds, &keys, &boats, |boat| {
                crate::wake::water_motion(world_geometry, match_seed, time_seconds, boat)
            });
        let wake = self.wake_tracks.field(
            world_geometry,
            camera_m.as_dvec2(),
            [
                crate::view_width_m(output_size.0 as f32 / output_size.1 as f32, view_height_m),
                view_height_m,
            ],
            scene_footprint_m,
        );
        let view_m = Vector::new(
            crate::view_width_m(output_size.0 as f32 / output_size.1 as f32, view_height_m),
            view_height_m,
        );
        let avoided: Vec<_> = scenes
            .iter()
            .map(|scene| {
                let middle_m = 0.25 * (2.0 * scene.hull_m[0] + scene.hull_m[7] + scene.hull_m[8]);
                let offset = world_geometry
                    .minimum_image_displacement_m((middle_m - camera_m).as_dvec2().to_array());
                (Vector::from(offset.map(|m| m as f32)), scene.velocity_m_s)
            })
            .collect();
        if view_height_m < GULL_VIEW_M {
            self.gulls
                .update(world_geometry, match_seed, time_seconds, camera_m, &avoided);
        } else {
            self.gulls = Default::default();
        }
        self.birds.upload(
            device,
            queue,
            &self.gulls.gulls,
            directions.0,
            view_m,
            view_height_m / output_size.1 as f32,
        );
        if self.birds.vertices().1 > 0 {
            frame.cover_birds(directions.0, view_m);
        }
        let hulls: Vec<_> = scenes
            .iter()
            .map(|scene| {
                let from_view = |at_m: Vector| {
                    let offset = (at_m - camera_m).as_dvec2().to_array();
                    Vector::from(
                        world_geometry
                            .minimum_image_displacement_m(offset)
                            .map(|m| m as f32),
                    )
                };
                crate::fish::Hull {
                    bow_m: from_view(scene.hull_m[0]),
                    stern_m: from_view(0.5 * (scene.hull_m[7] + scene.hull_m[8])),
                    velocity_m_s: scene.velocity_m_s,
                }
            })
            .collect();
        let fish = if view_height_m < FISH_VIEW_M {
            self.schools.update(
                world_geometry,
                match_seed,
                time_seconds,
                camera_m,
                view_m,
                &hulls,
            )
        } else {
            Vec::new()
        };
        let shadows = &mut self.shadows;
        // The fish, the wake and the surf share a texture. All its room is made
        // before the first of them draws, as replacing it destroys it.
        let mut room = if self.surf_trial.is_some() {
            // The wake and the surf's three regions take a quarter of the first
            // layer each, and the scene looks for the wake only in its own, also
            // where no surf shows.
            wake.texels.map(|count| 2 * count)
        } else if wake.vertices.is_empty() {
            [1; 2]
        } else {
            wake.texels
        };
        let mut layers = 1;
        if !fish.is_empty() {
            let texels = crate::fish_pass::texels(view_m, scene_footprint_m);
            room = [0, 1].map(|axis| room[axis].max(texels[axis]));
            layers = 2;
        }
        let field_resized = shadows.wake.make_room(device, room, layers);
        frame.fish = shadows.fish.encode(
            device,
            queue,
            encoder,
            &shadows.wake,
            &fish,
            view_m,
            scene_footprint_m,
        );
        let surf = self.surf_trial.as_mut().and_then(|surf| {
            surf.view(
                device,
                queue,
                world_geometry,
                match_seed,
                time_seconds,
                camera_m,
                view_m.into(),
                scene_footprint_m,
            )
        });
        if let Some(surf) = &surf {
            frame.surf_trial = surf.scene;
        }
        shadows.wake.encode(device, queue, encoder, &wake);
        if wake.mapping[2] != 0.0 {
            let corner_m = [wake.mapping[0], wake.mapping[1]];
            frame.wake = shadows.wake.mapping(corner_m, 2.0 * scene_footprint_m);
        }
        if let Some((pass, surf)) = self.surf_trial.as_mut().zip(surf) {
            pass.encode(device, queue, encoder, &surf, shadows.wake.texture());
        }
        let resized = shadows.update(device, queue, &frame) || field_resized;
        self.upload_geometry(device, queue, &vertices, &batches);
        self.shadows.encode(
            encoder,
            &self.vertex_buffer,
            &self.indices,
            &batches,
            &self.bind_groups,
            self.birds.vertices(),
        );
        let lanterns_resized = self.shadows.encode_lanterns(
            device,
            queue,
            encoder,
            &self.vertex_buffer,
            &self.indices,
            &vertices,
            &batches,
            &self.bind_groups,
            &lights,
            rapier2d_f64::glamx::Vec2::new(
                crate::view_width_m(output_size.0 as f32 / output_size.1 as f32, view_height_m),
                view_height_m,
            ),
        );
        self.prepared = Some((vertices, batches));
        resized || lanterns_resized
    }

    fn upload_geometry(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[Vertex],
        batches: &[SpriteBatch],
    ) {
        if vertices.len() > self.vertex_capacity {
            self.vertex_capacity = vertices.len().next_power_of_two();
            self.vertex_buffer = vertex_buffer(device, self.vertex_capacity);
        }
        let quads = batches
            .iter()
            .filter(|batch| batch.quads)
            .map(|batch| batch.vertices.len() / 4)
            .max()
            .unwrap_or_default();
        let indices = SAIL_INDICES.len() + quads * QUAD_INDICES.len();
        if (indices * mem::size_of::<u32>()) as u64 > self.indices.size() {
            self.indices = index_buffer(device, quads.next_power_of_two());
        }
        if !vertices.is_empty() {
            queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(vertices));
        }
    }

    /// The boats and birds the last `encode` drew, for `VisionPass::encode`.
    pub fn picture(&self) -> Option<&wgpu::BindGroup> {
        let boats = self.targets.as_ref().map(|targets| &targets.composite);
        let birds = self.bird_picture.as_ref().filter(|_| self.birds.seen);
        birds.map(|picture| &picture.bind_group).or(boats)
    }

    /// Draws `scenes` for a view `view_height_m` tall centred on `camera_m`
    /// and `output_size` large: over `view`, or without one only into the
    /// `picture` that the eye's pass takes in. They hide behind the surfaces in
    /// `surface_height`, a `surface_height_texture` the scene pass wrote at
    /// a pixel footprint of `scene_footprint_m`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&wgpu::TextureView>,
        output_size: (u32, u32),
        scene_bind_group: &wgpu::BindGroup,
        surface_height: &wgpu::TextureView,
        scenes: &[BoatScene],
        cloth: &[ClothPose],
        world_geometry: WorldGeometry,
        match_seed: u64,
        camera_m: Vector,
        view_height_m: f32,
        camera_height_m: f32,
        scene_footprint_m: f32,
        time_seconds: f64,
    ) {
        let prepared = self.prepared.take();
        let uploaded = prepared.is_some();
        let (vertices, batches) = prepared.unwrap_or_else(|| {
            sprite_vertices(
                scenes,
                cloth,
                world_geometry,
                match_seed,
                camera_m,
                output_size,
                view_height_m,
                camera_height_m,
                scene_footprint_m,
                time_seconds,
                None,
            )
        });
        let Some(rect) = occupied_rect(&vertices, output_size, view_height_m, camera_height_m)
        else {
            if let Some(targets) = self.targets.take() {
                targets.destroy();
            }
            self.compose(device, encoder, view, output_size, scene_bind_group, None);
            return;
        };
        if !uploaded {
            self.upload_geometry(device, queue, &vertices, &batches);
        }
        let required = (rect[2], rect[3]);
        let size = (
            (required.0.div_ceil(64) * 64).min(output_size.0),
            (required.1.div_ceil(64) * 64).min(output_size.1),
        );
        if self.targets.as_ref().is_none_or(|targets| {
            targets.size.0 < required.0
                || targets.size.1 < required.1
                || size.0 < targets.size.0 / 2
                || size.1 < targets.size.1 / 2
                || targets.size.0 > output_size.0
                || targets.size.1 > output_size.1
        }) {
            if let Some(targets) = self.targets.take() {
                targets.destroy();
            }
            self.targets = Some(BoatTargets::new(
                device,
                size,
                self.format,
                &self.composite_layout,
                &self.target_buffer,
                self.vision,
            ));
        }
        let targets = self.targets.as_ref().unwrap();
        let (width, height) = (targets.size.0 as f32, targets.size.1 as f32);
        queue.write_buffer(
            &self.target_buffer,
            0,
            bytemuck::cast_slice(&[
                output_size.0 as f32 / width,
                output_size.1 as f32 / height,
                (output_size.0 as f32 - 2.0 * rect[0] as f32) / width - 1.0,
                1.0 - (output_size.1 as f32 - 2.0 * rect[1] as f32) / height,
                rect[0] as f32,
                rect[1] as f32,
                width,
                height,
            ]),
        );
        let surface_group = |fold_depth| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Boat surfaces and target"),
                layout: &self.surface_height_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(surface_height),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.target_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(fold_depth),
                    },
                ],
            })
        };
        let color_surfaces = surface_group(&targets.sail_depth);
        let fold_surfaces = surface_group(&targets.depth);
        let sail_rect = |batch: &SpriteBatch| {
            let sail = batch.vertices.start as usize..batch.vertices.end as usize;
            batch
                .sail
                .then(|| {
                    occupied_rect(&vertices[sail], output_size, view_height_m, camera_height_m)
                })
                .flatten()
        };
        let mut drawn = 0;
        while drawn < batches.len() {
            // The fold depths hold one sail in a pixel, so sails share passes
            // until one overlaps another. Mobile GPUs copy the whole target
            // into and out of their tile memory for every further pass.
            let mut sail_rects = Vec::new();
            let count = batches[drawn..]
                .iter()
                .take_while(|batch| {
                    let Some(rect) = sail_rect(batch) else {
                        return true;
                    };
                    let alone = !sail_rects.iter().any(|&other| overlap(rect, other));
                    sail_rects.push(rect);
                    alone
                })
                .count();
            let first = drawn == 0;
            let group = &batches[drawn..drawn + count];
            drawn += count;
            let final_pass = drawn == batches.len();
            if !sail_rects.is_empty() {
                // Cloth hides its own rear folds even where its silhouette is
                // filtered; those folds must not tint the cloth's front edge.
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Sail nearest fold"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.sail_depth,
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
                pass.set_bind_group(0, scene_bind_group, &[]);
                pass.set_bind_group(2, &fold_surfaces, &[]);
                pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_pipeline(&self.sail_depth_pipeline);
                for batch in group.iter().filter(|batch| batch.sail) {
                    pass.set_bind_group(1, &self.bind_groups[batch.image], &[]);
                    batch.draw(&mut pass);
                }
            }
            // Mobile GPUs copy stored samples out of their tile memory.
            let store = if final_pass {
                wgpu::StoreOp::Discard
            } else {
                wgpu::StoreOp::Store
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Boat shared depth"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.color,
                        depth_slice: None,
                        resolve_target: final_pass.then_some(&targets.resolved),
                        ops: wgpu::Operations {
                            load: if first {
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store,
                        },
                    }),
                    targets.auxiliary.as_ref().map(|(view, resolved)| {
                        wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: final_pass.then_some(resolved),
                            ops: wgpu::Operations {
                                load: if first {
                                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store,
                            },
                        }
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(1.0)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, scene_bind_group, &[]);
            pass.set_bind_group(2, &color_surfaces, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            for batch in group {
                pass.set_pipeline(if batch.sail {
                    &self.sail_pipeline
                } else {
                    &self.sprite_pipeline
                });
                pass.set_bind_group(1, &self.bind_groups[batch.image], &[]);
                batch.draw(&mut pass);
            }
        }
        self.compose(
            device,
            encoder,
            view,
            output_size,
            scene_bind_group,
            Some(rect),
        );
    }

    /// Lays down the boats, which fill `boats` of the output, and draws the
    /// birds over them. Without a `view` they go into the `picture`, and boats
    /// alone are one already.
    /// Compromise: a bird lower than the masthead is drawn over the sail too.
    fn compose(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&wgpu::TextureView>,
        output_size: (u32, u32),
        scene_bind_group: &wgpu::BindGroup,
        boats: Option<[u32; 4]>,
    ) {
        if let Some(picture) = self
            .bird_picture
            .take_if(|picture| picture.size != output_size)
        {
            picture.color.texture().destroy();
            picture.auxiliary.texture().destroy();
        }
        if view.is_none() && self.birds.seen && self.bird_picture.is_none() {
            self.bird_picture = Some(BirdPicture::new(
                device,
                output_size,
                self.format,
                &self.composite_layout,
            ));
        }
        let picture = self.bird_picture.as_ref().filter(|_| self.birds.seen);
        let (color, auxiliary, load) = match (view, picture) {
            (Some(view), _) => (view, None, wgpu::LoadOp::Load),
            (None, Some(picture)) => (
                &picture.color,
                Some(&picture.auxiliary),
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            ),
            (None, None) => return,
        };
        let attachment = |view| wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Boat composite and birds"),
            color_attachments: &[Some(attachment(color)), auxiliary.map(attachment)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let (Some(rect), Some(targets)) = (boats, &self.targets) {
            pass.set_scissor_rect(rect[0], rect[1], rect[2], rect[3]);
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, &targets.composite, &[]);
            pass.draw(0..3, 0..1);
            pass.set_scissor_rect(0, 0, output_size.0, output_size.1);
        }
        if self.birds.seen {
            self.birds.draw(&mut pass, scene_bind_group);
        }
    }
}

impl BirdPicture {
    fn new(
        device: &wgpu::Device,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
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
        let color = texture("Bird picture", format);
        let auxiliary = texture("Bird auxiliary", wgpu::TextureFormat::Rg16Float);
        let (width, height) = (size.0 as f32, size.1 as f32);
        let window = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Bird picture bounds"),
            contents: bytemuck::cast_slice(&[1.0, 1.0, 0.0, 0.0, 0.0, 0.0, width, height]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Bird picture"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: window.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&auxiliary),
                },
            ],
        });
        Self {
            size,
            color,
            auxiliary,
            bind_group,
        }
    }
}

/// A window of the output with the boats in it, or while a bird shows all of
/// the output with birds and boats: their light, premultiplied by its coverage,
/// where the window lies, and their luminance.
pub fn boat_picture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Boat picture"),
        entries: &[
            texture(0),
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
            texture(2),
        ],
    })
}

impl BoatTargets {
    fn new(
        device: &wgpu::Device,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        layout: &wgpu::BindGroupLayout,
        bounds: &wgpu::Buffer,
        vision: bool,
    ) -> Self {
        let texture = |label, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let color = texture(
            "Boat coverage",
            format,
            4,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let resolved = texture(
            "Boat resolved coverage",
            format,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth_usage =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let depth = texture(
            "Boat shared depth",
            wgpu::TextureFormat::Depth32Float,
            4,
            depth_usage,
        );
        let sail_depth = texture(
            "Sail nearest fold",
            wgpu::TextureFormat::Depth32Float,
            4,
            depth_usage,
        );
        let auxiliary = vision.then(|| {
            (
                texture(
                    "Boat auxiliary",
                    wgpu::TextureFormat::Rg16Float,
                    4,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
                texture(
                    "Boat auxiliary resolved",
                    wgpu::TextureFormat::Rg16Float,
                    1,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                ),
            )
        });
        let composite = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Boat composite"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&resolved),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: bounds.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        auxiliary.as_ref().map_or(&resolved, |(_, view)| view),
                    ),
                },
            ],
        });
        Self {
            size,
            color,
            resolved,
            auxiliary,
            depth,
            sail_depth,
            composite,
        }
    }

    fn destroy(&self) {
        let auxiliary = self
            .auxiliary
            .iter()
            .flat_map(|(view, resolved)| [view, resolved]);
        for view in [&self.color, &self.resolved, &self.depth, &self.sail_depth]
            .into_iter()
            .chain(auxiliary)
        {
            view.texture().destroy();
        }
    }
}

fn occupied_rect(
    vertices: &[Vertex],
    output: (u32, u32),
    view_height_m: f32,
    camera_height_m: f32,
) -> Option<[u32; 4]> {
    let view_width_m = view_height_m * output.0 as f32 / output.1 as f32;
    let mut low = Vector::new(output.0 as f32, output.1 as f32);
    let mut high = Vector::ZERO;
    for vertex in vertices {
        let [x, y, z] = vertex.position;
        let scale = 1.0 - z / camera_height_m;
        if scale <= 0.0 {
            return Some([0, 0, output.0, output.1]);
        }
        let pixel = Vector::new(
            (x / (view_width_m * scale) + 0.5) * output.0 as f32,
            (0.5 - y / (view_height_m * scale)) * output.1 as f32,
        );
        low = low.min(pixel);
        high = high.max(pixel);
    }
    let low = low.floor().max(Vector::ZERO);
    let high = high
        .ceil()
        .min(Vector::new(output.0 as f32, output.1 as f32));
    (high.x > low.x && high.y > low.y).then_some({
        [
            low.x as u32,
            low.y as u32,
            (high.x - low.x) as u32,
            (high.y - low.y) as u32,
        ]
    })
}

fn overlap(a: [u32; 4], b: [u32; 4]) -> bool {
    (0..2).all(|axis| a[axis] < b[axis] + b[axis + 2] && b[axis] < a[axis] + a[axis + 2])
}

fn vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Boat sprite vertices"),
        size: (capacity * mem::size_of::<Vertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn triangle_indices(quads: usize) -> impl Iterator<Item = u32> {
    SAIL_INDICES
        .into_iter()
        .map(u32::from)
        .chain((0..quads).flat_map(|quad| QUAD_INDICES.map(|index| (quad * 4 + index) as u32)))
}

fn index_buffer(device: &wgpu::Device, quads: usize) -> wgpu::Buffer {
    let indices: Vec<_> = triangle_indices(quads).collect();
    device.create_buffer_init(&BufferInitDescriptor {
        label: Some("Boat triangle indices"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    })
}

/// Whether a boat `offset_m` from the view's middle, or its shadow or its lantern's
/// light, can lie in the view.
fn reaches_view(
    offset_m: Vector,
    highest_m: f32,
    lights: [[f32; 3]; 2],
    half_view_m: Vector,
) -> bool {
    // A lantern hangs up to a boat's length from its middle. This is also room for
    // the hull, and for the shadow that refracted light carries on to a shallow bed.
    const BESIDE_M: f32 = LANTERN_REACH_M + 4.0;
    lights.iter().any(|&[x, y, z]| {
        // Compromise: under a lower light, shadows longer than about 200 m go missing.
        let shadow_m = if z > 0.0 {
            -Vector::new(x, y) / z.max(0.03) * highest_m
        } else {
            Vector::ZERO
        };
        let end_m = offset_m + shadow_m;
        let reach_m = half_view_m + Vector::splat(BESIDE_M);
        offset_m.min(end_m).cmple(reach_m).all() && offset_m.max(end_m).cmpge(-reach_m).all()
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sprite_vertices(
    scenes: &[BoatScene],
    cloth: &[ClothPose],
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: Vector,
    output_size: (u32, u32),
    view_height_m: f32,
    camera_height_m: f32,
    scene_footprint_m: f32,
    time_seconds: f64,
    mut lights: Option<&mut Vec<crate::lantern::LanternSource>>,
) -> (Vec<Vertex>, Vec<SpriteBatch>) {
    let mut vertices = Vec::new();
    let mut batches: Vec<SpriteBatch> = Vec::new();
    let mut ordered: Vec<_> = scenes.iter().zip(cloth).collect();
    // Authored deck details keep their local order; distinct coplanar boats
    // break depth ties by persistent identity.
    ordered.sort_by(|(a, _), (b, _)| a.id.cmp(&b.id));
    let conditions = game::world_celestial_conditions(world_geometry, time_seconds, camera_m);
    let orbit = game::celestial_orbit(conditions);
    let (sun, moon) = game::celestial_directions_at_height(world_geometry, orbit, conditions, 0.0);
    let half_view_m = 0.5
        * Vector::new(
            crate::view_width_m(output_size.0 as f32 / output_size.1 as f32, view_height_m),
            view_height_m,
        );
    for (boat_index, (scene, &cloth)) in ordered.into_iter().enumerate() {
        let state = if scene.wreck {
            1.0
        } else if scene.recently_damaged {
            2.0
        } else {
            0.0
        };
        let stern_m = (scene.hull_m[7] + scene.hull_m[8]) * 0.5;
        let center_m = (scene.hull_m[0] + stern_m) * 0.5;
        let mut center_offset_m = center_m - camera_m;
        center_offset_m.x -= (center_offset_m.x / world_geometry.width_m() as f32).round()
            * world_geometry.width_m() as f32;
        // The sheer rides less than 1 m over the water around it.
        let highest_m = 1.0 + DINGHY_BOOM_ABOVE_SHEER_M + scene.sail_luff_m;
        if !reaches_view(center_offset_m, highest_m, [sun, moon], half_view_m) {
            continue;
        }
        let forward = scene.hull_m[0] - stern_m;
        let heading_rad = f64::from(forward.y.atan2(forward.x));
        let mut pose = drawn_boat_pose(
            world_geometry,
            match_seed,
            time_seconds,
            center_m,
            heading_rad,
            scene.sea.as_ref(),
            scene_footprint_m,
        );
        let waterline_m = pose.sheer_m - (BOAT_SHEER_ABOVE_KEEL_M - BOAT_HULL_DRAFT_M);
        pose.sheer_m -= scene.sinkage_m;
        pose.deck_slope -= scene.heel * forward.normalize().perp();
        let foundered = scene.foundering_seconds / FOUNDERING_SECONDS as f32;
        if foundered > 0.0 {
            let ground_m = game::procedural_ground_elevation_m(
                world_geometry,
                match_seed,
                time_seconds,
                center_m,
            );
            pose.sheer_m = (pose.sheer_m - FOUNDERED_DEPTH_M * foundered.powi(3))
                .max(ground_m + BOAT_SHEER_ABOVE_KEEL_M);
            pose.deck_slope -= forward.normalize()
                * (FOUNDERING_TRIM * (std::f32::consts::PI * foundered).sin().powi(2));
        }
        let remaining = 1.0
            - ((foundered - FOUNDERING_FADE_START) / (1.0 - FOUNDERING_FADE_START)).clamp(0.0, 1.0);
        // Along a ray through sea-level offset q, the tilted sheer
        // intersects at h. Its h/(1 - h/H) is affine in q, so the shader
        // can recover the same mask even when the relief sits below it.
        let sheer_intercept_m = pose.sheer_m - pose.deck_slope.dot(center_offset_m);
        let sheer_scale = 1.0 - sheer_intercept_m / camera_height_m;
        let sock = scene
            .windsock
            .map(|sock| windsock_mesh_with_cloth(sock, time_seconds, cloth))
            .unwrap_or_default();
        let hull = hull_sprite_mesh(scene);
        let oars = oars_mesh(scene, center_m, forward.normalize());
        let stowed = stowed_mesh(scene, center_m, forward.normalize());
        let holed = holed_side(scene, center_m, forward.normalize());
        let line = line_mesh(
            scene,
            center_m,
            waterline_m - pose.sheer_m,
            time_seconds,
            view_height_m / output_size.1 as f32,
        );
        let (mesh, rigging, _) = indexed_boat_mesh(
            scene,
            time_seconds,
            view_height_m / output_size.1 as f32,
            cloth,
        );
        let rigging = hull.len() + rigging.start..hull.len() + rigging.end;
        let mut fixture = Vec::new();
        if let Some(lights) = lights.as_deref_mut().filter(|_| !scene.wreck) {
            let conditions =
                game::world_celestial_conditions(world_geometry, time_seconds, center_m);
            let directions = game::celestial_directions_at_height(
                world_geometry,
                game::celestial_orbit(conditions),
                conditions,
                0.0,
            );
            let intensity = crate::lantern::lantern_intensity_cd(world_geometry, directions.0[2]);
            if intensity > 0.0 {
                let seed = scene.id.as_ref().map_or(boat_index as u64, |id| {
                    id.bytes()
                        .fold(0_u64, |a, b| a.wrapping_mul(1099511628211) ^ u64::from(b))
                });
                let (flicker, displacement) = crate::lantern::lantern_flicker(time_seconds, seed);
                let intensity = intensity * flicker;
                fixture = crate::lantern::lantern_mesh(scene, intensity, displacement);
                let flame = fixture.last().unwrap();
                let (offset, height) =
                    tilted_by_deck(flame.position_m - center_m, flame.height_m, pose.deck_slope);
                let relative = center_offset_m + offset;
                let axis = forward.normalize();
                let across = Vector::new(-axis.y, axis.x);
                let half_beam = scene
                    .hull_m
                    .iter()
                    .map(|point| (*point - center_m).dot(across).abs())
                    .fold(0.0, f32::max);
                let height_m = pose.sheer_m + height;
                lights.push(crate::lantern::LanternSource {
                    position_and_intensity: [relative.x, relative.y, height_m, intensity],
                    cockpit_height_flux_and_spread: crate::lantern::cockpit_light(
                        height_m,
                        intensity,
                        forward.length(),
                        half_beam,
                    ),
                });
            }
        }
        let line_start = hull.len()
            + mesh.len()
            + sock.len()
            + fixture.len()
            + oars.len()
            + stowed.len()
            + holed.len();
        for (local_index, sprite) in hull
            .into_iter()
            .chain(mesh)
            .chain(sock)
            .chain(fixture)
            .chain(oars)
            .chain(stowed)
            .chain(holed)
            .chain(line)
            .enumerate()
        {
            // The line hangs from the boat to the water instead of leaning with it.
            let line = local_index >= line_start;
            let quads = rigging.contains(&local_index) || line;
            let index = vertices.len() as u32;
            if let Some(batch) = batches.last_mut().filter(|batch| {
                batch.image == sprite.image && batch.sail == sprite.sail && batch.quads == quads
            }) {
                batch.vertices.end = index + 1;
            } else {
                batches.push(SpriteBatch {
                    image: sprite.image,
                    sail: sprite.sail,
                    quads,
                    vertices: index..index + 1,
                });
            }
            let (offset_m, height_m) = tilted_by_deck(
                sprite.position_m - center_m,
                sprite.height_m,
                if line { Vector::ZERO } else { pose.deck_slope },
            );
            let relative_m = center_offset_m + offset_m;
            let height_m = pose.sheer_m + height_m;
            vertices.push(Vertex {
                position: [relative_m.x, relative_m.y, height_m],
                color: [
                    sprite.uv[0],
                    sprite.uv[1],
                    if sprite.image == 0 {
                        state
                    } else {
                        -sprite.shade
                    },
                ],
                // Opaque hull geometry takes all its coverage from the image.
                coverage_or_projected_sheer_m: if sprite.image == 0 {
                    let ray_m = relative_m / (1.0 - height_m / camera_height_m);
                    (pose.sheer_m + pose.deck_slope.dot(ray_m - center_offset_m)) / sheer_scale
                } else {
                    sprite.opacity
                },
                foundering: if foundered > 0.0 {
                    // Its shadow shrinks to the masthead as it fades.
                    let shaded_m = waterline_m + (1.0 - remaining) * FOUNDERED_DEPTH_M;
                    [height_m - shaded_m, remaining]
                } else {
                    AFLOAT
                },
            });
        }
    }
    (vertices, batches)
}

/// Turns a mesh about a boat's middle, forward along x, to where the boat lies.
fn aboard(
    mut mesh: Vec<BoatSpriteVertex>,
    center_m: Vector,
    forward: Vector,
) -> Vec<BoatSpriteVertex> {
    for vertex in &mut mesh {
        vertex.position_m = center_m + forward.rotate(vertex.position_m);
    }
    mesh
}

/// A pair of oars, dipped while they pull and lifted on their way forward.
fn oars_mesh(scene: &BoatScene, center_m: Vector, forward: Vector) -> Vec<BoatSpriteVertex> {
    let Some(stroke) = scene.stroke else {
        return Vec::new();
    };
    let (swing, lift) = (std::f32::consts::TAU * stroke).sin_cos();
    let half_beam_m = scene.hull.beam_m as f32 / 2.0;
    let mesh = [-1.0, 1.0]
        .into_iter()
        .flat_map(|side| {
            let along = Vector::new(side * 0.6 * swing, 1.0).normalize() * side;
            oar_mesh().into_iter().map(move |mut vertex| {
                let local_m = vertex.position_m;
                vertex.position_m = Vector::new(-0.1, side * half_beam_m) + along.rotate(local_m);
                vertex.height_m += 0.05 + local_m.x * (0.12 * lift - 0.16);
                vertex
            })
        })
        .collect();
    aboard(mesh, center_m, forward)
}

/// Where a side is stove in.
fn holed_side(scene: &BoatScene, center_m: Vector, forward: Vector) -> Vec<BoatSpriteVertex> {
    let Some((hole_m, damage)) = scene.hole else {
        return Vec::new();
    };
    let inboard = inboard(scene, hole_m);
    let mut mesh = hole_mesh(damage);
    for vertex in &mut mesh {
        let local_m = vertex.position_m;
        vertex.position_m = hole_m - local_m.x * inboard.perp() + local_m.y * inboard;
    }
    aboard(mesh, center_m, forward)
}

/// From a place on the side straight into the boat, forward and to port.
pub(crate) fn inboard(scene: &BoatScene, side_m: Vector) -> Vector {
    let half_m = (scene.hull.length_m - scene.hull.beam_m) as f32 / 2.0;
    (Vector::new(side_m.x.clamp(-half_m, half_m), 0.0) - side_m).normalize_or(Vector::X)
}

/// Compromise: stowed pieces are drawn at 70% of their size, so that they fit
/// between the thwarts and under the boom.
pub(crate) const STOWED_SCALE: f32 = 0.7;

/// Where the hold's pieces lie, two abreast on the cockpit's floor and then on top of
/// each other: forward and to port, and their height over the floor.
pub(crate) fn stowed_place_m(index: usize) -> (Vector, f32) {
    const FLOOR_M: [[f32; 2]; 4] = [[-0.72, 0.27], [-0.72, -0.27], [0.1, 0.28], [0.1, -0.28]];
    const LAYER_M: f32 = 0.32;
    let [along_m, across_m] = FLOOR_M[index % FLOOR_M.len()];
    let layer = (index / FLOOR_M.len()) as f32;
    // Each layer lies a little aside of the one below.
    (
        Vector::new(along_m + 0.18 * layer, across_m * (1.0 - 0.25 * layer)),
        LAYER_M * layer,
    )
}

/// The hold's pieces, the one that is being lifted aboard, and the water around
/// them.
fn stowed_mesh(scene: &BoatScene, center_m: Vector, forward: Vector) -> Vec<BoatSpriteVertex> {
    const LIFTED_OVER_M: f32 = 0.9;
    let port = forward.perp();
    let place = |index: usize| {
        let (place_m, height_m) = stowed_place_m(index);
        (place_m, height_m - COCKPIT_FLOOR_BELOW_SHEER_M)
    };
    let stowed = scene.hold.iter().enumerate().map(|(index, &goods)| {
        let (place_m, height_m) = place(index);
        (goods, place_m, height_m, STOWED_SCALE, gap_mesh(goods))
    });
    let lifted = scene.lift.map(|(goods, from_m, share)| {
        let (place_m, height_m) = place(scene.hold.len());
        let from_height_m = -0.4;
        (
            goods,
            from_m.lerp(place_m, share),
            from_height_m
                + (height_m - from_height_m) * share
                + 4.0 * LIFTED_OVER_M * share * (1.0 - share),
            1.0 + (STOWED_SCALE - 1.0) * share,
            Vec::new(),
        )
    });
    let mut mesh: Vec<BoatSpriteVertex> = stowed
        .chain(lifted)
        .flat_map(|(goods, place_m, height_m, scale, gap)| {
            gap.into_iter()
                .chain(cargo_mesh(goods, 0.0, 0.0))
                .map(move |mut vertex| {
                    let local_m = scale * vertex.position_m + place_m;
                    vertex.position_m = center_m + forward * local_m.x + port * local_m.y;
                    vertex.height_m = scale * vertex.height_m + height_m;
                    vertex
                })
        })
        .collect();
    if scene.flooded > 0.0 {
        mesh.extend(bilge_water(scene, center_m));
    }
    mesh
}

/// The water in the boat. It gathers in the middle of the floor, which lies
/// lowest, spreads up to the sides and then rises to the rail.
fn bilge_water(scene: &BoatScene, center_m: Vector) -> impl Iterator<Item = BoatSpriteVertex> {
    /// Inside the planking.
    const INSIDE: f32 = 0.78;
    const FLOOR_COVERED_AT: f32 = 0.25;
    let height_m = -COCKPIT_FLOOR_BELOW_SHEER_M * (1.0 - scene.flooded).max(0.1);
    let spread = INSIDE * (scene.flooded / FLOOR_COVERED_AT).min(1.0).sqrt();
    let rim = scene
        .hull_m
        .map(|point_m| center_m + spread * (point_m - center_m));
    (0..rim.len()).flat_map(move |index| {
        [center_m, rim[index], rim[(index + 1) % rim.len()]].map(|position_m| BoatSpriteVertex {
            image: 1,
            position_m,
            height_m,
            sail: false,
            uv: [0.0; 2],
            shade: BILGE_SHADE,
            opacity: 0.75,
        })
    })
}

/// The line from the side to the hooked piece.
fn line_mesh(
    scene: &BoatScene,
    center_m: Vector,
    water_m: f32,
    time_seconds: f64,
    pixel_footprint_m: f32,
) -> Vec<BoatSpriteVertex> {
    const ROPE_RADIUS_M: f32 = 0.02;
    let mut mesh = Vec::new();
    if let Some(hooked_m) = scene.hooked_m {
        crate::boat_asset::rope(
            &mut mesh,
            center_m,
            hooked_m,
            [0.1, water_m + 0.3],
            0.05,
            scene.apparent_wind_velocity_m_s,
            time_seconds,
            ROPE_RADIUS_M,
            pixel_footprint_m,
        );
    }
    mesh
}

#[allow(clippy::too_many_arguments)]
fn flotsam_vertices(
    flotsam: &[Flotsam],
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: Vector,
    footprint_m: f32,
    time_seconds: f64,
    vertices: &mut Vec<Vertex>,
    batches: &mut Vec<SpriteBatch>,
) {
    let first = vertices.len() as u32;
    for piece in flotsam {
        let [length_m, beam_m, height_m] = piece.goods.size_m();
        let draft_m = (f64::from(piece.immersion) * height_m) as f32;
        let pose = drawn_hull_pose(
            world_geometry,
            match_seed,
            time_seconds,
            piece.position_m,
            Waterplane {
                heading_rad: f64::from(piece.heading_rad),
                length_m,
                beam_m,
            },
            Some(&piece.sea),
            footprint_m,
            draft_m,
            0.0,
        );
        let sheer_m = pose.sheer_m + piece.aloft_m - piece.sunk_m;
        // What sinks casts no shadow on the water and fades as it goes.
        let sinking = if piece.sunk_m > 0.0 {
            let remaining = 1.0 - piece.sunk_m / game::prize::SUNK_M as f32;
            Some((pose.sheer_m + draft_m, remaining.max(0.0)))
        } else {
            None
        };
        let mut middle_m = piece.position_m - camera_m;
        middle_m.x -= (middle_m.x / world_geometry.width_m() as f32).round()
            * world_geometry.width_m() as f32;
        let along = Vector::from_angle(piece.heading_rad);
        for sprite in cargo_mesh(piece.goods, draft_m, piece.roll_rad) {
            let (offset_m, height_m) = tilted_by_deck(
                along.rotate(sprite.position_m),
                sprite.height_m,
                pose.deck_slope,
            );
            vertices.push(Vertex {
                position: (middle_m + offset_m).extend(sheer_m + height_m).into(),
                color: [sprite.uv[0], sprite.uv[1], -sprite.shade],
                coverage_or_projected_sheer_m: sprite.opacity,
                foundering: sinking.map_or(AFLOAT, |(surface_m, remaining)| {
                    let shaded_m = surface_m + (1.0 - remaining) * FOUNDERED_DEPTH_M;
                    [sheer_m + height_m - shaded_m, remaining]
                }),
            });
        }
    }
    if vertices.len() as u32 > first {
        batches.push(SpriteBatch {
            image: 1,
            sail: false,
            quads: false,
            vertices: first..vertices.len() as u32,
        });
    }
}
