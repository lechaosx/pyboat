fn rotate_left(vector: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(-vector.y, vector.x);
}

struct PressureFieldSample {
    potential_m2_s: f32,
    gradient_m_s: vec2<f32>,
    // xx, xy, yy, as `PressureSample.hessian_per_s` in crates/game/src/lib.rs.
    hessian_per_s: vec3<f32>,
    synoptic_gradient_m_s: vec2<f32>,
    broad_synoptic_gradient_m_s: vec2<f32>,
    climate_potential_m2_s: f32,
    synoptic_potential_m2_s: f32,
    local_potential_m2_s: f32,
    surface_gust_signal: f32,
    // Sea-level pressure's departure from its mean, and the climate
    // potential's share of it.
    departure_hpa: f32,
    climate_departure_hpa: f32,
    // The climate band's and zonal belts' share of the gradient and Hessian.
    climate_gradient_m_s: vec2<f32>,
    climate_hessian_per_s: vec3<f32>,
}

struct SurfaceClimateSample {
    latitude_degrees: f32,
    seasonal_latitude_factor: f32,
    annual_mean_air_temperature_c: f32,
    seasonal_temperature_range_c: f32,
    diurnal_temperature_range_c: f32,
    local_solar_phase: f32,
    diurnal_temperature_factor: f32,
}

struct SurfaceAtmosphereSample {
    pressure: PressureFieldSample,
    temperature_anomaly: TerrainNoiseSample,
    broad_temperature_anomaly_c: f32,
    water_vapor_g_kg: f32,
    broad_water_vapor_g_kg: f32,
    climate: SurfaceClimateSample,
}

struct CloudWeatherFieldSample {
    atmosphere: SurfaceAtmosphereSample,
    weather: CloudWeatherSample,
}

struct AtmosphereTemperatureField {
    sample: TerrainNoiseSample,
    broad_value_c: f32,
}

struct AtmosphereScalarField {
    value: f32,
    broad_value: f32,
}

struct SpatiotemporalNoiseDomain {
    point: vec4<f32>,
    longitude: f32,
    latitude_sign: f32,
};

// A point whose last coordinate is the key's time offset.
fn spatiotemporal_noise_domain(
    key: u32,
    position_m: vec2<f32>,
    wavelength_m: f32,
) -> SpatiotemporalNoiseDomain {
    let orientation = key;
    let longitude_offset = TAU * f32(orientation & 0xffu) / 256.0;
    let latitude_sign = select(1.0, -1.0, (orientation & 0x100u) != 0u);
    let latitude_offset = f32((orientation >> 9u) & 0xffu) / 16.0;
    let time_offset = f32((orientation >> 17u) & 0x7fffu) / 64.0;
    let longitude = TAU * canonical_world_position(position_m).x
        * scene.inverse_world_size_m.x
        + longitude_offset;
    let circle_radius = scene.world_size_m.x / (TAU * wavelength_m);
    return SpatiotemporalNoiseDomain(
        vec4<f32>(
            circle_radius * cos(longitude),
            circle_radius * sin(longitude),
            latitude_sign * position_m.y / wavelength_m + latitude_offset,
            time_offset,
        ),
        longitude,
        latitude_sign,
    );
}

fn spatiotemporal_noise_sample(
    key: u32,
    position_m: vec2<f32>,
    wavelength_m: f32,
    time: NoiseTime,
) -> TerrainNoiseSample {
    let domain = spatiotemporal_noise_domain(key, position_m, wavelength_m);
    let simplex = simplex_noise_sample_4d(
        key,
        spatiotemporal_simplex_domain_4d(domain.point, time),
    );
    return TerrainNoiseSample(
        simplex.value,
        vec2<f32>(
            (-sin(domain.longitude) * simplex.gradient.x
                + cos(domain.longitude) * simplex.gradient.y) / wavelength_m,
            domain.latitude_sign * simplex.gradient.z / wavelength_m,
        ),
    );
}

fn spatiotemporal_noise_value(
    key: u32,
    position_m: vec2<f32>,
    wavelength_m: f32,
    time: NoiseTime,
) -> f32 {
    let domain = spatiotemporal_noise_domain(key, position_m, wavelength_m);
    return simplex_noise_value_4d(key, spatiotemporal_simplex_domain_4d(domain.point, time));
}

struct PressureNoiseSample {
    value: f32,
    gradient: vec2<f32>,
    // Second derivatives xx, xy, yy.
    hessian: vec3<f32>,
}

// Mirrors `spatiotemporal_pressure_noise_4d` in crates/game/src/lib.rs.
fn spatiotemporal_pressure_noise_sample(
    key: u32,
    position_m: vec2<f32>,
    zonal_wavelength_m: f32,
    meridional_wavelength_m: f32,
    time: NoiseTime,
    zonal_aspect: f32,
    zonal_aspect_gradient_per_m: f32,
    zonal_aspect_curvature_per_m2: f32,
) -> PressureNoiseSample {
    let orientation = key;
    let longitude_offset = TAU * f32(orientation & 0xffu) / 256.0;
    let latitude_sign = select(1.0, -1.0, (orientation & 0x100u) != 0u);
    let latitude_offset = f32((orientation >> 9u) & 0xffu) / 16.0;
    let time_offset = f32((orientation >> 17u) & 0x7fffu) / 64.0;
    let longitude = TAU * canonical_world_position(position_m).x
        * scene.inverse_world_size_m.x
        + longitude_offset;
    let circle_radius = scene.world_size_m.x
        / (TAU * zonal_wavelength_m * zonal_aspect);
    let circle_radius_gradient_per_m =
        -circle_radius * zonal_aspect_gradient_per_m / zonal_aspect;
    let relative_aspect_gradient_per_m = zonal_aspect_gradient_per_m / zonal_aspect;
    let circle_radius_curvature_per_m2 = circle_radius
        * (2.0 * relative_aspect_gradient_per_m * relative_aspect_gradient_per_m
            - zonal_aspect_curvature_per_m2 / zonal_aspect);
    let simplex = simplex_noise_hessian_4d(
        key,
        spatiotemporal_simplex_domain_4d(
            vec4<f32>(
                circle_radius * cos(longitude),
                circle_radius * sin(longitude),
                latitude_sign * position_m.y / meridional_wavelength_m + latitude_offset,
                time_offset,
            ),
            time,
        ),
    );
    let radial = vec2<f32>(cos(longitude), sin(longitude));
    let tangential = vec2<f32>(-radial.y, radial.x);
    let radial_gradient = dot(radial, simplex.gradient.xy);
    let tangential_gradient = dot(tangential, simplex.gradient.xy);
    let circle_hessian = mat2x2<f32>(
        simplex.hessian_diagonal.x,
        simplex.hessian_off_diagonal.x,
        simplex.hessian_off_diagonal.x,
        simplex.hessian_diagonal.y,
    );
    let tangential_hessian = circle_hessian * tangential;
    let meridional_hessian = simplex.hessian_off_diagonal.yz;
    let tangential_per_m = 1.0 / (zonal_wavelength_m * zonal_aspect);
    let longitude_per_m = TAU * scene.inverse_world_size_m.x;
    let meridional_per_m = latitude_sign / meridional_wavelength_m;
    return PressureNoiseSample(
        simplex.value,
        vec2<f32>(
            tangential_gradient / (zonal_wavelength_m * zonal_aspect),
            circle_radius_gradient_per_m * radial_gradient
                + latitude_sign * simplex.gradient.z / meridional_wavelength_m,
        ),
        vec3<f32>(
            tangential_per_m * tangential_per_m * dot(tangential, tangential_hessian)
                - circle_radius * longitude_per_m * longitude_per_m * radial_gradient,
            tangential_per_m
                * (circle_radius_gradient_per_m * dot(radial, tangential_hessian)
                    + meridional_per_m * dot(tangential, meridional_hessian))
                + circle_radius_gradient_per_m * longitude_per_m * tangential_gradient,
            circle_radius_gradient_per_m * circle_radius_gradient_per_m
                * dot(radial, circle_hessian * radial)
                + 2.0 * circle_radius_gradient_per_m * meridional_per_m
                    * dot(radial, meridional_hessian)
                + meridional_per_m * meridional_per_m * simplex.hessian_diagonal.z
                + circle_radius_curvature_per_m2 * radial_gradient,
        ),
    );
}

const SURFACE_GUST_WAVELENGTH_M: f32 = 256.0;
// The surface-gust signal's mean over the world and its clocks, a property of
// the band's noise: a Monte Carlo average of 1.2 million positions and ticks
// over three seeds. Re-measure it when the signal's smoothstep thresholds,
// here and in `procedural_pressure_sample_at_time` in crates/game/src/lib.rs,
// or the pressure noise's value distribution change.
const SURFACE_GUST_MEAN_SIGNAL: f32 = 0.135;
// Keep synchronized with `STORM_SEASONAL_MODULATION` in crates/game/src/lib.rs.
const STORM_SEASONAL_MODULATION: f32 = 0.37;

