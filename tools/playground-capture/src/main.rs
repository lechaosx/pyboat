use std::{env, fs, io::Write as _, path::PathBuf};

#[cfg(test)]
mod boat_depth_tests;
#[cfg(test)]
mod boat_lighting_tests;
#[cfg(test)]
mod lantern_tests;
#[cfg(test)]
mod submission_tests;
#[cfg(test)]
mod wake_tests;

use browser::{
    ADAPTING_FIELD_TEXELS, AdaptingField, BakedSurface, BakedSurfaceFrame, BakedSurfacePass,
    BakedSurfaceSizes, BakedSurfaceTextures, BedLightInput, BedLightMap, BedLightPass, BoatSprites,
    Caustics, ClothMotion, DroneCamera, ENVIRONMENT_FIELD_LAYERS, ENVIRONMENT_FIELD_TEXTURE_TEXELS,
    FieldGridHistory, FieldGridTuning, FieldGrids, GraphicsDetail, GraphicsQuality,
    LANDFORM_HORIZON_LAYER, NAMED_PLACES, OCCLUDER_FIELD_LAYERS, OCCLUDER_FIELD_TEXELS,
    OCCLUDER_FIELD_TEXTURE_LAYERS, OCEAN_WAVE_BAND_ROTATION_ROWS, PLACE_QUANTITIES,
    PlaceConditions, PlaceView, SETTLED_ADAPTATION_SECONDS, SURFACE_HEIGHT_CLEAR,
    SURFACE_HEIGHT_FORMAT, ScenePicture, TerrainCache, TerrainCacheFrame, TerrainCachePass,
    TerrainDepth, ViewSea, WAVE_GRID_LAYER, WaveTileUniforms, WaveTiles, baked_surface_sizes,
    boat_scene, cloud_noise_time_uniforms, describe_place, exposure_target, field_grids,
    find_place, noise_time_uniform, ocean_wave_uniforms, sample_view_cloud_state,
    seasonal_phase_factors, surface_height_texture, view_sea, view_width_m,
    visual_pixel_footprint_m, wave_tile_uniforms,
};
use bytemuck::{Pod, Zeroable};
use game::{
    OCEAN_WAVE_BAND_COUNT, OCEAN_WAVE_DIRECTIONS, celestial_lighting, celestial_orbit,
    cloud_field_time_coordinates_interpolated, dinghy_parameters,
    procedural_world_environment_interpolated, scalar_field_time_coordinates_interpolated,
    vector_field_time_coordinates_interpolated, world_celestial_conditions,
};
use rapier2d_f64::glamx::Vec2 as Vector;
use rapier2d_f64::prelude::Vector as PhysicsVector;
use serde::Serialize;
use simulation::{BoatMotion, TICKS_PER_SECOND, WorldGeometry};
use wgpu::util::DeviceExt;

mod bench;

const MAXIMUM_CAPTURE_PIXELS: u64 = 4096 * 4096;
const CLIP_FRAMES_PER_SECOND: f64 = 30.0;
/// The most pixels of the view one submission draws. A driver resets a card that
/// takes too long over one submission, amdgpu after 2 s by default, which can end
/// the desktop session, and `scene_direct` takes that long over a few megapixels.
const STRIP_PIXELS: u32 = 1 << 17;

/// The scene's binding of the adapting field.
const ADAPTING_FIELD_LAYOUT_ENTRY: wgpu::BindGroupLayoutEntry = wgpu::BindGroupLayoutEntry {
    binding: 7,
    visibility: wgpu::ShaderStages::FRAGMENT,
    ty: wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    },
    count: None,
};

