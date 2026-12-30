struct PlaygroundSceneFragment {
    @location(0) color: vec4<f32>,
    @location(1) surface_height_m: f32,
    @location(2) luminance: vec4<f32>,
};

@fragment
fn fragment_playground_vision(input: VertexOutput) -> PlaygroundSceneFragment {
    let initialized = initialize_playground_scene_from_environment_fields(input);
    var color = final_scene_color(initialized.input, initialized.atmosphere, initialized.surface_circle_position, false);
    color = vec4<f32>(mix(color.rgb, seen_through_air(color.rgb, input.css_position_px), input.veiled), color.a);
    let adaptation = field_adaptation(input.css_position_px);
    return PlaygroundSceneFragment(
        vec4<f32>(tone_map_scene_color(color.rgb, adaptation, input.css_position_px), color.a),
        drawn_surface_height_m,
        vision_auxiliary(color.rgb, color.a),
    );
}

@fragment
fn fragment_playground_scene(input: VertexOutput) -> PlaygroundSceneFragment {
    let initialized = initialize_playground_scene_from_environment_fields(input);
    var color = final_scene_color(
        initialized.input,
        initialized.atmosphere,
        initialized.surface_circle_position,
        false,
    );
    color = vec4<f32>(mix(color.rgb, seen_through_air(color.rgb, input.css_position_px), input.veiled), color.a);
    let adaptation = field_adaptation(input.css_position_px);
    var displayed = tone_map_scene_color(color.rgb, adaptation, input.css_position_px);
    if occluder_field_inspection_mode() == 1u {
        displayed = occluder_field_inspection_grids(input.position.xy);
    } else if occluder_field_inspection_mode() == 2u && occluder_field_lookups_outside {
        displayed = vec3<f32>(1.0, 0.0, 1.0);
    }
    return PlaygroundSceneFragment(
        vec4<f32>(encode_display_color(displayed), color.a),
        drawn_surface_height_m,
        vision_auxiliary(color.rgb, color.a),
    );
}

// The composition with every surface a matte 50% grey under the light the
// eye adapts to there, shown through the eye.
@fragment
fn fragment_playground_neutral_scene(input: VertexOutput) -> PlaygroundSceneFragment {
    let initialized = initialize_playground_scene_from_environment_fields(input);
    let light = scene_illumination(
        initialized.input.world_position_m,
        initialized.atmosphere,
        initialized.surface_circle_position,
    );
    let adaptation = field_adaptation(input.css_position_px);
    let grey = 0.5 * light;
    let color = mix(grey, seen_through_air(grey, input.css_position_px), input.veiled);
    return PlaygroundSceneFragment(
        vec4<f32>(encode_display_color(tone_map_scene_color(color, adaptation, input.css_position_px)), 1.0),
        drawn_surface_height_m,
        vision_auxiliary(color, 1.0),
    );
}

@fragment
fn fragment_playground_illumination(input: VertexOutput) -> IlluminationFragment {
    let initialized = initialize_playground_scene_from_environment_fields(input);
    return illumination_fragment(
        initialized.input,
        initialized.atmosphere,
        scene_illumination(
            initialized.input.world_position_m,
            initialized.atmosphere,
            initialized.surface_circle_position,
        ),
    );
}
