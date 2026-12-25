@group(0) @binding(31) var wake_field: texture_2d_array<f32>;
@group(0) @binding(32) var wake_field_sampler: sampler;

// Dense foam's reflectance, about 0.55 and grey across the visible
// (Whitlock, Bartlett and Gurganus 1982, Geophys. Res. Lett. 9).
const WAKE_FOAM_ALBEDO: f32 = 0.55;
// The film aged foam leaves reflects about 0.18, as thin foam does
// (Dierssen 2019, Front. Earth Sci. 7).
const WAKE_FILM_ALBEDO: f32 = 0.18;
// Foam scatters and barely absorbs, so in two-stream terms a film that
// reflects A passes 1 − A of the light crossing it; the water's light
// crosses it down and back up, so the film hides 1 − (1 − 0.18)² of it.
// Dense foam hides the water. Compromises: the film passes the water's
// glint as it passes its diffuse light, though its bubbles would spread
// the glint; and light reflected between film and water is left out, as
// the water returns only a few percent. Keep synchronized with
// wake-field.wgsl.
const WAKE_FILM_HIDING: f32 = 0.328;
// Dense foam stands about this thick, within Reul and Chapron's (2003,
// J. Geophys. Res. 108) 1–4 cm; the film lies flat. Compromise: dense foam
// keeps its height as it ages.
const WAKE_FOAM_HEIGHT_M: f32 = 0.02;
// Keep synchronized with `FOAM_SHADOW_REACH_M` in wake.rs.
const WAKE_FOAM_SHADOW_REACH_M: f32 = 0.12;

// The shares of the water's surface `offset_m` from the view centre that
// the boats' dense foam and film cover.
fn wake_foam_cover(offset_m: vec2<f32>) -> vec2<f32> {
    if SURF_TRIAL {
        return max(boat_wake_foam_cover(offset_m), surf_trial_foam_cover(offset_m));
    }
    return boat_wake_foam_cover(offset_m);
}

fn boat_wake_foam_cover(offset_m: vec2<f32>) -> vec2<f32> {
    let field = boat_shadow_frame.wake;
    let drawn = field.z != 0.0;
    if !drawn && !EVALUATE_ALL_BRANCHES {
        return vec2<f32>(0.0);
    }
    let uv = (offset_m - field.xy) * field.zw;
    // In the `surf` trial its surf has the other quarters of the layer.
    let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(select(1.0, 0.5, SURF_TRIAL)));
    let cover = textureSampleLevel(wake_field, wake_field_sampler, uv, 0, 0.0).rg;
    return select(vec2<f32>(0.0), cover, drawn && inside);
}

// The share of the water's light that foam covering `cover` hides.
fn wake_foam_hiding(cover: vec2<f32>) -> f32 {
    return cover.x + WAKE_FILM_HIDING * cover.y;
}

// The reflectance foam covering `cover` adds over the water.
fn wake_foam_white(cover: vec2<f32>) -> f32 {
    return WAKE_FOAM_ALBEDO * cover.x + WAKE_FILM_ALBEDO * cover.y;
}

// Where, from a point, the foam lies whose short shadow falls on it under a
// light from `direction`.
fn wake_foam_shadow_offset_m(direction: vec3<f32>) -> vec2<f32> {
    let horizontal = length(direction.xy);
    if direction.z <= 0.0 || horizontal == 0.0 {
        return vec2<f32>(0.0);
    }
    let reach_m = min(WAKE_FOAM_HEIGHT_M * horizontal / direction.z, WAKE_FOAM_SHADOW_REACH_M);
    return direction.xy / horizontal * reach_m;
}

// Water whose light `water` gives under foam covering `cover` of it, with
// `sunward_dense` covered by dense foam `sunward_m` toward the Sun. The foam
// is lit like land on the water's surface `surface`, its sides rising and
// falling with its dense cover toward the Sun, and it takes the boats'
// shadow `sun_boat_shadow` on the Sun's beam. Compromise: its sides face
// only the Sun, so the Moon lights its top alone.
fn wake_foam_light_response(
    water: SurfaceLightResponse,
    cover: vec2<f32>,
    sunward_dense: f32,
    sunward_m: vec2<f32>,
    surface: TerrainSurface,
    direct_light: CelestialReceiverLight,
    normal_light: vec2<f32>,
    sun_boat_shadow: f32,
) -> SurfaceLightResponse {
    let reach_m = length(sunward_m);
    let side = select(
        vec2<f32>(0.0),
        sunward_m * (WAKE_FOAM_HEIGHT_M * (sunward_dense - cover.x) / (reach_m * reach_m)),
        reach_m > 1.0e-3,
    );
    let relief = landform_light_grade(
        surface.detail_gradient + side,
        surface.unresolved_slope,
        direct_light,
        vec2<f32>(1.0),
    );
    let white = wake_foam_white(cover);
    let passes = 1.0 - wake_foam_hiding(cover);
    if SURF_TRIAL {
        let aerated = passes * surf_trial.aerated * SURF_TRIAL_AERATED_ALBEDO;
        let diffuse = vec3<f32>(white * relief.x) + aerated;
        return SurfaceLightResponse(
            water.clear_sky * passes + diffuse,
            water.canopy * passes + diffuse,
            water.bounce * passes + diffuse,
            water.sun * passes + (white * relief.y + aerated * max(direct_light.sun_direction.z, 0.0))
                * normal_light.x * sun_boat_shadow,
            water.moon * passes + (white * relief.z + aerated * max(direct_light.moon_direction.z, 0.0))
                * normal_light.y,
        );
    }
    let diffuse = vec3<f32>(white * relief.x);
    return SurfaceLightResponse(
        water.clear_sky * passes + diffuse,
        water.canopy * passes + diffuse,
        water.bounce * passes + diffuse,
        water.sun * passes + vec3<f32>(white * relief.y * normal_light.x * sun_boat_shadow),
        water.moon * passes + vec3<f32>(white * relief.z * normal_light.y),
    );
}