#[derive(Clone, Debug, PartialEq)]
struct ShaderSelection {
    id: String,
    module: Option<&'static str>,
    constants: Vec<(&'static str, f64)>,
    /// The wave detail a diagnostic names, in place of the options'.
    quality: Option<GraphicsQuality>,
}

fn scene_selection() -> ShaderSelection {
    ShaderSelection {
        id: "scene".to_owned(),
        module: None,
        constants: Vec::new(),
        quality: None,
    }
}

#[derive(Clone)]
struct Options {
    output: PathBuf,
    width: u32,
    height: u32,
    camera_x_m: f32,
    camera_y_m: f32,
    world_width_m: f32,
    world_height_m: f32,
    view_height_m: f32,
    seed: u64,
    world_time_seconds: f64,
    /// Further clocks at which to capture the same view with the same pipelines.
    also_at_seconds: Vec<f64>,
    /// Films the view from its world time on for this long.
    clip_seconds: Option<f64>,
    /// Seconds of renderer-local cloud transport accumulated before the capture.
    cloud_motion_seconds: f64,
    diagnostic: ShaderSelection,
    detail: GraphicsDetail,
    legacy_shadow_look: bool,
    cloud_shadows: f32,
    landform_lighting: [f32; 4],
    landscape_visibility: [f32; 4],
    light_contribution_visibility: [u32; 4],
    land_material_color_visibility: [u32; 4],
    solid_material_color_visibility: [u32; 4],
    water_material_color_visibility: [u32; 4],
    /// Camera x, camera y, and view height of earlier frames whose terrain
    /// cache fills the requested view's frame reuses.
    prior_views: Vec<[f32; 3]>,
    skip_prior_fills: bool,
    /// Seconds between successive views, from the first prior view to the
    /// requested one, over which the eye adapts; without them, the eye is
    /// settled at the requested view.
    adaptation_seconds: Option<f32>,
    /// Adapts the whole view to the clear-sky light at its centre instead of
    /// its illumination, so lab switches that change the light leave exposure
    /// alone.
    fixed_adaptation: bool,
    bake_memory_bytes: u64,
    /// Peak of the tone curve in diffuse whites: 1 for SDR output, the game's
    /// HDR output peak otherwise. Values above 1 clip in the 8-bit image.
    output_peak: f32,
    /// Receives the elevation each pixel's eye ray meets on the scene's
    /// terrain depth.
    terrain_elevations: Option<PathBuf>,
    /// Receives the finest level of the Sun's bed-light map.
    bed_light: Option<PathBuf>,
    /// The drone camera's height above mean sea level in place of the game's.
    camera_height_m: Option<f32>,
    /// A boat's x and y in metres and its heading in degrees from world x.
    boat: Option<[f32; 3]>,
    extra_boats: Vec<[f32; 3]>,
    /// Every boat's speed along its heading; its track behind it is straight.
    boat_speed_m_s: f32,
    lightning_override: Option<[f32; 4]>,
    /// Draw only the boat's hull.
    boat_hull_only: bool,
    /// Draw the boat in front of every surface.
    boat_unhidden: bool,
    /// Leave out the scud, which the lab does not draw.
    no_scud: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    color: [f32; 3],
    is_terrain: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    camera_and_view_m: [f32; 4],
    drone_camera: [f32; 4],
    scalar_field_noise_times: [[u32; 4]; 3],
    match_seed: [u32; 2],
    world_size_m: [f32; 2],
    inverse_world_size_m: [f32; 2],
    css_view_height_px: f32,
    fog_reflectance: f32,
    world_phases_and_pixel_footprint_m: [f32; 4],
    pressure_noise_times: [[u32; 4]; 4],
    ocean_current_noise_time: [u32; 4],
    seasonal_phase_factors: [f32; 4],
    celestial_orbit_angles: [f32; 4],
    celestial_orbit_light: [f32; 4],
    view_cloud_motion_m: [f32; 4],
    cloud_noise_times: [[[u32; 4]; 3]; 3],
    exposure_and_output: [f32; 4],
    lightning_sources: [[f32; 4]; 4],
    environment_field_grid_m: [f32; 4],
    environment_field_texels: [u32; 4],
    cloud_weather_grid_m: [f32; 4],
    cloud_weather_texels: [u32; 4],
    cloud_shadow_grids: [f32; 4],
    occluder_field_grid_m: [[f32; 4]; OCCLUDER_FIELD_LAYERS],
    occluder_field_texels: [[u32; 4]; OCCLUDER_FIELD_LAYERS],
    wave_grid_m: [f32; 4],
    wave_grid_texels: [u32; 4],
    open_water_grid_m: [f32; 4],
    terrain_cache_grid_m: [f32; 4],
    terrain_cache_texels: [u32; 4],
    terrain_cache_level: [u32; 4],
    baked_surface_grid_m: [f32; 4],
    baked_surface_texels: [u32; 4],
    baked_surface_level: [u32; 4],
    baked_surface_other_grid_m: [f32; 4],
    baked_surface_other_texels: [u32; 4],
    ocean_swell_clock: [f32; 4],
    ocean_swell_knots: [[f32; 4]; 30],
    ocean_wave_band_rotations: [[f32; 4]; OCEAN_WAVE_BAND_ROTATION_ROWS],
    ocean_wave_table: [[[f32; 4]; OCEAN_WAVE_DIRECTIONS]; OCEAN_WAVE_BAND_COUNT],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PlaygroundUniforms {
    landform_lighting: [f32; 4],
    cloud_shadows: [f32; 4],
    layer_visibility: [f32; 4],
    landscape_visibility: [f32; 4],
    light_contribution_visibility: [u32; 4],
    land_material_color_visibility: [u32; 4],
    solid_material_color_visibility: [u32; 4],
    water_material_color_visibility: [u32; 4],
    environment_features: [f32; 4],
    material_features: [f32; 4],
    effect_features: [f32; 4],
    occluder_field_inspection: [u32; 4],
}

struct CaptureFields {
    empty_boat_shadows: browser::BoatShadowMaps,
    scene_layout: wgpu::BindGroupLayout,
    field_reading_layout: wgpu::BindGroupLayout,
    environment_view: wgpu::TextureView,
    occluder_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    environment_pipeline: wgpu::ComputePipeline,
    environment_layout: wgpu::BindGroupLayout,
    occluder_pipeline: wgpu::ComputePipeline,
    wave_grid_pipeline: wgpu::ComputePipeline,
    landform_horizon_layout: wgpu::BindGroupLayout,
    landform_horizon_input_view: wgpu::TextureView,
    landform_horizon_pipeline: wgpu::ComputePipeline,
    terrain_cache: TerrainCachePass,
    baked_surface: BakedSurfacePass,
    bed_light: BedLightPass,
    environment_output: wgpu::BindGroup,
    occluder_output: wgpu::BindGroup,
    landform_horizon_output: wgpu::BindGroup,
    wave_grid_output: wgpu::BindGroup,
    _textures: [wgpu::Texture; 2],
    no_cloud_shadows: wgpu::BindGroup,
}

struct CaptureFieldBindings {
    scene: wgpu::BindGroup,
    terrain_depth_input: wgpu::BindGroup,
    bed_light_input: BedLightInput,
    environment_input: wgpu::BindGroup,
    field_reading: wgpu::BindGroup,
    landform_horizon_input: wgpu::BindGroup,
    baked_surface_input: wgpu::BindGroup,
}

impl CaptureFields {
    /// `group_1_layout` is the playground uniform layout, or any layout for the
    /// production generators, which leave group 1 empty.
    #[allow(clippy::too_many_arguments)]
    fn new(
        device: &wgpu::Device,
        scene_uniform_layout: &wgpu::BindGroupLayout,
        group_1_layout: &wgpu::BindGroupLayout,
        occluder_shader_source: &str,
        occluder_constants: &[(&str, f64)],
        landform_horizon_shader_source: &str,
        landform_horizon_constants: &[(&str, f64)],
        baked_surface_shader_source: &str,
        baked_surface_constants: &[(&str, f64)],
        baked_surface_sizes: BakedSurfaceSizes,
        bed_light_constants: &[(&str, f64)],
    ) -> Self {
        let uniform_entry = |visibility| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let field_entry = |binding, visibility, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene uniforms and field grids layout"),
            entries: &[
                uniform_entry(wgpu::ShaderStages::VERTEX_FRAGMENT),
                field_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT, false),
                field_entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                field_entry(4, wgpu::ShaderStages::FRAGMENT, false),
                field_entry(5, wgpu::ShaderStages::FRAGMENT, false),
                field_entry(6, wgpu::ShaderStages::FRAGMENT, false),
                ADAPTING_FIELD_LAYOUT_ENTRY,
                TerrainDepth::SCENE_LAYOUT_ENTRY,
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[0],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[1],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[2],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[3],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[4],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[5],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[6],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[7],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[8],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[9],
                browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES[10],
                WaveTiles::SCENE_LAYOUT_ENTRIES[0],
                WaveTiles::SCENE_LAYOUT_ENTRIES[1],
                WaveTiles::SCENE_LAYOUT_ENTRIES[2],
                BedLightMap::SCENE_LAYOUT_ENTRIES[0],
                BedLightMap::SCENE_LAYOUT_ENTRIES[1],
                BedLightMap::SCENE_LAYOUT_ENTRIES[2],
            ],
        });
        let field_reading_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene uniforms and environment fields layout"),
                entries: &[
                    uniform_entry(wgpu::ShaderStages::COMPUTE),
                    field_entry(1, wgpu::ShaderStages::COMPUTE, false),
                ],
            });
        let environment_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene uniforms and open water layout"),
                entries: &[
                    uniform_entry(wgpu::ShaderStages::COMPUTE),
                    browser::OPEN_WATER_LAYOUT_ENTRY,
                ],
            });
        let landform_horizon_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene uniforms and landform layer layout"),
                entries: &[
                    uniform_entry(wgpu::ShaderStages::COMPUTE),
                    field_entry(2, wgpu::ShaderStages::COMPUTE, true),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let field_texture = |label, size, layers, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let environment_texture = field_texture(
            "capture environment fields",
            ENVIRONMENT_FIELD_TEXTURE_TEXELS,
            ENVIRONMENT_FIELD_LAYERS,
            wgpu::TextureFormat::Rgba32Float,
        );
        let occluder_texture = field_texture(
            "capture occluder fields",
            OCCLUDER_FIELD_TEXELS,
            OCCLUDER_FIELD_TEXTURE_LAYERS as u32,
            wgpu::TextureFormat::Rgba16Float,
        );
        let array_view = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let environment_view = array_view(&environment_texture);
        let occluder_view = array_view(&occluder_texture);
        let occluder_layers_view = |layers: std::ops::Range<usize>| {
            occluder_texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                base_array_layer: layers.start as u32,
                array_layer_count: Some(layers.len() as u32),
                ..Default::default()
            })
        };
        let occluder_output_view = occluder_layers_view(0..LANDFORM_HORIZON_LAYER);
        let landform_horizon_input_view = occluder_layers_view(0..LANDFORM_HORIZON_LAYER);
        let landform_horizon_output_view =
            occluder_layers_view(LANDFORM_HORIZON_LAYER..OCCLUDER_FIELD_LAYERS);
        let wave_grid_output_view =
            occluder_layers_view(WAVE_GRID_LAYER..OCCLUDER_FIELD_TEXTURE_LAYERS);
        let output_layout = |label, format| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                    },
                    count: None,
                }],
            })
        };
        let cloud_shadow_layout = browser::cloud_shadow_layout(device);
        let environment_output_layout = output_layout(
            "capture environment field output layout",
            wgpu::TextureFormat::Rgba32Float,
        );
        let occluder_output_layout = output_layout(
            "capture occluder field output layout",
            wgpu::TextureFormat::Rgba16Float,
        );
        let compute_pipeline = |label,
                                source: &str,
                                layouts: &[Option<&wgpu::BindGroupLayout>],
                                entry_point,
                                constants: &[(&str, f64)]| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let environment_pipeline = compute_pipeline(
            "capture environment field pipeline",
            browser::environment_field_shader_source(),
            &[Some(&environment_layout), Some(&environment_output_layout)],
            "generate_environment_fields",
            &[],
        );
        let occluder_pipeline = compute_pipeline(
            "capture occluder field pipeline",
            occluder_shader_source,
            &[
                Some(&field_reading_layout),
                Some(group_1_layout),
                Some(&occluder_output_layout),
                Some(&cloud_shadow_layout),
            ],
            "generate_occluder_fields",
            occluder_constants,
        );
        let wave_grid_pipeline = compute_pipeline(
            "capture wave grid pipeline",
            occluder_shader_source,
            &[
                Some(&field_reading_layout),
                Some(group_1_layout),
                Some(&occluder_output_layout),
                Some(&cloud_shadow_layout),
            ],
            "generate_wave_grid",
            occluder_constants,
        );
        let landform_horizon_pipeline = compute_pipeline(
            "capture landform horizon pipeline",
            landform_horizon_shader_source,
            &[
                Some(&landform_horizon_layout),
                Some(group_1_layout),
                Some(&occluder_output_layout),
            ],
            "generate_landform_horizons",
            landform_horizon_constants,
        );
        let output_bind_group = |label, layout, view| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        Self {
            environment_output: output_bind_group(
                "capture environment field output",
                &environment_output_layout,
                &environment_view,
            ),
            occluder_output: output_bind_group(
                "capture occluder field output",
                &occluder_output_layout,
                &occluder_output_view,
            ),
            landform_horizon_output: output_bind_group(
                "capture landform horizon output",
                &occluder_output_layout,
                &landform_horizon_output_view,
            ),
            wave_grid_output: output_bind_group(
                "capture wave grid output",
                &occluder_output_layout,
                &wave_grid_output_view,
            ),
            landform_horizon_layout,
            landform_horizon_input_view,
            landform_horizon_pipeline,
            scene_layout,
            field_reading_layout,
            environment_view,
            occluder_view,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("capture occluder field sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            environment_pipeline,
            environment_layout,
            occluder_pipeline,
            wave_grid_pipeline,
            terrain_cache: TerrainCachePass::new(device, scene_uniform_layout),
            baked_surface: BakedSurfacePass::new(
                device,
                BakedSurfaceTextures::new(device, baked_surface_sizes),
                baked_surface_shader_source,
                baked_surface_constants,
                group_1_layout,
            ),
            bed_light: BedLightPass::new(device, bed_light_constants),
            _textures: [environment_texture, occluder_texture],
            no_cloud_shadows: browser::cloud_shadows(device, &cloud_shadow_layout, 1).1,
            empty_boat_shadows: browser::BoatShadowMaps::new(device),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bindings(
        &self,
        device: &wgpu::Device,
        scene_buffer: &wgpu::Buffer,
        open_water: &wgpu::TextureView,
        adapting_field: &AdaptingField,
        terrain_depth: &TerrainDepth,
        bed_light: &BedLightMap,
        boat_shadows: Option<&browser::BoatShadowMaps>,
        wave_tiles: &WaveTiles,
    ) -> CaptureFieldBindings {
        let uniforms = wgpu::BindGroupEntry {
            binding: 0,
            resource: scene_buffer.as_entire_binding(),
        };
        let environment = wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(&self.environment_view),
        };
        let baked = self.baked_surface.textures();
        let [
            boat_shadow_maps,
            boat_shadow_frame,
            boat_sun_coverage,
            boat_sun_coverage_sampler,
            boat_sun_coverage_smear_sampler,
            lantern_sources,
            lantern_atlas,
            lantern_cells,
            lantern_sampler,
            wake_field,
            wake_field_sampler,
        ] = boat_shadows
            .unwrap_or(&self.empty_boat_shadows)
            .scene_entries();
        let [bed_light_map, bed_light_sampler, bed_light_draws] = bed_light.scene_entries();
        let [wave_tile_texture, wave_tile_sampler, wave_tile_uniforms] = wave_tiles.scene_entries();
        let occluder_fields = wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(&self.occluder_view),
        };
        let occluder_sampler = wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        };
        let baked_height = wgpu::BindGroupEntry {
            binding: 5,
            resource: wgpu::BindingResource::TextureView(&baked.height_view),
        };
        CaptureFieldBindings {
            bed_light_input: self.bed_light.input(
                device,
                bed_light,
                &[
                    uniforms.clone(),
                    environment.clone(),
                    occluder_fields.clone(),
                    occluder_sampler.clone(),
                    baked_height.clone(),
                    boat_shadow_frame.clone(),
                    wave_tile_texture.clone(),
                    wave_tile_sampler.clone(),
                    wave_tile_uniforms.clone(),
                    boat_sun_coverage.clone(),
                    boat_sun_coverage_sampler.clone(),
                ],
            ),
            scene: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene uniforms and field grids"),
                layout: &self.scene_layout,
                entries: &[
                    uniforms.clone(),
                    environment.clone(),
                    occluder_fields,
                    occluder_sampler,
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(
                            &self.terrain_cache.noise_view,
                        ),
                    },
                    baked_height,
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&baked.color_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&adapting_field.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: wgpu::BindingResource::TextureView(&terrain_depth.view),
                    },
                    boat_shadow_maps,
                    boat_shadow_frame,
                    boat_sun_coverage,
                    boat_sun_coverage_sampler,
                    boat_sun_coverage_smear_sampler,
                    lantern_sources,
                    lantern_atlas,
                    lantern_cells,
                    lantern_sampler,
                    wake_field,
                    wake_field_sampler,
                    wave_tile_texture,
                    wave_tile_sampler,
                    wave_tile_uniforms,
                    bed_light_map,
                    bed_light_sampler,
                    bed_light_draws,
                ],
            }),
            terrain_depth_input: terrain_depth.input_bind_group(
                device,
                scene_buffer,
                Some(&self.occluder_view),
            ),
            landform_horizon_input: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene uniforms and landform layer"),
                layout: &self.landform_horizon_layout,
                entries: &[
                    uniforms.clone(),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.landform_horizon_input_view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            }),
            environment_input: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene uniforms and open water"),
                layout: &self.environment_layout,
                entries: &[uniforms.clone(), browser::open_water_entry(open_water)],
            }),
            field_reading: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene uniforms and environment fields"),
                layout: &self.field_reading_layout,
                entries: &[uniforms, environment],
            }),
            baked_surface_input: self.baked_surface.input_bind_group(
                device,
                scene_buffer,
                &self.terrain_cache.noise_view,
                open_water,
            ),
        }
    }

    /// Bakes the texels `baked_surface` schedules; timestamps, when requested,
    /// go to query indices 8 and 9.
    fn encode_baked_surface(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        bindings: &CaptureFieldBindings,
        group_1: &wgpu::BindGroup,
        baked_surface: &BakedSurfaceFrame,
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        self.baked_surface.encode(
            queue,
            encoder,
            &bindings.baked_surface_input,
            group_1,
            baked_surface,
            timestamps.map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(8),
                end_of_pass_write_index: Some(9),
            }),
        );
    }

    /// Evaluates the texels `terrain_cache` schedules; timestamps, when
    /// requested, go to query indices 6 and 7.
    fn encode_terrain_cache(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene_uniform_bind_group: &wgpu::BindGroup,
        terrain_cache: &TerrainCacheFrame,
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        self.terrain_cache.encode(
            queue,
            encoder,
            scene_uniform_bind_group,
            terrain_cache,
            timestamps.map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(6),
                end_of_pass_write_index: Some(7),
            }),
        );
    }

    /// Timestamps, when requested, go to query indices 0 to 3; the
    /// environment fields' pair also times the wave tiles.
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_uniform_bind_group: &wgpu::BindGroup,
        bindings: &CaptureFieldBindings,
        occluder_group_1: &wgpu::BindGroup,
        cloud_shadows: Option<&wgpu::BindGroup>,
        grids: &FieldGrids,
        wave_tiles: (&WaveTiles, &WaveTileUniforms),
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        let timestamp_writes = |first| {
            timestamps.map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(first),
                end_of_pass_write_index: Some(first + 1),
            })
        };
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("capture environment field pass"),
                timestamp_writes: timestamp_writes(0),
            });
            pass.set_pipeline(&self.environment_pipeline);
            pass.set_bind_group(0, &bindings.environment_input, &[]);
            pass.set_bind_group(1, &self.environment_output, &[]);
            let [columns, rows] = grids.environment_workgroups();
            pass.dispatch_workgroups(columns, rows, 1);
            wave_tiles
                .0
                .dispatch(&mut pass, scene_uniform_bind_group, wave_tiles.1);
        }
        wave_tiles.0.copy(encoder, wave_tiles.1);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("capture occluder field pass"),
            timestamp_writes: timestamp_writes(2),
        });
        pass.set_pipeline(&self.occluder_pipeline);
        pass.set_bind_group(0, &bindings.field_reading, &[]);
        pass.set_bind_group(1, occluder_group_1, &[]);
        pass.set_bind_group(2, &self.occluder_output, &[]);
        pass.set_bind_group(3, cloud_shadows.unwrap_or(&self.no_cloud_shadows), &[]);
        let [columns, rows, layers] = grids.occluder_workgroups();
        pass.dispatch_workgroups(columns, rows, layers);
        pass.set_pipeline(&self.landform_horizon_pipeline);
        pass.set_bind_group(0, &bindings.landform_horizon_input, &[]);
        pass.set_bind_group(2, &self.landform_horizon_output, &[]);
        let [columns, rows, layers] = grids.landform_horizon_workgroups();
        pass.dispatch_workgroups(columns, rows, layers);
        pass.set_pipeline(&self.wave_grid_pipeline);
        pass.set_bind_group(0, &bindings.field_reading, &[]);
        pass.set_bind_group(2, &self.wave_grid_output, &[]);
        let [columns, rows] = grids.wave.workgroups();
        pass.dispatch_workgroups(columns, rows, 1);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DerivedOutput {
    current_air_temperature_c: f32,
    sun_direction: [f32; 3],
    sun_intensity: f32,
    moon_direction: [f32; 3],
    moon_intensity: f32,
    moon_light_color: [f32; 3],
    solar_eclipse_fraction: f32,
    lunar_penumbra_fraction: f32,
    lunar_umbra_fraction: f32,
    clear_sky_ambient_intensity: f32,
    /// Scene light of the adapting field at the view's centre, for scene
    /// compositions.
    adapting_light: Option<f32>,
    /// The colour of the light the view's centre is adapted to, at unit
    /// luminance, for scene compositions.
    adapting_white: Option<[f32; 3]>,
    /// Mean light the view returns, relative to a view of 20% grey.
    view_reflectance: Option<f32>,
    /// Stops of scene light the adapting field holds, row by row from the top.
    adapting_field_stops: Option<Vec<f32>>,
    /// The adapting field's white, as `adapting_white`, row by row from the top.
    adapting_field_white: Option<Vec<[f32; 3]>>,
    /// The share of light that the air passes over each texel of the field.
    air_transmittance: Option<Vec<f32>>,
    /// Center rod/cone neural backgrounds in photopic-equivalent cd/m²,
    /// followed by available rod/cone pigment. Interpolated as the shader does.
    eye_adaptation_state: Option<[f32; 4]>,
    /// Settled neutral-surface diagnostic, bounded at calibrated daylight.
    /// Actual transient sensitivity is carried by eye_adaptation_state.
    settled_exposure_multiplier: f32,
    ground_temperature_c: f32,
    water_temperature_c: f32,
    seasonal_snow_cover: f32,
    polar_ice_closure: f32,
    solid_ice_cover: f32,
    tide_height_m: f32,
    surface_wind_m_s: [f32; 2],
    surface_wind_speed_m_s: f32,
    upper_wind_m_s: [f32; 2],
    upper_wind_speed_m_s: f32,
    wind_shear_m_s: [f32; 2],
    wind_shear_speed_m_s: f32,
    relative_humidity: f32,
    instability: f32,
    lift: f32,
    low_cloudiness: f32,
    upper_cloudiness: f32,
    rain_intensity: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImageMetrics {
    mean_luminance: f32,
    mean_red: f32,
    mean_green: f32,
    mean_blue: f32,
    luminance_contrast: f32,
    luminance_p10: f32,
    luminance_p50: f32,
    luminance_p90: f32,
    dark_pixel_fraction: f32,
    bright_pixel_fraction: f32,
    warm_pixel_fraction: f32,
    center_vertical_rgb_step: f32,
    center_horizontal_rgb_step: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureReport {
    image: String,
    width: u32,
    height: u32,
    camera_m: [f32; 2],
    world_size_m: [f32; 2],
    view_height_m: f32,
    seed: u64,
    world_time_seconds: f64,
    cloud_motion_seconds: f64,
    view_cloud_motion_m: [f32; 4],
    diagnostic: String,
    /// The preset that sets the fine settings that follow, or `custom`.
    quality: &'static str,
    waves: &'static str,
    caustics: &'static str,
    legacy_shadow_look: bool,
    derived: DerivedOutput,
    image_metrics: ImageMetrics,
    boats: Vec<[f32; 3]>,
    boat_speed_m_s: f32,
    lightning_sources: [[f32; 4]; 4],
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    match parse_options()? {
        Command::Capture(options) => pollster::block_on(render(&options)),
        Command::Bench(options) => pollster::block_on(bench::run(&options)),
        Command::Find(options, conditions) => find(&options, &conditions),
    }
}

enum Command {
    Capture(Box<Options>),
    Bench(bench::BenchOptions),
    Find(Box<Options>, PlaceConditions),
}

/// Prints the found view as capture options, and what is there.
fn find(options: &Options, conditions: &PlaceConditions) -> Result<(), String> {
    let start = PlaceView {
        center_m: Vector::new(options.camera_x_m, options.camera_y_m),
        height_m: options.view_height_m,
        world_time_seconds: options.world_time_seconds,
    };
    let view = find_place(options.seed, start, conditions)
        .ok_or("found no place that meets the conditions within a month")?;
    eprintln!("{}", describe_place(options.seed, view));
    println!(
        "--seed {:#x} --camera-x {} --camera-y {} --view-height {} --world-time {}",
        options.seed, view.center_m.x, view.center_m.y, view.height_m, view.world_time_seconds,
    );
    Ok(())
}

fn default_options() -> Options {
    Options {
        output: PathBuf::from("playground-capture.png"),
        width: 960,
        height: 600,
        camera_x_m: 0.0,
        camera_y_m: 0.0,
        world_width_m: 64_000.0,
        world_height_m: 64_000.0,
        view_height_m: 480.0,
        seed: 0x5eed,
        world_time_seconds: 37.0,
        also_at_seconds: Vec::new(),
        clip_seconds: None,
        cloud_motion_seconds: 0.0,
        diagnostic: scene_selection(),
        detail: GraphicsQuality::High.detail(),
        legacy_shadow_look: false,
        cloud_shadows: 1.0,
        landform_lighting: [1.0, 1.0, 320.0, 0.0],
        landscape_visibility: [1.0; 4],
        light_contribution_visibility: [1; 4],
        land_material_color_visibility: [1; 4],
        solid_material_color_visibility: [1; 4],
        water_material_color_visibility: [1; 4],
        prior_views: Vec::new(),
        skip_prior_fills: false,
        adaptation_seconds: None,
        fixed_adaptation: false,
        // A desktop's, without the raise for a large reported device memory.
        bake_memory_bytes: browser::baked_surface_memory_bytes(false, None),
        output_peak: 1.0,
        terrain_elevations: None,
        bed_light: None,
        camera_height_m: None,
        boat: None,
        extra_boats: Vec::new(),
        boat_speed_m_s: 0.0,
        lightning_override: None,
        boat_hull_only: false,
        boat_unhidden: false,
        no_scud: false,
    }
}

fn visibility_inspection(options: &Options) -> bool {
    options.diagnostic.id.starts_with("scene_occluder_coverage")
        || options.landscape_visibility != [1.0; 4]
        || options.light_contribution_visibility != [1; 4]
        || options.land_material_color_visibility != [1; 4]
        || options.solid_material_color_visibility != [1; 4]
        || options.water_material_color_visibility != [1; 4]
        || options.cloud_shadows != 1.0
        || options.landform_lighting != [1.0, 1.0, 320.0, 0.0]
}

fn parse_options() -> Result<Command, String> {
    let mut options = default_options();
    let mut bench = false;
    let mut find = None;
    let mut output_dir = None;
    let mut baseline = None;
    let mut warmup_iterations = 5;
    let mut timed_iterations = 20;
    let mut frame_budget_ms: f64 = 16.7;
    let mut width = None;
    let mut height = None;
    let mut bench_only_option = None;
    let mut capture_only_option = None;
    let mut lab_only_option = None;
    let mut quality = GraphicsQuality::High;
    let mut caustics = None;
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let value = |arguments: &mut std::iter::Skip<std::env::Args>| {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} requires a value"))
        };
        match argument.as_str() {
            "--bench" | "--output-dir" | "--baseline" | "--warmup" | "--iterations"
            | "--frame-budget" => {
                bench_only_option.get_or_insert_with(|| argument.clone());
            }
            "--width" | "--height" | "--night-trial" | "--bright-trial" | "--surf-trial"
            | "--help" | "-h" => {}
            _ => {
                capture_only_option.get_or_insert_with(|| argument.clone());
            }
        }
        if matches!(
            argument.as_str(),
            "--legacy-shadow-look"
                | "--cloud-shadows"
                | "--landform-lighting"
                | "--landscape-visibility"
                | "--light-contributions"
                | "--land-material-colors"
                | "--solid-material-colors"
                | "--water-material-colors"
        ) {
            lab_only_option.get_or_insert_with(|| argument.clone());
        }
        match argument.as_str() {
            "--bench" => bench = true,
            "--find" => find = Some(value(&mut arguments)?.parse()?),
            "--output-dir" => output_dir = Some(PathBuf::from(value(&mut arguments)?)),
            "--baseline" => baseline = Some(PathBuf::from(value(&mut arguments)?)),
            "--warmup" => warmup_iterations = parse(&value(&mut arguments)?, &argument)?,
            "--iterations" => timed_iterations = parse(&value(&mut arguments)?, &argument)?,
            "--frame-budget" => frame_budget_ms = parse(&value(&mut arguments)?, &argument)?,
            "--output" => options.output = value(&mut arguments)?.into(),
            "--width" => width = Some(parse(&value(&mut arguments)?, &argument)?),
            "--height" => height = Some(parse(&value(&mut arguments)?, &argument)?),
            "--camera-x" => options.camera_x_m = parse(&value(&mut arguments)?, &argument)?,
            "--camera-y" => options.camera_y_m = parse(&value(&mut arguments)?, &argument)?,
            "--world-width" => options.world_width_m = parse(&value(&mut arguments)?, &argument)?,
            "--world-height" => options.world_height_m = parse(&value(&mut arguments)?, &argument)?,
            "--view-height" => options.view_height_m = parse(&value(&mut arguments)?, &argument)?,
            "--seed" => options.seed = parse_seed(&value(&mut arguments)?)?,
            "--world-time" => {
                options.world_time_seconds = parse(&value(&mut arguments)?, &argument)?
            }
            "--clip" => options.clip_seconds = Some(parse(&value(&mut arguments)?, &argument)?),
            "--also-at" => options
                .also_at_seconds
                .push(parse(&value(&mut arguments)?, &argument)?),
            "--cloud-motion" => {
                options.cloud_motion_seconds = parse(&value(&mut arguments)?, &argument)?
            }
            "--diagnostic" => options.diagnostic = parse_diagnostic(&value(&mut arguments)?)?,
            "--quality" => {
                let name = value(&mut arguments)?;
                quality = GraphicsQuality::parse(&name)
                    .ok_or_else(|| format!("invalid value for {argument}: {name}"))?;
            }
            "--caustics" => {
                let name = value(&mut arguments)?;
                caustics = Some(
                    Caustics::parse(&name)
                        .ok_or_else(|| format!("invalid value for --caustics: {name}"))?,
                );
            }
            "--legacy-shadow-look" => options.legacy_shadow_look = true,
            "--cloud-shadows" => {
                options.cloud_shadows = match value(&mut arguments)?.as_str() {
                    "0" => 0.0,
                    "1" => 1.0,
                    _ => return Err(format!("{argument} must be zero or one")),
                }
            }
            "--landform-lighting" => {
                let lighting = parse_f32x4(&value(&mut arguments)?, &argument)?;
                if !lighting[..2]
                    .iter()
                    .all(|lane| *lane == 0.0 || *lane == 1.0)
                {
                    return Err(format!("{argument} relief and shadows must be zero or one"));
                }
                options.landform_lighting = lighting;
            }
            "--landscape-visibility" => {
                options.landscape_visibility = parse_f32x4(&value(&mut arguments)?, &argument)?
            }
            "--light-contributions" => {
                options.light_contribution_visibility =
                    parse_u32x4(&value(&mut arguments)?, &argument)?
            }
            "--land-material-colors" => {
                options.land_material_color_visibility =
                    parse_u32x4(&value(&mut arguments)?, &argument)?
            }
            "--solid-material-colors" => {
                options.solid_material_color_visibility =
                    parse_u32x4(&value(&mut arguments)?, &argument)?
            }
            "--water-material-colors" => {
                options.water_material_color_visibility =
                    parse_u32x4(&value(&mut arguments)?, &argument)?
            }
            "--prior-view" => {
                let view = parse_f32x3(&value(&mut arguments)?, &argument)?;
                validate_capture_spatial_inputs(view[0], view[1], view[2])?;
                options.prior_views.push(view);
            }
            "--skip-prior-fills" => options.skip_prior_fills = true,
            "--adaptation-seconds" => {
                let seconds: f32 = parse(&value(&mut arguments)?, &argument)?;
                if !(seconds.is_finite() && seconds >= 0.0) {
                    return Err("--adaptation-seconds must be finite and nonnegative".to_owned());
                }
                options.adaptation_seconds = Some(seconds);
            }
            "--fixed-adaptation" => options.fixed_adaptation = true,
            "--touch-budget" => {
                options.bake_memory_bytes = browser::baked_surface_memory_bytes(true, None)
            }
            "--output-peak" => {
                options.output_peak = parse(&value(&mut arguments)?, &argument)?;
                if !(options.output_peak.is_finite() && options.output_peak >= 1.0) {
                    return Err("--output-peak must be finite and at least 1".to_owned());
                }
            }
            "--camera-height" => {
                let height_m: f32 = parse(&value(&mut arguments)?, &argument)?;
                if !(height_m.is_finite() && height_m > 0.0) {
                    return Err("--camera-height must be positive and finite".to_owned());
                }
                options.camera_height_m = Some(height_m);
            }
            "--terrain-elevations" => {
                options.terrain_elevations = Some(value(&mut arguments)?.into())
            }
            "--bed-light" => options.bed_light = Some(value(&mut arguments)?.into()),
            "--boat" => {
                let boat = parse_f32x3(&value(&mut arguments)?, &argument)?;
                if options.boat.is_some() {
                    options.extra_boats.push(boat);
                } else {
                    options.boat = Some(boat);
                }
            }
            "--lightning" => {
                let light = parse_f32x4(&value(&mut arguments)?, &argument)?;
                if light[2] < 0.0 || light[3] < 0.0 {
                    return Err("--lightning needs a nonnegative base and intensity".into());
                }
                options.lightning_override = Some(light);
            }
            "--boat-speed" => {
                let speed_m_s: f32 = parse(&value(&mut arguments)?, &argument)?;
                if !speed_m_s.is_finite() {
                    return Err("--boat-speed must be finite".to_owned());
                }
                options.boat_speed_m_s = speed_m_s;
            }
            "--boat-hull-only" => options.boat_hull_only = true,
            "--night-trial" => browser::start_night_trial(),
            "--bright-trial" => browser::start_bright_trial(),
            "--surf-trial" => browser::start_surf_trial(),
            "--boat-unhidden" => options.boat_unhidden = true,
            "--no-scud" => options.no_scud = true,
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let preset = quality.detail();
    options.detail = GraphicsDetail {
        caustics: caustics.unwrap_or(preset.caustics),
        ..preset
    };
    if bench {
        if let Some(option) = capture_only_option {
            return Err(format!("{option} does not apply to --bench"));
        }
        let (width, height) = (width.unwrap_or(1920), height.unwrap_or(1080));
        validate_capture_dimensions(width, height, u32::MAX)?;
        if timed_iterations == 0 {
            return Err("--iterations must be positive".to_owned());
        }
        if !(frame_budget_ms.is_finite() && frame_budget_ms > 0.0) {
            return Err("--frame-budget must be positive and finite".to_owned());
        }
        return Ok(Command::Bench(bench::BenchOptions {
            output_dir: output_dir.ok_or("--bench requires --output-dir")?,
            baseline,
            width,
            height,
            warmup_iterations,
            timed_iterations,
            frame_budget_ms,
        }));
    }
    if let Some(option) = bench_only_option {
        return Err(format!("{option} requires --bench"));
    }
    if let Some(option) = lab_only_option
        && renders_production(&options.diagnostic)
    {
        return Err(format!("{option} applies only to lab compositions"));
    }
    options.width = width.unwrap_or(options.width);
    options.height = height.unwrap_or(options.height);
    validate_capture_output_path(&options.output)?;
    validate_capture_dimensions(options.width, options.height, u32::MAX)?;
    validate_time_seconds(options.world_time_seconds, "--world-time")?;
    if !options.also_at_seconds.is_empty()
        && (options.bed_light.is_some() || options.terrain_elevations.is_some())
    {
        return Err(
            "--bed-light and --terrain-elevations hold one capture, so not with --also-at"
                .to_owned(),
        );
    }
    if let Some(seconds) = options.clip_seconds {
        validate_time_seconds(options.world_time_seconds + seconds, "--clip")?;
        if seconds < 1.0 / CLIP_FRAMES_PER_SECOND {
            return Err("--clip must last at least a frame".to_owned());
        }
        if !options.also_at_seconds.is_empty()
            || options.bed_light.is_some()
            || options.terrain_elevations.is_some()
        {
            return Err("--clip writes nothing but its frames".to_owned());
        }
    }
    let mut earliest_seconds = options.world_time_seconds;
    for &seconds in &options.also_at_seconds {
        validate_time_seconds(seconds, "--also-at")?;
        earliest_seconds = earliest_seconds.min(seconds);
    }
    if !(0.0..=earliest_seconds).contains(&options.cloud_motion_seconds) {
        return Err("--cloud-motion must be from 0 through every capture's seconds".to_owned());
    }
    validate_capture_spatial_inputs(
        options.camera_x_m,
        options.camera_y_m,
        options.view_height_m,
    )?;
    if !(8_000.0..=256_000.0).contains(&options.world_width_m)
        || !(8_000.0..=256_000.0).contains(&options.world_height_m)
    {
        return Err("world dimensions must be between 8000 and 256000 metres".to_owned());
    }
    if let Some(conditions) = find {
        if (options.world_width_m, options.world_height_m) != (64_000.0, 64_000.0) {
            return Err("--find searches only the game's world size".to_owned());
        }
        return Ok(Command::Find(Box::new(options), conditions));
    }
    Ok(Command::Capture(Box::new(options)))
}

fn parse<T: std::str::FromStr>(value: &str, option: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("invalid value for {option}: {value}"))
}

fn parse_seed(value: &str) -> Result<u64, String> {
    value
        .strip_prefix("0x")
        .map_or_else(|| value.parse(), |hex| u64::from_str_radix(hex, 16))
        .map_err(|_| format!("invalid seed: {value}"))
}

fn parse_f32x3(value: &str, option: &str) -> Result<[f32; 3], String> {
    let values = value
        .split(',')
        .map(|value| parse(value, option))
        .collect::<Result<Vec<_>, _>>()?;
    values
        .try_into()
        .map_err(|_| format!("{option} requires three comma-separated values"))
}

fn parse_f32x4(value: &str, option: &str) -> Result<[f32; 4], String> {
    let values = value
        .split(',')
        .map(|value| parse(value, option))
        .collect::<Result<Vec<_>, _>>()?;
    let values: [f32; 4] = values
        .try_into()
        .map_err(|_| format!("{option} requires four comma-separated values"))?;
    if values.iter().all(|value| value.is_finite()) {
        Ok(values)
    } else {
        Err(format!("{option} values must be finite"))
    }
}

fn parse_u32x4(value: &str, option: &str) -> Result<[u32; 4], String> {
    let values = value
        .split(',')
        .map(|value| parse(value, option))
        .collect::<Result<Vec<_>, _>>()?;
    let values: [u32; 4] = values
        .try_into()
        .map_err(|_| format!("{option} requires four comma-separated values"))?;
    if values.iter().all(|value| *value <= 1) {
        Ok(values)
    } else {
        Err(format!("{option} values must be zero or one"))
    }
}

fn diagnostic(
    id: &str,
    module: &'static str,
    constants: &[(&'static str, f64)],
) -> ShaderSelection {
    ShaderSelection {
        id: id.to_owned(),
        module: Some(module),
        constants: constants.to_vec(),
        quality: None,
    }
}

/// Whether `selection` renders the game's own shaders.
fn renders_production(selection: &ShaderSelection) -> bool {
    matches!(
        selection.id.as_str(),
        "scene_production" | "scene_production_all_branches"
    )
}

fn parse_diagnostic(value: &str) -> Result<ShaderSelection, String> {
    let selection = match value {
        "scene" => scene_selection(),
        "scene_direct" | "scene_neutral" | "scene_occluder_coverage" | "scene_production" => {
            ShaderSelection {
                id: value.to_owned(),
                module: None,
                constants: Vec::new(),
                quality: None,
            }
        }
        "scene_occluder_coverage_all_branches" | "scene_production_all_branches" => {
            ShaderSelection {
                id: value.to_owned(),
                module: None,
                constants: vec![("EVALUATE_ALL_BRANCHES", 1.0)],
                quality: None,
            }
        }
        "atmosphere_water_vapor" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 0.0)],
        ),
        "weather_relative_humidity" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 1.0)],
        ),
        "weather_instability" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 2.0)],
        ),
        "weather_lift" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 3.0)],
        ),
        "weather_low_coverage" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 4.0)],
        ),
        "weather_regional_condensation" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 7.0)],
        ),
        "weather_deck_cover" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 8.0)],
        ),
        "weather_storm_potential" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 9.0)],
        ),
        "weather_sky_fraction" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 10.0)],
        ),
        "weather_canopy_optical_thickness" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 5.0)],
        ),
        "weather_rain" => diagnostic(
            value,
            "atmosphere_conditions",
            &[("ATMOSPHERE_CONDITION_OUTPUT", 6.0)],
        ),
        "cloud_cumulus_shadow" => diagnostic(value, "cloud_field", &[("CLOUD_FIELD_OUTPUT", 0.0)]),
        "cloud_deck_shadow" => diagnostic(value, "cloud_field", &[("CLOUD_FIELD_OUTPUT", 1.0)]),
        "cloud_cumulus_along_two_lights" => {
            diagnostic(value, "cloud_field", &[("CLOUD_FIELD_OUTPUT", 2.0)])
        }
        "lighting_cloud_transmittance" => diagnostic(
            value,
            "lighting_cloud_shadow",
            &[("CLOUD_SHADOW_OUTPUT", 0.0)],
        ),
        "lighting_ambient_sky_occlusion" => diagnostic(
            value,
            "lighting_cloud_shadow",
            &[("CLOUD_SHADOW_OUTPUT", 1.0)],
        ),
        "lighting_solar_elevation" => {
            diagnostic(value, "lighting_solar", &[("LIGHTING_SOLAR_OUTPUT", 0.0)])
        }
        "lighting_solar_eclipse_coverage" => {
            diagnostic(value, "lighting_solar", &[("LIGHTING_SOLAR_OUTPUT", 1.0)])
        }
        "lighting_low_cloud_sun_visibility" => {
            diagnostic(value, "lighting_solar", &[("LIGHTING_SOLAR_OUTPUT", 2.0)])
        }
        "lighting_canopy_sun_visibility" => {
            diagnostic(value, "lighting_solar", &[("LIGHTING_SOLAR_OUTPUT", 3.0)])
        }
        "lighting_surface_sun_amount" => {
            diagnostic(value, "lighting_solar", &[("LIGHTING_SOLAR_OUTPUT", 4.0)])
        }
        "lighting_receiver_moon_datum" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 5.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 0.0),
            ],
        ),
        "lighting_receiver_moon_low_cloud" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 5.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 900.0),
            ],
        ),
        "lighting_receiver_moon_canopy" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 5.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 3_600.0),
            ],
        ),
        "lighting_receiver_moon_ambient_datum" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 6.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 0.0),
            ],
        ),
        "lighting_receiver_moon_ambient_low_cloud" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 6.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 900.0),
            ],
        ),
        "lighting_receiver_moon_ambient_canopy" => diagnostic(
            value,
            "lighting_solar",
            &[
                ("LIGHTING_SOLAR_OUTPUT", 6.0),
                ("LIGHTING_RECEIVER_HEIGHT_M", 3_600.0),
            ],
        ),
        "lighting_canopy_transfer_clear" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 0.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 0.0),
            ],
        ),
        "lighting_canopy_transfer_zero" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 1.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 0.0),
            ],
        ),
        "lighting_canopy_transfer_veil" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 1.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 1.0),
            ],
        ),
        "lighting_canopy_transfer_thin" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 1.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 6.0),
            ],
        ),
        "lighting_canopy_transfer_thick" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 1.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 30.0),
            ],
        ),
        "lighting_canopy_underside_sweep" => diagnostic(
            value,
            "lighting_canopy_transfer",
            &[
                ("CANOPY_TRANSFER_OUTPUT", 2.0),
                ("CANOPY_TRANSFER_OPTICAL_THICKNESS", 30.0),
            ],
        ),
        "lighting_night_vision_unadapted" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 21.0),
                ("LIGHTING_MODEL_EXPOSURE_GAIN", 1.0),
            ],
        ),
        "lighting_night_vision_adapted" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 21.0),
                ("LIGHTING_MODEL_EXPOSURE_GAIN", 1e7),
            ],
        ),
        // Gains of a view adapted to daylight, to about 0.3 cd/m², and to
        // starlight; signals of dark ground under starlight and of white
        // under a quarter Moon, in scene light.
        name if name.starts_with("vision_") => {
            let (output, gain, color, signal, phase) = match name {
                // The darkest shade above black that an 8-bit screen shows.
                "vision_noise_day" => (22.0, 1.0, [0.0; 3], 3e-4, 0.0),
                "vision_noise_dark" => (22.0, 1e7, [0.0; 3], 1e-9, 0.0),
                "vision_noise_bright" => (22.0, 1e7, [0.0; 3], 1e-7, 0.0),
                "vision_noise_later" => (22.0, 1e7, [0.0; 3], 1e-9, 0.5),
                "vision_noise_period" => (22.0, 1e7, [0.0; 3], 1e-9, 4096.0),
                "vision_noise_before_wrap" => (22.0, 1e7, [0.0; 3], 1e-9, 4095.999),
                "vision_noise_after_wrap" => (22.0, 1e7, [0.0; 3], 1e-9, 0.001),
                "vision_noise_black" => (23.0, 1e7, [0.0; 3], 1e-9, 0.0),
                _ => {
                    let (color, response) = name[7..]
                        .split_once('_')
                        .ok_or_else(|| format!("unknown diagnostic: {name}"))?;
                    let color = match color {
                        "red" => [0.5, 0.0, 0.0],
                        "blue" => [0.0, 0.0, 0.5],
                        "gray" => [0.5; 3],
                        "white" => [1.0; 3],
                        _ => return Err(format!("unknown diagnostic: {name}")),
                    };
                    let gain = match response {
                        "cones" => 1.0,
                        "mesopic" => 1e4,
                        "rods" => 1e7,
                        _ => return Err(format!("unknown diagnostic: {name}")),
                    };
                    (21.0, gain, color, 1e-9, 0.0)
                }
            };
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", output),
                    ("LIGHTING_MODEL_EXPOSURE_GAIN", gain),
                    ("LIGHTING_MODEL_VISION_RED", color[0]),
                    ("LIGHTING_MODEL_VISION_GREEN", color[1]),
                    ("LIGHTING_MODEL_VISION_BLUE", color[2]),
                    ("LIGHTING_MODEL_SIGNAL", signal),
                    ("LIGHTING_MODEL_NOISE_PHASE", phase),
                ],
            )
        }
        // A 50% grey under CIE illuminant A (a 2856 K blackbody, in linear
        // sRGB at unit luminance) as the cones of an eye adapted to it at the
        // given exposure gain see it.
        name if name.starts_with("chromatic_adaptation_") => {
            let gain: f64 = name["chromatic_adaptation_".len()..]
                .parse()
                .map_err(|_| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 31.0),
                    ("LIGHTING_MODEL_EXPOSURE_GAIN", gain),
                    ("LIGHTING_MODEL_VISION_RED", 1.84492),
                    ("LIGHTING_MODEL_VISION_GREEN", 0.82622),
                    ("LIGHTING_MODEL_VISION_BLUE", 0.23344),
                ],
            )
        }
        "lighting_display_response" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 26.0)],
        ),
        // Deep water's colour under an eye settled to 14 times daylight.
        "lighting_flash_vision_ramp" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 36.0),
                ("LIGHTING_MODEL_ADAPTING_LIGHT", 14.0),
                ("LIGHTING_MODEL_VISION_RED", 0.05),
                ("LIGHTING_MODEL_VISION_GREEN", 0.08),
                ("LIGHTING_MODEL_VISION_BLUE", 0.13),
            ],
        ),
        name if name.starts_with("lighting_dimming_") => {
            let reflectance: f64 = name["lighting_dimming_".len()..]
                .parse()
                .map_err(|_| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 37.0),
                    ("LIGHTING_MODEL_SIGNAL", reflectance),
                ],
            )
        }
        name if name.starts_with("lighting_shadow_darkness_") => {
            let (light_height, cloud_depth) = name["lighting_shadow_darkness_".len()..]
                .split_once('_')
                .and_then(|(z, depth)| Some((z.parse().ok()?, depth.parse().ok()?)))
                .ok_or_else(|| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 24.0),
                    ("LIGHTING_MODEL_LIGHT_HEIGHT", light_height),
                    ("LIGHTING_MODEL_CLOUD_DEPTH", cloud_depth),
                ],
            )
        }
        name if name.starts_with("lighting_receiver_beam_sweep_") => {
            let height_m = name["lighting_receiver_beam_sweep_".len()..]
                .parse()
                .map_err(|_| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 27.0),
                    ("LIGHTING_MODEL_SURFACE_HEIGHT_M", height_m),
                ],
            )
        }
        name if name.starts_with("lighting_land_relief_") => {
            let sun_degrees = name["lighting_land_relief_".len()..]
                .parse()
                .map_err(|_| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 30.0),
                    ("LIGHTING_MODEL_SUN_DEGREES", sun_degrees),
                ],
            )
        }
        name if name.starts_with("lighting_relief_") => {
            let (slope_degrees, sun_degrees) = name["lighting_relief_".len()..]
                .split_once('_')
                .and_then(|(slope, sun)| Some((slope.parse().ok()?, sun.parse().ok()?)))
                .ok_or_else(|| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 29.0),
                    ("LIGHTING_MODEL_SLOPE_DEGREES", slope_degrees),
                    ("LIGHTING_MODEL_SUN_DEGREES", sun_degrees),
                ],
            )
        }
        // lighting_water_glint_<Sun degrees>[_<graphics tier>], by default at
        // the high tier.
        name if name.starts_with("lighting_water_glint_") => {
            let suffix = &name["lighting_water_glint_".len()..];
            let (sun_degrees, quality) = suffix.split_once('_').unwrap_or((suffix, "high"));
            let unknown = || format!("unknown diagnostic: {name}");
            let sun_degrees: f64 = sun_degrees.parse().map_err(|_| unknown())?;
            let quality = GraphicsQuality::parse(quality).ok_or_else(unknown)?;
            let mut selection = diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 32.0),
                    ("LIGHTING_MODEL_SUN_DEGREES", sun_degrees),
                ],
            );
            selection.quality = Some(quality);
            selection
        }
        // lighting_water_resolved_slope_<graphics tier>.
        name if name.starts_with("lighting_water_resolved_slope_") => {
            let quality = GraphicsQuality::parse(&name["lighting_water_resolved_slope_".len()..])
                .ok_or_else(|| format!("unknown diagnostic: {name}"))?;
            let mut selection = diagnostic(
                value,
                "lighting_model_regressions",
                &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 35.0)],
            );
            selection.quality = Some(quality);
            selection
        }
        // water_visual_normals_<graphics tier>, whose tier sets the short-wave
        // tile layers.
        name if name.starts_with("water_visual_normals_") => {
            let quality = GraphicsQuality::parse(&name["water_visual_normals_".len()..])
                .ok_or_else(|| format!("unknown diagnostic: {name}"))?;
            let mut selection = diagnostic(value, "water_visual_normals", &[]);
            selection.quality = Some(quality);
            selection
        }
        // lighting_water_body_<Sun degrees>_<view degrees off the vertical>_<sediment
        // g/m³>.
        name if name.starts_with("lighting_water_body_") => {
            let unknown = || format!("unknown diagnostic: {name}");
            let parts: Vec<&str> = name["lighting_water_body_".len()..].split('_').collect();
            let [sun, view, sediment] = parts[..] else {
                return Err(unknown());
            };
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 38.0),
                    (
                        "LIGHTING_MODEL_SUN_DEGREES",
                        sun.parse().map_err(|_| unknown())?,
                    ),
                    (
                        "LIGHTING_MODEL_VIEW_DEGREES",
                        view.parse().map_err(|_| unknown())?,
                    ),
                    (
                        "LIGHTING_MODEL_SEDIMENT",
                        sediment.parse().map_err(|_| unknown())?,
                    ),
                ],
            )
        }
        "lighting_bed_lit_water_body" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 62.0)],
        ),
        "lighting_wet_ground_relief_waterline" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 63.0)],
        ),
        "lighting_surface_sunlight" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 39.0)],
        ),
        "lighting_wet_ground_waterline" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 40.0)],
        ),
        "lighting_wet_ground_albedo" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 41.0)],
        ),
        "lighting_clear_sky_sunlight" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 42.0)],
        ),
        "lighting_tidal_wetness" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 43.0)],
        ),
        "lighting_wave_run_up" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 44.0)],
        ),
        "lighting_weather_wetness_calibration" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 45.0)],
        ),
        "lighting_weather_wetness_cases" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 46.0)],
        ),
        "lighting_weather_wetness" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 47.0)],
        ),
        "lighting_seabed_mobility" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 48.0)],
        ),
        "lighting_seabed_sand_cover" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 49.0)],
        ),
        "lighting_kelp_placement" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 65.0)],
        ),
        "lighting_kelp_shadow_offset" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 66.0)],
        ),
        "lighting_ripple_phase_shift" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 67.0)],
        ),
        "lighting_annual_rain" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 68.0)],
        ),
        "lighting_wave_excursion" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 64.0)],
        ),
        "lighting_rock_cover" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 60.0)],
        ),
        "lighting_mean_sea" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 61.0)],
        ),
        "lighting_sand_ripples" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 57.0)],
        ),
        "lighting_sand_ripple_relief" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 58.0)],
        ),
        "lighting_sand_ripple_direction" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 59.0)],
        ),
        "lighting_stirred_sediment" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 50.0)],
        ),
        "lighting_stirred_shallows" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 51.0)],
        ),
        "lighting_sediment_optics" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 52.0)],
        ),
        "lighting_stirred_sediment_scene" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 53.0)],
        ),
        "lighting_wave_surface" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 54.0)],
        ),
        "lighting_background_swell" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 55.0)],
        ),
        "lighting_land_wind_share" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 69.0)],
        ),
        "lighting_view_direction" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 37.0)],
        ),
        "lighting_water_sky_through_sunset" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 34.0)],
        ),
        "lighting_clear_sky_colour_sweep" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 56.0)],
        ),
        "lighting_clear_sky_radiance_integral" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 33.0)],
        ),
        name if name.starts_with("lighting_receiver_deck_sweep_") => {
            let height_m = name["lighting_receiver_deck_sweep_".len()..]
                .parse()
                .map_err(|_| format!("unknown diagnostic: {name}"))?;
            diagnostic(
                value,
                "lighting_model_regressions",
                &[
                    ("LIGHTING_MODEL_REGRESSION_OUTPUT", 28.0),
                    ("LIGHTING_MODEL_SURFACE_HEIGHT_M", height_m),
                ],
            )
        }
        "lighting_landform_sun_grade_moon_coupling" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 1.0)],
        ),
        "lighting_landform_shadow_disc_radii" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 5.0)],
        ),
        "lighting_cloud_projection" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 6.0)],
        ),
        "lighting_cloud_shadow_receiver" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 7.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 600.0),
            ],
        ),
        "lighting_world_direction" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 8.0)],
        ),
        "lighting_cloud_projection_isotropy" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 9.0)],
        ),
        "lighting_landform_shadow_tangent_continuity" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 10.0)],
        ),
        "lighting_landform_shadow_penumbra_center" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 11.0)],
        ),
        "lighting_landform_shadow_partial_disc_ray" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 12.0)],
        ),
        "lighting_below_datum_cloud_projection" => diagnostic(
            value,
            "lighting_model_regressions",
            &[("LIGHTING_MODEL_REGRESSION_OUTPUT", 16.0)],
        ),
        "lighting_receiver_ambient_datum" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 2.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 0.0),
            ],
        ),
        "lighting_receiver_ambient_elevated" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 2.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 600.0),
            ],
        ),
        "lighting_receiver_ambient_share_elevated" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 3.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 600.0),
            ],
        ),
        "lighting_receiver_moon_clear_sky_share" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 25.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 0.0),
            ],
        ),
        "lighting_ambient_horizon_datum" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 4.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 0.0),
            ],
        ),
        "lighting_ambient_horizon_elevated" => diagnostic(
            value,
            "lighting_model_regressions",
            &[
                ("LIGHTING_MODEL_REGRESSION_OUTPUT", 4.0),
                ("LIGHTING_MODEL_SURFACE_HEIGHT_M", 600.0),
            ],
        ),
        "lighting_aerosol_optical_depth" => {
            diagnostic(value, "lighting_aerosol_optical_depth", &[])
        }
        "lighting_canopy_moon_scattering" => {
            diagnostic(value, "lighting_canopy_moon_scattering", &[])
        }
        "temperature_gradient" => diagnostic(value, "temperature_gradient", &[]),
        "surface_air_temperature" => diagnostic(value, "surface_air_temperature", &[]),
        "pressure_full_anomaly" => diagnostic(value, "pressure_anomaly", &[]),
        "wind_surface" => diagnostic(value, "wind_surface_motion", &[]),
        "wind_upper" => diagnostic(value, "wind_flow", &[("WIND_FLOW_OUTPUT", 0.0)]),
        "wind_resolved_surface" => diagnostic(value, "wind_flow", &[("WIND_FLOW_OUTPUT", 1.0)]),
        "wind_terrain_shelter" => diagnostic(value, "wind_terrain_shelter", &[]),
        "terrain_elevation" => diagnostic(
            value,
            "terrain_geometry",
            &[("TERRAIN_GEOMETRY_OUTPUT", 0.0)],
        ),
        "terrain_slope" => diagnostic(
            value,
            "terrain_geometry",
            &[("TERRAIN_GEOMETRY_OUTPUT", 1.0)],
        ),
        "terrain_broad_landform" => diagnostic(
            value,
            "terrain_geometry",
            &[("TERRAIN_GEOMETRY_OUTPUT", 2.0)],
        ),
        "material_vegetation" => diagnostic(value, "material_vegetation", &[]),
        "climate_spatial_snow" => {
            diagnostic(value, "climate_surface", &[("CLIMATE_SURFACE_OUTPUT", 0.0)])
        }
        "climate_composition" => {
            diagnostic(value, "climate_surface", &[("CLIMATE_SURFACE_OUTPUT", 1.0)])
        }
        "water_tide_height" => diagnostic(value, "water_tide_height", &[]),
        "water_ocean_current" => diagnostic(
            value,
            "water_ocean_forcing",
            &[("OCEAN_FORCING_OUTPUT", 0.0)],
        ),
        "water_significant_wave_height" => diagnostic(
            value,
            "water_ocean_forcing",
            &[("OCEAN_FORCING_OUTPUT", 1.0)],
        ),
        "water_wave_direction" => diagnostic(
            value,
            "water_ocean_forcing",
            &[("OCEAN_FORCING_OUTPUT", 2.0)],
        ),
        "water_visual_normals" => diagnostic(value, "water_visual_normals", &[]),
        "water_physical_wave_normals" => diagnostic(value, "water_physical_wave_normals", &[]),
        _ => return Err(format!("unknown diagnostic: {value}")),
    };
    Ok(selection)
}

