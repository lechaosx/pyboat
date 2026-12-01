// Passes that never draw water, though they compose the scene's surfaces,
// compile without water's surface and the weather and waves it reads.
fn visual_water_surface(
    position_m: vec2<f32>,
    bed_color: vec3<f32>,
    terrain_elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> TerrainSurface {
    return TerrainSurface(bed_color, vec2<f32>(0.0), 0.0, vec2<f32>(0.0));
}
