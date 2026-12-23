fn diagnostic_climate_spatial_snow(input: VertexOutput) -> vec4<f32> {
    let terrain = procedural_terrain_sample(input.world_position_m);
    return vec4<f32>(scalar_debug_color(local_snow_cover(terrain.elevation_m)), 1.0);
}

fn diagnostic_climate_composition(input: VertexOutput) -> vec4<f32> {
    let terrain = procedural_terrain_sample(input.world_position_m);
    return vec4<f32>(
        clamp((surface_annual_mean_air_temperature_c() + 15.0) / 42.9, 0.0, 1.0),
        local_snow_cover(terrain.elevation_m),
        terrain.ice_amount,
        1.0,
    );
}
