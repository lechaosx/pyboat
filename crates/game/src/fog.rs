//! Fog on the sea: the cloud of surface air that nothing lifts.
//!
//! `crates/browser/src/shader/fog-layer.wgsl` mirrors what a view needs
//! of it.

use simulation::WorldGeometry;

use crate::{
    DRY_ADIABATIC_LAPSE_RATE_C_PER_M, DRY_AIR_GAS_CONSTANT_J_KG_K, DRY_AIR_SCALE_HEIGHT_M_PER_K,
    ProceduralWeather, SEA_LEVEL_PRESSURE_HPA, SURFACE_CRITICAL_RELATIVE_HUMIDITY, Vector, hash32,
    noise_key, parcel_condensation, terrain_simplex_noise_2d,
};

/// Fog where a pattern of patches gives the air some excess of water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub top_m: f32,
    /// Of the whole layer, in visible light.
    pub optical_depth: f32,
}

/// The fog that the weather makes over a region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLayer {
    /// The air's water above saturation, in spreads of the cloud scheme.
    pub excess: f32,
    /// The top over an excess of one spread, and the optical depth.
    pub top_m: f32,
    pub optical_depth: f32,
}

impl FogLayer {
    /// The water above saturation condenses and grows upward as in an
    /// adiabatic cloud. Compromise: fog's depth follows from its cooling and
    /// mixing over hours, which the model lacks, so its top lies as far above
    /// the sea as its air would have to sink to clear.
    ///
    /// `pattern` is what `fog_pattern` returns.
    pub fn fog(self, pattern: FogPattern) -> Fog {
        let excess = (self.excess + pattern.patches).max(0.0);
        Fog {
            top_m: self.top_m * excess,
            optical_depth: self.optical_depth * excess * excess * libm::expf(pattern.wisps),
        }
    }
}

/// Air that wind stirs down to the sea warms as it sinks, and holds more water.
/// The layer it stirs is as deep as a bulk Richardson number of 0.25 allows,
/// and its air sinks by half of that at the dry adiabatic rate, which makes
/// 0.25 θ U² / (2 c_p Δθ) under an inversion of Δθ. Compromise: one inversion
/// of 14 K for all fog, chosen so that thick fog is rare in winds over 12 m/s.
const STIRRED_WARMING_C_PER_M2_S2: f32 = 0.0025;

/// The fog layer of this weather, by the scheme and droplets of `low_cloud`.
pub fn fog_layer(weather: &ProceduralWeather) -> FogLayer {
    let wind_m_s = weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s;
    let temperature_c =
        weather.surface_air_temperature_c + STIRRED_WARMING_C_PER_M2_S2 * wind_m_s.length_squared();
    let parcel = parcel_condensation(temperature_c, SEA_LEVEL_PRESSURE_HPA);
    let temperature_k = temperature_c + 273.15;
    let spread = 1.0 - SURFACE_CRITICAL_RELATIVE_HUMIDITY;
    // Water condensed per metre of rise, relative to a spread's.
    let top_m = spread
        / (parcel.saturation_growth_per_c * DRY_ADIABATIC_LAPSE_RATE_C_PER_M
            - 1.0 / (DRY_AIR_SCALE_HEIGHT_M_PER_K * temperature_k));
    let water_kg_m3 = 1.0e-3
        * parcel.latent_heating_factor
        * spread
        * parcel.saturation_g_kg
        * 100.0
        * SEA_LEVEL_PRESSURE_HPA
        / (DRY_AIR_GAS_CONSTANT_J_KG_K * temperature_k);
    let inverse_radius_per_m =
        parcel.liquid_share / 10.0e-6 + (1.0 - parcel.liquid_share) / 30.0e-6;
    FogLayer {
        excess: (weather.primary.water_vapor_g_kg - parcel.saturation_g_kg)
            / (spread * parcel.saturation_g_kg),
        top_m,
        // 3/2 of the water path over the droplets' radius and water's density,
        // the water doubling from the sea to the top.
        optical_depth: 1.5 * 1.5 * water_kg_m3 * top_m * inverse_radius_per_m / 1000.0,
    }
}

