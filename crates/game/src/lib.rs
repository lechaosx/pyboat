//! Procedural transcendental functions use `libm` so native and WebAssembly
//! builds do not silently diverge through platform math implementations.
//! Square roots and floors are exact on every platform, so they come from the
//! standard library, which has WebAssembly's own instructions for them.

mod floes;
pub mod fog;
mod ocean;
mod open_water;
mod start;
mod surf_arrivals;

use ocean::procedural_wave_state;
pub use ocean::{
    HullSurface, OCEAN_GAMEPLAY_WINDOW, OCEAN_WAVE_BAND_COUNT, OCEAN_WAVE_BANDS_PER_OCTAVE,
    OCEAN_WAVE_DIRECTIONS, OCEAN_WAVE_LONGEST_M, OceanWaveForcing, OceanWaveMode, OceanWaveTable,
    SeaComponents, SurfaceFit, Swell, SwellClock, Waterplane, WaveComponent, WindSea,
    background_swell, hull_wave_fit, hull_wave_fit_of_sea, ocean_wave_state, ocean_wave_table,
    sea_components, sea_orbital_displacement_m, surface_drift_m_s, swell_climate_knots, wind_sea,
    wind_sea_components, wind_sea_slope_variance,
};
pub use open_water::{
    OPEN_WATER_GRID_NODES, OPEN_WATER_SECTORS, OpenWater, OpenWaterGrid, open_water,
};
use physics::glamx::Vec2 as Vector;
use physics::prelude::Vector as PhysicsVector;
use simulation::{
    BoatMotion, BoatParameters, Environment, HullParameters, MotionIntent, TICKS_PER_SECOND,
    WorldGeometry,
};
pub use start::{match_start_m, start_roughness};
pub use surf_arrivals::SurfArrivals;

const TICK_SECONDS: f64 = 1.0 / TICKS_PER_SECOND as f64;
const WIND_WEIBULL_SCALE_M_S: f64 = 9.0;
// With these gains, unsheltered wind speed at a fixed place and time follows a
// Weibull distribution whose shape k and scale lambda depend on the place, from
// about 1.7 to 1.8 and, at the equinoxes, 8.5 to 9.7 m/s; at 30–60° lambda
// falls to about 7–8 m/s in summer and rises to about 10–11 m/s in winter. Over
// places and seasons the resolved wind fits WIND_CLIMATE_WEIBULL in
// ocean-waves.wgsl. The gains are gameplay calibration, not pressure
// amplitudes transferred from Earth data.
const PRESSURE_SIMPLEX_SCALE: f32 = 0.495;
const PRESSURE_EVOLUTION_SPEED_M_S: f32 = 6.0;
// 7.71 * sqrt(0.0012) approximates ECMWF's friction-velocity gust term over
// open water when only sustained 10 m wind is available. The instability
// multiplier and procedural pulse are gameplay proxies for missing boundary-
// layer stability and the three-second peak within an observation interval.
const SURFACE_GUST_DRAG_INCREMENT: f32 = 0.27;
// ECMWF adds 0.6 of positive low-level speed shear during deep convection.
const CONVECTIVE_GUST_SHEAR_FRACTION: f32 = 0.60;
const CLIMATE_PRESSURE_ZONAL_WAVELENGTH_M: f32 = 19_200.0;
const CLIMATE_PRESSURE_MERIDIONAL_WORLD_FRACTION: f32 = 0.30;
const PLANETARY_ZONAL_WIND_PEAK_M_S: f32 = 3.1;
const PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M: f32 = 6000.0;
// Physical: Earth's rotation rate, for the Coriolis parameter 2Ω sin φ.
const EARTH_ROTATION_RATE_RAD_S: f32 = 7.292e-5;
// Physical, published: a slab boundary layer's friction rate is (E + V)/h, the
// entrainment velocity E plus the surface exchange velocity V over its depth.
// Steady states of a 500 m slab with E = 0.01 m/s and V of about 0.008 m/s
// reproduce tropical surface winds (Stevens 2006, Theor. Comput. Fluid Dyn. 20,
// eq. 82, after Stevens et al. 2002, J. Climate 15). Compromise: entrainment
// drags the layer toward still air above it; under a geostrophic wind above,
// V alone would leave about 4° of turning at 45° instead of 10°.
const BOUNDARY_LAYER_FRICTION_VELOCITY_M_S: f32 = 0.018;
// Stands in for the wind's increase from the surface to the deck.
const UPPER_WIND_SCALE: f32 = 1.15;
// A caricature of thermal wind: the compressed world's temperature gradients
// would give it far too much shear.
const THERMAL_WIND_SCALE_M2_S_C: f32 = 1_600.0;
const AIR_TEMPERATURE_500_HPA_OFFSET_C: f32 = 35.5;
const AIR_TEMPERATURE_500_HPA_SEASONAL_RANGE_FRACTION: f32 = 0.25;
const SURFACE_AIR_MASS_COUPLING_500_HPA: f32 = 0.45;
const INDEPENDENT_AIR_TEMPERATURE_500_HPA_RANGE_C: f32 = 19.0;
// Each seeded noise field owns sixteen octave streams; distinct identifiers give
// every field and octave an independent lattice. Keep these synchronized with
// the noise fields in `crates/browser/src/shader/components/scene-state.wgsl`.
const TERRAIN_CLUSTER_NOISE_FIELD: u32 = 1;
const TERRAIN_ISLAND_NOISE_FIELD: u32 = 2;
const TERRAIN_RUGGEDNESS_NOISE_FIELD: u32 = 3;
const TERRAIN_COASTAL_SUBSTRATE_NOISE_FIELD: u32 = 4;
const TERRAIN_LAND_RELIEF_NOISE_FIELD: u32 = 5;
const TERRAIN_LAND_MICRO_RELIEF_NOISE_FIELD: u32 = 6;
const TERRAIN_SHOAL_NOISE_FIELD: u32 = 7;
const TERRAIN_REEF_NOISE_FIELD: u32 = 8;
const TERRAIN_OUTER_REEF_NOISE_FIELD: u32 = 9;
const TIDE_RESPONSE_NOISE_FIELD: u32 = 10;
const TIDE_LAG_NOISE_FIELD: u32 = 11;
const SURFACE_AIR_TEMPERATURE_NOISE_FIELD: u32 = 12;
const AIR_TEMPERATURE_500_HPA_NOISE_FIELD: u32 = 13;
const WATER_VAPOR_NOISE_FIELD: u32 = 14;
const OCEAN_CURRENT_NOISE_FIELD: u32 = 15;
const PRESSURE_BAND_NOISE_FIELDS: [u32; 4] = [16, 17, 18, 19];
const TERRAIN_VALLEY_NOISE_FIELD: u32 = 37;
const TERRAIN_GULLY_NOISE_FIELD: u32 = 38;
// The 500 hPa air's four-dimensional slice uses a field-specific gain to
// preserve its independently calibrated temperature tails. The surface air
// mass's anomaly and total water take their noise without a gain, normalised
// by the noise's own p99 and spread.
const AIR_TEMPERATURE_500_HPA_NOISE_SCALE: f64 = 0.75;
// Calibrated from 1991–2020 NASA POWER/MERRA-2 daily T2M:
// eight longitude-balanced, low-elevation land sites per 10° absolute-latitude
// band, with Southern Hemisphere seasons shifted and grid elevation removed by
// the standard lapse rate. The climate knots summarize band means and medians.
// Keep these tables synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const CLIMATE_ANNUAL_MEAN_C: [f32; 10] =
    [27.4, 27.9, 25.0, 21.9, 16.9, 8.0, -0.2, -7.9, -11.7, -15.0];
const CLIMATE_SEASONAL_RANGE_C: [f32; 10] =
    [2.0, 3.1, 5.8, 15.3, 18.5, 21.3, 31.0, 31.6, 25.9, 20.0];
// The land's daily temperature range per unit of `daylight_harmonic`, since a
// first-order thermal reservoir responds in proportion to its forcing's
// harmonic. Calibrated from 2011–2020 NASA POWER/MERRA-2 hourly T2M at eight
// land sites per 10° absolute-latitude band, Southern Hemisphere months
// shifted by six: twice the first harmonic's amplitude of each band's mean
// temperature by month and local solar hour, fitted through the origin to the
// month's daylight harmonic. The knots average the two bands that meet at a
// knot. Each day's own maximum less minimum also counts passing air masses,
// which the seeded anomaly supplies.
// Compromise: cloud and wet soil cut the real range by 25–50% against clear
// days (Dai et al. 1999, J. Climate 12), which the model leaves out, so the
// tropics' largest ranges come with the most sunlight rather than in their dry
// season.
// Keep this table synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const CLIMATE_DIURNAL_RANGE_C: [f32; 10] =
    [10.7, 13.5, 20.5, 23.7, 22.1, 21.5, 19.9, 15.3, 11.5, 10.7];
// The air-mass anomaly's p99, and by its symmetric noise its −p1, as an annual
// mean and a winter-minus-summer range taken at the land air's seasonal
// phase. Calibrated from 2011–2020 NASA POWER/MERRA-2 hourly T2M at the land
// sites that calibrate `CLIMATE_DIURNAL_RANGE_C`, reduced to sea level by the
// standard lapse rate: the 1–99% half-width of each month's 15 h local solar
// temperatures about their mean, pooling the sites of the two bands that meet
// at a knot, as the climate knots average them; 0° and 90° take their one
// band. Pooling places keeps their differing climates, continental and
// maritime, in the anomaly as well as their passing weather, since the world
// has one climate per latitude. The seasons of the two hemispheres cancel at
// the equator, so its range is zero.
// Keep these tables synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const TEMPERATURE_ANOMALY_P99_MEAN_C: [f32; 10] = [
    5.08, 9.31, 12.13, 13.97, 17.2, 18.08, 19.27, 18.01, 15.0, 12.89,
];
const TEMPERATURE_ANOMALY_P99_RANGE_C: [f32; 10] =
    [0.0, 0.18, 1.64, 0.55, 4.37, 9.19, 12.69, 8.67, 11.03, 11.67];
// The p99 of the anomaly's seeded noise, `SURFACE_AIR_TEMPERATURE_NOISE`, at
// every latitude over 200 000 samples.
const TEMPERATURE_ANOMALY_NOISE_P99: f32 = 0.573;
// Calibrated from 2011–2020 NASA POWER/MERRA-2 hourly T2M at the open-ocean
// points that calibrate `WATER_VAPOR_SATURATION_RATIO_MEAN`: twice the
// amplitude of the first harmonic of each point's mean temperature by local
// solar hour. The model's daily cycle is that harmonic, locked to the Sun, and
// its range is the harmonic's peak to peak. Each day's own maximum less
// minimum, 0.6 K in the tropics to 3 K poleward of 80°, mostly measures
// passing air masses, which the seeded anomaly supplies.
// The knots at 0°, 10°, …, 90° average the two bands that meet at a knot.
// Poleward of 60°, several points lie in sea ice, whose cycle is
// larger. Keep this table synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const MARINE_DIURNAL_RANGE_C: [f32; 10] =
    [0.21, 0.23, 0.24, 0.19, 0.12, 0.11, 0.26, 0.43, 0.38, 0.29];
// The sea's annual mean temperature and its peak-to-peak seasonal range, from
// NOAA OISST v2's 1991–2020 monthly long-term mean on its 1° grid: for each
// knot, month and hemisphere, the cos(latitude)-weighted mean over ocean
// cells within 5° of the knot, which counts water under sea ice at OISST's
// −1.8 °C. The knots average the two hemispheres, the southern calendar
// shifted by six months. The seasons of the two hemispheres cancel at the
// equator, so its range is zero.
// Compromise: water under sea ice holds no information about the ice, so the
// knots at 70°, 80° and 90° stand for the heat the sea lost to freezing and
// are calibrated to OISST ice concentration, not to its SST. They minimise
// the squared difference between concentration and the share of sea points
// whose solid surface is frozen, over 256 seeds, 50–85° and every month (sum
// 0.26 over the 96 latitude-months), with neither the coldest nor the
// warmest season rising poleward from knot to knot.
// The weather's air over open water follows them through
// `marine_air_climate_c`.
// Keep these tables synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const WATER_ANNUAL_MEAN_C: [f32; 10] = [
    27.8, 27.65, 25.55, 21.65, 15.4, 7.75, 3.6, -1.5, -2.65, -2.95,
];
const WATER_SEASONAL_RANGE_C: [f32; 10] = [0.0, 2.15, 3.7, 6.25, 7.75, 5.9, 5.4, 4.4, 2.55, 1.95];
// Seawater's freezing point, at which the sea surface stays under sea ice.
const SEAWATER_FREEZING_POINT_C: f32 = -1.8;
// The sea surface's mean excess over the 2 m air above ice-free ocean, as an
// annual mean and a cold-season-minus-warm-season range taken at the land
// air's seasonal phase, since the sea is warmest against the air when the air
// is coldest. Calibrated from ERA5's 1991–2020 monthly means on a 2° grid
// (Copernicus CDS, reanalysis-era5-single-levels-monthly-means): for each knot
// and month, SST − T2M averaged with cos(latitude) weights over ocean cells
// (land–sea mask below 0.5) within 5° of the knot whose sea-ice concentration
// is below 0.15, the southern calendar shifted by six months and the
// hemispheres averaged. The seasons of the two hemispheres cancel at the
// equator, so its range is zero; 90° takes 80°'s, having no open water.
// Keep these tables synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const AIR_SEA_DIFFERENCE_MEAN_C: [f32; 10] =
    [1.49, 1.46, 1.38, 1.46, 1.24, 0.68, 1.19, 1.93, 3.93, 3.93];
const AIR_SEA_DIFFERENCE_RANGE_C: [f32; 10] =
    [0.0, -0.28, 0.43, 0.95, 1.4, 1.62, 2.51, 3.62, 5.23, 5.23];
// The share of the air mass's anomaly that the 2 m air over open water takes,
// as an annual mean and a winter-minus-summer range taken at the land air's
// seasonal phase: the sea pins the surface air while the air mass above keeps
// its anomaly. Calibrated from ERA5's hourly 2 m temperature, SST and sea-ice
// concentration at 00 and 12 UTC on a 2° grid, 2018–2019 (Copernicus CDS,
// reanalysis-era5-single-levels): for each knot and month, the 1–99%
// half-width of T2M − SST about its mean over ocean cells (land–sea mask below
// 0.5) within 10° of the knot at times when their sea-ice concentration is
// below 0.15, cos(latitude)-weighted, the southern calendar shifted by six
// months, fitted by least squares over the months as a share of the air-mass
// anomaly's half-width at each month's seasonal phase, the annual mean of
// `TEMPERATURE_ANOMALY_P99_MEAN_C` less half of `TEMPERATURE_ANOMALY_P99_RANGE_C`
// times the phase.
// Pooling the cells keeps their differing places, as the air-mass anomaly
// does. The seasons of the two hemispheres cancel at the equator, so its range
// is zero; 90° takes 80°'s, having little open water.
// Keep these tables synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const MARINE_ANOMALY_SHARE_MEAN: [f32; 10] =
    [0.38, 0.21, 0.18, 0.24, 0.27, 0.26, 0.24, 0.29, 0.4, 0.4];
const MARINE_ANOMALY_SHARE_RANGE: [f32; 10] =
    [0.0, -0.04, 0.01, 0.15, 0.09, 0.02, 0.03, 0.11, 0.01, 0.01];
// The surface layer's neutral logarithmic temperature profile places the 2 m
// air between the sea and the air at the layer's top, so that air departs
// from the sea by 1 + κ times the 2 m air's departure, with
// κ = ln(z_top / z0T) / ln(2 m / z0T) − 1 for COARE's roughness length for
// heat z0T = 10⁻⁴ m (Fairall et al. 2003, J. Climate 16) and a 100 m layer,
// the usual tenth of the boundary layer (Stull 1988).
// Compromise: stable warm advection steepens the real profile near the sea,
// so air warmer than the sea saturates into fog less often than observed.
// Keep it synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const SURFACE_LAYER_EXCESS: f32 = 0.395;
// How fast an air mass's anomaly changes at one place. Calibrated against
// 2011–2020 NASA POWER/MERRA-2 hourly T2M at the land sites that calibrate
// `CLIMATE_DIURNAL_RANGE_C`, without their mean daily cycle: over 24 hours the
// anomaly changes by 1.1, 3.8, 4.9 and 5.6 K rms at 0°, 35°, 50° and 60° in
// January, where the sites' changes by 0.95, 2.7, 4.2 and 5.3 K. Compromise:
// one speed serves every latitude, so subtropical spells pass too quickly.
const SURFACE_AIR_TEMPERATURE_EVOLUTION_SPEED_M_S: f32 = 0.075;
// These speeds set noise-axis crossing times; they are gameplay evolution rates,
// not air-parcel advection velocities or values scaled from Earth.
const AIR_TEMPERATURE_500_HPA_EVOLUTION_SPEED_M_S: f32 = 6.9;
const WATER_VAPOR_EVOLUTION_SPEED_M_S: f32 = 6.0;
// Cumulus cells grow and dissipate within about 10–30 minutes, so the cumulus
// field's broadest octave crosses one unit of noise time in this period,
// independently of the wind. Overhead cumulus shadows of still fair-weather
// views, blurred to a quarter of a cell, then keep a correlation of 1/e for
// 12–13 minutes, as cells living about 20 minutes would; finer, more
// convective fields lose it within 3–4 minutes.
const CUMULUS_EVOLUTION_PERIOD_S: f32 = 5_700.0;
const WEATHER_CANOPY_VISUAL_WAVELENGTH_M: f32 = 4_000.0;
const LAND_WIND_SAMPLE_DISTANCES_M: [f32; 6] = [16.0, 32.0, 64.0, 128.0, 256.0, 512.0];
const LAND_WIND_FULL_OBSTRUCTION_HEIGHT_M: f32 = 1.5;
const LAND_WIND_RECOVERY_DISTANCE_M: f32 = 256.0;
const LAND_WIND_MAX_SPEED_REDUCTION: f32 = 0.7;
const TERRAIN_CLUSTER_OCTAVE_COUNT: usize = 3;
const TERRAIN_ISLAND_OCTAVE_COUNT: usize = 5;
const TERRAIN_ISLAND_PERSISTENCE: f32 = 0.4;
const TERRAIN_GULLY_OCTAVE_COUNT: usize = 3;
const TERRAIN_SHOAL_OCTAVE_COUNT: usize = 3;
const TERRAIN_LAND_RELIEF_OCTAVE_COUNT: usize = 6;
const TERRAIN_LAND_MICRO_RELIEF_OCTAVE_COUNT: usize = 3;
const TERRAIN_REEF_OCTAVE_COUNT: usize = 6;
const TERRAIN_OUTER_REEF_OCTAVE_COUNT: usize = 8;
const TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT: usize = 3;
const TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT: usize = 3;
const TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT: usize = 3;
/// The land density, 0.78 cluster + 0.22 island noise, at sea level.
/// scene-state.wgsl mirrors it.
const SHORELINE_LAND_DENSITY: f64 = 0.27;
// Coral grows up to about the lowest tides. terrain.wgsl mirrors it.
const CORAL_REEF_ELEVATION_M: f64 = -0.5;
/// Vertical scale of the broad landform. scene-state.wgsl mirrors it.
pub const TERRAIN_ELEVATION_SCALE: f64 = 3.0;
const TIDE_OCTAVE_COUNT: usize = 3;
const TIDE_CIRCLE_OCTAVE_COUNT: usize = 3;
const FINE_TERRAIN_CIRCLE_OCTAVE_COUNT: usize = 0;
// Compromise: a quarter of the default world's circumference represents an
// ocean-basin gyre, as on Earth, but larger worlds get more gyres rather than
// wider ones, so that currents are as strong and as varied everywhere. The
// single-band spectrum and strength are gameplay tuning rather than a scaled
// basin circulation model.
const OCEAN_CURRENT_WAVELENGTH_M: f32 = 16_000.0;
const OCEAN_CURRENT_OCTAVE_COUNT: usize = 3;
const OCEAN_CURRENT_STREAMFUNCTION_SCALE_M2_S: f64 = 5_500.0;
const OCEAN_CURRENT_PRESSURE_COUPLING: f64 = 0.006;
// Current strength, pressure coupling, and evolution rate are provisional
// gameplay values without hydrodynamic calibration; only the gyre wavelength
// carries the Earth-scale analogy.
const OCEAN_CURRENT_EVOLUTION_SPEED_M_S: f32 = 0.012;
const OCEAN_TIDAL_POTENTIAL_SCALE_M2_S: f64 = 2_400.0;
// The tidal stream speeds up over the shelf as a long wave does on a slope, by
// Green's law as depth to the power −3/4: from the first depth, and no further
// below the second. Compromise: both depths and the potential's scale are
// tuned, so that water 5–40 m deep typically runs at 0.3 m/s and one place in a
// hundred at 1.0 m/s, like real open shelves rather than famous straits.
const TIDAL_SHELF_DEPTH_M: f32 = 400.0;
const TIDAL_LEAST_GAIN_DEPTH_M: f32 = 15.0;
// The lunar semidiurnal tide.
const TIDAL_FREQUENCY_RAD_S: f32 = 1.4e-4;
// The usual quadratic drag coefficient of tidal models.
const SEABED_DRAG_COEFFICIENT: f32 = 0.0025;
// The radius of the island a stream bends round, and the step at which it looks
// for land ahead and behind. Tuned against solved potential flow round eight
// stretches of coast.
const STREAM_ISLAND_RADIUS_M: f32 = 400.0;
// How far the land density has to pass the shoreline's for land to block a
// stream wholly; as far below it, it doesn't block at all. Tuned so that a
// stream fades into slack water rather than stopping at an edge.
const STREAM_BLOCKING_LAND_DENSITY: f64 = 0.05;
// OpenSimplex2's CC0 24-direction 2D gradient layout reduces repeated contour
// features when a field is thresholded. Keep values and order synchronized with
// `crates/browser/src/shader/components/noise.wgsl` so its hash selects the same gradient.
const SIMPLEX_GRADIENT_DIRECTIONS: [(f32, f32); 24] = [
    (0.9914449, 0.1305262),
    (0.9238795, 0.3826834),
    (0.7933533, 0.6087614),
    (0.6087614, 0.7933533),
    (0.3826834, 0.9238795),
    (0.1305262, 0.9914449),
    (-0.1305262, 0.9914449),
    (-0.3826834, 0.9238795),
    (-0.6087614, 0.7933533),
    (-0.7933533, 0.6087614),
    (-0.9238795, 0.3826834),
    (-0.9914449, 0.1305262),
    (-0.9914449, -0.1305262),
    (-0.9238795, -0.3826834),
    (-0.7933533, -0.6087614),
    (-0.6087614, -0.7933533),
    (-0.3826834, -0.9238795),
    (-0.1305262, -0.9914449),
    (0.1305262, -0.9914449),
    (0.3826834, -0.9238795),
    (0.6087614, -0.7933533),
    (0.7933533, -0.6087614),
    (0.9238795, -0.3826834),
    (0.9914449, -0.1305262),
];
const WORLD_DAY_SECONDS: f64 = 86_400.0;
const WORLD_LUNAR_MONTH_DAYS: f64 = 28.0;
const WORLD_YEAR_DAYS: f64 = 365.0;
const WORLD_ORBIT_EPOCH_PHASE: f64 = 0.0021;
const WORLD_LUNAR_PHASE_CYCLE_DAYS: f64 = WORLD_LUNAR_MONTH_DAYS;
const DIURNAL_THERMAL_TIME_CONSTANT_DAYS: f64 = 4.0 / 24.0;
const DIURNAL_DAYLIGHT_HARMONIC_SATURATION: f64 = 0.05;
// The Moon must orbit faster than its 28-day Sun-relative phase cycle because
// the Sun advances through the sky during the same interval.
const WORLD_LUNAR_ORBIT_DAYS: f64 =
    1.0 / (1.0 / WORLD_LUNAR_PHASE_CYCLE_DAYS + 1.0 / WORLD_YEAR_DAYS);
