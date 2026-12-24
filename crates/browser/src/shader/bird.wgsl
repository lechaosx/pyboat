// Birds take the boats' light and eye response, drawn after boat-sprite.wgsl.

struct BirdOutput {
    @builtin(position) position: vec4<f32>,
    // Position from the view centre, then height above mean sea level.
    @location(0) position_m: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
    @location(3) cover: f32,
    @location(4) @interpolate(linear) css_position_px: vec2<f32>,
};

@vertex
fn vertex_bird(
    @location(0) position_m: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo: vec3<f32>,
    @location(3) cover: f32,
) -> BirdOutput {
    let scale = 1.0 - position_m.z / scene.drone_camera.x;
    let clip = 2.0 * position_m.xy / scene.camera_and_view_m.zw;
    let css_view_height_px = scene.css_view_height_px;
    return BirdOutput(
        vec4<f32>(clip, 0.5 * scale, scale),
        position_m,
        normal,
        albedo,
        cover,
        (vec2<f32>(0.5, -0.5) * clip / scale + 0.5) * vec2<f32>(
            css_view_height_px * scene.camera_and_view_m.z / scene.camera_and_view_m.w,
            css_view_height_px,
        ),
    );
}

// The bird's light, before the eye's response.
fn bird_stimulus(input: BirdOutput) -> vec3<f32> {
    // A bird's own shadow never falls on its upper side.
    let light = boat_illumination(
        input.position_m, boat_light(input.position_m), normalize(input.normal), 1.0,
    );
    return seen_through_air(input.albedo * light, input.css_position_px);
}

fn bird_color(input: BirdOutput, stimulus: vec3<f32>) -> vec4<f32> {
    let color = encode_display_color(tone_map_scene_color(
        stimulus, field_adaptation(input.css_position_px), input.css_position_px,
    ));
    return vec4<f32>(color * input.cover, input.cover);
}

struct VisionBird {
    @location(0) color: vec4<f32>,
    @location(1) auxiliary: vec4<f32>,
};

@fragment
fn fragment_bird_vision(input: BirdOutput) -> VisionBird {
    let stimulus = bird_stimulus(input);
    let luminance = vision_auxiliary(stimulus, 1.0).rg;
    return VisionBird(
        bird_color(input, stimulus),
        vec4<f32>(luminance * input.cover, 0.0, input.cover),
    );
}

@fragment
fn fragment_bird(input: BirdOutput) -> @location(0) vec4<f32> {
    return bird_color(input, bird_stimulus(input));
}
