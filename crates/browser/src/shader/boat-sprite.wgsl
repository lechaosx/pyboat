@group(1) @binding(0) var boat_texture: texture_2d<f32>;
@group(1) @binding(1) var boat_sampler: sampler;
// The height above mean sea level of the surface each scene pixel shows,
// which the scene pass writes beside its colour.
@group(2) @binding(0) var surface_height: texture_2d<f32>;
struct BoatTarget {
    clip_scale_offset: vec4<f32>,
    origin_and_size_px: vec4<f32>,
};
@group(2) @binding(2) var<uniform> boat_target: BoatTarget;
@group(2) @binding(3) var sail_depth: texture_depth_multisampled_2d;
override IS_SAIL: bool = false;

struct BoatVertexInput {
    // Offset from the view centre, then height above mean sea level.
    @location(0) position_m: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) coverage_or_projected_sheer_m: f32,
    @location(3) foundering: vec2<f32>,
};

struct BoatSpriteOutput {
    // Equal-depth passes require the same clip positions across pipelines.
    @invariant @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) coverage: f32,
    // Position in CSS pixels from the top left, independent of render resolution.
    @location(2) @interpolate(linear) css_position_px: vec2<f32>,
    // The sea-level offset from the view centre seen through the fragment, then
    // the projected sheer.
    @location(3) @interpolate(linear) view_offset_and_sheer_m: vec3<f32>,
    @location(4) world_position_m: vec3<f32>,
    // The share of a foundering wreck still drawn; above one afloat.
    @location(5) @interpolate(flat) remaining: f32,
    // `BoatLight`, which changes too little over a boat to be worked out in
    // every pixel, so its corners do it. The shadows stay with the pixels.
    @location(6) sun: vec4<f32>,
    @location(7) moon: vec4<f32>,
    @location(8) sky_light: vec4<f32>,
    @location(9) sun_light: vec4<f32>,
    @location(10) moon_light: vec4<f32>,
};

// Projection and lighting retain the full view's coordinates when the boat
// attachments cover only the occupied rectangle.
@vertex
fn vertex_boat_sprite(input: BoatVertexInput) -> BoatSpriteOutput {
    var output: BoatSpriteOutput;
    var point = input.position_m;
    if input.color.z < -2.5 {
        let view = normalize(vec3<f32>(-point.xy, scene.drone_camera.x - point.z));
        let right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), view));
        let up = cross(view, right);
        point += LANTERN_RADIUS_M * (right * input.color.x + up * input.color.y);
    }
    let scale = 1.0 - point.z / scene.drone_camera.x;
    let clip_xy = (point.xy / scene.camera_and_view_m.zw) * 2.0;
    output.position = vec4<f32>(
        clip_xy * boat_target.clip_scale_offset.xy + scale * boat_target.clip_scale_offset.zw,
        scale - scene.drone_camera.y, scale,
    );
    output.color = input.color;
    let hull = input.color.z >= 0.0;
    output.coverage = select(input.coverage_or_projected_sheer_m, 1.0, hull);
    output.view_offset_and_sheer_m = vec3<f32>(
        point.xy / scale,
        select(0.0, input.coverage_or_projected_sheer_m, hull),
    );
    let css_view_height_px = scene.css_view_height_px;
    output.css_position_px = (vec2<f32>(0.5, -0.5) * clip_xy / scale + 0.5) * vec2<f32>(
        css_view_height_px * scene.camera_and_view_m.z / scene.camera_and_view_m.w,
        css_view_height_px,
    );
    output.world_position_m = point;
    output.remaining = input.foundering.y;
    let light = boat_light(point);
    output.sun = light.sun;
    output.moon = light.moon;
    output.sky_light = light.sky_light;
    output.sun_light = light.sun_light;
    output.moon_light = light.moon_light;
    return output;
}

