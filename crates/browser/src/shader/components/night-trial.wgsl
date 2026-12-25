// The `night` trial of web/src/trials.ts: a night in which coasts, shoals and
// unlit boats can be made out. night_trial.rs switches it on for a whole page.
// False folds away when pipelines are compiled.
override NIGHT_TRIAL: bool = false;

// Compromise: on a screen in a lit room, the eye that vision.wgsl models shows
// starlight and most of a moonlit sea as black. The constants below are chosen
// by eye, against paintings and photographs of moonlit seas, so that a night
// stays dark and cool while a dark hull stands out from the water. A wreck,
// greyer and without lamps, stands out less, and hardly among the Moon's glints.

// The least light the eye adapts to, as a share of a clear moonless sky's:
// under cloud the eye keeps adapting.
const NIGHT_TRIAL_DARKEST: f32 = 0.1;
// What a 20% grey shows at least, of the display's white. It lies near the end
// of dusk's own brightness, so night is hardly darker than late dusk.
const NIGHT_TRIAL_GREY: f32 = 0.05;
// Exponent on what shows darker than that grey: gives the sea depth.
const NIGHT_TRIAL_CONTRAST: f32 = 1.15;
// Least exponent on colour, which the eye loses in the dark: wood stays brown.
const NIGHT_TRIAL_CHROMA: f32 = 0.6;
// The rods' grey takes this much of the blue that moonlight seems to have.
const NIGHT_TRIAL_TINT: f32 = 0.7;
// Least detail the eye resolves, in cycles per degree.
const NIGHT_TRIAL_ACUITY: f32 = 8.0;
// Exponent on lamplight over the light around by which the eye adapts to what
// a lamp lights: 0 blinds, 1 shows it as by day.
const NIGHT_TRIAL_LOCAL: f32 = 0.7;
// How far lamps light boats. Compromise: boats and land cast no shadow in it.
const NIGHT_TRIAL_REACH_M: f32 = 8.0;
// Radius of the glow that a cloud covering the whole sky makes of the Moon's
// disc. Compromise: `water_surface_response` mirrors the disc through a thin
// cloud as sharp as in clear air, which gives the waves the hard light of foil.
const NIGHT_TRIAL_MOON_HALO_RAD: f32 = 4.5;

// The least light the eye adapts to.
fn night_trial_darkest_light() -> f32 {
    return select(NIGHT_SKY_LIGHT, NIGHT_TRIAL_DARKEST * NIGHT_SKY_LIGHT, NIGHT_TRIAL);
}

// 1 up to `dark` and 0 from `bright` on, in lux, for the light an eye in
// `state` is adapted to.
fn night_trial_share(state: vec4<f32>, dark: f32, bright: f32) -> f32 {
    let lux = ZENITH_DAYLIGHT_LUX * state.y / DAYLIGHT_BACKGROUND_CD_M2;
    return 1.0 - smoothstep(log2(dark), log2(bright), log2(max(lux, 1e-6)));
}

// The rods' background, of the light falling on the scene. Rods that adapt to
// a dark view as well, as the cones do, show dark hulls against the sea. They
// begin by day, while cones still outweigh them: later in dusk it would brighten
// the picture again.
fn night_trial_rod_background(adaptation: EyeAdaptation) -> f32 {
    return pow(adaptation.view_reflectance, night_trial_share(adaptation.state, 30.0, 3e4));
}

// Factor on what the display shows of `luminance` (cd/m²) at night: more light
// and contrast, and a cooler colour where only the rods see.
fn night_trial_grade(display_luminance: f32, luminance: f32, state: vec4<f32>) -> vec3<f32> {
    // From moonlight to sunset.
    let share = night_trial_share(state, 0.3, 400.0);
    let response = dot(eye_response(state.xy, eye_sigmas(state.xy), receptor_amplitudes(state)), vec2<f32>(1.0));
    let grey = daylight_inverse(min(response, daylight_response(DAYLIGHT_BACKGROUND_CD_M2)));
    // Fog brighter than that grey needs less light to be made out.
    let shown = NIGHT_TRIAL_GREY / max(scene.fog_reflectance / 0.2, 1.0);
    let lift = pow(1.0 + pow(shown * SCENE_LUMINANCE_CD_M2 / grey, 3.0), 1.0 / 3.0);
    let contrast = pow(clamp(display_luminance / grey, 1e-3, 1.0), share * (NIGHT_TRIAL_CONTRAST - 1.0));
    let blue = vec3<f32>(0.62, 0.97, 1.7);
    let tint = mix(vec3<f32>(1.0), blue / dot(blue, vec3<f32>(0.2126, 0.7152, 0.0722)),
        NIGHT_TRIAL_TINT * share / (1.0 + luminance / 0.05));
    return lift * contrast * tint;
}

// The adaptation of an eye looking at a surface under `lamplight`, so that it
// shows its own shades instead of one white.
fn night_trial_lamplit_adaptation(adaptation: EyeAdaptation, lamplight: vec3<f32>) -> EyeAdaptation {
    let light = adaptation.state.y / DAYLIGHT_BACKGROUND_CD_M2;
    let own = light * pow(1.0 + dot(lamplight, vec3<f32>(0.2126, 0.7152, 0.0722)) / light, NIGHT_TRIAL_LOCAL);
    let state = adaptation.state * settled_eye_state(own, adaptation.white)
        / settled_eye_state(light, adaptation.white);
    return EyeAdaptation(adaptation.white, adaptation.view_reflectance, state);
}
