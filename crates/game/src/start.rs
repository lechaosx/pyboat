use physics::prelude::Vector;
use simulation::WorldGeometry;

use crate::{broad_landform_elevation_m, procedural_world_environment};

/// The significant height from which the WMO's scale calls a sea rough, and which
/// a fresh breeze, Beaufort 5, raises in the open.
const ROUGH_SEA_M: f32 = 2.5;
/// Where Beaufort's strong breeze, 6, begins.
const STRONG_WIND_M_S: f32 = 10.8;

/// How rough it is; from 1 it is too rough for a match to begin. The waves alone
/// don't tell, as gusts and small eddies of the wind don't raise them. The wind
/// is the one before land shelters it, which a boat meets once it leaves.
pub fn start_roughness(
    world_geometry: WorldGeometry,
    match_seed: u64,
    tick: u64,
    position_m: Vector,
) -> f32 {
    let sample =
        procedural_world_environment(world_geometry, match_seed, tick, position_m.as_vec2());
    (sample.ocean.significant_wave_height_m / ROUGH_SEA_M)
        .max(sample.weather.wind_velocity_m_s.length() / STRONG_WIND_M_S)
}

/// Where a match without boats begins at `tick`: off an island's shelf, where
/// its tidal stream runs, a few minutes' sail from land, and in deep water with
/// room for a fleet. At least half the horizon is open sea, so it is no closed
/// bay. It is the nearest such place to the middle of the map that is not too
/// rough, or the calmest one if all are. The search stops 16 km from there, so
/// that it takes no longer in a larger world, and at 45° of latitude, short of
/// the sea ice.
pub fn match_start_m(world_geometry: WorldGeometry, match_seed: u64, tick: u64) -> Vector {
    const FARTHEST_M: f64 = 16_000.0;
    let farthest_m = FARTHEST_M.min(world_geometry.height_m() / 4.0);
    let mut calmest: Option<(f32, Vector)> = None;
    let bearings =
        || (0..16).map(|index| Vector::from_angle(std::f64::consts::TAU / 16.0 * f64::from(index)));
    for candidate in 0.. {
        // Golden-angle spiral, one candidate per 150 m disc.
        let radius_m = 150.0 * f64::from(candidate).sqrt();
        if radius_m > farthest_m {
            break;
        }
        let candidate_m =
            Vector::from_angle(2.399_963_229_728_653 * f64::from(candidate)) * radius_m;
        let landform_m = |bearing: Vector, distance_m: f64| {
            broad_landform_elevation_m(
                world_geometry,
                match_seed,
                (candidate_m + bearing * distance_m).as_vec2(),
            )
        };
        // The broad landform 5 m down has a bed of about 14 m, deeper than any
        // reef on it rises, and 16 m down one of about 1000 m.
        if !(-16.0..-5.0).contains(&landform_m(Vector::X, 0.0))
            || bearings().any(|bearing| landform_m(bearing, 100.0) > -5.0)
        {
            continue;
        }
        let land_at = |bearing: Vector, hundreds_m: i32| {
            landform_m(bearing, 100.0 * f64::from(hundreds_m)) > 0.0
        };
        let nearest_land =
            (2..=5).find(|&distance| bearings().any(|bearing| land_at(bearing, distance)));
        if !matches!(nearest_land, Some(3..)) {
            continue;
        }
        let open_bearings = bearings()
            .filter(|&bearing| !(3..=15).any(|distance| land_at(bearing, distance)))
            .count();
        if open_bearings < 8 {
            continue;
        }
        let roughness = start_roughness(world_geometry, match_seed, tick, candidate_m);
        if roughness < 1.0 {
            return candidate_m;
        }
        if calmest.is_none_or(|(lowest, _)| roughness < lowest) {
            calmest = Some((roughness, candidate_m));
        }
    }
    calmest.map_or(Vector::ZERO, |(_, start_m)| start_m)
}