fn print_help() {
    println!(
        "playground-capture [options]\n\n\
         Options:\n\
           --output PATH          image path; .json is reserved for the sidecar (default playground-capture.png)\n\
           --width N --height N   positive output dimensions, at most 16.8 megapixels (default 960x600)\n\
           --camera-x M --camera-y M  finite world-space camera centre\n\
           --world-width M --world-height M  longitude circumference and pole span (default 64000 each)\n\
           --view-height METRES   positive finite vertical world span (default 480)\n\
           --seed N|0xHEX         deterministic visual seed\n\
           --world-time SECONDS   nonnegative deterministic world time (default 37)\n\
           --also-at SECONDS      capture the view at this world time too, much faster than a\n\
                                  run of its own; repeat for more. PATH.png gets the number\n\
                                  of the repeat, as in PATH.1.png\n\
           --clip SECONDS         film SECONDS from --world-time on: --output receives raw 8-bit\n\
                                  RGBA frames at 30 a second and no sidecar, and the camera\n\
                                  sails along with the first --boat\n\
           --cloud-motion SECONDS  cloud transport an interactive view accumulates over the\n\
                                  SECONDS before --world-time at 1 s frames (default 0)\n\
           --diagnostic NAME      semantic diagnostic output (default scene, the lab composition;\n\
                                  scene_direct evaluates every field per pixel without grids;\n\
                                  scene_production renders the game's shaders and tuning\n\
                                  and rejects the lab's tuning and visibility options;\n\
                                  scene_production_all_branches also does the work the scene\n\
                                  and its bake normally skip;\n\
                                  scene_neutral shows every surface as a matte 50% grey)\n\
           --quality low|medium|high  graphics preset of scene compositions (default high)\n\
           --caustics off|soft|detailed  caustics in place of the preset's\n\
           --legacy-shadow-look   scene compositions fade cloud shadows from a light height of\n\
                                  0.22, cap landform shadows at 70%, and fix their reach\n\n\
           --light-contributions V,V,V,V  enable the four light contributions\n\
           --cloud-shadows 0|1    enable cloud shadows\n\
           --landform-lighting V,V,V,V  enable relief and shadows, finite high-light reach, padding\n\
           --land-material-colors V,V,V,V  grass, forest, intertidal, and beach color rows\n\
           --solid-material-colors V,V,V,V  rock, snow, land-ice, and sea-ice color rows\n\
           --water-material-colors V,V,V,V  water body, visible bottom, and surface reflection\n\
                                  rows, then padding\n\
           --landscape-visibility V,V,V,V  finite landscape mechanism visibility\n\
           --prior-view X,Y,HEIGHT  render an earlier frame's terrain cache fills first;\n\
                                  repeat for a pan or zoom sequence ending at the capture\n\
           --skip-prior-fills     count the prior views' cache fills as done without running\n\
                                  them, a test control that reads unwritten texels\n\
           --adaptation-seconds S  the eye, settled at the first prior view, adapts over S\n\
                                  seconds between successive views (default: settled at\n\
                                  the capture)\n\
           --fixed-adaptation     adapt the whole view to the clear-sky light at its centre in\n\
                                  the display's white, a test control that holds exposure while\n\
                                  switches change light and shows the light's colour unadapted\n\
           --touch-budget         bake the surface within touch devices' memory budget\n\
           --output-peak PEAK     tone-curve peak in diffuse whites, 4 for the game's HDR\n\
                                  output (default 1, SDR); the 8-bit image clips above 1\n\
           --camera-height M      the drone camera's positive height above mean sea level\n\
                                  (default the game's height); one at or below the highest\n\
                                  landform clips the land just below it\n\
           --terrain-elevations PATH  write the elevation each pixel's eye ray meets in the\n\
                                  scene's terrain depth, as little-endian f32 rows from the\n\
                                  top; grid scene compositions only\n\
           --bed-light PATH       write the Sun's light on the bed per unit of level water's,\n\
                                  then that light as the boats leave it, from the finest level\n\
                                  of the map over the view and a margin, as little-endian\n\
                                  half-precision pairs in rows from the top; grid scene\n\
                                  compositions only\n\
           --boat X,Y,HEADING     draw the game's boat at rest at X,Y metres, heading HEADING\n\
                                  degrees from world x; repeat for more boats; scene_production only\n\
           --boat-speed M_S       sail every boat at M_S metres per second along its heading, with\n\
                                  the wake of a straight course behind it (default 0)\n\
           --lightning X,Y,Z,I   override flashes with one camera-relative flash whose light leaves\n\
                                  a cloud base Z metres up, with luminous intensity I in\n\
                                  scene light at 1 m\n\
           --night-trial          draw as a page with the night trial does; with --bench too\n\
           --bright-trial         draw as a page with the bright trial does; with --bench too\n\
           --surf-trial           draw as a page with the surf trial does; with --bench too\n\
           --boat-hull-only       draw only the boat's hull\n\
           --boat-unhidden        draw the boat in front of every surface\n\
           --no-scud              leave the scud and the fog out of scene_production\n\n\
         The PNG gets a JSON sidecar containing world inputs, derived conditions,\n\
         and image metrics.\n\n\
         playground-capture --find 'CONDITIONS' [--seed N] [--camera-x M] [--camera-y M]\n\
                            [--view-height METRES] [--world-time SECONDS]\n\n\
         Prints the options of the nearest view, in place and later time, that meets every\n\
         condition, without drawing it. CONDITIONS are ranges such as 'wind=8..12 sun=30..'\n\
         or one of these names:\n\
{}\n\
         A range can ask for:\n\
{}\n\
         playground-capture --bench --output-dir DIR [--baseline DIR] [options]\n\n\
         Times the production terrain-cache, surface-bake, environment-field, occluder-field\n\
         and scene passes for each built-in scenario in\n\
         playground/src/bench-scenarios.json, once as shipped and once with\n\
         EVALUATE_ALL_BRANCHES forcing normally skipped work, a refill of the active terrain\n\
         cache level, and one frame budget of surface bakes every frame. Shipped frames from\n\
         empty caches until they settle are timed as the cold start. Then times shipped\n\
         frames along each camera path in playground/src/bench-sequences.json, keeping\n\
         every frame's pass durations.\n\n\
         Bench options:\n\
           --output-dir DIR       receives report.json, one PNG per scenario, and contact-sheet.png\n\
           --baseline DIR         earlier bench output to compare timings and images against;\n\
                                  writes a <scenario>-diff.png heat image per scenario\n\
           --width N --height N   render dimensions (default 1920x1080)\n\
           --warmup N             untimed frames per scenario, mode, and sequence, and at\n\
                                  least half a second of them before timed frames; N frames\n\
                                  also make one untimed sweep over every scenario first\n\
                                  (default 5)\n\
           --iterations N         timed frames per scenario and mode (default 20)\n\
           --frame-budget MS      sequence frames longer than this count as over budget\n\
                                  (default 16.7)\n\n\
         Timing uses GPU timestamp queries when the adapter supports them and\n\
         falls back to submit-to-completion wall-clock time.",
        NAMED_PLACES
            .map(|(name, conditions)| format!("  {name:<18}{conditions}\n"))
            .concat(),
        PLACE_QUANTITIES
            .each_ref()
            .map(|quantity| format!("  {:<18}{}\n", quantity.name, quantity.meaning))
            .concat(),
    );
}

