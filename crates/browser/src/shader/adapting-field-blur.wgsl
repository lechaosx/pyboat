@group(1) @binding(0)
var illumination: texture_2d<f32>;
// The field as the previous frame left it.
@group(1) @binding(1)
var previous_field: texture_2d<f32>;
// The luminance of the scene drawn at the illumination's texels, as
// `vision_auxiliary` writes it. Compromise: boats are drawn later, so it leaves
// them out although the illumination counts their lantern-lit decks. That only
// lowers the cones' background by night, when they add little to the picture.
@group(1) @binding(2)
var view_luminance: texture_2d<f32>;

// Time constant of chromatic adaptation, with which the adapting white eases
// toward the field's colour: 26 s completes 90% of it in about 60 s, as
// Fairchild and Reniff (1995, J. Opt. Soc. Am. A 12) measured at constant
// luminance. A compromise: one exponential stands in for their sum of two,
// whose fast phase of about a second completes much of the change at once.
const CHROMATIC_ADAPTATION_SECONDS: f32 = 26.0;

// Time constants of the rods' and the cones' neural adaptation, Pattanaik et
// al. (2000), §4.1.2.
const NEURAL_ADAPTATION_SECONDS: vec2<f32> = vec2<f32>(0.15, 0.08);

// Time constant with which the view's reflectance eases. Each receptor meets
// the mean of a view only over several looks around it, so the receptors' own
// speed would make the whole picture flicker with every glinting wave. The
// second is that of the fast phase of Fairchild and Reniff's adaptation.
// Compromise: they measured colour at constant luminance.
const VIEW_ADAPTATION_SECONDS: f32 = 1.0;

@vertex
fn fullscreen_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

// Stops of the view's mean illumination over the adapting field around each
// texel, and that mean's colour, the adapting white: an arithmetic mean of
// light, as CIE 159:2004 defines the adapting luminance as the field's mean
// luminance, and as light scattered within the eye adds. CIE gives the
// field's edge only approximately, so a Gaussian with the variance of its
// disc pools the light, renormalized over the part of the field the view
// covers. Adaptation is retinal, so each texel eases toward that target where
// it lies on the screen, wherever the view has moved.
@fragment
fn blur_adapting_field(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let aspect = scene.camera_and_view_m.z / scene.camera_and_view_m.w;
    let cell = vec2<u32>(u32(position.x) % ADAPTING_FIELD_TEXELS, u32(position.y));
    let uv = (vec2<f32>(cell) + 0.5) / f32(ADAPTING_FIELD_TEXELS);
    // A uniform disc of radius R has variance R²/4 along each axis.
    let sigma_view_heights = 0.5 * ADAPTING_FIELD_RADIUS_DEGREES / VIEW_HEIGHT_DEGREES;
    let exponent_scale = -0.5 / (sigma_view_heights * sigma_view_heights);
    var column_weights: array<f32, ILLUMINATION_TEXELS>;
    for (var column = 0u; column < ILLUMINATION_TEXELS; column++) {
        let offset = aspect * (uv.x - (f32(column) + 0.5) / f32(ILLUMINATION_TEXELS));
        column_weights[column] = exp(exponent_scale * offset * offset);
    }
    // The luminance the view returns, and that of its illumination.
    var view_light = vec2<f32>(0.0);
    var weighted_light = vec3<f32>(0.0);
    var total_weight = 0.0;
    for (var row = 0u; row < ILLUMINATION_TEXELS; row++) {
        let offset = uv.y - (f32(row) + 0.5) / f32(ILLUMINATION_TEXELS);
        let row_weight = exp(exponent_scale * offset * offset);
        var row_light = vec3<f32>(0.0);
        var row_total = 0.0;
        for (var column = 0u; column < ILLUMINATION_TEXELS; column++) {
            let texel = vec2<u32>(column, row);
            let light = textureLoad(illumination, texel, 0);
            view_light += vec2<f32>(
                dot(textureLoad(view_luminance, texel, 0).rg, vec2<f32>(1.0, 32768.0)) / SCENE_LUMINANCE_CD_M2,
                dot(light.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)),
            );
            row_light += column_weights[column] * light.rgb;
            row_total += column_weights[column];
        }
        weighted_light += row_weight * row_light;
        total_weight += row_weight * row_total;
    }
    let target_light = adapting_light(weighted_light / total_weight);
    let previous = textureLoad(previous_field, cell, 0);
    let previous_state = textureLoad(previous_field, cell + vec2<u32>(ADAPTING_FIELD_TEXELS, 0u), 0);
    let target_state = settled_eye_state(exp2(target_light.r), target_light.gba);
    let goal = target_state.xy;
    let seconds = scene.exposure_and_output.x;
    let neural = goal + (previous_state.xy - goal) * exp(-seconds / NEURAL_ADAPTATION_SECONDS);
    // Pattanaik et al. (2000), Eq.7: pigment regenerates and light bleaches it.
    // Figure6's J−K sign contradicts those meanings. Exact integration of
    // dB/dt=(1−B)/tau−B*G/c reproduces Eq.6 and avoids daylight Euler instability.
    let regeneration = 1.0 / vec2<f32>(400.0, 110.0);
    let rate = regeneration + goal / vec2<f32>(16.0, 2.2e8);
    let equilibrium = regeneration / rate;
    let pigment = equilibrium + (previous_state.zw - equilibrium) * exp(-seconds * rate);
    if u32(position.x) >= ADAPTING_FIELD_TEXELS {
        return vec4<f32>(neural, pigment);
    }
    let white = previous.gba + (target_light.gba - previous.gba)
        * (1.0 - exp(-seconds / CHROMATIC_ADAPTATION_SECONDS));
    // Neither light counts as darker than under full dark adaptation, a 20%
    // grey in starlight for the view.
    view_light = max(
        view_light / f32(ILLUMINATION_TEXELS * ILLUMINATION_TEXELS),
        vec2<f32>(0.2, 1.0) * NIGHT_SKY_LIGHT,
    );
    let reflectance = view_light.x / (0.2 * view_light.y);
    return vec4<f32>(reflectance + (previous.r - reflectance) * exp(-seconds / VIEW_ADAPTATION_SECONDS), white);
}
