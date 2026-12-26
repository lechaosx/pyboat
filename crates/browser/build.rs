use std::{env, fmt::Write as _, fs, io::BufReader, path::PathBuf};

#[path = "src/diagnostics.rs"]
mod diagnostics;

#[path = "src/boat_texture.rs"]
mod boat_texture;

/// The boat pictures and how many times each is halved before it is built in.
/// At full size they would be most of what a player downloads. A screen 2160
/// pixels high shows 144 pixels per metre in the game's 15 m view; the hull
/// keeps 193 texels per metre, and the boom, tiller and rudder about 500.
/// Compromise: the sail's canvas keeps 106, so it is slightly soft there.
const BOAT_PICTURES: [(&str, usize); 5] = [
    ("wooden-dinghy-painted", 1),
    ("boat-rig-painted", 1),
    ("boat-boom-painted", 1),
    ("boat-steering-painted", 2),
    ("boat-rudder-painted", 3),
];

const SCENE_COMPONENTS: &[&str] = &[
    "src/shader/components/scene-state.wgsl",
    "src/shader/components/wave-tile-state.wgsl",
    "src/shader/components/terrain-depth.wgsl",
    "src/shader/components/vertex.wgsl",
    "src/shader/components/display.wgsl",
    "src/shader/components/night-trial.wgsl",
    "src/shader/components/adapting-field.wgsl",
    "src/shader/components/noise.wgsl",
    "src/shader/components/environment.wgsl",
    "src/shader/components/environment-fields.wgsl",
    "src/shader/components/clouds.wgsl",
    "src/shader/components/lighting.wgsl",
    "src/shader/components/boat-shadows.wgsl",
    "src/shader/components/wake.wgsl",
    "src/shader/components/fish.wgsl",
    "src/shader/components/surf-trial-foam.wgsl",
    "src/shader/components/surf-trial.wgsl",
    "src/shader/components/lightning.wgsl",
    "src/shader/components/lantern-photometry.wgsl",
    "src/shader/components/lantern.wgsl",
    "src/shader/components/night-trial-lamps.wgsl",
    "src/shader/components/terrain.wgsl",
    "src/shader/components/sea-ice.wgsl",
    "src/shader/components/ocean-waves.wgsl",
    "src/shader/components/ground-cover.wgsl",
    "src/shader/components/water-materials.wgsl",
    "src/shader/components/kelp.wgsl",
    "src/shader/components/composition.wgsl",
];