fn split_tick_seconds(seconds: f64) -> (u64, f32) {
    let tick_position = seconds * TICKS_PER_SECOND as f64;
    let tick = tick_position.floor() as u64;
    (tick, (tick_position - tick as f64) as f32)
}

const MINIMUM_TIME_VALUES_PER_TICK: u64 = 256;
const MAXIMUM_PRECISE_TIME_SECONDS: f64 = ((1_u64 << (f64::MANTISSA_DIGITS - 1))
    / (TICKS_PER_SECOND * MINIMUM_TIME_VALUES_PER_TICK))
    .next_power_of_two() as f64;

fn validate_time_seconds(seconds: f64, option: &str) -> Result<(), String> {
    let tick_position = seconds * TICKS_PER_SECOND as f64;
    if seconds.is_finite()
        && (0.0..MAXIMUM_PRECISE_TIME_SECONDS).contains(&seconds)
        && tick_position < u64::MAX as f64
    {
        Ok(())
    } else {
        Err(format!(
            "{option} must be finite, nonnegative, and precise enough to select a 60 Hz simulation tick",
        ))
    }
}

fn validate_capture_output_path(path: &std::path::Path) -> Result<(), String> {
    if path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        Err("capture output must not use the reserved .json sidecar extension".to_owned())
    } else {
        Ok(())
    }
}

