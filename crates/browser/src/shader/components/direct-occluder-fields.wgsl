// Direct evaluation sums every band per pixel.
fn wave_grid_bands() -> i32 {
    return 0;
}

fn wave_grid_sums(relative_m: vec2<f32>) -> WaveSums {
    return WaveSums(0.0, 0.0, vec2<f32>(0.0), vec2<f32>(0.0), vec3<f32>(0.0), vec2<f32>(0.0));
}

fn wave_grid_excursion_m(relative_m: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(0.0);
}

fn sampled_broad_landform_elevation_m(position_m: vec2<f32>) -> f32 {
    return broad_landform_elevation_m(position_m);
}

fn broad_landform_ceiling_m(position_m: vec2<f32>) -> f32 {
    return broad_landform_elevation_m(position_m);
}

// The landform layer texel's sea-level offset from the camera, then the broad
// landform's elevation there, which the layer would hold.
fn landform_texel_m(texel: vec2<u32>) -> vec3<f32> {
    let grid = scene.occluder_field_grid_m[LANDFORM_FIELD];
    let offset_m = grid.xy + vec2<f32>(texel) * grid.zw;
    let position_m = canonical_world_position(scene.camera_and_view_m.xy + offset_m);
    return vec3<f32>(offset_m, broad_landform_elevation_m(position_m));
}

fn sampled_landform_horizon(
    position_m: vec2<f32>,
    light_direction: vec3<f32>,
    angular_radius_rad: f32,
    source_index: u32,
) -> vec2<f32> {
    return landform_horizon(position_m, light_direction, angular_radius_rad);
}

fn sampled_ground_bounce_conditions(position_m: vec2<f32>) -> GroundBounceConditions {
    let field = cloud_weather_field_at(position_m);
    var weather = field.weather;
    weather.land_fraction = land_fraction_from_broad_elevation_m(
        broad_landform_elevation_m(position_m),
    );
    return ground_bounce_conditions_from_field(
        ground_bounce_field(position_m, field.atmosphere, weather),
    );
}

fn sampled_cloud_transmittance_at(
    plane_position_m: vec2<f32>,
    source_index: u32,
    low_cloud: f32,
) -> f32 {
    let rays = cloud_shadow_rays(plane_position_m, source_index);
    if rays.amount <= 0.0 && !EVALUATE_ALL_BRANCHES {
        return 1.0;
    }
    let sea_m = sea_below_cloud_shadow_plane(plane_position_m, source_index);
    var field = direct_cloud_shadow_texel(plane_position_m, rays);
    field.z *= shower_transmittance(cloud_weather_at(sea_m).rain);
    return cloud_shadow_field_transmittance(field, low_cloud);
}

// Cumulus drivers with their cover's central-difference gradient over one
// cloud weather grid spacing, at the shortest, on either side.
fn direct_cumulus_drivers(position_m: vec2<f32>) -> CumulusDrivers {
    let step_m = 64.0;
    let drivers = cumulus_drivers(cloud_weather_with_land_at(position_m));
    let east = cumulus_drivers(cloud_weather_with_land_at(position_m + vec2<f32>(step_m, 0.0)));
    let west = cumulus_drivers(cloud_weather_with_land_at(position_m - vec2<f32>(step_m, 0.0)));
    let north = cumulus_drivers(cloud_weather_with_land_at(position_m + vec2<f32>(0.0, step_m)));
    let south = cumulus_drivers(cloud_weather_with_land_at(position_m - vec2<f32>(0.0, step_m)));
    return CumulusDrivers(
        drivers,
        vec2<f32>(east.x - west.x, north.x - south.x) / (2.0 * step_m),
    );
}

fn direct_cloud_shadow_texel(plane_position_m: vec2<f32>, rays: CloudShadowRays) -> vec4<f32> {
    let deck_weather = cloud_weather_with_land_at(rays.deck.position_m);
    let guess = cumulus_ray(plane_position_m, rays, cumulus_height_m(deck_weather));
    let cumulus = cumulus_ray(
        plane_position_m,
        rays,
        cumulus_height_m(cloud_weather_with_land_at(guess.position_m)),
    );
    return cloud_shadow_texel(
        plane_position_m,
        rays,
        cumulus,
        direct_cumulus_drivers(cumulus.position_m),
        deck_drivers(deck_weather),
        0.0,
    );
}