// Looking straight down, the camera sees a higher point on any eye ray
// before a lower one, so a fragment lies behind the surface the scene shows
// through it by the depth this returns, where positive. The occlusion edge
// has the scene's resolution.
fn depth_below_surface_m(input: BoatSpriteOutput) -> f32 {
    let view = vec2<f32>(0.5) + vec2<f32>(1.0, -1.0) * input.view_offset_and_sheer_m.xy / scene.camera_and_view_m.zw;
    let size = vec2<i32>(textureDimensions(surface_height));
    let texel = clamp(vec2<i32>(floor(view * vec2<f32>(size))), vec2<i32>(0), size - 1);
    var height_m = input.world_position_m.z;
    if input.color.z >= 0.0 {
        let projected_sheer_m = input.view_offset_and_sheer_m.z;
        height_m = projected_sheer_m / (1.0 + projected_sheer_m / scene.drone_camera.x);
    }
    return textureLoad(surface_height, texel, 0).r - height_m;
}

// The share of a wreck's light that `depth_m` of water leaves on the way down
// to it and back up, for white in each channel.
// Compromises: laid over the finished water, the wreck also dims the sky's
// reflection above it; and the water holds none of the sediment that waves
// stir near a coast.
fn wreck_light_through_water(depth_m: f32) -> vec3<f32> {
    let attenuation = water_optics(SEAWATER_OPTICS).attenuation;
    let per_m = WATER_BANDS_TO_RGB_LOW * attenuation.low + WATER_BANDS_TO_RGB_HIGH * attenuation.high;
    return exp(-per_m * depth_m * (1.0 / WATER_DIFFUSE_COSINE + 1.0));
}

// Whether each pixel of a boat works out its own light instead of taking its
// corners'.
override LIGHT_EVERY_PIXEL: bool = false;

// The light at a place without the shadows.
struct BoatLight {
    // The Sun's direction and `sun_amount`, then the Moon's.
    sun: vec4<f32>,
    moon: vec4<f32>,
    // The diffuse light from all around, then `moon_cloud_shadow_weight`.
    sky_light: vec4<f32>,
    // Each beam's light on a surface facing it, then the share the clouds pass
    // on average over the region.
    sun_light: vec4<f32>,
    moon_light: vec4<f32>,
};

// The light at `position_m` from the view centre.
fn boat_light(position_m: vec3<f32>) -> BoatLight {
    surface_position_m = canonical_world_position(scene.camera_and_view_m.xy + position_m.xy);
    tuning = production_tuning();
    let fields = environment_field_sample(surface_position_m);
    surface_cloud_weather = cloud_weather_field_from_environment_fields(surface_position_m, fields).weather;
    initialize_celestial_lighting();
    local_aerosol_optical_depth = local_aerosol_optical_depth_at(surface_cloud_weather);
    regional_aerosol_optical_depth = regional_aerosol_optical_depth_at(surface_cloud_weather.regional);
    let receiver = celestial_receiver_light_at_height(position_m.z);
    let light = surface_light_at(regional_canopy_conditions(surface_cloud_weather), receiver);
    let split = light.ambient.split;
    let bounce = sampled_ground_bounce_conditions(surface_position_m);
    let beam_transmittance = bounce.cumulus_beam_transmittance * light.ambient.beam_transmittance;
    let diffuse = surface_diffuse_light(light, beam_transmittance, bounce, vec4<f32>(1.0));
    return BoatLight(
        vec4<f32>(receiver.sun_direction, receiver.sun_amount),
        vec4<f32>(receiver.moon_direction, receiver.moon_amount),
        vec4<f32>(diffuse.clear_sky + diffuse.canopy + diffuse.bounce, moon_cloud_shadow_weight(receiver, light.ambient)),
        vec4<f32>(split.normal.x * light.sun_color, beam_transmittance.x),
        vec4<f32>(split.normal.y * light.moon_color, beam_transmittance.y),
    );
}

// The lamps' part of `boat_illumination`, for `night_trial_lamplit_adaptation`.
var<private> boat_lamplight: vec3<f32>;