// The pressure bands from `first_band` up to `band_count`.
fn procedural_pressure_sample_filtered_bands(
    position_m: vec2<f32>,
    pixel_footprint_m: f32,
    first_band: u32,
    band_count: u32,
) -> PressureFieldSample {
    let zonal_wavelengths_m = array<f32, 4>(19200.0, 3200.0, 960.0, SURFACE_GUST_WAVELENGTH_M);
    let fixed_meridional_wavelengths_m =
        array<f32, 4>(0.0, 3200.0, 960.0, SURFACE_GUST_WAVELENGTH_M);
    let meridional_world_fractions = array<f32, 4>(0.30, 0.0, 0.0, 0.0);
    let variances = array<f32, 4>(0.30, 0.54, 0.08, 0.02);
    let midlatitude_variance_transfers = array<f32, 4>(-0.15, 0.15, 0.0, 0.0);
    let midlatitude_zonal_aspects = array<f32, 4>(1.25, 1.4, 1.0, 1.0);
    let synoptic_coupling = array<f32, 4>(1.0, 1.0, 0.20, 0.0);
    let latitude_degrees = surface_latitude_degrees_at(position_m);
    let latitude_rad = radians(latitude_degrees);
    let midlatitude_sine = sin(2.0 * latitude_rad);
    let midlatitude = midlatitude_sine * midlatitude_sine;
    let latitude_gradient_rad_per_m = surface_latitude_gradient_rad_per_m_at(position_m);
    let midlatitude_gradient_per_m =
        2.0 * sin(4.0 * latitude_rad) * latitude_gradient_rad_per_m;
    let midlatitude_curvature_per_m2 = 8.0 * cos(4.0 * latitude_rad)
        * latitude_gradient_rad_per_m * latitude_gradient_rad_per_m;
    // As `procedural_pressure_sample_at_time` in crates/game/src/lib.rs.
    let storm_phase = STORM_SEASONAL_MODULATION * scene.seasonal_phase_factors.x;
    let seasonal_fraction = min(abs(latitude_degrees) / 45.0, 1.0);
    let hemisphere = select(1.0, -1.0, latitude_degrees < 0.0);
    let seasonal_slope_per_m = degrees(latitude_gradient_rad_per_m) / 45.0;
    let storm_variance = 1.0 - storm_phase * surface_seasonal_latitude_factor_at(position_m);
    let storm_variance_gradient_per_m = -storm_phase * 6.0 * seasonal_fraction
        * (1.0 - seasonal_fraction) * seasonal_slope_per_m;
    let storm_variance_curvature_per_m2 = select(
        0.0,
        -storm_phase * hemisphere * (6.0 - 12.0 * seasonal_fraction)
            * seasonal_slope_per_m * seasonal_slope_per_m,
        seasonal_fraction < 1.0,
    );
    var sample: PressureFieldSample;
    sample.potential_m2_s = 0.0;
    sample.gradient_m_s = vec2<f32>(0.0);
    sample.hessian_per_s = vec3<f32>(0.0);
    sample.synoptic_gradient_m_s = vec2<f32>(0.0);
    sample.broad_synoptic_gradient_m_s = vec2<f32>(0.0);
    sample.climate_potential_m2_s = 0.0;
    sample.synoptic_potential_m2_s = 0.0;
    sample.local_potential_m2_s = 0.0;
    sample.surface_gust_signal = 0.0;
    sample.departure_hpa = 0.0;
    sample.climate_departure_hpa = 0.0;
    sample.climate_gradient_m_s = vec2<f32>(0.0);
    sample.climate_hessian_per_s = vec3<f32>(0.0);
    for (var band = first_band; band < band_count; band++) {
        let zonal_wavelength_m = zonal_wavelengths_m[band];
        let meridional_wavelength_m = select(
            fixed_meridional_wavelengths_m[band],
            meridional_world_fractions[band] * scene.world_size_m.y,
            meridional_world_fractions[band] > 0.0,
        );
        let unseasonal_variance_fraction = variances[band]
            + midlatitude_variance_transfers[band] * midlatitude;
        let transfer_gradient_per_m =
            midlatitude_variance_transfers[band] * midlatitude_gradient_per_m;
        let variance_fraction = storm_variance * unseasonal_variance_fraction;
        let variance_fraction_gradient_per_m =
            storm_variance_gradient_per_m * unseasonal_variance_fraction
                + storm_variance * transfer_gradient_per_m;
        let variance_fraction_curvature_per_m2 =
            storm_variance_curvature_per_m2 * unseasonal_variance_fraction
                + 2.0 * storm_variance_gradient_per_m * transfer_gradient_per_m
                + storm_variance * midlatitude_variance_transfers[band]
                    * midlatitude_curvature_per_m2;
        let variance_scale = sqrt(variance_fraction);
        let variance_scale_gradient_per_m =
            0.5 * variance_fraction_gradient_per_m / variance_scale;
        let zonal_aspect = 1.0
            + (midlatitude_zonal_aspects[band] - 1.0) * midlatitude;
        let zonal_aspect_gradient_per_m =
            (midlatitude_zonal_aspects[band] - 1.0) * midlatitude_gradient_per_m;
        let zonal_aspect_curvature_per_m2 =
            (midlatitude_zonal_aspects[band] - 1.0) * midlatitude_curvature_per_m2;
        let noise = spatiotemporal_pressure_noise_sample(
            noise_key(PRESSURE_BAND_NOISE_FIELDS[band], 0u),
            position_m,
            zonal_wavelength_m,
            meridional_wavelength_m,
            noise_time(scene.pressure_noise_times[band]),
            zonal_aspect,
            zonal_aspect_gradient_per_m,
            zonal_aspect_curvature_per_m2,
        );
        if band == 3u {
            // Keep synchronized with `procedural_pressure_sample_at_time` in
            // crates/game/src/lib.rs and with SURFACE_GUST_MEAN_SIGNAL.
            sample.surface_gust_signal = smoothstep(0.05, 0.65, noise.value);
            continue;
        }
        let attenuation_wavelength_m = min(zonal_wavelength_m, meridional_wavelength_m);
        let attenuation = exp(
            -0.5 * pow(16.0 * pixel_footprint_m / attenuation_wavelength_m, 2.0),
        );
        let total_zonal_aspect = zonal_wavelength_m * zonal_aspect
            / meridional_wavelength_m;
        let total_zonal_aspect_gradient_per_m = zonal_wavelength_m
            * zonal_aspect_gradient_per_m / meridional_wavelength_m;
        let zonal_aspect_squared = total_zonal_aspect * total_zonal_aspect;
        let anisotropy_normalization = sqrt(
            2.0 / (1.0 + 1.0 / zonal_aspect_squared),
        );
        let anisotropy_normalization_gradient_per_m = anisotropy_normalization
            * total_zonal_aspect_gradient_per_m
            / (total_zonal_aspect * (zonal_aspect_squared + 1.0));
        let base_potential_scale_m2_s =
            attenuation * 0.495 * 9.0 * meridional_wavelength_m;
        let potential_scale_m2_s =
            base_potential_scale_m2_s * variance_scale * anisotropy_normalization;
        let potential_scale_gradient_m_s = base_potential_scale_m2_s
            * (variance_scale_gradient_per_m * anisotropy_normalization
                + variance_scale * anisotropy_normalization_gradient_per_m);
        // As `procedural_pressure_sample_at_time` in crates/game/src/lib.rs.
        let relative_variance_gradient_per_m =
            variance_fraction_gradient_per_m / variance_fraction;
        let relative_variance_curvature_per_m2 =
            variance_fraction_curvature_per_m2 / variance_fraction;
        let relative_aspect_gradient_per_m = zonal_aspect_gradient_per_m / zonal_aspect;
        let relative_aspect_curvature_per_m2 = zonal_aspect_curvature_per_m2 / zonal_aspect;
        let aspect_weight = 1.0 / (zonal_aspect_squared + 1.0);
        let relative_scale_gradient_per_m = 0.5 * relative_variance_gradient_per_m
            + relative_aspect_gradient_per_m * aspect_weight;
        let relative_scale_gradient_derivative_per_m2 = 0.5
            * (relative_variance_curvature_per_m2
                - relative_variance_gradient_per_m * relative_variance_gradient_per_m)
            + (relative_aspect_curvature_per_m2
                - relative_aspect_gradient_per_m * relative_aspect_gradient_per_m)
                * aspect_weight
            - 2.0 * zonal_aspect_squared
                * relative_aspect_gradient_per_m * relative_aspect_gradient_per_m
                * aspect_weight * aspect_weight;
        let potential_scale_curvature_per_s = potential_scale_m2_s
            * (relative_scale_gradient_per_m * relative_scale_gradient_per_m
                + relative_scale_gradient_derivative_per_m2);
        let gradient_m_s = potential_scale_m2_s * noise.gradient
            + vec2<f32>(0.0, potential_scale_gradient_m_s * noise.value);
        let potential_m2_s = potential_scale_m2_s * noise.value;
        sample.potential_m2_s += potential_m2_s;
        sample.gradient_m_s += gradient_m_s;
        let hessian_per_s = potential_scale_m2_s * noise.hessian
            + vec3<f32>(
                0.0,
                potential_scale_gradient_m_s * noise.gradient.x,
                2.0 * potential_scale_gradient_m_s * noise.gradient.y
                    + potential_scale_curvature_per_s * noise.value,
            );
        sample.hessian_per_s += hessian_per_s;
        sample.synoptic_gradient_m_s += synoptic_coupling[band] * gradient_m_s;
        if band <= 1u { sample.broad_synoptic_gradient_m_s += gradient_m_s; }
        if band == 0u {
            sample.climate_potential_m2_s = potential_m2_s;
            sample.climate_gradient_m_s = gradient_m_s;
            sample.climate_hessian_per_s = hessian_per_s;
        }
        if band == 1u { sample.synoptic_potential_m2_s = potential_m2_s; }
        if band == 2u { sample.local_potential_m2_s = potential_m2_s; }
    }
    let zonal_phase = 6.0 * latitude_rad;
    let zonal_potential_scale_m2_s = 3.1 * scene.world_size_m.y / (6.0 * PI);
    let zonal_gradient_m_s = vec2<f32>(0.0, 3.1 * sin(zonal_phase));
    sample.potential_m2_s -= zonal_potential_scale_m2_s * cos(zonal_phase);
    sample.climate_potential_m2_s -= zonal_potential_scale_m2_s * cos(zonal_phase);
    sample.gradient_m_s += zonal_gradient_m_s;
    sample.climate_gradient_m_s += zonal_gradient_m_s;
    let zonal_hessian_yy_per_s = 6.0 * 3.1 * cos(zonal_phase) * latitude_gradient_rad_per_m;
    sample.hessian_per_s.z += zonal_hessian_yy_per_s;
    sample.climate_hessian_per_s.z += zonal_hessian_yy_per_s;
    sample.synoptic_gradient_m_s += zonal_gradient_m_s;
    sample.broad_synoptic_gradient_m_s += zonal_gradient_m_s;
    let hpa_per_potential = pressure_hpa_per_potential_m2_s(degrees(latitude_rad));
    sample.departure_hpa = hpa_per_potential * sample.potential_m2_s;
    sample.climate_departure_hpa = hpa_per_potential * sample.climate_potential_m2_s;
    return sample;
}

fn procedural_pressure_sample_filtered(
    position_m: vec2<f32>,
    pixel_footprint_m: f32,
) -> PressureFieldSample {
    return procedural_pressure_sample_filtered_bands(position_m, pixel_footprint_m, 0u, 4u);
}

fn procedural_pressure_sample_without_surface_gust(
    position_m: vec2<f32>,
) -> PressureFieldSample {
    return procedural_pressure_sample_filtered_bands(position_m, 0.0, 0u, 3u);
}

// The surface-gust signal's mean over a cell `cell_m` wide around
// `position_m`. As for terrain octaves, the cell keeps sinc(π cell / λ) of a
// wave of the band's wavelength λ, here of the signal's departure from its
// mean, and none once it spans a wavelength. Compromise: the signal's edges,
// sharper than the band, are filtered as the band is.
fn surface_gust_signal_in_cell(position_m: vec2<f32>, cell_m: f32) -> f32 {
    let cycles = PI * cell_m / SURFACE_GUST_WAVELENGTH_M;
    let visibility = select(0.0, sin(cycles) / max(cycles, 1e-6), cycles < PI);
    let signal =
        procedural_pressure_sample_filtered_bands(position_m, 0.0, 3u, 4u).surface_gust_signal;
    return SURFACE_GUST_MEAN_SIGNAL + visibility * (signal - SURFACE_GUST_MEAN_SIGNAL);
}

fn procedural_pressure_sample_with_surface_gust(position_m: vec2<f32>) -> PressureFieldSample {
    return procedural_pressure_sample_filtered(position_m, 0.0);
}

fn pressure_at(position_m: vec2<f32>) -> vec3<f32> {
    let pressure = procedural_pressure_sample_without_surface_gust(position_m);
    return vec3<f32>(
        1013.25 + pressure.departure_hpa,
        pressure.gradient_m_s / 6000.0,
    );
}

// Mirror the slab turning of `cross_isobar_turning` and the pressure scale of
// `pressure_hpa_per_potential_m2_s` in crates/game/src/lib.rs, which record
// their sources.
const EARTH_ROTATION_RATE_RAD_S: f32 = 7.292e-5;
const BOUNDARY_LAYER_FRICTION_VELOCITY_M_S: f32 = 0.018;
const SEA_LEVEL_AIR_DENSITY_KG_M3: f32 = 1.225;
const WEATHER_SYSTEM_REDUCTION: f32 = 625.0;

fn pressure_hpa_per_potential_m2_s(latitude_degrees: f32) -> f32 {
    let coriolis_per_s = 2.0 * EARTH_ROTATION_RATE_RAD_S * sin(radians(latitude_degrees));
    let friction_per_s = BOUNDARY_LAYER_FRICTION_VELOCITY_M_S / BOUNDARY_LAYER_DEPTH_M;
    return SEA_LEVEL_AIR_DENSITY_KG_M3
        * length(vec2<f32>(coriolis_per_s, friction_per_s))
        * WEATHER_SYSTEM_REDUCTION
        / 100.0;
}

fn wind_from_pressure_gradient(
    pressure_gradient_hpa_per_m: vec2<f32>,
    latitude_degrees: f32,
) -> vec2<f32> {
    let turning = cross_isobar_turning(radians(latitude_degrees));
    return 6000.0 * (turning.y * rotate_left(pressure_gradient_hpa_per_m)
        - turning.x * pressure_gradient_hpa_per_m);
}

// The cosine and sine of the angle by which the wind turns right from
// straight toward low pressure, and that angle's derivative by latitude.
fn cross_isobar_turning(latitude_rad: f32) -> vec3<f32> {
    let coriolis_per_s = 2.0 * EARTH_ROTATION_RATE_RAD_S * sin(latitude_rad);
    let friction_per_s = BOUNDARY_LAYER_FRICTION_VELOCITY_M_S / BOUNDARY_LAYER_DEPTH_M;
    let turning = vec2<f32>(friction_per_s, coriolis_per_s);
    let turning_rate_squared = dot(turning, turning);
    return vec3<f32>(
        turning * inverseSqrt(turning_rate_squared),
        friction_per_s * 2.0 * EARTH_ROTATION_RATE_RAD_S * cos(latitude_rad)
            / turning_rate_squared,
    );
}

fn resolved_surface_wind_m_s_from_pressure(
    position_m: vec2<f32>,
    pressure: PressureFieldSample,
) -> vec2<f32> {
    return wind_from_pressure_gradient(
        pressure.gradient_m_s / 6000.0,
        surface_latitude_degrees_at(position_m),
    );
}

// Mirrors `resolved_surface_wind_gradient` in crates/game/src/lib.rs and the
// converging pattern's evolution rate: the resolved surface wind's
// convergence, then the magnitude of its strain, from the resolved pressure
// at `position_m`.
const RESOLVED_PRESSURE_EVOLUTION_PER_S: f32 = 6.0 / 960.0;

fn resolved_surface_wind_gradient_at(
    position_m: vec2<f32>,
    pressure: PressureFieldSample,
) -> vec2<f32> {
    if environment_feature_visibility().x <= 0.0 {
        return vec2<f32>(0.0);
    }
    let turning = cross_isobar_turning(radians(surface_latitude_degrees_at(position_m)));
    let wind_m_s = turning.y * rotate_left(pressure.gradient_m_s)
        - turning.x * pressure.gradient_m_s;
    let along_x = turning.y * rotate_left(pressure.hessian_per_s.xy)
        - turning.x * pressure.hessian_per_s.xy;
    let along_y = turning.y * rotate_left(pressure.hessian_per_s.yz)
        - turning.x * pressure.hessian_per_s.yz
        - turning.z * surface_latitude_gradient_rad_per_m_at(position_m) * rotate_left(wind_m_s);
    return vec2<f32>(
        -(along_x.x + along_y.y),
        length(vec2<f32>(along_x.x - along_y.y, along_y.x + along_x.y)),
    );
}

fn resolved_surface_wind_m_s_at(position_m: vec2<f32>) -> vec2<f32> {
    return resolved_surface_wind_m_s_from_pressure(
        position_m,
        procedural_pressure_sample_without_surface_gust(position_m),
    );
}

fn surface_wind_m_s_at(position_m: vec2<f32>) -> vec2<f32> {
    let pressure = procedural_pressure_sample_with_surface_gust(position_m);
    let resolved_surface_wind_m_s = wind_from_pressure_gradient(
        pressure.gradient_m_s / 6000.0,
        surface_latitude_degrees_at(position_m),
    );
    let upper_wind_m_s = upper_wind_m_s_at(position_m);
    return resolved_surface_wind_m_s
        + surface_gust_velocity_m_s_at(
            position_m,
            pressure,
            resolved_surface_wind_m_s,
            upper_wind_m_s,
        );
}

fn surface_wind_m_s() -> vec2<f32> {
    return surface_wind_m_s_at(surface_position_m);
}

fn upper_wind_m_s_from_atmosphere(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
) -> vec2<f32> {
    let pressure_wind = wind_from_pressure_gradient(
        atmosphere.pressure.synoptic_gradient_m_s / 6000.0,
        atmosphere.climate.latitude_degrees,
    );
    return 1.15 * pressure_wind
        + 1600.0 * rotate_left(atmosphere.temperature_anomaly.gradient);
}

fn upper_wind_m_s_at(position_m: vec2<f32>) -> vec2<f32> {
    return upper_wind_m_s_from_atmosphere(
        position_m,
        surface_atmosphere_sample_at(position_m),
    );
}

fn upper_wind_m_s() -> vec2<f32> {
    return upper_wind_m_s_at(surface_position_m);
}

fn surface_latitude_phase_degrees_at(position_m: vec2<f32>) -> f32 {
    let unwrapped_degrees = 180.0 * position_m.y * scene.inverse_world_size_m.y;
    return unwrapped_degrees
        - 360.0 * floor((unwrapped_degrees + 180.0) / 360.0);
}

