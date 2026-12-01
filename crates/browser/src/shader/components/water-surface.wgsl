// Water's surface over a bed of `bed_color`, which its body shows.
fn visual_water_surface(
    position_m: vec2<f32>,
    bed_color: vec3<f32>,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> TerrainSurface {
    let slopes = visual_water_slopes_from_surface(
        position_m,
        terrain_elevation_m,
        atmosphere,
        surface_tide_sample,
    );
    let covariance = slopes.unresolved_covariance;
    return TerrainSurface(
        bed_color,
        slopes.gradient,
        sqrt(covariance.x + covariance.y),
        vec2<f32>(0.5 * (covariance.x - covariance.y), covariance.z),
    );
}
