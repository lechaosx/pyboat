fn diagnostic_terrain_elevation(input: VertexOutput) -> vec4<f32> {
    let terrain = procedural_terrain_sample(input.world_position_m);
    return vec4<f32>(signed_debug_color(terrain.elevation_m / 12.0), 1.0);
}

fn diagnostic_terrain_slope(input: VertexOutput) -> vec4<f32> {
    let terrain = procedural_terrain_sample(input.world_position_m);
    return vec4<f32>(scalar_debug_color(length(terrain.gradient) / 0.25), 1.0);
}

fn diagnostic_terrain_broad_landform(input: VertexOutput) -> vec4<f32> {
    let elevation_m = broad_landform_elevation_m(input.world_position_m);
    return vec4<f32>(signed_debug_color(elevation_m / 8.0), 1.0);
}

fn diagnostic_material_vegetation(input: VertexOutput) -> vec4<f32> {
    let vegetation = material_fractal_value(
        VEGETATION_NOISE_FIELD,
        input.world_position_m,
        1536.0,
        4u,
    );
    return vec4<f32>(signed_debug_color(vegetation), 1.0);
}