const LUNAR_ORBIT_INCLINATION_RAD: f64 = 5.145_f64.to_radians();
// This node retains paired eclipse seasons while placing one full Moon close
// enough to the orbital plane for totality.
const LUNAR_ASCENDING_NODE_PHASE: f64 = 0.5104333333333333;
const LUNAR_DISTANCE_PLANET_RADII: f64 = 60.3;
const SUN_ANGULAR_RADIUS_RAD: f64 = 0.00465;
const MOON_ANGULAR_RADIUS_RAD: f64 = 0.00452;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodicNoiseBasis {
    LongitudePeriodicTriangularSimplex2d,
    LongitudeCircleSimplex4d,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmospherePrimary {
    pub pressure_hpa: f32,
    /// The resolved wind's pressure gradient, the pressure potential's on a
    /// fixed scale, as is the synoptic gradient below. `pressure_hpa`'s own
    /// gradient differs, growing with latitude.
    pub pressure_potential_gradient_hpa_per_m: Vector,
    pub synoptic_pressure_potential_gradient_hpa_per_m: Vector,
    pub surface_gust_signal: f32,
    pub surface_air_temperature_anomaly_c: f32,
    pub air_temperature_500_hpa_c: f32,
    pub local_temperature_gradient_c_per_m: Vector,
    pub water_vapor_g_kg: f32,
    /// Convergence, the negative divergence, of the resolved surface wind.
    pub surface_wind_convergence_per_s: f32,
    /// Magnitude of that wind's strain, the shear and stretching deformation
    /// of its velocity gradient.
    pub surface_wind_strain_per_s: f32,
    /// Gradient of the weather's climatological surface air temperature
    /// without its daily cycle.
    pub climate_air_temperature_gradient_c_per_m: Vector,
    pub climate_band: ClimatePressureBand,
}

/// The resolved surface wind of the climate pressure band and the zonal belts
/// alone, as `AtmospherePrimary` gives the whole resolved wind's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClimatePressureBand {
    pub pressure_potential_gradient_hpa_per_m: Vector,
    pub surface_wind_convergence_per_s: f32,
    pub surface_wind_strain_per_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CelestialConditions {
    pub geographic_latitude_degrees: f32,
    pub celestial_latitude_degrees: f32,
    pub season_phase: f32,
    pub day_phase: f32,
    pub lunar_longitude_phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CelestialOrbit {
    pub solar_declination_rad: f64,
    pub solar_right_ascension_rad: f64,
    pub lunar_declination_rad: f64,
    pub lunar_right_ascension_rad: f64,
    pub illuminated_fraction: f64,
    pub lunar_penumbra_fraction: f32,
    pub lunar_umbra_fraction: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CelestialLighting {
    pub sun_direction: [f32; 3],
    pub sun_intensity: f32,
    pub moon_direction: [f32; 3],
    pub moon_intensity: f32,
    pub moon_ambient_intensity: f32,
    /// The Sun's clear-sky light on level ground, before a solar eclipse dims it.
    pub sun_ambient_intensity: f32,
    pub moon_color: [f32; 3],
    /// The Moon's light relative to the Sun's, through its phase and eclipse.
    pub lunar_light_scale: f32,
    pub solar_eclipse_fraction: f32,
    pub lunar_penumbra_fraction: f32,
    pub lunar_umbra_fraction: f32,
    pub ambient_intensity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClimateConditions {
    pub annual_mean_air_temperature_c: f32,
    pub seasonal_temperature_range_c: f32,
    pub diurnal_temperature_range_c: f32,
    pub annual_mean_water_temperature_c: f32,
    pub seasonal_water_temperature_range_c: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TidalConditions {
    pub reference_range_m: f32,
    pub phase_offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceClimate {
    pub air_temperature_c: f32,
    pub ground_temperature_c: f32,
    pub water_temperature_c: f32,
    pub seasonal_snow_cover: f32,
    pub polar_ice_closure: f32,
    pub solid_ice_cover: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProceduralWeather {
    pub primary: AtmospherePrimary,
    pub surface_air_temperature_c: f32,
    pub wind_velocity_m_s: Vector,
    pub surface_gust_velocity_m_s: Vector,
    pub upper_wind_velocity_m_s: Vector,
    pub wind_shear_m_s: Vector,
    pub relative_humidity: f32,
    pub lift: f32,
    /// Vertical displacement of surface air through the boundary layer by
    /// unresolved ascent.
    pub ascent_m: f32,
    pub cloudiness: f32,
    pub instability: f32,
    pub upper_cloudiness: f32,
    pub rain_intensity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OceanState {
    pub current_velocity_m_s: Vector,
    pub wave_orbital_velocity_m_s: Vector,
    pub significant_wave_height_m: f32,
    pub surface_displacement_m: f32,
    pub surface_slope: Vector,
    pub rogue_crest_excess_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldEnvironment {
    pub celestial: CelestialConditions,
    pub climate: ClimateConditions,
    pub weather: ProceduralWeather,
    pub tide: TidalConditions,
    pub surface_climate: SurfaceClimate,
    pub water_height_m: f32,
    /// What raises the sea here, over its still water.
    pub wave_forcing: OceanWaveForcing,
    /// The sea that forcing raises here, at every clock.
    pub sea: SeaComponents,
    pub ocean: OceanState,
    pub environment: Environment,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalarFieldTimeCoordinates {
    pub air_temperature: f64,
    pub upper_air_temperature: f64,
    pub water_vapor: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudFieldTimeCoordinates {
    pub cumulus: f64,
    pub upper: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorFieldTimeCoordinates {
    pub pressure: [f64; 4],
    pub ocean_current: f64,
}

struct ScalarNoiseSample {
    value: f64,
    gradient_x_per_m: f64,
    gradient_y_per_m: f64,
}

#[derive(Clone, Copy)]
struct TidalSample {
    conditions: TidalConditions,
    range_gradient_per_m: Vector,
    phase_gradient_per_m: Vector,
}

#[derive(Clone, Copy)]
struct OceanQuery {
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_tick: u64,
    world_tick_fraction: f32,
    current_time_coordinate: f64,
    position_m: Vector,
    celestial: CelestialConditions,
    weather: ProceduralWeather,
    pressure_potential_m2_s: f64,
    tidal_sample: TidalSample,
    wave_forcing: OceanWaveForcing,
    waterplane: Option<Waterplane>,
}

struct TemperatureSample {
    value: f32,
    gradient_per_m: Vector,
}

#[derive(Clone, Copy)]
struct WeatherNoiseParameters {
    noise_field: u32,
    scale: f64,
    evolution_speed_m_s: f32,
    wavelength_m: f32,
    octave_count: usize,
}

const SURFACE_AIR_TEMPERATURE_NOISE: WeatherNoiseParameters = WeatherNoiseParameters {
    noise_field: SURFACE_AIR_TEMPERATURE_NOISE_FIELD,
    scale: 1.0,
    evolution_speed_m_s: SURFACE_AIR_TEMPERATURE_EVOLUTION_SPEED_M_S,
    wavelength_m: 65_536.0,
    octave_count: 4,
};
const AIR_TEMPERATURE_500_HPA_NOISE: WeatherNoiseParameters = WeatherNoiseParameters {
    noise_field: AIR_TEMPERATURE_500_HPA_NOISE_FIELD,
    scale: AIR_TEMPERATURE_500_HPA_NOISE_SCALE,
    evolution_speed_m_s: AIR_TEMPERATURE_500_HPA_EVOLUTION_SPEED_M_S,
    wavelength_m: 65_536.0,
    octave_count: 4,
};
const WATER_VAPOR_NOISE: WeatherNoiseParameters = WeatherNoiseParameters {
    noise_field: WATER_VAPOR_NOISE_FIELD,
    scale: 1.0,
    evolution_speed_m_s: WATER_VAPOR_EVOLUTION_SPEED_M_S,
    // Humidity organizes weather systems; the visual fields supply smaller cloud
    // bodies. Keep this spectrum synchronized with
    // `crates/browser/src/shader/components/environment.wgsl`.
    wavelength_m: 8192.0,
    octave_count: 5,
};

pub fn celestial_orbit(conditions: CelestialConditions) -> CelestialOrbit {
    let solar_longitude = std::f64::consts::TAU * (f64::from(conditions.season_phase) - 0.25);
    let obliquity = 23.44_f64.to_radians();
    let sun_equatorial = ecliptic_direction(solar_longitude, 0.0, obliquity);
    let solar_declination = libm::asin(sun_equatorial[2]);
    let solar_right_ascension = libm::atan2(sun_equatorial[1], sun_equatorial[0]);
    let lunar_longitude =
        std::f64::consts::TAU * f64::from(conditions.lunar_longitude_phase.rem_euclid(1.0));
    let lunar_latitude = libm::asin(
        libm::sin(LUNAR_ORBIT_INCLINATION_RAD)
            * libm::sin(lunar_longitude - std::f64::consts::TAU * LUNAR_ASCENDING_NODE_PHASE),
    );
    let moon_equatorial = ecliptic_direction(lunar_longitude, lunar_latitude, obliquity);
    let lunar_declination = libm::asin(moon_equatorial[2]);
    let lunar_right_ascension = libm::atan2(moon_equatorial[1], moon_equatorial[0]);
    let illuminated_fraction = 0.5 - 0.5 * dot3(sun_equatorial, moon_equatorial);
    let anti_solar = [-sun_equatorial[0], -sun_equatorial[1], -sun_equatorial[2]];
    let lunar_shadow_separation = angular_separation(moon_equatorial, anti_solar);
    let planet_angular_radius = libm::asin(1.0 / LUNAR_DISTANCE_PLANET_RADII);
    let umbra_radius = planet_angular_radius - SUN_ANGULAR_RADIUS_RAD;
    let penumbra_radius = planet_angular_radius + SUN_ANGULAR_RADIUS_RAD;
    let lunar_umbra_fraction = circle_overlap_fraction(
        lunar_shadow_separation,
        MOON_ANGULAR_RADIUS_RAD,
        umbra_radius,
    ) as f32;
    let lunar_penumbra_fraction = circle_overlap_fraction(
        lunar_shadow_separation,
        MOON_ANGULAR_RADIUS_RAD,
        penumbra_radius,
    ) as f32;

    CelestialOrbit {
        solar_declination_rad: solar_declination,
        solar_right_ascension_rad: solar_right_ascension,
        lunar_declination_rad: lunar_declination,
        lunar_right_ascension_rad: lunar_right_ascension,
        illuminated_fraction,
        lunar_penumbra_fraction,
        lunar_umbra_fraction,
    }
}

/// Clear-sky daylight from a zenith Sun on level ground, the unit of scene
/// light, in lux: 0.880 of the 133.3 klx luminous solar constant (Darula,
/// Kittler and Gueymard 2005, Solar Energy 79), the beam's luminous
/// transmittance of 0.796 and ESRA's diffuse light of 0.084 under the
/// reference turbidity. ESRA's diffuse light is a share of broadband power,
/// taken as the same share of luminous power: a compromise that leaves out the
/// blue sky's higher luminous efficacy. Clear-sky light, all diffuse once the
/// Sun's centre reaches the horizon, comes to about 1,140 lux there and 980
/// lux a degree lower. Medians measured there are 1,290 and 877 lux at a rural
/// site and 520 and 297 lux in a city (Spitschan et al. 2016, Sci. Rep. 6),
/// and 410-585 lux is given at sunset, the Sun's centre 0.833 degrees down
/// (AMS Glossary of Meteorology, "civil twilight"). lighting.wgsl and
/// display.wgsl mirror it.
pub const ZENITH_DAYLIGHT_LUX: f32 = 1.173e5;

/// Light of a clear moonless sky, in scene light: starlight, zodiacal light,
/// and airglow measured as 10^-3.22 to 10^-3.05 lux on the ground of a
/// naturally starlit night (Hänel et al. 2018, J. Quant. Spectrosc. Radiat.
/// Transf. 205, Table 2), whose geometric mean is taken. display.wgsl mirrors
/// it.
pub const NIGHT_SKY_LIGHT: f32 = 7.3e-4 / ZENITH_DAYLIGHT_LUX;

/// The finest detail, in cycles per degree, that an eye sees at a luminance:
/// Ward-Larson et al. (1997), R(L_A). vision.wgsl mirrors it.
pub fn eye_acuity(luminance_cd_m2: f64) -> f64 {
    17.25 * libm::atan(1.4 * libm::log10(luminance_cd_m2) + 0.35) + 25.72
}

/// The planet's radius in scale heights of an exponential atmosphere whose
/// horizon air mass, sqrt(pi R / 2H), is `relative_air_mass`'s 1/0.025. Air
/// mass is Earth's, so twilight spans Earth's depression of the light on every
/// world size. lighting.wgsl mirrors it.
pub const PLANET_RADIUS_SCALE_HEIGHTS: f64 = 2.0 / (std::f64::consts::PI * 0.025 * 0.025);

/// Earth's mean radius (Moritz 2000, Geodetic Reference System 1980).
pub const EARTH_RADIUS_M: f64 = 6.371e6;

/// Sine of the elevation of the horizon that a receiver `height_m` above sea
/// level would have on Earth, as `earth_horizon_z_at_height` in lighting.wgsl.
pub fn earth_horizon_z_at_height(height_m: f64) -> f64 {
    let height_m = height_m.max(0.0);
    -(height_m * (2.0 * EARTH_RADIUS_M + height_m)).sqrt() / (EARTH_RADIUS_M + height_m)
}

/// Share of sea level's air above a receiver `height_m` up, as
/// `air_column_at_height` in lighting.wgsl, which gives its provenance and
/// compromise.
pub fn air_column_at_height(height_m: f64) -> f64 {
    (-PLANET_RADIUS_SCALE_HEIGHTS * height_m.max(0.0) / EARTH_RADIUS_M).exp()
}

/// Light that the sunlit sky scatters into air in the planet's shadow fades as
/// an exponential atmosphere of these effective scale heights per planet
/// radius, carrying this share of the sky's light at sunset. Both are fitted so
/// that twilight falls from sunset to 10^0.53 lux at the end of civil twilight
/// and 10^-2.09 lux at the end of nautical twilight, which include
/// `NIGHT_SKY_LIGHT`'s night sky (Hänel et al. 2018, J. Quant. Spectrosc.
/// Radiat. Transf. 205, Table 2), against the 410-585 lux geometric mean at
/// sunset (AMS Glossary of Meteorology, "civil twilight"). Its effective
/// height, about three times the air's scale height, is a semi-physical
/// stand-in for multiple scattering, not a layer. lighting.wgsl mirrors them.
pub const SCATTERED_TWILIGHT_RADIUS_SCALE_HEIGHTS: f64 = 312.5;
pub const SCATTERED_TWILIGHT_SHARE: f64 = 0.0146;

/// Light that reaches the ground at a solar eclipse's totality per unit of
/// the uneclipsed Sun's: 1/11,460, the global irradiance at 412-665 nm under
/// totality on 21 August 2017 against before it (Bernhard and Petkov 2019,
/// Atmos. Chem. Phys. 19). lighting.wgsl mirrors it.
pub const TOTALITY_LIGHT_SHARE: f32 = 1.0 / 11460.0;

/// Share of the Sun's clear-sky light that a solar eclipse covering
/// `eclipse_fraction` of its disc leaves: the uncovered share, down to the
/// sky lit outside the Moon's shadow at totality. Sky light dims with the
/// receiver's own disc, a semi-physical compromise: the air that lights the
/// sky spans far more than the receiver's view of the disc.
pub fn solar_eclipse_sky_share(eclipse_fraction: f32) -> f32 {
    (1.0 - eclipse_fraction).max(TOTALITY_LIGHT_SHARE)
}

/// The full Moon's light relative to the Sun's: visual magnitudes -12.74 and
/// -26.74 (Cox 2000, Allen's Astrophysical Quantities). lighting.wgsl mirrors it.
pub const FULL_MOON_SUNLIGHT_RATIO: f32 = 2.512e-6;

/// Aerosol optical depth at 550 nm of marine air at its typical 80% humidity,
/// as lighting.wgsl's `humid_aerosol_optical_depth` gives it, and its Linke
/// turbidity by Ineichen's (2008, Solar Energy 82) conversion. Clear-sky light
/// takes them everywhere so that exposure, which has no regional weather,
/// follows the light the scene receives; regional turbidity only splits that
/// light into beam and diffuse.
pub const REFERENCE_AEROSOL_OPTICAL_DEPTH: f64 = 0.103;
pub const REFERENCE_LINKE_TURBIDITY: f64 = 2.35 + 7.79 * REFERENCE_AEROSOL_OPTICAL_DEPTH;

/// lighting.wgsl's spectral constants, which give their provenance: luminance
/// weights of the sRGB primaries, sunlight's colour above the atmosphere, and
/// Rayleigh, aerosol per unit of its 550 nm depth, and ozone optical depths at
/// their dominant wavelengths.
pub const LUMINANCE_WEIGHTS: [f64; 3] = [0.2126, 0.7152, 0.0722];
pub const SUN_COLOR: [f64; 3] = [1.11193, 0.97543, 0.91383];
const RAYLEIGH_OPTICAL_DEPTHS: [f64; 3] = [0.06506, 0.10081, 0.19986];
const AEROSOL_SPECTRAL_SCALES: [f64; 3] = [0.93857, 1.00098, 1.10698];
const OZONE_OPTICAL_DEPTHS: [f64; 3] = [0.03542, 0.02523, 0.00219];

/// Air mass through the ozone layer, as `ozone_air_mass` in lighting.wgsl.
pub fn ozone_air_mass(sine_height: f64) -> f64 {
    let sine = sine_height.clamp(0.0, 1.0);
    let layer_height = 22.0 / 6370.0;
    (1.0 + layer_height) / (sine * sine + 2.0 * layer_height).sqrt()
}

/// Spectral transmittance of a beam, as `beam_transmittance` in lighting.wgsl.
pub fn beam_transmittance(aerosol_optical_depth: f64, air_mass: f64, ozone_mass: f64) -> [f64; 3] {
    std::array::from_fn(|channel| {
        (-air_mass
            * (RAYLEIGH_OPTICAL_DEPTHS[channel]
                + aerosol_optical_depth * AEROSOL_SPECTRAL_SCALES[channel])
            - ozone_mass * OZONE_OPTICAL_DEPTHS[channel])
            .exp()
    })
}

/// Spectral transmittance of the beam that reaches a receiver `height_m` above
/// sea level from a light at the given sine of its height above the
/// receiver's horizontal, as `beam_transmittance_at_height` in lighting.wgsl,
/// which gives its provenance.
pub fn beam_transmittance_at_height(
    aerosol_optical_depth: f64,
    height_m: f64,
    sine_height: f64,
) -> [f64; 3] {
    let height_m = height_m.max(0.0);
    let z = sine_height.min(0.0);
    let depth_scale_heights = PLANET_RADIUS_SCALE_HEIGHTS
        * ((1.0 + height_m / EARTH_RADIUS_M) * z * z / (1.0 + (1.0 - z * z).sqrt()))
            .min(height_m / EARTH_RADIUS_M);
    let climb = (1.0 - (-4.0 / std::f64::consts::PI * depth_scale_heights).exp()).sqrt();
    let ozone_sine = if sine_height < 0.0 {
        (-sine_height).min(-earth_horizon_z_at_height(height_m))
    } else {
        sine_height
    };
    beam_transmittance(
        aerosol_optical_depth,
        relative_air_mass(sine_height)
            * depth_scale_heights.exp()
            * (1.0 + climb)
            * air_column_at_height(height_m),
        ozone_air_mass(ozone_sine),
    )
}

/// A beam's light on a surface facing it at a receiver `height_m` above sea
/// level, per unit of a zenith light's clear-sky light on level ground, for a
/// light of `color` above the atmosphere, as `celestial_beam_normal_light` in
/// lighting.wgsl.
pub fn beam_normal_light(
    aerosol_optical_depth: f64,
    height_m: f64,
    direction_z: f64,
    angular_radius_rad: f64,
    color: [f64; 3],
) -> f64 {
    let visibility = disc_visibility_at_horizon(
        earth_horizon_z_at_height(height_m) as f32,
        direction_z as f32,
        angular_radius_rad as f32,
    );
    let transmittance = beam_transmittance_at_height(aerosol_optical_depth, height_m, direction_z);
    let luminance = |light: [f64; 3]| -> f64 {
        (0..3)
            .map(|channel| LUMINANCE_WEIGHTS[channel] * light[channel])
            .sum()
    };
    f64::from(visibility)
        * luminance(std::array::from_fn(|channel| {
            color[channel] * transmittance[channel]
        }))
        / (luminance(color) * zenith_clear_sky_light())
}

/// Luminous transmittance of a clear sky's beam, as
/// `clear_sky_beam_luminance` in lighting.wgsl, which gives its provenance.
pub fn clear_sky_beam_luminance(
    sine_height: f64,
    aerosol_optical_depth: f64,
    air_column: f64,
) -> f64 {
    let sine = sine_height.clamp(0.0, 1.0);
    let transmittance = beam_transmittance(
        aerosol_optical_depth,
        relative_air_mass(sine) * air_column,
        ozone_air_mass(sine),
    );
    (0..3)
        .map(|channel| LUMINANCE_WEIGHTS[channel] * SUN_COLOR[channel] * transmittance[channel])
        .sum()
}

/// The Moon's light relative to the full Moon's for the illuminated fraction of
/// its disc, by Krisciunas and Schaefer's (1991, Publ. Astron. Soc. Pac. 103)
/// phase law: 0.026|α| + 4e-9 α⁴ magnitudes at phase angle α in degrees.
/// lighting.wgsl mirrors it.
pub fn lunar_phase_brightness(illuminated_fraction: f64) -> f64 {
    let phase_angle_degrees = (2.0 * illuminated_fraction - 1.0)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees();
    let magnitudes = 0.026 * phase_angle_degrees + 4e-9 * phase_angle_degrees.powi(4);
    10_f64.powf(-0.4 * magnitudes)
}

/// Relative air mass for a light at the given sine of its height above the
/// horizon, as `relative_air_mass` in lighting.wgsl, which gives its provenance.
pub fn relative_air_mass(sine_height: f64) -> f64 {
    let sine = sine_height.clamp(0.0, 1.0);
    1.0 / (sine + 0.025 * (-11.0 * sine).exp())
}

/// ESRA's clear-sky diffuse light on level ground, as
/// `clear_sky_diffuse_light` in lighting.wgsl, which gives its provenance.
pub fn clear_sky_diffuse_light(sine_height: f64, linke_turbidity: f64) -> f64 {
    let sine = sine_height.clamp(0.0, 1.0);
    let turbidity = linke_turbidity;
    let diffuse_transmission = -0.015843 + turbidity * (0.030543 + 0.0003797 * turbidity);
    let a0 = (0.26463 + turbidity * (-0.061581 + 0.0031408 * turbidity))
        .max(0.002 / diffuse_transmission);
    let a1 = 2.04020 + turbidity * (0.018945 - 0.011161 * turbidity);
    let a2 = -1.3025 + turbidity * (0.039231 + 0.0085079 * turbidity);
    diffuse_transmission * (a0 + sine * (a1 + a2 * sine))
}

/// Clear-sky light on level ground from a zenith light at sea level, per unit
/// of the light above the atmosphere.
pub fn zenith_clear_sky_light() -> f64 {
    clear_sky_beam_luminance(1.0, REFERENCE_AEROSOL_OPTICAL_DEPTH, 1.0)
        + clear_sky_diffuse_light(1.0, REFERENCE_LINKE_TURBIDITY)
}

/// Clear-sky light on level ground from a light at the given sine of its
/// height above the horizon, under `air_column` of sea level's air, per unit of
/// a zenith light's at sea level.
pub fn clear_sky_light(sine_height: f64, air_column: f64) -> f32 {
    let beam = sine_height.clamp(0.0, 1.0)
        * clear_sky_beam_luminance(sine_height, REFERENCE_AEROSOL_OPTICAL_DEPTH, air_column);
    let diffuse = clear_sky_diffuse_light(sine_height, REFERENCE_LINKE_TURBIDITY);
    ((beam + diffuse) / zenith_clear_sky_light()) as f32
}

/// The beam's clear-sky transmittance along its path from a light at the
/// given sine of its height above the horizon, under `air_column` of sea
/// level's air, per unit of a zenith beam's at sea level.
pub fn clear_sky_beam_transmittance(sine_height: f64, air_column: f64) -> f32 {
    let beam = |sine: f64, air_column: f64| {
        clear_sky_beam_luminance(sine, REFERENCE_AEROSOL_OPTICAL_DEPTH, air_column)
    };
    (beam(sine_height, air_column) / beam(1.0, 1.0)) as f32
}

/// Clear-sky light on level ground from a light at the given sine of its
/// height above the local horizontal, per unit of a zenith light's, through
/// twilight, as `twilight_clear_sky_light` in lighting.wgsl. Below the horizon
/// the sky keeps its light at sunset where the planet's shadow leaves air lit:
/// the shadow stands R(1/cos θ - 1) above the receiver for a light θ down,
/// and the air above it holds exp(-h/H) of the column.
fn twilight_clear_sky_light(direction_z: f32, air_column: f64) -> f32 {
    let z = f64::from(direction_z).min(0.0);
    let shadow_height_radii = 1.0 / (1.0 - z * z).max(1e-12).sqrt() - 1.0;
    let lit_air = (1.0 - SCATTERED_TWILIGHT_SHARE)
        * (-PLANET_RADIUS_SCALE_HEIGHTS * shadow_height_radii).exp()
        + SCATTERED_TWILIGHT_SHARE
            * (-SCATTERED_TWILIGHT_RADIUS_SCALE_HEIGHTS * shadow_height_radii).exp();
    clear_sky_light(f64::from(direction_z), air_column) * lit_air as f32
}

pub fn celestial_lighting(conditions: CelestialConditions) -> CelestialLighting {
    celestial_lighting_at_height(WorldGeometry::default(), conditions, 0.0)
}

/// Local east/north/up Sun and topocentric Moon directions. The orbit depends
/// only on global phases, so callers sampling many positions compute it once.
pub fn celestial_directions_at_height(
    world_geometry: WorldGeometry,
    orbit: CelestialOrbit,
    conditions: CelestialConditions,
    receiver_height_m: f32,
) -> ([f32; 3], [f32; 3]) {
    let latitude = f64::from(conditions.celestial_latitude_degrees).to_radians();
    let solar_hour_angle = std::f64::consts::TAU * (f64::from(conditions.day_phase) - 0.5);
    let sun_direction =
        celestial_direction(latitude, orbit.solar_declination_rad, solar_hour_angle);
    let lunar_hour_angle =
        solar_hour_angle + orbit.solar_right_ascension_rad - orbit.lunar_right_ascension_rad;
    let geocentric_moon_direction =
        celestial_direction(latitude, orbit.lunar_declination_rad, lunar_hour_angle);
    let world_radius_m = (world_geometry.width_m() as f32) / std::f32::consts::TAU;
    let observer_radius_planet_radii = (world_radius_m + receiver_height_m) / world_radius_m;
    let moon_direction =
        topocentric_moon_direction(geocentric_moon_direction, observer_radius_planet_radii);
    (sun_direction, moon_direction)
}

pub fn celestial_lighting_at_height(
    world_geometry: WorldGeometry,
    conditions: CelestialConditions,
    receiver_height_m: f32,
) -> CelestialLighting {
    let orbit = celestial_orbit(conditions);
    let (sun_direction, moon_direction) =
        celestial_directions_at_height(world_geometry, orbit, conditions, receiver_height_m);
    let horizon_z = earth_horizon_z_at_height(f64::from(receiver_height_m)) as f32;
    let air_column = air_column_at_height(f64::from(receiver_height_m));
    let sun_elevation = f64::from((sun_direction[2] - horizon_z) / (1.0 - horizon_z));
    let solar_separation =
        angular_separation(array3_f64(sun_direction), array3_f64(moon_direction));
    let solar_eclipse_fraction = circle_overlap_fraction(
        solar_separation,
        SUN_ANGULAR_RADIUS_RAD,
        MOON_ANGULAR_RADIUS_RAD,
    ) as f32;

    let sun_intensity = (1.0 - solar_eclipse_fraction)
        * disc_visibility_at_horizon(horizon_z, sun_direction[2], SUN_ANGULAR_RADIUS_RAD as f32)
        * clear_sky_beam_transmittance(sun_elevation, air_column);
    let moon_elevation = f64::from((moon_direction[2] - horizon_z) / (1.0 - horizon_z));
    // Eclipse dimming compressed into the exposure range from a totality's 1e-4
    // of the full Moon.
    let lunar_shadow_transmittance =
        (1.0 - 0.18 * orbit.lunar_penumbra_fraction - 0.78 * orbit.lunar_umbra_fraction).max(0.04);
    let lunar_light_scale = lunar_shadow_transmittance
        * FULL_MOON_SUNLIGHT_RATIO
        * lunar_phase_brightness(orbit.illuminated_fraction) as f32;
    let moon_intensity = lunar_light_scale
        * disc_visibility_at_horizon(horizon_z, moon_direction[2], MOON_ANGULAR_RADIUS_RAD as f32)
        * clear_sky_beam_transmittance(moon_elevation, air_column);
    let moon_ambient_intensity =
        lunar_light_scale * twilight_clear_sky_light(moon_direction[2], air_column);
    // Sunlight reddened by lunar soil, and in Earth's umbra by Earth's limb, as
    // `moon_own_color` in lighting.wgsl derives it; keep the two synchronized.
    let luminance = |color: [f64; 3]| -> f64 {
        (0..3)
            .map(|channel| LUMINANCE_WEIGHTS[channel] * color[channel])
            .sum()
    };
    let reflected: [f64; 3] =
        std::array::from_fn(|channel| SUN_COLOR[channel] * [1.1108, 0.9855, 0.8175][channel]);
    let reflected_luminance = luminance(reflected);
    let sunlit_soil: [f64; 3] =
        std::array::from_fn(|channel| reflected[channel] / reflected_luminance);
    let limb = beam_transmittance(
        REFERENCE_AEROSOL_OPTICAL_DEPTH,
        2.0 * relative_air_mass(0.0),
        2.0 * ozone_air_mass(0.0),
    );
    let refracted: [f64; 3] = std::array::from_fn(|channel| sunlit_soil[channel] * limb[channel]);
    let refracted_luminance = luminance(refracted);
    let umbra = f64::from(orbit.lunar_umbra_fraction);
    let moon_color = std::array::from_fn(|channel| {
        (sunlit_soil[channel]
            + umbra * (refracted[channel] / refracted_luminance - sunlit_soil[channel]))
            as f32
    });
    let solar_ambient = twilight_clear_sky_light(sun_direction[2], air_column);
    let solar_ambient_transmittance = solar_eclipse_sky_share(solar_eclipse_fraction);
    let ambient_intensity =
        (NIGHT_SKY_LIGHT + solar_ambient_transmittance * solar_ambient + moon_ambient_intensity)
            .min(1.0);

    CelestialLighting {
        sun_direction,
        sun_intensity,
        moon_direction,
        moon_intensity,
        moon_ambient_intensity,
        sun_ambient_intensity: solar_ambient,
        moon_color,
        lunar_light_scale,
        solar_eclipse_fraction,
        lunar_penumbra_fraction: orbit.lunar_penumbra_fraction,
        lunar_umbra_fraction: orbit.lunar_umbra_fraction,
        ambient_intensity,
    }
}

pub fn celestial_disc_visibility_at_height(
    world_geometry: WorldGeometry,
    height_m: f32,
    direction_z: f32,
    angular_radius_rad: f32,
) -> f32 {
    disc_visibility_at_horizon(
        celestial_horizon_z_at_height(world_geometry, height_m),
        direction_z,
        angular_radius_rad,
    )
}

/// Share of a light's disc above the horizon at `horizon_z`, as
/// `celestial_disc_visibility_at_horizon` in lighting.wgsl.
fn disc_visibility_at_horizon(horizon_z: f32, direction_z: f32, angular_radius_rad: f32) -> f32 {
    let horizon_z = f64::from(horizon_z);
    let angular_radius_rad = f64::from(angular_radius_rad);
    let horizon_cosine = (1.0 - horizon_z * horizon_z).max(0.0).sqrt();
    let centre = ((f64::from(direction_z) - horizon_z * angular_radius_rad.cos())
        / (horizon_cosine * angular_radius_rad.sin()))
    .clamp(-1.0, 1.0);
    if centre.abs() >= 1.0 {
        return if centre > 0.0 { 1.0 } else { 0.0 };
    }
    (0.5 + (centre * (1.0 - centre * centre).sqrt() + centre.asin()) / std::f64::consts::PI) as f32
}

fn celestial_horizon_z_at_height(world_geometry: WorldGeometry, height_m: f32) -> f32 {
    let world_radius_m = (world_geometry.width_m() as f32) / std::f32::consts::TAU;
    let observer_radius_m = world_radius_m + height_m.max(0.0);
    let radius_ratio = world_radius_m / observer_radius_m;
    -(1.0 - radius_ratio * radius_ratio).max(0.0).sqrt()
}

pub fn celestial_visible_disc_sample_direction_z_at_height(
    world_geometry: WorldGeometry,
    height_m: f32,
    direction_z: f32,
    angular_radius_rad: f32,
) -> f32 {
    let world_radius_m = (world_geometry.width_m() as f32) / std::f32::consts::TAU;
    let observer_radius_m = world_radius_m + height_m.max(0.0);
    let radius_ratio = world_radius_m / observer_radius_m;
    let horizon_z = -(1.0 - radius_ratio * radius_ratio).max(0.0).sqrt();
    let direction_z = direction_z.clamp(-1.0, 1.0);
    let direction_horizontal = (1.0 - direction_z * direction_z).max(0.0).sqrt();
    let disc_sine = angular_radius_rad.sin();
    let disc_cosine = angular_radius_rad.cos();
    let lower_limb_z = direction_z * disc_cosine - direction_horizontal * disc_sine;
    let upper_limb_z = direction_z * disc_cosine + direction_horizontal * disc_sine;
    if lower_limb_z >= horizon_z || upper_limb_z <= horizon_z {
        return direction_z;
    }
    0.5 * (horizon_z + upper_limb_z)
}

pub fn moon_phase(conditions: CelestialConditions) -> f32 {
    let solar_longitude_phase = (conditions.season_phase - 0.25).rem_euclid(1.0);
    (conditions.lunar_longitude_phase - solar_longitude_phase).rem_euclid(1.0)
}

pub fn current_air_temperature_c(
    climate: ClimateConditions,
    conditions: CelestialConditions,
) -> f32 {
    seasonal_air_temperature_c(climate, conditions)
        + 0.5
            * land_diurnal_temperature_range_c(climate, conditions)
            * diurnal_temperature_factor(conditions)
}

/// The land climate's daily temperature range, which its first harmonic of
/// sunlight drives.
fn land_diurnal_temperature_range_c(
    climate: ClimateConditions,
    conditions: CelestialConditions,
) -> f32 {
    climate.diurnal_temperature_range_c * daylight_harmonic(conditions).abs() as f32
}

/// `current_air_temperature_c` without its daily cycle.
fn seasonal_air_temperature_c(climate: ClimateConditions, conditions: CelestialConditions) -> f32 {
    let latitude_factor = seasonal_latitude_factor(conditions.geographic_latitude_degrees);
    climate.annual_mean_air_temperature_c
        + 0.5
            * climate.seasonal_temperature_range_c
            * latitude_factor
            * seasonal_temperature_phase_factor(conditions)
}

/// The weather's surface air temperature without its daily cycle or anomaly.
/// Air over open water takes the sea's temperature less their observed mean
/// difference. Sea ice insulates the air from the water, so over it the air
/// takes the land climate's; the open share of water at the climate's
/// temperature blends the two. Air over islands takes it too, since the
/// weather has no land flag. Compromises: near the winter ice edge, where
/// observed air mixes that of open water and sea ice, the land climate stands
/// in for air over sea ice, up to about 6 K off ERA5's zonal means at 60–70° in
/// winter; and the open share leaves out `maritime_temperature_anomaly_c`,
/// which places the ice, so around polar island clusters, whose water it
/// warms, the air can take the land climate's over open water.
/// `marine_air_climate_offset_c` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
fn marine_air_climate_c(climate: ClimateConditions, conditions: CelestialConditions) -> f32 {
    let land_c = seasonal_air_temperature_c(climate, conditions);
    let water_c = seasonal_water_temperature_c(climate, conditions);
    land_c
        + (1.0 - water_freezing_potential(water_c))
            * (water_c.max(SEAWATER_FREEZING_POINT_C) - air_sea_difference_c(conditions).0 - land_c)
}

/// The sea surface's mean excess over the air above open water, and its slope
/// per degree of the latitude's magnitude.
fn air_sea_difference_c(conditions: CelestialConditions) -> (f32, f32) {
    let latitude_degrees = conditions.geographic_latitude_degrees;
    let hemisphere = if latitude_degrees < 0.0 { -1.0 } else { 1.0 };
    let half_range_factor = -0.5 * hemisphere * seasonal_temperature_phase_factor(conditions);
    let (mean_c, mean_slope_c) =
        climate_latitude_curve(AIR_SEA_DIFFERENCE_MEAN_C, latitude_degrees);
    let (range_c, range_slope_c) =
        climate_latitude_curve(AIR_SEA_DIFFERENCE_RANGE_C, latitude_degrees);
    (
        mean_c + half_range_factor * range_c,
        mean_slope_c + half_range_factor * range_slope_c,
    )
}

/// A seasonal table's value at the latitude and season: its annual mean less
/// half its winter-minus-summer range times the land air's seasonal phase.
fn seasonal_latitude_curve_value(
    mean: [f32; 10],
    range: [f32; 10],
    conditions: CelestialConditions,
) -> f32 {
    let latitude_degrees = conditions.geographic_latitude_degrees;
    let hemisphere = if latitude_degrees < 0.0 { -1.0 } else { 1.0 };
    latitude_curve_value(mean, latitude_degrees)
        - 0.5
            * hemisphere
            * latitude_curve_value(range, latitude_degrees)
            * seasonal_temperature_phase_factor(conditions)
}

/// The weather's surface air's departure from its climate without the daily
/// cycle, and the departure of the air above the surface layer: over open
/// water, the marine share of the air mass's anomaly, and the surface layer's
/// excess of that air's departure from the sea; over sea ice, which insulates
/// the air from the water, the whole anomaly. The water's open share blends
/// the two. Compromise: air over islands takes the marine share too, since the
/// weather has no land flag.
fn surface_air_anomalies_c(
    climate: ClimateConditions,
    conditions: CelestialConditions,
    air_mass_anomaly_c: f32,
) -> (f32, f32) {
    let open_share =
        1.0 - water_freezing_potential(seasonal_water_temperature_c(climate, conditions));
    let marine_anomaly_c = seasonal_latitude_curve_value(
        MARINE_ANOMALY_SHARE_MEAN,
        MARINE_ANOMALY_SHARE_RANGE,
        conditions,
    ) * air_mass_anomaly_c;
    let surface_anomaly_c =
        air_mass_anomaly_c + open_share * (marine_anomaly_c - air_mass_anomaly_c);
    (
        surface_anomaly_c,
        surface_anomaly_c
            + open_share
                * SURFACE_LAYER_EXCESS
                * (marine_anomaly_c - air_sea_difference_c(conditions).0),
    )
}

/// The seasonal temperature cycle's sine of the season, which lags the
/// solstices.
fn seasonal_temperature_phase_factor(conditions: CelestialConditions) -> f32 {
    libm::sin(std::f64::consts::TAU * (f64::from(conditions.season_phase) - 0.34)) as f32
}

/// The closed-form first cosine coefficient of max(0, sun_direction.z) over
/// the day: the day's first harmonic of sunlight on level ground.
fn daylight_harmonic(conditions: CelestialConditions) -> f64 {
    let latitude = f64::from(conditions.celestial_latitude_degrees).to_radians();
    let solar_longitude = std::f64::consts::TAU * (f64::from(conditions.season_phase) - 0.25);
    let declination = libm::asin(libm::sin(23.44_f64.to_radians()) * libm::sin(solar_longitude));
    let mean_solar_elevation = libm::sin(latitude) * libm::sin(declination);
    let varying_solar_elevation = libm::cos(latitude) * libm::cos(declination);
    let varying_magnitude = varying_solar_elevation.abs();
    if varying_magnitude < 1.0e-9 {
        0.0
    } else if mean_solar_elevation >= varying_magnitude {
        varying_solar_elevation
    } else if mean_solar_elevation <= -varying_magnitude {
        0.0
    } else {
        let sunset_hour_angle =
            libm::acos((-mean_solar_elevation / varying_magnitude).clamp(-1.0, 1.0));
        let sunset_sine = libm::sin(sunset_hour_angle);
        varying_solar_elevation.signum()
            * (2.0 * mean_solar_elevation * sunset_sine
                + varying_magnitude
                    * (sunset_hour_angle + sunset_sine * libm::cos(sunset_hour_angle)))
            / std::f64::consts::PI
    }
}

fn diurnal_temperature_factor(conditions: CelestialConditions) -> f32 {
    let daylight_harmonic = daylight_harmonic(conditions);
    let hour_angle = std::f64::consts::TAU * (f64::from(conditions.day_phase) - 0.5);
    let thermal_frequency_time = std::f64::consts::TAU * DIURNAL_THERMAL_TIME_CONSTANT_DAYS;
    // Normalized steady response of a first-order thermal reservoir.
    let thermal_response = (libm::cos(hour_angle) + thermal_frequency_time * libm::sin(hour_angle))
        / f64::sqrt(1.0 + thermal_frequency_time * thermal_frequency_time);
    let daylight_response = smoothstep_range(
        0.0,
        DIURNAL_DAYLIGHT_HARMONIC_SATURATION,
        daylight_harmonic.abs(),
    );
    (daylight_harmonic.signum() * daylight_response * thermal_response) as f32
}

pub fn current_500_hpa_air_temperature_c(
    climate: ClimateConditions,
    conditions: CelestialConditions,
) -> f32 {
    let latitude_factor = seasonal_latitude_factor(conditions.geographic_latitude_degrees);
    // The offset approximates the standard-atmosphere lapse from sea level to
    // 500 hPa. The mid-troposphere follows half the surface seasonal amplitude.
    climate.annual_mean_air_temperature_c - AIR_TEMPERATURE_500_HPA_OFFSET_C
        + AIR_TEMPERATURE_500_HPA_SEASONAL_RANGE_FRACTION
            * climate.seasonal_temperature_range_c
            * latitude_factor
            * seasonal_temperature_phase_factor(conditions)
}

fn seasonal_latitude_factor(geographic_latitude_degrees: f32) -> f32 {
    let magnitude =
        smoothstep_range(0.0, 45.0, f64::from(geographic_latitude_degrees.abs())) as f32;
    if geographic_latitude_degrees < 0.0 {
        -magnitude
    } else {
        magnitude
    }
}

/// The lunar and solar tides' angles.
fn tide_angles(tide: TidalConditions, conditions: CelestialConditions) -> (f64, f64) {
    let orbit = celestial_orbit(conditions);
    let solar_hour_angle = std::f64::consts::TAU * (f64::from(conditions.day_phase) - 0.5);
    let lunar_hour_angle =
        solar_hour_angle + orbit.solar_right_ascension_rad - orbit.lunar_right_ascension_rad;
    let phase_offset = std::f64::consts::TAU * f64::from(tide.phase_offset);
    (
        2.0 * (lunar_hour_angle + phase_offset),
        2.0 * (solar_hour_angle + phase_offset),
    )
}

pub fn tide_height_m(tide: TidalConditions, conditions: CelestialConditions) -> f32 {
    let (lunar_angle, solar_angle) = tide_angles(tide, conditions);
    let tide_sum = libm::cos(lunar_angle) + 0.46 * libm::cos(solar_angle);
    0.5 * tide.reference_range_m * (tide_sum / 1.46) as f32
}

// Procedural fields share single-precision coordinate arithmetic with WGSL.
fn field_latitude_degrees(world_geometry: WorldGeometry, y_m: f32) -> f32 {
    let degrees = field_latitude_phase_degrees(world_geometry, y_m);
    if degrees > 90.0 {
        180.0 - degrees
    } else if degrees < -90.0 {
        -180.0 - degrees
    } else {
        degrees
    }
}

fn field_latitude_phase_degrees(world_geometry: WorldGeometry, y_m: f32) -> f32 {
    let period_m = 2.0 * (world_geometry.height_m() as f32);
    let cycle_y_m = y_m.rem_euclid(period_m);
    let degrees = 180.0 * cycle_y_m / (world_geometry.height_m() as f32);
    if degrees >= 180.0 {
        degrees - 360.0
    } else {
        degrees
    }
}

fn field_latitude_gradient_degrees_per_m(world_geometry: WorldGeometry, y_m: f32) -> f32 {
    let direction = if field_latitude_phase_degrees(world_geometry, y_m).abs() > 90.0 {
        -1.0
    } else {
        1.0
    };
    direction * 180.0 / (world_geometry.height_m() as f32)
}

fn field_local_solar_phase(world_geometry: WorldGeometry, global_day_phase: f32, x_m: f32) -> f32 {
    (global_day_phase.rem_euclid(1.0)
        + x_m.rem_euclid(world_geometry.width_m() as f32) / (world_geometry.width_m() as f32))
        .rem_euclid(1.0)
}

fn field_wrapped_x_m(world_geometry: WorldGeometry, value: f32) -> f32 {
    let period = world_geometry.width_m() as f32;
    let half_period = period / 2.0;
    if value >= -half_period && value < half_period {
        return value;
    }
    let wrapped = value.rem_euclid(period);
    if wrapped >= half_period {
        wrapped - period
    } else {
        wrapped
    }
}

pub fn world_celestial_conditions(
    world_geometry: WorldGeometry,
    world_time_seconds: f64,
    position_m: Vector,
) -> CelestialConditions {
    let global_day_phase = (0.5833 + world_time_seconds / WORLD_DAY_SECONDS).rem_euclid(1.0) as f32;
    CelestialConditions {
        geographic_latitude_degrees: field_latitude_degrees(world_geometry, position_m.y),
        celestial_latitude_degrees: field_latitude_phase_degrees(world_geometry, position_m.y),
        season_phase: (WORLD_ORBIT_EPOCH_PHASE
            + world_time_seconds / (WORLD_DAY_SECONDS * WORLD_YEAR_DAYS))
            .rem_euclid(1.0) as f32,
        day_phase: field_local_solar_phase(world_geometry, global_day_phase, position_m.x),
        lunar_longitude_phase: (WORLD_ORBIT_EPOCH_PHASE
            + world_time_seconds / (WORLD_DAY_SECONDS * WORLD_LUNAR_ORBIT_DAYS))
            .rem_euclid(1.0) as f32,
    }
}

pub fn world_climate_conditions(geographic_latitude_degrees: f32) -> ClimateConditions {
    ClimateConditions {
        annual_mean_air_temperature_c: climate_latitude_curve(
            CLIMATE_ANNUAL_MEAN_C,
            geographic_latitude_degrees,
        )
        .0,
        seasonal_temperature_range_c: climate_latitude_curve(
            CLIMATE_SEASONAL_RANGE_C,
            geographic_latitude_degrees,
        )
        .0,
        diurnal_temperature_range_c: climate_latitude_curve(
            CLIMATE_DIURNAL_RANGE_C,
            geographic_latitude_degrees,
        )
        .0,
        annual_mean_water_temperature_c: climate_latitude_curve(
            WATER_ANNUAL_MEAN_C,
            geographic_latitude_degrees,
        )
        .0,
        seasonal_water_temperature_range_c: climate_latitude_curve(
            WATER_SEASONAL_RANGE_C,
            geographic_latitude_degrees,
        )
        .0,
    }
}

/// The climate of the weather's surface air: the world's climate with the open
/// ocean's daily temperature range, from which `derive_weather` takes the air
/// over the sea. Compromise: air over islands takes it too, since the weather
/// has no land flag; their ground, snow and rendered thermals' warming keep the
/// land climate's. `weather_air_temperature_c_from_atmosphere` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
pub fn weather_climate_conditions(geographic_latitude_degrees: f32) -> ClimateConditions {
    ClimateConditions {
        diurnal_temperature_range_c: latitude_curve_value(
            MARINE_DIURNAL_RANGE_C,
            geographic_latitude_degrees,
        ),
        ..world_climate_conditions(geographic_latitude_degrees)
    }
}

/// The value of a climate table's curve at a latitude, and its slope per
/// degree of the latitude's magnitude. The curve passes through the knots as
/// a monotone cubic (PCHIP, Fritsch–Butland tangents), mirrored at the equator
/// and the poles. Monotone, it invents no extremes between calibrated knots,
/// as a Catmull-Rom spline would. Its slope runs on through every knot inside
/// a monotone run and vanishes only at the data's extremes and the mirrors, so
/// the glide across the climate's isotherms, which reads that slope, does not
/// fade at each knot. The mirrors keep it smooth through the equator and
/// poles. `climate_latitude_curve` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
fn climate_latitude_curve(knots: [f32; 10], geographic_latitude_degrees: f32) -> (f32, f32) {
    let knot_position = (geographic_latitude_degrees.abs() / 10.0).clamp(0.0, 9.0);
    let lower = (f32::floor(knot_position) as usize).min(8);
    let fraction = knot_position - lower as f32;
    // Mirrored at 0° and 90°, as climate is: the knot a step beyond either end
    // is the one a step inside it.
    let knot = |index: usize| knots[if index > 9 { 18 - index } else { index }];
    let tangent = |index: usize| {
        let before = knot(index) - knot(index.abs_diff(1));
        let after = knot(index + 1) - knot(index);
        if before * after > 0.0 {
            2.0 * before * after / (before + after)
        } else {
            0.0
        }
    };
    let (start, end) = (knot(lower), knot(lower + 1));
    let (start_tangent, end_tangent) = (tangent(lower), tangent(lower + 1));
    let fraction_squared = fraction * fraction;
    let fraction_cubed = fraction_squared * fraction;
    (
        (2.0 * fraction_cubed - 3.0 * fraction_squared + 1.0) * start
            + (fraction_cubed - 2.0 * fraction_squared + fraction) * start_tangent
            + (3.0 * fraction_squared - 2.0 * fraction_cubed) * end
            + (fraction_cubed - fraction_squared) * end_tangent,
        (6.0 * (fraction_squared - fraction) * (start - end)
            + (3.0 * fraction_squared - 4.0 * fraction + 1.0) * start_tangent
            + (3.0 * fraction_squared - 2.0 * fraction) * end_tangent)
            / 10.0,
    )
}

fn latitude_curve_value(knots: [f32; 10], geographic_latitude_degrees: f32) -> f32 {
    let knot_position = (geographic_latitude_degrees.abs() / 10.0).clamp(0.0, 9.0);
    let lower = f32::floor(knot_position) as usize;
    let upper = (lower + 1).min(knots.len() - 1);
    let fraction = knot_position - lower as f32;
    let amount = fraction * fraction * (3.0 - 2.0 * fraction);
    knots[lower] + amount * (knots[upper] - knots[lower])
}

pub fn procedural_tidal_conditions(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> TidalConditions {
    procedural_tidal_sample(world_geometry, match_seed, position_m).conditions
}

fn procedural_tidal_sample(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> TidalSample {
    let response = terrain_fractal_noise_sample(
        world_geometry,
        match_seed,
        TIDE_RESPONSE_NOISE_FIELD,
        f64::from(position_m.x),
        f64::from(position_m.y),
        131_072.0,
        TIDE_OCTAVE_COUNT,
        0.5,
        TIDE_CIRCLE_OCTAVE_COUNT,
    );
    let lag = terrain_fractal_noise_sample(
        world_geometry,
        match_seed,
        TIDE_LAG_NOISE_FIELD,
        f64::from(position_m.x),
        f64::from(position_m.y),
        131_072.0,
        TIDE_OCTAVE_COUNT,
        0.5,
        TIDE_CIRCLE_OCTAVE_COUNT,
    );
    TidalSample {
        // The seeded range and lag stand in for unresolved basin resonance.
        conditions: TidalConditions {
            reference_range_m: 1.25 + 0.75 * response.value as f32,
            phase_offset: 0.08 * lag.value as f32,
        },
        range_gradient_per_m: Vector::new(
            (0.75 * response.gradient_x_per_m) as f32,
            (0.75 * response.gradient_y_per_m) as f32,
        ),
        phase_gradient_per_m: Vector::new(
            (0.08 * lag.gradient_x_per_m) as f32,
            (0.08 * lag.gradient_y_per_m) as f32,
        ),
    }
}

pub fn procedural_water_height_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_time_seconds: f64,
    position_m: Vector,
) -> f32 {
    tide_height_m(
        procedural_tidal_conditions(world_geometry, match_seed, position_m),
        world_celestial_conditions(world_geometry, world_time_seconds, position_m),
    )
}

pub fn procedural_water_depth_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_time_seconds: f64,
    position_m: Vector,
) -> f32 {
    (procedural_water_height_m(world_geometry, match_seed, world_time_seconds, position_m)
        - procedural_ground_elevation_m(world_geometry, match_seed, world_time_seconds, position_m))
    .max(0.0)
}

/// The solid surface, bedrock or ice, that water stands on and boats ground on.
pub fn procedural_ground_elevation_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    world_time_seconds: f64,
    position_m: Vector,
) -> f32 {
    let celestial = world_celestial_conditions(world_geometry, world_time_seconds, position_m);
    let climate = world_climate_conditions(celestial.geographic_latitude_degrees);
    procedural_solid_surface_elevation_m(
        world_geometry,
        match_seed,
        position_m,
        warm_season_air_temperature_c(climate),
        seasonal_water_temperature_c(climate, celestial),
    )
}

pub fn climate_surface(
    climate: ClimateConditions,
    conditions: CelestialConditions,
    water_vapor_g_kg: f32,
    surface_air_temperature_anomaly_c: f32,
    precipitation_intensity: f32,
    elevation_m: f32,
) -> SurfaceClimate {
    let air_temperature_c =
        current_air_temperature_c(climate, conditions) + surface_air_temperature_anomaly_c;
    let latitude_factor = seasonal_latitude_factor(conditions.geographic_latitude_degrees);
    let seasonal_phase = std::f64::consts::TAU * (f64::from(conditions.season_phase) - 0.38);
    let ground_temperature_c = climate.annual_mean_air_temperature_c
        + 0.42
            * climate.seasonal_temperature_range_c
            * latitude_factor
            * libm::sin(seasonal_phase) as f32
        + 0.15
            * land_diurnal_temperature_range_c(climate, conditions)
            * diurnal_temperature_factor(conditions)
        + 0.25 * surface_air_temperature_anomaly_c;
    let water_temperature_c = seasonal_water_temperature_c(climate, conditions);
    let ground_temperature_at_elevation_c = ground_temperature_c - 0.0065 * elevation_m.max(0.0);
    let air_temperature_at_elevation_c = air_temperature_c - 0.0065 * elevation_m.max(0.0);
    let relative_humidity = water_vapor_g_kg
        / water_vapor_saturation_capacity_g_kg(
            air_temperature_at_elevation_c,
            pressure_at_height_hpa(
                elevation_m.max(0.0),
                0.5 * (air_temperature_c + air_temperature_at_elevation_c),
            ),
        );
    let moisture_support = smoothstep_range(0.45, 0.95, f64::from(relative_humidity)) as f32;
    let weather_standard_deviation_c = seasonal_latitude_curve_value(
        TEMPERATURE_ANOMALY_P99_MEAN_C,
        TEMPERATURE_ANOMALY_P99_RANGE_C,
        conditions,
    ) / 2.326;
    // The 1.702 logistic approximates a standard normal CDF without truncating
    // the observed temperature tails at one standard deviation.
    let freezing_probability = 1.0
        / (1.0
            + libm::expf(1.702 * ground_temperature_at_elevation_c / weather_standard_deviation_c));
    let snow_retention = 1.0 - (1.0 - freezing_probability).powi(3);
    let persistent_snow = snow_retention * (0.35 + 0.65 * moisture_support);
    let snowfall_cold =
        1.0 - smoothstep_range(-1.0, 2.0, f64::from(air_temperature_at_elevation_c)) as f32;
    let fresh_snow = precipitation_intensity.clamp(0.0, 1.0) * snowfall_cold;
    let snow_before_melt = persistent_snow + fresh_snow * (1.0 - persistent_snow);
    let melt = smoothstep_range(0.0, 6.0, f64::from(air_temperature_at_elevation_c)) as f32;
    let seasonal_snow_cover = snow_before_melt * (1.0 - 0.75 * melt);
    let solid_ice_cover = glacier_cover(elevation_m, warm_season_air_temperature_c(climate));
    let polar_ice_closure = water_ice_cover(elevation_m, water_temperature_c);

    SurfaceClimate {
        air_temperature_c,
        ground_temperature_c,
        water_temperature_c: water_temperature_c.max(SEAWATER_FREEZING_POINT_C),
        seasonal_snow_cover,
        polar_ice_closure,
        solid_ice_cover,
    }
}

/// The sea's mixed-layer temperature. Below seawater's freezing point, its
/// deficit stands for the heat that went into sea ice, while the surface
/// stays at freezing.
fn seasonal_water_temperature_c(
    climate: ClimateConditions,
    conditions: CelestialConditions,
) -> f32 {
    let hemisphere = if conditions.geographic_latitude_degrees < 0.0 {
        -1.0
    } else {
        1.0
    };
    climate.annual_mean_water_temperature_c
        + 0.5
            * climate.seasonal_water_temperature_range_c
            * hemisphere
            * seasonal_water_phase_factor(conditions)
}

/// The sea's seasonal cycle's sine of the season, which lags the air's.
fn seasonal_water_phase_factor(conditions: CelestialConditions) -> f32 {
    libm::sin(std::f64::consts::TAU * (f64::from(conditions.season_phase) - 0.425)) as f32
}

fn water_ice_cover(bedrock_elevation_m: f32, effective_water_temperature_c: f32) -> f32 {
    if bedrock_elevation_m >= 0.0 {
        0.0
    } else {
        water_freezing_potential(effective_water_temperature_c)
    }
}

fn water_freezing_potential(effective_water_temperature_c: f32) -> f32 {
    1.0 - smoothstep_range(-2.0, 0.0, f64::from(effective_water_temperature_c)) as f32
}

/// Saturation vapour pressure's Magnus coefficients (Alduchov and Eskridge
/// 1996, J. Appl. Meteorol. 35): e_s = c·exp(a·T / (b + T)) hPa, over water at
/// and above freezing and over ice below, within 0.3% of Murphy and Koop's
/// (2005, Q. J. R. Meteorol. Soc. 131) reference from −40 to 40 °C. MERRA-2's
/// surface relative humidity, which calibrates total water, takes the same
/// phases; `low_cloud` blends the two in mixed-phase cloud.
fn saturation_vapor_pressure_coefficients(air_temperature_c: f32) -> (f32, f32, f32) {
    if air_temperature_c >= 0.0 {
        WATER_MAGNUS_COEFFICIENTS
    } else {
        ICE_MAGNUS_COEFFICIENTS
    }
}

const WATER_MAGNUS_COEFFICIENTS: (f32, f32, f32) = (6.1094, 17.625, 243.04);
const ICE_MAGNUS_COEFFICIENTS: (f32, f32, f32) = (6.1121, 22.587, 273.86);

fn magnus_vapor_pressure_hpa(
    (base_hpa, growth, offset_c): (f32, f32, f32),
    air_temperature_c: f32,
) -> f32 {
    base_hpa * libm::expf(growth * air_temperature_c / (offset_c + air_temperature_c))
}

/// The Magnus saturation's fractional growth per degree, d ln e_s / dT.
fn magnus_growth_per_c((_, growth, offset_c): (f32, f32, f32), air_temperature_c: f32) -> f32 {
    growth * offset_c / ((offset_c + air_temperature_c) * (offset_c + air_temperature_c))
}

/// Specific humidity, ε·e / (p − (1 − ε)·e) with ε = 0.622.
fn specific_humidity_g_kg(vapor_pressure_hpa: f32, pressure_hpa: f32) -> f32 {
    622.0 * vapor_pressure_hpa / (pressure_hpa - 0.378 * vapor_pressure_hpa)
}

fn water_vapor_saturation_capacity_g_kg(air_temperature_c: f32, pressure_hpa: f32) -> f32 {
    specific_humidity_g_kg(
        magnus_vapor_pressure_hpa(
            saturation_vapor_pressure_coefficients(air_temperature_c),
            air_temperature_c,
        ),
        pressure_hpa,
    )
}

/// The dew point of air holding `relative_humidity` of its saturation: the
/// temperature at which its vapour saturates over water, inverting the Magnus
/// form (Lawrence 2005, Bull. Am. Meteorol. Soc. 86). The humidity is over ice
/// below freezing, so its vapour pressure comes from that saturation.
fn dew_point_c(air_temperature_c: f32, relative_humidity: f32) -> f32 {
    let (base_hpa, growth, offset_c) = WATER_MAGNUS_COEFFICIENTS;
    let vapor_hpa = relative_humidity
        * magnus_vapor_pressure_hpa(
            saturation_vapor_pressure_coefficients(air_temperature_c),
            air_temperature_c,
        );
    let saturation_exponent = libm::logf(vapor_hpa / base_hpa);
    offset_c * saturation_exponent / (growth - saturation_exponent)
}

/// Espy's height at which lifted surface air condenses, where its clouds have
/// their base.
pub fn lifting_condensation_level_m(air_temperature_c: f32, relative_humidity: f32) -> f32 {
    CONDENSATION_LEVEL_M_PER_C
        * (air_temperature_c - dew_point_c(air_temperature_c, relative_humidity)).max(0.0)
}

/// Convective available potential energy of surface air, in J/kg: the work
/// its buoyancy does, R_d·∫(T_parcel − T) d ln p, as it rises from its
/// condensation level to where it is no longer buoyant. Compromise: the
/// weather has no temperature profile but the 500 hPa one, so the parcel's
/// excess over it, the negative lifted index, stands for the whole profile:
/// buoyancy rises linearly in ln p from zero at the condensation level to that
/// excess at 500 hPa and falls back to zero as far above, a triangle of area
/// R_d·(−LI)·ln(p_condensation / 500 hPa).
pub fn convective_available_potential_energy_j_kg(
    surface_air_temperature_c: f32,
    relative_humidity: f32,
    surface_pressure_hpa: f32,
    air_temperature_500_hpa_c: f32,
) -> f32 {
    let (parcel_c, condensation_hpa) = surface_parcel_at_500_hpa(
        surface_air_temperature_c,
        relative_humidity,
        surface_pressure_hpa,
    );
    DRY_AIR_GAS_CONSTANT_J_KG_K
        * (parcel_c - air_temperature_500_hpa_c).max(0.0)
        * libm::logf(condensation_hpa / 500.0).max(0.0)
}

/// The temperature surface air reaches at 500 hPa, lifted dry-adiabatically
/// to saturation and then along its pseudo-adiabat, and the pressure where it
/// saturates. It conserves its pseudo-equivalent potential temperature θe,
/// whose form and condensation temperature are Bolton's (1980, Mon. Weather
/// Rev. 108, eqs. 43 and 15). Compromise: the condensate's latent heat is
/// vaporization's at every temperature, as in the lifted index, without the
/// heat of the mixed-phase cloud's freezing.
fn surface_parcel_at_500_hpa(
    surface_air_temperature_c: f32,
    relative_humidity: f32,
    surface_pressure_hpa: f32,
) -> (f32, f32) {
    let mixing_ratio_g_kg =
        |vapor_hpa: f32, pressure_hpa: f32| 622.0 * vapor_hpa / (pressure_hpa - vapor_hpa);
    let dry_exponent = |mixing_ratio_g_kg: f32| 0.2854 * (1.0 - 0.28e-3 * mixing_ratio_g_kg);
    let theta_e_k =
        |temperature_k: f32, pressure_hpa: f32, mixing_ratio_g_kg: f32, condensation_k: f32| {
            temperature_k
                * libm::powf(1000.0 / pressure_hpa, dry_exponent(mixing_ratio_g_kg))
                * libm::expf(
                    (3.376 / condensation_k - 0.00254)
                        * mixing_ratio_g_kg
                        * (1.0 + 0.81e-3 * mixing_ratio_g_kg),
                )
        };
    let humidity = relative_humidity.min(1.0);
    let temperature_k = surface_air_temperature_c + 273.15;
    let dew_point_k = dew_point_c(surface_air_temperature_c, humidity) + 273.15;
    let condensation_k =
        1.0 / (1.0 / (dew_point_k - 56.0) + libm::logf(temperature_k / dew_point_k) / 800.0) + 56.0;
    let mixing = mixing_ratio_g_kg(
        humidity
            * magnus_vapor_pressure_hpa(
                saturation_vapor_pressure_coefficients(surface_air_temperature_c),
                surface_air_temperature_c,
            ),
        surface_pressure_hpa,
    );
    let theta_e = theta_e_k(temperature_k, surface_pressure_hpa, mixing, condensation_k);
    let (mut cold_k, mut warm_k) = (150.0, condensation_k);
    for _ in 0..24 {
        let middle_k = 0.5 * (cold_k + warm_k);
        let saturation_g_kg = mixing_ratio_g_kg(
            magnus_vapor_pressure_hpa(WATER_MAGNUS_COEFFICIENTS, middle_k - 273.15),
            500.0,
        );
        if theta_e_k(middle_k, 500.0, saturation_g_kg, middle_k) > theta_e {
            warm_k = middle_k;
        } else {
            cold_k = middle_k;
        }
    }
    (
        0.5 * (cold_k + warm_k) - 273.15,
        surface_pressure_hpa
            * libm::powf(condensation_k / temperature_k, 1.0 / dry_exponent(mixing)),
    )
}

/// Hydrostatic pressure at `height_m` above sea level, falling e-fold per
/// R_d·T̄/g for the column's mean temperature T̄.
fn pressure_at_height_hpa(height_m: f32, column_mean_temperature_c: f32) -> f32 {
    SEA_LEVEL_PRESSURE_HPA
        * libm::expf(
            -height_m / (DRY_AIR_SCALE_HEIGHT_M_PER_K * (column_mean_temperature_c + 273.15)),
        )
}

/// The saturated adiabat's lapse rate, Γd·(1 + L·q_s/(R_d·T)) / (1 + L·q_s/c_p ·
/// d ln e_s/dT), with saturation and latent heat over water.
fn saturated_adiabatic_lapse_rate_c_per_m(temperature_c: f32, pressure_hpa: f32) -> f32 {
    let latent_warming_c = LATENT_WARMING_C_PER_G_KG
        * specific_humidity_g_kg(
            magnus_vapor_pressure_hpa(WATER_MAGNUS_COEFFICIENTS, temperature_c),
            pressure_hpa,
        );
    DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        * (1.0
            + latent_warming_c
                / (DRY_ADIABATIC_LAPSE_RATE_C_PER_M
                    * DRY_AIR_SCALE_HEIGHT_M_PER_K
                    * (temperature_c + 273.15)))
        / (1.0 + latent_warming_c * magnus_growth_per_c(WATER_MAGNUS_COEFFICIENTS, temperature_c))
}

// Physical: the standard sea-level pressure. Compromise: surface air
// saturates at it rather than at the weather's local pressure, a few percent
// away. Total water is a ratio to this same saturation, so relative humidity
// keeps its calibration and only the absolute water, which latent heating and
// rain onset read, is off by as much.
const SEA_LEVEL_PRESSURE_HPA: f32 = 1013.25;
// Physical: g/c_p for dry air.
const DRY_ADIABATIC_LAPSE_RATE_C_PER_M: f32 = 0.0098;
// Physical: R_d/g, 287.05 J/(kg K) over 9.81 m/s², the hypsometric scale
// height per kelvin of the column's mean temperature.
const DRY_AIR_SCALE_HEIGHT_M_PER_K: f32 = 29.26;
// Physical: R_d, the gas constant of dry air.
const DRY_AIR_GAS_CONSTANT_J_KG_K: f32 = 287.05;
// Physical: L_v/c_p, 2.501 MJ/kg over 1004 J/(kg K), per g/kg of condensate,
// and L_s/c_p, 2.834 MJ/kg, per g/kg deposited as ice.
const LATENT_WARMING_C_PER_G_KG: f32 = 2.49;
const SUBLIMATION_WARMING_C_PER_G_KG: f32 = 2.82;
// Published: ECMWF's IFS takes cloud between freezing and 23 K below as mixed
// phase, its liquid share ((T − T₀ + 23 K)/23 K)² weighting saturation over
// water against ice and the latent heats of vaporization against sublimation
// (IFS Documentation Cy47r3, Part IV, eqs. 12.12–12.14). Compromise: a share
// set by temperature alone, standing in for the ice that nucleation and the
// Bergeron–Findeisen process grow over the cloud's life.
const MIXED_PHASE_RANGE_C: f32 = 23.0;
// Physical, published: the boundary layer's depth, through which unresolved
// ascent lifts surface air and over which friction acts on the surface wind.
// Garratt (1994, Earth-Sci. Rev. 37) puts the capping inversion of a convective
// boundary layer generally below 2–3 km, at about 1.2 km in a typical profile
// and about 0.5 km under marine stratocumulus.
const BOUNDARY_LAYER_DEPTH_M: f32 = 1000.0;
// Physical, published: the lifting condensation level rises about 125 m per
// kelvin of dew-point depression (Lawrence 2005, Bull. Am. Meteorol. Soc. 86).
const CONDENSATION_LEVEL_M_PER_C: f32 = 125.0;
// Physical, published: the Smith scheme's critical relative humidity on the
// 1.5 km grid of the Met Office's regional configuration, 0.96 at the surface
// falling monotonically to 0.80 at 850 m and fixed above (Bush et al. 2020,
// Geosci. Model Dev. 13; the profile is stated in its discussion paper,
// gmd-2019-130). The moisture field resolves down to about 500 m at fixed
// metre wavelengths on every world size, so its unresolved spread is a
// kilometre-scale grid's on any world. Compromise: linear between.
const SURFACE_CRITICAL_RELATIVE_HUMIDITY: f32 = 0.96;
const CLOUD_LEVEL_CRITICAL_RELATIVE_HUMIDITY: f32 = 0.80;
const CLOUD_LEVEL_HEIGHT_M: f32 = 850.0;
// Physical, published: Kessler's (1969, Meteorol. Monogr. 32) autoconversion
// threshold of 0.5 g/m³, as used by Schultz (1995, Mon. Weather Rev. 123),
// taken per kilogram of the roughly 1 kg/m³ air of low cloud.
const AUTOCONVERSION_THRESHOLD_G_KG: f32 = 0.5;
// Physical, published: the Bergeron–Findeisen factor of Sundqvist, Berge and
// Kristjánsson (1989, Mon. Weather Rev. 117), 1 + 0.5√(268 K − T) over the 20 K
// below its onset, as NOAA's Zhao–Carr scheme implements it (zhaocarr_precpd.f
// in NCAR/ccpp-physics), by which ice growing at the droplets' expense lowers
// the cloud water that precipitation needs. Compromise: borrowed onto
// Kessler's threshold, without that scheme's scaling of the conversion rate,
// its collection factor, or its own 0.3 g/kg critical water.
const BERGERON_ONSET_C: f32 = -5.0;
const BERGERON_RANGE_C: f32 = 20.0;
const BERGERON_GAIN_PER_SQRT_C: f32 = 0.5;

struct LowCloud {
    cover: f32,
    rain_index: f32,
}

struct ParcelCondensation {
    liquid_share: f32,
    saturation_g_kg: f32,
    /// Relative growth of the saturation per kelvin.
    saturation_growth_per_c: f32,
    /// Condensing warms the air and so raises its saturation, which keeps this
    /// share of the excess as cloud water.
    latent_heating_factor: f32,
}

fn parcel_condensation(temperature_c: f32, pressure_hpa: f32) -> ParcelCondensation {
    let mixed_phase_ramp = (1.0 + temperature_c / MIXED_PHASE_RANGE_C).clamp(0.0, 1.0);
    let liquid_share = mixed_phase_ramp * mixed_phase_ramp;
    let liquid_share_growth_per_c = if mixed_phase_ramp < 1.0 {
        2.0 * mixed_phase_ramp / MIXED_PHASE_RANGE_C
    } else {
        0.0
    };
    let water_saturation_hpa = magnus_vapor_pressure_hpa(WATER_MAGNUS_COEFFICIENTS, temperature_c);
    let ice_saturation_hpa = magnus_vapor_pressure_hpa(ICE_MAGNUS_COEFFICIENTS, temperature_c);
    let saturation_hpa =
        liquid_share * water_saturation_hpa + (1.0 - liquid_share) * ice_saturation_hpa;
    let mixed_saturation_growth_per_c = (liquid_share
        * water_saturation_hpa
        * magnus_growth_per_c(WATER_MAGNUS_COEFFICIENTS, temperature_c)
        + (1.0 - liquid_share)
            * ice_saturation_hpa
            * magnus_growth_per_c(ICE_MAGNUS_COEFFICIENTS, temperature_c)
        + liquid_share_growth_per_c * (water_saturation_hpa - ice_saturation_hpa))
        / saturation_hpa;
    let saturation_g_kg = specific_humidity_g_kg(saturation_hpa, pressure_hpa);
    let latent_warming_c_per_g_kg = liquid_share * LATENT_WARMING_C_PER_G_KG
        + (1.0 - liquid_share) * SUBLIMATION_WARMING_C_PER_G_KG;
    let latent_heating_factor =
        1.0 / (1.0 + latent_warming_c_per_g_kg * mixed_saturation_growth_per_c * saturation_g_kg);
    ParcelCondensation {
        liquid_share,
        saturation_g_kg,
        saturation_growth_per_c: mixed_saturation_growth_per_c,
        latent_heating_factor,
    }
}

/// Low cloud from Smith's (1990, Q. J. R. Meteorol. Soc. 116) statistical
/// scheme after Sommeria and Deardorff (1977, J. Atmos. Sci. 34): unresolved
/// total water spreads over a symmetric triangular distribution, half-width
/// `(1 - RH_crit)` of saturation, about the local value, and the share above
/// saturation is cloud. Physical, with two inputs from other layers: total
/// water is the faked moisture field, standing in for moisture transport, and
/// the surface air's temperature, lifted dry-adiabatically, stands in for the
/// cloud's liquid-water temperature. The spread is the critical humidity's at
/// the lifted air's height.
///
/// Compromise: the scheme evaluates surface air lifted by `lifted_m`, standing
/// in for the air at the cloud level, of which the model has no profile. The
/// boundary layer's top would cloud almost everywhere and its condensation
/// level would cover half of every sky.
///
/// The rain index is the cloud cover times the share of its in-cloud water above
/// the autoconversion threshold, Kessler's conversion rate relative to its
/// rate for all of that water. Semi-physical: an index without rate units.
///
/// Compromise: rain onset depends on cloud depth, entrainment and upper-air
/// humidity, which the model lacks, so the cloud water is one lifted surface
/// parcel's.
///
/// `low_cloud` in `crates/browser/src/shader/components/environment.wgsl`
/// mirrors this scheme and its constants.
fn low_cloud(total_water_g_kg: f32, surface_air_temperature_c: f32, lifted_m: f32) -> LowCloud {
    let parcel_temperature_c =
        surface_air_temperature_c - DRY_ADIABATIC_LAPSE_RATE_C_PER_M * lifted_m;
    let ParcelCondensation {
        saturation_g_kg,
        latent_heating_factor,
        ..
    } = parcel_condensation(
        parcel_temperature_c,
        pressure_at_height_hpa(
            lifted_m,
            0.5 * (surface_air_temperature_c + parcel_temperature_c),
        ),
    );
    let critical_relative_humidity = SURFACE_CRITICAL_RELATIVE_HUMIDITY
        + (CLOUD_LEVEL_CRITICAL_RELATIVE_HUMIDITY - SURFACE_CRITICAL_RELATIVE_HUMIDITY)
            * (lifted_m / CLOUD_LEVEL_HEIGHT_M).min(1.0);
    let spread_g_kg = (1.0 - critical_relative_humidity) * saturation_g_kg;
    let excess = (total_water_g_kg - saturation_g_kg) / spread_g_kg;
    let (cover, condensate_per_spread) = if excess <= -1.0 {
        (0.0, 0.0)
    } else if excess <= 0.0 {
        let rise = 1.0 + excess;
        (0.5 * rise * rise, rise * rise * rise / 6.0)
    } else if excess < 1.0 {
        let fall = 1.0 - excess;
        (1.0 - 0.5 * fall * fall, excess + fall * fall * fall / 6.0)
    } else {
        (1.0, excess)
    };
    let cloud_water_g_kg = latent_heating_factor * spread_g_kg * condensate_per_spread;
    let bergeron_factor = 1.0
        + BERGERON_GAIN_PER_SQRT_C
            * (BERGERON_ONSET_C - parcel_temperature_c)
                .clamp(0.0, BERGERON_RANGE_C)
                .sqrt();
    let threshold_g_kg = AUTOCONVERSION_THRESHOLD_G_KG / bergeron_factor;
    let rain_index = if cloud_water_g_kg > 0.0 {
        (cover * (1.0 - cover * threshold_g_kg / cloud_water_g_kg)).max(0.0)
    } else {
        0.0
    };
    LowCloud { cover, rain_index }
}

// The 700 hPa air's annual mean temperature and peak-to-peak seasonal range,
// from the NCEP/NCAR reanalysis's 1991–2020 monthly long-term means: for each
// knot, month and hemisphere, the cos(latitude)-weighted mean over ocean
// cells (ERA5's land–sea mask below 0.5, sea ice included) within 5° of the
// knot, the hemispheres averaged with the southern calendar shifted by six
// months, then fitted by least squares with the land air's seasonal phase,
// which leaves 0.1–1.2 K RMS against the monthly means. Only the Arctic has
// ocean at the 90° knot, so it keeps the 80° knot's values. Keep these
// tables synchronized with `crates/browser/src/shader/components/environment.wgsl`.
const AIR_TEMPERATURE_700_HPA_ANNUAL_MEAN_C: [f32; 10] = [
    9.55, 9.69, 8.53, 4.35, -1.33, -7.48, -12.71, -17.13, -20.44, -20.44,
];
const AIR_TEMPERATURE_700_HPA_SEASONAL_RANGE_C: [f32; 10] = [
    0.0, 0.11, 2.39, 7.08, 10.55, 10.32, 10.29, 11.95, 13.45, 13.45,
];
// Compromise: the air mass's anomaly fades linearly with height, from the
// surface air's to the 500 hPa air's share, taken at the standard
// atmosphere's 3012 m for 700 hPa and 5574 m for 500 hPa.
const SURFACE_AIR_MASS_COUPLING_700_HPA: f32 =
    1.0 - (1.0 - SURFACE_AIR_MASS_COUPLING_500_HPA) * 3_012.0 / 5_574.0;
// Fitted: the capped stratus cover S·(1 − exp(−EIS/E)), overlapped at random
// with the lifted air's low cover over 1024 worlds (72 × 32 points, sea only,
// each world at its own time of year), against CALIPSO-GOCCP v3.1.2's
// 2006–2018 ocean low cloud (below 3.2 km) in the 24 quarters of the 10°
// bands from 0° to 60°, hemispheres averaged with the southern calendar
// shifted by six months. Least squares gives S = 0.45 and E = 0.84 K at an
// RMS of 0.043; E rounded to 1 K leaves it at 0.044.
const CAPPED_STRATUS_COVER: f32 = 0.45;
const STRATUS_INVERSION_STRENGTH_SCALE_C: f32 = 1.0;

/// Cover of the stratus under the inversion that caps the boundary layer.
/// Stratiform low cloud follows the estimated inversion strength (Wood and
/// Bretherton 2006, J. Climate 19), the 700 hPa air's potential temperature
/// above the surface air's less the warming a moist adiabat would give from
/// the condensation level to 700 hPa: EIS = θ700 − θ0 − Γm(850 hPa)·(z700 −
/// LCL), Γm the moist adiabat's potential-temperature gradient at the mean of
/// the two temperatures. Uncapped air has none, and the cover saturates
/// smoothly toward `CAPPED_STRATUS_COVER` as the cap strengthens. The 700 hPa
/// air takes its observed climate and the share
/// `SURFACE_AIR_MASS_COUPLING_700_HPA` of the surface air mass's anomaly.
///
/// Compromise: an empirical closure, standing in for the entrainment,
/// subsidence and cloud-top cooling that set a capped layer's depth, water and
/// cover. Compromise: the stratus holds no cloud water, so it never drizzles,
/// as real stratocumulus often does. Compromise: islands take the stratus of
/// the sea around them, since the weather has no land flag, without the
/// afternoon thermals that would break it over land. Over sea ice, whose air
/// takes the land climate's, the inversion is far stronger than observed, but
/// the cover has saturated there. Compromise: the estimate grows as the
/// condensation level rises, so air too dry to saturate under the cap takes
/// the stratus too; over the sea, condensation levels above the boundary
/// layer's depth hold under 1% of the weather in every 10° band and season.
///
/// `boundary_layer_stratus_cover` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
fn boundary_layer_stratus_cover(
    surface_air_temperature_c: f32,
    surface_pressure_hpa: f32,
    condensation_level_m: f32,
    surface_air_temperature_anomaly_c: f32,
    conditions: CelestialConditions,
) -> f32 {
    let latitude = conditions.geographic_latitude_degrees;
    let hemisphere = if latitude < 0.0 { -1.0 } else { 1.0 };
    let air_temperature_700_hpa_c =
        climate_latitude_curve(AIR_TEMPERATURE_700_HPA_ANNUAL_MEAN_C, latitude).0
            + 0.5
                * hemisphere
                * climate_latitude_curve(AIR_TEMPERATURE_700_HPA_SEASONAL_RANGE_C, latitude).0
                * seasonal_temperature_phase_factor(conditions)
            + SURFACE_AIR_MASS_COUPLING_700_HPA * surface_air_temperature_anomaly_c;
    // R_d/c_p, the exponent of potential temperature.
    let potential_exponent = DRY_ADIABATIC_LAPSE_RATE_C_PER_M * DRY_AIR_SCALE_HEIGHT_M_PER_K;
    let lower_tropospheric_stability_c = (air_temperature_700_hpa_c + 273.15)
        * libm::powf(1000.0 / 700.0, potential_exponent)
        - (surface_air_temperature_c + 273.15)
            * libm::powf(1000.0 / surface_pressure_hpa, potential_exponent);
    let layer_temperature_c = 0.5 * (surface_air_temperature_c + air_temperature_700_hpa_c);
    let height_700_hpa_m = DRY_AIR_SCALE_HEIGHT_M_PER_K
        * (layer_temperature_c + 273.15)
        * libm::logf(surface_pressure_hpa / 700.0);
    let moist_potential_temperature_gradient_c_per_m = DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        - saturated_adiabatic_lapse_rate_c_per_m(layer_temperature_c, 850.0);
    let inversion_strength_c = lower_tropospheric_stability_c
        - moist_potential_temperature_gradient_c_per_m * (height_700_hpa_m - condensation_level_m);
    CAPPED_STRATUS_COVER
        * (1.0 - libm::expf(-inversion_strength_c.max(0.0) / STRATUS_INVERSION_STRENGTH_SCALE_C))
}

// Calibrated: the standard normal scores of the rain index's distribution
// where it rains, at indices 0.05, 0.10, …, 0.95, over 512 seeded worlds,
// each sampled across its surface at a different time as the 64 of
// `procedural_rain_rates_follow_observed_ocean_rain_rates` in
// crates/game/tests/tuning.rs are: 29 516 of 294 912 samples rain, the
// largest index is 0.968, and 20 exceed 0.95. Keep these synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const RAIN_INDEX_NORMAL_SCORES: [f32; 19] = [
    -1.769, -1.395, -1.151, -0.952, -0.779, -0.618, -0.466, -0.307, -0.147, 0.021, 0.204, 0.405,
    0.629, 0.869, 1.120, 1.431, 1.814, 2.385, 3.204,
];
const RAIN_INDEX_KNOT_SPACING: f32 = 0.05;
// Published: Kedem and Chiu's (1987, Proc. Natl. Acad. Sci. 84) lognormal
// Λ(μ = −1.438, σ² = 3.614) of positive rain rates in mm/h, GATE's radar means over
// 40 × 40 km² and 15 minutes on the tropical Atlantic: median 0.24 mm/h.
const OCEAN_RAIN_RATE_LOG_MEAN: f32 = -1.438;
const OCEAN_RAIN_RATE_LOG_DEVIATION: f32 = 1.901;

/// The rain rate, in mm/h, where the rain index is `rain_index`: the rate at
/// the same quantile of observed ocean rain rates as the index has among the
/// indices of raining weather, its normal score interpolated linearly between
/// knots and below the lowest. Compromises: the index has no rate units until
/// clouds gain the depth that sets a rate, and the observed rates are means
/// over areas larger than the weather resolves, which understate the heaviest
/// rain. Above the top knot the score holds, so the rate stays at the
/// population's top fitted quantile, about 100 mm/h, standing in for a
/// saturation that no source gives within natural rates; ring-wave roughness
/// is measured only up to 50 mm/h.
///
/// `rain_rate_mm_h` in `crates/browser/src/shader/components/environment.wgsl`
/// mirrors this mapping and its constants.
pub fn rain_rate_mm_h(rain_index: f32) -> f32 {
    if rain_index <= 0.0 {
        return 0.0;
    }
    let position = (rain_index / RAIN_INDEX_KNOT_SPACING - 1.0)
        .min((RAIN_INDEX_NORMAL_SCORES.len() - 1) as f32);
    let lower = position
        .floor()
        .clamp(0.0, (RAIN_INDEX_NORMAL_SCORES.len() - 2) as f32);
    let fraction = position - lower;
    let lower = lower as usize;
    let score = RAIN_INDEX_NORMAL_SCORES[lower]
        + fraction * (RAIN_INDEX_NORMAL_SCORES[lower + 1] - RAIN_INDEX_NORMAL_SCORES[lower]);
    libm::expf(OCEAN_RAIN_RATE_LOG_MEAN + OCEAN_RAIN_RATE_LOG_DEVIATION * score)
}

fn ecliptic_direction(longitude: f64, latitude: f64, obliquity: f64) -> [f64; 3] {
    let ecliptic_x = libm::cos(latitude) * libm::cos(longitude);
    let ecliptic_y = libm::cos(latitude) * libm::sin(longitude);
    let ecliptic_z = libm::sin(latitude);
    [
        ecliptic_x,
        ecliptic_y * libm::cos(obliquity) - ecliptic_z * libm::sin(obliquity),
        ecliptic_y * libm::sin(obliquity) + ecliptic_z * libm::cos(obliquity),
    ]
}

fn topocentric_moon_direction(
    geocentric_direction: [f32; 3],
    observer_radius_planet_radii: f32,
) -> [f32; 3] {
    let x = LUNAR_DISTANCE_PLANET_RADII * f64::from(geocentric_direction[0]);
    let y = LUNAR_DISTANCE_PLANET_RADII * f64::from(geocentric_direction[1]);
    let z = LUNAR_DISTANCE_PLANET_RADII * f64::from(geocentric_direction[2])
        - f64::from(observer_radius_planet_radii);
    let length = f64::sqrt(x * x + y * y + z * z);
    [
        (x / length) as f32,
        (y / length) as f32,
        (z / length) as f32,
    ]
}

fn array3_f64(value: [f32; 3]) -> [f64; 3] {
    [
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
    ]
}

fn dot3(left: [f64; 3], right: [f64; 3]) -> f64 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

fn angular_separation(left: [f64; 3], right: [f64; 3]) -> f64 {
    let cross = [
        left[1] * right[2] - left[2] * right[1],
        left[2] * right[0] - left[0] * right[2],
        left[0] * right[1] - left[1] * right[0],
    ];
    libm::atan2(f64::sqrt(dot3(cross, cross)), dot3(left, right))
}

fn circle_overlap_fraction(separation: f64, target_radius: f64, occluder_radius: f64) -> f64 {
    if separation >= target_radius + occluder_radius {
        return 0.0;
    }
    if separation <= (target_radius - occluder_radius).abs() {
        return if occluder_radius >= target_radius {
            1.0
        } else {
            occluder_radius * occluder_radius / (target_radius * target_radius)
        };
    }
    let target_angle = libm::acos(
        ((separation * separation + target_radius * target_radius
            - occluder_radius * occluder_radius)
            / (2.0 * separation * target_radius))
            .clamp(-1.0, 1.0),
    );
    let occluder_angle = libm::acos(
        ((separation * separation + occluder_radius * occluder_radius
            - target_radius * target_radius)
            / (2.0 * separation * occluder_radius))
            .clamp(-1.0, 1.0),
    );
    let lens = 0.5
        * f64::sqrt(
            (-separation + target_radius + occluder_radius)
                * (separation + target_radius - occluder_radius)
                * (separation - target_radius + occluder_radius)
                * (separation + target_radius + occluder_radius),
        );
    (target_radius * target_radius * target_angle
        + occluder_radius * occluder_radius * occluder_angle
        - lens)
        / (std::f64::consts::PI * target_radius * target_radius)
}

/// A light's geometric direction, as `celestial_direction_at_position` in
/// lighting.wgsl, which names the compromise of leaving out refraction.
fn celestial_direction(latitude: f64, declination: f64, hour_angle: f64) -> [f32; 3] {
    let east = -libm::cos(declination) * libm::sin(hour_angle);
    let north = libm::sin(declination) * libm::cos(latitude)
        - libm::cos(declination) * libm::sin(latitude) * libm::cos(hour_angle);
    let up = libm::sin(latitude) * libm::sin(declination)
        + libm::cos(latitude) * libm::cos(declination) * libm::cos(hour_angle);
    [east as f32, north as f32, up as f32]
}

#[derive(Clone, Copy)]
struct PressureSample {
    potential_m2_s: f64,
    gradient_m_s: Vector,
    /// The derivatives of `gradient_m_s`: xx, xy, and yy.
    hessian_per_s: [f32; 3],
    /// The climate band's and zonal belts' share of the gradient and Hessian.
    climate_gradient_m_s: Vector,
    climate_hessian_per_s: [f32; 3],
    synoptic_gradient_m_s: Vector,
    /// The slower wind's that raises the sea (`SEA_SYNOPTIC_WIND_SHARE`).
    sea_gradient_m_s: Vector,
    surface_gust_signal: f32,
}

#[derive(Clone, Copy)]
struct WindBand {
    wavelength_m: f32,
    variance_fraction: f32,
    midlatitude_variance_transfer: f32,
    midlatitude_zonal_aspect: f32,
    synoptic_coupling: f32,
}

// The climate band retains a 19.2 km zonal wavelength while its meridional
// wavelength spans 30% of world height, so resizing latitude bands does not
// resize their east-west structure. The remaining wavelengths retain the
// default world's 1:625 reduction of roughly 2000, 600, and 160 km Earth
// structures; the 2000 km reference lies within the NWS 1000–2500 km synoptic
// range (forecast.weather.gov/glossary.php?word=synoptic+scale).
// Variance, its latitude transfer, anisotropy, coupling, and evolution rates are
// gameplay tuning rather than a scaled atmospheric energy spectrum. Transfers
// sum to zero, and anisotropy is gradient-normalized, preserving calibrated
// total wind energy, which `STORM_SEASONAL_MODULATION` redistributes through
// the year. The 256 m band supplies gust timing and does not contribute to
// resolved pressure. Keep the mirrored WGSL values synchronized.
// Compromise: polar highs and lows are too strong, because wind keeps its
// midlatitude strength there and the transfer hands variance back to the
// climate band, whose broader systems need more pressure for the same wind.
const WIND_BANDS: [WindBand; 4] = [
    WindBand {
        wavelength_m: 0.0,
        variance_fraction: 0.30,
        midlatitude_variance_transfer: -0.15,
        midlatitude_zonal_aspect: 1.25,
        synoptic_coupling: 1.0,
    },
    WindBand {
        wavelength_m: 3_200.0,
        variance_fraction: 0.54,
        midlatitude_variance_transfer: 0.15,
        midlatitude_zonal_aspect: 1.4,
        synoptic_coupling: 1.0,
    },
    WindBand {
        wavelength_m: 960.0,
        variance_fraction: 0.08,
        midlatitude_variance_transfer: 0.0,
        midlatitude_zonal_aspect: 1.0,
        synoptic_coupling: 0.20,
    },
    WindBand {
        wavelength_m: 256.0,
        variance_fraction: 0.02,
        midlatitude_variance_transfer: 0.0,
        midlatitude_zonal_aspect: 1.0,
        synoptic_coupling: 0.0,
    },
];

// A sea answers the wind of the past hours along the water its waves crossed,
// so high seas are wider than the strong winds that raise them: about 1.8 times
// in 30 global fields of NOAA's operational WAVEWATCH III and its winds. The
// sea keeps no history here. It takes a wind of its own at the same clock:
// the zonal belts, the climate band, this share of the 3.2 km band and none of
// the 960 m band, with the climate band raised by the wind energy the other two
// give up, so the sea keeps the wind's climate.
// Compromises: the share is a choice, not a measurement: more of the band
// follows the wind better but changes the sea faster under a sailing boat. The
// climate band stands in for waves that travel out of storms. The sea also
// answers a change of wind at once, where a real one lags behind it.
// `sea_wind_m_s_from_pressure` in
// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
const SEA_SYNOPTIC_WIND_SHARE: f32 = 0.5;
// The energy the climate band holds for each unit of its variance fraction,
// against the shorter bands': 0.75-0.88 by latitude, measured at 90 000 places
// and times in 60 seeds of the default world, whose width fits few of its
// waves.
const CLIMATE_BAND_RELATIVE_ENERGY: f32 = 0.81;

// Pressure systems strengthen in each hemisphere's winter: the resolved bands'
// variance takes the factor 1 − m·Λ·P, Λ the signed `seasonal_latitude_factor`
// and P the land air's seasonal phase, so winter, where Λ·P < 0, is stormier
// and every latitude keeps its annual mean variance and calibrated wind
// climate. Through the seasons a hemisphere's eddy energy follows its mean
// available potential energy (O'Gorman 2010, PNAS 107), which for a
// baroclinic zone of fixed width and static stability scales as the mean
// squared meridional temperature gradient, as the squared Eady growth rate
// 0.31 g |∂T/∂y| / (N T) does (Lindzen and Farrell 1980, J. Atmos. Sci. 37).
// With the 700 hPa climatology T = A + R·P/2 of `AIR_TEMPERATURE_700_HPA_*`,
// that gradient's cos(latitude)-weighted mean square over a hemisphere is
// ⟨A′²⟩ + P⟨A′R′⟩ + P²⟨R′²⟩/4, and m is its half swing between P = ±1 over
// their mean, −⟨A′R′⟩ / (⟨A′²⟩ + ⟨R′²⟩/4), a winter/summer variance ratio
// of 2.2. Compromises: Λ brings the hemisphere's season to every latitude as
// it does the land climate's, where real storm tracks also shift with the
// seasons; static stability stays fixed, where real winters stabilise the air
// over continents and destabilise it over warm water; and system sizes stay
// fixed, where real winter systems also broaden, which raises their pressure
// variance more than their wind: at 40–70° the seasonal swing of wind energy
// runs up to a third above MERRA-2's, while that of pressure variance stays
// within it.
// Keep synchronized with `crates/browser/src/shader/components/environment.wgsl`.
const STORM_SEASONAL_MODULATION: f32 = 0.37;

// Mirror rules 5.1.6/5.5 put the boom 0.66m above the mast heel, whose deck is
// 0.10–0.13m below sheer. https://www.sailing.org/tools/documents/MIR2010CR170910-%5B9295%5D.pdf
pub const DINGHY_BOOM_ABOVE_SHEER_M: f32 = 0.55;
const DINGHY_BOOM_RADIUS_M: f64 = 0.025;
// Stylized to match the bow coil's ~10px strands on the 1565px, 4.05m hull.
pub const DINGHY_STAY_RADIUS_M: f32 = 0.014;

pub fn dinghy_stay_anchors_m(hull_length_m: f64) -> [PhysicsVector; 3] {
    let pixel_m = hull_length_m / 1565.0;
    // The bow eye and mirrored rail bolts on the painted hull.
    [
        PhysicsVector::new(770.5 * pixel_m, 0.0),
        PhysicsVector::new(82.5 * pixel_m, 259.0 * pixel_m),
        PhysicsVector::new(82.5 * pixel_m, -259.0 * pixel_m),
    ]
}

fn dinghy_sail_limit_rad(hull_length_m: f64, mast_position_m: PhysicsVector, luff_m: f64) -> f64 {
    let shroud = dinghy_stay_anchors_m(hull_length_m)[1] - mast_position_m;
    // Shrouds obstruct mainsail travel downwind (Cal Sailing Club Dinghy Manual,
    // §5.7). Treat the round boom and thick drawn stay as a hard contact stop.
    // https://www.cal-sailing.org/images/official_files/Dinghy17.pdf
    let at_boom_m = shroud.length() * luff_m / (luff_m + f64::from(DINGHY_BOOM_ABOVE_SHEER_M));
    libm::atan2(shroud.y, -shroud.x)
        - libm::asin((DINGHY_BOOM_RADIUS_M + f64::from(DINGHY_STAY_RADIUS_M)) / at_boom_m)
}

pub fn dinghy_parameters() -> BoatParameters {
    // The painted hull spans 1565 × 580 pixels. A provisional 4.05 m length
    // preserves its aspect ratio while keeping beam above the shared 1.5 m
    // collision-domain minimum; the picture supplies no absolute scale.
    let length_m = 4.05_f32;
    let boom_length_m = 2.0_f32;
    let sail_luff_m = 4.5_f32;
    // Rounded timber-dinghy proxy, informed by the Mirror class drawing's
    // 280±15 mm blade chord and 510±15 mm below its pivot.
    // Wetted span estimates level loaded trim; the moving 2 kg blade/stock
    // approximates a shaped 0.30×0.65 m, 15 mm timber blank plus fittings.
    // https://www.sailing.org/tools/documents/MIR2010CR170910-%5B9295%5D.pdf, p. 14.
    let rudder_chord_m = 0.30_f32;
    let rudder_submerged_span_m = 0.45_f32;
    // Loaded displacement is estimated at 250 kg, including crew and gear.
    // Timber at 500 kg/m³ gives a 2 kg boom (2 m × 5 cm diameter).
    // Canvas plus seams/ropes is estimated at 3 kg and the slim tiller at
    // 0.5 kg. These are construction estimates, not image measurements.
    // Board-down draft and foil areas remain operating estimates.
    BoatParameters {
        hull: HullParameters {
            shape: simulation::HullShape::Dinghy,
            mass_kg: f64::from(242.5_f32),
            length_m: f64::from(length_m),
            beam_m: f64::from(length_m * 580.0_f32 / 1565.0_f32),
            bow_length_m: f64::from(0.7_f32),
        },
        sail_mass_kg: f64::from(3.0_f32),
        boom_mass_kg: f64::from(2.0_f32),
        boom_length_m: f64::from(boom_length_m),
        mast_position_m: PhysicsVector::new(f64::from(0.4_f32), 0.0),
        max_sail_angle_rad: dinghy_sail_limit_rad(
            f64::from(length_m),
            PhysicsVector::new(f64::from(0.4_f32), 0.0),
            f64::from(sail_luff_m),
        ),
        air_density_kg_m3: f64::from(1.225_f32),
        sail_area_m2: f64::from(boom_length_m * sail_luff_m / 2.0_f32),
        sail_base_drag_coefficient: f64::from(0.02_f32),
        water_density_kg_m3: f64::from(1025.0_f32),
        keel_area_m2: f64::from(0.6_f32),
        keel_position_m: PhysicsVector::ZERO,
        keel_base_drag_coefficient: f64::from(0.02_f32),
        keel_stall_angle_rad: f64::from(15.0_f32.to_radians()),
        keel_stall_lift_coefficient: f64::from(0.8_f32),
        hull_reference_area_m2: f64::from(0.3_f32),
        hull_drag_coefficient: f64::from(0.08_f32),
        hull_lateral_drag_coefficient: f64::from(0.02_f32),
        rudder_mass_kg: f64::from(2.0_f32),
        tiller_mass_kg: f64::from(0.5_f32),
        rudder_draw_length_m: f64::from(rudder_chord_m),
        tiller_length_m: f64::from(0.8_f32),
        rudder_position_m: PhysicsVector::new(f64::from(-length_m / 2.0_f32), 0.0),
        max_rudder_angle_rad: f64::from(30.0_f32.to_radians()),
        rudder_area_m2: f64::from(rudder_chord_m * rudder_submerged_span_m),
        rudder_base_drag_coefficient: f64::from(0.02_f32),
        max_sail_actuator_torque_n_m: f64::from(375.0_f32),
        // Nominal ideal-sailor effort, applied perpendicular to the tiller at its tip.
        max_tiller_hand_force_n: f64::from(75.0_f32),
        sail_bearing_damping_n_m_s_rad: f64::from(20.0_f32),
        rudder_bearing_damping_n_m_s_rad: f64::from(2.0_f32),
        draft_m: f64::from(0.6_f32),
        ground_static_friction_coefficient: f64::from(1.0_f32),
        ground_kinetic_friction_coefficient: f64::from(0.6_f32),
    }
}

/// The environment of a match's boat at `position_m` heading `heading_rad`:
/// its water is as deep as the still water plus the whole sea, swell
/// included, fitted over the boat's hull; it moves with the current and the
/// sea's orbital velocity averaged over the hull's waterplane, plus the drift
/// a hull riding the sea keeps; and the sea's Froude–Krylov load acts on it.
/// Compromises: the still water's depth is the bed's at the hull's reference
/// point alone, where it grounds, whatever the bed does along the hull; and
/// hull, keel and rudder all take the averaged orbital velocity at the
/// surface, leaving out its decay to the foils' depth, a few percent of a
/// moderate sea's and up to about a quarter in light-wind chop, and its
/// variation along the hull, which in a moderate sea reaches about 15% of it
/// at the rudder, so keel and hull damp the turn the yaw moment drives as if
/// the water did not rotate.
pub fn procedural_match_environment(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: PhysicsVector,
    heading_rad: f64,
) -> Environment {
    procedural_boat_environment(
        world_geometry,
        match_seed,
        tick,
        position_m,
        heading_rad,
        dinghy_parameters().hull,
    )
}

pub fn procedural_boat_environment(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: PhysicsVector,
    heading_rad: f64,
    hull: simulation::HullParameters,
) -> Environment {
    procedural_boat_world_environment(
        world_geometry,
        match_seed,
        tick,
        position_m,
        heading_rad,
        hull,
    )
    .1
}

/// The world's environment at a boat, and the environment its hull takes
/// there, as `procedural_boat_environment` gives it.
pub fn procedural_boat_world_environment(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: PhysicsVector,
    heading_rad: f64,
    hull: simulation::HullParameters,
) -> (WorldEnvironment, Environment) {
    let (sample, hull) = world_environment_and_hull_fit(
        world_geometry,
        match_seed,
        tick,
        0.0,
        Vector::new(position_m.x as f32, position_m.y as f32),
        Some(Waterplane::of_hull(hull, heading_rad)),
    );
    let Some(hull) = hull else {
        return (sample, sample.environment);
    };
    let environment = Environment {
        true_water_velocity_m_s: sample.ocean.current_velocity_m_s.as_dvec2()
            + hull.orbital_velocity_m_s
            + hull.drift_velocity_m_s,
        water_depth_m: (sample.environment.water_depth_m + hull.height_m).max(0.0),
        wave_acceleration_m_s2: hull.water_acceleration_m_s2,
        wave_yaw_moment_m2_s2: hull.yaw_moment_m2_s2,
        ..sample.environment
    };
    (sample, environment)
}

pub fn procedural_world_environment(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> WorldEnvironment {
    procedural_world_environment_interpolated(world_geometry, match_seed, tick, 0.0, position_m)
}

pub fn procedural_world_environment_interpolated(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    position_m: Vector,
) -> WorldEnvironment {
    world_environment_and_hull_fit(
        world_geometry,
        match_seed,
        tick,
        tick_fraction,
        position_m,
        None,
    )
    .0
}

/// The world's environment at a point, and with a waterplane the whole sea
/// fitted over it, where there is water.
fn world_environment_and_hull_fit(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    tick_fraction: f32,
    position_m: Vector,
    waterplane: Option<Waterplane>,
) -> (WorldEnvironment, Option<SurfaceFit>) {
    let world_time_seconds = (tick as f64 + f64::from(tick_fraction)) * TICK_SECONDS;
    let celestial = world_celestial_conditions(world_geometry, world_time_seconds, position_m);
    let climate = world_climate_conditions(celestial.geographic_latitude_degrees);
    let scalar_time = scalar_field_time_coordinates_interpolated(tick, tick_fraction);
    let vector_time =
        vector_field_time_coordinates_interpolated(world_geometry, tick, tick_fraction);
    let (primary, pressure) = procedural_atmosphere_primary_with_conditions(
        world_geometry,
        match_seed,
        position_m,
        climate,
        celestial,
        scalar_time,
        vector_time,
    );
    let weather = derive_weather(
        primary,
        weather_climate_conditions(celestial.geographic_latitude_degrees),
        celestial,
    );
    let tidal_sample = procedural_tidal_sample(world_geometry, match_seed, position_m);
    let tide = tidal_sample.conditions;
    let water_height_m = tide_height_m(tide, celestial);
    let terrain = procedural_terrain_surface_causes(world_geometry, match_seed, position_m);
    let terrain_elevation_m = terrain.elevation_m;
    let mut surface_climate = climate_surface(
        climate,
        celestial,
        weather.primary.water_vapor_g_kg,
        weather.primary.surface_air_temperature_anomaly_c,
        weather.rain_intensity,
        terrain_elevation_m,
    );
    let effective_water_temperature_c =
        seasonal_water_temperature_c(climate, celestial) + terrain.water_temperature_anomaly_c();
    let solid_surface_elevation_m = solid_surface_elevation_from_bedrock_m(
        world_geometry,
        match_seed,
        position_m,
        terrain_elevation_m,
        warm_season_air_temperature_c(climate),
        effective_water_temperature_c,
    );
    surface_climate.polar_ice_closure =
        water_ice_cover(terrain_elevation_m, effective_water_temperature_c);
    let true_wind_velocity_m_s = land_sheltered_wind(
        world_geometry,
        match_seed,
        position_m,
        weather.wind_velocity_m_s,
    );
    let sea_wind_velocity_m_s = wind_from_pressure_gradient(
        pressure.sea_gradient_m_s / PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M,
        celestial.geographic_latitude_degrees,
    );
    let water_depth_m = (water_height_m - solid_surface_elevation_m).max(0.0);
    let open_water = open_water(world_geometry, match_seed, position_m);
    let wave_forcing = OceanWaveForcing {
        surface_wind_velocity_m_s: sea_wind_velocity_m_s,
        open_water_m: open_water.wind_sea_open_water_m(libm::atan2(
            f64::from(sea_wind_velocity_m_s.y),
            f64::from(sea_wind_velocity_m_s.x),
        )),
        swell: if water_depth_m > 0.0 {
            let swell =
                background_swell(world_geometry, match_seed, tick, tick_fraction, position_m);
            let share = open_water.swell_share(swell.direction_rad);
            Swell {
                significant_height_m: swell.significant_height_m * f64::sqrt(share),
                ..swell
            }
        } else {
            Swell::NONE
        },
        water_depth_m,
    };
    let (ocean, hull, sea) = procedural_ocean_state(OceanQuery {
        world_geometry,
        match_seed,
        world_tick: tick,
        world_tick_fraction: tick_fraction,
        current_time_coordinate: vector_time.ocean_current,
        position_m,
        celestial,
        weather,
        pressure_potential_m2_s: pressure.potential_m2_s,
        tidal_sample,
        wave_forcing,
        waterplane,
    });
    let environment = Environment {
        true_wind_velocity_m_s: PhysicsVector::new(
            f64::from(true_wind_velocity_m_s.x),
            f64::from(true_wind_velocity_m_s.y),
        ),
        true_water_velocity_m_s: {
            let velocity = ocean.current_velocity_m_s + ocean.wave_orbital_velocity_m_s;
            PhysicsVector::new(f64::from(velocity.x), f64::from(velocity.y))
        },
        water_depth_m: f64::from(water_depth_m),
        ..Environment::default()
    };

    (
        WorldEnvironment {
            celestial,
            climate,
            weather,
            tide,
            surface_climate,
            water_height_m,
            wave_forcing,
            sea,
            ocean,
            environment,
        },
        hull,
    )
}

fn procedural_ocean_state(query: OceanQuery) -> (OceanState, Option<SurfaceFit>, SeaComponents) {
    if query.wave_forcing.water_depth_m == 0.0 {
        let still = OceanState {
            current_velocity_m_s: Vector::ZERO,
            wave_orbital_velocity_m_s: Vector::ZERO,
            significant_wave_height_m: 0.0,
            surface_displacement_m: 0.0,
            surface_slope: Vector::ZERO,
            rogue_crest_excess_m: 0.0,
        };
        return (still, None, SeaComponents::NONE);
    }

    let current_velocity_m_s = procedural_current_velocity_m_s(query);
    let (mut waves, hull, sea) = procedural_wave_state(query);
    waves.current_velocity_m_s = current_velocity_m_s;
    (waves, hull, sea)
}

/// Slow gyres and the weather's drift in the open sea, and the tide's stream,
/// which gathers over the shelf, runs round the land and dies in the shallows.
/// Compromise: one tide sweeps round the world, so its stream runs east and
/// west until land turns it, where real tides turn about points in each basin.
/// `ocean_current_m_s` in
/// `crates/browser/src/shader/components/water-materials.wgsl` mirrors it.
fn procedural_current_velocity_m_s(query: OceanQuery) -> Vector {
    let latitude_rad = f64::from(query.celestial.geographic_latitude_degrees).to_radians();
    let latitude_gradient_rad_per_m = f64::from(field_latitude_gradient_degrees_per_m(
        query.world_geometry,
        query.position_m.y,
    ))
    .to_radians();
    let (sine, cosine) = (libm::sin(latitude_rad), libm::cos(latitude_rad));
    let polar_capacity = cosine * cosine;
    // The gyres turn with the hemisphere, weaken toward the equator with the
    // Coriolis force, where only the envelope's slope drives them along it, and
    // fade toward the poles, where powers of cos² stand in for the narrowing
    // basins.
    let gyre_envelope = sine * polar_capacity * polar_capacity;
    let gyre_envelope_gradient_y_per_m = cosine
        * polar_capacity
        * (polar_capacity - 4.0 * sine * sine)
        * latitude_gradient_rad_per_m;
    let gyre = spatiotemporal_fractal_noise_sample(
        query.world_geometry,
        query.match_seed,
        OCEAN_CURRENT_NOISE_FIELD,
        query.position_m,
        OCEAN_CURRENT_WAVELENGTH_M,
        query.current_time_coordinate,
        OCEAN_CURRENT_OCTAVE_COUNT,
        0.5,
    );
    let streamfunction_m2_s = OCEAN_CURRENT_STREAMFUNCTION_SCALE_M2_S * gyre.value
        + OCEAN_CURRENT_PRESSURE_COUPLING * query.pressure_potential_m2_s;
    let streamfunction_gradient_m_s = OCEAN_CURRENT_STREAMFUNCTION_SCALE_M2_S as f32
        * Vector::new(gyre.gradient_x_per_m as f32, gyre.gradient_y_per_m as f32)
        + (OCEAN_CURRENT_PRESSURE_COUPLING as f32 * PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M)
            * query.weather.primary.pressure_potential_gradient_hpa_per_m;
    let gyre_gradient_m_s = gyre_envelope as f32 * streamfunction_gradient_m_s
        + Vector::new(
            0.0,
            (streamfunction_m2_s * gyre_envelope_gradient_y_per_m) as f32,
        );
    let water_depth_m = query.wave_forcing.water_depth_m;
    let shelf_gain = libm::powf(
        1.0 + TIDAL_SHELF_DEPTH_M / (water_depth_m + TIDAL_LEAST_GAIN_DEPTH_M),
        0.75,
    );
    let tidal_stream_m_s = -(OCEAN_TIDAL_POTENTIAL_SCALE_M2_S * polar_capacity) as f32
        * shelf_gain
        * tide_height_gradient_per_m(query.world_geometry, query.celestial, query.tidal_sample);
    let stream_m_s = stream_round_land(
        query.world_geometry,
        query.match_seed,
        query.position_m,
        Vector::new(-gyre_gradient_m_s.y, gyre_gradient_m_s.x) + tidal_stream_m_s,
    );
    // The speed at which quadratic bed drag, C|u|u over the depth, and the
    // tide's acceleration, ω|u|, take up what drives the stream, ω times its
    // speed without drag.
    let drag_speed_m_s = TIDAL_FREQUENCY_RAD_S * water_depth_m / (2.0 * SEABED_DRAG_COEFFICIENT);
    stream_m_s * 2.0 / (1.0 + f32::sqrt(1.0 + 2.0 * stream_m_s.length() / drag_speed_m_s))
}

/// `stream_m_s` as the land around `position_m` bends and blocks it.
///
/// Close to land it runs as potential flow past a round island: at a distance d
/// from a shore of radius R, the part along the shore gains the share
/// (1 + d/R)⁻² and the part across it loses as much, so it runs twice as fast
/// off points and never into a beach. Land up or down the stream blocks it, so
/// bays, lagoons and an island's two ends along the stream lie slack.
/// Compromise: water is not conserved. A strait runs fast for being shallow,
/// not narrow, one that bends within the distance the stream looks ahead lies
/// slack, no back-eddies turn behind points, and a bay wider than that distance
/// keeps some stream.
fn stream_round_land(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    stream_m_s: Vector,
) -> Vector {
    // How far the land density passes the shoreline's, without its finest
    // island octaves, which gives a smooth shore. Its distance follows from
    // depth over slope.
    let height = |position_m| {
        let (elevation_m, elevation_scale) =
            broad_landform(world_geometry, match_seed, position_m, true);
        (elevation_m / (18.0 * elevation_scale)) as f32
    };
    let (height_here, rise_per_m) = smooth_land_slope(world_geometry, match_seed, position_m);
    let slope_per_m = rise_per_m.length().max(1.0e-9);
    let onshore = rise_per_m / slope_per_m;
    let shore_distance_m = (-height_here).max(0.0) / slope_per_m;
    let share = (1.0 + shore_distance_m / STREAM_ISLAND_RADIUS_M).powi(-2);
    let mirrored_m_s = stream_m_s - 2.0 * stream_m_s.dot(onshore) * onshore;
    let bent_m_s = stream_m_s + share * mirrored_m_s;

    let step_m = STREAM_ISLAND_RADIUS_M * bent_m_s.normalize_or_zero();
    let open_share = |step_m: Vector| {
        let blocked = |steps: f32| {
            smoothstep_range(
                -STREAM_BLOCKING_LAND_DENSITY,
                STREAM_BLOCKING_LAND_DENSITY,
                f64::from(height(position_m + steps * step_m)),
            ) as f32
        };
        1.0 - 0.5 * (blocked(1.0) + blocked(2.0))
    };
    bent_m_s * open_share(step_m) * open_share(-step_m)
}

/// The height of `stream_round_land` and its rise per metre. The noises' own
/// slopes carry them over the step, so they are drawn once and only the valley
/// formula runs again.
fn smooth_land_slope(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> (f32, Vector) {
    let noise = |noise_field, wavelength_m, persistence, circle_octave_count| {
        terrain_fractal_noise_sample(
            world_geometry,
            match_seed,
            noise_field,
            f64::from(position_m.x),
            f64::from(position_m.y),
            wavelength_m,
            3,
            persistence,
            circle_octave_count,
        )
    };
    let cluster = noise(
        TERRAIN_CLUSTER_NOISE_FIELD,
        8192.0,
        0.5,
        TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
    );
    let island = noise(
        TERRAIN_ISLAND_NOISE_FIELD,
        1536.0,
        f64::from(TERRAIN_ISLAND_PERSISTENCE),
        TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT,
    );
    let ruggedness = noise(
        TERRAIN_RUGGEDNESS_NOISE_FIELD,
        2048.0,
        0.5,
        TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT,
    );
    let height = |step_m: Vector| {
        let carried = |noise: &ScalarNoiseSample| {
            noise.value
                + f64::from(step_m.x) * noise.gradient_x_per_m
                + f64::from(step_m.y) * noise.gradient_y_per_m
        };
        let (unscaled_elevation_m, elevation_scale) =
            uncut_landform(carried(&cluster), carried(&island));
        drowned_valley_elevation_m(
            world_geometry,
            match_seed,
            position_m + step_m,
            unscaled_elevation_m,
            elevation_scale,
            || carried(&ruggedness),
            || 0.0,
        ) / (18.0 * elevation_scale)
    };
    let height_here = height(Vector::ZERO);
    let rise_per_m = Vector::new(
        (height(Vector::X) - height_here) as f32,
        (height(Vector::Y) - height_here) as f32,
    );
    (height_here as f32, rise_per_m)
}

#[allow(clippy::too_many_arguments)]
fn spatiotemporal_fractal_noise_sample(
    world_geometry: WorldGeometry,
    match_seed: u64,
    noise_field: u32,
    position_m: Vector,
    mut wavelength_m: f32,
    time_coordinate: f64,
    octave_count: usize,
    persistence: f32,
) -> ScalarNoiseSample {
    let mut time = NoiseTime::new(time_coordinate);
    let mut value = 0.0;
    let mut gradient = Vector::ZERO;
    let mut amplitude = 1.0;
    let mut amplitude_sum = 0.0;
    for octave in 0..octave_count {
        let octave_sample = spatiotemporal_simplex_noise_4d(
            world_geometry,
            noise_key(match_seed, noise_field, octave),
            position_m,
            wavelength_m,
            time,
        );
        value += amplitude * octave_sample.0;
        gradient += amplitude * octave_sample.1;
        amplitude_sum += amplitude;
        amplitude *= persistence;
        wavelength_m *= 0.5;
        time = time.scaled(2);
    }
    ScalarNoiseSample {
        value: f64::from(value / amplitude_sum),
        gradient_x_per_m: f64::from(gradient.x / amplitude_sum),
        gradient_y_per_m: f64::from(gradient.y / amplitude_sum),
    }
}

fn tide_height_gradient_per_m(
    world_geometry: WorldGeometry,
    celestial: CelestialConditions,
    tidal_sample: TidalSample,
) -> Vector {
    let (lunar_angle, solar_angle) = tide_angles(tidal_sample.conditions, celestial);
    let tide_sum = libm::cos(lunar_angle) + 0.46 * libm::cos(solar_angle);
    let local_hour_gradient = Vector::new(
        (std::f64::consts::TAU / f64::from(world_geometry.width_m() as f32)) as f32,
        0.0,
    );
    let angle_gradient =
        local_hour_gradient + std::f32::consts::TAU * tidal_sample.phase_gradient_per_m;
    let tide_sum_gradient =
        (-2.0 * libm::sin(lunar_angle) - 0.92 * libm::sin(solar_angle)) as f32 * angle_gradient;
    (0.5 / 1.46)
        * (tide_sum as f32 * tidal_sample.range_gradient_per_m
            + tidal_sample.conditions.reference_range_m * tide_sum_gradient)
}

pub fn procedural_weather(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> ProceduralWeather {
    let celestial =
        world_celestial_conditions(world_geometry, tick as f64 * TICK_SECONDS, position_m);
    let climate = weather_climate_conditions(celestial.geographic_latitude_degrees);
    let scalar_time = scalar_field_time_coordinates(tick);
    let vector_time = vector_field_time_coordinates(world_geometry, tick);
    derive_weather(
        procedural_atmosphere_primary_with_conditions(
            world_geometry,
            match_seed,
            position_m,
            climate,
            celestial,
            scalar_time,
            vector_time,
        )
        .0,
        climate,
        celestial,
    )
}

pub fn procedural_atmosphere_primary(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> AtmospherePrimary {
    let celestial =
        world_celestial_conditions(world_geometry, tick as f64 * TICK_SECONDS, position_m);
    let scalar_time = scalar_field_time_coordinates(tick);
    let vector_time = vector_field_time_coordinates(world_geometry, tick);
    procedural_atmosphere_primary_with_conditions(
        world_geometry,
        match_seed,
        position_m,
        world_climate_conditions(celestial.geographic_latitude_degrees),
        celestial,
        scalar_time,
        vector_time,
    )
    .0
}

// Calibrated from 2011–2020 NASA POWER/MERRA-2 hourly RH2M and T2M at eight
// open-ocean points per 10° absolute-latitude band: the observed ratio of each
// day's mean water vapour to saturation, by this model's saturation curve, at
// the day's mean temperature, whose mean and standard deviation by knot
// `open_water_surface_humidity_has_the_observed_mean_and_spread` in
// `crates/game/tests/tuning.rs` lists; the knots at 0°, 10°, …, 90° average
// the two bands that meet at a knot. The weather's surface air over open
// water takes that distribution: these tables, the ratio of total water to
// saturation at the air above the surface layer, bring its relative humidity
// within 0.001 of the observed mean and spread at 0° to 70° over 128 worlds of
// 8000 places and times each, sampled over open water within 2.5° of each
// knot. The knots at 80° and 90° lie under sea ice and keep the observed
// values. Hourly ratios would add the day's temperature swing to the spread,
// which the model's own daily cycle adds again. The seeded moisture noise has
// a standard deviation of 0.191, within 0.006 in every 10° band, over the
// world population of
// `procedural_weather_population_rains_and_clouds_as_often_as_observed_oceans`
// in `crates/game/tests/tuning.rs`.
//
// The spread is surface air's, the air that `low_cloud` lifts: the ascent
// supplies the variability that air gains on its way to the cloud level, so a
// spread observed at the cloud level would count it twice.
// Compromise: islands take the ocean's ratio, standing in for the humidity of
// air over land.
// Keep these synchronized with
// `crates/browser/src/shader/components/environment.wgsl`.
const WATER_VAPOR_SATURATION_RATIO_MEAN: [f32; 10] = [
    0.832, 0.825, 0.809, 0.818, 0.853, 0.870, 0.906, 0.925, 0.936, 0.955,
];
const WATER_VAPOR_SATURATION_RATIO_DEVIATION: [f32; 10] = [
    0.034, 0.039, 0.049, 0.064, 0.066, 0.057, 0.047, 0.057, 0.057, 0.041,
];
const WATER_VAPOR_NOISE_DEVIATION: f32 = 0.191;

/// The primary atmosphere, and the pressure whose potential also drives the
/// ocean currents and whose sea gradient raises the waves.
fn procedural_atmosphere_primary_with_conditions(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    climate: ClimateConditions,
    celestial: CelestialConditions,
    scalar_time: ScalarFieldTimeCoordinates,
    vector_time: VectorFieldTimeCoordinates,
) -> (AtmospherePrimary, PressureSample) {
    let pressure = procedural_pressure_sample_at_time(
        world_geometry,
        match_seed,
        vector_time,
        position_m,
        WIND_BANDS.len(),
        seasonal_temperature_phase_factor(celestial),
    );
    let wind_gradient = resolved_surface_wind_gradient(
        world_geometry,
        position_m,
        pressure.gradient_m_s,
        pressure.hessian_per_s,
    );
    let climate_wind_gradient = resolved_surface_wind_gradient(
        world_geometry,
        position_m,
        pressure.climate_gradient_m_s,
        pressure.climate_hessian_per_s,
    );
    let surface_temperature = sample_surface_air_temperature_anomaly_c(
        world_geometry,
        match_seed,
        scalar_time.air_temperature,
        position_m,
        celestial,
    );
    let surface_air_temperature_anomaly_c = surface_temperature.value;
    let climate_500_hpa_temperature_c = current_500_hpa_air_temperature_c(climate, celestial);
    let upper_air_noise = procedural_weather_noise(
        world_geometry,
        match_seed,
        position_m,
        AIR_TEMPERATURE_500_HPA_NOISE,
        scalar_time.upper_air_temperature,
    );
    let air_temperature_500_hpa_c = climate_500_hpa_temperature_c
        + SURFACE_AIR_MASS_COUPLING_500_HPA * surface_air_temperature_anomaly_c
        + INDEPENDENT_AIR_TEMPERATURE_500_HPA_RANGE_C * upper_air_noise as f32;
    let climate_air_temperature_c = marine_air_climate_c(climate, celestial);
    let water_vapor_noise = procedural_weather_noise(
        world_geometry,
        match_seed,
        position_m,
        WATER_VAPOR_NOISE,
        scalar_time.water_vapor,
    );
    // Air masses carry their total water with their temperature, so it scales
    // with saturation at the temperature of the air mass above the surface
    // layer, without its daily cycle.
    let latitude_degrees = celestial.geographic_latitude_degrees;
    let water_vapor_saturation_ratio =
        latitude_curve_value(WATER_VAPOR_SATURATION_RATIO_MEAN, latitude_degrees)
            + latitude_curve_value(WATER_VAPOR_SATURATION_RATIO_DEVIATION, latitude_degrees)
                / WATER_VAPOR_NOISE_DEVIATION
                * water_vapor_noise as f32;
    let (_, layer_top_anomaly_c) =
        surface_air_anomalies_c(climate, celestial, surface_air_temperature_anomaly_c);
    let water_vapor_g_kg = water_vapor_saturation_ratio
        * water_vapor_saturation_capacity_g_kg(
            climate_air_temperature_c + layer_top_anomaly_c,
            SEA_LEVEL_PRESSURE_HPA,
        );

    let pressure_hpa_per_potential = pressure_hpa_per_potential_m2_s(latitude_degrees);
    let primary = AtmospherePrimary {
        pressure_hpa: 1013.25 + pressure.potential_m2_s as f32 * pressure_hpa_per_potential,
        pressure_potential_gradient_hpa_per_m: pressure.gradient_m_s
            / PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M,
        synoptic_pressure_potential_gradient_hpa_per_m: pressure.synoptic_gradient_m_s
            / PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M,
        surface_gust_signal: pressure.surface_gust_signal,
        surface_air_temperature_anomaly_c,
        air_temperature_500_hpa_c,
        local_temperature_gradient_c_per_m: surface_temperature.gradient_per_m,
        water_vapor_g_kg,
        surface_wind_convergence_per_s: wind_gradient.convergence_per_s,
        surface_wind_strain_per_s: wind_gradient.strain_per_s,
        climate_air_temperature_gradient_c_per_m: climate_air_temperature_gradient_c_per_m(
            world_geometry,
            climate,
            celestial,
            position_m,
        ),
        climate_band: ClimatePressureBand {
            pressure_potential_gradient_hpa_per_m: pressure.climate_gradient_m_s
                / PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M,
            surface_wind_convergence_per_s: climate_wind_gradient.convergence_per_s,
            surface_wind_strain_per_s: climate_wind_gradient.strain_per_s,
        },
    };
    (primary, pressure)
}

/// The meridional gradient of `marine_air_climate_c` at `position_m`, whose
/// climate and celestial conditions are `climate` and `celestial`.
/// `climate_air_temperature_gradient_at` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
fn climate_air_temperature_gradient_c_per_m(
    world_geometry: WorldGeometry,
    climate: ClimateConditions,
    celestial: CelestialConditions,
    position_m: Vector,
) -> Vector {
    let latitude_degrees = field_latitude_degrees(world_geometry, position_m.y);
    let hemisphere = if latitude_degrees < 0.0 { -1.0 } else { 1.0 };
    let (_, annual_mean_slope_c) = climate_latitude_curve(CLIMATE_ANNUAL_MEAN_C, latitude_degrees);
    let (seasonal_range_c, seasonal_range_slope_c) =
        climate_latitude_curve(CLIMATE_SEASONAL_RANGE_C, latitude_degrees);
    // The slope of `seasonal_latitude_factor`, the same in both hemispheres.
    let seasonal_fraction = (latitude_degrees.abs() / 45.0).min(1.0);
    let seasonal_factor_slope = 6.0 * seasonal_fraction * (1.0 - seasonal_fraction) / 45.0;
    let land_gradient_c_per_degree = hemisphere * annual_mean_slope_c
        + 0.5
            * seasonal_temperature_phase_factor(celestial)
            * (seasonal_range_slope_c * seasonal_latitude_factor(latitude_degrees).abs()
                + seasonal_range_c * seasonal_factor_slope);
    let (_, water_mean_slope_c) = climate_latitude_curve(WATER_ANNUAL_MEAN_C, latitude_degrees);
    let (_, water_range_slope_c) = climate_latitude_curve(WATER_SEASONAL_RANGE_C, latitude_degrees);
    let water_gradient_c_per_degree = hemisphere * water_mean_slope_c
        + 0.5 * water_range_slope_c * seasonal_water_phase_factor(celestial);
    let land_c = seasonal_air_temperature_c(climate, celestial);
    let water_c = seasonal_water_temperature_c(climate, celestial);
    let (surface_water_c, surface_water_gradient_c_per_degree) =
        if water_c > SEAWATER_FREEZING_POINT_C {
            (water_c, water_gradient_c_per_degree)
        } else {
            (SEAWATER_FREEZING_POINT_C, 0.0)
        };
    // The open-water share, smoothstep(−2, 0, water), and its slope.
    let open_fraction = ((water_c + 2.0) / 2.0).clamp(0.0, 1.0);
    let open_share = 1.0 - water_freezing_potential(water_c);
    let open_share_gradient_per_degree =
        3.0 * open_fraction * (1.0 - open_fraction) * water_gradient_c_per_degree;
    let (air_sea_difference_c, air_sea_difference_slope_c) = air_sea_difference_c(celestial);
    let gradient_c_per_degree = land_gradient_c_per_degree
        + open_share_gradient_per_degree * (surface_water_c - air_sea_difference_c - land_c)
        + open_share
            * (surface_water_gradient_c_per_degree
                - hemisphere * air_sea_difference_slope_c
                - land_gradient_c_per_degree);
    Vector::new(
        0.0,
        gradient_c_per_degree * field_latitude_gradient_degrees_per_m(world_geometry, position_m.y),
    )
}

// The last pressure band supplies only gust timing.
const RESOLVED_PRESSURE_BAND_COUNT: usize = WIND_BANDS.len() - 1;
// The rate at which the converging pattern dissolves: its noise time advances
// one unit at this rate. Compromise: the finest resolved band's, which
// dominates the convergence.
const RESOLVED_PRESSURE_EVOLUTION_PER_S: f32 =
    PRESSURE_EVOLUTION_SPEED_M_S / WIND_BANDS[RESOLVED_PRESSURE_BAND_COUNT - 1].wavelength_m;

struct WindGradient {
    convergence_per_s: f32,
    strain_per_s: f32,
}

/// The resolved surface wind's velocity gradient at `position_m` from the
/// resolved pressure potential's gradient and Hessian there.
/// `resolved_surface_wind_gradient_at` in
/// `crates/browser/src/shader/components/environment.wgsl` mirrors it.
fn resolved_surface_wind_gradient(
    world_geometry: WorldGeometry,
    position_m: Vector,
    gradient_m_s: Vector,
    hessian_per_s: [f32; 3],
) -> WindGradient {
    let latitude_rad = field_latitude_degrees(world_geometry, position_m.y).to_radians();
    let latitude_gradient_rad_per_m =
        field_latitude_gradient_degrees_per_m(world_geometry, position_m.y).to_radians();
    let (cosine, sine, turning_gradient_per_rad) = cross_isobar_turning(latitude_rad);
    let turn = |vector: Vector| {
        Vector::new(
            -cosine * vector.x - sine * vector.y,
            sine * vector.x - cosine * vector.y,
        )
    };
    let [xx, xy, yy] = hessian_per_s;
    let wind_m_s = turn(gradient_m_s);
    let along_x = turn(Vector::new(xx, xy));
    // As latitude rises, the turning grows and swings the wind to its right.
    let along_y = turn(Vector::new(xy, yy))
        + turning_gradient_per_rad
            * latitude_gradient_rad_per_m
            * Vector::new(wind_m_s.y, -wind_m_s.x);
    WindGradient {
        convergence_per_s: -(along_x.x + along_y.y),
        strain_per_s: libm::hypotf(along_x.x - along_y.y, along_y.x + along_x.y),
    }
}

pub fn derive_weather(
    primary: AtmospherePrimary,
    climate: ClimateConditions,
    conditions: CelestialConditions,
) -> ProceduralWeather {
    let surface_air_temperature_c = marine_air_climate_c(climate, conditions)
        + 0.5 * climate.diurnal_temperature_range_c * diurnal_temperature_factor(conditions)
        + surface_air_anomalies_c(
            climate,
            conditions,
            primary.surface_air_temperature_anomaly_c,
        )
        .0;
    let resolved_surface_wind_m_s = wind_from_pressure_gradient(
        primary.pressure_potential_gradient_hpa_per_m,
        conditions.geographic_latitude_degrees,
    );
    let upper_pressure_wind_m_s = UPPER_WIND_SCALE
        * wind_from_pressure_gradient(
            primary.synoptic_pressure_potential_gradient_hpa_per_m,
            conditions.geographic_latitude_degrees,
        );
    let thermal_wind_m_s = THERMAL_WIND_SCALE_M2_S_C
        * Vector::new(
            -primary.local_temperature_gradient_c_per_m.y,
            primary.local_temperature_gradient_c_per_m.x,
        );
    let upper_wind_velocity_m_s = upper_pressure_wind_m_s + thermal_wind_m_s;
    let saturation_capacity_g_kg =
        water_vapor_saturation_capacity_g_kg(surface_air_temperature_c, SEA_LEVEL_PRESSURE_HPA);
    let relative_humidity = primary.water_vapor_g_kg / saturation_capacity_g_kg;
    // Lapse rates of 5.1–8.7 K/km to 500 hPa, between moist and dry adiabatic,
    // stand in for a parcel buoyancy index.
    let instability = smoothstep_range(
        28.0,
        48.0,
        f64::from(surface_air_temperature_c - primary.air_temperature_500_hpa_c),
    ) as f32;
    // Low pressure, pressure gradient, and fronts stand in for the deep ascent
    // of stratiform decks. The rendered stratiform index reads it; the
    // authoritative weather only reports it.
    let pressure_lift = smoothstep_range(1012.0, 990.0, f64::from(primary.pressure_hpa)) as f32;
    let gradient_lift = smoothstep_range(
        0.0002,
        0.0015,
        f64::from(primary.pressure_potential_gradient_hpa_per_m.length()),
    ) as f32;
    let frontal_lift = smoothstep_range(
        0.00005,
        0.0005,
        f64::from(primary.local_temperature_gradient_c_per_m.length()),
    ) as f32;
    let lift = (0.25 * pressure_lift + 0.55 * gradient_lift + 0.20 * frontal_lift).clamp(0.0, 1.0);
    // By mass continuity, wind converging uniformly through the boundary layer
    // lifts its top at w = −h∇·u. Air advancing across the isotherms also
    // glides up or down isentropic surfaces sloping by the horizontal
    // temperature gradient over the static stability Γd − Γ, at
    // w = −u·∇T / (Γd − Γ); Γ is the lapse rate to 500 hPa, whose height the
    // hypsometric equation gives from the column's mean temperature. Together
    // they stretch the layer at S = −∇·u + w/h for glide w. The air stays until
    // that stretching or the strain E carries it out of the zone, or the
    // pattern dissolves at its evolution rate ν; rotation keeps it circulating
    // there, so cyclone centres lift most, as Ekman pumping lifts them.
    // Compromise: it rises for 1/√(S² + E² + ν²), one e-folding of what removes
    // it, an O(1) residence time under which pure, lasting stretching lifts it
    // by the layer's depth. Compromise: surface air exchanges heat with the sea
    // and so does not conserve θ; its glide stands in for that of the air above
    // it in the layer. Compromise: the climatological meridional gradient
    // dominates the weather's, so poleward flow rises and equatorward flow
    // sinks by about as much. Where the lapse rate exceeds the dry adiabat, any
    // glide carries the air through the layer.
    let column_temperature_k =
        0.5 * (surface_air_temperature_c + primary.air_temperature_500_hpa_c) + 273.15;
    let height_500_hpa_m = DRY_AIR_SCALE_HEIGHT_M_PER_K
        * column_temperature_k
        * libm::logf(primary.pressure_hpa / 500.0);
    let static_stability_c_per_m = DRY_ADIABATIC_LAPSE_RATE_C_PER_M
        - (surface_air_temperature_c - primary.air_temperature_500_hpa_c) / height_500_hpa_m;
    let temperature_gradient_c_per_m = primary.local_temperature_gradient_c_per_m
        + primary.climate_air_temperature_gradient_c_per_m;
    let condensation_level_m =
        lifting_condensation_level_m(surface_air_temperature_c, relative_humidity);
    // Surface air's ascent through the boundary layer, its reach toward the
    // condensation level, and its lift with the moist glide above, under a
    // wind of that convergence and strain magnitude.
    let lift_surface_air = |wind_m_s: Vector, convergence_per_s: f32, strain_per_s: f32| {
        let warm_advection_c_per_s = -wind_m_s.dot(temperature_gradient_c_per_m);
        let removal_per_s = |stretching_per_s: f32| {
            f32::sqrt(
                stretching_per_s * stretching_per_s
                    + strain_per_s * strain_per_s
                    + RESOLVED_PRESSURE_EVOLUTION_PER_S * RESOLVED_PRESSURE_EVOLUTION_PER_S,
            )
        };
        let ascent_m = if static_stability_c_per_m > 0.0 {
            let stretching_per_s = convergence_per_s
                + warm_advection_c_per_s / (static_stability_c_per_m * BOUNDARY_LAYER_DEPTH_M);
            BOUNDARY_LAYER_DEPTH_M * stretching_per_s / removal_per_s(stretching_per_s)
        } else if warm_advection_c_per_s != 0.0 {
            BOUNDARY_LAYER_DEPTH_M * warm_advection_c_per_s.signum()
        } else {
            BOUNDARY_LAYER_DEPTH_M * convergence_per_s / removal_per_s(convergence_per_s)
        };
        // Moist convection needs surface air lifted to its condensation level.
        // Compromise: partial lift gives partial activity, standing in for the
        // share of thermals that reach the level.
        let condensation_level_reach = if ascent_m <= 0.0 {
            0.0
        } else if ascent_m >= condensation_level_m {
            1.0
        } else {
            ascent_m / condensation_level_m
        };
        // Air lifted to its condensation level glides on along the moist
        // isentropes above it, which slope by the horizontal temperature gradient
        // over the moist static stability σm = Γm − Γ; Γm is the saturated
        // adiabat's lapse rate halfway between the condensation level and 500 hPa.
        // Slantwise ascent adjusts saturated air to moist neutrality, so σm stays
        // at or above zero. Compromise: the air rises at
        // w = −u·∇T / √(σm² + |∇T|²), no faster than the wind crosses the
        // isotherms, where −u·∇T / σm would grow without bound toward neutrality.
        // It glides for one e-folding of the convergence, strain and pattern
        // evolution that carry it out of the zone or dissolve it, saturating
        // smoothly toward 500 hPa. Sinking air leaves saturation, so only rising
        // air glides on. Compromise: conditionally unstable air, where σm is zero,
        // glides rather than overturning upright. Compromise: partial lift toward
        // the condensation level carries that share of the air on. Compromise: Γm
        // takes saturation and latent heat over water at every temperature.
        let lifted_m = if condensation_level_reach > 0.0 && warm_advection_c_per_s > 0.0 {
            let condensation_temperature_c =
                surface_air_temperature_c - DRY_ADIABATIC_LAPSE_RATE_C_PER_M * condensation_level_m;
            let layer_temperature_c =
                0.5 * (condensation_temperature_c + primary.air_temperature_500_hpa_c);
            let layer_pressure_hpa = 0.5
                * (pressure_at_height_hpa(
                    condensation_level_m,
                    0.5 * (surface_air_temperature_c + condensation_temperature_c),
                ) + 500.0);
            let moist_stability_c_per_m =
                (saturated_adiabatic_lapse_rate_c_per_m(layer_temperature_c, layer_pressure_hpa)
                    - DRY_ADIABATIC_LAPSE_RATE_C_PER_M
                    + static_stability_c_per_m)
                    .max(0.0);
            let glide_m = warm_advection_c_per_s
                / libm::hypotf(
                    moist_stability_c_per_m,
                    temperature_gradient_c_per_m.length(),
                )
                / removal_per_s(convergence_per_s);
            let headroom_m = height_500_hpa_m - ascent_m;
            ascent_m
                + condensation_level_reach * headroom_m * glide_m
                    / libm::hypotf(headroom_m, glide_m)
        } else {
            ascent_m
        };
        (ascent_m, condensation_level_reach, lifted_m)
    };
    let (ascent_m, condensation_level_reach, lifted_m) = lift_surface_air(
        resolved_surface_wind_m_s,
        primary.surface_wind_convergence_per_s,
        primary.surface_wind_strain_per_s,
    );
    // ECMWF diagnoses peak 10 m gust speed from a surface-stress/stability term
    // plus 0.6 of positive low-level speed shear when deep convection is active.
    // This model lacks friction velocity, boundary-layer stability, 850/950 hPa
    // winds, and a convection scheme, so sustained wind, column instability,
    // and the ascent's reach toward the condensation level are their
    // deterministic local proxies.
    let mechanical_stability_factor = 1.0 + 0.35 * instability;
    let mechanical_gust_speed_m_s = SURFACE_GUST_DRAG_INCREMENT
        * mechanical_stability_factor
        * resolved_surface_wind_m_s.length();
    let convective_activity = instability * condensation_level_reach;
    let convective_gust_speed_m_s = CONVECTIVE_GUST_SHEAR_FRACTION
        * convective_activity
        * (upper_wind_velocity_m_s.length() - resolved_surface_wind_m_s.length()).max(0.0);
    let mechanical_gust_velocity_m_s = if resolved_surface_wind_m_s == Vector::ZERO {
        Vector::ZERO
    } else {
        mechanical_gust_speed_m_s * resolved_surface_wind_m_s.normalize()
    };
    let convective_gust_velocity_m_s = if upper_wind_velocity_m_s == Vector::ZERO {
        Vector::ZERO
    } else {
        convective_gust_speed_m_s * upper_wind_velocity_m_s.normalize()
    };
    let surface_gust_velocity_m_s =
        primary.surface_gust_signal * (mechanical_gust_velocity_m_s + convective_gust_velocity_m_s);
    let wind_velocity_m_s = resolved_surface_wind_m_s + surface_gust_velocity_m_s;
    // The regional deck is the cloud of the surface air that the climate
    // pressure band and the zonal belts lift. They are broader than the sky
    // that a receiver sees beneath the deck, while the finer bands' lift
    // changes within minutes and a few hundred metres. Compromise: rain from
    // the finer bands' lift can fall beneath a clear canopy, where it dims the
    // Sun and Moon alone (`shower_transmittance` in
    // `crates/browser/src/shader/components/clouds.wgsl`). Compromise: the
    // resolved ascent stays in the lower troposphere, short of the deep ascent
    // that builds real decks, so the deck is the lifted air's cloud wherever it
    // forms, drawn at the canopy's height. Compromise: the climate band's
    // pattern dissolves at the finest resolved band's evolution rate.
    // `climate_deck` in `crates/browser/src/shader/components/environment.wgsl`
    // mirrors this deck.
    let climate_band = primary.climate_band;
    let (_, _, deck_lifted_m) = lift_surface_air(
        wind_from_pressure_gradient(
            climate_band.pressure_potential_gradient_hpa_per_m,
            conditions.geographic_latitude_degrees,
        ),
        climate_band.surface_wind_convergence_per_s,
        climate_band.surface_wind_strain_per_s,
    );
    let deck_cover = low_cloud(
        primary.water_vapor_g_kg,
        surface_air_temperature_c,
        deck_lifted_m.max(0.0),
    )
    .cover;
    // Sinking air above the boundary layer warms the free troposphere, not the
    // surface air, which cannot sink below the ground. Compromise: the
    // climatological gradient's glide lifts poleward flow and lowers
    // equatorward flow by about as much, so this clamp turns it into net lift.
    let low_cloud = low_cloud(
        primary.water_vapor_g_kg,
        surface_air_temperature_c,
        lifted_m.max(0.0),
    );
    // The stratus overlaps the lifted air's cloud and the deck at random.
    let stratus_cover = boundary_layer_stratus_cover(
        surface_air_temperature_c,
        primary.pressure_hpa,
        condensation_level_m,
        primary.surface_air_temperature_anomaly_c,
        conditions,
    );
    let upper_cloudiness = 1.0 - (1.0 - deck_cover) * (1.0 - stratus_cover);

    ProceduralWeather {
        primary,
        surface_air_temperature_c,
        wind_velocity_m_s,
        surface_gust_velocity_m_s,
        upper_wind_velocity_m_s,
        wind_shear_m_s: upper_wind_velocity_m_s - wind_velocity_m_s,
        relative_humidity,
        lift,
        ascent_m,
        cloudiness: 1.0 - (1.0 - low_cloud.cover) * (1.0 - stratus_cover),
        instability,
        upper_cloudiness,
        rain_intensity: low_cloud.rain_index,
    }
}

fn sample_surface_air_temperature_anomaly_c(
    world_geometry: WorldGeometry,
    match_seed: u64,
    time_coordinate: f64,
    position_m: Vector,
    celestial: CelestialConditions,
) -> TemperatureSample {
    let noise = procedural_weather_noise_sample(
        world_geometry,
        match_seed,
        position_m,
        SURFACE_AIR_TEMPERATURE_NOISE,
        time_coordinate,
    );
    let scale_c = seasonal_latitude_curve_value(
        TEMPERATURE_ANOMALY_P99_MEAN_C,
        TEMPERATURE_ANOMALY_P99_RANGE_C,
        celestial,
    ) / TEMPERATURE_ANOMALY_NOISE_P99;
    // The latitude amplitude envelope is statistical calibration, not a physical
    // front; only the local anomaly gradient drives thermal wind and frontal lift.
    TemperatureSample {
        value: scale_c * noise.value as f32,
        gradient_per_m: Vector::new(
            (f64::from(scale_c) * noise.gradient_x_per_m) as f32,
            (f64::from(scale_c) * noise.gradient_y_per_m) as f32,
        ),
    }
}

fn wind_from_pressure_gradient(
    pressure_potential_gradient_hpa_per_m: Vector,
    latitude_degrees: f32,
) -> Vector {
    let (cosine, sine, _) = cross_isobar_turning(latitude_degrees.to_radians());
    PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M
        * (-cosine * pressure_potential_gradient_hpa_per_m
            + sine
                * Vector::new(
                    -pressure_potential_gradient_hpa_per_m.y,
                    pressure_potential_gradient_hpa_per_m.x,
                ))
}

/// The cosine and sine of the angle by which the wind turns right from
/// straight toward low pressure, and that angle's derivative by latitude; the
/// wind keeps the gradient's speed.
fn cross_isobar_turning(latitude_rad: f32) -> (f32, f32, f32) {
    // A slab boundary layer balancing the pressure gradient, Coriolis, and
    // friction r crosses the isobars toward low pressure at atan(r / |f|),
    // continuously through the equator, where its flow runs down the gradient.
    // Compromise: a turning law, not a balance. Speed stays the gradient's,
    // which keeps the calibrated wind distribution, and the angle is Earth's at
    // this latitude for the Earth system each pressure band stands for under
    // the world's 1:625 reduction. The upper wind turns alike, though the
    // frictionless air aloft would be nearly geostrophic.
    let coriolis_per_s = 2.0 * EARTH_ROTATION_RATE_RAD_S * libm::sinf(latitude_rad);
    let friction_per_s = BOUNDARY_LAYER_FRICTION_VELOCITY_M_S / BOUNDARY_LAYER_DEPTH_M;
    let turning_rate_per_s = libm::hypotf(coriolis_per_s, friction_per_s);
    (
        friction_per_s / turning_rate_per_s,
        coriolis_per_s / turning_rate_per_s,
        friction_per_s * 2.0 * EARTH_ROTATION_RATE_RAD_S * libm::cosf(latitude_rad)
            / (turning_rate_per_s * turning_rate_per_s),
    )
}

// Physical: the standard atmosphere's sea-level air density.
const SEA_LEVEL_AIR_DENSITY_KG_M3: f32 = 1.225;
const WEATHER_SYSTEM_REDUCTION: f32 = 625.0;

/// The sea-level pressure departure in hPa per m²/s of pressure potential at
/// `latitude_degrees`.
pub fn pressure_hpa_per_potential_m2_s(latitude_degrees: f32) -> f32 {
    // The slab boundary layer of `cross_isobar_turning` balances the pressure
    // gradient against Coriolis and friction, so on Earth it needs a gradient
    // of ρ·√(f² + r²)·|u| to drive the wind |u| that the potential's gradient
    // sets, across the Earth system each pressure band stands for under the
    // world's 1:625 reduction.
    let coriolis_per_s =
        2.0 * EARTH_ROTATION_RATE_RAD_S * libm::sinf(latitude_degrees.to_radians());
    let friction_per_s = BOUNDARY_LAYER_FRICTION_VELOCITY_M_S / BOUNDARY_LAYER_DEPTH_M;
    SEA_LEVEL_AIR_DENSITY_KG_M3
        * libm::hypotf(coriolis_per_s, friction_per_s)
        * WEATHER_SYSTEM_REDUCTION
        / 100.0
}

pub fn procedural_terrain_elevation_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> f32 {
    procedural_terrain_surface_causes(world_geometry, match_seed, position_m).elevation_m
}

/// How far neither rock nor reef takes the ground near the waterline from
/// sand, which the shaders' `terrain.coastal_sediment_amount` mirrors.
pub fn procedural_coastal_sediment_amount(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> f32 {
    procedural_terrain_surface_causes(world_geometry, match_seed, position_m)
        .coastal_sediment_amount
}

#[derive(Clone, Copy)]
struct TerrainSurfaceCauses {
    elevation_m: f32,
    coastal_sediment_amount: f32,
    /// Of the island groups' noise.
    cluster: f32,
    maritime_temperature_anomaly_c: f32,
}

impl TerrainSurfaceCauses {
    /// How far the water departs from its climate's temperature. Shallow water
    /// mixes to its bed and holds little heat, so it follows the climate, and
    /// polar shores grow the winter's fast ice, while the deep water around
    /// their islands stays open. Observed fast ice reaches 20 to 30 m of water,
    /// where its ridges stand on the bed (Mahoney et al. 2007, J. Geophys. Res.
    /// 112, C02001). Deep water between islands follows the climate too, since
    /// they hold its ice in place: most ice of the Canadian Arctic Archipelago
    /// is fast for much of the year (Melling 2002, J. Geophys. Res. 107, 3181).
    /// Compromise: how close the islands are is taken from the noise that
    /// groups them, so a wide bay in a dense group freezes as a fjord does.
    /// `sea_ice_openness` in
    /// `crates/browser/src/shader/components/sea-ice.wgsl` mirrors it.
    fn water_temperature_anomaly_c(self) -> f32 {
        let shallow = smoothstep_range(-30.0, -10.0, f64::from(self.elevation_m));
        let among_islands = smoothstep_range(0.31, 0.37, f64::from(self.cluster));
        let shore = shallow.max(among_islands) as f32;
        self.maritime_temperature_anomaly_c * (1.0 - shore)
    }
}

fn procedural_terrain_surface_causes(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> TerrainSurfaceCauses {
    // Keep this composition synchronized with `procedural_terrain_sample` in
    // `crates/browser/src/shader/components/terrain.wgsl`: Rust supplies physical
    // depth while WGSL renders the same shoreline.
    let cluster = terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_CLUSTER_NOISE_FIELD,
        position_m,
        8192.0,
        TERRAIN_CLUSTER_OCTAVE_COUNT,
        0.5,
        TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
    ) as f64;
    let island = terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_ISLAND_NOISE_FIELD,
        position_m,
        1536.0,
        TERRAIN_ISLAND_OCTAVE_COUNT,
        TERRAIN_ISLAND_PERSISTENCE,
        TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT,
    ) as f64;
    let local_density = 0.78 * cluster + 0.22 * island;
    let polar_taper = 1.0
        - smoothstep_range(
            75.0,
            90.0,
            f64::from(field_latitude_degrees(world_geometry, position_m.y).abs()),
        );
    let maritime_temperature_anomaly_c = (16.0 * polar_taper * cluster) as f32;
    let unscaled_elevation_m = 18.0 * (local_density - SHORELINE_LAND_DENSITY);
    let island_ruggedness = smoothstep_range(0.32, 0.58, cluster);
    let trench_depth = smoothstep_range(0.50, 0.74, -cluster);
    let elevation_scale =
        TERRAIN_ELEVATION_SCALE * (1.0 + 19.0 * island_ruggedness + 29.0 * trench_depth);
    let uncut_elevation_m = unscaled_elevation_m * elevation_scale;
    // Valleys only lower the ground, so coastal relief needs no more than this.
    let ruggedness_noise = if uncut_elevation_m > -32.0 {
        terrain_ruggedness_noise(world_geometry, match_seed, position_m)
    } else {
        0.0
    };
    let ruggedness = smoothstep_range(-0.25, 0.25, ruggedness_noise);
    let base_elevation_m = drowned_valley_elevation_m(
        world_geometry,
        match_seed,
        position_m,
        unscaled_elevation_m,
        elevation_scale,
        || ruggedness_noise,
        || terrain_gully_noise(world_geometry, match_seed, position_m),
    );
    let reef_flat = coral_reef_flat(
        world_geometry,
        match_seed,
        position_m,
        uncut_elevation_m,
        island_ruggedness,
        ruggedness_noise,
    );
    // Waves break the seaward crest to bare rock and carry its sand into the lagoon.
    let coral_rock = reef_flat * (1.0 - smoothstep_range(-4.4, -3.6, uncut_elevation_m));
    let coastal_rock_amount = if base_elevation_m > -32.0 && base_elevation_m < 12.0 {
        // A valley cut deep into the ground bares rock on its walls, too steep
        // to hold sand, down to where sediment covers their feet.
        let bare_wall = smoothstep_range(2.0, 10.0, uncut_elevation_m - base_elevation_m)
            * smoothstep_range(-4.0, -2.0, base_elevation_m);
        smoothstep_range(
            -0.25,
            0.35,
            terrain_simplex_fractal_noise(
                world_geometry,
                match_seed,
                TERRAIN_COASTAL_SUBSTRATE_NOISE_FIELD,
                position_m,
                1536.0,
                3,
                0.5,
                TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT,
            ) as f64,
        )
        .max(bare_wall)
        .max(coral_rock)
    } else {
        0.0
    };
    let coastal_sediment_amount = ((1.0 - coastal_rock_amount) * (1.0 - ruggedness)) as f32;
    let base_depth_m = -base_elevation_m;
    let ocean_floor_depth_m = 3_000.0 + 3_000.0 * trench_depth;
    let positive_base_depth_m = base_depth_m.max(0.0);
    let shaped_depth_m = base_depth_m + 0.015 * positive_base_depth_m.powi(4);
    let mut terrain_elevation_m = lerp(
        -shaped_depth_m.min(ocean_floor_depth_m),
        CORAL_REEF_ELEVATION_M,
        reef_flat,
    );
    let land_detail_mask = smoothstep_range(1.0, 8.0, base_elevation_m);
    if land_detail_mask > 0.0 {
        let land_detail = terrain_simplex_fractal_noise(
            world_geometry,
            match_seed,
            TERRAIN_LAND_RELIEF_NOISE_FIELD,
            position_m,
            256.0,
            TERRAIN_LAND_RELIEF_OCTAVE_COUNT,
            0.65,
            FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
        ) as f64;
        let ridged_detail = 1.0 - 2.0 * land_detail.abs();
        let ridge_blend = smoothstep_range(0.35, 0.75, ruggedness);
        let shaped_land_detail = lerp(land_detail, ridged_detail, ridge_blend);
        terrain_elevation_m +=
            5.0 * land_detail_mask * (0.08 + 0.92 * ruggedness) * shaped_land_detail;
        let land_micro_relief_amount = smoothstep_range(0.40, 0.70, ruggedness);
        if land_micro_relief_amount > 0.0 {
            let land_micro_relief = terrain_simplex_fractal_noise(
                world_geometry,
                match_seed,
                TERRAIN_LAND_MICRO_RELIEF_NOISE_FIELD,
                position_m,
                4.0,
                TERRAIN_LAND_MICRO_RELIEF_OCTAVE_COUNT,
                0.6,
                FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
            ) as f64;
            let ridged_micro_relief = 1.0 - 2.0 * land_micro_relief.abs();
            let shaped_micro_relief = lerp(land_micro_relief, ridged_micro_relief, ridge_blend);
            terrain_elevation_m +=
                0.35 * land_detail_mask * land_micro_relief_amount * shaped_micro_relief;
        }
    }
    // Reef gates follow the shaped shelf so detail occupies genuinely shallow
    // water rather than a narrow band in the pre-slope density field.
    let seabed_mask = smoothstep_range(-4.0, -2.5, terrain_elevation_m)
        * (1.0 - smoothstep_range(-0.5, -0.1, terrain_elevation_m));
    // On a steep wall, relief that ended within less height would end at a line.
    let rock_mask = smoothstep_range(-2.0, -0.8, terrain_elevation_m)
        * (1.0 - smoothstep_range(1.2, 5.0, terrain_elevation_m));
    let outer_reef_mask = smoothstep_range(-22.0, -18.0, terrain_elevation_m)
        * (1.0 - smoothstep_range(-5.0, -4.0, terrain_elevation_m));
    if seabed_mask == 0.0 && rock_mask == 0.0 && outer_reef_mask == 0.0 {
        return TerrainSurfaceCauses {
            elevation_m: terrain_elevation_m as f32,
            coastal_sediment_amount,
            cluster: cluster as f32,
            maritime_temperature_anomaly_c,
        };
    }
    let shoal = if seabed_mask > 0.0 {
        terrain_simplex_fractal_noise(
            world_geometry,
            match_seed,
            TERRAIN_SHOAL_NOISE_FIELD,
            position_m,
            256.0,
            TERRAIN_SHOAL_OCTAVE_COUNT,
            0.5,
            FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
        ) as f64
    } else {
        0.0
    };
    let coastal_rock_relief_amount = smoothstep_range(0.42, 0.60, coastal_rock_amount);
    let coastal_detail_mask = seabed_mask.max(rock_mask);
    let reef = if coastal_detail_mask > 0.0 && coastal_rock_relief_amount > 0.0 {
        terrain_simplex_fractal_noise(
            world_geometry,
            match_seed,
            TERRAIN_REEF_NOISE_FIELD,
            position_m,
            32.0,
            TERRAIN_REEF_OCTAVE_COUNT,
            0.55,
            FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
        ) as f64
    } else {
        0.0
    };
    let reef_peak = smoothstep_range(0.72, 0.90, reef);
    let outer_reef = if outer_reef_mask > 0.0 && coastal_rock_relief_amount > 0.0 {
        terrain_simplex_fractal_noise(
            world_geometry,
            match_seed,
            TERRAIN_OUTER_REEF_NOISE_FIELD,
            position_m,
            128.0,
            TERRAIN_OUTER_REEF_OCTAVE_COUNT,
            0.6,
            FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
        ) as f64
    } else {
        0.0
    };
    let ridged_reef = 1.0 - 2.0 * outer_reef.abs();
    let reef_ridge_blend = smoothstep_range(0.25, 0.80, ruggedness);
    let shaped_outer_reef =
        lerp(outer_reef, ridged_reef, reef_ridge_blend) - 0.3 * reef_ridge_blend;
    TerrainSurfaceCauses {
        elevation_m: (terrain_elevation_m
            + 0.25 * seabed_mask * shoal
            + 1.6
                * coastal_detail_mask
                * coastal_rock_relief_amount
                * (0.05 + 1.55 * ruggedness.max(0.4 * coral_rock))
                * reef
            + 2.0 * rock_mask * coastal_rock_relief_amount * reef_peak
            + 1.8
                * outer_reef_mask
                * coastal_rock_relief_amount
                * (0.12 + 1.68 * ruggedness)
                * shaped_outer_reef) as f32,
        coastal_sediment_amount,
        cluster: cluster as f32,
        maritime_temperature_anomaly_c,
    }
}

/// How far coral has built the bed up to `CORAL_REEF_ELEVATION_M`: a reef along
/// the edge of the shelf with a lagoon behind it, broken where a drowned
/// valley's river kept the water fresh and muddy.
///
/// Coral needs water above 18 °C all year, which here ends near 30° of
/// latitude, and light, which ends it down the outer slope. Compromise: the
/// reef follows a depth of the broad landform, not the swell or the history of
/// sea level that shape real ones, shelves too steep to hold a flat have none,
/// and a stream feels only the depth over it: the reef neither turns the stream
/// nor shelters the lagoon from it.
/// Keep synchronized with `coral_reef_flat_sample` in
/// `crates/browser/src/shader/components/terrain.wgsl`.
fn coral_reef_flat(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    uncut_elevation_m: f64,
    island_ruggedness: f64,
    ruggedness_noise: f64,
) -> f64 {
    if !(-5.0..-2.8).contains(&uncut_elevation_m) {
        return 0.0;
    }
    smoothstep_range(-5.0, -4.4, uncut_elevation_m)
        * (1.0 - smoothstep_range(-4.2, -2.8, uncut_elevation_m))
        * coral_growth(
            world_geometry,
            match_seed,
            position_m,
            island_ruggedness,
            ruggedness_noise,
        )
}

/// How well coral grows where the depth suits it.
fn coral_growth(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    island_ruggedness: f64,
    ruggedness_noise: f64,
) -> f64 {
    let latitude_degrees = f64::from(field_latitude_degrees(world_geometry, position_m.y).abs());
    (1.0 - smoothstep_range(28.0, 33.0, latitude_degrees))
        * (1.0 - island_ruggedness)
        * (1.0
            - smoothstep_range(
                0.0,
                0.5,
                valley_share(
                    world_geometry,
                    match_seed,
                    position_m,
                    ruggedness_noise,
                    0.0,
                ),
            ))
}

/// `coral_growth` from the causes at a place.
fn coral_growth_at(world_geometry: WorldGeometry, match_seed: u64, position_m: Vector) -> f64 {
    let cluster = terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_CLUSTER_NOISE_FIELD,
        position_m,
        8192.0,
        TERRAIN_CLUSTER_OCTAVE_COUNT,
        0.5,
        TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
    );
    coral_growth(
        world_geometry,
        match_seed,
        position_m,
        smoothstep_range(0.32, 0.58, f64::from(cluster)),
        terrain_ruggedness_noise(world_geometry, match_seed, position_m),
    )
}

/// The regional ruggedness of coasts and hills before its smoothstep.
fn terrain_ruggedness_noise(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> f64 {
    terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_RUGGEDNESS_NOISE_FIELD,
        position_m,
        2048.0,
        3,
        0.5,
        TERRAIN_REGIONAL_CIRCLE_OCTAVE_COUNT,
    ) as f64
}

/// How far gullies push a valley's walls to and fro.
fn terrain_gully_noise(world_geometry: WorldGeometry, match_seed: u64, position_m: Vector) -> f64 {
    terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_GULLY_NOISE_FIELD,
        position_m,
        128.0,
        TERRAIN_GULLY_OCTAVE_COUNT,
        0.6,
        FINE_TERRAIN_CIRCLE_OCTAVE_COUNT,
    ) as f64
}

/// The broad landform, `unscaled_elevation_m` times `elevation_scale`, with
/// valleys that the sea has flooded: bays that narrow inland, straits where a
/// valley crosses an island, and headlands and islands between them.
///
/// Rivers and ice cut along the grain of folded and faulted rock, so valleys
/// run side by side, one to each kilometre or less. A sine round the world
/// turns the grain from place to place, and the ruggedness noise bends it.
/// Rivers differ in size, so each valley draws its own width, depth and place
/// between its neighbours. Compromise: no water is routed, so a valley keeps
/// its size along its whole length and does not branch, some hold lakes at sea
/// level, and high ground, which would need gorges, stays whole.
/// Keep synchronized with `drowned_valley_sample` in
/// `crates/browser/src/shader/components/terrain.wgsl`.
fn drowned_valley_elevation_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    unscaled_elevation_m: f64,
    elevation_scale: f64,
    ruggedness_noise: impl FnOnce() -> f64,
    gullies: impl FnOnce() -> f64,
) -> f64 {
    let base_elevation_m = unscaled_elevation_m * elevation_scale;
    let low_ground = 1.0 - smoothstep_range(2.2, 5.4, unscaled_elevation_m);
    // Rivers cut to the ice ages' lower sea, and glaciers deeper still, for
    // fjords. The bed's shaping makes these floors 14 m and 69 m deep.
    let glaciated = smoothstep_range(
        40.0,
        55.0,
        f64::from(field_latitude_degrees(world_geometry, position_m.y).abs()),
    );
    let height_above_floor_m = base_elevation_m + 5.0 + 3.0 * glaciated;
    if low_ground == 0.0 || height_above_floor_m <= 0.0 {
        return base_elevation_m;
    }
    let ruggedness_noise = ruggedness_noise();
    let depth_m = lerp(0.36, 7.5, smoothstep_range(-0.25, 0.25, ruggedness_noise))
        * elevation_scale
        * low_ground
        * valley_share(
            world_geometry,
            match_seed,
            position_m,
            ruggedness_noise,
            gullies(),
        )
        * smoothstep_range(0.0, 3.0, height_above_floor_m);
    // A smooth minimum, so a valley deep enough to reach the floor lies flat on it.
    base_elevation_m
        - depth_m
            / (1.0 + (depth_m / height_above_floor_m).powi(4))
                .sqrt()
                .sqrt()
}

/// 1 along the middle of the largest valleys, 0 between valleys, with the
/// `gullies` of `terrain_gully_noise`.
fn valley_share(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    ruggedness_noise: f64,
    gullies: f64,
) -> f64 {
    let turns_round_world = (world_geometry.width_m() / 1_000.0).round().max(1.0);
    let longitude_turns = f64::from(position_m.x) / world_geometry.width_m();
    let grain_turns = turns_round_world * longitude_turns
        + 3.0
            * libm::sin(
                std::f64::consts::TAU * (longitude_turns + f64::from(position_m.y) / 21_333.0),
            )
        + 1.1 * ruggedness_noise;
    let valley = grain_turns.round();
    let valley_hash = hash32(
        noise_key(match_seed, TERRAIN_VALLEY_NOISE_FIELD, 0)
            ^ (valley.rem_euclid(turns_round_world) as u32)
                .wrapping_mul(LATTICE_KEY_MULTIPLIERS[0]),
    );
    let size = f64::from(valley_hash & 0xffff) / 65_535.0;
    let half_width = 0.41 * lerp(0.7, 1.0, size);
    // Gullies reach no further than the turn, where the next valley begins.
    let middle = (0.5 - 1.1 * half_width) * (f64::from(valley_hash >> 16) / 32_767.5 - 1.0);
    let across = (grain_turns - valley - middle) / half_width + 0.1 * gullies;
    lerp(0.7, 1.0, size) * (1.0 - across * across).max(0.0).powi(2)
}

/// `broad_landform_elevation_m` peaks at 18 m × (1 − `SHORELINE_LAND_DENSITY`) × 20 per unit of
/// elevation scale. Keep synchronized with `highest_shadow_receiver_m` in
/// `crates/browser/src/shader/components/terrain.wgsl`.
pub const BROAD_LANDFORM_HIGHEST_M: f64 =
    360.0 * (1.0 - SHORELINE_LAND_DENSITY) * TERRAIN_ELEVATION_SCALE;

pub fn broad_landform_elevation_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
) -> f32 {
    broad_landform(world_geometry, match_seed, position_m, false).0 as f32
}

/// The broad landform in metres, then its vertical scale there. Smooth
/// shores leave out the island noise's finest octaves and the gullies.
fn broad_landform(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    smooth_shores: bool,
) -> (f64, f64) {
    // Keep this synchronized with `broad_landform_elevation_m` in
    // `crates/browser/src/shader/components/terrain.wgsl`.
    // Wind shelter and long shadows need island-scale blockers, not the complete
    // metre-scale terrain spectrum used for depth and grounding.
    let cluster = terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_CLUSTER_NOISE_FIELD,
        position_m,
        8192.0,
        TERRAIN_CLUSTER_OCTAVE_COUNT,
        0.5,
        TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
    ) as f64;
    let island = terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_ISLAND_NOISE_FIELD,
        position_m,
        1536.0,
        if smooth_shores {
            3
        } else {
            TERRAIN_ISLAND_OCTAVE_COUNT
        },
        TERRAIN_ISLAND_PERSISTENCE,
        TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT,
    ) as f64;
    let (unscaled_elevation_m, elevation_scale) = uncut_landform(cluster, island);
    let elevation_m = drowned_valley_elevation_m(
        world_geometry,
        match_seed,
        position_m,
        unscaled_elevation_m,
        elevation_scale,
        || terrain_ruggedness_noise(world_geometry, match_seed, position_m),
        || {
            if smooth_shores {
                0.0
            } else {
                terrain_gully_noise(world_geometry, match_seed, position_m)
            }
        },
    );
    (elevation_m, elevation_scale)
}

/// The broad landform as cells of the open water's lattice see it.
struct LandformOutline {
    /// In metres before `scale` raises it. The coast lies at 0.
    height: f32,
    scale: f32,
    /// About how much the detail too fine for the cells moves the height.
    left_out: f32,
    /// How much that detail rises and falls over each metre.
    left_out_slope: f32,
}

/// Cells of the finest level, 128 m long, hold the valleys and all but the
/// shortest of the islands' octaves; each level after it, of cells twice as long,
/// leaves out one more.
fn landform_outline(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    level: u32,
) -> LandformOutline {
    /// About an octave's standard deviation.
    const OCTAVE_SPREAD: f64 = 0.35;
    /// How far an octave rises and falls over its wavelength, in spreads: 2π √(2/π)
    /// if all its waves ran along the line. Compromise: this noise's do 3.1 to 3.9.
    /// With 3.5, deep tropical seas in 30 m/s of wind come out 4% too high in a
    /// world of 64 km and right in one of 128 km; with this, 1% too high and 4% too
    /// low.
    const OCTAVE_SLOPE: f64 = 5.0;
    let cluster = f64::from(terrain_simplex_fractal_noise(
        world_geometry,
        match_seed,
        TERRAIN_CLUSTER_NOISE_FIELD,
        position_m,
        8192.0,
        TERRAIN_CLUSTER_OCTAVE_COUNT,
        0.5,
        TERRAIN_CLUSTER_CIRCLE_OCTAVE_COUNT,
    ));
    let outline =
        |(height, scale): (f64, f64), [left_out, left_out_slope]: [f64; 2]| LandformOutline {
            height: height as f32,
            scale: scale as f32,
            left_out: left_out as f32,
            left_out_slope: left_out_slope as f32,
        };
    // Not even the highest island noise would raise land here.
    if uncut_landform(cluster, 1.0).0 < 0.0 {
        return outline(uncut_landform(cluster, 0.0), [0.0; 2]);
    }
    let octaves = (TERRAIN_ISLAND_OCTAVE_COUNT - 1).saturating_sub(level as usize);
    let persistence = f64::from(TERRAIN_ISLAND_PERSISTENCE);
    let amplitudes = |octaves: std::ops::Range<usize>| {
        octaves.map(|octave| libm::pow(persistence, octave as f64))
    };
    let all: f64 = amplitudes(0..TERRAIN_ISLAND_OCTAVE_COUNT).sum();
    let island = if octaves == 0 {
        0.0
    } else {
        let noise = f64::from(terrain_simplex_fractal_noise(
            world_geometry,
            match_seed,
            TERRAIN_ISLAND_NOISE_FIELD,
            position_m,
            1536.0,
            octaves,
            TERRAIN_ISLAND_PERSISTENCE,
            TERRAIN_ISLAND_CIRCLE_OCTAVE_COUNT,
        ));
        noise * amplitudes(0..octaves).sum::<f64>() / all
    };
    let (height, scale) = uncut_landform(cluster, island);
    if level == 0 {
        let cut_m = drowned_valley_elevation_m(
            world_geometry,
            match_seed,
            position_m,
            height,
            scale,
            || terrain_ruggedness_noise(world_geometry, match_seed, position_m),
            || terrain_gully_noise(world_geometry, match_seed, position_m),
        );
        return outline((cut_m / scale, scale), [0.0; 2]);
    }
    let height_of_noise = uncut_landform(cluster, 1.0).0 - uncut_landform(cluster, 0.0).0;
    // The octaves' spreads and slopes add up as squares.
    let left_out = |weight: &dyn Fn(usize) -> f64| {
        let squares = (octaves..TERRAIN_ISLAND_OCTAVE_COUNT)
            .map(|octave| (libm::pow(persistence, octave as f64) / all * weight(octave)).powi(2));
        OCTAVE_SPREAD * height_of_noise * squares.sum::<f64>().sqrt()
    };
    let slope = |octave| OCTAVE_SLOPE / 1536.0 * f64::from(1 << octave);
    outline((height, scale), [left_out(&|_| 1.0), left_out(&slope)])
}

/// The landform before valleys cut it, unscaled, and its vertical scale.
fn uncut_landform(cluster: f64, island: f64) -> (f64, f64) {
    let unscaled_elevation_m = 18.0 * (0.78 * cluster + 0.22 * island - SHORELINE_LAND_DENSITY);
    let island_ruggedness = smoothstep_range(0.32, 0.58, cluster);
    let trench_depth = smoothstep_range(0.50, 0.74, -cluster);
    let elevation_scale =
        TERRAIN_ELEVATION_SCALE * (1.0 + 19.0 * island_ruggedness + 29.0 * trench_depth);
    (unscaled_elevation_m, elevation_scale)
}

pub fn procedural_solid_surface_elevation_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    warm_season_air_temperature_c: f32,
    water_temperature_c: f32,
) -> f32 {
    let terrain = procedural_terrain_surface_causes(world_geometry, match_seed, position_m);
    solid_surface_elevation_from_bedrock_m(
        world_geometry,
        match_seed,
        position_m,
        terrain.elevation_m,
        warm_season_air_temperature_c,
        water_temperature_c + terrain.water_temperature_anomaly_c(),
    )
}

/// The land air's mean temperature at sea level in its warmest season.
fn warm_season_air_temperature_c(climate: ClimateConditions) -> f32 {
    climate.annual_mean_air_temperature_c + 0.5 * climate.seasonal_temperature_range_c
}

/// The share of glacier ice the ground carries all year. Glaciers last where
/// the snow of a year outlives its summer: at their equilibrium line, glaciers
/// around the world have a summer air temperature that rises with their
/// precipitation (Ohmura, Kasser and Funk 1992, J. Glaciol. 38), near 1 °C at
/// 1 m of water a year. So at low polar coasts snow and sea ice come and go,
/// while higher ground stays glaciated: the line stands 750 m high at 75°,
/// about 250 m at 78° and at sea level from about 80°.
/// Compromises: one precipitation serves every coast, and ice does not flow
/// below its line, so no glacier reaches the sea from warmer high ground.
/// Keep this synchronized with `land_ice_sample` in
/// `crates/browser/src/shader/components/terrain.wgsl`.
fn glacier_cover(elevation_m: f32, warm_season_air_temperature_c: f32) -> f32 {
    let temperature_c = warm_season_air_temperature_c - 0.0065 * elevation_m.max(0.0);
    1.0 - smoothstep_range(-1.0, 3.0, f64::from(temperature_c)) as f32
}

/// A gameplay solid-surface height standing in for sea-ice freeboard, above
/// every tide. On a shore the ice reaches up to that height, standing in for
/// the ice foot that tides and spray build.
/// `crates/browser/src/shader/components/sea-ice.wgsl` mirrors it.
pub const SEA_ICE_HEIGHT_M: f32 = 1.5;

fn sea_ice_covers(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    effective_water_temperature_c: f32,
) -> bool {
    let openness = sea_ice_openness(effective_water_temperature_c);
    openness < 0.0
        || openness < floes::OPEN_WATER
            && floes::floe_openness(world_geometry, match_seed, position_m) > openness
}

/// How far the sea ice has opened: closed below 0 and gone from
/// `floes::OPEN_WATER`, half of it about 1 °C above seawater's freezing point.
/// Keep this synchronized with
/// `crates/browser/src/shader/components/sea-ice.wgsl`.
fn sea_ice_openness(effective_water_temperature_c: f32) -> f32 {
    (effective_water_temperature_c - SEAWATER_FREEZING_POINT_C) / 0.9
}

fn solid_surface_elevation_from_bedrock_m(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    bedrock_elevation_m: f32,
    warm_season_air_temperature_c: f32,
    effective_water_temperature_c: f32,
) -> f32 {
    let ground_m = if bedrock_elevation_m < 0.0 {
        bedrock_elevation_m
    } else {
        let cold = glacier_cover(bedrock_elevation_m, warm_season_air_temperature_c);
        // The 20 m and 4 m heights are gameplay surfaces standing in for glacier thickness.
        let ice_surface_m =
            (20.0 * cold + 0.25 * bedrock_elevation_m).max(bedrock_elevation_m + 4.0 * cold);
        bedrock_elevation_m.max(bedrock_elevation_m + cold * (ice_surface_m - bedrock_elevation_m))
    };
    if ground_m < SEA_ICE_HEIGHT_M
        && sea_ice_covers(
            world_geometry,
            match_seed,
            position_m,
            effective_water_temperature_c,
        )
    {
        SEA_ICE_HEIGHT_M
    } else {
        ground_m
    }
}

pub fn procedural_cloud_cover(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> f32 {
    procedural_weather(world_geometry, match_seed, tick, position_m).cloudiness
}

pub fn scalar_field_time_coordinates(tick: u64) -> ScalarFieldTimeCoordinates {
    scalar_field_time_coordinates_interpolated(tick, 0.0)
}

pub fn scalar_field_time_coordinates_interpolated(
    tick: u64,
    tick_fraction: f32,
) -> ScalarFieldTimeCoordinates {
    ScalarFieldTimeCoordinates {
        air_temperature: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            SURFACE_AIR_TEMPERATURE_NOISE.evolution_speed_m_s,
            SURFACE_AIR_TEMPERATURE_NOISE.wavelength_m,
        ),
        upper_air_temperature: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            AIR_TEMPERATURE_500_HPA_NOISE.evolution_speed_m_s,
            AIR_TEMPERATURE_500_HPA_NOISE.wavelength_m,
        ),
        water_vapor: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            WATER_VAPOR_NOISE.evolution_speed_m_s,
            WATER_VAPOR_NOISE.wavelength_m,
        ),
    }
}

pub fn cloud_field_time_coordinates(tick: u64) -> CloudFieldTimeCoordinates {
    cloud_field_time_coordinates_interpolated(tick, 0.0)
}

pub fn cloud_field_time_coordinates_interpolated(
    tick: u64,
    tick_fraction: f32,
) -> CloudFieldTimeCoordinates {
    CloudFieldTimeCoordinates {
        cumulus: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            1.0,
            CUMULUS_EVOLUTION_PERIOD_S,
        ),
        upper: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            1.0,
            WEATHER_CANOPY_VISUAL_WAVELENGTH_M,
        ),
    }
}

pub fn vector_field_time_coordinates(
    world_geometry: WorldGeometry,
    tick: u64,
) -> VectorFieldTimeCoordinates {
    vector_field_time_coordinates_interpolated(world_geometry, tick, 0.0)
}

pub fn vector_field_time_coordinates_interpolated(
    world_geometry: WorldGeometry,
    tick: u64,
    tick_fraction: f32,
) -> VectorFieldTimeCoordinates {
    VectorFieldTimeCoordinates {
        pressure: WIND_BANDS.map(|band| {
            let wavelength_m = if band.wavelength_m == 0.0 {
                f32::sqrt(
                    CLIMATE_PRESSURE_ZONAL_WAVELENGTH_M
                        * CLIMATE_PRESSURE_MERIDIONAL_WORLD_FRACTION
                        * (world_geometry.height_m() as f32),
                )
            } else {
                band.wavelength_m
            };
            noise_time_coordinate_interpolated(
                tick,
                tick_fraction,
                PRESSURE_EVOLUTION_SPEED_M_S,
                wavelength_m,
            )
        }),
        ocean_current: noise_time_coordinate_interpolated(
            tick,
            tick_fraction,
            OCEAN_CURRENT_EVOLUTION_SPEED_M_S,
            OCEAN_CURRENT_WAVELENGTH_M,
        ),
    }
}

fn procedural_weather_noise(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    parameters: WeatherNoiseParameters,
    time: f64,
) -> f64 {
    let sample = spatiotemporal_fractal_noise_sample(
        world_geometry,
        match_seed,
        parameters.noise_field,
        position_m,
        parameters.wavelength_m,
        time,
        parameters.octave_count,
        0.5,
    );
    parameters.scale * sample.value
}

fn procedural_weather_noise_sample(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    parameters: WeatherNoiseParameters,
    time: f64,
) -> ScalarNoiseSample {
    let mut sample = spatiotemporal_fractal_noise_sample(
        world_geometry,
        match_seed,
        parameters.noise_field,
        position_m,
        parameters.wavelength_m,
        time,
        parameters.octave_count,
        0.5,
    );
    sample.value *= parameters.scale;
    sample.gradient_x_per_m *= parameters.scale;
    sample.gradient_y_per_m *= parameters.scale;
    sample
}

#[allow(clippy::too_many_arguments)]
fn terrain_simplex_fractal_noise(
    world_geometry: WorldGeometry,
    match_seed: u64,
    noise_field: u32,
    position_m: Vector,
    mut wavelength_m: f32,
    octave_count: usize,
    persistence: f32,
    circle_octave_count: usize,
) -> f32 {
    let mut value = 0.0;
    let mut amplitude = 1.0;
    let mut amplitude_sum = 0.0;
    let longitude_sin_cos = if circle_octave_count > 0 {
        longitude_sin_cos(world_geometry, position_m.x)
    } else {
        [0.0; 2]
    };
    for octave in 0..octave_count {
        let key = noise_key(match_seed, noise_field, octave);
        value += amplitude
            * if octave < circle_octave_count {
                terrain_simplex_noise_4d(
                    world_geometry,
                    key,
                    position_m,
                    longitude_sin_cos,
                    wavelength_m,
                )
                .0
            } else {
                terrain_simplex_noise_2d(world_geometry, key, position_m, wavelength_m)
            };
        amplitude_sum += amplitude;
        amplitude *= persistence;
        wavelength_m *= 0.5;
    }
    value / amplitude_sum
}

fn terrain_simplex_noise_2d(
    world_geometry: WorldGeometry,
    key: u32,
    position_m: Vector,
    wavelength_m: f32,
) -> f32 {
    const SKEW: f32 = 0.366_025_42;
    const UNSKEW: f32 = 0.211_324_87;
    const NORMALIZATION: f32 = 70.0;

    let wrapped_x_m = field_wrapped_x_m(world_geometry, position_m.x);
    let horizontal_modes = ((f64::from(world_geometry.width_m() as f32)
        / (f64::from(wavelength_m) * std::f64::consts::SQRT_2))
        .round()
        .clamp(1.0, f64::from(i32::MAX / 4))) as i32;
    let horizontal_phase = wrapped_x_m.rem_euclid(world_geometry.width_m() as f32)
        * horizontal_modes as f32
        / (world_geometry.width_m() as f32);
    let vertical_phase = position_m.y / (std::f32::consts::SQRT_2 * wavelength_m);
    let scaled = Vector::new(
        horizontal_phase + vertical_phase,
        -horizontal_phase + vertical_phase,
    );
    let skew = (scaled.x + scaled.y) * SKEW;
    let cell_x = f32::floor(scaled.x + skew) as i32;
    let cell_y = f32::floor(scaled.y + skew) as i32;
    let unskew = (cell_x + cell_y) as f32 * UNSKEW;
    let first_offset = Vector::new(
        scaled.x - (cell_x as f32 - unskew),
        scaled.y - (cell_y as f32 - unskew),
    );
    let (middle_x, middle_y) = if first_offset.x > first_offset.y {
        (1, 0)
    } else {
        (0, 1)
    };
    let middle_offset =
        first_offset - Vector::new(middle_x as f32, middle_y as f32) + Vector::splat(UNSKEW);
    let last_offset = first_offset - Vector::splat(1.0 - 2.0 * UNSKEW);

    let mut value = 0.0;
    for (lattice_x, lattice_y, offset) in [
        (cell_x, cell_y, first_offset),
        (cell_x + middle_x, cell_y + middle_y, middle_offset),
        (cell_x + 1, cell_y + 1, last_offset),
    ] {
        let attenuation = 0.5 - offset.dot(offset);
        if attenuation <= 0.0 {
            continue;
        }
        let lattice_gradient =
            terrain_simplex_lattice_gradient(key, lattice_x, lattice_y, horizontal_modes);
        let ramp = lattice_gradient.dot(offset);
        let attenuation_squared = attenuation * attenuation;
        let attenuation_fourth = attenuation_squared * attenuation_squared;
        value += attenuation_fourth * ramp;
    }

    NORMALIZATION * value
}

fn longitude_sin_cos(world_geometry: WorldGeometry, x_m: f32) -> [f32; 2] {
    let wrapped_x_m = field_wrapped_x_m(world_geometry, x_m);
    let angle_x = std::f32::consts::TAU * wrapped_x_m / (world_geometry.width_m() as f32);
    [libm::sinf(angle_x), libm::cosf(angle_x)]
}

/// Takes `longitude_sin_cos` of the position, which octaves share.
#[inline(always)]
fn terrain_simplex_noise_4d(
    world_geometry: WorldGeometry,
    key: u32,
    position_m: Vector,
    [sin_x, cos_x]: [f32; 2],
    wavelength_m: f32,
) -> (f32, Vector) {
    let circle_x = (world_geometry.width_m() as f32) / (std::f32::consts::TAU * wavelength_m);
    let linear_y = position_m.y / (std::f32::consts::SQRT_2 * wavelength_m);
    let point = [circle_x * cos_x, circle_x * sin_x, linear_y, linear_y + 0.5];
    let (value, input_gradient) = simplex_noise_sample_4d(key, point, [0; 4]);
    // The linear north-south slice needs this scale to retain the calibrated
    // broad-terrain occupancy: 114.3 gives the 3.54% land fraction the terrain
    // thresholds were tuned at, over seeds 10 + 7919 i for i < 40 on a 257 x 257
    // grid of 128 m spacing centred on the default world's origin. For those
    // seeds, shore points on a 32 m grid have a median slope of 0.057 and 37%
    // are cliffs. Keep 114.3 synchronized with
    // `cylindrical_simplex_noise_sample_f64`, the circle octaves in noise.wgsl,
    // and terrain-cache-generate.wgsl.
    let cylindrical_scale = 114.3 / 83.1;
    let gradient_per_m = cylindrical_scale
        * Vector::new(
            (-sin_x * input_gradient[0] + cos_x * input_gradient[1]) / wavelength_m,
            (input_gradient[2] + input_gradient[3]) / (std::f32::consts::SQRT_2 * wavelength_m),
        );
    (cylindrical_scale * value, gradient_per_m)
}

fn spatiotemporal_simplex_noise_4d(
    world_geometry: WorldGeometry,
    key: u32,
    position_m: Vector,
    wavelength_m: f32,
    time: NoiseTime,
) -> (f32, Vector) {
    let wrapped_x_m = field_wrapped_x_m(world_geometry, position_m.x);
    // A key is itself a uniform hash, so its bits orient the slice.
    let orientation = key;
    let longitude_offset = std::f32::consts::TAU * (orientation & 0xff) as f32 / 256.0;
    let latitude_sign = if orientation & 0x100 == 0 { 1.0 } else { -1.0 };
    let latitude_offset = ((orientation >> 9) & 0xff) as f32 / 16.0;
    // Independent phase keeps the ensemble stationary as the shared clock advances.
    let time_offset = ((orientation >> 17) & 0x7fff) as f32 / 64.0;
    let longitude =
        std::f32::consts::TAU * wrapped_x_m / (world_geometry.width_m() as f32) + longitude_offset;
    let (sin_longitude, cos_longitude) = (libm::sinf(longitude), libm::cosf(longitude));
    let circle_radius = (world_geometry.width_m() as f32) / (std::f32::consts::TAU * wavelength_m);
    let point = [
        circle_radius * cos_longitude,
        circle_radius * sin_longitude,
        latitude_sign * position_m.y / wavelength_m + latitude_offset,
        time_offset,
    ];
    let (value, input_gradient) = spatiotemporal_simplex_noise_sample_4d(key, point, time);
    (
        value,
        Vector::new(
            (-sin_longitude * input_gradient[0] + cos_longitude * input_gradient[1]) / wavelength_m,
            latitude_sign * input_gradient[2] / wavelength_m,
        ),
    )
}

#[allow(clippy::too_many_arguments)]
fn spatiotemporal_pressure_noise_4d(
    world_geometry: WorldGeometry,
    key: u32,
    position_m: Vector,
    zonal_wavelength_m: f32,
    meridional_wavelength_m: f32,
    time_coordinate: f64,
    zonal_aspect: f32,
    zonal_aspect_gradient_per_m: f32,
    zonal_aspect_curvature_per_m2: f32,
) -> (f32, Vector, [f32; 3]) {
    let wrapped_x_m = field_wrapped_x_m(world_geometry, position_m.x);
    let orientation = key;
    let longitude_offset = std::f32::consts::TAU * (orientation & 0xff) as f32 / 256.0;
    let latitude_sign = if orientation & 0x100 == 0 { 1.0 } else { -1.0 };
    let latitude_offset = ((orientation >> 9) & 0xff) as f32 / 16.0;
    let time_offset = ((orientation >> 17) & 0x7fff) as f32 / 64.0;
    let time = NoiseTime::new(time_coordinate);
    let longitude =
        std::f32::consts::TAU * wrapped_x_m / (world_geometry.width_m() as f32) + longitude_offset;
    let longitude_per_m = std::f32::consts::TAU / (world_geometry.width_m() as f32);
    let (sin_longitude, cos_longitude) = (libm::sinf(longitude), libm::cosf(longitude));
    let circle_radius = (world_geometry.width_m() as f32)
        / (std::f32::consts::TAU * zonal_wavelength_m * zonal_aspect);
    let circle_radius_gradient_per_m = -circle_radius * zonal_aspect_gradient_per_m / zonal_aspect;
    let relative_aspect_gradient_per_m = zonal_aspect_gradient_per_m / zonal_aspect;
    let circle_radius_curvature_per_m2 = circle_radius
        * (2.0 * relative_aspect_gradient_per_m * relative_aspect_gradient_per_m
            - zonal_aspect_curvature_per_m2 / zonal_aspect);
    let point = [
        circle_radius * cos_longitude,
        circle_radius * sin_longitude,
        latitude_sign * position_m.y / meridional_wavelength_m + latitude_offset,
        time_offset,
    ];
    let (point, lattice_shift) = spatiotemporal_simplex_domain_4d(point, time);
    let (value, input_gradient, input_hessian) =
        simplex_noise_hessian_sample_4d(key, point, lattice_shift);
    let [xx, yy, zz, xy, xz, yz] = input_hessian;
    // The circle's radial and tangential directions, along which the point
    // moves as latitude and longitude change.
    let radial_gradient = cos_longitude * input_gradient[0] + sin_longitude * input_gradient[1];
    let tangential_gradient =
        -sin_longitude * input_gradient[0] + cos_longitude * input_gradient[1];
    let radial_hessian = cos_longitude * cos_longitude * xx
        + 2.0 * sin_longitude * cos_longitude * xy
        + sin_longitude * sin_longitude * yy;
    let tangential_hessian = sin_longitude * sin_longitude * xx
        - 2.0 * sin_longitude * cos_longitude * xy
        + cos_longitude * cos_longitude * yy;
    let radial_tangential_hessian = (cos_longitude * cos_longitude - sin_longitude * sin_longitude)
        * xy
        + sin_longitude * cos_longitude * (yy - xx);
    let radial_meridional_hessian = cos_longitude * xz + sin_longitude * yz;
    let tangential_meridional_hessian = -sin_longitude * xz + cos_longitude * yz;
    let tangential_per_m = 1.0 / (zonal_wavelength_m * zonal_aspect);
    let meridional_per_m = latitude_sign / meridional_wavelength_m;
    (
        value,
        Vector::new(
            tangential_gradient / (zonal_wavelength_m * zonal_aspect),
            circle_radius_gradient_per_m * radial_gradient
                + latitude_sign * input_gradient[2] / meridional_wavelength_m,
        ),
        [
            tangential_per_m * tangential_per_m * tangential_hessian
                - circle_radius * longitude_per_m * longitude_per_m * radial_gradient,
            tangential_per_m
                * (circle_radius_gradient_per_m * radial_tangential_hessian
                    + meridional_per_m * tangential_meridional_hessian)
                + circle_radius_gradient_per_m * longitude_per_m * tangential_gradient,
            circle_radius_gradient_per_m * circle_radius_gradient_per_m * radial_hessian
                + 2.0 * circle_radius_gradient_per_m * meridional_per_m * radial_meridional_hessian
                + meridional_per_m * meridional_per_m * zz
                + circle_radius_curvature_per_m2 * radial_gradient,
        ],
    )
}

const SIMPLEX_4D_UNSKEW: f32 = 0.138_196_6;

/// A noise time coordinate as the 4D simplex lattice vertex of skewed index
/// (a, a, a, b) nearest the point (0, 0, 0, coordinate), and that point's
/// offset from it. The offsets stay below a unit however large the
/// coordinate, which keeps evolving noise precise in f32 below the clock's
/// 2^48-tick wrap; the lattice hash reads indices modulo 2^32, so wrapping
/// them changes nothing.
/// Noise.wgsl's `NoiseTime` mirrors it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseTime {
    pub lattice: [i32; 2],
    /// The vertex's spatial coordinate, which every spatial coordinate drops.
    pub space_shift: f32,
    pub time: f32,
}

impl NoiseTime {
    pub fn new(coordinate: f64) -> Self {
        // Picks the vertex as `spatiotemporal_simplex_domain_4d` does.
        // f64 keeps the offsets within about 1e-5 for coordinates up to 1e11.
        let b = f64::floor(1.309_017 * coordinate);
        let a = f64::floor(0.236_068 * b);
        let unskew = (3.0 * a + b) * f64::from(SIMPLEX_4D_UNSKEW);
        Self {
            lattice: [a as i64 as i32, b as i64 as i32],
            space_shift: (a - unskew) as f32,
            time: (coordinate - b + unskew) as f32,
        }
    }

    /// The coordinate times `factor`, split the same way.
    fn scaled(self, factor: i32) -> Self {
        Self {
            lattice: self.lattice.map(|index| index.wrapping_mul(factor)),
            space_shift: self.space_shift * factor as f32,
            time: self.time * factor as f32,
        }
    }
}

/// `simplex_noise_sample_4d` at `point` plus `time`; `point`'s last coordinate
/// is a time offset.
fn spatiotemporal_simplex_noise_sample_4d(
    key: u32,
    point: [f32; 4],
    time: NoiseTime,
) -> (f32, [f32; 4]) {
    let (point, lattice_shift) = spatiotemporal_simplex_domain_4d(point, time);
    simplex_noise_sample_4d(key, point, lattice_shift)
}

/// The point and lattice translation at which simplex noise takes `point`
/// plus `time`. `spatiotemporal_simplex_domain_4d` in noise.wgsl mirrors it.
fn spatiotemporal_simplex_domain_4d(point: [f32; 4], time: NoiseTime) -> ([f32; 4], [i32; 4]) {
    // Translating by a lattice vertex leaves the noise unchanged. The vertex of
    // skewed index (a, a, a, b), with a the floor of (√5 − 2)b, lies within a
    // unit along each axis of (0, 0, 0, (3 − √5)b), so b the floor of the time
    // offset over 3 − √5 brings the offset below a unit, as `NoiseTime` brings
    // the clock's time. Added to the whole offset, the clock's time would round
    // to steps that a slowly evolving field takes several ticks to cross.
    let b = f32::floor(1.309_017 * point[3]);
    let a = f32::floor(0.236_068 * b);
    let unskew = (3.0 * a + b) * SIMPLEX_4D_UNSKEW;
    let space_shift = a - unskew + time.space_shift;
    let [time_a, time_b] = time.lattice;
    let a = time_a.wrapping_add(a as i32);
    (
        [
            point[0] - space_shift,
            point[1] - space_shift,
            point[2] - space_shift,
            point[3] - b + unskew + time.time,
        ],
        [a, a, a, time_b.wrapping_add(b as i32)],
    )
}

/// Simplex noise at `point` of the lattice translated by `lattice_shift`, in
/// skewed lattice indices.
#[inline(always)]
fn simplex_noise_sample_4d(key: u32, point: [f32; 4], lattice_shift: [i32; 4]) -> (f32, [f32; 4]) {
    const SKEW: f32 = 0.309_017;
    const UNSKEW: f32 = SIMPLEX_4D_UNSKEW;
    // Gives a slope RMS of 2.92 per input unit, which the wind and temperature
    // calibrations were fitted at, over 400 000 points uniform in a
    // 97 x 89 x 83 x 79 box with one seed per point. The 1% and 99% values are
    // then +-0.94 and the value RMS 0.336. Keep synchronized with noise.wgsl.
    const NORMALIZATION: f32 = 83.1;

    let skew = point.iter().sum::<f32>() * SKEW;
    let lattice = point.map(|coordinate| f32::floor(coordinate + skew) as i32);
    let unskew = lattice.iter().sum::<i32>() as f32 * UNSKEW;
    let first =
        std::array::from_fn::<_, 4, _>(|axis| point[axis] - (lattice[axis] as f32 - unskew));
    let mut rank = [0_u8; 4];
    for first_axis in 0..4 {
        for second_axis in first_axis + 1..4 {
            if first[first_axis] > first[second_axis] {
                rank[first_axis] += 1;
            } else {
                rank[second_axis] += 1;
            }
        }
    }

    let mut value = 0.0;
    let mut input_gradient = [0.0; 4];
    for vertex in 0..5 {
        let threshold = 4_u8.saturating_sub(vertex as u8);
        let offset_lattice = rank.map(|axis_rank| i32::from(vertex > 0 && axis_rank >= threshold));
        let offset = std::array::from_fn::<_, 4, _>(|axis| {
            first[axis] - offset_lattice[axis] as f32 + vertex as f32 * UNSKEW
        });
        // The largest squared radius whose kernel vanishes on every simplex
        // boundary, which keeps the noise continuous.
        let attenuation = 0.5
            - offset
                .iter()
                .map(|component| component * component)
                .sum::<f32>();
        if attenuation <= 0.0 {
            continue;
        }
        let gradient = terrain_simplex_lattice_gradient_4d(
            key,
            std::array::from_fn(|axis| {
                lattice[axis]
                    .wrapping_add(offset_lattice[axis])
                    .wrapping_add(lattice_shift[axis])
            }),
        );
        let ramp = (0..4)
            .map(|axis| gradient[axis] * offset[axis])
            .sum::<f32>();
        let attenuation_squared = attenuation * attenuation;
        let attenuation_cubed = attenuation_squared * attenuation;
        let attenuation_fourth = attenuation_squared * attenuation_squared;
        value += attenuation_fourth * ramp;
        for axis in 0..4 {
            input_gradient[axis] +=
                attenuation_fourth * gradient[axis] - 8.0 * attenuation_cubed * ramp * offset[axis];
        }
    }

    (
        NORMALIZATION * value,
        input_gradient.map(|component| NORMALIZATION * component),
    )
}

/// `simplex_noise_sample_4d` with the Hessian of the first three coordinates:
/// xx, yy, zz, then xy, xz, yz. It repeats that function's lattice setup,
/// kernel, and normalization; keep the two synchronized.
/// `simplex_noise_hessian_4d` in noise.wgsl mirrors it.
fn simplex_noise_hessian_sample_4d(
    key: u32,
    point: [f32; 4],
    lattice_shift: [i32; 4],
) -> (f32, [f32; 4], [f32; 6]) {
    const SKEW: f32 = 0.309_017;
    const UNSKEW: f32 = SIMPLEX_4D_UNSKEW;
    const NORMALIZATION: f32 = 83.1;
    const HESSIAN_AXES: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)];

    let skew = point.iter().sum::<f32>() * SKEW;
    let lattice = point.map(|coordinate| f32::floor(coordinate + skew) as i32);
    let unskew = lattice.iter().sum::<i32>() as f32 * UNSKEW;
    let first =
        std::array::from_fn::<_, 4, _>(|axis| point[axis] - (lattice[axis] as f32 - unskew));
    let mut rank = [0_u8; 4];
    for first_axis in 0..4 {
        for second_axis in first_axis + 1..4 {
            if first[first_axis] > first[second_axis] {
                rank[first_axis] += 1;
            } else {
                rank[second_axis] += 1;
            }
        }
    }

    let mut value = 0.0;
    let mut input_gradient = [0.0; 4];
    let mut hessian = [0.0; 6];
    for vertex in 0..5 {
        let threshold = 4_u8.saturating_sub(vertex as u8);
        let offset_lattice = rank.map(|axis_rank| i32::from(vertex > 0 && axis_rank >= threshold));
        let offset = std::array::from_fn::<_, 4, _>(|axis| {
            first[axis] - offset_lattice[axis] as f32 + vertex as f32 * UNSKEW
        });
        let attenuation = 0.5
            - offset
                .iter()
                .map(|component| component * component)
                .sum::<f32>();
        if attenuation <= 0.0 {
            continue;
        }
        let gradient = terrain_simplex_lattice_gradient_4d(
            key,
            std::array::from_fn(|axis| {
                lattice[axis]
                    .wrapping_add(offset_lattice[axis])
                    .wrapping_add(lattice_shift[axis])
            }),
        );
        let ramp = (0..4)
            .map(|axis| gradient[axis] * offset[axis])
            .sum::<f32>();
        let attenuation_squared = attenuation * attenuation;
        let attenuation_cubed = attenuation_squared * attenuation;
        let attenuation_fourth = attenuation_squared * attenuation_squared;
        value += attenuation_fourth * ramp;
        for axis in 0..4 {
            input_gradient[axis] +=
                attenuation_fourth * gradient[axis] - 8.0 * attenuation_cubed * ramp * offset[axis];
        }
        for (slot, (i, j)) in HESSIAN_AXES.into_iter().enumerate() {
            hessian[slot] += 48.0 * attenuation_squared * ramp * offset[i] * offset[j]
                - 8.0 * attenuation_cubed * (gradient[i] * offset[j] + gradient[j] * offset[i])
                - if i == j {
                    8.0 * attenuation_cubed * ramp
                } else {
                    0.0
                };
        }
    }

    (
        NORMALIZATION * value,
        input_gradient.map(|component| NORMALIZATION * component),
        hessian.map(|component| NORMALIZATION * component),
    )
}