fn surface_latitude_degrees_at(position_m: vec2<f32>) -> f32 {
    let latitude_degrees = surface_latitude_phase_degrees_at(position_m);
    if latitude_degrees > 90.0 {
        return 180.0 - latitude_degrees;
    }
    if latitude_degrees < -90.0 {
        return -180.0 - latitude_degrees;
    }
    return latitude_degrees;
}

fn surface_latitude_degrees() -> f32 {
    return surface_latitude_degrees_at(surface_position_m);
}

fn surface_latitude_gradient_rad_per_m_at(position_m: vec2<f32>) -> f32 {
    let direction = select(
        1.0,
        -1.0,
        abs(surface_latitude_phase_degrees_at(position_m)) > 90.0,
    );
    return direction * PI * scene.inverse_world_size_m.y;
}

fn surface_local_solar_phase_at(position_m: vec2<f32>) -> f32 {
    return fract(
        scene.world_phases_and_pixel_footprint_m.x
            + position_m.x * scene.inverse_world_size_m.x,
    );
}

fn surface_local_solar_phase() -> f32 {
    return surface_local_solar_phase_at(surface_position_m);
}

// Mirrors the 1991–2020 latitude-band climate and probability calibration in
// `game/src/lib.rs`; both paths must derive the same climate at a world point.
const CLIMATE_ANNUAL_MEAN_C: array<f32, 10> = array<f32, 10>(
    27.4, 27.9, 25.0, 21.9, 16.9, 8.0, -0.2, -7.9, -11.7, -15.0,
);
const CLIMATE_SEASONAL_RANGE_C: array<f32, 10> = array<f32, 10>(
    2.0, 3.1, 5.8, 15.3, 18.5, 21.3, 31.0, 31.6, 25.9, 20.0,
);
const CLIMATE_DIURNAL_RANGE_C: array<f32, 10> = array<f32, 10>(
    10.7, 13.5, 20.5, 23.7, 22.1, 21.5, 19.9, 15.3, 11.5, 10.7,
);
// Mirrors `MARINE_DIURNAL_RANGE_C` in crates/game/src/lib.rs.
const MARINE_DIURNAL_RANGE_C: array<f32, 10> = array<f32, 10>(
    0.21, 0.23, 0.24, 0.19, 0.12, 0.11, 0.26, 0.43, 0.38, 0.29,
);
// Mirror `WATER_ANNUAL_MEAN_C`, `WATER_SEASONAL_RANGE_C`,
// `SEAWATER_FREEZING_POINT_C`, `AIR_SEA_DIFFERENCE_MEAN_C`,
// `AIR_SEA_DIFFERENCE_RANGE_C`, `MARINE_ANOMALY_SHARE_MEAN`,
// `MARINE_ANOMALY_SHARE_RANGE` and `SURFACE_LAYER_EXCESS` in
// crates/game/src/lib.rs, which record their calibration.
const WATER_ANNUAL_MEAN_C: array<f32, 10> = array<f32, 10>(
    27.8, 27.65, 25.55, 21.65, 15.4, 7.75, 3.6, -1.5, -2.65, -2.95,
);
const WATER_SEASONAL_RANGE_C: array<f32, 10> = array<f32, 10>(
    0.0, 2.15, 3.7, 6.25, 7.75, 5.9, 5.4, 4.4, 2.55, 1.95,
);
const SEAWATER_FREEZING_POINT_C: f32 = -1.8;
const AIR_SEA_DIFFERENCE_MEAN_C: array<f32, 10> = array<f32, 10>(
    1.49, 1.46, 1.38, 1.46, 1.24, 0.68, 1.19, 1.93, 3.93, 3.93,
);
const AIR_SEA_DIFFERENCE_RANGE_C: array<f32, 10> = array<f32, 10>(
    0.0, -0.28, 0.43, 0.95, 1.4, 1.62, 2.51, 3.62, 5.23, 5.23,
);
const MARINE_ANOMALY_SHARE_MEAN: array<f32, 10> = array<f32, 10>(
    0.38, 0.21, 0.18, 0.24, 0.27, 0.26, 0.24, 0.29, 0.4, 0.4,
);
const MARINE_ANOMALY_SHARE_RANGE: array<f32, 10> = array<f32, 10>(
    0.0, -0.04, 0.01, 0.15, 0.09, 0.02, 0.03, 0.11, 0.01, 0.01,
);
const SURFACE_LAYER_EXCESS: f32 = 0.395;
const DIURNAL_THERMAL_TIME_CONSTANT_DAYS: f32 = 4.0 / 24.0;
const DIURNAL_DAYLIGHT_HARMONIC_SATURATION: f32 = 0.05;
const TEMPERATURE_ANOMALY_P99_MEAN_C: array<f32, 10> = array<f32, 10>(
    5.08, 9.31, 12.13, 13.97, 17.2, 18.08, 19.27, 18.01, 15.0, 12.89,
);
const TEMPERATURE_ANOMALY_P99_RANGE_C: array<f32, 10> = array<f32, 10>(
    0.0, 0.18, 1.64, 0.55, 4.37, 9.19, 12.69, 8.67, 11.03, 11.67,
);
const TEMPERATURE_ANOMALY_NOISE_P99: f32 = 0.573;

fn latitude_curve_value(knots: array<f32, 10>, latitude_degrees: f32) -> f32 {
    let knot_position = clamp(abs(latitude_degrees) / 10.0, 0.0, 9.0);
    let lower = min(u32(floor(knot_position)), 8u);
    let fraction = knot_position - f32(lower);
    let amount = fraction * fraction * (3.0 - 2.0 * fraction);
    return mix(knots[lower], knots[lower + 1u], amount);
}

// Mirrors `climate_latitude_curve` in crates/game/src/lib.rs: the value, then
// the slope per degree of the latitude's magnitude.
fn climate_latitude_curve(knots: array<f32, 10>, latitude_degrees: f32) -> vec2<f32> {
    let knot_position = clamp(abs(latitude_degrees) / 10.0, 0.0, 9.0);
    let lower = min(u32(floor(knot_position)), 8u);
    let fraction = knot_position - f32(lower);
    // Mirrored at 0° and 90°.
    let before = knots[select(lower - 1u, 1u, lower == 0u)];
    let after = knots[select(lower + 2u, 8u, lower == 8u)];
    let start = knots[lower];
    let end = knots[lower + 1u];
    let start_tangent = monotone_tangent(start - before, end - start);
    let end_tangent = monotone_tangent(end - start, after - end);
    let fraction_squared = fraction * fraction;
    let fraction_cubed = fraction_squared * fraction;
    return vec2<f32>(
        (2.0 * fraction_cubed - 3.0 * fraction_squared + 1.0) * start
            + (fraction_cubed - 2.0 * fraction_squared + fraction) * start_tangent
            + (3.0 * fraction_squared - 2.0 * fraction_cubed) * end
            + (fraction_cubed - fraction_squared) * end_tangent,
        (6.0 * (fraction_squared - fraction) * (start - end)
            + (3.0 * fraction_squared - 4.0 * fraction + 1.0) * start_tangent
            + (3.0 * fraction_squared - 2.0 * fraction) * end_tangent) / 10.0,
    );
}

fn monotone_tangent(before: f32, after: f32) -> f32 {
    return select(0.0, 2.0 * before * after / (before + after), before * after > 0.0);
}

// Mirrors `seasonal_latitude_curve_value` in crates/game/src/lib.rs.
fn seasonal_latitude_curve_value(
    mean: array<f32, 10>,
    range: array<f32, 10>,
    latitude_degrees: f32,
) -> f32 {
    return latitude_curve_value(mean, latitude_degrees)
        - 0.5 * select(1.0, -1.0, latitude_degrees < 0.0)
            * latitude_curve_value(range, latitude_degrees)
            * scene.seasonal_phase_factors.x;
}

// Mirrors `air_sea_difference_c` in crates/game/src/lib.rs: the value, then
// the slope per degree of the latitude's magnitude.
fn air_sea_difference_c(latitude_degrees: f32) -> vec2<f32> {
    return climate_latitude_curve(AIR_SEA_DIFFERENCE_MEAN_C, latitude_degrees)
        - 0.5 * select(1.0, -1.0, latitude_degrees < 0.0) * scene.seasonal_phase_factors.x
            * climate_latitude_curve(AIR_SEA_DIFFERENCE_RANGE_C, latitude_degrees);
}

// The gradient along y of a climate table's curve at `position_m`.
fn climate_latitude_curve_gradient_y_per_m_at(
    knots: array<f32, 10>,
    position_m: vec2<f32>,
) -> f32 {
    let latitude = surface_latitude_degrees_at(position_m);
    let hemisphere_sign = select(-1.0, 1.0, latitude >= 0.0);
    return climate_latitude_curve(knots, latitude).y * hemisphere_sign
        * degrees(surface_latitude_gradient_rad_per_m_at(position_m));
}

fn surface_seasonal_latitude_factor_at(position_m: vec2<f32>) -> f32 {
    let latitude = surface_latitude_degrees_at(position_m);
    let magnitude = smoothstep(0.0, 45.0, abs(latitude));
    return select(magnitude, -magnitude, latitude < 0.0);
}

fn surface_seasonal_latitude_factor() -> f32 {
    return surface_seasonal_latitude_factor_at(surface_position_m);
}

fn surface_polar_fraction_at(position_m: vec2<f32>) -> f32 {
    return pow(clamp(abs(surface_latitude_degrees_at(position_m)) / 90.0, 0.0, 1.0), 1.5);
}

fn surface_annual_mean_air_temperature_c_at(position_m: vec2<f32>) -> f32 {
    return climate_latitude_curve(CLIMATE_ANNUAL_MEAN_C, surface_latitude_degrees_at(position_m)).x;
}

fn surface_annual_mean_air_temperature_c() -> f32 {
    return surface_annual_mean_air_temperature_c_at(surface_position_m);
}

fn surface_seasonal_temperature_range_c_at(position_m: vec2<f32>) -> f32 {
    return climate_latitude_curve(CLIMATE_SEASONAL_RANGE_C, surface_latitude_degrees_at(position_m)).x;
}

fn surface_seasonal_temperature_range_c() -> f32 {
    return surface_seasonal_temperature_range_c_at(surface_position_m);
}

fn surface_diurnal_temperature_range_c_at(position_m: vec2<f32>) -> f32 {
    return climate_latitude_curve(CLIMATE_DIURNAL_RANGE_C, surface_latitude_degrees_at(position_m)).x
        * abs(surface_daylight_harmonic_at(position_m));
}

fn surface_diurnal_temperature_range_c() -> f32 {
    return surface_diurnal_temperature_range_c_at(surface_position_m);
}

// Mirrors `daylight_harmonic` in crates/game/src/lib.rs.
fn surface_daylight_harmonic_at(position_m: vec2<f32>) -> f32 {
    let latitude = radians(surface_latitude_phase_degrees_at(position_m));
    let declination = scene.celestial_orbit_angles.x;
    let mean_solar_elevation = sin(latitude) * sin(declination);
    let varying_solar_elevation = cos(latitude) * cos(declination);
    let varying_magnitude = abs(varying_solar_elevation);
    var daylight_harmonic = 0.0;
    if varying_magnitude >= 1e-9 {
        if mean_solar_elevation >= varying_magnitude {
            daylight_harmonic = varying_solar_elevation;
        } else if mean_solar_elevation > -varying_magnitude {
            let sunset_hour_angle = acos(clamp(
                -mean_solar_elevation / varying_magnitude,
                -1.0,
                1.0,
            ));
            let sunset_sine = sin(sunset_hour_angle);
            daylight_harmonic = sign(varying_solar_elevation)
                * (2.0 * mean_solar_elevation * sunset_sine
                    + varying_magnitude
                        * (sunset_hour_angle
                            + sunset_sine * cos(sunset_hour_angle)))
                / PI;
        }
    }
    return daylight_harmonic;
}

fn surface_diurnal_temperature_factor_at(position_m: vec2<f32>) -> f32 {
    let daylight_harmonic = surface_daylight_harmonic_at(position_m);
    let hour_angle = TAU * (surface_local_solar_phase_at(position_m) - 0.5);
    let thermal_frequency_time = TAU * DIURNAL_THERMAL_TIME_CONSTANT_DAYS;
    // Normalized steady response of a first-order thermal reservoir.
    let thermal_response = (
        cos(hour_angle) + thermal_frequency_time * sin(hour_angle)
    ) / sqrt(1.0 + thermal_frequency_time * thermal_frequency_time);
    let daylight_response = smoothstep(
        0.0,
        DIURNAL_DAYLIGHT_HARMONIC_SATURATION,
        abs(daylight_harmonic),
    );
    return sign(daylight_harmonic) * daylight_response * thermal_response;
}

fn surface_climate_sample_at(position_m: vec2<f32>) -> SurfaceClimateSample {
    let latitude_degrees = surface_latitude_degrees_at(position_m);
    let seasonal_magnitude = smoothstep(0.0, 45.0, abs(latitude_degrees));
    return SurfaceClimateSample(
        latitude_degrees,
        select(seasonal_magnitude, -seasonal_magnitude, latitude_degrees < 0.0),
        climate_latitude_curve(CLIMATE_ANNUAL_MEAN_C, latitude_degrees).x,
        climate_latitude_curve(CLIMATE_SEASONAL_RANGE_C, latitude_degrees).x,
        climate_latitude_curve(CLIMATE_DIURNAL_RANGE_C, latitude_degrees).x
            * abs(surface_daylight_harmonic_at(position_m)),
        surface_local_solar_phase_at(position_m),
        surface_diurnal_temperature_factor_at(position_m),
    );
}

// The daily temperature range of the weather's surface air, the open ocean's,
// as `weather_climate_conditions` in crates/game/src/lib.rs gives it.
fn weather_diurnal_temperature_range_c(climate: SurfaceClimateSample) -> f32 {
    return latitude_curve_value(MARINE_DIURNAL_RANGE_C, climate.latitude_degrees);
}

