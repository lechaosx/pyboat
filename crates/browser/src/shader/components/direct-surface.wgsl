fn scene_surface_at(
    position_m: vec2<f32>,
    circle_position: vec4<f32>,
    water_height_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> SceneSurface {
    let terrain = procedural_terrain_sample_with_climate_from_circle(
        position_m,
        circle_position,
        atmosphere.climate,
    );
    covers_broken = true;
    return composed_scene_surface(
        position_m,
        terrain,
        water_height_m,
        atmosphere,
    );
}

fn composed_floe_at(position_m: vec2<f32>, spacing_m: f32) -> Floe {
    return floe_at(position_m, spacing_m);
}

// Positions composed directly have no bake, from which the bed-light map
// lands the Sun's beam, so their bed takes level water's light. Compromise:
// caustics and boats' shadows, which the map carries, leave their bed too; only
// the capture tool composes the whole view directly.
fn bed_light_drawn() -> bool {
    return false;
}

fn bed_light_shows_caustics() -> bool {
    return false;
}

fn kelp_drawn() -> bool {
    return false;
}

fn bed_sunlight(relative_m: vec2<f32>, sigma_m: f32) -> vec2<f32> {
    return vec2<f32>(1.0);
}

// Compromise: stones and crowns cast no shadow here, since following one would
// compose the ground anew at every step.
fn ground_body_light(position_m: vec2<f32>, height_m: f32, light: vec3<f32>) -> f32 {
    return 1.0;
}

// Direct composition holds no kelp.
fn baked_kelp_layer(position_m: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}

fn surface_gust_velocity_m_s(position_m: vec2<f32>, resolved_m_s: vec2<f32>) -> vec2<f32> {
    return surface_gust_velocity_m_s_at(
        position_m,
        procedural_pressure_sample_with_surface_gust(position_m),
        resolved_m_s,
        upper_wind_m_s_at(position_m),
    );
}

fn deck_rain_index(position_m: vec2<f32>, atmosphere: SurfaceAtmosphereSample) -> f32 {
    return climate_deck(
        position_m,
        atmosphere,
        upper_air_temperature_500_hpa_c_from_atmosphere(
            position_m,
            atmosphere.temperature_anomaly.value,
            atmosphere.climate,
        ),
        climate_air_temperature_gradient_at(position_m, atmosphere.climate),
    ).z;
}

fn sea_wind_m_s(position_m: vec2<f32>) -> vec2<f32> {
    return sea_wind_m_s_from_pressure(
        position_m,
        procedural_pressure_sample_without_surface_gust(position_m),
    );
}