fn validate_capture_spatial_inputs(
    camera_x_m: f32,
    camera_y_m: f32,
    view_height_m: f32,
) -> Result<(), String> {
    if !camera_x_m.is_finite() || !camera_y_m.is_finite() {
        return Err("capture camera coordinates must be finite".to_owned());
    }
    if !view_height_m.is_finite() || view_height_m <= 0.0 {
        return Err("capture view height must be finite and positive".to_owned());
    }
    Ok(())
}

fn validate_capture_dimensions(
    width: u32,
    height: u32,
    maximum_texture_dimension: u32,
) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("capture dimensions must be positive".to_owned());
    }
    if width > maximum_texture_dimension || height > maximum_texture_dimension {
        return Err(format!(
            "capture dimensions exceed the device limit of {maximum_texture_dimension} pixels",
        ));
    }
    if u64::from(width) * u64::from(height) > MAXIMUM_CAPTURE_PIXELS {
        return Err("capture dimensions exceed the 16,777,216-pixel resource budget".to_owned());
    }
    let bytes_per_row = width
        .checked_mul(4)
        .ok_or_else(|| "capture row size exceeds supported arithmetic".to_owned())?;
    let padded_bytes_per_row = bytes_per_row
        .checked_add(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1)
        .map(|bytes| {
            bytes / wgpu::COPY_BYTES_PER_ROW_ALIGNMENT * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
        })
        .ok_or_else(|| "capture row size exceeds supported arithmetic".to_owned())?;
    u64::from(padded_bytes_per_row)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "capture buffer size exceeds supported arithmetic".to_owned())?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::{
        parse_diagnostic, parse_f32x4, parse_u32x4, split_tick_seconds,
        validate_capture_dimensions, validate_capture_output_path, validate_capture_spatial_inputs,
        validate_time_seconds,
    };

    #[test]
    fn diagnostics_select_semantic_shader_modules_and_overrides() {
        let current = parse_diagnostic("water_ocean_current").unwrap();
        assert_eq!(current.module, Some("water_ocean_forcing"));
        assert_eq!(current.constants, &[("OCEAN_FORCING_OUTPUT", 0.0)]);
        for diagnostic in [
            "lighting_cloud_transmittance",
            "cloud_deck_shadow",
            "wind_terrain_shelter",
            "terrain_slope",
            "material_vegetation",
            "water_ocean_current",
            "water_visual_normals",
            "water_significant_wave_height",
        ] {
            assert!(parse_diagnostic(diagnostic).is_ok(), "{diagnostic}");
        }
        assert!(parse_diagnostic("cloud_low_amount").is_err());
        assert!(parse_diagnostic("59").is_err());
    }

    #[test]
    fn capture_visibility_switches_are_binary() {
        assert_eq!(
            parse_u32x4("1,0,1,0", "--light-contributions").unwrap(),
            [1, 0, 1, 0]
        );
        assert!(parse_u32x4("2,0,0,0", "--light-contributions").is_err());
    }

    #[test]
    fn capture_clock_preserves_fractional_tick_progress() {
        let (tick, fraction) = split_tick_seconds(10.5 / 60.0);
        assert_eq!(tick, 10);
        assert!((fraction - 0.5).abs() < 1.0e-5);

        let (tick, fraction) = split_tick_seconds(365.0 * 86_400.0);
        assert_eq!(tick, 365 * 86_400 * 60);
        assert_eq!(fraction, 0.0);
    }

    #[test]
    fn capture_times_must_preserve_fixed_tick_precision() {
        assert!(validate_time_seconds(0.0, "--world-time").is_ok());
        assert!(validate_time_seconds(365.0 * 86_400.0, "--world-time").is_ok());
        assert!(validate_time_seconds((2.0_f64).powi(39) - 1.0, "--world-time").is_ok());
        assert!(validate_time_seconds((2.0_f64).powi(39), "--world-time").is_err());
        assert!(validate_time_seconds(1.0e16, "--world-time").is_err());
        assert!(validate_time_seconds(-1.0, "--world-time").is_err());
        assert!(validate_time_seconds(f64::NAN, "--world-time").is_err());
        assert!(validate_time_seconds(f64::INFINITY, "--world-time").is_err());
        assert!(validate_time_seconds(f64::MAX, "--world-time").is_err());
    }

    #[test]
    fn capture_dimensions_must_fit_the_device_and_readback_arithmetic() {
        assert!(validate_capture_dimensions(4_096, 4_096, 8_192).is_ok());
        assert!(validate_capture_dimensions(4_097, 4_096, 8_192).is_err());
        assert!(validate_capture_dimensions(8_192, 8_192, 8_192).is_err());
        assert!(validate_capture_dimensions(8_193, 1, 8_192).is_err());
        assert!(validate_capture_dimensions(u32::MAX, u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn capture_spatial_and_tuning_inputs_must_be_finite() {
        assert!(validate_capture_spatial_inputs(0.0, 0.0, 1.0).is_ok());
        assert!(validate_capture_spatial_inputs(f32::NAN, 0.0, 1.0).is_err());
        assert!(validate_capture_spatial_inputs(0.0, f32::INFINITY, 1.0).is_err());
        assert!(validate_capture_spatial_inputs(0.0, 0.0, 0.0).is_err());
        assert!(validate_capture_spatial_inputs(0.0, 0.0, f32::INFINITY).is_err());
        assert!(parse_f32x4("1,NaN,3,4", "--landform-lighting").is_err());
    }

    #[test]
    fn capture_output_must_not_collide_with_its_json_sidecar() {
        assert!(validate_capture_output_path(std::path::Path::new("capture.png")).is_ok());
        assert!(validate_capture_output_path(std::path::Path::new("capture.json")).is_err());
        assert!(validate_capture_output_path(std::path::Path::new("capture.JSON")).is_err());
    }
}

async fn hardware_device(
    optional_features: wgpu::Features,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            ..Default::default()
        })
        .await
        .map_err(|error| format!("no headless Vulkan adapter available: {error}"))?;
    let adapter_info = adapter.get_info();
    if !capture_adapter_is_hardware(adapter_info.device_type) {
        return Err(format!(
            "hardware Vulkan GPU required; refusing adapter {} ({:?})",
            adapter_info.name, adapter_info.device_type
        ));
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("Playground capture device"),
            required_features: SUBMISSION_END_FEATURES | adapter.features() & optional_features,
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        })
        .await
        .map_err(|error| format!("failed to create capture device: {error}"))?;
    Ok((adapter, device, queue))
}