fn main() {
    for (name, halvings) in BOAT_PICTURES {
        write_boat_picture(name, halvings);
    }
    let scene_without_water_surface = read_components(SCENE_COMPONENTS);
    let scene = compose(&[
        &scene_without_water_surface,
        &read_component("src/shader/components/water-surface.wgsl"),
    ]);
    let water_surface_disabled =
        read_component("src/shader/components/water-surface-disabled.wgsl");
    let wave_tiles = read_component("src/shader/components/wave-tiles.wgsl");
    let wave_tiles_disabled = read_component("src/shader/components/wave-tiles-disabled.wgsl");
    let occluder_fields = read_component("src/shader/components/occluder-fields.wgsl");
    let direct_occluder_fields =
        read_component("src/shader/components/direct-occluder-fields.wgsl");
    let occluder_generate = compose(&[
        &read_component("src/shader/components/occluder-field-generate.wgsl"),
        &read_component("src/shader/components/wave-grid-generate.wgsl"),
    ]);
    let landform_horizon_generate =
        read_component("src/shader/components/landform-horizon-generate.wgsl");
    let occluder_inspection_disabled =
        read_component("src/shader/components/occluder-field-inspection-disabled.wgsl");
    let terrain_cache = read_component("src/shader/components/terrain-cache.wgsl");
    let direct_terrain_noise = read_component("src/shader/components/direct-terrain-noise.wgsl");
    let baked_surface = read_component("src/shader/components/baked-surface.wgsl");
    let bed_light = read_component("src/shader/components/bed-light.wgsl");
    let direct_surface = read_component("src/shader/components/direct-surface.wgsl");
    let baked_surface_generate =
        read_component("src/shader/components/baked-surface-generate.wgsl");
    let production_entry = read_component("src/shader/production-entry.wgsl");
    let production = compose(&[
        &scene,
        &wave_tiles,
        &occluder_fields,
        &terrain_cache,
        &baked_surface,
        &bed_light,
        &occluder_inspection_disabled,
        &production_entry,
    ]);
    write_shader(
        &production,
        &[
            "vertex",
            "vertex_scene",
            "fragment",
            "fragment_vision",
            "fragment_illumination",
        ],
        "scene-production.wgsl",
    );
    write_shader(
        &compose(&[
            &production,
            &read_component("src/shader/terrain-depth-entry.wgsl"),
        ]),
        &["vertex_terrain_depth"],
        "terrain-depth.wgsl",
    );
    write_shader(
        &compose(&[
            &production,
            &read_component("src/shader/bed-light-map-entry.wgsl"),
        ]),
        &[
            "bed_light_frame_constants",
            "bed_light_classify",
            "bed_light_list_bands",
            "bed_light_finish_draws",
            "vertex_bed_light_level",
            "fragment_bed_light_level",
            "vertex_bed_light_strip",
            "fragment_bed_light_strip",
        ],
        "bed-light-map.wgsl",
    );
    write_shader(
        &compose(&[
            &production,
            &read_component("src/shader/boat-sprite.wgsl"),
            &read_component("src/shader/bird.wgsl"),
        ]),
        &[
            "vertex_boat_sprite",
            "fragment_boat_sprite",
            "fragment_sail",
            "fragment_sail_depth",
            "fragment_boat_vision",
            "fragment_sail_vision",
            "vertex_bird",
            "fragment_bird",
            "fragment_bird_vision",
        ],
        "boat-sprite.wgsl",
    );
    write_shader(
        &compose(&[
            &read_component("src/shader/components/boat-shadows.wgsl"),
            &read_component("src/shader/boat-shadow-coverage.wgsl"),
            &read_component("src/shader/bird-shadow.wgsl"),
        ]),
        &[
            "vertex_coverage",
            "fragment_coverage",
            "fragment_coverage_mip",
            "vertex_bird_shadow",
            "fragment_bird_shadow",
        ],
        "boat-shadow-coverage.wgsl",
    );
    write_shader(
        &compose(&[
            &production,
            &read_component("src/shader/cloud-layer.wgsl"),
            &read_component("src/shader/fog-layer.wgsl"),
        ]),
        &[
            "vertex_shred",
            "fragment_shred",
            "vertex_shred_shadow",
            "fragment_shred_shadow",
            "vertex_fog",
            "fragment_fog",
        ],
        "cloud-layer.wgsl",
    );
    write_shader(
        &read_component("src/shader/boat-composite.wgsl"),
        &["vertex", "fragment", "fragment_vision"],
        "boat-composite.wgsl",
    );
    write_shader(
        &compose(&[
            &scene,
            &wave_tiles_disabled,
            &direct_occluder_fields,
            &direct_terrain_noise,
            &direct_surface,
            &production_entry,
            &read_component("src/shader/adapting-field-blur.wgsl"),
        ]),
        &["fullscreen_vertex", "blur_adapting_field"],
        "adapting-field-blur.wgsl",
    );
    write_shader(
        &read_components(&[
            "src/shader/components/scene-state.wgsl",
            "src/shader/components/display.wgsl",
            "src/shader/components/night-trial.wgsl",
            "src/shader/components/bright-trial.wgsl",
            "src/shader/components/adapting-field.wgsl",
            "src/shader/vision.wgsl",
        ]),
        &["vision_vertex", "vision_downsample", "vision_finish"],
        "vision.wgsl",
    );
    let environment_fields = compose(&[
        &scene,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &production_entry,
        &read_component("src/shader/components/environment-field-generate.wgsl"),
    ]);
    write_shader(
        &environment_fields,
        &["generate_environment_fields"],
        "environment-fields.wgsl",
    );
    let production_occluders = compose(&[
        &scene,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &production_entry,
        &read_component("src/shader/production-occluder-field-entry.wgsl"),
        &occluder_generate,
    ]);
    write_shader(
        &production_occluders,
        &["generate_occluder_fields", "generate_wave_grid"],
        "occluder-fields.wgsl",
    );
    let production_landform_horizons = compose(&[
        &scene,
        &wave_tiles_disabled,
        &occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &occluder_inspection_disabled,
        &production_entry,
        &read_component("src/shader/production-occluder-field-entry.wgsl"),
        &landform_horizon_generate,
    ]);
    write_shader(
        &production_landform_horizons,
        &["generate_landform_horizons"],
        "landform-horizons.wgsl",
    );
    let terrain_cache_generate = compose(&[
        &scene,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &production_entry,
        &read_component("src/shader/components/terrain-cache-generate.wgsl"),
    ]);
    write_shader(
        &terrain_cache_generate,
        &["generate_terrain_cache"],
        "terrain-cache.wgsl",
    );
    let production_baked_surface_generate = compose(&[
        &scene_without_water_surface,
        &water_surface_disabled,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &terrain_cache,
        &direct_surface,
        &production_entry,
        &read_component("src/shader/production-baked-surface-entry.wgsl"),
        &baked_surface_generate,
    ]);
    write_shader(
        &production_baked_surface_generate,
        &["generate_baked_surface"],
        "baked-surface.wgsl",
    );
    write_shader(
        &compose(&[
            &scene,
            &wave_tiles_disabled,
            &direct_occluder_fields,
            &direct_terrain_noise,
            &direct_surface,
            &production_entry,
            &read_component("src/shader/wave-tile-generate.wgsl"),
        ]),
        &[
            "generate_wave_tile_columns",
            "generate_wave_tile_texel_rows",
        ],
        "wave-tiles.wgsl",
    );
    let playground_interface = read_component("src/shader/playground-interface.wgsl");
    let startup = read_components(&[
        "src/shader/components/scene-state.wgsl",
        "src/shader/components/vertex.wgsl",
        "src/shader/components/display.wgsl",
        "src/shader/components/night-trial.wgsl",
        "src/shader/components/adapting-field.wgsl",
        "src/shader/playground-startup-entry.wgsl",
    ]);
    write_shader(
        &startup,
        &["vertex", "fragment_playground_startup"],
        "scene-playground-startup.wgsl",
    );
    let playground = compose(&[
        &scene,
        &wave_tiles,
        &occluder_fields,
        &terrain_cache,
        &baked_surface,
        &bed_light,
        &read_component("src/shader/components/playground-occluder-field-inspection.wgsl"),
        &playground_interface,
        &read_component("src/shader/playground-entry.wgsl"),
    ]);
    write_shader(
        &playground,
        &[
            "vertex",
            "fragment_playground_scene",
            "fragment_playground_vision",
            "fragment_playground_neutral_scene",
            "fragment_playground_illumination",
        ],
        "scene-playground.wgsl",
    );
    let playground_direct = compose(&[
        &scene,
        &wave_tiles,
        &direct_occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &playground_interface,
        &read_component("src/shader/playground-direct-entry.wgsl"),
    ]);
    write_shader(
        &playground_direct,
        &[
            "vertex",
            "fragment_playground_scene",
            "fragment_playground_vision",
            "fragment_playground_illumination",
        ],
        "scene-playground-direct.wgsl",
    );
    write_shader(
        &compose(&[
            &scene,
            &wave_tiles_disabled,
            &direct_occluder_fields,
            &direct_terrain_noise,
            &direct_surface,
            &playground_interface,
            &read_component("src/shader/terrain-depth-entry.wgsl"),
        ]),
        &["vertex_terrain_depth"],
        "terrain-depth-playground-direct.wgsl",
    );
    let playground_occluders = compose(&[
        &scene,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &playground_interface,
        &read_component("src/shader/playground-occluder-field-entry.wgsl"),
        &occluder_generate,
    ]);
    write_shader(
        &playground_occluders,
        &["generate_occluder_fields", "generate_wave_grid"],
        "occluder-fields-playground.wgsl",
    );
    let playground_landform_horizons = compose(&[
        &scene,
        &wave_tiles_disabled,
        &occluder_fields,
        &direct_terrain_noise,
        &direct_surface,
        &read_component("src/shader/components/playground-occluder-field-inspection.wgsl"),
        &playground_interface,
        &read_component("src/shader/playground-occluder-field-entry.wgsl"),
        &landform_horizon_generate,
    ]);
    write_shader(
        &playground_landform_horizons,
        &["generate_landform_horizons"],
        "landform-horizons-playground.wgsl",
    );
    let playground_baked_surface_generate = compose(&[
        &scene_without_water_surface,
        &water_surface_disabled,
        &wave_tiles_disabled,
        &direct_occluder_fields,
        &terrain_cache,
        &direct_surface,
        &playground_interface,
        &read_component("src/shader/playground-baked-surface-entry.wgsl"),
        &baked_surface_generate,
    ]);
    write_shader(
        &playground_baked_surface_generate,
        &["generate_baked_surface"],
        "baked-surface-playground.wgsl",
    );
    let diagnostic_common = read_component("src/shader/components/diagnostic-common.wgsl");
    for &name in diagnostics::DIAGNOSTIC_ENTRY_POINTS {
        let mechanism = read_component(diagnostic_mechanism(name));
        let entry = read_component(&format!("src/shader/diagnostics/{name}.wgsl"));
        let diagnostic = compose(&[
            &scene,
            &wave_tiles,
            &direct_occluder_fields,
            &direct_terrain_noise,
            &direct_surface,
            &playground_interface,
            &diagnostic_common,
            &mechanism,
            &entry,
        ]);
        write_shader(
            &diagnostic,
            &["vertex", &format!("fragment_{name}")],
            &format!("scene-playground-{name}.wgsl"),
        );
    }
    write_diagnostic_lookup();
    write_shader(
        &read_component("src/shader/simple-trial.wgsl"),
        &[
            "vertex_surface",
            "fragment_surface",
            "vertex_dot",
            "fragment_dot",
            "vertex_shape",
            "fragment_shape",
        ],
        "simple-trial.wgsl",
    );
}

