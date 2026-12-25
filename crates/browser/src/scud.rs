//! Where the shreds of low cloud drift that form in the damp air under rain.

use std::collections::HashMap;

use game::ProceduralWeather;
use rapier2d_f64::glamx::{DVec2, I64Vec2, Vec2};
use simulation::WorldGeometry;

/// Metres between the cells that each hold up to two shreds at a time.
const CELL_M: f64 = 300.0;
/// How long a shred lives, from forming to dissolving. Compromise: real ones
/// last ten minutes or more, but here the wind turns within a few kilometres,
/// and a shred keeps the wind it has in the middle of its life.
const LIFE_SECONDS: f64 = 180.0;
/// No shred drifts farther than this from where it is in the middle of its
/// life; a gale shortens its life instead.
const REACH_M: f64 = 2_500.0;
/// The wind at a shred's height over that at 10 m, by the logarithmic profile
/// over a sea of 0.2 mm roughness.
const WIND_ALOFT: f32 = 1.3;

#[derive(Clone, Copy, Debug)]
struct Shred {
    /// Where and when its middle lies in the middle of its life.
    position_m: DVec2,
    seconds: f64,
    wind_m_s: DVec2,
    height_m: f32,
    radius_m: f32,
    noise_start: f64,
}

/// A shred as one frame shows it.
#[derive(Clone, Copy, Debug)]
pub struct DrawnShred {
    /// Its middle, from the view centre.
    pub offset_m: Vec2,
    pub height_m: f32,
    pub radius_m: f32,
    pub wind_m_s: Vec2,
    /// From 0 as it forms and dissolves to 1 in the middle of its life.
    pub body: f32,
    pub noise_time: f64,
}

/// The share of the air's humidity deficit that steady rain closes, and with
/// it the cover and the height of the shreds that form there.
/// Marshall and Palmer (1948) give the rain's water, Kessler's evaporation
/// (Klemp and Wilhelmson 1978, J. Atmos. Sci. 35) the rate, and the Met
/// Office's Layer Cloud Forecasting (2012) the time: stratus forms at 240 m
/// after two hours of rain and at 120 m after three.
fn cover_and_height_m(weather: &ProceduralWeather) -> (f32, f32) {
    const RAIN_SECONDS: f32 = 3.0 * 3_600.0;
    // Of air at 14 °C, and its growth with the warmth that evaporation takes.
    const SATURATION: f32 = 0.010;
    const SATURATION_GROWTH: f32 = 2.6;
    let rain_mm_h = game::rain_rate_mm_h(weather.rain_intensity);
    if rain_mm_h <= 0.0 {
        return (0.0, 0.0);
    }
    let water_g_cm3 = 0.072e-6 * rain_mm_h.powf(0.88);
    let per_second = (1.6 + 124.9 * water_g_cm3.powf(0.2046)) * water_g_cm3.powf(0.525)
        / (1.2e-3 * (5.4e5 + 2.55e6 / (1_000.0 * SATURATION)));
    let closed = -(-RAIN_SECONDS * per_second / (SATURATION * SATURATION_GROWTH)).exp_m1();
    let warmth = ((weather.surface_air_temperature_c + 1.0) / 3.0).clamp(0.0, 1.0);
    let liquid = warmth * warmth * (3.0 - 2.0 * warmth);
    let condensation_m = game::lifting_condensation_level_m(
        weather.surface_air_temperature_c,
        weather.relative_humidity,
    );
    (
        weather.rain_intensity * liquid * closed,
        100.0 + condensation_m * (1.0 - closed),
    )
}

/// How far a shred's shadow falls from it at most.
///
/// Compromise: under a lower light than about 20 degrees, shadows of shreds
/// outside the view are missing.
const SHADOW_REACH_M: f32 = 1_000.0;

/// The view heights over which the scud fades out.
///
/// Compromise: a camera that climbed in wide views would rise away from it, but
/// ours stays below the higher clouds. Fading also bounds how many cells need
/// their weather at once.
const FADES_M: std::ops::Range<f32> = 4_000.0..8_000.0;

