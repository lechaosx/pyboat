// Compromise: a lamp's light fades to nothing here, a few boat lengths away,
// where little of it is left.
const NIGHT_TRIAL_LAMP_REACH_M: f32 = 7.0;
// Exponent on lamplight over the light around. Compromise: the eye adapts to
// the whole view, not to a pool of light, which would show as a white disc, so
// lamplight on water and ground is weakened before the eye sees it. What reads
// the scene's luminance, such as the eye's sharpness, gets the weakened light.
const NIGHT_TRIAL_GLOW: f32 = 0.6;
// Compromise, as above: what sand and ice return of a lamp levels off here, in
// what white returns of the light around, just below the display's white at night.
const NIGHT_TRIAL_BRIGHTEST: f32 = 4.0;
// Compromise: seawater takes the red out of lamplight and returns it green.
// This much of its own colour is left out, so that lamps look warm.
const NIGHT_TRIAL_WARM: f32 = 0.85;

// False in the small picture that adapting-field-blur.wgsl divides by the
// view's illumination, which leaves the lamps out. Compromise: rain and haze
// over the view, which follow from the two, don't glow around a lamp.
var<private> night_trial_shows_lamps: bool = true;

// The lamps' light on the drawn surface, in place of `lantern_scene_light`, to
// an eye adapted to the light `around`. Water returns it as it returns an even
// sky's light, by `diffuse`, so the bed shows in the shallows, and mirrors the
// lamp on the wave faces that carry it to the eye. Compromises: boats and land
// cast no shadow in it, so a lamp also lights the water that its own hull would
// darken, and the bed is lit as if it lay at the surface.
fn night_trial_lamp_light(
    receiver: CelestialReceiverLight,
    scene_surface: SceneSurface,
    diffuse: vec3<f32>,
    around: SurfaceLight,
    view: vec3<f32>,
) -> vec3<f32> {
    let position = vec3<f32>(camera_relative_position_m(receiver.position_m), receiver.height_m);
    let range = lantern_cell_range(position.xy);
    if lantern_frame.metadata.x == 0u || range.x == range.y { return vec3<f32>(0.0); }
    let water = !scene_surface.is_land;
    let gradient = scene_surface.surface.detail_gradient;
    let normal = normalize(vec3<f32>(-gradient - select(scene_surface.gradient, vec2<f32>(0.0), water), 1.0));
    let mirror = select(0.0, water_material_color_visibility().z, water);
    var body = max(diffuse - mirror * water_fresnel_reflectance(dot(view, normal)), vec3<f32>(0.0));
    if water { body = mix(body, vec3<f32>(dot(body, LUMINANCE_WEIGHTS)), NIGHT_TRIAL_WARM); }
    var facets = GlintFacets();
    if water { facets = glint_facets(scene_surface.surface, 1.0); }
    var light = 0.0;
    var returned = vec3<f32>(0.0);
    for (var entry = range.x; entry < range.y; entry++) {
        let source = lantern_frame.sources[lantern_cells[entry]].light;
        let delta = source.xyz - position;
        let squared = dot(delta, delta);
        let falloff = max(1.0 - squared / (NIGHT_TRIAL_LAMP_REACH_M * NIGHT_TRIAL_LAMP_REACH_M), 0.0);
        if falloff == 0.0 { continue; }
        let distance = sqrt(squared);
        let direction = delta / distance;
        let lux = source.w * falloff * falloff / squared;
        light += lux;
        returned += lux * body * max(dot(normal, direction), 0.0);
        if water {
            returned += lux * mirror * water_glint(view, direction, facets, sampled_water_slope_covariance,
                LANTERN_RADIUS_M / distance);
        }
    }
    if light == 0.0 { return vec3<f32>(0.0); }
    let ambient = around.ambient;
    let around_lux = ZENITH_DAYLIGHT_LUX * max(night_trial_darkest_light(), dot(LUMINANCE_WEIGHTS,
        ambient.split.diffuse_share * ambient.clear_sky + ambient.canopy + ambient.canopy_scattered
            + ambient.beam_transmittance.x * ambient.split.direct.x * around.sun_color
            + ambient.beam_transmittance.y * ambient.split.direct.y * around.moon_color));
    var shown = around_lux * (pow(1.0 + light / around_lux, NIGHT_TRIAL_GLOW) - 1.0) / light;
    let brightness = dot(returned, LUMINANCE_WEIGHTS) * shown / (around_lux * NIGHT_TRIAL_BRIGHTEST);
    shown /= sqrt(1.0 + brightness * brightness);
    return LANTERN_COLOR * returned * (shown / ZENITH_DAYLIGHT_LUX);
}
