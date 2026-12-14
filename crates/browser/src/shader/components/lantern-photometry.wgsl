fn lantern_irradiance_lux(delta_m: vec3<f32>, radius_m: f32, intensity_cd: f32) -> f32 {
    // Outside a spherical emitter E=I/r² on a plane facing its centre.
    // The surface value bounds receivers intersecting its finite luminous volume.
    return intensity_cd / max(dot(delta_m, delta_m), radius_m * radius_m);
}
