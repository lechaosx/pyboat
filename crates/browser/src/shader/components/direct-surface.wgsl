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

// The share of the wind that land upwind leaves over a point, as
// `land_sheltered_wind` in crates/game/src/lib.rs shelters boats, but upwind
// along the wind without its gusts.
fn land_wind_share(position_m: vec2<f32>, wind_m_s: vec2<f32>) -> f32 {
    let speed_m_s = length(wind_m_s);
    if speed_m_s == 0.0 {
        return 1.0;
    }
    var shelter = 0.0;
    for (var distance_m = 16.0; distance_m <= 512.0; distance_m *= 2.0) {
        let elevation_m = broad_landform_elevation_m(position_m - distance_m / speed_m_s * wind_m_s);
        shelter = max(shelter, clamp(elevation_m / 1.5, 0.0, 1.0) / (1.0 + distance_m / 256.0));
    }
    return 1.0 - 0.7 * shelter;
}

// The map's shares for waves travelling toward `direction_rad`, as
// `OpenWater::share` in crates/game/src/open_water.rs reads them.
fn open_water_shares(position_m: vec2<f32>, direction_rad: f32) -> vec2<f32> {
    let sectors = i32(textureNumLayers(open_water_map)) - 1;
    let sector = direction_rad / TAU * f32(sectors);
    let lower = i32(floor(sector)) + sectors;
    return mix(
        open_water_layer(position_m, lower % sectors),
        open_water_layer(position_m, (lower + 1) % sectors),
        sector - floor(sector),
    ) / 65535.0;
}

// What raises the sea, from a directly evaluated `pressure`.
fn sea_drivers_from_pressure(
    position_m: vec2<f32>,
    pressure: PressureFieldSample,
) -> SeaDrivers {
    let wind_m_s = sea_wind_m_s_from_pressure(position_m, pressure);
    return SeaDrivers(
        wind_m_s,
        open_water_shares(position_m, atan2(wind_m_s.y, wind_m_s.x)).x,
        open_water_shares(position_m, background_swell(position_m).direction_rad).y,
    );
}

fn sea_drivers(position_m: vec2<f32>) -> SeaDrivers {
    return sea_drivers_from_pressure(
        position_m,
        procedural_pressure_sample_without_surface_gust(position_m),
    );
}