// Mirrors `climate_air_temperature_gradient_c_per_m` in crates/game/src/lib.rs.
fn climate_air_temperature_gradient_at(
    position_m: vec2<f32>,
    climate: SurfaceClimateSample,
) -> vec2<f32> {
    let latitude_degrees = climate.latitude_degrees;
    let seasonal_range = climate_latitude_curve(CLIMATE_SEASONAL_RANGE_C, latitude_degrees);
    let seasonal_fraction = min(abs(latitude_degrees) / 45.0, 1.0);
    let seasonal_factor_slope = 6.0 * seasonal_fraction * (1.0 - seasonal_fraction) / 45.0;
    let seasonal_gradient_c_per_degree = 0.5 * scene.seasonal_phase_factors.x
        * (seasonal_range.y * smoothstep(0.0, 45.0, abs(latitude_degrees))
            + seasonal_range.x * seasonal_factor_slope);
    let latitude_gradient_degrees_per_m = degrees(surface_latitude_gradient_rad_per_m_at(position_m));
    let land_gradient = climate_latitude_curve_gradient_y_per_m_at(CLIMATE_ANNUAL_MEAN_C, position_m)
        + seasonal_gradient_c_per_degree * latitude_gradient_degrees_per_m;
    let water_gradient = climate_latitude_curve_gradient_y_per_m_at(WATER_ANNUAL_MEAN_C, position_m)
        + 0.5 * climate_latitude_curve(WATER_SEASONAL_RANGE_C, latitude_degrees).y
            * scene.seasonal_phase_factors.w * latitude_gradient_degrees_per_m;
    let land = climate.annual_mean_air_temperature_c
        + 0.5 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x;
    let water = water_temperature_c_from_climate(climate);
    let air_sea_difference = air_sea_difference_c(latitude_degrees);
    let open_fraction = clamp((water + 2.0) / 2.0, 0.0, 1.0);
    let surface_water_gradient = select(0.0, water_gradient, water > SEAWATER_FREEZING_POINT_C);
    return vec2<f32>(
        0.0,
        land_gradient
            + 3.0 * open_fraction * (1.0 - open_fraction) * water_gradient
                * (max(water, SEAWATER_FREEZING_POINT_C) - air_sea_difference.x - land)
            + smoothstep(-2.0, 0.0, water) * (surface_water_gradient
                - air_sea_difference.y * select(1.0, -1.0, latitude_degrees < 0.0)
                    * latitude_gradient_degrees_per_m
                - land_gradient),
    );
}

// Warm advection of surface air and the temperature gradient's magnitude,
// from which `derive_weather` in crates/game/src/lib.rs glides it across the
// isotherms.
fn surface_glide_conditions(
    atmosphere: SurfaceAtmosphereSample,
    climate_temperature_gradient: vec2<f32>,
) -> vec2<f32> {
    let resolved_wind_m_s = wind_from_pressure_gradient(
        atmosphere.pressure.gradient_m_s / 6000.0,
        atmosphere.climate.latitude_degrees,
    );
    let temperature_gradient = atmosphere.temperature_anomaly.gradient
        + climate_temperature_gradient;
    return vec2<f32>(-dot(resolved_wind_m_s, temperature_gradient), length(temperature_gradient));
}

fn surface_air_temperature_anomaly_c_at(position_m: vec2<f32>) -> f32 {
    return surface_air_temperature_anomaly_c_from_climate(
        position_m,
        surface_climate_sample_at(position_m),
    );
}

fn surface_air_temperature_anomaly_c_from_climate(
    position_m: vec2<f32>,
    climate: SurfaceClimateSample,
) -> f32 {
    let scale_c = seasonal_latitude_curve_value(
        TEMPERATURE_ANOMALY_P99_MEAN_C,
        TEMPERATURE_ANOMALY_P99_RANGE_C,
        climate.latitude_degrees,
    ) / TEMPERATURE_ANOMALY_NOISE_P99;
    return scale_c * spatiotemporal_fractal_value(
        SURFACE_AIR_TEMPERATURE_NOISE_FIELD,
        position_m,
        65536.0,
        noise_time(scene.scalar_field_noise_times[0]),
        4u,
        0.5,
    );
}

fn surface_air_temperature_anomaly_sample_at(position_m: vec2<f32>) -> TerrainNoiseSample {
    return surface_air_temperature_anomaly_sample_from_climate(
        position_m,
        surface_climate_sample_at(position_m),
    );
}

fn surface_air_temperature_anomaly_sample_from_climate(
    position_m: vec2<f32>,
    climate: SurfaceClimateSample,
) -> TerrainNoiseSample {
    return surface_air_temperature_anomaly_field_from_climate(position_m, climate).sample;
}

fn surface_air_temperature_anomaly_noise_at(position_m: vec2<f32>) -> FractalNoiseSample {
    return spatiotemporal_fractal_sample_with_broad(
        SURFACE_AIR_TEMPERATURE_NOISE_FIELD,
        position_m,
        65536.0,
        noise_time(scene.scalar_field_noise_times[0]),
        4u,
        0.5,
    );
}

fn surface_air_temperature_anomaly_field_from_noise(
    climate: SurfaceClimateSample,
    noise: TerrainNoiseSample,
    broad_noise: f32,
) -> AtmosphereTemperatureField {
    let scale_c = seasonal_latitude_curve_value(
        TEMPERATURE_ANOMALY_P99_MEAN_C,
        TEMPERATURE_ANOMALY_P99_RANGE_C,
        climate.latitude_degrees,
    ) / TEMPERATURE_ANOMALY_NOISE_P99;
    return AtmosphereTemperatureField(
        TerrainNoiseSample(
            scale_c * noise.value,
            scale_c * noise.gradient,
        ),
        scale_c * broad_noise,
    );
}

fn surface_air_temperature_anomaly_field_from_climate(
    position_m: vec2<f32>,
    climate: SurfaceClimateSample,
) -> AtmosphereTemperatureField {
    let noise = surface_air_temperature_anomaly_noise_at(position_m);
    return surface_air_temperature_anomaly_field_from_noise(
        climate,
        noise.total,
        noise.broad.value,
    );
}

// Seeded inputs of the surface atmosphere: complete pressure, plus raw
// temperature and water-vapour noise that latitude climatology scales.
struct AtmosphereNoiseSample {
    pressure: PressureFieldSample,
    temperature: TerrainNoiseSample,
    broad_temperature: f32,
    water_vapor: vec2<f32>,
}

fn atmosphere_noise_sample_at(position_m: vec2<f32>) -> AtmosphereNoiseSample {
    var noise = AtmosphereNoiseSample(
        PressureFieldSample(
            0.0,
            vec2<f32>(0.0),
            vec3<f32>(0.0),
            vec2<f32>(0.0),
            vec2<f32>(0.0),
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            vec2<f32>(0.0),
            vec3<f32>(0.0),
        ),
        TerrainNoiseSample(0.0, vec2<f32>(0.0)),
        0.0,
        vec2<f32>(0.0),
    );
    if environment_feature_visibility().x > 0.0 {
        noise.pressure = procedural_pressure_sample_without_surface_gust(position_m);
    }
    if environment_feature_visibility().y > 0.0 {
        let temperature = surface_air_temperature_anomaly_noise_at(position_m);
        noise.temperature = temperature.total;
        noise.broad_temperature = temperature.broad.value;
    }
    if environment_feature_visibility().z > 0.0 {
        noise.water_vapor = surface_water_vapor_noise_at(position_m);
    }
    return noise;
}

fn surface_atmosphere_sample_at(position_m: vec2<f32>) -> SurfaceAtmosphereSample {
    return surface_atmosphere_sample_from_noise(
        position_m,
        atmosphere_noise_sample_at(position_m),
    );
}

fn surface_atmosphere_sample_from_noise(
    position_m: vec2<f32>,
    noise: AtmosphereNoiseSample,
) -> SurfaceAtmosphereSample {
    let climate = surface_climate_sample_at(position_m);
    var pressure = PressureFieldSample(
        0.0,
        vec2<f32>(0.0),
        vec3<f32>(0.0),
        vec2<f32>(0.0),
        vec2<f32>(0.0),
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        vec2<f32>(0.0),
        vec3<f32>(0.0),
    );
    if environment_feature_visibility().x > 0.0 {
        pressure = noise.pressure;
    }
    var temperature = AtmosphereTemperatureField(
        TerrainNoiseSample(0.0, vec2<f32>(0.0)),
        0.0,
    );
    if environment_feature_visibility().y > 0.0 {
        temperature = surface_air_temperature_anomaly_field_from_noise(
            climate,
            noise.temperature,
            noise.broad_temperature,
        );
    }
    var water_vapor = AtmosphereScalarField(0.0, 0.0);
    if environment_feature_visibility().z > 0.0 {
        water_vapor = surface_water_vapor_field_from_noise(
            climate,
            temperature.sample.value,
            noise.water_vapor,
        );
    }
    return SurfaceAtmosphereSample(
        pressure,
        temperature.sample,
        temperature.broad_value_c,
        water_vapor.value,
        water_vapor.broad_value,
        climate,
    );
}

fn upper_air_temperature_500_hpa_c_at(position_m: vec2<f32>) -> f32 {
    return upper_air_temperature_500_hpa_c_from_anomaly(
        position_m,
        surface_air_temperature_anomaly_c_at(position_m),
    );
}

fn upper_air_temperature_500_hpa_c_from_anomaly(
    position_m: vec2<f32>,
    surface_anomaly_c: f32,
) -> f32 {
    return upper_air_temperature_500_hpa_c_from_atmosphere(
        position_m,
        surface_anomaly_c,
        surface_climate_sample_at(position_m),
    );
}

fn upper_air_temperature_500_hpa_c_from_atmosphere(
    position_m: vec2<f32>,
    surface_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    return upper_air_temperature_500_hpa_c_from_noise(
        surface_anomaly_c,
        climate,
        upper_air_temperature_500_hpa_noise_at(position_m),
    );
}

fn upper_air_temperature_500_hpa_noise_at(position_m: vec2<f32>) -> f32 {
    return spatiotemporal_fractal_value(
        AIR_TEMPERATURE_500_HPA_NOISE_FIELD,
        position_m,
        65536.0,
        noise_time(scene.scalar_field_noise_times[1]),
        4u,
        0.5,
    );
}

fn upper_air_temperature_500_hpa_c_from_noise(
    surface_anomaly_c: f32,
    climate: SurfaceClimateSample,
    noise: f32,
) -> f32 {
    let climate_temperature_c = climate.annual_mean_air_temperature_c
        - 35.5
        + 0.25 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x;
    return climate_temperature_c
        + 0.45 * surface_anomaly_c
        + 19.0 * (0.75 * noise);
}

// The saturation curve, its inversion and the hydrostatic pressure follow
// `water_vapor_saturation_capacity_g_kg` and its neighbours in
// crates/game/src/lib.rs, which records their sources and compromises; keep
// the two synchronized.
fn saturation_vapor_pressure_coefficients(air_temperature_c: f32) -> vec3<f32> {
    if air_temperature_c >= 0.0 {
        return WATER_MAGNUS_COEFFICIENTS;
    }
    return ICE_MAGNUS_COEFFICIENTS;
}

const WATER_MAGNUS_COEFFICIENTS: vec3<f32> = vec3<f32>(6.1094, 17.625, 243.04);
const ICE_MAGNUS_COEFFICIENTS: vec3<f32> = vec3<f32>(6.1121, 22.587, 273.86);

fn magnus_vapor_pressure_hpa(coefficients: vec3<f32>, air_temperature_c: f32) -> f32 {
    return coefficients.x
        * exp(coefficients.y * air_temperature_c / (coefficients.z + air_temperature_c));
}

fn magnus_growth_per_c(coefficients: vec3<f32>, air_temperature_c: f32) -> f32 {
    let offset_c = coefficients.z + air_temperature_c;
    return coefficients.y * coefficients.z / (offset_c * offset_c);
}

fn specific_humidity_g_kg(vapor_pressure_hpa: f32, pressure_hpa: f32) -> f32 {
    return 622.0 * vapor_pressure_hpa / (pressure_hpa - 0.378 * vapor_pressure_hpa);
}

fn water_vapor_saturation_capacity_g_kg(air_temperature_c: f32, pressure_hpa: f32) -> f32 {
    return specific_humidity_g_kg(
        magnus_vapor_pressure_hpa(
            saturation_vapor_pressure_coefficients(air_temperature_c),
            air_temperature_c,
        ),
        pressure_hpa,
    );
}

fn saturation_growth_per_c(air_temperature_c: f32) -> f32 {
    return magnus_growth_per_c(
        saturation_vapor_pressure_coefficients(air_temperature_c),
        air_temperature_c,
    );
}

// As `dew_point_c` in crates/game/src/lib.rs gives it, over water.
fn dew_point_c(air_temperature_c: f32, relative_humidity: f32) -> f32 {
    let vapor_hpa = relative_humidity * magnus_vapor_pressure_hpa(
        saturation_vapor_pressure_coefficients(air_temperature_c),
        air_temperature_c,
    );
    let saturation_exponent = log(vapor_hpa / WATER_MAGNUS_COEFFICIENTS.x);
    return WATER_MAGNUS_COEFFICIENTS.z * saturation_exponent
        / (WATER_MAGNUS_COEFFICIENTS.y - saturation_exponent);
}

fn pressure_at_height_hpa(height_m: f32, column_mean_temperature_c: f32) -> f32 {
    return SEA_LEVEL_PRESSURE_HPA * exp(
        -height_m / (DRY_AIR_SCALE_HEIGHT_M_PER_K * (column_mean_temperature_c + 273.15)),
    );
}