async fn render(options: &Options) -> Result<(), String> {
    let (_, device, queue) = hardware_device(wgpu::Features::empty()).await?;
    validate_capture_dimensions(
        options.width,
        options.height,
        device.limits().max_texture_dimension_2d,
    )?;
    let grid_scene = options.diagnostic.module.is_none() && options.diagnostic.id != "scene_direct";
    if !grid_scene && !options.prior_views.is_empty() {
        return Err("--prior-view applies only to the scene composition".to_owned());
    }
    if options.adaptation_seconds.is_some() && options.prior_views.is_empty() {
        return Err("--adaptation-seconds requires --prior-view".to_owned());
    }
    if !grid_scene && options.terrain_elevations.is_some() {
        return Err("--terrain-elevations applies only to grid scene compositions".to_owned());
    }
    if !grid_scene && options.bed_light.is_some() {
        return Err("--bed-light applies only to grid scene compositions".to_owned());
    }
    let production = renders_production(&options.diagnostic);
    if !production && options.boat.is_some() {
        return Err("--boat applies only to scene_production".to_owned());
    }
    if options.boat.is_none()
        && (options.boat_hull_only || options.boat_unhidden || options.boat_speed_m_s != 0.0)
    {
        return Err("--boat-hull-only, --boat-unhidden and --boat-speed need --boat".to_owned());
    }
    let whole_view_vision = options.diagnostic.module.is_none()
        && options.diagnostic.id != "scene_neutral"
        && !visibility_inspection(options);
    let mut constants = if production {
        options.diagnostic.constants.clone()
    } else if options.diagnostic.module.is_none() {
        [
            options.diagnostic.constants.as_slice(),
            &[(
                "LEGACY_SHADOW_LOOK",
                f64::from(u8::from(options.legacy_shadow_look)),
            )],
        ]
        .concat()
    } else if options.detail == GraphicsQuality::High.detail() && !options.legacy_shadow_look {
        options.diagnostic.constants.clone()
    } else {
        return Err(
            "graphics detail and --legacy-shadow-look apply only to scene compositions".to_owned(),
        );
    };
    if whole_view_vision {
        constants.push(("VISION_INTERMEDIATE", 1.0));
    }
    let shader_source = options.diagnostic.module.map_or_else(
        || {
            if production {
                browser::production_scene_shader_source()
            } else if grid_scene {
                browser::playground_scene_shader_source()
            } else {
                browser::playground_direct_scene_shader_source()
            }
        },
        |name| browser::playground_diagnostic_shader_source(name).unwrap(),
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Scene shader"),
        source: wgpu::ShaderSource::Wgsl(browser::surf_trial_shader(browser::night_trial_shader(
            shader_source,
        ))),
    });
    let scene_layout = uniform_layout(&device, "scene uniforms layout");
    let playground_layout = uniform_layout(&device, "playground uniforms layout");
    let fields = grid_scene.then(|| {
        if production {
            return CaptureFields::new(
                &device,
                &scene_layout,
                &playground_layout,
                browser::occluder_field_shader_source(),
                &[],
                browser::landform_horizon_shader_source(),
                &[],
                browser::baked_surface_shader_source(),
                &options.diagnostic.constants,
                baked_surface_sizes((options.width, options.height), options.bake_memory_bytes),
                &[],
            );
        }
        CaptureFields::new(
            &device,
            &scene_layout,
            &playground_layout,
            browser::playground_occluder_field_shader_source(),
            &[],
            browser::playground_landform_horizon_shader_source(),
            &[
                options.diagnostic.constants.as_slice(),
                &[(
                    "LEGACY_SHADOW_LOOK",
                    f64::from(u8::from(options.legacy_shadow_look)),
                )],
            ]
            .concat(),
            browser::playground_baked_surface_shader_source(),
            &[],
            baked_surface_sizes((options.width, options.height), options.bake_memory_bytes),
            &[],
        )
    });
    let scene_composition = options.diagnostic.module.is_none();
    let uniform_entry = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    // Compositions without field grids read the scene uniforms, the terrain
    // depth, the open water, and the adapting field when they adapt.
    let mut fieldless_entries = vec![
        uniform_entry,
        TerrainDepth::SCENE_LAYOUT_ENTRY,
        browser::OPEN_WATER_LAYOUT_ENTRY,
    ];
    if scene_composition {
        fieldless_entries.push(ADAPTING_FIELD_LAYOUT_ENTRY);
    }
    fieldless_entries.extend(browser::BoatShadowMaps::SCENE_LAYOUT_ENTRIES);
    fieldless_entries.extend(WaveTiles::SCENE_LAYOUT_ENTRIES);
    let fieldless_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("scene uniforms and terrain depth layout"),
        entries: &fieldless_entries,
    });
    let wave_tiles = WaveTiles::new(&device, &scene_layout);
    let bind_group_layouts = [
        Some(match &fields {
            Some(fields) => &fields.scene_layout,
            None => &fieldless_layout,
        }),
        Some(&playground_layout),
    ];
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("playground capture pipeline layout"),
        bind_group_layouts: &bind_group_layouts,
        immediate_size: 0,
    });
    let quad = [Some(wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3, 2 => Float32],
    })];
    let scene_pipeline = |strips: bool, entry_point: &str, targets: &[_]| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("playground capture pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(if strips { "vertex_scene" } else { "vertex" }),
                buffers: if strips { &[] } else { &quad },
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry_point),
                targets,
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
            }),
            primitive: wgpu::PrimitiveState {
                topology: if strips {
                    wgpu::PrimitiveTopology::TriangleStrip
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                },
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let fragment_entry = options.diagnostic.module.map_or_else(
        || {
            if production {
                if whole_view_vision {
                    "fragment_vision"
                } else {
                    "fragment"
                }
            } else if options.diagnostic.id == "scene_neutral" {
                "fragment_playground_neutral_scene"
            } else {
                if whole_view_vision {
                    "fragment_playground_vision"
                } else {
                    "fragment_playground_scene"
                }
            }
            .to_owned()
        },
        |name| format!("fragment_{name}"),
    );
    let scene_color = if whole_view_vision {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::Rgba8UnormSrgb
    };
    let pipeline = scene_pipeline(
        production,
        &fragment_entry,
        &[
            Some(scene_color.into()),
            scene_composition.then(|| SURFACE_HEIGHT_FORMAT.into()),
            scene_composition.then(|| browser::VISION_LUMINANCE_FORMAT.into()),
        ],
    );
    let adaptation = scene_composition.then(|| CaptureAdaptation {
        illumination_pipeline: scene_pipeline(
            false,
            if production {
                "fragment_illumination"
            } else {
                "fragment_playground_illumination"
            },
            &AdaptingField::illumination_targets(),
        ),
        field: AdaptingField::new(&device, &scene_layout, scene_color),
    });
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fullscreen terrain vertices"),
        contents: bytemuck::cast_slice(&fullscreen_vertices()),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let playground_uniforms = PlaygroundUniforms {
        landform_lighting: options.landform_lighting,
        cloud_shadows: [options.cloud_shadows, 0.0, 0.0, 0.0],
        layer_visibility: [1.0; 4],
        landscape_visibility: options.landscape_visibility,
        light_contribution_visibility: options.light_contribution_visibility,
        land_material_color_visibility: options.land_material_color_visibility,
        solid_material_color_visibility: options.solid_material_color_visibility,
        water_material_color_visibility: options.water_material_color_visibility,
        environment_features: [1.0; 4],
        material_features: [1.0; 4],
        effect_features: [1.0; 4],
        occluder_field_inspection: [
            u32::from(options.diagnostic.id.starts_with("scene_occluder_coverage")) * 2,
            options.width,
            options.height,
            0,
        ],
    };
    let playground_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("playground uniforms"),
        contents: bytemuck::bytes_of(&playground_uniforms),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let playground_bind_group = bind_group(
        &device,
        &playground_layout,
        &playground_buffer,
        "playground uniforms bind group",
    );

    let path = &options.output;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    }
    let terrain_depth = if grid_scene {
        TerrainDepth::new(&device, (options.width, options.height))
    } else {
        TerrainDepth::direct(&device, (options.width, options.height))
    };
    let bed_light = fields.as_ref().map(|fields| {
        BedLightMap::new(
            &device,
            &fields.bed_light,
            (options.width, options.height),
            options.detail.caustics,
        )
    });
    let render = |options: &Options, kept: &mut Kept| {
        render_world(
            &device,
            &queue,
            &pipeline,
            &scene_layout,
            &fieldless_layout,
            &playground_bind_group,
            &vertex_buffer,
            fields.as_ref(),
            &terrain_depth,
            bed_light.as_ref(),
            &wave_tiles,
            adaptation.as_ref(),
            options,
            kept,
        )
    };
    if let Some(seconds) = options.clip_seconds {
        let mut clip = fs::File::create(path)
            .map_err(|error| format!("failed to create {}: {error}", path.display()))?;
        let mut kept = Kept::new(options);
        for frame in 0..(seconds * CLIP_FRAMES_PER_SECOND) as u32 {
            let elapsed_seconds = f64::from(frame) / CLIP_FRAMES_PER_SECOND;
            let (rgba, _) = render(&sailed_on(options, elapsed_seconds), &mut kept)?;
            clip.write_all(&rgba)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        }
        return Ok(());
    }
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let later = options.also_at_seconds.iter().zip(1..);
    let captures = std::iter::once((options.world_time_seconds, path.clone())).chain(later.map(
        |(&seconds, number)| {
            (
                seconds,
                path.with_extension(format!("{number}.{extension}")),
            )
        },
    ));
    for (world_time_seconds, path) in captures {
        let options = Options {
            world_time_seconds,
            ..options.clone()
        };
        let (rgba, adapting_field) = render(&options, &mut Kept::new(&options))
            .map_err(|error| format!("at {world_time_seconds} s: {error}"))?;
        if let (Some(path), Some(bed_light)) = (&options.bed_light, &bed_light) {
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bed light readback encoder"),
            });
            fs::write(
                path,
                read_texture(&device, &queue, encoder, bed_light.texture())?,
            )
            .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        }
        if let Some(path) = &options.terrain_elevations {
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("terrain depth readback encoder"),
            });
            let camera = capture_camera(&options)?;
            let elevations: Vec<u8> =
                read_texture(&device, &queue, encoder, terrain_depth.texture())?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|depth| {
                        camera
                            .elevation_at_terrain_depth_m(f32::from_le_bytes(*depth))
                            .to_le_bytes()
                    })
                    .collect();
            fs::write(path, elevations)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        }
        write_png(&path, options.width, options.height, &rgba)?;
        let report = capture_report(&options, &path, &rgba, adapting_field)?;
        let report_json = serde_json::to_string_pretty(&report)
            .map_err(|error| format!("failed to serialize report: {error}"))?;
        let sidecar_path = path.with_extension("json");
        fs::write(&sidecar_path, &report_json)
            .map_err(|error| format!("failed to write {}: {error}", sidecar_path.display()))?;
        println!("{}", serde_json::to_string(&report).unwrap());
    }
    Ok(())
}

fn capture_adapter_is_hardware(device_type: wgpu::DeviceType) -> bool {
    matches!(
        device_type,
        wgpu::DeviceType::IntegratedGpu
            | wgpu::DeviceType::DiscreteGpu
            | wgpu::DeviceType::VirtualGpu
    )
}

fn uniform_layout(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

/// Works out all the surf of a view, if the trial is on.
fn prepare_surf_trial(options: &Options, geometry: WorldGeometry, (width, height): (u32, u32)) {
    if browser::surf_trial_on() {
        browser::prepare_surf_trial(
            geometry,
            options.seed,
            options.world_time_seconds,
            Vector::new(options.camera_x_m, options.camera_y_m),
            [
                browser::view_width_m(width as f32 / height as f32, options.view_height_m),
                options.view_height_m,
            ],
            || true,
        );
    }
}

/// The open water about the capture's view, as the shaders read it.
fn capture_open_water(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    options: &Options,
) -> Result<wgpu::TextureView, String> {
    let mut open_water = browser::OpenWaterTexture::new(device);
    open_water.show(queue, capture_open_water_grid(options)?);
    Ok(open_water.view)
}

fn capture_open_water_grid(options: &Options) -> Result<game::OpenWaterGrid, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let view_size_m = [
        view_width_m(
            options.width as f32 / options.height as f32,
            options.view_height_m,
        ),
        options.view_height_m,
    ];
    // The diagnostics read points up to 1.8 km from the camera, whatever the view.
    let least_size_m = if options.diagnostic.module.is_some() {
        1_700.0
    } else {
        0.0
    };
    Ok(browser::open_water_grid(
        world_geometry,
        options.seed,
        camera_m,
        view_size_m.map(|size_m| size_m.max(least_size_m)),
    ))
}

/// What the frames of one view hand on to the next.
struct Kept {
    terrain_cache: TerrainCache,
    baked_surface: BakedSurface,
    sprites: Option<BoatSprites>,
    clouds: Option<browser::CloudLayerPass>,
}

impl Kept {
    fn new(options: &Options) -> Self {
        Self {
            terrain_cache: TerrainCache::default(),
            baked_surface: BakedSurface::new(baked_surface_sizes(
                (options.width, options.height),
                options.bake_memory_bytes,
            )),
            sprites: None,
            clouds: None,
        }
    }
}

/// The view `seconds` later: its boats have sailed on, the camera with the
/// first of them, and its clouds have drifted.
fn sailed_on(options: &Options, seconds: f64) -> Options {
    let mut later = options.clone();
    later.world_time_seconds += seconds;
    later.cloud_motion_seconds += seconds;
    for (index, [x_m, y_m, heading_degrees]) in later
        .boat
        .iter_mut()
        .chain(&mut later.extra_boats)
        .enumerate()
    {
        let sailed_m = options.boat_speed_m_s
            * seconds as f32
            * Vector::from_angle(heading_degrees.to_radians());
        *x_m += sailed_m.x;
        *y_m += sailed_m.y;
        if index == 0 {
            later.camera_x_m += sailed_m.x;
            later.camera_y_m += sailed_m.y;
        }
    }
    later
}