#[derive(Default)]
pub struct ScudField {
    identity: Option<(WorldGeometry, u64)>,
    kept: HashMap<(i64, i64, i64), Option<Shred>>,
    /// The first and last cell and the whole second that `near` is for.
    searched: Option<(I64Vec2, I64Vec2, i64)>,
    near: Vec<Shred>,
}

impl ScudField {
    /// The shreds that a view of `view_m` may show, or whose shadow it may, the
    /// highest last.
    pub fn drawn(
        &mut self,
        geometry: WorldGeometry,
        seed: u64,
        camera_m: DVec2,
        view_m: Vec2,
        time_seconds: f64,
    ) -> Vec<DrawnShred> {
        if self.identity != Some((geometry, seed)) {
            self.identity = Some((geometry, seed));
            self.kept.clear();
            self.searched = None;
        }
        let shown = ((FADES_M.end - view_m.y) / (FADES_M.end - FADES_M.start)).min(1.0);
        if shown <= 0.0 {
            return Vec::new();
        }
        let (_, cell_m) = cells_around(geometry);
        let seen_m = 0.5 * view_m + SHADOW_REACH_M;
        let reach_m = seen_m.as_dvec2() + REACH_M + CELL_M;
        let first = ((camera_m - reach_m) / cell_m).floor().as_i64vec2();
        let last = ((camera_m + reach_m) / cell_m).floor().as_i64vec2();
        let second = time_seconds.floor();
        let search = (first, last, second as i64);
        if self.searched != Some(search) {
            self.searched = Some(search);
            self.search(geometry, seed, search);
        }
        let mut drawn: Vec<_> = self
            .near
            .iter()
            .filter_map(|shred| {
                let age = time_seconds - shred.seconds;
                let aged = (age.abs() / LIFE_SECONDS)
                    .max(age.abs() * shred.wind_m_s.length() / (2.0 * REACH_M));
                let at_m = shred.position_m + shred.wind_m_s * age - camera_m;
                (aged < 0.5).then(|| DrawnShred {
                    offset_m: DVec2::from(geometry.minimum_image_displacement_m(at_m.to_array()))
                        .as_vec2(),
                    height_m: shred.height_m,
                    radius_m: shred.radius_m,
                    wind_m_s: shred.wind_m_s.as_vec2(),
                    body: shown * (std::f64::consts::PI * aged).cos().powi(2) as f32,
                    noise_time: shred.noise_start + age / LIFE_SECONDS,
                })
            })
            .collect();
        drawn.retain(|shred| {
            (shred.offset_m.abs() - 2.0 * shred.radius_m)
                .cmple(seen_m)
                .all()
        });
        drawn.sort_by(|a, b| a.height_m.total_cmp(&b.height_m));
        drawn
    }