fn read_components(paths: &[&str]) -> String {
    paths
        .iter()
        .map(|path| read_component(path))
        .collect::<Vec<_>>()
        .join("\n")
}

fn diagnostic_mechanism(name: &str) -> &'static str {
    if name.starts_with("cloud_") || name.starts_with("lighting_") {
        "src/shader/components/diagnostic-cloud.wgsl"
    } else if name.starts_with("temperature_")
        || name.starts_with("atmosphere_")
        || name.starts_with("surface_air_")
        || name.starts_with("pressure_")
        || name.starts_with("wind_")
    {
        "src/shader/components/diagnostic-atmosphere.wgsl"
    } else if name.starts_with("terrain_") || name.starts_with("material_") {
        "src/shader/components/diagnostic-terrain.wgsl"
    } else if name.starts_with("climate_") {
        "src/shader/components/diagnostic-climate.wgsl"
    } else if name.starts_with("water_") {
        "src/shader/components/diagnostic-water.wgsl"
    } else {
        panic!("diagnostic entry point has no mechanism component: {name}");
    }
}

fn read_component(path: &str) -> String {
    println!("cargo::rerun-if-changed={path}");
    fs::read_to_string(path).unwrap()
}

fn compose(components: &[&str]) -> String {
    components.join("\n")
}