#[allow(clippy::too_many_arguments)]
fn render_world(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::RenderPipeline,
    scene_layout: &wgpu::BindGroupLayout,
    fieldless_layout: &wgpu::BindGroupLayout,
    playground_bind_group: &wgpu::BindGroup,
    vertex_buffer: &wgpu::Buffer,
    fields: Option<&CaptureFields>,
    terrain_depth: &TerrainDepth,
    bed_light: Option<&BedLightMap>,
    wave_tiles: &WaveTiles,
    adaptation: Option<&CaptureAdaptation>,
    options: &Options,
    kept: &mut Kept,
) -> Result<(Vec<u8>, Option<AdaptingFieldTexels>), String> {
    let open_water = capture_open_water(device, queue, options)?;
    let field_bindings =
        |fields: &CaptureFields, buffer: &wgpu::Buffer, open_water: &wgpu::TextureView| {
            fields.bindings(
                device,
                buffer,
                open_water,
                &adaptation
                    .expect("grid scenes adapt to their illumination")
                    .field,
                terrain_depth,
                bed_light.expect("grid scenes light their beds"),
                None,
                wave_tiles,
            )
        };
    let scene_bind_group = |terrain_cache_frame: &TerrainCacheFrame,
                            baked_surface_frame: &BakedSurfaceFrame,
                            options: &Options,
                            adaptation_seconds: f32| {
        let mut uniforms = scene_uniforms(options, terrain_cache_frame, baked_surface_frame)?;
        uniforms.exposure_and_output[0] = adaptation_seconds;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = bind_group(device, scene_layout, &buffer, "scene uniforms bind group");
        Ok::<_, String>((buffer, bind_group))
    };
    let draw_scene =
        |pass: &mut wgpu::RenderPass<'_>, scene: &wgpu::BindGroup, grids: &FieldGrids, picture| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, scene, &[]);
            pass.set_bind_group(1, playground_bind_group, &[]);
            if renders_production(&options.diagnostic) {
                let [vertices, rows] = grids.scene_strips(picture);
                pass.draw(vertices, rows);
            } else {
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.draw(
                    0..6,
                    match picture {
                        ScenePicture::View => 0..1,
                        ScenePicture::AdaptingField => AdaptingField::PICTURE_INSTANCE,
                    },
                );
            }
        };
    let encode_adaptation = |encoder: &mut wgpu::CommandEncoder,
                             adaptation: &CaptureAdaptation,
                             uniforms: &wgpu::BindGroup,
                             scene: &wgpu::BindGroup,
                             grids: &FieldGrids| {
        adaptation.field.encode(
            encoder,
            uniforms,
            None,
            |pass| {
                pass.set_pipeline(&adaptation.illumination_pipeline);
                pass.set_bind_group(0, scene, &[]);
                pass.set_bind_group(1, playground_bind_group, &[]);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.draw(0..6, 0..1);
            },
            |pass| draw_scene(pass, scene, grids, ScenePicture::AdaptingField),
        );
    };
    // Earlier views run one frame each, adapting the eye when asked; the
    // requested view then runs until its surface is baked.
    let views = options
        .prior_views
        .iter()
        .enumerate()
        .map(|(index, &[camera_x_m, camera_y_m, view_height_m])| {
            let adaptation_seconds = options.adaptation_seconds.map(|seconds| {
                if index == 0 {
                    SETTLED_ADAPTATION_SECONDS
                } else {
                    seconds
                }
            });
            (
                Options {
                    camera_x_m,
                    camera_y_m,
                    view_height_m,
                    ..options.clone()
                },
                true,
                adaptation_seconds,
            )
        })
        .chain(std::iter::repeat_with(|| (options.clone(), false, None)));
    let mut frames = None;
    for (view, prior, adaptation_seconds) in views {
        let terrain_cache_frame = capture_terrain_cache_frame(&view, &mut kept.terrain_cache)?;
        kept.terrain_cache.commit();
        let baked_surface_frame = capture_baked_surface_frame(
            &view,
            visual_pixel_footprint_m(view.view_height_m, view.height),
            &mut kept.baked_surface,
            false,
        )?;
        kept.baked_surface.commit();
        if !prior && (fields.is_none() || !baked_surface_frame.has_fills()) {
            frames = Some((terrain_cache_frame, baked_surface_frame));
            break;
        }
        let Some(fields) = fields.filter(|_| !(prior && options.skip_prior_fills)) else {
            continue;
        };
        let (buffer, bind_group) = scene_bind_group(
            &terrain_cache_frame,
            &baked_surface_frame,
            &view,
            adaptation_seconds.unwrap_or(SETTLED_ADAPTATION_SECONDS),
        )?;
        let bindings = field_bindings(fields, &buffer, &capture_open_water(device, queue, &view)?);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("baking frame encoder"),
        });
        fields.encode_terrain_cache(queue, &mut encoder, &bind_group, &terrain_cache_frame, None);
        fields.encode_baked_surface(
            queue,
            &mut encoder,
            &bindings,
            playground_bind_group,
            &baked_surface_frame,
            None,
        );
        if let (Some(adaptation), Some(_)) = (adaptation, adaptation_seconds) {
            let grids = capture_field_grids(&view)?;
            let wave_tile_uniforms = capture_wave_tile_uniforms(&view)?;
            wave_tiles.write(queue, &wave_tile_uniforms);
            fields.encode(
                &mut encoder,
                &bind_group,
                &bindings,
                playground_bind_group,
                None,
                &grids,
                (wave_tiles, &wave_tile_uniforms),
                None,
            );
            terrain_depth.encode(&mut encoder, &bindings.terrain_depth_input, &grids, None);
            fields.bed_light.encode(
                &mut encoder,
                bed_light.expect("grid scenes light their beds"),
                &bindings.bed_light_input,
                false,
            );
            encode_adaptation(
                &mut encoder,
                adaptation,
                &bind_group,
                &bindings.scene,
                &grids,
            );
        }
        submit_to_end(device, queue, encoder)?;
    }
    let (terrain_cache_frame, baked_surface_frame) = frames.unwrap();
    let (scene_buffer, scene_bind_group) = scene_bind_group(
        &terrain_cache_frame,
        &baked_surface_frame,
        options,
        options
            .adaptation_seconds
            .unwrap_or(SETTLED_ADAPTATION_SECONDS),
    )?;
    let whole_view_vision = options.diagnostic.module.is_none()
        && options.diagnostic.id != "scene_neutral"
        && !visibility_inspection(options);
    let vision_pass = whole_view_vision
        .then(|| browser::VisionPass::new(device, wgpu::TextureFormat::Rgba8Unorm));
    let vision = vision_pass.as_ref().map(|pass| {
        pass.targets(
            device,
            (options.width, options.height),
            (options.width, options.height),
        )
    });
    let sprites_drawn = options.boat.is_some() || browser::surf_trial_on();
    let mut boat = if let Some(fields) = fields.filter(|_| sprites_drawn) {
        let geometry = WorldGeometry::new(
            f64::from(options.world_width_m),
            f64::from(options.world_height_m),
        )
        .map_err(|e| e.to_string())?;
        let transparent = transparent_png();
        let mut images = browser::BOAT_IMAGES;
        if options.boat_hull_only {
            images[1..].fill(&transparent);
        }
        let sprites = match &mut kept.sprites {
            Some(sprites) => sprites,
            none => none.insert(BoatSprites::with_images(
                device,
                queue,
                &fields.scene_layout,
                if whole_view_vision {
                    wgpu::TextureFormat::Rgba16Float
                } else {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                },
                images,
                false,
            )?),
        };
        let pairs: Vec<_> = options
            .boat
            .iter()
            .chain(&options.extra_boats)
            .map(|&[x, y, heading]| capture_boat_scene(options, geometry, x, y, heading))
            .collect();
        let (scenes, cloth): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
        Some((sprites, geometry, scenes, cloth))
    } else {
        None
    };
    let texture = capture_texture(device, options.width, options.height);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("playground capture encoder"),
    });
    if let Some((sprites, geometry, scene, cloth)) = boat.as_mut() {
        prepare_surf_trial(options, *geometry, (options.width, options.height));
        sprites.prepare_shadows(
            device,
            queue,
            &mut encoder,
            scene,
            cloth,
            *geometry,
            options.seed,
            Vector::new(options.camera_x_m, options.camera_y_m),
            (options.width, options.height),
            options.view_height_m,
            capture_camera(options)?.height_m,
            visual_pixel_footprint_m(options.view_height_m, options.height),
            options.world_time_seconds,
            !options.boat_hull_only,
        );
    }
    let empty_shadows = browser::BoatShadowMaps::new(device);
    let wave_tile_uniforms = capture_wave_tile_uniforms(options)?;
    wave_tiles.write(queue, &wave_tile_uniforms);
    let fragment_scene_bind_group = match fields {
        Some(fields) => {
            let bed_light = bed_light.expect("grid scenes light their beds");
            let bindings = fields.bindings(
                device,
                &scene_buffer,
                &open_water,
                &adaptation.unwrap().field,
                terrain_depth,
                bed_light,
                boat.as_ref().map(|b| &b.0.shadows),
                wave_tiles,
            );
            fields.encode_terrain_cache(
                queue,
                &mut encoder,
                &scene_bind_group,
                &terrain_cache_frame,
                None,
            );
            let grids = capture_field_grids(options)?;
            // The other views show the playground's shaders, and the playground draws no
            // clouds below the camera.
            if renders_production(&options.diagnostic) && !options.no_scud {
                kept.clouds
                    .get_or_insert_with(|| {
                        browser::CloudLayerPass::new(
                            device,
                            scene_layout,
                            &fields.scene_layout,
                            false,
                        )
                    })
                    .prepare(
                        queue,
                        &mut encoder,
                        &scene_bind_group,
                        WorldGeometry::new(
                            f64::from(options.world_width_m),
                            f64::from(options.world_height_m),
                        )
                        .map_err(|error| error.to_string())?,
                        options.seed,
                        [options.camera_x_m, options.camera_y_m],
                        [
                            browser::view_width_m(
                                options.width as f32 / options.height as f32,
                                options.view_height_m,
                            ),
                            options.view_height_m,
                        ],
                        options.world_time_seconds,
                    );
            }
            fields.encode(
                &mut encoder,
                &scene_bind_group,
                &bindings,
                playground_bind_group,
                kept.clouds.as_ref().map(|clouds| clouds.shadows()),
                &grids,
                (wave_tiles, &wave_tile_uniforms),
                None,
            );
            terrain_depth.encode(&mut encoder, &bindings.terrain_depth_input, &grids, None);
            fields.bed_light.encode(
                &mut encoder,
                bed_light,
                &bindings.bed_light_input,
                boat.as_ref().is_some_and(|b| b.0.shadows.coverage_used()),
            );
            bindings.scene
        }
        None => {
            let input = terrain_depth.input_bind_group(device, &scene_buffer, None);
            terrain_depth.encode(&mut encoder, &input, &capture_field_grids(options)?, None);
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("capture wave tile pass"),
                    timestamp_writes: None,
                });
                wave_tiles.dispatch(&mut pass, &scene_bind_group, &wave_tile_uniforms);
            }
            wave_tiles.copy(&mut encoder, &wave_tile_uniforms);
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&terrain_depth.view),
                },
                browser::open_water_entry(&open_water),
            ];
            entries.extend(empty_shadows.scene_entries());
            entries.extend(wave_tiles.scene_entries());
            if let Some(adaptation) = adaptation {
                entries.push(wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&adaptation.field.view),
                });
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene uniforms and terrain depth"),
                layout: fieldless_layout,
                entries: &entries,
            })
        }
    };
    if let Some(adaptation) = adaptation {
        encode_adaptation(
            &mut encoder,
            adaptation,
            &scene_bind_group,
            &fragment_scene_bind_group,
            &capture_field_grids(options)?,
        );
    }
    match adaptation {
        Some(adaptation) if options.fixed_adaptation => {
            let world = WorldGeometry::new(
                f64::from(options.world_width_m),
                f64::from(options.world_height_m),
            )
            .map_err(|error| error.to_string())?;
            let center = world_celestial_conditions(
                world,
                options.world_time_seconds,
                [options.camera_x_m, options.camera_y_m].into(),
            );
            adaptation.field.encode_uniform(
                &mut encoder,
                celestial_lighting(center).ambient_intensity,
                [1.0; 3],
            );
        }
        _ => {}
    }
    let adapting_field_readback = adaptation.map(|adaptation| {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("adapting field readback"),
            size: u64::from(ADAPTING_FIELD_ROW_BYTES * ADAPTING_FIELD_TEXELS),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            adaptation.field.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ADAPTING_FIELD_ROW_BYTES),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: 3 * ADAPTING_FIELD_TEXELS,
                height: ADAPTING_FIELD_TEXELS,
                depth_or_array_layers: 1,
            },
        );
        buffer
    });
    let view = vision.as_ref().map_or_else(
        || texture.create_view(&wgpu::TextureViewDescriptor::default()),
        |vision| {
            vision.color.create_view(&wgpu::TextureViewDescriptor {
                mip_level_count: Some(1),
                ..Default::default()
            })
        },
    );
    let surface_height = surface_height_texture(device, (options.width, options.height))
        .create_view(&Default::default());
    // Without the eye's whole-view pass, the scene's luminance goes unread.
    let luminance = vision.as_ref().map_or_else(
        || {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("unread scene luminance"),
                    size: texture.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: browser::VISION_LUMINANCE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        },
        |vision| vision.luminance_view.clone(),
    );
    submit_to_end(device, queue, encoder)?;
    let grids = capture_field_grids(options)?;
    // An even number of rows keeps the 2x2 pixel blocks that derivatives span whole.
    let strip_rows = STRIP_PIXELS / options.width / 2 * 2;
    for top in (0..options.height).step_by(strip_rows as usize) {
        let load = |clear| {
            if top == 0 {
                wgpu::LoadOp::Clear(clear)
            } else {
                wgpu::LoadOp::Load
            }
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("scene strip encoder"),
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("playground capture pass"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                adaptation.map(|_| wgpu::RenderPassColorAttachment {
                    view: &surface_height,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load(SURFACE_HEIGHT_CLEAR),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                adaptation.map(|_| wgpu::RenderPassColorAttachment {
                    view: &luminance,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_scissor_rect(0, top, options.width, strip_rows.min(options.height - top));
        draw_scene(
            &mut pass,
            &fragment_scene_bind_group,
            &grids,
            ScenePicture::View,
        );
        drop(pass);
        submit_to_end(device, queue, encoder)?;
    }
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("playground capture finish encoder"),
    });
    if let (Some((sprites, world_geometry, scene, cloth)), Some(_)) = (boat.as_mut(), adaptation) {
        let unhidden = options.boat_unhidden.then(|| {
            let view = surface_height_texture(device, (options.width, options.height))
                .create_view(&Default::default());
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("unhiding surface height"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(SURFACE_HEIGHT_CLEAR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            view
        });
        sprites.encode(
            device,
            queue,
            &mut encoder,
            vision.is_none().then_some(&view),
            (options.width, options.height),
            &fragment_scene_bind_group,
            unhidden.as_ref().unwrap_or(&surface_height),
            scene,
            cloth,
            *world_geometry,
            options.seed,
            Vector::new(options.camera_x_m, options.camera_y_m),
            options.view_height_m,
            capture_camera(options)?.height_m,
            visual_pixel_footprint_m(options.view_height_m, options.height),
            options.world_time_seconds,
        );
    }
    if let (Some(clouds), Some(_)) = (&mut kept.clouds, &vision) {
        clouds.encode(
            device,
            &mut encoder,
            &fragment_scene_bind_group,
            &surface_height,
        );
    }
    if let (Some(pass), Some(targets)) = (&vision_pass, &vision) {
        let state = pass.state_bind_group(device, &scene_buffer, &adaptation.unwrap().field.view);
        pass.encode(
            &mut encoder,
            &state,
            targets,
            boat.as_ref().and_then(|(sprites, ..)| sprites.picture()),
            kept.clouds.as_ref().and_then(|clouds| clouds.picture()),
            &vision_output_view(&texture),
            !visibility_inspection(options),
            None,
        );
    }
    let rgba = read_texture(device, queue, encoder, &texture)?;
    let adapting_field = adapting_field_readback
        .map(|buffer| {
            Ok::<_, String>(
                read_buffer(device, &buffer)?
                    .as_chunks::<{ ADAPTING_FIELD_ROW_BYTES as usize }>()
                    .0
                    .iter()
                    .flat_map(|row| row.as_chunks::<16>().0)
                    .map(|texel| {
                        let channels = texel.as_chunks::<4>().0;
                        std::array::from_fn(|channel| f32::from_le_bytes(channels[channel]))
                    })
                    .collect(),
            )
        })
        .transpose()?;
    Ok((rgba, adapting_field))
}

/// What a scene composition adapts with: its illumination pipeline and the
/// field.
struct CaptureAdaptation {
    illumination_pipeline: wgpu::RenderPipeline,
    field: AdaptingField,
}

const ADAPTING_FIELD_ROW_BYTES: u32 = 1536;

/// The adapting field's texels, row by row from the top: in each row's first
/// third the view's reflectance, then the light's colour at unit luminance; in
/// its second the eye's state, and in its last the veil of the air.
type AdaptingFieldTexels = Vec<[f32; 4]>;

/// Low-wind then upper-wind cloud offsets that a view held at the camera since
/// `cloud_motion_seconds` before the capture has integrated from view-centre wind.
fn view_cloud_motion_m(options: &Options) -> [f32; 4] {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .expect("parsed options hold a valid world geometry");
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let mut offsets_m = [0.0_f64; 4];
    let mut elapsed_seconds = 0.0;
    while elapsed_seconds < options.cloud_motion_seconds {
        let step_seconds = (options.cloud_motion_seconds - elapsed_seconds).min(1.0);
        elapsed_seconds += step_seconds;
        let (tick, tick_fraction) = split_tick_seconds(
            options.world_time_seconds - options.cloud_motion_seconds + elapsed_seconds,
        );
        let state = sample_view_cloud_state(
            world_geometry,
            options.seed,
            tick,
            tick_fraction,
            camera_m.into(),
        );
        let winds = [
            state.low_wind_velocity_m_s.x,
            state.low_wind_velocity_m_s.y,
            state.upper_wind_velocity_m_s.x,
            state.upper_wind_velocity_m_s.y,
        ];
        for (offset_m, wind_m_s) in offsets_m.iter_mut().zip(winds) {
            *offset_m += step_seconds * f64::from(wind_m_s);
        }
    }
    offsets_m.map(|offset_m| offset_m as f32)
}

/// The sustained surface wind at the capture view's centre.
fn capture_surface_wind_m_s(world_geometry: WorldGeometry, options: &Options) -> Vector {
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let (tick, tick_fraction) = split_tick_seconds(options.world_time_seconds);
    sample_view_cloud_state(
        world_geometry,
        options.seed,
        tick,
        tick_fraction,
        camera_m.into(),
    )
    .low_wind_velocity_m_s
}

fn capture_view_sea(world_geometry: WorldGeometry, options: &Options) -> ViewSea {
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let (tick, tick_fraction) = split_tick_seconds(options.world_time_seconds);
    view_sea(world_geometry, options.seed, tick, tick_fraction, camera_m)
}

/// The wave tiles of the capture's view, under the sustained surface wind and
/// over the sea at its centre.
fn capture_wave_tile_uniforms(options: &Options) -> Result<WaveTileUniforms, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let (tick, tick_fraction) = split_tick_seconds(options.world_time_seconds);
    let wind_m_s = capture_surface_wind_m_s(world_geometry, options);
    Ok(wave_tile_uniforms(
        world_geometry,
        options.seed,
        tick,
        tick_fraction,
        camera_m,
        [
            view_width_m(
                options.width as f32 / options.height as f32,
                options.view_height_m,
            ),
            options.view_height_m,
        ],
        visual_pixel_footprint_m(options.view_height_m, options.height),
        [wind_m_s.x, wind_m_s.y],
        options
            .diagnostic
            .quality
            .unwrap_or(options.detail.waves)
            .wave_tile_layers(),
        &capture_view_sea(world_geometry, options),
    ))
}

fn capture_camera(options: &Options) -> Result<DroneCamera, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let camera = DroneCamera::production(
        world_geometry,
        world_geometry
            .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
            .map(|v| v as f32)
            .into(),
        options.view_height_m,
    );
    Ok(DroneCamera {
        height_m: options.camera_height_m.unwrap_or(camera.height_m),
        ..camera
    })
}

fn capture_field_grids(options: &Options) -> Result<FieldGrids, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    Ok(field_grids(
        world_geometry,
        options.world_time_seconds,
        world_geometry
            .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
            .map(|v| v as f32),
        [
            view_width_m(
                options.width as f32 / options.height as f32,
                options.view_height_m,
            ),
            options.view_height_m,
        ],
        view_cloud_motion_m(options),
        capture_view_sea(world_geometry, options)
            .forcing
            .surface_wind_velocity_m_s
            .length(),
        FieldGridTuning {
            landform_shadow_reach_m: options.landform_lighting[2],
        },
        &mut FieldGridHistory::default(),
    ))
}

/// `rebake` bakes one frame budget into the read levels again, for timing the
/// bake at its frame budget.
fn capture_baked_surface_frame(
    options: &Options,
    pixel_footprint_m: f32,
    baked_surface: &mut BakedSurface,
    rebake: bool,
) -> Result<BakedSurfaceFrame, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let view_size_m = [
        view_width_m(
            options.width as f32 / options.height as f32,
            options.view_height_m,
        ),
        options.view_height_m,
    ];
    baked_surface.bake_kelp(options.detail.caustics.draws_kelp());
    let season_phase =
        world_celestial_conditions(world_geometry, options.world_time_seconds, [0.0; 2].into())
            .season_phase;
    baked_surface.bake_season(seasonal_phase_factors(season_phase)[3]);
    Ok(if rebake {
        baked_surface.frame_rebaking_budget(
            world_geometry,
            options.seed,
            camera_m,
            view_size_m,
            pixel_footprint_m,
        )
    } else {
        baked_surface.frame(
            world_geometry,
            options.seed,
            camera_m,
            view_size_m,
            pixel_footprint_m,
        )
    })
}

fn capture_terrain_cache_frame(
    options: &Options,
    terrain_cache: &mut TerrainCache,
) -> Result<TerrainCacheFrame, String> {
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    Ok(terrain_cache.frame(
        world_geometry,
        options.seed,
        world_geometry
            .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
            .map(|v| v as f32),
        [
            view_width_m(
                options.width as f32 / options.height as f32,
                options.view_height_m,
            ),
            options.view_height_m,
        ],
    ))
}

fn scene_uniforms(
    options: &Options,
    terrain_cache: &TerrainCacheFrame,
    baked_surface: &BakedSurfaceFrame,
) -> Result<SceneUniforms, String> {
    let field_grids = capture_field_grids(options)?;
    let (occluder_field_grid_m, occluder_field_texels) = field_grids.occluder_uniforms();
    let (wave_grid_m, wave_grid_texels) = field_grids.wave_uniforms();
    let open_water = capture_open_water_grid(options)?;
    let world_geometry = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let canonical_camera_m = world_geometry
        .wrap_position_m([f64::from(options.camera_x_m), f64::from(options.camera_y_m)])
        .map(|v| v as f32);
    let (tick, tick_fraction) = split_tick_seconds(options.world_time_seconds);
    let conditions =
        world_celestial_conditions(world_geometry, options.world_time_seconds, [0.0; 2].into());
    let orbit = celestial_orbit(conditions);
    let scalar_time = scalar_field_time_coordinates_interpolated(tick, tick_fraction);
    let vector_time =
        vector_field_time_coordinates_interpolated(world_geometry, tick, tick_fraction);
    let cloud_time = cloud_field_time_coordinates_interpolated(tick, tick_fraction);
    let camera = capture_camera(options)?;
    let waves = ocean_wave_uniforms(
        world_geometry,
        options.seed,
        tick,
        tick_fraction,
        canonical_camera_m,
    );
    Ok(SceneUniforms {
        camera_and_view_m: [
            canonical_camera_m[0],
            canonical_camera_m[1],
            view_width_m(
                options.width as f32 / options.height as f32,
                options.view_height_m,
            ),
            options.view_height_m,
        ],
        drone_camera: camera.scene_uniform_row(),
        scalar_field_noise_times: [
            scalar_time.air_temperature,
            scalar_time.upper_air_temperature,
            scalar_time.water_vapor,
        ]
        .map(noise_time_uniform),
        lightning_sources: capture_lightning_sources(options),
        match_seed: [options.seed as u32, (options.seed >> 32) as u32],
        world_size_m: [options.world_width_m, options.world_height_m],
        inverse_world_size_m: [
            options.world_width_m.recip(),
            options.world_height_m.recip(),
        ],
        css_view_height_px: options.height as f32,
        fog_reflectance: if renders_production(&options.diagnostic) && !options.no_scud {
            browser::fog_reflectance(
                world_geometry,
                options.seed,
                canonical_camera_m,
                options.world_time_seconds,
            )
        } else {
            0.0
        },
        world_phases_and_pixel_footprint_m: [
            conditions.day_phase,
            conditions.season_phase,
            conditions.lunar_longitude_phase,
            visual_pixel_footprint_m(options.view_height_m, options.height),
        ],
        pressure_noise_times: vector_time.pressure.map(noise_time_uniform),
        ocean_current_noise_time: noise_time_uniform(vector_time.ocean_current),
        seasonal_phase_factors: seasonal_phase_factors(conditions.season_phase),
        celestial_orbit_angles: [
            orbit.solar_declination_rad as f32,
            orbit.solar_right_ascension_rad as f32,
            orbit.lunar_declination_rad as f32,
            orbit.lunar_right_ascension_rad as f32,
        ],
        celestial_orbit_light: [
            orbit.illuminated_fraction as f32,
            orbit.lunar_penumbra_fraction,
            orbit.lunar_umbra_fraction,
            0.0,
        ],
        view_cloud_motion_m: view_cloud_motion_m(options),
        cloud_noise_times: cloud_noise_time_uniforms(cloud_time),
        exposure_and_output: [SETTLED_ADAPTATION_SECONDS, options.output_peak, 0.0, 0.0],
        environment_field_grid_m: field_grids.environment.uniforms,
        environment_field_texels: field_grids.environment.texel_uniforms(),
        cloud_weather_grid_m: field_grids.cloud_weather.uniforms,
        cloud_weather_texels: field_grids.cloud_weather.texel_uniforms(),
        cloud_shadow_grids: field_grids.cloud_shadow_grids,
        occluder_field_grid_m,
        occluder_field_texels,
        wave_grid_m,
        wave_grid_texels,
        open_water_grid_m: open_water.rows_m(canonical_camera_m.map(f64::from)),
        terrain_cache_grid_m: terrain_cache.grid_m,
        terrain_cache_texels: terrain_cache.texels,
        terrain_cache_level: terrain_cache.level,
        baked_surface_grid_m: baked_surface.grid_m,
        baked_surface_texels: baked_surface.texels,
        baked_surface_level: baked_surface.level,
        baked_surface_other_grid_m: baked_surface.other_grid_m,
        baked_surface_other_texels: baked_surface.other_texels,
        ocean_swell_clock: waves.swell_clock,
        ocean_swell_knots: waves.swell_knots,
        ocean_wave_band_rotations: waves.band_rotations,
        ocean_wave_table: waves.table,
    })
}

fn capture_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("procedural world capture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
    })
}