fn terrain_simplex_lattice_gradient_4d(key: u32, lattice: [i32; 4]) -> [f32; 4] {
    let hash = hash32((0..4).fold(key, |key, axis| {
        key ^ (lattice[axis] as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[axis])
    }));
    let zero_axis = (hash & 3) as usize;
    let mut gradient = [0.0; 4];
    let mut sign_bit = 2;
    for (axis, component) in gradient.iter_mut().enumerate() {
        if axis != zero_axis {
            *component = if hash & (1 << sign_bit) == 0 {
                1.0
            } else {
                -1.0
            };
            sign_bit += 1;
        }
    }
    gradient
}

fn terrain_simplex_lattice_gradient(key: u32, x: i32, y: i32, horizontal_modes: i32) -> Vector {
    // x-y is the longitude axis of the triangular lattice. Wrapping only this
    // residue preserves the cylindrical seam without repeating latitude.
    let horizontal_lattice =
        (i64::from(x) - i64::from(y)).rem_euclid(2 * i64::from(horizontal_modes));
    let vertical_lattice = i64::from(x) + i64::from(y);
    let hash = hash32(
        key ^ (horizontal_lattice as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[0])
            ^ (vertical_lattice as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[1]),
    );
    let index = (hash % SIMPLEX_GRADIENT_DIRECTIONS.len() as u32) as usize;
    let (gradient_x, gradient_y) = SIMPLEX_GRADIENT_DIRECTIONS[index];
    Vector::new(gradient_x, gradient_y)
}

