@fragment
fn fragment_pressure_anomaly(input: VertexOutput) -> @location(0) vec4<f32> {
    return diagnostic_pressure_full_anomaly(initialize_playground_base(input));
}