/// The capture texture's view the vision pass writes, which encodes sRGB itself.
fn vision_output_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(wgpu::TextureFormat::Rgba8Unorm),
        ..Default::default()
    })
}

/// What `submit_to_end` needs of a device.
const SUBMISSION_END_FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

/// Submits `encoder` and waits for it, failing unless the card ran it to its end.
fn submit_to_end(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
) -> Result<(), String> {
    let end = stamp_end(device, &mut encoder);
    queue.submit([encoder.finish()]);
    check_end(device, &end)
}

/// A zero over which the card writes the time once it has run `encoder`'s commands.
/// After amdgpu reset the card, wgpu has reported success over a black picture.
fn stamp_end(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> wgpu::Buffer {
    let end = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("submission end"),
        ty: wgpu::QueryType::Timestamp,
        count: 1,
    });
    let resolve = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("submission end resolve"),
        size: 8,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("submission end readback"),
        contents: &[0; 8],
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    });
    encoder.write_timestamp(&end, 0);
    encoder.resolve_query_set(&end, 0..1, &resolve, 0);
    encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, 8);
    readback
}

fn check_end(device: &wgpu::Device, end: &wgpu::Buffer) -> Result<(), String> {
    match read_buffer(device, end) {
        Ok(stamp) if *stamp != [0; 8] => Ok(()),
        _ => Err(
            "the graphics card was lost or reset before it finished drawing; \
                  see the kernel log"
                .to_owned(),
        ),
    }
}

/// Waits for what is submitted and reads `buffer`.
fn read_buffer(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Result<wgpu::BufferView, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        sender.send(result).unwrap();
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("capture GPU poll failed: {error}"))?;
    receiver
        .recv()
        .map_err(|error| format!("capture readback stopped: {error}"))?
        .map_err(|error| format!("capture readback failed: {error}"))?;
    buffer
        .get_mapped_range(..)
        .map_err(|error| format!("failed to read capture: {error}"))
}

/// Submits `encoder` after copying `texture` out and returns its tightly packed RGBA rows.
fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, String> {
    let (width, height) = (texture.width(), texture.height());
    let bytes_per_row = width
        .checked_mul(
            texture
                .format()
                .block_copy_size(None)
                .expect("copyable capture format"),
        )
        .ok_or_else(|| "capture row size exceeds supported arithmetic".to_owned())?;
    let padded_bytes_per_row = bytes_per_row
        .checked_add(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1)
        .map(|bytes| {
            bytes / wgpu::COPY_BYTES_PER_ROW_ALIGNMENT * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
        })
        .ok_or_else(|| "capture row size exceeds supported arithmetic".to_owned())?;
    let readback_size = u64::from(padded_bytes_per_row)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "capture buffer size exceeds supported arithmetic".to_owned())?;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("playground capture readback"),
        size: readback_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        texture.size(),
    );
    submit_to_end(device, queue, encoder)?;
    Ok(read_buffer(device, &readback)?
        .chunks_exact(padded_bytes_per_row as usize)
        .flat_map(|row| &row[..bytes_per_row as usize])
        .copied()
        .collect())
}

fn fullscreen_vertices() -> [Vertex; 6] {
    [
        [-1.0, -1.0],
        [1.0, -1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, 1.0],
        [-1.0, 1.0],
    ]
    .map(|position| Vertex {
        position,
        color: [0.0; 3],
        is_terrain: 1.0,
    })
}

fn capture_report(
    options: &Options,
    path: &std::path::Path,
    rgba: &[u8],
    adapting_field: Option<AdaptingFieldTexels>,
) -> Result<CaptureReport, String> {
    // The view's centre lies between the four central texels.
    let central_mean = |channel: usize, state: bool| {
        adapting_field.as_ref().map(|field| {
            let texels = ADAPTING_FIELD_TEXELS as usize;
            let half = texels / 2;
            [
                (half - 1, half - 1),
                (half, half - 1),
                (half - 1, half),
                (half, half),
            ]
            .into_iter()
            .map(|(column, row)| {
                field[row * 3 * texels + column + usize::from(state) * texels][channel]
            })
            .sum::<f32>()
                / 4.0
        })
    };
    let eye_adaptation_state = adapting_field
        .is_some()
        .then(|| std::array::from_fn(|channel| central_mean(channel, true).unwrap()));
    let light = |cone_background: f32| {
        cone_background / (0.2 * game::ZENITH_DAYLIGHT_LUX / std::f32::consts::PI)
    };
    let adapting_light = eye_adaptation_state.map(|state: [f32; 4]| light(state[1]));
    let view_reflectance = central_mean(0, false);
    let adapting_white = adapting_field
        .is_some()
        .then(|| [1, 2, 3].map(|channel| central_mean(channel, false).unwrap()));
    let adapting_field_stops = adapting_field.as_ref().map(|field| {
        field
            .as_chunks::<{ 3 * ADAPTING_FIELD_TEXELS as usize }>()
            .0
            .iter()
            .flat_map(|row| {
                &row[ADAPTING_FIELD_TEXELS as usize..2 * ADAPTING_FIELD_TEXELS as usize]
            })
            .map(|state| light(state[1]).log2())
            .collect()
    });
    let adapting_field_white = adapting_field.as_ref().map(|field| {
        field
            .as_chunks::<{ 3 * ADAPTING_FIELD_TEXELS as usize }>()
            .0
            .iter()
            .flat_map(|row| &row[..ADAPTING_FIELD_TEXELS as usize])
            .map(|texel| [texel[1], texel[2], texel[3]])
            .collect()
    });
    let air_transmittance = adapting_field.as_ref().map(|field| {
        field
            .as_chunks::<{ 3 * ADAPTING_FIELD_TEXELS as usize }>()
            .0
            .iter()
            .flat_map(|row| &row[2 * ADAPTING_FIELD_TEXELS as usize..])
            .map(|veil| veil[3])
            .collect()
    });
    let world = WorldGeometry::new(
        f64::from(options.world_width_m),
        f64::from(options.world_height_m),
    )
    .map_err(|error| error.to_string())?;
    let (world_tick, world_tick_fraction) = split_tick_seconds(options.world_time_seconds);
    let sample = procedural_world_environment_interpolated(
        world,
        options.seed,
        world_tick,
        world_tick_fraction,
        [options.camera_x_m, options.camera_y_m].into(),
    );
    let celestial = celestial_lighting(sample.celestial);
    Ok(CaptureReport {
        boats: options
            .boat
            .iter()
            .chain(&options.extra_boats)
            .copied()
            .collect(),
        boat_speed_m_s: options.boat_speed_m_s,
        lightning_sources: capture_lightning_sources(options),
        image: path.display().to_string(),
        width: options.width,
        height: options.height,
        camera_m: [options.camera_x_m, options.camera_y_m],
        world_size_m: [options.world_width_m, options.world_height_m],
        view_height_m: options.view_height_m,
        seed: options.seed,
        world_time_seconds: options.world_time_seconds,
        cloud_motion_seconds: options.cloud_motion_seconds,
        view_cloud_motion_m: view_cloud_motion_m(options),
        diagnostic: options.diagnostic.id.clone(),
        quality: options
            .detail
            .preset()
            .map_or("custom", GraphicsQuality::name),
        waves: options.detail.waves.name(),
        caustics: options.detail.caustics.name(),
        legacy_shadow_look: options.legacy_shadow_look,
        derived: DerivedOutput {
            current_air_temperature_c: sample.weather.surface_air_temperature_c,
            sun_direction: celestial.sun_direction,
            sun_intensity: celestial.sun_intensity,
            moon_direction: celestial.moon_direction,
            moon_intensity: celestial.moon_intensity,
            moon_light_color: celestial.moon_color,
            solar_eclipse_fraction: celestial.solar_eclipse_fraction,
            lunar_penumbra_fraction: celestial.lunar_penumbra_fraction,
            lunar_umbra_fraction: celestial.lunar_umbra_fraction,
            clear_sky_ambient_intensity: celestial.ambient_intensity,
            adapting_light,
            adapting_white,
            view_reflectance,
            adapting_field_stops,
            adapting_field_white,
            air_transmittance,
            eye_adaptation_state,
            settled_exposure_multiplier: exposure_target(
                adapting_light.unwrap_or(celestial.ambient_intensity),
            ),
            ground_temperature_c: sample.surface_climate.ground_temperature_c,
            water_temperature_c: sample.surface_climate.water_temperature_c,
            seasonal_snow_cover: sample.surface_climate.seasonal_snow_cover,
            polar_ice_closure: sample.surface_climate.polar_ice_closure,
            solid_ice_cover: sample.surface_climate.solid_ice_cover,
            tide_height_m: sample.water_height_m,
            surface_wind_m_s: sample.weather.wind_velocity_m_s.into(),
            surface_wind_speed_m_s: sample.weather.wind_velocity_m_s.length(),
            upper_wind_m_s: sample.weather.upper_wind_velocity_m_s.into(),
            upper_wind_speed_m_s: sample.weather.upper_wind_velocity_m_s.length(),
            wind_shear_m_s: sample.weather.wind_shear_m_s.into(),
            wind_shear_speed_m_s: sample.weather.wind_shear_m_s.length(),
            relative_humidity: sample.weather.relative_humidity,
            instability: sample.weather.instability,
            lift: sample.weather.lift,
            low_cloudiness: sample.weather.cloudiness,
            upper_cloudiness: sample.weather.upper_cloudiness,
            rain_intensity: sample.weather.rain_intensity,
        },
        image_metrics: image_metrics(rgba, options.width, options.height),
    })
}

fn image_metrics(rgba: &[u8], width: u32, height: u32) -> ImageMetrics {
    let pixel_count = rgba.len() as f32 / 4.0;
    let channel_mean = |channel: usize| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| f32::from(pixel[channel]) / 255.0)
            .sum::<f32>()
            / pixel_count
    };
    let warm_pixel_fraction = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| {
            let red = f32::from(pixel[0]);
            let green = f32::from(pixel[1]);
            let blue = f32::from(pixel[2]);
            red > 1.05 * green && red > 1.20 * blue && red > 24.0
        })
        .count() as f32
        / pixel_count;
    let pixel_rgb_step = |first: usize, second: usize| {
        (0..3)
            .map(|channel| {
                (f32::from(rgba[4 * first + channel]) - f32::from(rgba[4 * second + channel])).abs()
                    / 255.0
            })
            .sum::<f32>()
            / 3.0
    };
    let center_x = width as usize / 2;
    let center_y = height as usize / 2;
    let center_vertical_rgb_step = (0..height as usize)
        .map(|y| {
            pixel_rgb_step(
                y * width as usize + center_x.saturating_sub(1),
                y * width as usize + center_x,
            )
        })
        .sum::<f32>()
        / height as f32;
    let center_horizontal_rgb_step = (0..width as usize)
        .map(|x| {
            pixel_rgb_step(
                center_y.saturating_sub(1) * width as usize + x,
                center_y * width as usize + x,
            )
        })
        .sum::<f32>()
        / width as f32;
    let mut luminances: Vec<f32> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            (0.2126 * f32::from(pixel[0])
                + 0.7152 * f32::from(pixel[1])
                + 0.0722 * f32::from(pixel[2]))
                / 255.0
        })
        .collect();
    let mean = luminances.iter().sum::<f32>() / luminances.len() as f32;
    let variance = luminances
        .iter()
        .map(|luminance| (luminance - mean).powi(2))
        .sum::<f32>()
        / luminances.len() as f32;
    luminances.sort_by(f32::total_cmp);
    let percentile = |amount: f32| luminances[(luminances.len() as f32 * amount) as usize];
    ImageMetrics {
        mean_luminance: mean,
        mean_red: channel_mean(0),
        mean_green: channel_mean(1),
        mean_blue: channel_mean(2),
        luminance_contrast: variance.sqrt(),
        luminance_p10: percentile(0.10),
        luminance_p50: percentile(0.50),
        luminance_p90: percentile(0.90),
        dark_pixel_fraction: luminances.iter().filter(|value| **value < 0.30).count() as f32
            / luminances.len() as f32,
        bright_pixel_fraction: luminances.iter().filter(|value| **value > 0.55).count() as f32
            / luminances.len() as f32,
        warm_pixel_fraction,
        center_vertical_rgb_step,
        center_horizontal_rgb_step,
    }
}

fn write_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = fs::File::create(path)
        .map_err(|error| format!("failed to create {}: {error}", path.display()))?;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|error| format!("failed to write PNG header: {error}"))?
        .write_image_data(rgba)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}

/// A one-pixel transparent PNG, which draws nothing in place of a sprite.
fn transparent_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a 1x1 PNG header encodes");
    writer.write_image_data(&[0; 4]).expect("a 1x1 PNG encodes");
    writer.finish().expect("a 1x1 PNG finishes");
    bytes
}

fn capture_boat_scene(
    options: &Options,
    world_geometry: WorldGeometry,
    x_m: f32,
    y_m: f32,
    heading_degrees: f32,
) -> (browser::BoatScene, browser::ClothPose) {
    let heading_rad = f64::from(heading_degrees).to_radians();
    let velocity_m_s = f64::from(options.boat_speed_m_s) * PhysicsVector::from_angle(heading_rad);
    let mut scene = boat_scene(
        dinghy_parameters(),
        BoatMotion {
            position_m: PhysicsVector::new(f64::from(x_m), f64::from(y_m)),
            velocity_m_s,
            angle_rad: heading_rad,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.0,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        },
    );
    let ticks = options.world_time_seconds * TICKS_PER_SECOND as f64;
    let environment = procedural_world_environment_interpolated(
        world_geometry,
        options.seed,
        ticks.floor() as u64,
        ticks.fract() as f32,
        Vector::new(x_m, y_m),
    );
    scene.sea = Some(environment.sea);
    scene.apparent_wind_velocity_m_s =
        (environment.environment.true_wind_velocity_m_s - velocity_m_s).as_vec2();
    let cloth = ClothMotion::new(&scene).pose();
    (scene, cloth)
}

fn capture_lightning_sources(options: &Options) -> [[f32; 4]; 4] {
    if let Some(source) = options.lightning_override {
        return [source, [0.0; 4], [0.0; 4], [0.0; 4]];
    }
    browser::lightning_sources(
        &mut browser::StormField::default(),
        WorldGeometry::new(
            f64::from(options.world_width_m),
            f64::from(options.world_height_m),
        )
        .unwrap(),
        options.seed,
        // Natural flashes light the capture as one tick-long frame.
        options.world_time_seconds - 1.0 / TICKS_PER_SECOND as f64,
        options.world_time_seconds,
        [f64::from(options.camera_x_m), f64::from(options.camera_y_m)],
    )
}

#[cfg(test)]
mod vision_tests;