#[allow(clippy::too_many_arguments)]
fn terrain_fractal_noise_sample(
    world_geometry: WorldGeometry,
    match_seed: u64,
    noise_field: u32,
    position_x_m: f64,
    position_y_m: f64,
    mut wavelength_m: f64,
    octave_count: usize,
    persistence: f64,
    circle_octave_count: usize,
) -> ScalarNoiseSample {
    let mut value = 0.0;
    let mut gradient_x_per_m = 0.0;
    let mut gradient_y_per_m = 0.0;
    let mut amplitude = 1.0;
    let mut amplitude_sum = 0.0;
    for octave in 0..octave_count {
        let sample = hybrid_simplex_noise_sample_f64(
            world_geometry,
            noise_key(match_seed, noise_field, octave),
            position_x_m,
            position_y_m,
            wavelength_m,
            if octave < circle_octave_count {
                PeriodicNoiseBasis::LongitudeCircleSimplex4d
            } else {
                PeriodicNoiseBasis::LongitudePeriodicTriangularSimplex2d
            },
        );
        value += amplitude * sample.value;
        gradient_x_per_m += amplitude * sample.gradient_x_per_m;
        gradient_y_per_m += amplitude * sample.gradient_y_per_m;
        amplitude_sum += amplitude;
        amplitude *= persistence;
        wavelength_m *= 0.5;
    }
    ScalarNoiseSample {
        value: value / amplitude_sum,
        gradient_x_per_m: gradient_x_per_m / amplitude_sum,
        gradient_y_per_m: gradient_y_per_m / amplitude_sum,
    }
}

