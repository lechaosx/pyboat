struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) is_terrain: f32,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) world_position_m: vec2<f32>,
    @location(2) @interpolate(flat) is_terrain: f32,
    // Position in CSS pixels from the top left, independent of render resolution.
    @location(3) css_position_px: vec2<f32>,
    // The metres a pixel spans at sea level.
    @location(4) @interpolate(flat) pixel_footprint_m: f32,
    // 1, 0 in the adapting field's picture, to which its pass adds the veil, or
    // -1 in the picture of the light alone.
    @location(5) @interpolate(flat) veiled: f32,
};

// The quad's second instance draws the picture the adapting field takes the
// view's luminance from. Its footprint is that picture's texel, by its longer
// side, so that waves, glint and ground finer than that count by their average.
@vertex
fn vertex(input: VertexInput, @builtin(instance_index) instance: u32) -> VertexOutput {
    return view_vertex(input, instance);
}

fn view_vertex(input: VertexInput, instance: u32) -> VertexOutput {
    var output: VertexOutput;
    output.position = vec4<f32>(input.position, 0.0, 1.0);
    output.color = input.color;
    output.world_position_m = scene.camera_and_view_m.xy
        + 0.5 * input.position * scene.camera_and_view_m.zw;
    output.is_terrain = input.is_terrain;
    let css_view_height_px = scene.css_view_height_px;
    output.css_position_px = (vec2<f32>(0.5, -0.5) * input.position + 0.5) * vec2<f32>(
        css_view_height_px * scene.camera_and_view_m.z / scene.camera_and_view_m.w,
        css_view_height_px,
    );
    output.pixel_footprint_m = scene.world_phases_and_pixel_footprint_m.w;
    output.veiled = 1.0;
    if instance == 1u {
        output.pixel_footprint_m =
            max(scene.camera_and_view_m.z, scene.camera_and_view_m.w) / f32(ILLUMINATION_TEXELS);
        output.veiled = 0.0;
    } else if instance == 2u {
        output.veiled = -1.0;
    }
    return output;
}