// The light on a surface at `position_m` from the view centre that faces
// `normal`, in the `light` there, where the birds leave `bird_shadow` of the
// Sun's beam.
fn boat_illumination(position_m: vec3<f32>, light: BoatLight, normal: vec3<f32>, bird_shadow: f32) -> vec3<f32> {
    boat_shadow_receiver_normal = normal;
    surface_position_m = canonical_world_position(scene.camera_and_view_m.xy + position_m.xy);
    surface_view_offset_m = position_m.xy;
    visual_pixel_footprint_m = scene.world_phases_and_pixel_footprint_m.w;
    tuning = production_tuning();
    landscape_visibility = vec4<f32>(1.0);
    let receiver = CelestialReceiverLight(
        surface_position_m,
        position_m.z,
        earth_horizon_z_at_height(position_m.z),
        light.sun.xyz,
        light.moon.xyz,
        // An eclipse is already in `light`.
        0.0,
        light.sun.w,
        light.moon.w,
    );
    let receiver_m = vec3<f32>(camera_relative_position_m(receiver.position_m), receiver.height_m);
    let shadow = landform_shadow_transmittance(receiver)
        * vec2<f32>(
            boat_shadow_transmittance(receiver_m, 0u) * bird_shadow,
            boat_shadow_transmittance(receiver_m, 1u),
        )
        * surface_cloud_shadows(
            receiver, vec2<f32>(light.sun_light.w, light.moon_light.w), light.sky_light.w, 1.0,
        );
    boat_lamplight = lantern_matte_light(receiver, normal);
    return (0.5 + 0.5 * normal.z) * light.sky_light.xyz
        + shadow.x * max(dot(normal, receiver.sun_direction), 0.0) * light.sun_light.xyz
        + shadow.y * max(dot(normal, receiver.moon_direction), 0.0) * light.moon_light.xyz
        + lightning_matte_light(receiver, normal) + boat_lamplight;
}

struct SailDepth {
    @builtin(frag_depth) depth: f32,
    @builtin(sample_mask) coverage: u32,
};

@fragment
fn fragment_sail_depth(input: BoatSpriteOutput, @builtin(sample_index) sample_index: u32) -> SailDepth {
    if textureSample(boat_texture, boat_sampler, input.color.xy).a * input.coverage <= 0.0 {
        discard;
    }
    // Store the shader's per-sample depth so the colour pass compares the
    // same arithmetic rather than the rasterizer's rounded depth interpolation.
    return SailDepth(input.position.z, 1u << sample_index);
}

struct BoatFragment {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) coverage: u32,
};

var<private> boat_vision_auxiliary: vec4<f32>;
struct VisionBoatFragment {
    @location(0) color: vec4<f32>,
    @location(1) auxiliary: vec4<f32>,
    @builtin(sample_mask) coverage: u32,
};

@fragment
fn fragment_boat_vision(input: BoatSpriteOutput, @builtin(front_facing) front_facing: bool) -> VisionBoatFragment {
    let output = shade_boat_sprite(input, front_facing, 0u);
    return VisionBoatFragment(output.color, boat_vision_auxiliary, output.coverage);
}

@fragment
fn fragment_sail_vision(input: BoatSpriteOutput, @builtin(front_facing) front_facing: bool, @builtin(sample_index) sample_index: u32) -> VisionBoatFragment {
    let output = shade_boat_sprite(input, front_facing, sample_index);
    return VisionBoatFragment(output.color, boat_vision_auxiliary, output.coverage);
}

// Compromise: a matt colour between that of clear shallows and the sky they
// mirror, since the sea's own shader draws only the sea.
const BILGE_WATER = vec4<f32>(0.03, 0.12, 0.14, 1.0);