    /// Finds the shreds of the cells from `first` to `last` that live at some
    /// time in the second that starts at `second`.
    fn search(
        &mut self,
        geometry: WorldGeometry,
        seed: u64,
        (first, last, second): (I64Vec2, I64Vec2, i64),
    ) {
        let second = second as f64;
        self.kept.retain(|key, _| {
            (0.5 * LIFE_SECONDS * key.2 as f64 - second).abs() < 2.0 * LIFE_SECONDS
        });
        self.near.clear();
        let (columns, cell_m) = cells_around(geometry);
        for row in first.y..=last.y {
            for column in first.x..=last.x.min(first.x + columns - 1) {
                let column = column.rem_euclid(columns);
                let cell = hash(seed ^ hash(column as u64) ^ hash(row as u64).rotate_left(19));
                // Each cell's next shred forms half a life after the last.
                let births =
                    |seconds: f64| (2.0 * seconds / LIFE_SECONDS + unit(cell)).floor() as i64;
                for birth in births(second)..=births(second + 1.0) + 1 {
                    let seconds = 0.5 * LIFE_SECONDS * (birth as f64 - unit(cell));
                    let shred = self.kept.entry((column, row, birth)).or_insert_with(|| {
                        let h = hash(cell.wrapping_add(birth as u64));
                        let position_m = DVec2::new(
                            (column as f64 + unit(hash(h ^ 1))) * cell_m,
                            (row as f64 + unit(hash(h ^ 2))) * cell_m,
                        );
                        let weather = game::procedural_weather(
                            geometry,
                            seed,
                            (seconds.max(0.0) / simulation::DT_SECONDS) as u64,
                            DVec2::from(geometry.wrap_position_m(position_m.to_array())).as_vec2(),
                        );
                        let (cover, height_m) = cover_and_height_m(&weather);
                        let wind_m_s =
                            weather.wind_velocity_m_s - weather.surface_gust_velocity_m_s;
                        (unit(hash(h ^ 3)) < f64::from(cover)).then(|| Shred {
                            position_m,
                            seconds,
                            wind_m_s: (WIND_ALOFT * wind_m_s).as_dvec2(),
                            height_m: height_m + 80.0 * unit(hash(h ^ 4)) as f32,
                            radius_m: 120.0 + 120.0 * unit(hash(h ^ 5)) as f32,
                            noise_start: (hash(h ^ 6) % 100_000) as f64,
                        })
                    });
                    self.near.extend(*shred);
                }
            }
        }
    }
}

/// How many cells lie around the world, and how wide each is.
fn cells_around(geometry: WorldGeometry) -> (i64, f64) {
    let columns = (geometry.width_m() / CELL_M).ceil();
    (columns as i64, geometry.width_m() / columns)
}

fn hash(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn unit(x: u64) -> f64 {
    (x >> 11) as f64 / ((1_u64 << 53) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Rain over a warm sea, with many shreds in view.
    const SEED: u64 = 1_592_594_075;
    const SECONDS: f64 = 2_854_107.0;
    const PLACE_M: DVec2 = DVec2::new(-13_624.0, 11_024.0);
    const VIEW_M: Vec2 = Vec2::new(3_556.0, 2_000.0);

    fn drawn(field: &mut ScudField, camera_m: DVec2, seconds: f64) -> Vec<DrawnShred> {
        field.drawn(WorldGeometry::default(), SEED, camera_m, VIEW_M, seconds)
    }

    #[test]
    fn a_player_who_joins_sees_the_shreds_of_one_who_was_there() {
        let mut there = ScudField::default();
        for step in 0..100 {
            let ago = f64::from(100 - step);
            drawn(
                &mut there,
                PLACE_M - DVec2::splat(5.0 * ago),
                SECONDS - 10.0 * ago,
            );
        }
        let seen = drawn(&mut there, PLACE_M, SECONDS);
        assert!(!seen.is_empty());
        let joined = drawn(&mut ScudField::default(), PLACE_M, SECONDS);
        assert_eq!(format!("{seen:?}"), format!("{joined:?}"));
    }

    #[test]
    fn shreds_form_drift_and_dissolve_without_a_jump() {
        const STEP_SECONDS: f64 = 0.1;
        let mut field = ScudField::default();
        let mut before = drawn(&mut field, PLACE_M, SECONDS);
        for step in 1..3_000 {
            let now = drawn(
                &mut field,
                PLACE_M,
                SECONDS + STEP_SECONDS * f64::from(step),
            );
            for (from, to) in [(&before, &now), (&now, &before)] {
                for shred in from {
                    let same = to.iter().find(|other| {
                        other.height_m == shred.height_m
                            && other.offset_m.distance(shred.offset_m) < 0.1 * 80.0
                    });
                    let edge_m = shred.offset_m.abs() - 0.5 * VIEW_M;
                    let leaves = edge_m.max_element() > 2.0 * shred.radius_m - 10.0;
                    let body = same.map_or(0.0, |other| other.body);
                    assert!(
                        leaves || (body - shred.body).abs() < 0.02,
                        "{shred:?} {same:?}"
                    );
                }
            }
            before = now;
        }
    }
}
