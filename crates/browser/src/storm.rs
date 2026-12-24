#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flash_light_looks_the_same_at_any_frame_rate() {
        let event = LightningEvent {
            id: (0, 0, 0, 0),
            seconds: 10.0,
            position_m: [0.0; 2],
            strength: 1.0,
            temperature_c: 15.0,
            base_m: 1_000.0,
        };
        let light = |event, from, to| {
            f64::from(
                lightning_rows(WorldGeometry::default(), from, to, [0.0; 2], vec![event])[0][3],
            )
        };
        // Each frame tiling 9..11 s: its end and its light.
        let frames = |event: LightningEvent, hz: f64| {
            (0..(2.0 * hz) as u32)
                .map(|frame| {
                    let [from, to] = [frame, frame + 1].map(|n| 9.0 + f64::from(n) / hz);
                    (to, light(event, from, to))
                })
                .collect::<Vec<_>>()
        };
        for id in 0..16 {
            let event = LightningEvent {
                id: (id, 0, 0, 0),
                ..event
            };
            // A frame opening as the first stroke strikes, closing before any
            // later stroke, shows the same light at every frame rate.
            let open = event.seconds - 1e-7;
            let seen = |hz: f64| light(event, open, open + 1.0 / hz);
            assert!(seen(60.0) > 0.0);
            // The light carries the flash's whole energy at every frame rate.
            let energy = |hz: f64| frames(event, hz).iter().map(|f| f.1).sum::<f64>() / hz;
            for hz in [30.0, 144.0] {
                assert!(
                    (seen(hz) / seen(60.0) - 1.0).abs() < 1e-4,
                    "{id} at {hz} Hz"
                );
                assert!(
                    (energy(hz) / energy(60.0) - 1.0).abs() < 1e-4,
                    "{id} at {hz} Hz"
                );
            }
            assert!(
                frames(event, 144.0)
                    .iter()
                    .all(|&(to, light)| to >= event.seconds || light == 0.0)
            );
        }
        // Repeated strokes brighten the light again, as often as each flash
        // strikes.
        let peaks = |id| {
            frames(
                LightningEvent {
                    id: (id, 0, 0, 0),
                    ..event
                },
                144.0,
            )
            .windows(3)
            .filter(|v| v[1].1 > v[0].1 && v[1].1 >= v[2].1)
            .count()
        };
        let counts: Vec<_> = (0..16).map(peaks).collect();
        assert!(counts.iter().any(|&n| n >= 2));
        assert!(counts.iter().any(|&n| n != counts[0]));
    }
    #[test]
    fn first_stroke_has_the_measured_luminous_intensity() {
        let event = LightningEvent {
            id: (0, 0, 0, 0),
            seconds: 10.0,
            position_m: [0.0; 2],
            strength: 1.0,
            temperature_c: 15.0,
            base_m: 1_000.0,
        };
        // A 60 Hz frame opening as the stroke strikes.
        let rows = lightning_rows(
            WorldGeometry::default(),
            10.0 - 1e-7,
            10.0 - 1e-7 + 1.0 / 60.0,
            [0.0; 2],
            vec![event],
        );
        // 1-4 MJ of optical energy at 100 lm/W over 4π sr, spread over the
        // dark-adapted eye's 0.1 s.
        let candela = rows[0][3] * game::ZENITH_DAYLIGHT_LUX;
        assert!((7.9e7..=3.2e8).contains(&candela), "{candela} cd");
    }
    #[test]
    fn world_clock_steps_back_without_showing_strokes_twice() {
        let mut clock = LightningClock::default();
        let shown: Vec<_> = [10.0, 10.02, 10.01, 10.03, 4.0]
            .map(|seconds| clock.advance(seconds))
            .into();
        assert_eq!(
            shown,
            [
                [10.0, 10.0],
                [10.0, 10.02],
                [10.02, 10.02],
                [10.02, 10.03],
                [4.0, 4.0]
            ]
        );
    }
    const LISTENER_M: [f64; 2] = [-9_999.5, -19_999.5];

    /// Three seconds of the world with a flash within the listener's hearing.
    fn stormy_seconds() -> [f64; 2] {
        (1..2_000)
            .find_map(|quarter_day| {
                let start = 21_600.0 * f64::from(quarter_day);
                StormField::default()
                    .events(
                        WorldGeometry::default(),
                        0x5eed,
                        LISTENER_M,
                        start,
                        start + 60.0,
                    )
                    .first()
                    .map(|flash| [flash.seconds - 1.5, flash.seconds + 1.5])
            })
            .expect("thunderstorms should pass the listener")
    }

    #[test]
    fn candidates_wrap_and_do_not_depend_on_query_order() {
        let g = WorldGeometry::default();
        let [from, to] = stormy_seconds();
        let mut a = StormField::default();
        let mut b = StormField::default();
        let p = LISTENER_M;
        let first = a.events(g, 0x5eed, p, from, to);
        b.events(g, 0x5eed, [0.0, 1_000_000.0], 12.0, 40.0);
        let wrapped = b.events(g, 0x5eed, [p[0] - g.width_m(), p[1]], from, to);
        assert!(!first.is_empty());
        assert_eq!(first, wrapped);
        assert_eq!(first, a.events(g, 0x5eed, p, from, to));
    }
    #[test]
    fn flashes_light_up_at_the_base_of_their_own_cloud() {
        let geometry = WorldGeometry::default();
        let [from, to] = stormy_seconds();
        let events = StormField::default().events(geometry, 0x5eed, LISTENER_M, from, to);
        assert!(!events.is_empty());
        for event in events {
            let weather = game::procedural_weather(
                geometry,
                0x5eed,
                (event.seconds / simulation::DT_SECONDS) as u64,
                rapier2d_f64::glamx::Vec2::new(
                    event.position_m[0] as f32,
                    event.position_m[1] as f32,
                ),
            );
            let source = lightning_rows(
                geometry,
                event.seconds - 1e-7,
                event.seconds + 0.01,
                LISTENER_M,
                vec![event],
            )[0];
            assert_eq!(
                source[2],
                game::lifting_condensation_level_m(
                    weather.surface_air_temperature_c,
                    weather.relative_humidity,
                ),
            );
        }
    }
    #[test]
    fn low_frame_rate_does_not_skip_arriving_thunder() {
        let e = LightningEvent {
            id: (0, 0, 0, 0),
            seconds: 10.0,
            position_m: [0.0; 2],
            strength: 1.0,
            temperature_c: 15.0,
            base_m: 1_000.0,
        };
        let g = WorldGeometry::default();
        let t = e.arrival(g, [0.0; 2]);
        let mut cursor = ThunderCursor::default();
        cursor.advance(t - 0.25, 0.0, &[e], g, [0.0; 2]);
        assert_eq!(cursor.advance(t + 0.25, 0.5, &[e], g, [0.0; 2]).len(), 1);
    }
    #[test]
    fn stable_or_dry_air_does_not_flash() {
        // Warm, humid surface air under cold air aloft, in heavy rain.
        let mut storm = game::procedural_weather(
            WorldGeometry::default(),
            0x5eed,
            0,
            rapier2d_f64::glamx::Vec2::ZERO,
        );
        storm.surface_air_temperature_c = 30.0;
        storm.relative_humidity = 0.8;
        storm.primary.pressure_hpa = 1010.0;
        storm.primary.air_temperature_500_hpa_c = -8.0;
        storm.rain_intensity = 0.9;
        assert!(flash_rate_per_m2_s(storm) > 0.0);
        let dry = game::ProceduralWeather {
            rain_intensity: 0.0,
            ..storm
        };
        assert_eq!(flash_rate_per_m2_s(dry), 0.0);
        // Surface air lifted to 500 hPa ends up colder than the air there.
        let mut stable = storm;
        stable.primary.air_temperature_500_hpa_c = 5.0;
        assert_eq!(flash_rate_per_m2_s(stable), 0.0);
        // Over the ocean, weakly buoyant air rains without lightning.
        let mut weak = storm;
        weak.primary.air_temperature_500_hpa_c = 1.5;
        assert_eq!(flash_rate_per_m2_s(weak), 0.0);
    }
    /// Lightning over a population of worlds, each watched for 10 minutes
    /// within 20 km of a random place at a random time of year. Over 4096 such
    /// windows of other worlds, 0.196 of windows held a flash and flashes came
    /// at 11.8 per km² per year, with a standard deviation of 31.5 between
    /// windows; the bands allow three standard errors of these 128 windows.
    #[test]
    fn flashes_occur_only_in_wet_deep_convection_and_as_often_as_it_sets() {
        const WINDOWS: u64 = 128;
        const WINDOW_SECONDS: f64 = 600.0;
        let geometry = WorldGeometry::default();
        let mut field = StormField::default();
        let (mut flashes, mut windows_with_flash) = (0, 0);
        for case in 0..WINDOWS {
            let seed = 0x5eed_cafe_dead_beef_u64.wrapping_add(case * 0x9e37_79b9);
            let random = |key: u64| unit(hash(seed ^ key));
            let listener = [
                (random(1) - 0.5) * geometry.width_m(),
                (random(2) - 0.5) * geometry.height_m(),
            ];
            let start = random(3) * 365.0 * 86_400.0;
            let events = field.events(geometry, seed, listener, start, start + WINDOW_SECONDS);
            for event in &events {
                let weather = game::procedural_weather(
                    geometry,
                    seed,
                    (event.seconds / simulation::DT_SECONDS) as u64,
                    rapier2d_f64::glamx::Vec2::new(
                        event.position_m[0] as f32,
                        event.position_m[1] as f32,
                    ),
                );
                assert!(
                    flash_rate_per_m2_s(weather) > 0.0,
                    "{event:?} in {weather:?}"
                );
            }
            flashes += events.len();
            windows_with_flash += usize::from(!events.is_empty());
        }
        let share = windows_with_flash as f64 / WINDOWS as f64;
        let flashes_per_km2_year = flashes as f64 / WINDOWS as f64 * 365.25 * 86_400.0
            / WINDOW_SECONDS
            / (std::f64::consts::PI * (RADIUS_M / 1_000.0).powi(2));
        assert!((0.090..=0.301).contains(&share), "share {share}");
        assert!(
            (3.4..=20.2).contains(&flashes_per_km2_year),
            "{flashes_per_km2_year} flashes per km² per year"
        );
    }
    #[test]
    fn capped_sources_keep_fresh_light_over_faded_nearby_channels() {
        let old = LightningEvent {
            id: (0, 0, 0, 0),
            seconds: 10.0,
            position_m: [0.0; 2],
            strength: 1.0,
            temperature_c: 15.0,
            base_m: 1_000.0,
        };
        let fresh = LightningEvent {
            id: (1, 0, 0, 0),
            seconds: 10.79,
            position_m: [1000.0, 0.0],
            ..old
        };
        let rows = lightning_rows(
            WorldGeometry::default(),
            10.8 - 1.0 / 60.0,
            10.8,
            [0.0; 2],
            vec![old, old, old, old, fresh],
        );
        assert!(
            rows.iter().any(|row| row[0] == 1000.0),
            "fresh light must survive the four-source cap"
        );
    }
    #[test]
    fn thunder_crosses_intervals_once_and_resets_on_seek() {
        let e = LightningEvent {
            id: (0, 0, 0, 0),
            seconds: 10.0,
            position_m: [0.0, 0.0],
            strength: 1.0,
            temperature_c: 15.0,
            base_m: 1_000.0,
        };
        let g = WorldGeometry::default();
        let arrival = e.arrival(g, [3430.0, 0.0]);
        let mut cursor = ThunderCursor::default();
        assert!(
            cursor
                .advance(arrival - 0.1, 0.0, &[e], g, [3430.0, 0.0])
                .is_empty()
        );
        assert_eq!(
            cursor
                .advance(arrival + 0.1, 0.2, &[e], g, [3430.0, 0.0])
                .len(),
            1
        );
        assert!(
            cursor
                .advance(arrival + 0.2, 0.3, &[e], g, [3430.0, 0.0])
                .is_empty()
        );
        assert!(
            cursor
                .advance(arrival - 2.0, 0.4, &[e], g, [3430.0, 0.0])
                .is_empty()
        );
        assert!(
            cursor
                .advance(arrival + 1.0, 0.5, &[e], g, [3430.0, 0.0])
                .is_empty()
        );
    }
}