// The low cloud scheme and its constants follow `low_cloud` in
// crates/game/src/lib.rs, which records their layers and sources; keep the two
// synchronized.
const SEA_LEVEL_PRESSURE_HPA: f32 = 1013.25;
const DRY_ADIABATIC_LAPSE_RATE_C_PER_M: f32 = 0.0098;
const DRY_AIR_SCALE_HEIGHT_M_PER_K: f32 = 29.26;
const LATENT_WARMING_C_PER_G_KG: f32 = 2.49;
const SUBLIMATION_WARMING_C_PER_G_KG: f32 = 2.82;
const MIXED_PHASE_RANGE_C: f32 = 23.0;
const BOUNDARY_LAYER_DEPTH_M: f32 = 1000.0;
const CONDENSATION_LEVEL_M_PER_C: f32 = 125.0;
const SURFACE_CRITICAL_RELATIVE_HUMIDITY: f32 = 0.96;
const CLOUD_LEVEL_CRITICAL_RELATIVE_HUMIDITY: f32 = 0.80;
const CLOUD_LEVEL_HEIGHT_M: f32 = 850.0;
const AUTOCONVERSION_THRESHOLD_G_KG: f32 = 0.5;
const BERGERON_ONSET_C: f32 = -5.0;
const BERGERON_RANGE_C: f32 = 20.0;
const BERGERON_GAIN_PER_SQRT_C: f32 = 0.5;

fn saturated_adiabatic_lapse_rate_c_per_m(temperature_c: f32, pressure_hpa: f32) -> f32 {
    let latent_warming_c = LATENT_WARMING_C_PER_G_KG * specific_humidity_g_kg(
        magnus_vapor_pressure_hpa(WATER_MAGNUS_COEFFICIENTS, temperature_c),
        pressure_hpa,
    );
    return DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        * (1.0 + latent_warming_c / (
            DRY_ADIABATIC_LAPSE_RATE_C_PER_M * DRY_AIR_SCALE_HEIGHT_M_PER_K
                * (temperature_c + 273.15)
        ))
        / (1.0 + latent_warming_c
            * magnus_growth_per_c(WATER_MAGNUS_COEFFICIENTS, temperature_c));
}

// Physical: dry air's gas constant, R_d, and liquid water's density.
const DRY_AIR_GAS_CONSTANT_J_KG_K: f32 = 287.05;
const WATER_DENSITY_KG_M3: f32 = 1000.0;

// Low cloud cover, the rain index under it, and the optical depth of its
// cloudy part.
fn low_cloud(
    total_water_g_kg: f32,
    surface_air_temperature_c: f32,
    lifted_m: f32,
) -> vec3<f32> {
    let parcel_temperature_c = surface_air_temperature_c
        - DRY_ADIABATIC_LAPSE_RATE_C_PER_M * lifted_m;
    let mixed_phase_ramp = clamp(1.0 + parcel_temperature_c / MIXED_PHASE_RANGE_C, 0.0, 1.0);
    let liquid_share = mixed_phase_ramp * mixed_phase_ramp;
    let liquid_share_growth_per_c = select(
        0.0,
        2.0 * mixed_phase_ramp / MIXED_PHASE_RANGE_C,
        mixed_phase_ramp < 1.0,
    );
    let water_saturation_hpa = magnus_vapor_pressure_hpa(
        WATER_MAGNUS_COEFFICIENTS,
        parcel_temperature_c,
    );
    let ice_saturation_hpa = magnus_vapor_pressure_hpa(
        ICE_MAGNUS_COEFFICIENTS,
        parcel_temperature_c,
    );
    let saturation_hpa = liquid_share * water_saturation_hpa
        + (1.0 - liquid_share) * ice_saturation_hpa;
    let mixed_saturation_growth_per_c = (
        liquid_share * water_saturation_hpa
            * magnus_growth_per_c(WATER_MAGNUS_COEFFICIENTS, parcel_temperature_c)
        + (1.0 - liquid_share) * ice_saturation_hpa
            * magnus_growth_per_c(ICE_MAGNUS_COEFFICIENTS, parcel_temperature_c)
        + liquid_share_growth_per_c * (water_saturation_hpa - ice_saturation_hpa)
    ) / saturation_hpa;
    let parcel_pressure_hpa = pressure_at_height_hpa(
        lifted_m,
        0.5 * (surface_air_temperature_c + parcel_temperature_c),
    );
    let saturation_g_kg = specific_humidity_g_kg(saturation_hpa, parcel_pressure_hpa);
    let critical_relative_humidity = SURFACE_CRITICAL_RELATIVE_HUMIDITY
        + (CLOUD_LEVEL_CRITICAL_RELATIVE_HUMIDITY - SURFACE_CRITICAL_RELATIVE_HUMIDITY)
            * min(lifted_m / CLOUD_LEVEL_HEIGHT_M, 1.0);
    let spread_g_kg = (1.0 - critical_relative_humidity) * saturation_g_kg;
    let excess = (total_water_g_kg - saturation_g_kg) / spread_g_kg;
    var cover = 0.0;
    var condensate_per_spread = 0.0;
    if excess >= 1.0 {
        cover = 1.0;
        condensate_per_spread = excess;
    } else if excess > 0.0 {
        let fall = 1.0 - excess;
        cover = 1.0 - 0.5 * fall * fall;
        condensate_per_spread = excess + fall * fall * fall / 6.0;
    } else if excess > -1.0 {
        let rise = 1.0 + excess;
        cover = 0.5 * rise * rise;
        condensate_per_spread = rise * rise * rise / 6.0;
    }
    let latent_warming_c_per_g_kg = liquid_share * LATENT_WARMING_C_PER_G_KG
        + (1.0 - liquid_share) * SUBLIMATION_WARMING_C_PER_G_KG;
    let latent_heating_factor = 1.0 / (
        1.0 + latent_warming_c_per_g_kg * mixed_saturation_growth_per_c * saturation_g_kg
    );
    let cloud_water_g_kg = latent_heating_factor * spread_g_kg * condensate_per_spread;
    let bergeron_factor = 1.0 + BERGERON_GAIN_PER_SQRT_C * sqrt(
        clamp(BERGERON_ONSET_C - parcel_temperature_c, 0.0, BERGERON_RANGE_C),
    );
    let threshold_g_kg = AUTOCONVERSION_THRESHOLD_G_KG / bergeron_factor;
    var rain_index = 0.0;
    if cloud_water_g_kg > 0.0 {
        rain_index = max(cover * (1.0 - cover * threshold_g_kg / cloud_water_g_kg), 0.0);
    }
    // The cloudy part is an adiabatic cloud: rising from its base, it
    // condenses Γq = f q_s (γ Γd − g / (R_d T)) of water per metre, with f the
    // latent heating factor, q_s saturation, γ its relative growth per kelvin,
    // and the second term saturation's rise as pressure falls. Its water grows
    // linearly to the in-cloud water q_c, so it is q_c / Γq deep, its water
    // path is ½ ρ q_c² / Γq, and its optical depth 3/2 of the path over
    // water's density and the droplets' effective radius (Stephens 1978, J.
    // Atmos. Sci. 35): ISCCP's 10 µm for liquid and 30 µm for ice (Rossow and
    // Schiffer 1999, Bull. Am. Meteorol. Soc. 80), with the inverse radius,
    // which sets extinction per mass of water, weighted by the liquid share.
    // Compromise: the whole cloud takes its top's density and phase.
    let parcel_temperature_k = parcel_temperature_c + 273.15;
    let condensate_gradient_kg_kg_m = 1.0e-3 * latent_heating_factor * saturation_g_kg * (
        mixed_saturation_growth_per_c * DRY_ADIABATIC_LAPSE_RATE_C_PER_M
            - 1.0 / (DRY_AIR_SCALE_HEIGHT_M_PER_K * parcel_temperature_k)
    );
    let inverse_effective_radius_per_m = liquid_share / 10.0e-6
        + (1.0 - liquid_share) / 30.0e-6;
    let air_density_kg_m3 = 100.0 * parcel_pressure_hpa
        / (DRY_AIR_GAS_CONSTANT_J_KG_K * parcel_temperature_k);
    let in_cloud_water_kg_kg = 1.0e-3 * cloud_water_g_kg / max(cover, 1e-6);
    return vec3<f32>(
        cover,
        rain_index,
        0.75 * air_density_kg_m3 * in_cloud_water_kg_kg * in_cloud_water_kg_kg
            * inverse_effective_radius_per_m
            / (WATER_DENSITY_KG_M3 * condensate_gradient_kg_kg_m),
    );
}

// The stratus of the capped boundary layer and its constants follow
// `boundary_layer_stratus_cover` in crates/game/src/lib.rs, which records
// their sources and compromises; keep the two synchronized.
const AIR_TEMPERATURE_700_HPA_ANNUAL_MEAN_C: array<f32, 10> = array<f32, 10>(
    9.55, 9.69, 8.53, 4.35, -1.33, -7.48, -12.71, -17.13, -20.44, -20.44,
);
const AIR_TEMPERATURE_700_HPA_SEASONAL_RANGE_C: array<f32, 10> = array<f32, 10>(
    0.0, 0.11, 2.39, 7.08, 10.55, 10.32, 10.29, 11.95, 13.45, 13.45,
);
const SURFACE_AIR_MASS_COUPLING_700_HPA: f32 = 1.0 - (1.0 - 0.45) * 3012.0 / 5574.0;
const CAPPED_STRATUS_COVER: f32 = 0.45;
const STRATUS_INVERSION_STRENGTH_SCALE_C: f32 = 1.0;

fn boundary_layer_stratus_cover(
    air_temperature_c: f32,
    pressure_hpa: f32,
    condensation_level_m: f32,
    surface_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    let air_temperature_700_hpa_c = climate_latitude_curve(
        AIR_TEMPERATURE_700_HPA_ANNUAL_MEAN_C,
        climate.latitude_degrees,
    ).x
        + 0.5 * select(1.0, -1.0, climate.latitude_degrees < 0.0)
            * climate_latitude_curve(
                AIR_TEMPERATURE_700_HPA_SEASONAL_RANGE_C,
                climate.latitude_degrees,
            ).x
            * scene.seasonal_phase_factors.x
        + SURFACE_AIR_MASS_COUPLING_700_HPA * surface_anomaly_c;
    let potential_exponent = DRY_ADIABATIC_LAPSE_RATE_C_PER_M * DRY_AIR_SCALE_HEIGHT_M_PER_K;
    let lower_tropospheric_stability_c = (air_temperature_700_hpa_c + 273.15)
        * pow(1000.0 / 700.0, potential_exponent)
        - (air_temperature_c + 273.15) * pow(1000.0 / pressure_hpa, potential_exponent);
    let layer_temperature_c = 0.5 * (air_temperature_c + air_temperature_700_hpa_c);
    let height_700_hpa_m = DRY_AIR_SCALE_HEIGHT_M_PER_K * (layer_temperature_c + 273.15)
        * log(pressure_hpa / 700.0);
    let inversion_strength_c = lower_tropospheric_stability_c
        - (DRY_ADIABATIC_LAPSE_RATE_C_PER_M
            - saturated_adiabatic_lapse_rate_c_per_m(layer_temperature_c, 850.0))
            * (height_700_hpa_m - condensation_level_m);
    return CAPPED_STRATUS_COVER
        * (1.0 - exp(-max(inversion_strength_c, 0.0) / STRATUS_INVERSION_STRENGTH_SCALE_C));
}

// The rain rate where the rain index is `rain_index`, as `rain_rate_mm_h` in
// crates/game/src/lib.rs maps it; keep the two and their constants
// synchronized.
const RAIN_INDEX_NORMAL_SCORES: array<f32, 19> = array<f32, 19>(
    -1.769, -1.395, -1.151, -0.952, -0.779, -0.618, -0.466, -0.307, -0.147, 0.021, 0.204, 0.405,
    0.629, 0.869, 1.120, 1.431, 1.814, 2.385, 3.204,
);
const RAIN_INDEX_KNOT_SPACING: f32 = 0.05;
const OCEAN_RAIN_RATE_LOG_MEAN: f32 = -1.438;
const OCEAN_RAIN_RATE_LOG_DEVIATION: f32 = 1.901;

fn rain_rate_mm_h(rain_index: f32) -> f32 {
    let knots = RAIN_INDEX_NORMAL_SCORES;
    let position = min(rain_index / RAIN_INDEX_KNOT_SPACING - 1.0, 18.0);
    let lower = clamp(floor(position), 0.0, 17.0);
    let index = u32(lower);
    let score = mix(knots[index], knots[index + 1u], position - lower);
    return select(
        0.0,
        exp(OCEAN_RAIN_RATE_LOG_MEAN + OCEAN_RAIN_RATE_LOG_DEVIATION * score),
        rain_index > 0.0,
    );
}

// The share of precipitation that falls as rain rather than snow under air
// at `air_temperature_c`.
fn liquid_precipitation_share(air_temperature_c: f32) -> f32 {
    return smoothstep(-1.0, 2.0, air_temperature_c);
}

fn surface_water_vapor_g_kg_at(position_m: vec2<f32>) -> f32 {
    let climate = surface_climate_sample_at(position_m);
    return surface_water_vapor_g_kg_from_climate(
        position_m,
        surface_air_temperature_anomaly_c_from_climate(position_m, climate),
        climate,
    );
}

fn surface_water_vapor_g_kg_from_climate(
    position_m: vec2<f32>,
    temperature_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    return surface_water_vapor_field_from_noise(
        climate,
        temperature_anomaly_c,
        surface_water_vapor_noise_at(position_m),
    ).value;
}

fn surface_water_vapor_noise_at(position_m: vec2<f32>) -> vec2<f32> {
    return spatiotemporal_fractal_value_with_broad(
        WATER_VAPOR_NOISE_FIELD,
        position_m,
        8192.0,
        noise_time(scene.scalar_field_noise_times[2]),
        5u,
        0.5,
    );
}

// The ratio of total water to saturation at the temperature of the air mass
// above the surface layer follows the calibrated distribution of
// `procedural_atmosphere_primary` in crates/game/src/lib.rs; keep these
// synchronized with it.
const WATER_VAPOR_SATURATION_RATIO_MEAN: array<f32, 10> = array<f32, 10>(
    0.832, 0.825, 0.809, 0.818, 0.853, 0.870, 0.906, 0.925, 0.936, 0.955,
);
const WATER_VAPOR_SATURATION_RATIO_DEVIATION: array<f32, 10> = array<f32, 10>(
    0.034, 0.039, 0.049, 0.064, 0.066, 0.057, 0.047, 0.057, 0.057, 0.041,
);
const WATER_VAPOR_NOISE_DEVIATION: f32 = 0.191;

