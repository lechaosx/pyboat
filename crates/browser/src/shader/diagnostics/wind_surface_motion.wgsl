@fragment
fn fragment_wind_surface_motion(input: VertexOutput) -> @location(0) vec4<f32> {
    return diagnostic_wind_surface(initialize_playground_base(input));
}