fn write_boat_picture(name: &str, halvings: usize) {
    let source = format!("assets/{name}.png");
    println!("cargo::rerun-if-changed={source}");
    let mut reader = png::Decoder::new(BufReader::new(fs::File::open(source).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let mut picture =
        boat_texture::sprite_mip_chain(info.width, info.height, &pixels).swap_remove(halvings);
    // The chain's colours are premultiplied by alpha; a PNG's are not.
    for [red, green, blue, alpha] in picture.rgba.as_chunks_mut::<4>().0 {
        let coverage = f32::from((*alpha).max(1)) / 255.0;
        for channel in [red, green, blue] {
            *channel = boat_texture::encode(boat_texture::linear(*channel) / coverage);
        }
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(format!("{name}.png"));
    let mut encoder = png::Encoder::new(
        fs::File::create(output).unwrap(),
        picture.width,
        picture.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&picture.rgba)
        .unwrap();
}

fn write_shader(source: &str, entry_points: &[&str], output_name: &str) {
    let module = parse_shader(source);
    write_selected_shader(module, entry_points, output_name);
}

fn parse_shader(source: &str) -> naga::Module {
    let module = naga::front::wgsl::parse_str(source).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::MULTISAMPLED_SHADING
            | naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .unwrap();
    module
}

fn write_selected_shader(mut module: naga::Module, entry_points: &[&str], output_name: &str) {
    module
        .entry_points
        .retain(|entry| entry_points.contains(&entry.name.as_str()));
    naga::compact::compact(&mut module, naga::compact::KeepUnused::No);
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::MULTISAMPLED_SHADING
            | naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .unwrap();
    let source =
        naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
            .unwrap();
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(output_name);
    fs::write(output, source).unwrap();
}

fn write_diagnostic_lookup() {
    let mut source = String::from(
        "fn generated_playground_diagnostic_shader(name: &str) -> Option<&'static str> {\n    match name {\n",
    );
    for &name in diagnostics::DIAGNOSTIC_ENTRY_POINTS {
        writeln!(
            source,
            "        \"{name}\" => Some(include_str!(concat!(env!(\"OUT_DIR\"), \"/scene-playground-{name}.wgsl\"))),"
        )
        .unwrap();
    }
    source.push_str("        _ => None,\n    }\n}\n");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("diagnostic-shaders.rs");
    fs::write(output, source).unwrap();
}