fn hybrid_simplex_noise_sample_f64(
    world_geometry: WorldGeometry,
    key: u32,
    position_x_m: f64,
    position_y_m: f64,
    wavelength_m: f64,
    basis: PeriodicNoiseBasis,
) -> ScalarNoiseSample {
    match basis {
        PeriodicNoiseBasis::LongitudePeriodicTriangularSimplex2d => {
            periodic_simplex_noise_sample_f64(
                world_geometry,
                key,
                position_x_m,
                position_y_m,
                wavelength_m,
            )
        }
        PeriodicNoiseBasis::LongitudeCircleSimplex4d => cylindrical_simplex_noise_sample_f64(
            world_geometry,
            key,
            position_x_m,
            position_y_m,
            wavelength_m,
        ),
    }
}

fn cylindrical_simplex_noise_sample_f64(
    world_geometry: WorldGeometry,
    key: u32,
    position_x_m: f64,
    position_y_m: f64,
    wavelength_m: f64,
) -> ScalarNoiseSample {
    const SKEW: f64 = 0.309_016_994_374_947_45;
    const UNSKEW: f64 = 0.138_196_601_125_010_5;
    // Keep synchronized with the cylindrical scale in `terrain_simplex_noise_4d`.
    const NORMALIZATION: f64 = 114.3;

    let width_m = f64::from(world_geometry.width_m() as f32);
    let angle_x = std::f64::consts::TAU * position_x_m.rem_euclid(width_m) / width_m;
    let (sin_x, cos_x) = (libm::sin(angle_x), libm::cos(angle_x));
    let circle_x = width_m / (std::f64::consts::TAU * wavelength_m);
    let linear_y = position_y_m / (std::f64::consts::SQRT_2 * wavelength_m);
    let point = [circle_x * cos_x, circle_x * sin_x, linear_y, linear_y + 0.5];
    let skew = point.iter().sum::<f64>() * SKEW;
    let lattice = point.map(|coordinate| f64::floor(coordinate + skew) as i64);
    let unskew = lattice.iter().sum::<i64>() as f64 * UNSKEW;
    let first =
        std::array::from_fn::<_, 4, _>(|axis| point[axis] - (lattice[axis] as f64 - unskew));
    let mut rank = [0_u8; 4];
    for first_axis in 0..4 {
        for second_axis in first_axis + 1..4 {
            if first[first_axis] > first[second_axis] {
                rank[first_axis] += 1;
            } else {
                rank[second_axis] += 1;
            }
        }
    }

    let mut value = 0.0;
    let mut input_gradient = [0.0; 4];
    for vertex in 0..5 {
        let threshold = 4_u8.saturating_sub(vertex as u8);
        let offset_lattice = rank.map(|axis_rank| i64::from(vertex > 0 && axis_rank >= threshold));
        let offset = std::array::from_fn::<_, 4, _>(|axis| {
            first[axis] - offset_lattice[axis] as f64 + vertex as f64 * UNSKEW
        });
        let attenuation = 0.5
            - offset
                .iter()
                .map(|component| component * component)
                .sum::<f64>();
        if attenuation <= 0.0 {
            continue;
        }
        let gradient = terrain_simplex_lattice_gradient_4d_f64(
            key,
            std::array::from_fn(|axis| lattice[axis] + offset_lattice[axis]),
        );
        let ramp = (0..4)
            .map(|axis| gradient[axis] * offset[axis])
            .sum::<f64>();
        let attenuation_squared = attenuation * attenuation;
        let attenuation_cubed = attenuation_squared * attenuation;
        let attenuation_fourth = attenuation_squared * attenuation_squared;
        value += attenuation_fourth * ramp;
        for axis in 0..4 {
            input_gradient[axis] +=
                attenuation_fourth * gradient[axis] - 8.0 * attenuation_cubed * ramp * offset[axis];
        }
    }

    ScalarNoiseSample {
        value: NORMALIZATION * value,
        gradient_x_per_m: NORMALIZATION * (-sin_x * input_gradient[0] + cos_x * input_gradient[1])
            / wavelength_m,
        gradient_y_per_m: NORMALIZATION * (input_gradient[2] + input_gradient[3])
            / (std::f64::consts::SQRT_2 * wavelength_m),
    }
}