const FOG_NOISE_FIELD: u32 = 95;
const COARSEST_FOG_WAVELENGTH_M: f32 = 1_920.0;
/// Each octave's wavelength over the next one's.
const FOG_LACUNARITY: f32 = 2.5;
pub const FOG_OCTAVES: usize = 8;
/// The first octaves are patches, calibrated to spread as widely as the cloud
/// scheme's triangle, and the rest wisps.
const FOG_PATCH_OCTAVES: usize = 2;
const FOG_AMPLITUDES: [f32; FOG_OCTAVES] = [0.87, 0.44, 0.6, 0.45, 0.34, 0.25, 0.19, 0.14];
/// The finer ones only fray the picture, which folds them.
const FOG_HIDING_OCTAVES: usize = 5;

/// An octave of the pattern: two patterns that take turns, each carried by the
/// wind and replaced while the other one shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogOctave {
    /// Seconds from the middle of each pattern's life.
    pub ages_s: [f32; 2],
    /// Weights, whose squares add up to one.
    pub weights: [f32; 2],
    pub keys: [u32; 2],
    pub wavelength_m: f32,
    pub amplitude: f32,
}

pub fn fog_octave(match_seed: u64, octave: usize, seconds: f64) -> FogOctave {
    let wavelength_m = COARSEST_FOG_WAVELENGTH_M / libm::powf(FOG_LACUNARITY, octave as f32);
    // Patterns last as the eddies of their size turn over.
    let life_s = f64::from(60.0 * libm::powf(wavelength_m / 120.0, 2.0 / 3.0));
    // Octaves change over at different moments.
    let lives = seconds / life_s + 0.37 * octave as f64;
    let turns = [0.0, 0.5].map(|offset| {
        let life = (lives + offset).round();
        let age = lives + offset - life;
        (
            (age * life_s) as f32,
            (std::f64::consts::PI * age).cos() as f32,
            hash32(
                noise_key(match_seed, FOG_NOISE_FIELD, octave)
                    ^ (2.0 * (life - offset)) as i64 as u32,
            ),
        )
    });
    FogOctave {
        ages_s: turns.map(|turn| turn.0),
        weights: turns.map(|turn| turn.1),
        keys: turns.map(|turn| turn.2),
        wavelength_m,
        amplitude: FOG_AMPLITUDES[octave],
    }
}

/// How a place's fog differs from its region's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FogPattern {
    /// The unresolved water, in spreads of the cloud scheme.
    pub patches: f32,
    /// The logarithm of the factor by which wisps thin and thicken the fog.
    /// Compromise: a real bank's depth evens out anything as small as a wisp,
    /// but wisps show that the air moves over a boat.
    pub wisps: f32,
}

/// The pattern that the wind carries along. `wind_m_s` is the wind without
/// gusts. Compromise: the wind of this place moves a pattern up to 190 s old,
/// so where the wind varies, large patches drift tens of degrees off it.
pub fn fog_pattern(
    world_geometry: WorldGeometry,
    match_seed: u64,
    seconds: f64,
    position_m: Vector,
    wind_m_s: Vector,
) -> FogPattern {
    let mut pattern = FogPattern::default();
    for index in 0..FOG_HIDING_OCTAVES {
        let octave = fog_octave(match_seed, index, seconds);
        let sum = if index < FOG_PATCH_OCTAVES {
            &mut pattern.patches
        } else {
            &mut pattern.wisps
        };
        for turn in 0..2 {
            *sum += octave.amplitude
                * octave.weights[turn]
                * terrain_simplex_noise_2d(
                    world_geometry,
                    octave.keys[turn],
                    position_m - octave.ages_s[turn] * wind_m_s,
                    octave.wavelength_m,
                );
        }
    }
    pattern
}