use simulation::WorldGeometry;
use std::collections::HashMap;

const CELL_M: f64 = 8_000.0;
const EPOCH_SECONDS: f64 = 16.0;
const RADIUS_M: f64 = 20_000.0;

// Romps et al. (2014, Science 346, 851): cloud-to-ground flashes per area
// F = η·P·CAPE/E, storms turning CAPE times the rain's mass into lightning
// with an efficiency η of 1% at E = 1 GJ per flash. Compromise: fitted to
// means over the contiguous US, it takes the local rain and CAPE.
const CLOUD_TO_GROUND_FLASHES_PER_J: f64 = 0.01 / 1.0e9;
// Cheng, Kim and Holzworth (2021, J. Geophys. Res. Atmos. 126,
// e2021JD035621, eq. 2): oceanic storms rarely electrify with little CAPE,
// so over the ocean the rate takes CAPE less 225 J/kg. Compromise: the
// weather has no land flag, so islands take the ocean's offset too.
const OCEAN_CAPE_OFFSET_J_KG: f64 = 225.0;
// Boccippio et al. (2001, Mon. Weather Rev. 129, 108): "The mean ratio
// over this region is 2.64-2.94" intracloud flashes per cloud-to-ground
// flash over the contiguous US; the midpoint stands for the range. Medici et
// al. (2017, Mon. Weather Rev. 145, 4481) find no clear difference in the
// intracloud share between land and coastal ocean.
const FLASHES_PER_CLOUD_TO_GROUND_FLASH: f64 = 1.0 + 0.5 * (2.64 + 2.94);
// Mazzetti and Fuelberg (2017, J. Geophys. Res. Atmos. 122, 12812): in five
// years of Florida's total lightning counted in 0.2° cells over 5 minutes,
// the most was 185 flashes a minute; a cell at 28° N spans 22.2 × 19.6 km.
const PEAK_FLASHES_PER_M2_S: f64 = 185.0 / 60.0 / (22.2e3 * 19.6e3);