// The broad value is the regional humidity that cirrus and aerosol read, from
// the climate's saturation and the broad noise with a gain of 0.86, fitted to
// the clear/cloudy/storm occupancy of the cover and rain ramps that preceded
// the statistical cloud scheme: 67.6% clear, 24.4% cloudy, and 8.0% raining
// weather against a calibrated 65.9%, 25.0%, and 9.1%. Compromise: that tuned
// gain stands in for the upper-air humidity that cirrus need.
fn surface_water_vapor_field_from_noise(
    climate: SurfaceClimateSample,
    temperature_anomaly_c: f32,
    raw_noise: vec2<f32>,
) -> AtmosphereScalarField {
    let climate_temperature_c = climate.annual_mean_air_temperature_c
        + 0.5 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x
        + marine_air_climate_offset_c(climate);
    let ratio = latitude_curve_value(
        WATER_VAPOR_SATURATION_RATIO_MEAN,
        climate.latitude_degrees,
    )
        + latitude_curve_value(
            WATER_VAPOR_SATURATION_RATIO_DEVIATION,
            climate.latitude_degrees,
        ) / WATER_VAPOR_NOISE_DEVIATION * raw_noise.x;
    return AtmosphereScalarField(
        ratio * water_vapor_saturation_capacity_g_kg(
            climate_temperature_c + surface_air_anomalies_c(climate, temperature_anomaly_c).y,
            SEA_LEVEL_PRESSURE_HPA,
        ),
        max(
            water_vapor_saturation_capacity_g_kg(climate_temperature_c, SEA_LEVEL_PRESSURE_HPA)
                * (0.72 + 0.65 * 0.86 * raw_noise.y),
            0.0,
        ),
    );
}

fn surface_water_vapor_g_kg() -> f32 {
    return surface_water_vapor_g_kg_at(surface_position_m);
}

fn surface_current_air_temperature_c_from_atmosphere(
    surface_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    return climate.annual_mean_air_temperature_c
        + 0.5 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x
        + 0.5 * climate.diurnal_temperature_range_c
            * climate.diurnal_temperature_factor
        + surface_anomaly_c;
}

// The weather's surface air temperature. It offsets the land climate's air,
// which the scene shader also computes for the ground and snow, by the
// weather's daily range, `marine_air_climate_offset_c` and the marine share of
// the anomaly: built whole, it raised the forced scene shader's register use
// enough to cost it occupancy.
fn weather_air_temperature_c_from_atmosphere(
    surface_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    return surface_current_air_temperature_c_from_atmosphere(surface_anomaly_c, climate)
        + 0.5 * (weather_diurnal_temperature_range_c(climate)
            - climate.diurnal_temperature_range_c)
            * climate.diurnal_temperature_factor
        + marine_air_climate_offset_c(climate)
        + surface_air_anomalies_c(climate, surface_anomaly_c).x - surface_anomaly_c;
}

// The weather's surface air climate's departure from the land climate's air,
// both without their daily cycle: `marine_air_climate_c` less
// `seasonal_air_temperature_c` in crates/game/src/lib.rs.
fn marine_air_climate_offset_c(climate: SurfaceClimateSample) -> f32 {
    let land = climate.annual_mean_air_temperature_c
        + 0.5 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x;
    let water = water_temperature_c_from_climate(climate);
    return smoothstep(-2.0, 0.0, water)
        * (max(water, SEAWATER_FREEZING_POINT_C) - air_sea_difference_c(climate.latitude_degrees).x
            - land);
}

// Mirrors `surface_air_anomalies_c` in crates/game/src/lib.rs: the weather's
// surface air's departure from its climate without the daily cycle, then that
// of the air above the surface layer.
fn surface_air_anomalies_c(climate: SurfaceClimateSample, air_mass_anomaly_c: f32) -> vec2<f32> {
    let open_share = smoothstep(-2.0, 0.0, water_temperature_c_from_climate(climate));
    let marine_anomaly_c = seasonal_latitude_curve_value(
        MARINE_ANOMALY_SHARE_MEAN,
        MARINE_ANOMALY_SHARE_RANGE,
        climate.latitude_degrees,
    ) * air_mass_anomaly_c;
    let surface_anomaly_c = mix(air_mass_anomaly_c, marine_anomaly_c, open_share);
    return vec2<f32>(
        surface_anomaly_c,
        surface_anomaly_c + open_share * SURFACE_LAYER_EXCESS
            * (marine_anomaly_c - air_sea_difference_c(climate.latitude_degrees).x),
    );
}

fn ground_temperature_c_from_anomaly(
    elevation_m: f32,
    temperature_anomaly_c: f32,
) -> f32 {
    return ground_temperature_c_from_fields(
        elevation_m,
        temperature_anomaly_c,
        surface_climate_sample_at(surface_position_m),
    );
}

fn ground_temperature_c_from_fields(
    elevation_m: f32,
    temperature_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    let sea_level_temperature = climate.annual_mean_air_temperature_c
        + 0.42 * climate.seasonal_temperature_range_c * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.y
        + 0.15 * climate.diurnal_temperature_range_c
            * climate.diurnal_temperature_factor;
    return sea_level_temperature
        + 0.25 * temperature_anomaly_c
        - 0.0065 * max(elevation_m, 0.0);
}

fn ground_temperature_c(elevation_m: f32) -> f32 {
    return ground_temperature_c_from_anomaly(
        elevation_m,
        surface_air_temperature_anomaly_c_at(surface_position_m),
    );
}

fn water_temperature_c() -> f32 {
    return water_temperature_c_from_climate(
        surface_climate_sample_at(surface_position_m),
    );
}

fn water_temperature_c_from_climate(climate: SurfaceClimateSample) -> f32 {
    return water_temperature_c_at_season(climate, scene.seasonal_phase_factors.w);
}

// Mirrors `seasonal_water_temperature_c` in crates/game/src/lib.rs: the sea's
// temperature, below freezing where sea ice holds its deficit.
// `water_season` is the water's seasonal phase factor, between -1 and 1.
fn water_temperature_c_at_season(climate: SurfaceClimateSample, water_season: f32) -> f32 {
    let hemisphere = select(1.0, -1.0, climate.latitude_degrees < 0.0);
    return climate_latitude_curve(WATER_ANNUAL_MEAN_C, climate.latitude_degrees).x
        + 0.5 * climate_latitude_curve(WATER_SEASONAL_RANGE_C, climate.latitude_degrees).x
            * hemisphere * water_season;
}

fn climate_moisture_support_from_water_vapor(
    air_temperature_c: f32,
    pressure_hpa: f32,
    water_vapor_g_kg: f32,
) -> f32 {
    let relative_humidity = water_vapor_g_kg
        / water_vapor_saturation_capacity_g_kg(air_temperature_c, pressure_hpa);
    return smoothstep(0.45, 0.95, relative_humidity);
}

fn climate_moisture_support(air_temperature_c: f32) -> f32 {
    return climate_moisture_support_from_water_vapor(
        air_temperature_c,
        SEA_LEVEL_PRESSURE_HPA,
        surface_water_vapor_g_kg(),
    );
}

fn seasonal_snow_cover_from_fields(
    elevation_m: f32,
    temperature_anomaly_c: f32,
    water_vapor_g_kg: f32,
    climate: SurfaceClimateSample,
    rain: f32,
) -> f32 {
    let ground_temperature = ground_temperature_c_from_fields(
        elevation_m,
        temperature_anomaly_c,
        climate,
    );
    let surface_air_temperature = surface_current_air_temperature_c_from_atmosphere(
        temperature_anomaly_c,
        climate,
    );
    let air_temperature = surface_air_temperature - 0.0065 * max(elevation_m, 0.0);
    let weather_standard_deviation_c = seasonal_latitude_curve_value(
        TEMPERATURE_ANOMALY_P99_MEAN_C,
        TEMPERATURE_ANOMALY_P99_RANGE_C,
        climate.latitude_degrees,
    ) / 2.326;
    let freezing_probability = 1.0 / (
        1.0 + exp(1.702 * ground_temperature / weather_standard_deviation_c)
    );
    let snow_retention = 1.0 - pow(1.0 - freezing_probability, 3.0);
    let persistent_snow = snow_retention * (
        0.35
            + 0.65 * climate_moisture_support_from_water_vapor(
                air_temperature,
                pressure_at_height_hpa(
                    max(elevation_m, 0.0),
                    0.5 * (surface_air_temperature + air_temperature),
                ),
                water_vapor_g_kg,
            )
    );
    let snowfall_cold = 1.0 - liquid_precipitation_share(air_temperature);
    let fresh_snow = rain * snowfall_cold;
    let snow_before_melt = persistent_snow + fresh_snow * (1.0 - persistent_snow);
    let melt = smoothstep(0.0, 6.0, air_temperature);
    return snow_before_melt * (1.0 - 0.75 * melt);
}

fn seasonal_snow_cover(elevation_m: f32) -> f32 {
    let climate = surface_climate_sample_at(surface_position_m);
    let temperature_anomaly_c = surface_air_temperature_anomaly_c_from_climate(
        surface_position_m,
        climate,
    );
    return seasonal_snow_cover_from_fields(
        elevation_m,
        temperature_anomaly_c,
        surface_water_vapor_g_kg_from_climate(
            surface_position_m,
            temperature_anomaly_c,
            climate,
        ),
        climate,
        surface_cloud_weather.rain,
    );
}

fn local_snow_cover_from_atmosphere(
    elevation_m: f32,
    atmosphere: SurfaceAtmosphereSample,
) -> f32 {
    return seasonal_snow_cover_from_fields(
        elevation_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.water_vapor_g_kg,
        atmosphere.climate,
        surface_cloud_weather.rain,
    );
}

fn local_snow_cover(elevation_m: f32) -> f32 {
    return seasonal_snow_cover(elevation_m);
}

fn autumn_vegetation_amount_from_anomaly(
    elevation_m: f32,
    temperature_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    let annual_temperature = climate.annual_mean_air_temperature_c
        - 0.0065 * max(elevation_m, 0.0);
    // Texels of the baked surface with land ice give up their autumn colour,
    // which this onset, far above land ice's -8 °C in `solid_ice_sample`,
    // keeps invisible.
    let temperate = smoothstep(3.0, 10.0, annual_temperature)
        * (1.0 - smoothstep(18.0, 25.0, annual_temperature));
    let cooling = smoothstep(
        0.10,
        0.80,
        -climate.seasonal_latitude_factor * scene.seasonal_phase_factors.z,
    );
    let temperature = ground_temperature_c_from_fields(
        elevation_m,
        temperature_anomaly_c,
        climate,
    );
    let mild = smoothstep(-2.0, 8.0, temperature)
        * (1.0 - smoothstep(14.0, 20.0, temperature));
    return temperate * cooling * mild;
}

fn autumn_vegetation_amount(elevation_m: f32) -> f32 {
    let climate = surface_climate_sample_at(surface_position_m);
    return autumn_vegetation_amount_from_anomaly(
        elevation_m,
        surface_air_temperature_anomaly_c_from_climate(surface_position_m, climate),
        climate,
    );
}

fn vegetation_dormancy_from_anomaly(
    elevation_m: f32,
    temperature_anomaly_c: f32,
    climate: SurfaceClimateSample,
) -> f32 {
    return 1.0 - smoothstep(
        -2.0,
        8.0,
        ground_temperature_c_from_fields(elevation_m, temperature_anomaly_c, climate),
    );
}

fn vegetation_dormancy(elevation_m: f32) -> f32 {
    let climate = surface_climate_sample_at(surface_position_m);
    return vegetation_dormancy_from_anomaly(
        elevation_m,
        surface_air_temperature_anomaly_c_from_climate(surface_position_m, climate),
        climate,
    );
}

// The lunar and solar tides' angles.
fn tide_angles() -> vec2<f32> {
    let solar_hour_angle = TAU * (surface_local_solar_phase() - 0.5);
    let solar_longitude_phase = scene.world_phases_and_pixel_footprint_m.y - 0.25;
    let lunar_phase = scene.world_phases_and_pixel_footprint_m.z - solar_longitude_phase;
    let lunar_hour_angle = solar_hour_angle + TAU * lunar_phase;
    let phase_offset = TAU * surface_tidal_phase_offset;
    return 2.0 * (vec2<f32>(lunar_hour_angle, solar_hour_angle) + phase_offset);
}

fn tide_height_m() -> f32 {
    let angles = tide_angles();
    let lunar_tide = cos(angles.x);
    let solar_tide = 0.46 * cos(angles.y);
    return 0.5 * surface_tidal_range_m * (lunar_tide + solar_tide) / 1.46;
}

// The tide as a cos φ: its amplitude a and phase φ, the modulus and argument
// of e^(iθ_L) + 0.46 e^(iθ_S) scaled as `tide_height_m`. φ advances with
// the lunar tide's angle while the solar tide sets a and nudges φ over the
// spring-neap cycle.
fn tide_amplitude_and_phase() -> vec2<f32> {
    let angles = tide_angles();
    let sum = vec2<f32>(cos(angles.x), sin(angles.x)) + 0.46 * vec2<f32>(cos(angles.y), sin(angles.y));
    return vec2<f32>(0.5 * surface_tidal_range_m * length(sum) / 1.46, atan2(sum.y, sum.x));
}

// The game clock's day in seconds, and the turns the lunar tide's angle makes
// per turn of the Sun's hour angle: twice the Moon's hour angle, which gains
// a turn on the Sun's every 28-day phase cycle. Keep synchronized with
// WORLD_DAY_SECONDS and WORLD_LUNAR_PHASE_CYCLE_DAYS in crates/game/src/lib.rs.
const WORLD_DAY_SECONDS: f32 = 86400.0;
const LUNAR_TIDE_TURNS_PER_SOLAR_TURN: f32 = 2.0 * (1.0 + 1.0 / 28.0);

