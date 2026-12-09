fn lightning_delta_m(position_m: vec2<f32>, source: vec4<f32>) -> vec2<f32> {
    var delta = source.xy - camera_relative_position_m(position_m);
    delta.x -= round(delta.x / scene.world_size_m.x) * scene.world_size_m.x;
    return delta;
}

// A blocker at fraction t of the finite ray hides receivers below
// (blocker_height - t * source_height) / (1 - t).
fn finite_lightning_horizon(position_m: vec2<f32>, source: vec4<f32>) -> f32 {
    let delta = lightning_delta_m(position_m, source);
    let reach_m = length(delta);
    if reach_m < 1.0 {
        return LANDFORM_UNSHADOWED_HEIGHT_M;
    }
    let direction = delta / reach_m;
    var horizon_m = LANDFORM_UNSHADOWED_HEIGHT_M;
    let highest_blocker_m = 252.0 * TERRAIN_ELEVATION_SCALE;
    let last_fraction = min((highest_blocker_m + 5.0) / (source.z + 5.0), 1.0);
    let blocker_reach_m = reach_m * last_fraction;
    var distance_m = min(LANDFORM_HORIZON_STEP_M, blocker_reach_m);
    for (var step = 0u; step < LANDFORM_HORIZON_MAX_STEPS; step++) {
        if distance_m >= reach_m { break; }
        let fraction = distance_m / reach_m;
        let blocker_m = sampled_broad_landform_elevation_m(position_m + direction * distance_m);
        horizon_m = max(horizon_m, (blocker_m - fraction * source.z) / (1.0 - fraction));
        if distance_m >= blocker_reach_m { break; }
        distance_m = min(blocker_reach_m, distance_m + max(LANDFORM_HORIZON_STEP_M, LANDFORM_HORIZON_STEP_RATIO * distance_m));
    }
    return horizon_m;
}

const LIGHTNING_COLOR: vec3<f32> = vec3<f32>(0.85, 0.92, 1.0);

// Cloud water scatters a flash's light hundreds of times but hardly absorbs
// it, so the light diffuses through the cloud (Thomason & Krider 1982, J.
// Atmos. Sci. 39, 2051) and leaves through the base below. Flashes begin
// near the storm's main negative charge, close to the -15 °C level 6-7 km up
// (Krehbiel 1986, The Earth's Electrical Environment, 90), so about 4 km
// above a base at the source's 2 km. Storms reach 10-15 km (Stull 2017,
// Practical Meteorology, ch. 14), and light diffusing through a cloud that
// absorbs nothing from a fraction f of the way from base to top leaves the
// base in a share of about 1 - f: 0.5-0.7, so the base sends down half.
// Diffusing from a depth D, it leaves in proportion to D / (D² + r²)^(3/2)
// at a distance r along the base (Farrell et al. 1992, Med. Phys. 19, 879),
// which falls to half at r = D √(2^(2/3) - 1).
// Compromises: the whole flash leaves through the base as this in-cloud light
// does, where a return stroke's channel below the base lights the sea
// directly and the base returns most of its upward light, nearly doubling
// what the sea gets; and the base glows diffusely in proportion to
// (1 - r²/R²)², meeting zero with zero slope at R, whose light has a closed
// form. It falls to half at R √(1 - 2^(-1/2)), so R matches the diffused
// glow's half width, but it fades to nothing where the diffused glow keeps a
// long tail.
const LIGHTNING_FLASH_DEPTH_M: f32 = 4000.0;
const LIGHTNING_GLOW_RADIUS_M: f32 = LIGHTNING_FLASH_DEPTH_M
    * sqrt((pow(2.0, 2.0 / 3.0) - 1.0) / (1.0 - sqrt(0.5)));

// The light of the flashes' glowing cloud bases at `receiver`: x, the scene
// light on level ground; y, the light a level surface facing back along
// `mirrored` would take from a glow filling its view: the exitance of the base
// where the ray meets it.
fn lightning_glow(receiver: CelestialReceiverLight, mirrored: vec3<f32>) -> vec2<f32> {
    let radius_squared = LIGHTNING_GLOW_RADIUS_M * LIGHTNING_GLOW_RADIUS_M;
    var glow = vec2<f32>(0.0);
    for (var index = 0u; index < 4u; index++) {
        let source = scene.lightning_sources[index];
        if source.w > 0.0 || EVALUATE_ALL_BRANCHES {
            let offset = lightning_delta_m(receiver.position_m, source);
            let depth_m = source.z - receiver.height_m;
            let depth_squared = depth_m * depth_m;
            // Half the flash's light, 2π times its intensity, over the
            // profile's πR²/3: the exitance at its centre.
            let exitance = 6.0 * source.w / radius_squared;
            // Integrating the profile's light on a level receiver over the
            // base gives E = exitance ((2k(x + 2) - 4x² - 6x) ln(1 + x) - 4kx
            // + x³ + 6x²) / k²x, with k = R²/h², h its depth, ρ its offset,
            // x = (q - a) / 2h², a = ρ² + h² - R² and q = √(a² + 4h²R²); q - a
            // is rearranged where the difference would cancel. Below x = 0.1
            // the terms cancel down to the leading x³, so their Taylor series
            // through x⁶ stands in there, with an error of order x⁷.
            let excess = dot(offset, offset) + depth_squared - radius_squared;
            let spread = 4.0 * depth_squared * radius_squared;
            let root = sqrt(excess * excess + spread);
            let x = 0.5 * select(root - excess, spread / (root + excess), excess > 0.0) / depth_squared;
            let k = radius_squared / depth_squared;
            let near = ((2.0 * k * (x + 2.0) - 4.0 * x * x - 6.0 * x) * log(1.0 + x)
                - 4.0 * k * x + x * x * x + 6.0 * x * x) / (k * k * x);
            let far = x * x / (k * k) * (k / 3.0 + x * (-k / 3.0 + x * (0.3 * k + 1.0 / 6.0
                + x * (-(4.0 / 15.0 * k + 0.2) + x * (5.0 / 21.0 * k + 0.2)))));
            let light = select(near, far, x < 0.1);
            let from_centre = offset - mirrored.xy * depth_m / mirrored.z;
            let rim = max(1.0 - dot(from_centre, from_centre) / radius_squared, 0.0);
            let mirror = select(0.0, rim * rim, mirrored.z > 0.0);
            // An unlit row, evaluated only when every branch is forced, has no
            // height, so its terms may not be finite.
            glow += select(vec2<f32>(0.0), exitance * vec2<f32>(light, mirror), source.w > 0.0);
        }
    }
    return glow;
}

// Compromise: boats take the glow by an isotropic sky's view factor, as they
// take the sky's light.
fn lightning_matte_light(receiver: CelestialReceiverLight, normal: vec3<f32>) -> vec3<f32> {
    return LIGHTNING_COLOR * lightning_glow(receiver, vec3<f32>(0.0, 0.0, -1.0)).x
        * (0.5 + 0.5 * normal.z);
}
