fn diagnostic_water_tide_height(input: VertexOutput) -> vec4<f32> {
    return vec4<f32>(signed_debug_color(tide_height_m() / 2.0), 1.0);
}

// The current, coloured as a wind ten times as fast.
fn diagnostic_water_ocean_current(input: VertexOutput) -> vec4<f32> {
    return vec4<f32>(wind_debug_color(10.0 * ocean_forcing_at(input.world_position_m).xy), 1.0);
}

fn diagnostic_water_visual_normals(input: VertexOutput) -> vec4<f32> {
    let detail = visual_water_slopes(input.world_position_m);
    let normal = normalize(vec3<f32>(-detail.gradient, 1.0));
    return vec4<f32>(0.5 + 0.5 * normal, 1.0);
}

fn diagnostic_water_physical_wave_normals(input: VertexOutput) -> vec4<f32> {
    let waves = physical_water_wave_sample(input.world_position_m);
    let normal = normalize(vec3<f32>(-waves.gradient, 1.0));
    return vec4<f32>(0.5 + 0.5 * normal, 1.0);
}

fn diagnostic_water_significant_wave_height(input: VertexOutput) -> vec4<f32> {
    return vec4<f32>(scalar_debug_color(
        ocean_forcing_at(input.world_position_m).z / 6.0,
    ), 1.0);
}

// The direction over water of the wind sea and the swell together, their
// directions weighted by their variances, coloured as a wind of the sea's
// significant height in metres.
fn diagnostic_water_wave_direction(input: VertexOutput) -> vec4<f32> {
    let position_m = input.world_position_m;
    let wind_m_s = resolved_surface_wind_m_s_from_pressure(
        position_m,
        surface_atmosphere_sample_at(position_m).pressure,
    );
    let sea = wind_sea(length(wind_m_s));
    let swell = background_swell(position_m);
    let direction = sea.variance_m2 * wind_m_s / max(length(wind_m_s), 1.0e-6)
        + swell.variance_m2 * vec2<f32>(cos(swell.direction_rad), sin(swell.direction_rad));
    let height_m = ocean_forcing_at(position_m).z;
    return vec4<f32>(
        wind_debug_color(direction / max(length(direction), 1.0e-20) * height_m),
        1.0,
    );
}