// The Sun's daily course at latitude φ under declination δ: μ₀ = sin φ sin δ
// + cos φ cos δ cos H. Its mean and amplitude, the hour angle of sunset from
// local noon, at cos H_s = -tan φ tan δ, so polar day takes the whole turn and
// polar night none, and the hour angle of local noon, which latitude phase
// turns half a turn past a pole.
struct SolarDay {
    mean: f32,
    amplitude: f32,
    sunset_hour_angle: f32,
    noon_hour_angle: f32,
};

fn solar_day(latitude_rad: f32, declination_rad: f32) -> SolarDay {
    let mean = sin(latitude_rad) * sin(declination_rad);
    let daily = cos(latitude_rad) * cos(declination_rad);
    let amplitude = abs(daily);
    return SolarDay(
        mean,
        amplitude,
        acos(clamp(-mean / max(amplitude, 1e-9), -1.0, 1.0)),
        select(0.0, PI, daily < 0.0),
    );
}

// Seconds of zenith sunlight that clear sky gives level ground between two
// hour angles of the Sun, ∫ max(0, μ₀) dt: in closed form,
// [sin φ sin δ H + cos φ cos δ sin H] / ω between sunrise and sunset.
// Compromise: the declination stays the present one over the span.
fn clear_sky_sunlit_seconds(
    latitude_rad: f32,
    declination_rad: f32,
    from_hour_angle: f32,
    to_hour_angle: f32,
) -> f32 {
    let sun = solar_day(latitude_rad, declination_rad);
    let sunlit = sunlit_hour_angle_integral(sun, to_hour_angle - sun.noon_hour_angle)
        - sunlit_hour_angle_integral(sun, from_hour_angle - sun.noon_hour_angle);
    return sunlit * WORLD_DAY_SECONDS / TAU;
}

// The integral of max(0, μ₀) over a whole day's hour angle.
fn daily_sunlit_hour_angle(sun: SolarDay) -> f32 {
    let sunset = sun.sunset_hour_angle;
    return 2.0 * (sun.mean * sunset + sun.amplitude * sin(sunset));
}

// The integral of max(0, μ₀) over the hour angle from local noon
// `from_noon`, from a local midnight before it.
fn sunlit_hour_angle_integral(sun: SolarDay, from_noon: f32) -> f32 {
    let sunset = sun.sunset_hour_angle;
    let day = daily_sunlit_hour_angle(sun);
    let turns = floor((from_noon + PI) / TAU);
    let lit = clamp(from_noon - TAU * turns, -sunset, sunset);
    return turns * day + sun.mean * (lit + sunset) + sun.amplitude * (sin(lit) + sin(sunset));
}

// Priestley and Taylor's (1972, Mon. Weather Rev. 100) α of the equilibrium
// evaporation of a wet surface, and the light above the atmosphere, 1360.8
// W/m² (Kopp and Lean 2011, Geophys. Res. Lett. 38), with water's latent heat
// of vaporization near 20 °C and air's heat capacity as FAO-56 (Allen et al.
// 1998) takes them.
const PRIESTLEY_TAYLOR_ALPHA: f32 = 1.26;
const SOLAR_CONSTANT_W_M2: f32 = 1360.8;
const WATER_LATENT_HEAT_J_KG: f32 = 2.45e6;
const AIR_HEAT_CAPACITY_J_KG_K: f32 = 1013.0;

// The water a wet surface of linear luminance `albedo` evaporates in clear
// sky over `sunlit_seconds` from `clear_sky_sunlit_seconds`, in mm: α ε R_n /
// L_v by Priestley and Taylor, with ε = s / (s + c_p/L_v) for the slope s of
// saturation specific humidity with temperature in air at `air_temperature_c`.
// The net radiation R_n is the sunlight the surface absorbs. Compromises:
// zenith clear-sky transmittance stands in at every Sun height; R_n leaves
// out longwave loss and the heat the ground takes; and the present air
// temperature stands in for the span's.
fn clear_sky_evaporation_mm(sunlit_seconds: f32, albedo: f32, air_temperature_c: f32) -> f32 {
    let saturation_slope = 1e-3 * saturation_growth_per_c(air_temperature_c)
        * water_vapor_saturation_capacity_g_kg(air_temperature_c, SEA_LEVEL_PRESSURE_HPA);
    let equilibrium = saturation_slope
        / (saturation_slope + AIR_HEAT_CAPACITY_J_KG_K / WATER_LATENT_HEAT_J_KG);
    return PRIESTLEY_TAYLOR_ALPHA * equilibrium * (1.0 - albedo) * SOLAR_CONSTANT_W_M2
        * zenith_clear_sky_light() * sunlit_seconds / WATER_LATENT_HEAT_J_KG;
}

fn tide_reference_range_m() -> f32 {
    return surface_tidal_range_m;
}

struct SurfaceTideSample {
    response: TerrainNoiseSample,
    lag: TerrainNoiseSample,
}

var<private> surface_tide_sample: SurfaceTideSample;

fn surface_tide_sample_from_circle(
    position_m: vec2<f32>,
    circle_position: vec4<f32>,
) -> SurfaceTideSample {
    return SurfaceTideSample(
        spatial_weather_fractal_sample_from_circle(
            TIDE_RESPONSE_NOISE_FIELD,
            position_m,
            circle_position,
            131072.0,
            3u,
            3u,
        ),
        spatial_weather_fractal_sample_from_circle(
            TIDE_LAG_NOISE_FIELD,
            position_m,
            circle_position,
            131072.0,
            3u,
            3u,
        ),
    );
}

fn surface_tide_sample_at(position_m: vec2<f32>) -> SurfaceTideSample {
    return surface_tide_sample_from_circle(
        position_m,
        periodic_noise_circle_position(position_m),
    );
}

fn ocean_tide_height_sample(
    atmosphere: SurfaceAtmosphereSample,
    tide: SurfaceTideSample,
) -> TerrainNoiseSample {
    // The seeded range and lag stand in for unresolved basin resonance.
    let tidal_range_m = 1.25 + 0.75 * tide.response.value;
    let tidal_range_gradient = 0.75 * tide.response.gradient;
    let tidal_phase = 0.08 * tide.lag.value;
    let tidal_phase_gradient = 0.08 * tide.lag.gradient;
    let solar_hour_angle = TAU * (atmosphere.climate.local_solar_phase - 0.5);
    let solar_longitude_phase = scene.world_phases_and_pixel_footprint_m.y - 0.25;
    let lunar_phase = scene.world_phases_and_pixel_footprint_m.z - solar_longitude_phase;
    let lunar_hour_angle = solar_hour_angle + TAU * lunar_phase;
    let lunar_angle = 2.0 * (lunar_hour_angle + TAU * tidal_phase);
    let solar_angle = 2.0 * (solar_hour_angle + TAU * tidal_phase);
    let tide_sum = cos(lunar_angle) + 0.46 * cos(solar_angle);
    let angle_gradient = vec2<f32>(
        TAU * scene.inverse_world_size_m.x,
        0.0,
    )
        + TAU * tidal_phase_gradient;
    let tide_sum_gradient = (-2.0 * sin(lunar_angle) - 0.92 * sin(solar_angle))
        * angle_gradient;
    let tide_height_m = 0.5 * tidal_range_m * tide_sum / 1.46;
    let tide_gradient = 0.5 / 1.46
        * (tide_sum * tidal_range_gradient + tidal_range_m * tide_sum_gradient);
    return TerrainNoiseSample(tide_height_m, tide_gradient);
}

fn initialize_surface_tide_from_circle(circle_position: vec4<f32>) {
    initialize_surface_tide_from_sample(surface_tide_sample_from_circle(
        surface_position_m,
        circle_position,
    ));
}

fn initialize_surface_tide_from_sample(sample: SurfaceTideSample) {
    surface_tide_sample = sample;
    surface_tidal_range_m = 1.25 + 0.75 * surface_tide_sample.response.value;
    surface_tidal_phase_offset = 0.08 * surface_tide_sample.lag.value;
}

fn initialize_surface_tide() {
    initialize_surface_tide_from_circle(
        periodic_noise_circle_position(surface_position_m),
    );
}

fn initialize_surface_tide_value() {
    let circle_position = periodic_noise_circle_position(surface_position_m);
    surface_tidal_range_m = 1.25 + 0.75 * spatial_weather_fractal_from_circle(
        TIDE_RESPONSE_NOISE_FIELD,
        surface_position_m,
        circle_position,
        131072.0,
        3u,
        3u,
    );
    surface_tidal_phase_offset = 0.08 * spatial_weather_fractal_from_circle(
        TIDE_LAG_NOISE_FIELD,
        surface_position_m,
        circle_position,
        131072.0,
        3u,
        3u,
    );
}

fn regional_cloud_drivers_from_fields(
    climate: SurfaceClimateSample,
    broad_surface_temperature_anomaly_c: f32,
    broad_water_vapor_g_kg: f32,
    deck: vec2<f32>,
    stratus_cover: f32,
) -> RegionalCloudDrivers {
    let climate_air_temperature_c = climate.annual_mean_air_temperature_c
        + 0.5 * climate.seasonal_temperature_range_c
            * climate.seasonal_latitude_factor
            * scene.seasonal_phase_factors.x
        + marine_air_climate_offset_c(climate);
    let climate_water_vapor_g_kg = select(
        0.0,
        0.72 * water_vapor_saturation_capacity_g_kg(
            climate_air_temperature_c,
            SEA_LEVEL_PRESSURE_HPA,
        ),
        environment_feature_visibility().z > 0.0,
    );
    let regional_water_vapor_g_kg = mix(
        climate_water_vapor_g_kg,
        broad_water_vapor_g_kg,
        0.20,
    );
    let regional_air_temperature_c = climate_air_temperature_c
        + broad_surface_temperature_anomaly_c;
    let relative_humidity = regional_water_vapor_g_kg
        / water_vapor_saturation_capacity_g_kg(regional_air_temperature_c, SEA_LEVEL_PRESSURE_HPA);
    return RegionalCloudDrivers(
        relative_humidity,
        smoothstep(0.45, 0.95, relative_humidity),
        deck.x,
        deck.y,
        stratus_cover,
    );
}

fn regional_cloud_drivers_from_atmosphere(
    atmosphere: SurfaceAtmosphereSample,
    deck: vec2<f32>,
    stratus_cover: f32,
) -> RegionalCloudDrivers {
    return regional_cloud_drivers_from_fields(
        atmosphere.climate,
        atmosphere.broad_temperature_anomaly_c,
        atmosphere.broad_water_vapor_g_kg,
        deck,
        stratus_cover,
    );
}

