// The `bright` trial of web/src/trials.ts: daylight that looks as bright on a
// screen as people remember it. bright_trial.rs switches it on for a whole page.
// False folds away when pipelines are compiled.
override BRIGHT_TRIAL: bool = false;

// Luminance of a 20% grey on a screen whose white has the 203 cd/m² of
// ITU-R BT.2408.
const BRIGHT_TRIAL_SCREEN_GREY_CD_M2: f32 = 0.2 * 203.0;

// How much brighter the picture is drawn by day. CIECAM16 (CIE 248:2022)
// multiplies its brightness and colourfulness by the fourth root of F_L, which
// by day grows with the cube root of the light, so daylight looks this much
// brighter than the same shades on a screen: 1.54 under a zenith Sun, 1.32 at
// 0.16 of its light, as under thick cloud, and 1 from 640 lux down, about
// sunset, where the scene is as dim as the screen. Compromise: as bright as the
// model has it would take several times more luminance, which leaves a screen no
// room for the shades of white things.
fn bright_trial_gain(adaptation: EyeAdaptation) -> f32 {
    return pow(max(adaptation.state.y / BRIGHT_TRIAL_SCREEN_GREY_CD_M2, 1.0), 1.0 / 12.0);
}

// `tone_map_exposed_color` for a picture drawn brighter. The shoulder begins
// lower by the same factor, so that white in full sun shows as it does without
// the trial on a screen that ends at white; on an HDR screen it shows up to 1.4
// times as bright. Compromise: on a screen that ends at white, shades between
// light grey and white move closer together.
fn bright_trial_tone_map(exposed: vec3<f32>, adaptation: EyeAdaptation) -> vec3<f32> {
    let gain = bright_trial_gain(adaptation);
    let shoulder = TONE_MAP_SHOULDER / gain;
    let maximum = gain * max(exposed.r, max(exposed.g, exposed.b));
    if maximum <= shoulder {
        return gain * exposed;
    }
    let range = scene.exposure_and_output.y - shoulder;
    let compressed = shoulder + range * (1.0 - exp(-(maximum - shoulder) / range));
    return exposed * (gain * compressed / maximum);
}