/// Flashes per square metre per second where `weather` holds: Romps's rate
/// with Cheng's ocean offset, saturating smoothly at the peak observed rate.
fn flash_rate_per_m2_s(weather: game::ProceduralWeather) -> f64 {
    let rain_kg_m2_s = f64::from(game::rain_rate_mm_h(weather.rain_intensity)) / 3_600.0;
    if rain_kg_m2_s == 0.0 {
        return 0.0;
    }
    let cape_j_kg = f64::from(game::convective_available_potential_energy_j_kg(
        weather.surface_air_temperature_c,
        weather.relative_humidity,
        weather.primary.pressure_hpa,
        weather.primary.air_temperature_500_hpa_c,
    ));
    let rate = FLASHES_PER_CLOUD_TO_GROUND_FLASH
        * CLOUD_TO_GROUND_FLASHES_PER_J
        * rain_kg_m2_s
        * (cape_j_kg - OCEAN_CAPE_OFFSET_J_KG).max(0.0);
    -PEAK_FLASHES_PER_M2_S * (-rate / PEAK_FLASHES_PER_M2_S).exp_m1()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningEvent {
    /// The flash's cell column and row, its epoch, and its order among the
    /// candidates there.
    pub id: (i64, i64, u64, u32),
    pub seconds: f64,
    pub position_m: [f64; 2],
    pub strength: f32,
    pub temperature_c: f32,
    /// The height of the storm's cloud base.
    pub base_m: f32,
}
impl LightningEvent {
    fn displacement(self, geometry: WorldGeometry, listener: [f64; 2]) -> [f64; 2] {
        geometry.minimum_image_displacement_m([
            self.position_m[0] - listener[0],
            self.position_m[1] - listener[1],
        ])
    }
    /// How far the flash's thunder travels to a listener at sea level.
    /// Compromise: it all comes from the cloud base.
    fn thunder_distance_m(self, geometry: WorldGeometry, listener: [f64; 2]) -> f64 {
        let d = self.displacement(geometry, listener);
        d[0].hypot(d[1]).hypot(f64::from(self.base_m))
    }
    pub fn arrival(self, geometry: WorldGeometry, listener: [f64; 2]) -> f64 {
        self.seconds
            + self.thunder_distance_m(geometry, listener)
                / (331.0 + 0.6 * f64::from(self.temperature_c))
    }
}
#[derive(Default)]
pub struct StormField {
    identity: Option<(WorldGeometry, u64)>,
    accepted: HashMap<(i64, i64, u64, u32), Option<LightningEvent>>,
}
impl StormField {
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn identity(&self) -> Option<(WorldGeometry, u64)> {
        self.identity
    }
    pub fn events(
        &mut self,
        geometry: WorldGeometry,
        seed: u64,
        listener: [f64; 2],
        start: f64,
        end: f64,
    ) -> Vec<LightningEvent> {
        if self.identity != Some((geometry, seed)) {
            self.identity = Some((geometry, seed));
            self.accepted.clear();
        }
        let first = (start.max(0.0) / EPOCH_SECONDS).floor() as u64;
        let last = (end.max(0.0) / EPOCH_SECONDS).floor() as u64;

        let columns = (geometry.width_m() / CELL_M).ceil().max(1.0) as i64;
        let spacing = geometry.width_m() / columns as f64;
        let cx = (listener[0] / spacing).floor() as i64;
        let cy = (listener[1] / CELL_M).floor() as i64;
        let reach = (RADIUS_M / spacing).ceil() as i64;
        self.accepted.retain(|key, _| {
            key.2 >= first && key.2 <= last && (key.1 - cy).abs() <= 3 && {
                let d = (key.0 - cx.rem_euclid(columns)).rem_euclid(columns);
                d.min(columns - d) <= reach
            }
        });
        // Candidates arrive in each cell and epoch as a Poisson process at the
        // peak flash rate, and each one's own weather thins them to its rate
        // (Lewis and Shedler 1979, Nav. Res. Logist. Q. 26, 403).
        let candidates_per_s = PEAK_FLASHES_PER_M2_S * spacing * CELL_M;
        let mut result = Vec::new();
        for epoch in first..=last {
            for y in cy - 3..=cy + 3 {
                for offset in 0..columns.min(2 * reach + 1) {
                    let x = (cx - reach + offset).rem_euclid(columns);
                    let cell = hash(
                        seed ^ hash(x as u64)
                            ^ hash(y as u64).rotate_left(19)
                            ^ hash(epoch).rotate_left(37),
                    );
                    let mut seconds = epoch as f64 * EPOCH_SECONDS;
                    for index in 0_u32.. {
                        let h = hash(cell.wrapping_add(u64::from(index)));
                        seconds -= (1.0 - unit(h)).ln() / candidates_per_s;
                        if seconds >= (epoch + 1) as f64 * EPOCH_SECONDS {
                            break;
                        }
                        if seconds < start || seconds > end {
                            continue;
                        }
                        let position_m = [
                            (x as f64 + unit(hash(h ^ 1))) * spacing,
                            (y as f64 + unit(hash(h ^ 2))) * CELL_M,
                        ];
                        let delta = geometry.minimum_image_displacement_m([
                            position_m[0] - listener[0],
                            position_m[1] - listener[1],
                        ]);
                        if delta[0].hypot(delta[1]) > RADIUS_M {
                            continue;
                        }
                        let id = (x, y, epoch, index);
                        let event = self.accepted.entry(id).or_insert_with(|| {
                            let weather = game::procedural_weather(
                                geometry,
                                seed,
                                (seconds / simulation::DT_SECONDS) as u64,
                                rapier2d_f64::glamx::Vec2::new(
                                    position_m[0] as f32,
                                    position_m[1] as f32,
                                ),
                            );
                            (unit(hash(h ^ 3)) * PEAK_FLASHES_PER_M2_S
                                < flash_rate_per_m2_s(weather))
                            .then_some(LightningEvent {
                                id,
                                seconds,
                                position_m,
                                strength: 0.7 + unit(hash(h ^ 4)) as f32 * 0.6,
                                temperature_c: weather.surface_air_temperature_c,
                                base_m: game::lifting_condensation_level_m(
                                    weather.surface_air_temperature_c,
                                    weather.relative_humidity,
                                ),
                            })
                        });
                        if let Some(event) = event {
                            result.push(*event);
                        }
                    }
                }
            }
        }
        result.sort_by(|a, b| a.seconds.total_cmp(&b.seconds).then(a.id.cmp(&b.id)));
        result
    }
}
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct ThunderCursor {
    pub(crate) reset: bool,
    previous: Option<(f64, f64)>,
    heard: HashMap<(i64, i64, u64, u32), f64>,
}
#[cfg(any(target_arch = "wasm32", test))]
impl ThunderCursor {
    pub(crate) fn advance(
        &mut self,
        seconds: f64,
        wall: f64,
        events: &[LightningEvent],
        geometry: WorldGeometry,
        listener: [f64; 2],
    ) -> Vec<[f32; 4]> {
        self.reset = false;
        let previous = self.previous.replace((seconds, wall));
        let Some((before, wall_before)) = previous else {
            self.reset = true;
            return Vec::new();
        };
        let elapsed = seconds - before;
        // Accelerated lab playback, seeks and resumed audio establish a new
        // cursor instead of replaying stale thunder.
        if (elapsed - (wall - wall_before)).abs() > 0.15 {
            self.heard.clear();
            self.reset = true;
            return Vec::new();
        }
        // A world clock stepping back with the wall clock, as on a snapshot
        // rebuild, hears nothing until it passes the latest time heard.
        self.previous = Some((seconds.max(before), wall));
        self.heard.retain(|_, time| *time > seconds - 100.0);
        let mut result = Vec::new();
        for event in events {
            let arrival = event.arrival(geometry, listener);
            if arrival > before && arrival <= seconds && !self.heard.contains_key(&event.id) {
                self.heard.insert(event.id, seconds);
                let d = event.displacement(geometry, listener);
                result.push([
                    d[0] as f32,
                    d[1] as f32,
                    event.strength,
                    event.thunder_distance_m(geometry, listener) as f32,
                ]);
            }
        }
        result
    }
}

/// The latest world time whose lightning a frame has shown.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct LightningClock(Option<f64>);
#[cfg(any(target_arch = "wasm32", test))]
impl LightningClock {
    /// The world-time interval a frame at `seconds` shows lightning for. It
    /// starts at the latest time already shown, so a world clock stepping
    /// back, as on a snapshot rebuild, shows no stroke twice; a step back
    /// longer than a flash, as on a seek or a new match, starts afresh.
    pub(crate) fn advance(&mut self, seconds: f64) -> [f64; 2] {
        let shown = self
            .0
            .filter(|&shown| shown - FLASH_SECONDS < seconds)
            .unwrap_or(seconds);
        let until = shown.max(seconds);
        self.0 = Some(until);
        [shown, until]
    }
}

fn hash(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn unit(x: u64) -> f64 {
    (x >> 11) as f64 / ((1_u64 << 53) as f64)
}

// A negative first return stroke radiates 1-4 MJ in 0.4-1.0 um (Quick &
// Krider 2013, JGR Atmos. 118, 1868: median peak 1.8e10 W over about 230 us);
// 2 MJ is the range's geometric mean. Its luminous efficacy of 100 lm/W is an
// unsourced estimate for a line spectrum with about half its power in the
// visible, bracketed by 50-200 lm/W.
const FIRST_STROKE_LUMINOUS_ENERGY_LM_S: f64 = 2.0e6 * 100.0;
// Bloch's law: the eye sums a brief flash's light over a critical duration,
// about 0.1 s when dark-adapted and shorter on brighter backgrounds (Barlow
// 1958, J. Physiol. 141, 337). Compromise: the CPU has no eye state, so every
// flash takes the dark-adapted duration, where flashes show most.
const EYE_CRITICAL_SECONDS: f64 = 0.1;
/// Outlasts every flash's light: its last stroke plus the eye's summation.
const FLASH_SECONDS: f64 = 0.8;

/// A flash's luminous intensity, in candela: its mean over `(from, to]`, or
/// its value at `to` when that interval is empty.
fn lightning_light(event: LightningEvent, from: f64, to: f64) -> f64 {
    let mut state = hash(
        hash(event.id.0 as u64)
            ^ hash(event.id.1 as u64).rotate_left(19)
            ^ hash(event.id.2).rotate_left(37)
            ^ hash(u64::from(event.id.3)).rotate_left(53),
    );
    let strokes = 1 + state % 5;
    let mut onset = event.seconds;
    let mut energy = 0.0;
    for stroke in 0..strokes {
        state = hash(state.wrapping_add(0x9e3779b97f4a7c15));
        // Natural multi-stroke flashes commonly have 40–80 ms intervals:
        // https://natural-resources.canada.ca/forests-forestry/wildland-fires/lightning-more-information
        let end = onset + EYE_CRITICAL_SECONDS;
        let shown = if to > from {
            (to.min(end) - from.max(onset)).max(0.0) / (to - from)
        } else {
            f64::from(u8::from(onset < to && to <= end))
        };
        energy += shown
            * if stroke == 0 {
                1.0
            } else {
                0.3 + 0.9 * unit(state)
            };
        onset += 0.04 + 0.04 * unit(hash(state));
    }
    energy * f64::from(event.strength) * FIRST_STROKE_LUMINOUS_ENERGY_LM_S
        / (4.0 * std::f64::consts::PI)
        / EYE_CRITICAL_SECONDS
}

/// The flashes lighting a frame that shows the world from `previous_seconds`
/// to `seconds`: each one's offset from the camera, the height of the cloud
/// base its light leaves through, and its luminous intensity. `storms` keeps
/// the flashes it resolved for the following frames.
pub fn lightning_sources(
    storms: &mut StormField,
    geometry: WorldGeometry,
    seed: u64,
    previous_seconds: f64,
    seconds: f64,
    camera: [f64; 2],
) -> [[f32; 4]; 4] {
    // A frame longer than a flash, as after a seek or stall, shows only
    // flashes that began in its last two flash lengths, which bounds the
    // candidate lookup.
    let earliest_stroke = previous_seconds.max(seconds - FLASH_SECONDS);
    let events = storms.events(
        geometry,
        seed,
        camera,
        (earliest_stroke - FLASH_SECONDS).max(0.0),
        seconds,
    );
    lightning_rows(geometry, previous_seconds, seconds, camera, events)
}

/// A stroke lasts under a millisecond, far below the eye's critical duration,
/// so the eye at the camera sees its energy spread over that duration (Bloch's
/// law). Each source carries that light's mean over the frame, as luminous
/// intensity in scene light at 1 m, so a flash looks alike at any frame rate.
fn lightning_rows(
    geometry: WorldGeometry,
    previous_seconds: f64,
    seconds: f64,
    camera: [f64; 2],
    events: Vec<LightningEvent>,
) -> [[f32; 4]; 4] {
    let mut sources: Vec<_> = events
        .into_iter()
        .map(|event| {
            let light = lightning_light(event, previous_seconds, seconds);
            let d = event.displacement(geometry, camera);
            (
                event.id,
                [
                    d[0] as f32,
                    d[1] as f32,
                    event.base_m,
                    (light / f64::from(game::ZENITH_DAYLIGHT_LUX)) as f32,
                ],
            )
        })
        .collect();
    sources.sort_by(|a, b| {
        let intensity =
            |row: [f32; 4]| row[3] / (row[0] * row[0] + row[1] * row[1] + row[2] * row[2]);
        intensity(b.1)
            .total_cmp(&intensity(a.1))
            .then(a.0.cmp(&b.0))
    });
    let mut rows = [[0.0; 4]; 4];
    for (row, (_, source)) in rows.iter_mut().zip(sources) {
        *row = source;
    }
    rows
}