fn terrain_simplex_lattice_gradient_4d_f64(key: u32, lattice: [i64; 4]) -> [f64; 4] {
    let hash = hash32((0..4).fold(key, |key, axis| {
        key ^ (lattice[axis] as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[axis])
    }));
    let zero_axis = (hash & 3) as usize;
    let mut gradient = [0.0; 4];
    let mut sign_bit = 2;
    for (axis, component) in gradient.iter_mut().enumerate() {
        if axis != zero_axis {
            *component = if hash & (1 << sign_bit) == 0 {
                1.0
            } else {
                -1.0
            };
            sign_bit += 1;
        }
    }
    gradient
}

fn periodic_simplex_noise_sample_f64(
    world_geometry: WorldGeometry,
    key: u32,
    position_x_m: f64,
    position_y_m: f64,
    wavelength_m: f64,
) -> ScalarNoiseSample {
    const SKEW: f64 = 0.366_025_403_784_438_65;
    const UNSKEW: f64 = 0.211_324_865_405_187_13;
    const NORMALIZATION: f64 = 70.0;

    let width_m = f64::from(world_geometry.width_m() as f32);
    let horizontal_modes = (width_m / (std::f64::consts::SQRT_2 * wavelength_m))
        .round()
        .clamp(1.0, i64::MAX as f64 / 4.0) as i64;
    let horizontal_phase = position_x_m.rem_euclid(width_m) * horizontal_modes as f64 / width_m;
    let vertical_phase = position_y_m / (std::f64::consts::SQRT_2 * wavelength_m);
    let scaled_x = horizontal_phase + vertical_phase;
    let scaled_y = -horizontal_phase + vertical_phase;
    let skew = (scaled_x + scaled_y) * SKEW;
    let cell_x = f64::floor(scaled_x + skew) as i64;
    let cell_y = f64::floor(scaled_y + skew) as i64;
    let unskew = (cell_x + cell_y) as f64 * UNSKEW;
    let first_offset_x = scaled_x - (cell_x as f64 - unskew);
    let first_offset_y = scaled_y - (cell_y as f64 - unskew);
    let (middle_x, middle_y) = if first_offset_x > first_offset_y {
        (1_i64, 0_i64)
    } else {
        (0_i64, 1_i64)
    };
    let middle_offset_x = first_offset_x - middle_x as f64 + UNSKEW;
    let middle_offset_y = first_offset_y - middle_y as f64 + UNSKEW;
    let last_offset_x = first_offset_x - (1.0 - 2.0 * UNSKEW);
    let last_offset_y = first_offset_y - (1.0 - 2.0 * UNSKEW);

    let mut value = 0.0;
    let mut gradient_scaled_x = 0.0;
    let mut gradient_scaled_y = 0.0;
    for (lattice_x, lattice_y, offset_x, offset_y) in [
        (cell_x, cell_y, first_offset_x, first_offset_y),
        (
            cell_x + middle_x,
            cell_y + middle_y,
            middle_offset_x,
            middle_offset_y,
        ),
        (cell_x + 1, cell_y + 1, last_offset_x, last_offset_y),
    ] {
        let attenuation = 0.5 - offset_x * offset_x - offset_y * offset_y;
        if attenuation <= 0.0 {
            continue;
        }
        let gradient =
            periodic_simplex_lattice_gradient_f64(key, lattice_x, lattice_y, horizontal_modes);
        let ramp = gradient.0 * offset_x + gradient.1 * offset_y;
        let attenuation_squared = attenuation * attenuation;
        let attenuation_cubed = attenuation_squared * attenuation;
        let attenuation_fourth = attenuation_squared * attenuation_squared;
        value += attenuation_fourth * ramp;
        gradient_scaled_x +=
            attenuation_fourth * gradient.0 - 8.0 * attenuation_cubed * ramp * offset_x;
        gradient_scaled_y +=
            attenuation_fourth * gradient.1 - 8.0 * attenuation_cubed * ramp * offset_y;
    }

    let horizontal_scale_per_m = horizontal_modes as f64 / width_m;
    let vertical_scale_per_m = 1.0 / (std::f64::consts::SQRT_2 * wavelength_m);
    ScalarNoiseSample {
        value: NORMALIZATION * value,
        gradient_x_per_m: NORMALIZATION
            * horizontal_scale_per_m
            * (gradient_scaled_x - gradient_scaled_y),
        gradient_y_per_m: NORMALIZATION
            * vertical_scale_per_m
            * (gradient_scaled_x + gradient_scaled_y),
    }
}