fn cloud_weather_from_atmosphere(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
) -> CloudWeatherSample {
    if environment_feature_visibility().w <= 0.0 {
        return cloud_weather_from_atmosphere_and_upper_air(
            atmosphere,
            0.0,
            vec2<f32>(0.0),
            vec2<f32>(0.0),
            vec2<f32>(0.0),
        );
    }
    let upper_air_temperature_c = upper_air_temperature_500_hpa_c_from_atmosphere(
        position_m,
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    let climate_temperature_gradient =
        climate_air_temperature_gradient_at(position_m, atmosphere.climate);
    return cloud_weather_from_atmosphere_and_upper_air(
        atmosphere,
        upper_air_temperature_c,
        resolved_surface_wind_gradient_at(position_m, atmosphere.pressure),
        surface_glide_conditions(atmosphere, climate_temperature_gradient),
        climate_deck(
            position_m,
            atmosphere,
            upper_air_temperature_c,
            climate_temperature_gradient,
        ).xy,
    );
}

// The regional deck's cover, optical depth, and rain index: the cloud of the
// surface air that the climate pressure band and the zonal belts lift, as
// `derive_weather` in crates/game/src/lib.rs takes its cover, which records
// the compromises.
fn climate_deck(
    position_m: vec2<f32>,
    atmosphere: SurfaceAtmosphereSample,
    upper_air_temperature_c: f32,
    climate_temperature_gradient: vec2<f32>,
) -> vec3<f32> {
    var climate_atmosphere = atmosphere;
    climate_atmosphere.pressure.gradient_m_s = atmosphere.pressure.climate_gradient_m_s;
    climate_atmosphere.pressure.hessian_per_s = atmosphere.pressure.climate_hessian_per_s;
    let air_temperature_c = weather_air_temperature_c_from_atmosphere(
        atmosphere.temperature_anomaly.value,
        atmosphere.climate,
    );
    let relative_humidity = atmosphere.water_vapor_g_kg
        / water_vapor_saturation_capacity_g_kg(air_temperature_c, SEA_LEVEL_PRESSURE_HPA);
    let condensation_level_m = CONDENSATION_LEVEL_M_PER_C
        * max(air_temperature_c - dew_point_c(air_temperature_c, relative_humidity), 0.0);
    let lifted_m = surface_air_lift(
        air_temperature_c,
        upper_air_temperature_c,
        1013.25 + atmosphere.pressure.departure_hpa,
        condensation_level_m,
        resolved_surface_wind_gradient_at(position_m, climate_atmosphere.pressure),
        surface_glide_conditions(climate_atmosphere, climate_temperature_gradient),
    ).y;
    let cloud = low_cloud(atmosphere.water_vapor_g_kg, air_temperature_c, max(lifted_m, 0.0));
    return vec3<f32>(cloud.x, cloud.z, cloud.y);
}

// As `derive_weather` in crates/game/src/lib.rs lifts and glides surface air
// through the boundary layer and on along the moist isentropes: the ascent
// through the layer, then the lift with the moist glide, of surface air at
// `air_temperature_c` below 500 hPa air at `upper_air_temperature_c` and under
// sea-level pressure `pressure_hpa`.
// `wind_gradient` and `glide` are what `resolved_surface_wind_gradient_at` and
// `surface_glide_conditions` return.
fn surface_air_lift(
    air_temperature_c: f32,
    upper_air_temperature_c: f32,
    pressure_hpa: f32,
    condensation_level_m: f32,
    wind_gradient: vec2<f32>,
    glide: vec2<f32>,
) -> vec2<f32> {
    let column_height_500_hpa_m = DRY_AIR_SCALE_HEIGHT_M_PER_K
        * (0.5 * (air_temperature_c + upper_air_temperature_c) + 273.15)
        * log(pressure_hpa / 500.0);
    let static_stability_c_per_m = DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        - (air_temperature_c - upper_air_temperature_c) / column_height_500_hpa_m;
    var stretching_per_s = wind_gradient.x;
    if static_stability_c_per_m > 0.0 {
        stretching_per_s += glide.x / (static_stability_c_per_m * BOUNDARY_LAYER_DEPTH_M);
    }
    var ascent_m = BOUNDARY_LAYER_DEPTH_M * stretching_per_s
        / length(vec3<f32>(stretching_per_s, wind_gradient.y, RESOLVED_PRESSURE_EVOLUTION_PER_S));
    if static_stability_c_per_m <= 0.0 && glide.x != 0.0 {
        ascent_m = BOUNDARY_LAYER_DEPTH_M * sign(glide.x);
    }
    var lifted_m = ascent_m;
    if ascent_m > 0.0 && glide.x > 0.0 {
        var condensation_level_reach = 1.0;
        if ascent_m < condensation_level_m {
            condensation_level_reach = ascent_m / condensation_level_m;
        }
        let condensation_temperature_c = air_temperature_c
            - DRY_ADIABATIC_LAPSE_RATE_C_PER_M * condensation_level_m;
        let layer_temperature_c = 0.5
            * (condensation_temperature_c + upper_air_temperature_c);
        let layer_pressure_hpa = 0.5 * (
            pressure_at_height_hpa(
                condensation_level_m,
                0.5 * (air_temperature_c + condensation_temperature_c),
            ) + 500.0
        );
        let moist_stability_c_per_m = max(
            saturated_adiabatic_lapse_rate_c_per_m(layer_temperature_c, layer_pressure_hpa)
                - DRY_ADIABATIC_LAPSE_RATE_C_PER_M + static_stability_c_per_m,
            0.0,
        );
        let glide_m = glide.x / length(vec2<f32>(moist_stability_c_per_m, glide.y))
            / length(vec3<f32>(wind_gradient, RESOLVED_PRESSURE_EVOLUTION_PER_S));
        let headroom_m = column_height_500_hpa_m - ascent_m;
        lifted_m += condensation_level_reach * headroom_m * glide_m
            / length(vec2<f32>(headroom_m, glide_m));
    }
    return vec2<f32>(ascent_m, lifted_m);
}

// Physical, published: the ratio of entrainment heat flux at a convective
// mixed layer's top to the surface heat flux (Tennekes 1973, J. Atmos. Sci. 30).
const MIXED_LAYER_ENTRAINMENT_FLUX_RATIO: f32 = 0.2;

// `wind_gradient` and `glide` are what `resolved_surface_wind_gradient_at` and
// `surface_glide_conditions` return, and `deck` the cover and optical depth
// that `climate_deck` returns.
fn cloud_weather_from_atmosphere_and_upper_air(
    atmosphere: SurfaceAtmosphereSample,
    upper_air_temperature_c: f32,
    wind_gradient: vec2<f32>,
    glide: vec2<f32>,
    deck: vec2<f32>,
) -> CloudWeatherSample {
    if environment_feature_visibility().w <= 0.0 {
        return CloudWeatherSample(
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            RegionalCloudDrivers(0.0, 0.0, 0.0, 0.0, 0.0),
        );
    }
    let pressure_sample = atmosphere.pressure;
    let pressure = vec3<f32>(
        1013.25 + pressure_sample.departure_hpa,
        pressure_sample.gradient_m_s / 6000.0,
    );
    let surface_anomaly = atmosphere.temperature_anomaly;
    let air_temperature_c = weather_air_temperature_c_from_atmosphere(
        surface_anomaly.value,
        atmosphere.climate,
    );
    let saturation_capacity_g_kg = water_vapor_saturation_capacity_g_kg(
        air_temperature_c,
        SEA_LEVEL_PRESSURE_HPA,
    );
    let relative_humidity = atmosphere.water_vapor_g_kg / saturation_capacity_g_kg;
    let temperature_gradient = surface_anomaly.gradient;
    // Lapse rates of 5.1–8.7 K/km to 500 hPa, between moist and dry adiabatic,
    // stand in for a parcel buoyancy index.
    let instability = smoothstep(
        28.0,
        48.0,
        air_temperature_c - upper_air_temperature_c,
    );
    // Low pressure, pressure gradient, and fronts stand in for stratiform
    // ascent in the stratiform index, which weakens cumulus organisation and
    // softens deck edges.
    let pressure_lift = 1.0 - smoothstep(990.0, 1012.0, pressure.x);
    let gradient_lift = smoothstep(0.0002, 0.0015, length(pressure.yz));
    let frontal_lift = smoothstep(
        0.00005,
        0.0005,
        length(temperature_gradient),
    );
    let lift = clamp(
        0.25 * pressure_lift + 0.55 * gradient_lift + 0.20 * frontal_lift,
        0.0,
        1.0,
    );
    // Espy's lifting condensation level of the surface air.
    let condensation_level_m = CONDENSATION_LEVEL_M_PER_C
        * max(air_temperature_c - dew_point_c(air_temperature_c, relative_humidity), 0.0);
    let surface_lift = surface_air_lift(
        air_temperature_c,
        upper_air_temperature_c,
        pressure.x,
        condensation_level_m,
        wind_gradient,
        glide,
    );
    let ascent_m = surface_lift.x;
    let lifted_m = surface_lift.y;
    let low = low_cloud(atmosphere.water_vapor_g_kg, air_temperature_c, max(lifted_m, 0.0));
    // Over land, the day's warming grows a convective mixed layer into the
    // free troposphere, and thermals lift surface air to its top. By
    // Tennekes's (1973) zero-order-jump model with entrainment flux ratio A,
    // the top stands (1 + 2A) / (1 + A) times the land's warming since the
    // daily minimum over the potential-temperature lapse γθ = Γd − Γ above it,
    // with Γ the daily-mean lapse rate to 500 hPa, beyond which that γθ no
    // longer holds. Compromise: the warming is taken from the full half range
    // below the daily mean, which overstates it where the day's first harmonic
    // of sunlight is below 0.05, at polar night's margins, where the range is
    // at most about 1 K. Compromise: the thermals lift the weather's air,
    // which follows the open ocean's seasons and daily cycle, though the
    // instability that organises them into cumulus is the land's air's, as
    // `land_convection` takes it. Compromise: only rendered cumulus take this
    // lift, so afternoon land has no thermal low cloud or showers;
    // ARCHITECTURE.md records why.
    let diurnal_departure_c = 0.5 * atmosphere.climate.diurnal_temperature_range_c
        * atmosphere.climate.diurnal_temperature_factor;
    let daily_mean_air_temperature_c = air_temperature_c
        - 0.5 * weather_diurnal_temperature_range_c(atmosphere.climate)
            * atmosphere.climate.diurnal_temperature_factor;
    let height_500_hpa_m = DRY_AIR_SCALE_HEIGHT_M_PER_K
        * (0.5 * (daily_mean_air_temperature_c + upper_air_temperature_c) + 273.15)
        * log(pressure.x / 500.0);
    let free_stability_c_per_m = DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        - (daily_mean_air_temperature_c - upper_air_temperature_c) / height_500_hpa_m;
    var mixed_layer_top_m = height_500_hpa_m;
    if free_stability_c_per_m > 0.0 {
        mixed_layer_top_m = min(
            (1.0 + 2.0 * MIXED_LAYER_ENTRAINMENT_FLUX_RATIO)
                / (1.0 + MIXED_LAYER_ENTRAINMENT_FLUX_RATIO)
                * (diurnal_departure_c + 0.5 * atmosphere.climate.diurnal_temperature_range_c)
                / free_stability_c_per_m,
            height_500_hpa_m,
        );
    }

    var weather: CloudWeatherSample;
    weather.relative_humidity = relative_humidity;
    weather.condensation_level_m = condensation_level_m;
    weather.instability = instability;
    weather.lift = lift;
    weather.ascent_m = ascent_m;
    weather.low_coverage = low.x;
    weather.thermal_coverage = low_cloud(
        atmosphere.water_vapor_g_kg,
        air_temperature_c,
        max(lifted_m, mixed_layer_top_m),
    ).x;
    weather.rain = low.y;
    weather.liquid_precipitation_share = liquid_precipitation_share(air_temperature_c);
    weather.stratiform = clamp(
        smoothstep(0.78, 1.05, relative_humidity)
            * (1.0 - instability)
            * smoothstep(0.18, 0.75, lift),
        0.0,
        1.0,
    );
    // The lagged diurnal response peaks in the afternoon; convection over
    // water needs open water warmer than the air above it, since sea ice
    // insulates the air from the water beneath. Compromise: the open share is
    // that of water at the climate's temperature, without the seeded anomaly
    // that places the ice, so near the ice edge cumulus ignore where the ice
    // lies: they stay off the water it leaves open and can form over its
    // outlying floes. Over land the instability that convection needs is that
    // of the land's air, which the day heats, as the ground's; over water it
    // is the weather's.
    let land_air_temperature_c = surface_current_air_temperature_c_from_atmosphere(
        surface_anomaly.value,
        atmosphere.climate,
    );
    weather.land_convection = smoothstep(
        0.0,
        0.5,
        atmosphere.climate.diurnal_temperature_factor,
    ) * smoothstep(
        0.12,
        0.68,
        smoothstep(28.0, 48.0, land_air_temperature_c - upper_air_temperature_c),
    );
    let water_temperature_c = water_temperature_c_from_climate(atmosphere.climate);
    weather.sea_convection = smoothstep(-2.0, 0.0, water_temperature_c) * smoothstep(
        -0.5,
        2.0,
        max(water_temperature_c, SEAWATER_FREEZING_POINT_C) - air_temperature_c,
    ) * smoothstep(0.12, 0.68, instability);
    // The scene evaluates the stratus per pixel: storing it on the
    // environment-field lattice pushes the forced scene pipelines past their
    // occupancy step.
    weather.regional = regional_cloud_drivers_from_atmosphere(
        atmosphere,
        deck,
        boundary_layer_stratus_cover(
            air_temperature_c,
            pressure.x,
            condensation_level_m,
            surface_anomaly.value,
            atmosphere.climate,
        ),
    );
    return weather;
}

fn land_fraction_from_broad_elevation_m(elevation_m: f32) -> f32 {
    return smoothstep(-1.0, 1.0, elevation_m);
}

// Weather under a cloud, with the land share beneath it.
fn cloud_weather_with_land_at(position_m: vec2<f32>) -> CloudWeatherSample {
    var weather = cloud_weather_at(position_m);
    weather.land_fraction = land_fraction_from_broad_elevation_m(
        broad_landform_elevation_m(position_m),
    );
    return weather;
}

fn cloud_weather_field_at(position_m: vec2<f32>) -> CloudWeatherFieldSample {
    let atmosphere = surface_atmosphere_sample_at(position_m);
    return CloudWeatherFieldSample(
        atmosphere,
        cloud_weather_from_atmosphere(position_m, atmosphere),
    );
}

fn cloud_weather_at(position_m: vec2<f32>) -> CloudWeatherSample {
    return cloud_weather_field_at(position_m).weather;
}

fn surface_gust_velocity_m_s_at(
    position_m: vec2<f32>,
    pressure: PressureFieldSample,
    resolved_surface_wind_m_s: vec2<f32>,
    upper_wind_m_s: vec2<f32>,
) -> vec2<f32> {
    return surface_gust_velocity_m_s_from_weather(
        pressure.surface_gust_signal,
        cloud_weather_at(position_m),
        resolved_surface_wind_m_s,
        upper_wind_m_s,
    );
}

fn surface_gust_velocity_m_s_from_weather(
    gust_signal: f32,
    weather: CloudWeatherSample,
    resolved_surface_wind_m_s: vec2<f32>,
    upper_wind_m_s: vec2<f32>,
) -> vec2<f32> {
    let mechanical_gust_speed_m_s = 0.27
        * (1.0 + 0.35 * weather.instability)
        * length(resolved_surface_wind_m_s);
    var condensation_level_reach = 0.0;
    if weather.ascent_m > 0.0 {
        condensation_level_reach = 1.0;
        if weather.ascent_m < weather.condensation_level_m {
            condensation_level_reach = weather.ascent_m / weather.condensation_level_m;
        }
    }
    let convective_activity = weather.instability * condensation_level_reach;
    let convective_gust_speed_m_s = 0.60
        * convective_activity
        * max(length(upper_wind_m_s) - length(resolved_surface_wind_m_s), 0.0);
    var gust_velocity_m_s = vec2<f32>(0.0);
    if length(resolved_surface_wind_m_s) > 0.0 {
        gust_velocity_m_s += mechanical_gust_speed_m_s
            * normalize(resolved_surface_wind_m_s);
    }
    if length(upper_wind_m_s) > 0.0 {
        gust_velocity_m_s += convective_gust_speed_m_s * normalize(upper_wind_m_s);
    }
    return gust_signal * gust_velocity_m_s;
}

fn relative_humidity() -> f32 {
    return surface_cloud_weather.relative_humidity;
}

fn low_cloud_coverage() -> f32 {
    return surface_cloud_weather.low_coverage;
}

fn rain_intensity() -> f32 {
    return surface_cloud_weather.rain;
}

fn wind_shear_amount() -> f32 {
    return smoothstep(4.0, 15.0, length(upper_wind_m_s() - surface_wind_m_s()));
}

fn production_tuning() -> SceneTuning {
    return SceneTuning(
        vec4<f32>(1.0, 1.0, LANDFORM_SHADOW_REACH_M, 0.0),
        vec4<f32>(1.0, 0.0, 0.0, 0.0),
    );
}