fn shade_boat_sprite(
    input: BoatSpriteOutput,
    front_facing: bool,
    sample_index: u32,
) -> BoatFragment {
    let cross_normal = normalize(cross(dpdy(input.world_position_m), dpdx(input.world_position_m)));
    let view = vec3<f32>(-input.world_position_m.xy, scene.drone_camera.x - input.world_position_m.z);
    let normal = select(cross_normal, -cross_normal, dot(cross_normal, view) < 0.0);
    let paint = textureSample(boat_texture, boat_sampler, input.color.xy);
    // Perspective interpolation can round a constant shade across its exact value.
    let fixture = input.color.z < -1.5;
    let flame = input.color.z < -2.5;
    let bilge = fixture && input.color.z > -1.9;
    let texel = select(paint, select(vec4<f32>(0.12, 0.10, 0.08, 1.0), BILGE_WATER, bilge), fixture);
    if flame && dot(input.color.xy, input.color.xy) > 1.0 { discard; }
    let depth_m = depth_below_surface_m(input);
    let foundering = input.remaining <= 1.0;
    if depth_m > 0.0 && !foundering {
        discard;
    }
    if IS_SAIL && input.position.z != textureLoad(sail_depth, vec2<i32>(input.position.xy), i32(sample_index)) {
        discard;
    }
    // Negative state carries cloth shading; nonnegative state carries hull damage.
    var color = texel.rgb / max(texel.a, 1e-6);
    if input.color.z < 0.0 {
        color *= select(-input.color.z, 1.0, fixture);
        if IS_SAIL {
            let height = clamp((1404.0 - input.color.y * 1536.0) / (1404.0 - 985.0), 0.0, 1.0);
            color *= mix(0.3, 1.0, height);
            if !front_facing {
                color *= vec3<f32>(0.8, 0.12, 0.08);
            }
        }
    } else if input.color.z > 1.5 {
        color = mix(color, vec3<f32>(0.8, 0.12, 0.05), 0.65);
    } else if input.color.z > 0.5 {
        let gray = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
        color = mix(color, vec3<f32>(gray), 0.7) * 0.65;
    }
    var adaptation = field_adaptation(input.css_position_px);
    var stimulus: vec3<f32>;
    if flame {
        stimulus = LANTERN_COLOR * (-input.color.z - 3.0);
    } else {
        var light = BoatLight(input.sun, input.moon, input.sky_light, input.sun_light, input.moon_light);
        if LIGHT_EVERY_PIXEL { light = boat_light(input.world_position_m); }
        stimulus = color * boat_illumination(
            input.world_position_m, light, normal, bird_shadow_transmittance(input.world_position_m),
        );
        if NIGHT_TRIAL { adaptation = night_trial_lamplit_adaptation(adaptation, boat_lamplight); }
    }
    var opacity = 1.0;
    if foundering {
        let through_water = wreck_light_through_water(max(depth_m, 0.0));
        // Blue carries farthest, so the others' further loss tints the wreck.
        opacity = through_water.b * input.remaining;
        stimulus *= through_water / through_water.b;
    }
    stimulus = seen_through_air(stimulus, input.css_position_px);
    if VISION_INTERMEDIATE {
        boat_vision_auxiliary = opacity * vision_auxiliary(stimulus, 1.0);
    }
    var output: BoatFragment;
    output.color = opacity * vec4<f32>(encode_display_color(tone_map_scene_color(
        stimulus, adaptation, input.css_position_px,
    )), 1.0);
    // Alpha describes filtered silhouette coverage. Retained samples are opaque;
    // applying alpha again when resolving would attenuate their edges twice.
    let samples = u32(round(clamp(texel.a * input.coverage, 0.0, 1.0) * 4.0));
    output.coverage = (1u << samples) - 1u;
    return output;
}

@fragment
fn fragment_boat_sprite(input: BoatSpriteOutput, @builtin(front_facing) front_facing: bool) -> BoatFragment {
    return shade_boat_sprite(input, front_facing, 0u);
}

@fragment
fn fragment_sail(input: BoatSpriteOutput, @builtin(front_facing) front_facing: bool, @builtin(sample_index) sample_index: u32) -> BoatFragment {
    return shade_boat_sprite(input, front_facing, sample_index);
}