fn periodic_simplex_lattice_gradient_f64(
    key: u32,
    x: i64,
    y: i64,
    horizontal_modes: i64,
) -> (f64, f64) {
    let horizontal_lattice = (x - y).rem_euclid(2 * horizontal_modes);
    let vertical_lattice = x + y;
    let hash = hash32(
        key ^ (horizontal_lattice as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[0])
            ^ (vertical_lattice as u32).wrapping_mul(LATTICE_KEY_MULTIPLIERS[1]),
    );
    let index = (hash % SIMPLEX_GRADIENT_DIRECTIONS.len() as u32) as usize;
    let (gradient_x, gradient_y) = SIMPLEX_GRADIENT_DIRECTIONS[index];
    (f64::from(gradient_x), f64::from(gradient_y))
}

fn smoothstep(value: f64) -> f64 {
    value * value * (3.0 - 2.0 * value)
}

fn smoothstep_range(lower: f64, upper: f64, value: f64) -> f64 {
    smoothstep(((value - lower) / (upper - lower)).clamp(0.0, 1.0))
}

fn lerp(first: f64, second: f64, amount: f64) -> f64 {
    first + amount * (second - first)
}

pub fn procedural_unsheltered_wind_velocity_m_s(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> Vector {
    procedural_weather(world_geometry, match_seed, tick, position_m).wind_velocity_m_s
}

#[cfg(test)]
fn procedural_pressure_sample(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> PressureSample {
    let time = vector_field_time_coordinates(world_geometry, tick);
    procedural_pressure_sample_at_time(
        world_geometry,
        match_seed,
        time,
        position_m,
        WIND_BANDS.len(),
        seasonal_temperature_phase_factor(world_celestial_conditions(
            world_geometry,
            tick as f64 * TICK_SECONDS,
            position_m,
        )),
    )
}

fn procedural_pressure_sample_at_time(
    world_geometry: WorldGeometry,
    match_seed: u64,
    time: VectorFieldTimeCoordinates,
    position_m: Vector,
    band_count: usize,
    seasonal_phase_factor: f32,
) -> PressureSample {
    let latitude_degrees = field_latitude_degrees(world_geometry, position_m.y);
    let latitude_rad = latitude_degrees.to_radians();
    let midlatitude_sine = libm::sinf(2.0 * latitude_rad);
    let midlatitude = midlatitude_sine * midlatitude_sine;
    let latitude_gradient_degrees_per_m =
        field_latitude_gradient_degrees_per_m(world_geometry, position_m.y);
    let latitude_gradient_rad_per_m = latitude_gradient_degrees_per_m.to_radians();
    let midlatitude_gradient_per_m =
        2.0 * libm::sinf(4.0 * latitude_rad) * latitude_gradient_rad_per_m;
    let midlatitude_curvature_per_m2 = 8.0
        * libm::cosf(4.0 * latitude_rad)
        * latitude_gradient_rad_per_m
        * latitude_gradient_rad_per_m;
    // The resolved bands' seasonal variance factor, 1 − m·Λ·P, and its
    // meridional derivatives, from the slope and curvature of
    // `seasonal_latitude_factor`.
    let storm_phase = STORM_SEASONAL_MODULATION * seasonal_phase_factor;
    let seasonal_fraction = (latitude_degrees.abs() / 45.0).min(1.0);
    let hemisphere = if latitude_degrees < 0.0 { -1.0 } else { 1.0 };
    let seasonal_slope_per_m = latitude_gradient_degrees_per_m / 45.0;
    let storm_variance = 1.0 - storm_phase * seasonal_latitude_factor(latitude_degrees);
    let storm_variance_gradient_per_m =
        -storm_phase * 6.0 * seasonal_fraction * (1.0 - seasonal_fraction) * seasonal_slope_per_m;
    let storm_variance_curvature_per_m2 = if seasonal_fraction < 1.0 {
        -storm_phase
            * hemisphere
            * (6.0 - 12.0 * seasonal_fraction)
            * seasonal_slope_per_m
            * seasonal_slope_per_m
    } else {
        0.0
    };
    let mut potential_m2_s = 0.0_f32;
    let mut gradient_m_s = Vector::ZERO;
    let mut hessian_per_s = [0.0; 3];
    let mut climate_gradient_m_s = Vector::ZERO;
    let mut climate_hessian_per_s = [0.0; 3];
    let mut synoptic_gradient_m_s = Vector::ZERO;
    let mut sea_gradient_m_s = Vector::ZERO;
    let sea_band_weights = [
        sea_climate_band_weight(midlatitude),
        SEA_SYNOPTIC_WIND_SHARE,
        0.0,
    ];
    let mut surface_gust_signal = 0.0;
    for (band_index, band) in WIND_BANDS.into_iter().enumerate().take(band_count) {
        let (zonal_wavelength_m, meridional_wavelength_m) = if band.wavelength_m == 0.0 {
            (
                CLIMATE_PRESSURE_ZONAL_WAVELENGTH_M,
                CLIMATE_PRESSURE_MERIDIONAL_WORLD_FRACTION * (world_geometry.height_m() as f32),
            )
        } else {
            (band.wavelength_m, band.wavelength_m)
        };
        let unseasonal_variance_fraction =
            band.variance_fraction + band.midlatitude_variance_transfer * midlatitude;
        let transfer_gradient_per_m =
            band.midlatitude_variance_transfer * midlatitude_gradient_per_m;
        let variance_fraction = storm_variance * unseasonal_variance_fraction;
        let variance_fraction_gradient_per_m = storm_variance_gradient_per_m
            * unseasonal_variance_fraction
            + storm_variance * transfer_gradient_per_m;
        let variance_fraction_curvature_per_m2 = storm_variance_curvature_per_m2
            * unseasonal_variance_fraction
            + 2.0 * storm_variance_gradient_per_m * transfer_gradient_per_m
            + storm_variance * band.midlatitude_variance_transfer * midlatitude_curvature_per_m2;
        let variance_scale = f32::sqrt(variance_fraction);
        let variance_scale_gradient_per_m = 0.5 * variance_fraction_gradient_per_m / variance_scale;
        let zonal_aspect = 1.0 + (band.midlatitude_zonal_aspect - 1.0) * midlatitude;
        let zonal_aspect_gradient_per_m =
            (band.midlatitude_zonal_aspect - 1.0) * midlatitude_gradient_per_m;
        let zonal_aspect_curvature_per_m2 =
            (band.midlatitude_zonal_aspect - 1.0) * midlatitude_curvature_per_m2;
        let noise = spatiotemporal_pressure_noise_4d(
            world_geometry,
            noise_key(match_seed, PRESSURE_BAND_NOISE_FIELDS[band_index], 0),
            position_m,
            zonal_wavelength_m,
            meridional_wavelength_m,
            time.pressure[band_index],
            zonal_aspect,
            zonal_aspect_gradient_per_m,
            zonal_aspect_curvature_per_m2,
        );
        if band_index == WIND_BANDS.len() - 1 {
            // Keep synchronized with environment.wgsl, whose
            // SURFACE_GUST_MEAN_SIGNAL is this signal's measured mean.
            surface_gust_signal = smoothstep_range(0.05, 0.65, f64::from(noise.0)) as f32;
            continue;
        }
        let total_zonal_aspect = zonal_wavelength_m * zonal_aspect / meridional_wavelength_m;
        let total_zonal_aspect_gradient_per_m =
            zonal_wavelength_m * zonal_aspect_gradient_per_m / meridional_wavelength_m;
        let zonal_aspect_squared = total_zonal_aspect * total_zonal_aspect;
        let anisotropy_normalization = f32::sqrt(2.0 / (1.0 + 1.0 / zonal_aspect_squared));
        let anisotropy_normalization_gradient_per_m = anisotropy_normalization
            * total_zonal_aspect_gradient_per_m
            / (total_zonal_aspect * (zonal_aspect_squared + 1.0));
        let base_potential_scale_m2_s =
            PRESSURE_SIMPLEX_SCALE * WIND_WEIBULL_SCALE_M_S as f32 * meridional_wavelength_m;
        let potential_scale_m2_s =
            base_potential_scale_m2_s * variance_scale * anisotropy_normalization;
        let potential_scale_gradient_m_s = base_potential_scale_m2_s
            * (variance_scale_gradient_per_m * anisotropy_normalization
                + variance_scale * anisotropy_normalization_gradient_per_m);
        // The scale's relative gradient, the sum of its factors' logarithmic
        // derivatives, and that sum's own derivative.
        let relative_variance_gradient_per_m = variance_fraction_gradient_per_m / variance_fraction;
        let relative_variance_curvature_per_m2 =
            variance_fraction_curvature_per_m2 / variance_fraction;
        let relative_aspect_gradient_per_m = zonal_aspect_gradient_per_m / zonal_aspect;
        let relative_aspect_curvature_per_m2 = zonal_aspect_curvature_per_m2 / zonal_aspect;
        let aspect_weight = 1.0 / (zonal_aspect_squared + 1.0);
        let relative_scale_gradient_per_m =
            0.5 * relative_variance_gradient_per_m + relative_aspect_gradient_per_m * aspect_weight;
        let relative_scale_gradient_derivative_per_m2 = 0.5
            * (relative_variance_curvature_per_m2
                - relative_variance_gradient_per_m * relative_variance_gradient_per_m)
            + (relative_aspect_curvature_per_m2
                - relative_aspect_gradient_per_m * relative_aspect_gradient_per_m)
                * aspect_weight
            - 2.0 * zonal_aspect_squared * (relative_aspect_gradient_per_m * aspect_weight).powi(2);
        let potential_scale_curvature_per_s = potential_scale_m2_s
            * (relative_scale_gradient_per_m * relative_scale_gradient_per_m
                + relative_scale_gradient_derivative_per_m2);
        let band_gradient_m_s = potential_scale_m2_s * noise.1
            + Vector::new(0.0, potential_scale_gradient_m_s * noise.0);
        let [noise_xx, noise_xy, noise_yy] = noise.2;
        let band_hessian_per_s = [
            potential_scale_m2_s * noise_xx,
            potential_scale_m2_s * noise_xy + potential_scale_gradient_m_s * noise.1.x,
            potential_scale_m2_s * noise_yy
                + 2.0 * potential_scale_gradient_m_s * noise.1.y
                + potential_scale_curvature_per_s * noise.0,
        ];
        for (total, band) in hessian_per_s.iter_mut().zip(band_hessian_per_s) {
            *total += band;
        }
        potential_m2_s += potential_scale_m2_s * noise.0;
        if band_index == 0 {
            climate_gradient_m_s = band_gradient_m_s;
            climate_hessian_per_s = band_hessian_per_s;
        }
        gradient_m_s += band_gradient_m_s;
        synoptic_gradient_m_s += band.synoptic_coupling * band_gradient_m_s;
        sea_gradient_m_s += sea_band_weights[band_index] * band_gradient_m_s;
    }
    // NOAA's idealized global circulation has an equatorial low, subtropical
    // highs near 30°, subpolar lows near 60°, and polar highs. Scaling potential
    // with world height keeps the climatological wind gradient fixed as geometry
    // changes; evolving seeded noise breaks up the belts.
    let zonal_phase = 6.0 * latitude_rad;
    let zonal_potential_scale_m2_s = PLANETARY_ZONAL_WIND_PEAK_M_S
        * (world_geometry.height_m() as f32)
        / (6.0 * std::f32::consts::PI);
    let zonal_potential_m2_s = -zonal_potential_scale_m2_s * libm::cosf(zonal_phase);
    let zonal_gradient_m_s =
        Vector::new(0.0, PLANETARY_ZONAL_WIND_PEAK_M_S * libm::sinf(zonal_phase));
    potential_m2_s += zonal_potential_m2_s;
    gradient_m_s += zonal_gradient_m_s;
    climate_gradient_m_s += zonal_gradient_m_s;
    let zonal_hessian_yy_per_s =
        6.0 * PLANETARY_ZONAL_WIND_PEAK_M_S * libm::cosf(zonal_phase) * latitude_gradient_rad_per_m;
    hessian_per_s[2] += zonal_hessian_yy_per_s;
    climate_hessian_per_s[2] += zonal_hessian_yy_per_s;
    synoptic_gradient_m_s += zonal_gradient_m_s;
    sea_gradient_m_s += zonal_gradient_m_s;
    PressureSample {
        potential_m2_s: f64::from(potential_m2_s),
        gradient_m_s,
        hessian_per_s,
        climate_gradient_m_s,
        climate_hessian_per_s,
        synoptic_gradient_m_s,
        sea_gradient_m_s,
        surface_gust_signal,
    }
}

/// The climate band's weight in the wind that raises the sea
/// (`SEA_SYNOPTIC_WIND_SHARE`), where `midlatitude` is sin²(2 latitude).
fn sea_climate_band_weight(midlatitude: f32) -> f32 {
    let [climate, synoptic, local] = [0, 1, 2].map(|band: usize| {
        let band = WIND_BANDS[band];
        band.variance_fraction + band.midlatitude_variance_transfer * midlatitude
    });
    let given_up = (1.0 - SEA_SYNOPTIC_WIND_SHARE * SEA_SYNOPTIC_WIND_SHARE) * synoptic + local;
    f32::sqrt(1.0 + given_up / (CLIMATE_BAND_RELATIVE_ENERGY * climate))
}

fn noise_time_coordinate_interpolated(
    tick: u64,
    tick_fraction: f32,
    evolution_speed_m_s: f32,
    wavelength_m: f32,
) -> f64 {
    // Compromise: the clock wraps every 2^48 ticks, some 150 000 years, so
    // the tick stays exact in f64 and `NoiseTime`'s offsets stay precise.
    let tick = tick % (1 << 48);
    (tick as f64 + f64::from(tick_fraction)) * TICK_SECONDS * f64::from(evolution_speed_m_s)
        / f64::from(wavelength_m)
}

fn land_sheltered_wind(
    world_geometry: WorldGeometry,
    match_seed: u64,
    position_m: Vector,
    open_wind: Vector,
) -> Vector {
    let speed_m_s = open_wind.length();
    if speed_m_s == 0.0 {
        return open_wind;
    }
    let upwind = -open_wind / speed_m_s;
    let mut shelter: f32 = 0.0;
    for distance_m in LAND_WIND_SAMPLE_DISTANCES_M {
        let elevation_m = broad_landform_elevation_m(
            world_geometry,
            match_seed,
            position_m + distance_m * upwind,
        );
        let obstruction = (elevation_m / LAND_WIND_FULL_OBSTRUCTION_HEIGHT_M).clamp(0.0, 1.0);
        let recovery = 1.0 / (1.0 + distance_m / LAND_WIND_RECOVERY_DISTANCE_M);
        shelter = shelter.max(obstruction * recovery);
    }
    open_wind * (1.0 - LAND_WIND_MAX_SPEED_REDUCTION * shelter)
}

// lowbias32 by Chris Wellons (github.com/skeeto/hash-prospector, public
// domain): a 32-bit integer hash with low avalanche bias, as WGSL has no 64-bit
// integers. Keep synchronized with `hash32` in
// `crates/browser/src/shader/components/noise.wgsl`.
fn hash32(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    value
}

// xxHash32's odd primes PRIME32_1 to PRIME32_4. A lattice point's hash input
// XORs one product per lattice axis into its noise key.
const LATTICE_KEY_MULTIPLIERS: [u32; 4] = [0x9e37_79b1, 0x85eb_ca77, 0xc2b2_ae3d, 0x27d4_eb2f];

// Field octaves are the streams `16 * field + octave`, so every pair has its own
// key. Spreading the stream by xxHash32's PRIME32_5 before mixing in the seed
// keeps seeds that differ in a few low bits from exchanging octave lattices.
// Keep synchronized with `noise_key` in
// `crates/browser/src/shader/components/noise.wgsl`.
fn noise_key(match_seed: u64, noise_field: u32, octave: usize) -> u32 {
    debug_assert!(octave < 16);
    let stream = (16 * noise_field + octave as u32).wrapping_mul(0x1656_67b1);
    hash32((match_seed >> 32) as u32 ^ hash32(match_seed as u32 ^ stream))
}

fn hash_unit(value: u64) -> f64 {
    let hash = wind_hash(value);
    ((hash >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
}

fn wind_hash(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    value
}

pub mod angle_canvas;
pub mod brig;
pub mod controller;
mod damage;
pub use damage::{HullPart, SAFE_COLLISION_IMPULSE_N_S, hull_damage};
pub mod prize;
pub mod sailor_trial;

pub fn sailor_targets(
    parameters: BoatParameters,
    motion: BoatMotion,
    environment: Environment,
    intent: MotionIntent,
) -> simulation::SurfaceTargets {
    controller::Controller::production()
        .orders_for(parameters, motion, environment, intent)
        .surfaces()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// References: dry-adiabatic ascent to saturation, then fourth-order
    /// Runge–Kutta along the pseudo-adiabat dT/dp = (R_d·T + L_v·r_s) /
    /// (c_p + L_v²·r_s·ε / (R_d·T²)) / p, the lapse rate MetPy's `moist_lapse`
    /// integrates, with Bolton's (1980) saturation over water.
    #[test]
    fn surface_parcel_follows_the_pseudo_adiabat_to_500_hpa() {
        // Surface temperature, relative humidity and pressure; the reference
        // condensation pressure and temperature at 500 hPa.
        for (temperature_c, humidity, pressure_hpa, condensation_hpa, parcel_c) in [
            (30.0, 0.8, 1010.0, 955.6, 2.66),
            (20.0, 0.9, 1013.25, 988.2, -11.35),
            (10.0, 0.7, 1000.0, 923.7, -30.34),
            (25.0, 1.0, 1005.0, 1005.0, -0.34),
            (0.0, 0.8, 1013.25, 966.4, -43.77),
        ] {
            let (parcel, condensation) =
                surface_parcel_at_500_hpa(temperature_c, humidity, pressure_hpa);
            assert!(
                (parcel - parcel_c).abs() < 0.5,
                "{temperature_c} °C: parcel {parcel} °C, reference {parcel_c}"
            );
            assert!(
                (condensation - condensation_hpa).abs() < 3.0,
                "{temperature_c} °C: condensation {condensation} hPa, reference {condensation_hpa}"
            );
        }
    }

    #[test]
    fn elevated_cloud_layers_see_the_sun_below_the_surface_horizon() {
        let world = WorldGeometry::default();

        assert_eq!(
            celestial_disc_visibility_at_height(world, 0.0, -0.20, SUN_ANGULAR_RADIUS_RAD as f32,),
            0.0,
        );
        assert_eq!(
            celestial_disc_visibility_at_height(world, 900.0, -0.20, SUN_ANGULAR_RADIUS_RAD as f32,),
            1.0,
        );
        assert_eq!(
            celestial_disc_visibility_at_height(world, 900.0, -0.50, SUN_ANGULAR_RADIUS_RAD as f32,),
            0.0,
        );
        assert_eq!(
            celestial_disc_visibility_at_height(
                world,
                3_600.0,
                -0.50,
                SUN_ANGULAR_RADIUS_RAD as f32,
            ),
            1.0,
        );
    }

    #[test]
    fn partial_solar_disc_uses_a_ray_that_clears_the_planet() {
        let world = WorldGeometry::default();
        let height_m = 900.0;
        let world_radius_m = (world.width_m() as f32) / std::f32::consts::TAU;
        let observer_radius_m = world_radius_m + height_m;
        let horizon_z = -(1.0 - (world_radius_m / observer_radius_m).powi(2)).sqrt();
        let center_z = horizon_z - 0.5 * SUN_ANGULAR_RADIUS_RAD as f32;

        let sampled_z = celestial_visible_disc_sample_direction_z_at_height(
            world,
            height_m,
            center_z,
            SUN_ANGULAR_RADIUS_RAD as f32,
        );
        let closest_ray_radius_m = observer_radius_m * (1.0 - sampled_z * sampled_z).sqrt();

        assert!(sampled_z > horizon_z, "{sampled_z} <= {horizon_z}");
        assert!(closest_ray_radius_m >= world_radius_m);
    }

    fn procedural_match_environment(match_seed: u64, tick: u64, position_m: Vector) -> Environment {
        super::procedural_match_environment(
            WorldGeometry::default(),
            match_seed,
            tick,
            position_m.as_dvec2(),
            0.0,
        )
    }

    fn procedural_terrain_elevation_m(match_seed: u64, position_m: Vector) -> f32 {
        super::procedural_terrain_elevation_m(WorldGeometry::default(), match_seed, position_m)
    }

    fn procedural_unsheltered_wind_velocity_m_s(
        match_seed: u64,
        tick: u64,
        position_m: Vector,
    ) -> Vector {
        super::procedural_unsheltered_wind_velocity_m_s(
            WorldGeometry::default(),
            match_seed,
            tick,
            position_m,
        )
    }

    #[test]
    fn render_clock_environment_matches_the_integer_simulation_clock() {
        let world = WorldGeometry::default();
        let position = Vector::new(123.0, -456.0);
        let tick = 12_345;

        assert_eq!(
            procedural_world_environment(world, 42, tick, position),
            procedural_world_environment_interpolated(world, 42, tick, 0.0, position),
        );
    }

    #[test]
    fn render_clock_uses_exact_sixtieths_after_one_year() {
        let world = WorldGeometry::default();
        let position = Vector::new(123.0, -456.0);
        let seconds = 365_u64 * 86_400;
        let tick = seconds * 60;
        let rendered = procedural_world_environment_interpolated(world, 42, tick, 0.0, position);

        assert_eq!(
            rendered.celestial,
            world_celestial_conditions(world, seconds as f64, position),
        );
    }

    #[test]
    fn only_climate_pressure_evolution_scales_with_world_height() {
        let tick = 12_345_678;
        let reference = WorldGeometry::new(32_000.0, 24_000.0).unwrap();
        let wider = WorldGeometry::new(256_000.0, 24_000.0).unwrap();
        let taller = WorldGeometry::new(32_000.0, 192_000.0).unwrap();

        let reference = vector_field_time_coordinates(reference, tick).pressure;
        let wider = vector_field_time_coordinates(wider, tick).pressure;
        let taller = vector_field_time_coordinates(taller, tick).pressure;

        assert_eq!(reference, wider);
        assert_ne!(reference[0], taller[0]);
        assert_eq!(reference[1..], taller[1..]);
    }

    #[test]
    fn midlatitude_pressure_systems_are_zonally_elongated() {
        let world = WorldGeometry::default();
        let center = Vector::new(1_234.0, 0.25 * (world.height_m() as f32));
        let separation_m = 2_400.0;
        let offsets = [
            Vector::ZERO,
            Vector::new(separation_m, 0.0),
            Vector::new(0.0, separation_m),
        ];
        let mut sums = [0.0; 3];
        let mut square_sums = [0.0; 3];
        let mut product_sums = [0.0; 2];
        let sample_count = 4_096;

        for seed in 0..sample_count {
            let pressures = offsets.map(|offset| {
                procedural_pressure_sample(world, seed, 1_234_567, center + offset).potential_m2_s
            });
            for index in 0..pressures.len() {
                sums[index] += pressures[index];
                square_sums[index] += pressures[index] * pressures[index];
            }
            product_sums[0] += pressures[0] * pressures[1];
            product_sums[1] += pressures[0] * pressures[2];
        }

        let count = sample_count as f64;
        let variances = [0, 1, 2].map(|index| {
            square_sums[index] / count - (sums[index] / count) * (sums[index] / count)
        });
        let correlations = [1, 2].map(|index| {
            let covariance =
                product_sums[index - 1] / count - sums[0] * sums[index] / (count * count);
            covariance / f64::sqrt(variances[0] * variances[index])
        });

        assert!(
            correlations[0] > correlations[1],
            "east correlation {}, north correlation {}",
            correlations[0],
            correlations[1],
        );
    }

    #[test]
    fn midlatitude_pressure_shape_preserves_transient_gradient_energy() {
        let world = WorldGeometry::default();
        let position_m = Vector::new(1_234.0, 0.25 * (world.height_m() as f32));
        let sample_count = 32_768;
        let mut gradient_sum = Vector::ZERO;
        let mut gradient_square_sum = 0.0;

        for seed in 0..sample_count {
            // Through the year, whose seasons redistribute the energy.
            let tick = (seed as f64 / sample_count as f64
                * WORLD_YEAR_DAYS
                * WORLD_DAY_SECONDS
                * TICKS_PER_SECOND as f64) as u64;
            let gradient = procedural_pressure_sample(world, seed, tick, position_m).gradient_m_s;
            gradient_sum += gradient;
            gradient_square_sum += gradient.dot(gradient);
        }

        let count = sample_count as f32;
        let mean_gradient = gradient_sum / count;
        let transient_gradient_energy =
            gradient_square_sum / count - mean_gradient.dot(mean_gradient);
        assert!(
            (70.0..=90.0).contains(&transient_gradient_energy),
            "transient gradient energy {transient_gradient_energy}",
        );
    }

    /// `STORM_SEASONAL_MODULATION` is the relative half swing, between the
    /// seasonal extremes, of the 700 hPa climatology's mean squared meridional
    /// gradient over a hemisphere.
    #[test]
    fn storm_seasonal_modulation_follows_the_700_hpa_climatology() {
        let count = 900;
        let (mut mean_square, mut mean_range, mut range_square) = (0.0, 0.0, 0.0);
        for index in 0..count {
            let latitude_degrees = (index as f32 + 0.5) * 90.0 / count as f32;
            let weight = f64::from(libm::cosf(latitude_degrees.to_radians()));
            let [mean_slope, range_slope] = [
                AIR_TEMPERATURE_700_HPA_ANNUAL_MEAN_C,
                AIR_TEMPERATURE_700_HPA_SEASONAL_RANGE_C,
            ]
            .map(|knots| f64::from(climate_latitude_curve(knots, latitude_degrees).1));
            mean_square += weight * mean_slope * mean_slope;
            mean_range += weight * mean_slope * range_slope;
            range_square += weight * range_slope * range_slope;
        }
        let modulation = -mean_range / (mean_square + range_square / 4.0);
        assert!(
            (modulation - f64::from(STORM_SEASONAL_MODULATION)).abs() < 0.005,
            "m {modulation}",
        );
    }

    #[test]
    fn hash32_matches_the_published_lowbias32_reference() {
        // Printed by the C implementation in the hash-prospector README.
        for (input, expected) in [
            (0x0000_0000, 0x0000_0000),
            (0x0000_0001, 0x6889_90c0),
            (0x0000_0002, 0xd113_2181),
            (0x0000_5eed, 0x247a_23f6),
            (0x9e37_79b9, 0x01fc_e552),
            (0xdead_beef, 0xe628_c683),
            (0xffff_ffff, 0x6768_824a),
        ] {
            assert_eq!(hash32(input), expected, "{input:#x}");
        }
    }

    fn test_noise_keys() -> Vec<u32> {
        (0..4_u64)
            .flat_map(|seed| {
                [TERRAIN_CLUSTER_NOISE_FIELD, WATER_VAPOR_NOISE_FIELD]
                    .map(|field| noise_key(seed, field, 2))
            })
            .collect()
    }

    // Lags along each lattice axis and diagonal, from adjacent points to beyond
    // any rendered window.
    fn test_lattice_lags() -> impl Iterator<Item = i32> {
        [3].into_iter().chain((0..=20).map(|power| 1 << power))
    }

    // Tolerances are five standard errors of independent uniform gradients, and
    // chi-square values with a 1e-6 tail probability.
    #[test]
    fn triangular_lattice_gradients_are_uniform_and_independent() {
        let horizontal_modes = 1 << 28;
        let gradient =
            |key, (x, y): (i32, i32)| terrain_simplex_lattice_gradient(key, x, y, horizontal_modes);
        let points: Vec<_> = test_noise_keys()
            .into_iter()
            .flat_map(|key| {
                (0..1024)
                    .map(move |index| (key, (37 * (index % 32) - 600, 101 * (index / 32) - 1600)))
            })
            .collect();
        let mut counts = [0.0; 24];
        for &(key, point) in &points {
            let direction = gradient(key, point);
            counts[SIMPLEX_GRADIENT_DIRECTIONS
                .iter()
                .position(|&(x, y)| Vector::new(x, y) == direction)
                .unwrap()] += 1.0;
        }
        let expected = points.len() as f64 / 24.0;
        let chi_square = counts
            .iter()
            .map(|count| (count - expected).powi(2) / expected)
            .sum::<f64>();
        assert!(chi_square < 71.0, "chi-square {chi_square}");

        let tolerance = 5.0 * (0.5 / points.len() as f64).sqrt();
        for (step_x, step_y) in [(1, 0), (0, 1), (1, 1), (1, -1)] {
            for lag in test_lattice_lags() {
                let correlation = points
                    .iter()
                    .map(|&(key, (x, y))| {
                        f64::from(
                            gradient(key, (x, y))
                                .dot(gradient(key, (x + lag * step_x, y + lag * step_y))),
                        )
                    })
                    .sum::<f64>()
                    / points.len() as f64;
                assert!(
                    correlation.abs() < tolerance,
                    "({step_x}, {step_y}) x {lag}: {correlation}"
                );
            }
        }
    }

    #[test]
    fn four_dimensional_lattice_gradients_are_uniform_and_independent() {
        let points: Vec<_> = test_noise_keys()
            .into_iter()
            .flat_map(|key| {
                (0..512).map(move |index: i32| {
                    (
                        key,
                        [
                            97 * (index % 8) - 300,
                            89 * (index / 8 % 8),
                            -83 * (index / 64),
                            7 * index,
                        ],
                    )
                })
            })
            .collect();
        let mut counts = [0.0; 32];
        for &(key, point) in &points {
            let gradient = terrain_simplex_lattice_gradient_4d(key, point);
            let zero_axis = gradient
                .iter()
                .position(|&component| component == 0.0)
                .unwrap();
            let signs = gradient
                .iter()
                .filter(|&&component| component != 0.0)
                .fold(0, |signs, &component| {
                    2 * signs + usize::from(component < 0.0)
                });
            counts[8 * zero_axis + signs] += 1.0;
        }
        let expected = points.len() as f64 / 32.0;
        let chi_square = counts
            .iter()
            .map(|count| (count - expected).powi(2) / expected)
            .sum::<f64>();
        assert!(chi_square < 84.0, "chi-square {chi_square}");

        // Two independent gradients share two or three nonzero axes, so their
        // dot product has variance 2.25.
        let tolerance = 5.0 * (2.25 / points.len() as f64).sqrt();
        let mut steps = vec![[1; 4]];
        for first in 0..4 {
            steps.push(std::array::from_fn(|axis| i32::from(axis == first)));
            for second in first + 1..4 {
                for sign in [1, -1] {
                    steps.push(std::array::from_fn(|axis| {
                        i32::from(axis == first) + sign * i32::from(axis == second)
                    }));
                }
            }
        }
        for step in steps {
            for lag in test_lattice_lags() {
                let correlation = points
                    .iter()
                    .map(|&(key, point)| {
                        let first = terrain_simplex_lattice_gradient_4d(key, point);
                        let second = terrain_simplex_lattice_gradient_4d(
                            key,
                            std::array::from_fn(|axis| point[axis] + lag * step[axis]),
                        );
                        (0..4)
                            .map(|axis| f64::from(first[axis] * second[axis]))
                            .sum::<f64>()
                    })
                    .sum::<f64>()
                    / points.len() as f64;
                assert!(
                    correlation.abs() < tolerance,
                    "{step:?} x {lag}: {correlation}"
                );
            }
        }
    }

    #[test]
    fn cylindrical_noise_gradient_matches_finite_difference() {
        let epsilon_m = 0.01;
        for world in [
            WorldGeometry::new(8_000.0, 256_000.0).unwrap(),
            WorldGeometry::new(80_000.0, 40_000.0).unwrap(),
            WorldGeometry::new(256_000.0, 8_000.0).unwrap(),
        ] {
            let half_width = f64::from(world.width_m() as f32) / 2.0;
            let half_height = f64::from(world.height_m() as f32) / 2.0;
            for (x, y) in [
                (-half_width, 0.173 * half_height),
                (0.291 * half_width, -half_height),
                (-half_width, -half_height),
            ] {
                let sample = cylindrical_simplex_noise_sample_f64(world, 0x5eed_cafe, x, y, 8192.0);
                let x_low = cylindrical_simplex_noise_sample_f64(
                    world,
                    0x5eed_cafe,
                    x - epsilon_m,
                    y,
                    8192.0,
                )
                .value;
                let x_high = cylindrical_simplex_noise_sample_f64(
                    world,
                    0x5eed_cafe,
                    x + epsilon_m,
                    y,
                    8192.0,
                )
                .value;
                let y_low = cylindrical_simplex_noise_sample_f64(
                    world,
                    0x5eed_cafe,
                    x,
                    y - epsilon_m,
                    8192.0,
                )
                .value;
                let y_high = cylindrical_simplex_noise_sample_f64(
                    world,
                    0x5eed_cafe,
                    x,
                    y + epsilon_m,
                    8192.0,
                )
                .value;
                assert!(
                    ((x_high - x_low) / (2.0 * epsilon_m) - sample.gradient_x_per_m).abs() < 1.0e-8,
                    "x={x} y={y}: finite difference {}, analytic {}",
                    (x_high - x_low) / (2.0 * epsilon_m),
                    sample.gradient_x_per_m,
                );
                assert!(
                    ((y_high - y_low) / (2.0 * epsilon_m) - sample.gradient_y_per_m).abs() < 1.0e-8,
                    "x={x} y={y}: finite difference {}, analytic {}",
                    (y_high - y_low) / (2.0 * epsilon_m),
                    sample.gradient_y_per_m,
                );
            }
        }
    }

    #[test]
    fn cylindrical_noise_is_continuous_across_simplex_boundaries() {
        let world = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
        let wavelength_m = 64.0;
        let step_m = 1.0e-3;
        let mut largest_excess: f64 = 0.0;
        for seed in 0..8_u32 {
            let (start_x, start_y) = (1_234.5 + 97.0 * seed as f64, -873.25 * seed as f64);
            let mut previous =
                cylindrical_simplex_noise_sample_f64(world, seed, start_x, start_y, wavelength_m);
            for step in 1..200_000 {
                let distance_m = step as f64 * step_m;
                let sample = cylindrical_simplex_noise_sample_f64(
                    world,
                    seed,
                    start_x + 0.6 * distance_m,
                    start_y + 0.8 * distance_m,
                    wavelength_m,
                );
                let slope = 0.6 * (sample.gradient_x_per_m + previous.gradient_x_per_m) / 2.0
                    + 0.8 * (sample.gradient_y_per_m + previous.gradient_y_per_m) / 2.0;
                largest_excess =
                    largest_excess.max((sample.value - previous.value - slope * step_m).abs());
                previous = sample;
            }
        }
        assert!(largest_excess < 1.0e-6, "value jump {largest_excess}");
    }

    #[test]
    fn weather_noise_is_continuous_across_simplex_boundaries() {
        let direction = [0.5_f32, -0.3, 0.7, 0.4];
        let step = 1.0e-3_f32;
        let mut largest_excess: f32 = 0.0;
        for seed in 0..8_u32 {
            let start = [3.1 * seed as f32, 17.3, -5.2 * seed as f32, 0.37];
            let point = |index: u32| {
                std::array::from_fn(|axis| start[axis] + direction[axis] * step * index as f32)
            };
            let mut previous = simplex_noise_sample_4d(seed, point(0), [0; 4]);
            for index in 1..20_000 {
                let sample = simplex_noise_sample_4d(seed, point(index), [0; 4]);
                let slope = (0..4)
                    .map(|axis| direction[axis] * (sample.1[axis] + previous.1[axis]) / 2.0)
                    .sum::<f32>();
                largest_excess = largest_excess.max((sample.0 - previous.0 - slope * step).abs());
                previous = sample;
            }
        }
        assert!(largest_excess < 2.0e-4, "value jump {largest_excess}");
    }

    #[test]
    fn cylindrical_noise_keeps_local_gradient_scale_across_world_sizes() {
        let wavelength_m = 8192.0;
        let mut scaled_rms = Vec::new();
        for world in [
            WorldGeometry::new(8_000.0, 256_000.0).unwrap(),
            WorldGeometry::new(80_000.0, 40_000.0).unwrap(),
            WorldGeometry::new(256_000.0, 8_000.0).unwrap(),
        ] {
            let mut square_sum = 0.0;
            for x_index in 0..16 {
                for y_index in 0..16 {
                    let x = f64::from(world.width_m() as f32) * (x_index as f64 + 0.37) / 16.0;
                    let y = f64::from(world.height_m() as f32) * (y_index as f64 + 0.61) / 16.0;
                    let sample = cylindrical_simplex_noise_sample_f64(
                        world,
                        0x5eed_cafe ^ (x_index * 16 + y_index) as u32,
                        x,
                        y,
                        wavelength_m,
                    );
                    square_sum += sample.gradient_x_per_m * sample.gradient_x_per_m
                        + sample.gradient_y_per_m * sample.gradient_y_per_m;
                }
            }
            scaled_rms.push(wavelength_m * f64::sqrt(square_sum / 256.0));
        }
        let minimum = scaled_rms.iter().copied().fold(f64::INFINITY, f64::min);
        let maximum = scaled_rms.iter().copied().fold(0.0, f64::max);
        assert!(maximum / minimum < 1.35, "{scaled_rms:?}");
    }

    #[test]
    fn portable_cylindrical_noise_tracks_double_precision_reference() {
        for world in [
            WorldGeometry::new(8_000.0, 256_000.0).unwrap(),
            WorldGeometry::new(80_000.0, 40_000.0).unwrap(),
            WorldGeometry::new(256_000.0, 8_000.0).unwrap(),
        ] {
            for position_m in [
                Vector::new(13.25, -7.5),
                Vector::new(
                    0.173 * (world.width_m() as f32),
                    -0.291 * (world.height_m() as f32),
                ),
            ] {
                let portable = terrain_simplex_noise_4d(
                    world,
                    0x5eed_cafe,
                    position_m,
                    longitude_sin_cos(world, position_m.x),
                    8192.0,
                );
                let reference = cylindrical_simplex_noise_sample_f64(
                    world,
                    0x5eed_cafe,
                    f64::from(position_m.x),
                    f64::from(position_m.y),
                    8192.0,
                );
                assert!((f64::from(portable.0) - reference.value).abs() < 2.0e-4);
                assert!((f64::from(portable.1.x) - reference.gradient_x_per_m).abs() < 2.0e-7);
                assert!((f64::from(portable.1.y) - reference.gradient_y_per_m).abs() < 2.0e-7);
            }
        }
    }

    #[test]
    fn open_wind_has_uniform_direction_and_weibull_speed() {
        const SAMPLE_COUNT: usize = 65_536;
        let mut quadrant_counts = [0; 4];
        let mut speed_bins = [0; 31];
        let mut speed_sum = 0.0;
        let mut x_square_sum = 0.0;
        let mut y_square_sum = 0.0;
        let mut cross_sum = 0.0;
        let mut maximum_speed: f32 = 0.0;
        let mut speeds = Vec::with_capacity(SAMPLE_COUNT);

        for seed in 0..SAMPLE_COUNT as u64 {
            let velocity =
                procedural_unsheltered_wind_velocity_m_s(seed, 12_345, Vector::new(12.0, -7.0));
            let quadrant = match (velocity.x >= 0.0, velocity.y >= 0.0) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            quadrant_counts[quadrant] += 1;
            let speed = velocity.length();
            speed_bins[(speed.floor() as usize).min(speed_bins.len() - 1)] += 1;
            speed_sum += speed;
            x_square_sum += velocity.x * velocity.x;
            y_square_sum += velocity.y * velocity.y;
            cross_sum += velocity.x * velocity.y;
            maximum_speed = maximum_speed.max(speed);
            speeds.push(speed);
        }

        for count in quadrant_counts {
            assert!(count > SAMPLE_COUNT / 8);
        }
        let mean_speed = speed_sum / SAMPLE_COUNT as f32;
        assert!((7.6..=8.4).contains(&mean_speed), "mean speed {mean_speed}");
        assert!(
            (38.0..=43.0).contains(&(x_square_sum / SAMPLE_COUNT as f32)),
            "x variance {}",
            x_square_sum / SAMPLE_COUNT as f32,
        );
        assert!(
            (38.0..=43.0).contains(&(y_square_sum / SAMPLE_COUNT as f32)),
            "y variance {}",
            y_square_sum / SAMPLE_COUNT as f32,
        );
        assert!(
            (cross_sum / SAMPLE_COUNT as f32).abs() < 1.0,
            "cross covariance {}",
            cross_sum / SAMPLE_COUNT as f32,
        );
        // A Weibull within this test's mean band and shape band peaks at
        // 4.3–5.9 m/s.
        let mode_bin = speed_bins
            .iter()
            .enumerate()
            .max_by_key(|(_, count)| *count)
            .unwrap()
            .0;
        assert!((4..=6).contains(&mode_bin), "mode bin {mode_bin}");
        assert!(speed_bins[0] > 0);
        assert!(speed_bins[6] > speed_bins[12]);
        assert!(speed_bins[12] > speed_bins[18]);
        assert!(maximum_speed > 25.0);
        // The tail against the median pins the Weibull shape: these bands
        // hold k between about 1.55 and 1.78.
        speeds.sort_by(f32::total_cmp);
        let quantile = |q: f32| speeds[(q * (SAMPLE_COUNT - 1) as f32) as usize];
        let median = quantile(0.5);
        let q90_ratio = quantile(0.9) / median;
        let q99_ratio = quantile(0.99) / median;
        assert!(
            (1.95..=2.2).contains(&q90_ratio),
            "q90 / median {q90_ratio}"
        );
        assert!((2.9..=3.4).contains(&q99_ratio), "q99 / median {q99_ratio}");
    }

    /// The resolved surface wind's convergence and strain against central
    /// differences of the wind, across both hemispheres, at an ordinary clock
    /// and some 2400 years on, where the pressure noise's time lattice is far
    /// from the origin. The pole folds are left out: latitude's gradient
    /// reverses there, so the wind has a kink that differences straddle.
    #[test]
    fn resolved_wind_gradient_matches_central_differences_of_the_wind() {
        let world = WorldGeometry::default();
        let step_m = 2.0;
        for tick in [1_234_567, (7.5e10 * TICKS_PER_SECOND as f64) as u64] {
            let time = vector_field_time_coordinates(world, tick);
            let seasonal_phase_factor = seasonal_temperature_phase_factor(
                world_celestial_conditions(world, tick as f64 * TICK_SECONDS, Vector::ZERO),
            );
            let wind_m_s = |match_seed, position_m: Vector| {
                wind_from_pressure_gradient(
                    procedural_pressure_sample_at_time(
                        world,
                        match_seed,
                        time,
                        position_m,
                        WIND_BANDS.len(),
                        seasonal_phase_factor,
                    )
                    .gradient_m_s
                        / PRESSURE_WIND_SCALE_M_S_PER_HPA_PER_M,
                    field_latitude_degrees(world, position_m.y),
                )
            };
            let mut samples = Vec::new();
            for index in 0..600 {
                let match_seed = 0x5eed + (index % 24) * 7919;
                let position_m = Vector::new(
                    ((index as f32 * 0.618_034).fract() - 0.5) * world.width_m() as f32,
                    ((index as f32 * 0.414_214).fract() - 0.5) * 0.98 * world.height_m() as f32,
                );
                let primary = procedural_atmosphere_primary(world, match_seed, tick, position_m);
                let difference = |offset_m: Vector| {
                    (wind_m_s(match_seed, position_m + offset_m)
                        - wind_m_s(match_seed, position_m - offset_m))
                        / (2.0 * step_m)
                };
                let along_x = difference(Vector::new(step_m, 0.0));
                let along_y = difference(Vector::new(0.0, step_m));
                samples.push((
                    position_m,
                    [
                        primary.surface_wind_convergence_per_s,
                        primary.surface_wind_strain_per_s,
                    ],
                    [
                        -(along_x.x + along_y.y),
                        libm::hypotf(along_x.x - along_y.y, along_y.x + along_x.y),
                    ],
                ));
            }
            for (component, name) in ["convergence", "strain"].into_iter().enumerate() {
                let rms = f32::sqrt(
                    samples
                        .iter()
                        .map(|(_, _, differenced)| differenced[component].powi(2))
                        .sum::<f32>()
                        / samples.len() as f32,
                );
                for (position_m, resolved, differenced) in &samples {
                    assert!(
                        (resolved[component] - differenced[component]).abs() < 0.02 * rms,
                        "{name} at {position_m:?}, tick {tick}: {}, differences {}, RMS {rms}",
                        resolved[component],
                        differenced[component],
                    );
                }
            }
        }
    }

    #[test]
    fn upwind_land_shelters_nearby_water() {
        let match_seed = 0x5eed;
        let tick = 12_345;
        let mut strongest_reduction: f32 = 0.0;
        let mut sheltered_water_found = false;

        for x in -32..=32 {
            for y in -32..=32 {
                let position_m = Vector::new(x as f32 * 128.0, y as f32 * 128.0);
                if procedural_terrain_elevation_m(match_seed, position_m) >= 0.0 {
                    continue;
                }
                let open_wind =
                    procedural_unsheltered_wind_velocity_m_s(match_seed, tick, position_m);
                let open_speed_m_s = open_wind.length();
                if open_speed_m_s < 2.0 {
                    continue;
                }
                let upwind = -open_wind / open_speed_m_s;
                let obstruction_m = [64.0, 128.0, 256.0, 512.0]
                    .into_iter()
                    .map(|distance_m| {
                        procedural_terrain_elevation_m(match_seed, position_m + distance_m * upwind)
                    })
                    .fold(0.0_f32, f32::max);
                if obstruction_m < 1.0 {
                    continue;
                }

                sheltered_water_found = true;
                let local_speed_m_s = procedural_match_environment(match_seed, tick, position_m)
                    .true_wind_velocity_m_s
                    .length();
                strongest_reduction =
                    strongest_reduction.max(1.0 - local_speed_m_s as f32 / open_speed_m_s);
            }
        }

        assert!(sheltered_water_found);
        assert!(strongest_reduction > 0.15, "{strongest_reduction}");
    }
}
