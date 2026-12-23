fn lightning_delta_m(position_m: vec2<f32>, source: vec4<f32>) -> vec2<f32> {
    var delta = source.xy - camera_relative_position_m(position_m);
    delta.x -= round(delta.x / scene.world_size_m.x) * scene.world_size_m.x;
    return delta;
}

const LIGHTNING_COLOR: vec3<f32> = vec3<f32>(0.85, 0.92, 1.0);

// Cloud water scatters a flash's light hundreds of times but hardly absorbs
// it, so the light diffuses through the cloud (Thomason & Krider 1982, J.
// Atmos. Sci. 39, 2051) and leaves through the base below. Flashes begin
// near the storm's main negative charge, close to the -15 °C level 6-7 km up
// (Krehbiel 1986, The Earth's Electrical Environment, 90), here at 6 km, so
// their light sinks from there to the source's base. Storms reach 10-15 km
// (Stull 2017, Practical Meteorology, ch. 14), and light diffusing through a
// cloud that absorbs nothing from a fraction f of the way from base to top
// leaves the base in a share of about 1 - f: 0.4-0.6, so the base sends down
// half.
// Diffusing from a depth D, it leaves in proportion to D / (D² + r²)^(3/2)
// at a distance r along the base (Farrell et al. 1992, Med. Phys. 19, 879),
// just as a flash shining evenly through clear air would light a level surface
// D below it.
// Compromises: the whole flash leaves through the base as this in-cloud light
// does, where a return stroke's channel below the base lights the sea
// directly and the base returns most of its upward light, nearly doubling
// what the sea gets; the base goes on beyond the storm; and ground below the
// base takes the flash's light as if through clear air too, which is up to 7%
// less than the glowing base sends it from 264 m, the storms' median, and up to
// 15% less from 691 m, their highest.
const LIGHTNING_FLASH_HEIGHT_M: f32 = 6000.0;

fn flash_light(intensity: f32, height_m: f32, offset_m: vec2<f32>) -> f32 {
    let distance_squared = dot(offset_m, offset_m) + height_m * height_m;
    return intensity * height_m / (distance_squared * sqrt(distance_squared));
}

// The light of the flashes' glowing cloud bases at `receiver`: x, the scene
// light on level ground; y, the light a level surface facing back along
// `mirrored` would take from a glow filling its view: the exitance of the base
// where the ray meets it. Ground inside the cloud takes the glow around it.
fn lightning_glow(receiver: CelestialReceiverLight, mirrored: vec3<f32>) -> vec2<f32> {
    var glow = vec2<f32>(0.0);
    for (var index = 0u; index < 4u; index++) {
        let source = scene.lightning_sources[index];
        if source.w > 0.0 || EVALUATE_ALL_BRANCHES {
            let offset = lightning_delta_m(receiver.position_m, source);
            let base_m = max(source.z, receiver.height_m);
            let from_centre =
                offset - mirrored.xy * (base_m - receiver.height_m) / mirrored.z;
            let mirror = flash_light(source.w, LIGHTNING_FLASH_HEIGHT_M - base_m, from_centre);
            glow += vec2<f32>(
                flash_light(source.w, LIGHTNING_FLASH_HEIGHT_M - receiver.height_m, offset),
                select(0.0, mirror, mirrored.z > 0.0),
            );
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
