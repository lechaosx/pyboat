@group(0) @binding(31) var wake_field: texture_2d<f32>;
@group(0) @binding(32) var wake_field_sampler: sampler;

// Fresh foam's reflectance, about 0.55 and grey across the visible
// (Whitlock, Bartlett and Gurganus 1982, Geophys. Res. Lett. 9).
const WAKE_FOAM_ALBEDO: f32 = 0.55;
// Foam stands about this thick when fresh, within Reul and Chapron's (2003,
// J. Geophys. Res. 108) 1–4 cm. Compromise: aging foam keeps it.
const WAKE_FOAM_HEIGHT_M: f32 = 0.02;
// Keep synchronized with `FOAM_SHADOW_REACH_M` in wake.rs.
const WAKE_FOAM_SHADOW_REACH_M: f32 = 0.12;

// The share of the water's surface `offset_m` from the view centre that the
// boats' white water covers.
fn wake_foam_cover(offset_m: vec2<f32>) -> f32 {
    let field = boat_shadow_frame.wake;
    let drawn = field.z != 0.0;
    if !drawn && !EVALUATE_ALL_BRANCHES {
        return 0.0;
    }
    let uv = (offset_m - field.xy) * field.zw;
    let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let cover = textureSampleLevel(wake_field, wake_field_sampler, uv, 0.0).r;
    return select(0.0, cover, drawn && inside);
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
// `sunward_cover` covered `sunward_m` toward the Sun. The foam is lit like
// land on the water's surface `surface`, its sides rising and falling with
// its cover toward the Sun, and it takes the boats' shadow `sun_boat_shadow`
// on the Sun's beam. It hides the water beneath it. Compromise: its sides
// face only the Sun, so the Moon lights its top alone.
fn wake_foam_light_response(
    water: SurfaceLightResponse,
    cover: f32,
    sunward_cover: f32,
    sunward_m: vec2<f32>,
    surface: TerrainSurface,
    direct_light: CelestialReceiverLight,
    normal_light: vec2<f32>,
    sun_boat_shadow: f32,
) -> SurfaceLightResponse {
    let reach_m = length(sunward_m);
    let side = select(
        vec2<f32>(0.0),
        sunward_m * (WAKE_FOAM_HEIGHT_M * (sunward_cover - cover) / (reach_m * reach_m)),
        reach_m > 1.0e-3,
    );
    let relief = landform_light_grade(
        surface.detail_gradient + side,
        surface.unresolved_slope,
        direct_light,
        vec2<f32>(1.0),
    );
    let diffuse = vec3<f32>(WAKE_FOAM_ALBEDO * relief.x);
    return SurfaceLightResponse(
        mix(water.clear_sky, diffuse, cover),
        mix(water.canopy, diffuse, cover),
        mix(water.bounce, diffuse, cover),
        mix(water.sun, vec3<f32>(WAKE_FOAM_ALBEDO * relief.y * normal_light.x * sun_boat_shadow), cover),
        mix(water.moon, vec3<f32>(WAKE_FOAM_ALBEDO * relief.z * normal_light.y), cover),
    );
}
