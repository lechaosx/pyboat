// Each texel sums the wind sea's bands below `scene.wave_grid_texels.z` with
// the texel's own sea, as `physical_water_wave_sample_from_surface` sums them
// per pixel, into the occluder texture's wave grid layers.
@compute @workgroup_size(8, 8)
fn generate_wave_grid(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    if any(invocation_id.xy >= scene.wave_grid_texels.xy) {
        return;
    }
    let relative_m = scene.wave_grid_m.xy + vec2<f32>(invocation_id.xy) * scene.wave_grid_m.zw;
    let position_m = canonical_world_position(scene.camera_and_view_m.xy + relative_m);
    initialize_occluder_field_generation(position_m);
    let surface_wind = resolved_surface_wind_m_s_from_pressure(
        position_m,
        environment_field_sample(position_m).atmosphere.pressure,
    );
    let sea = wind_sea(length(surface_wind));
    let wind_angle = atan2(surface_wind.y, surface_wind.x);
    let first_band = wind_sea_first_band(sea);
    var sums = WaveSums(0.0, 0.0, vec2<f32>(0.0), vec2<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0));
    for (var visited = 0u; visited < WAVE_VISITED_BANDS; visited++) {
        let band = first_band + i32(visited);
        let window_band = wind_sea_band(sea, band);
        if !window_band.in_window || band >= i32(scene.wave_grid_texels.z) {
            continue;
        }
        let band_sums = wind_sea_band_sums(
            band,
            window_band.ratio,
            window_band.variance_m2,
            1.0,
            sea,
            wind_angle,
            relative_m,
            visual_pixel_footprint_m,
        );
        sums.displacement_m += band_sums.displacement_m;
        sums.quadrature_m += band_sums.quadrature_m;
        sums.gradient += band_sums.gradient;
        sums.quadrature_gradient += band_sums.quadrature_gradient;
        sums.slope_covariance += band_sums.slope_covariance;
        sums.excursion_m += band_sums.excursion_m;
    }
    let texel = invocation_id.xy;
    textureStore(
        occluder_field_output,
        texel,
        0u,
        vec4<f32>(sums.displacement_m, sums.quadrature_m, sums.gradient),
    );
    textureStore(
        occluder_field_output,
        texel,
        1u,
        vec4<f32>(sums.quadrature_gradient, sums.slope_covariance.xy),
    );
    textureStore(
        occluder_field_output,
        texel,
        2u,
        vec4<f32>(sums.slope_covariance.z, sums.excursion_m, 0.0),
    );
}
