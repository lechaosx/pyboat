//! Schools of fish in coastal shallows: seen, never felt. Each client swims
//! its own, near its view only.
//!
//! Where a school lives follows from the seed. How its fish swim is a small
//! simulation: each keeps its distance from its neighbours, heads where they
//! head and closes up on them (Couzin et al. 2002, J. Theor. Biol. 218), and
//! a few of them know where to go (Couzin et al. 2005, Nature 433). Turns
//! pass through the school from fish to fish by themselves. It needs a memory:
//! how a school parts and closes up depends on where hulls have been.
//!
//! Compromises: one kind of fish, the grey mullet, stands for every coast's; a
//! school keeps to one place for the whole match; the fish hold their ground
//! against current and waves; and they swim at fixed levels, in one plane as
//! far as their steering goes.

use std::f32::consts::TAU;

use game::WorldEnvironment;
use rapier2d_f64::glamx::{I64Vec2, Vec2};
use simulation::{TICKS_PER_SECOND, WorldGeometry};

/// Metres between the cells that each hold up to one school.
const CELL_M: f64 = 70.0;
/// Fish keep within about this distance of their school's home.
const RANGE_M: f32 = 14.0;
/// The water at mean sea level over a school's home. Shallower, the tide and
/// the waves would leave too little; deeper, the bed and the fish over it fade.
const HOME_DEPTHS_M: std::ops::Range<f32> = 1.6..5.5;
/// Mullet leave water colder than the first and are at home from the second
/// on.
const WATER_C: [f32; 2] = [6.0, 14.0];
/// Schools form by sight and break up after dusk.
const LOWEST_SUN: f32 = -0.05;
/// The seabed under a school is looked up on this many points a side.
const BED_POINTS: usize = 5;
const BED_SPACING_M: f32 = 2.0 * RANGE_M / (BED_POINTS - 1) as f32;
/// Fish turn away from water shallower than this.
const SHALLOWEST_M: f32 = 1.0;
/// The fish are drawn over a view this much wider and taller: from beside the
/// view their shadows still fall into it.
pub(crate) const DRAWN_SHARE: f32 = 1.15;
/// How often a fish looks about.
const STEER_S: f32 = 1.0 / 20.0;

#[derive(Clone, Debug)]
pub(crate) struct Fish {
    /// From the school's home.
    at_m: Vec2,
    pub forward: Vec2,
    pub speed_m_s: f32,
    pub turn_rad_s: f32,
    wanted_speed_m_s: f32,
    /// From 0 at ease to 1 in flight.
    alarm: f32,
    pub beat_rad: f32,
    pub length_m: f32,
    /// Its place between the school's lowest and highest fish, in metres.
    level_m: f32,
    /// How bright its back is among the others', and when it rolls.
    pub shade: f32,
}

#[derive(Clone, Debug)]
struct School {
    cell: I64Vec2,
    home_m: Vec2,
    bed_m: [f32; BED_POINTS * BED_POINTS],
    phase: f32,
    fish: Vec<Fish>,
    since_steered_s: f32,
}

/// A fish as one frame shows it.
#[derive(Clone, Debug)]
pub(crate) struct SeenFish {
    /// From the view's centre.
    pub at_m: Vec2,
    pub fish: Fish,
}

/// A boat's bow and stern from the view's centre, and its velocity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hull {
    pub bow_m: Vec2,
    pub stern_m: Vec2,
    pub velocity_m_s: Vec2,
}

#[derive(Default)]
pub(crate) struct Schools {
    world: Option<(WorldGeometry, u64)>,
    time_s: f64,
    schools: Vec<School>,
    /// Cells near the view, with or without a school.
    known: Vec<I64Vec2>,
}

impl Schools {
    /// Swims the schools near a view of `view_m` about `camera_m` on to
    /// `time_s` and returns the fish that may show in it.
    pub fn update(
        &mut self,
        geometry: WorldGeometry,
        seed: u64,
        time_s: f64,
        camera_m: Vec2,
        view_m: Vec2,
        hulls: &[Hull],
    ) -> Vec<SeenFish> {
        let elapsed_s = (time_s - self.time_s) as f32;
        // The world clock steps back a little after a gap in the connection.
        if self.world != Some((geometry, seed)) || elapsed_s.abs() > 1.0 {
            *self = Self {
                world: Some((geometry, seed)),
                ..Default::default()
            };
        }
        self.time_s = time_s;
        let from_camera = |at_m: Vec2| {
            let offset = (at_m - camera_m).as_dvec2().to_array();
            Vec2::from(
                geometry
                    .minimum_image_displacement_m(offset)
                    .map(|m| m as f32),
            )
        };
        let reach_m = 0.5 * view_m + Vec2::splat(RANGE_M + 8.0);
        self.find(geometry, seed, time_s, camera_m, reach_m);
        self.schools.retain(|school| {
            (from_camera(school.home_m).abs() - reach_m).max_element() < CELL_M as f32
        });

        let mut seen = Vec::new();
        for school in &mut self.schools {
            let home_m = from_camera(school.home_m);
            if (home_m.abs() - reach_m).max_element() > 0.0 {
                continue;
            }
            let water_m = game::procedural_water_height_m(geometry, seed, time_s, school.home_m);
            if (0.0..1.0).contains(&elapsed_s) {
                school.swim(elapsed_s, time_s, water_m, home_m, hulls);
            }
            // Half a fish more, so that none is cut at the edge.
            let shown_m = 0.5 * DRAWN_SHARE * view_m + Vec2::splat(0.3);
            seen.extend(school.fish.iter().filter_map(|fish| {
                let at_m = home_m + fish.at_m;
                at_m.abs().cmple(shown_m).all().then(|| SeenFish {
                    at_m,
                    fish: fish.clone(),
                })
            }));
        }
        seen
    }

    /// Finds the schools of the cells within `reach_m` that are not known yet.
    fn find(
        &mut self,
        geometry: WorldGeometry,
        seed: u64,
        time_s: f64,
        camera_m: Vec2,
        reach_m: Vec2,
    ) {
        let columns = (geometry.width_m() / CELL_M).ceil();
        let cell_m = geometry.width_m() / columns;
        let columns = columns as i64;
        let cell = |at_m: Vec2| (at_m.as_dvec2() / cell_m).floor().as_i64vec2();
        let (first, last) = (cell(camera_m - reach_m), cell(camera_m + reach_m));
        let near: Vec<_> = (first.y..=last.y)
            .flat_map(|row| (first.x..=last.x).map(move |column| (row, column)))
            .map(|(row, column)| I64Vec2::new(column.rem_euclid(columns), row))
            .collect();
        for &cell in &near {
            if !self.known.contains(&cell) && !self.schools.iter().any(|school| school.cell == cell)
            {
                self.schools
                    .extend(School::of_cell(geometry, seed, time_s, cell, cell_m as f32));
            }
        }
        self.known = near;
    }
}

impl School {
    fn of_cell(
        geometry: WorldGeometry,
        seed: u64,
        time_s: f64,
        cell: I64Vec2,
        cell_m: f32,
    ) -> Option<Self> {
        let mut random = Random(
            seed ^ (cell.x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (cell.y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
        );
        let warmth = random.between(0.0, 1.0);
        let elevation_m = |at_m: Vec2| {
            game::procedural_terrain_elevation_m(geometry, seed, wrapped(geometry, at_m))
        };
        let home_m = (0..3)
            .map(|_| {
                let within = Vec2::new(random.between(0.0, 1.0), random.between(0.0, 1.0));
                wrapped(geometry, (cell.as_vec2() + within) * cell_m)
            })
            .find(|&at_m| HOME_DEPTHS_M.contains(&-elevation_m(at_m)))?;
        let tick = (time_s * TICKS_PER_SECOND as f64) as u64;
        let here = game::procedural_world_environment(geometry, seed, tick, home_m);
        if !welcoming(geometry, &here, warmth) {
            return None;
        }
        let bed_m = std::array::from_fn(|index| {
            let point = Vec2::new((index % BED_POINTS) as f32, (index / BED_POINTS) as f32);
            elevation_m(home_m + BED_SPACING_M * point - RANGE_M)
        });
        let mut school = Self {
            cell,
            home_m,
            bed_m,
            phase: random.between(0.0, 1000.0),
            fish: Vec::new(),
            since_steered_s: 0.0,
        };
        // An even spread over an ellipse, already heading one way.
        let count = random.between(70.0, 170.0);
        let middle_m = school.goal_m(time_s);
        let heading = (school.goal_m(time_s + 1.0) - middle_m).normalize_or(Vec2::X);
        for index in 0..count as usize {
            let radius_m = 0.27 * (index as f32 + 0.5).sqrt();
            let stray_m = Vec2::new(random.between(-0.12, 0.12), random.between(-0.12, 0.12));
            let out_m = radius_m * Vec2::from_angle(2.399_963 * index as f32) + stray_m;
            let turned = Vec2::from_angle(random.between(-0.3, 0.3)).rotate(heading);
            school.fish.push(Fish {
                at_m: middle_m + (Vec2::new(1.5, 0.67) * out_m).rotate(heading),
                forward: turned,
                speed_m_s: 0.5,
                turn_rad_s: 0.0,
                wanted_speed_m_s: 0.5,
                alarm: 0.0,
                beat_rad: random.between(0.0, TAU),
                length_m: random.between(0.34, 0.48),
                level_m: random.between(0.0, 0.25),
                shade: random.between(0.0, 1.0),
            });
        }
        Some(school)
    }

    /// Where the fish that lead are going, which wanders about the home.
    fn goal_m(&self, time_s: f64) -> Vec2 {
        let turns =
            |period_s: f64, start: f32| ((time_s / period_s).fract() as f32 * TAU + start).sin();
        5.0 * Vec2::new(
            turns(53.0, self.phase) + 0.5 * turns(23.0, 2.0 * self.phase),
            turns(61.0, 3.0 * self.phase) + 0.5 * turns(19.0, 5.0 * self.phase),
        )
    }

    /// The bed's elevation and slope `at_m` from the home.
    fn bed(&self, at_m: Vec2) -> (f32, Vec2) {
        let last = (BED_POINTS - 1) as f32;
        let at = ((at_m + RANGE_M) / BED_SPACING_M).clamp(Vec2::ZERO, Vec2::splat(last));
        let corner = at.floor().min(Vec2::splat(last - 1.0));
        let share = at - corner;
        let point = |x: usize, y: usize| {
            self.bed_m[(corner.y as usize + y) * BED_POINTS + corner.x as usize + x]
        };
        let (low, high) = (point(1, 0) - point(0, 0), point(1, 1) - point(0, 1));
        let west = point(0, 0) + share.x * low;
        let east = point(0, 1) + share.x * high;
        (
            west + share.y * (east - west),
            Vec2::new(low + share.y * (high - low), east - west) / BED_SPACING_M,
        )
    }

    fn swim(&mut self, dt: f32, time_s: f64, water_m: f32, home_m: Vec2, hulls: &[Hull]) {
        self.since_steered_s += dt;
        if self.since_steered_s >= STEER_S {
            self.since_steered_s %= STEER_S;
            self.steer(time_s, water_m, home_m, hulls);
        }
        for fish in &mut self.fish {
            let response = 2.0 + 10.0 * fish.alarm;
            fish.speed_m_s += (fish.wanted_speed_m_s - fish.speed_m_s) * (response * dt).min(1.0);
            fish.forward = Vec2::from_angle(fish.turn_rad_s * dt)
                .rotate(fish.forward)
                .normalize();
            fish.at_m += fish.speed_m_s * dt * fish.forward;
            // Fish cover U = L (3 f - 4) / 4 (Bainbridge 1958, J. Exp. Biol.
            // 35) at f beats a second.
            let beats = (4.0 * fish.speed_m_s / fish.length_m + 4.0) / 3.0;
            fish.beat_rad = (fish.beat_rad + TAU * beats * dt) % TAU;
        }
    }

    fn steer(&mut self, time_s: f64, water_m: f32, home_m: Vec2, hulls: &[Hull]) {
        let goal_m = self.goal_m(time_s);
        // Schools travel for a while, then slow down and feed, each its way.
        let travels = 0.5 + 0.5 * (time_s / 37.0 + f64::from(self.phase)).sin() as f32;
        let others: Vec<_> = self
            .fish
            .iter()
            .map(|fish| (fish.at_m, fish.forward, fish.level_m))
            .collect();
        let steered: Vec<_> = (0..self.fish.len())
            .map(|index| {
                let fish = &self.fish[index];
                let near_m = 1.5 * fish.length_m;
                let (mut away, mut along, mut toward) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
                let mut neighbours = 1.0;
                for (other, &(at_m, forward, level_m)) in others.iter().enumerate() {
                    let offset_m = at_m - fish.at_m;
                    let flat = offset_m.length_squared();
                    if flat > 1.6 * 1.6 || other == index {
                        continue;
                    }
                    // Fish at other levels pass above and below each other.
                    let drop_m = level_m - fish.level_m;
                    let distance_m = (flat + drop_m * drop_m).sqrt().max(0.02);
                    let direction = offset_m / distance_m;
                    if distance_m < near_m {
                        away -= direction * (1.0 - distance_m / near_m);
                    } else {
                        toward += direction;
                    }
                    neighbours += 1.0;
                    along += forward / (0.3 + distance_m);
                }
                // Those that know the way are one in five.
                let leads = if index % 5 == 0 { 1.0 } else { 0.12 };
                let to_goal = (goal_m - fish.at_m).clamp_length_max(3.0) / 3.0;
                let noise = 0.25
                    * (1.3 - travels)
                    * ((time_s % 1000.0) as f32 * (0.9 + fish.shade) + 40.0 * fish.shade).sin();
                let mut wanted = fish.forward
                    + noise * fish.forward.perp()
                    + 2.2 * away
                    + (1.0 + 1.2 * travels) * along.normalize_or_zero()
                    + 0.8 * toward / neighbours
                    + leads * to_goal;
                let (bed_m, slope) = self.bed(fish.at_m);
                let shallow = (SHALLOWEST_M + 0.5 - (water_m - bed_m)).clamp(0.0, 1.0);
                wanted -= 4.0 * shallow * slope.normalize_or_zero();
                let mut alarm = 0.0_f32;
                for hull in hulls {
                    let keel = hull.bow_m - hull.stern_m;
                    let from_stern = home_m + fish.at_m - hull.stern_m;
                    let share = (from_stern.dot(keel) / keel.length_squared()).clamp(0.0, 1.0);
                    let off_m = from_stern - share * keel;
                    let speed = hull.velocity_m_s.length();
                    let reach_m = 1.6 + (1.1 * speed).min(3.2);
                    let near = 1.0 - off_m.length() / reach_m;
                    if near > 0.0 {
                        // Aside rather than ahead of the bow, where the boat
                        // would follow.
                        let course = hull.velocity_m_s.normalize_or_zero();
                        let off = off_m.normalize_or(fish.forward);
                        let aside = off - 0.8 * off.dot(course).max(0.0) * course;
                        wanted += 6.0 * near.sqrt() * aside;
                        alarm = alarm.max((2.0 * near).min(1.0) * (0.3 + 0.35 * speed).min(1.0));
                    }
                }
                let alarm = alarm.max(fish.alarm - STEER_S / 1.5);
                let limit = 1.8 + 9.0 * alarm;
                let turn = fish.forward.angle_to(wanted.normalize_or(fish.forward));
                let behind = toward.dot(fish.forward) / neighbours;
                let cruise = fish.length_m * (1.0 + 1.0 * travels) * (1.0 + 0.5 * behind);
                (
                    ((2.5 + 4.0 * alarm) * turn).clamp(-limit, limit),
                    cruise * (1.0 - alarm) + 2.6 * alarm,
                    alarm,
                )
            })
            .collect();
        for (fish, (turn, speed, alarm)) in self.fish.iter_mut().zip(steered) {
            // Its body bends into a turn, not at once.
            fish.turn_rad_s += 0.45 * (turn - fish.turn_rad_s);
            fish.wanted_speed_m_s = speed;
            fish.alarm = alarm;
        }
    }
}

/// Whether a school whose fish bear the cold by `warmth`, from 0 to 1, is
/// about: in water warm enough, by day.
fn welcoming(geometry: WorldGeometry, here: &WorldEnvironment, warmth: f32) -> bool {
    let sun = game::celestial_directions_at_height(
        geometry,
        game::celestial_orbit(here.celestial),
        here.celestial,
        0.0,
    )
    .0;
    let needed_c = WATER_C[0] + warmth * (WATER_C[1] - WATER_C[0]);
    sun[2] > LOWEST_SUN
        && here.surface_climate.water_temperature_c > needed_c
        && here.surface_climate.polar_ice_closure <= 0.0
}

fn wrapped(geometry: WorldGeometry, position_m: Vec2) -> Vec2 {
    Vec2::from(
        geometry
            .wrap_position_m(position_m.as_dvec2().to_array())
            .map(|m| m as f32),
    )
}

/// SplitMix64.
struct Random(u64);

impl Random {
    fn between(&mut self, low: f32, high: f32) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        low + (high - low) * ((bits ^ (bits >> 31)) >> 40) as f32 / (1 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u64 = 0x5eed;
    const VIEW_M: Vec2 = Vec2::new(26.7, 15.0);

    fn world() -> WorldGeometry {
        WorldGeometry::new(64_000.0, 64_000.0).unwrap()
    }

    /// Schools about the world by day in no particular order, each with a time
    /// at which it is there.
    fn homes() -> impl Iterator<Item = (f64, Vec2)> {
        let mut random = Random(1);
        std::iter::repeat_with(move || {
            let time_s = 60.0 * f64::from(random.between(0.0, 60_000.0));
            let place = Vec2::new(random.between(-450.0, 450.0), random.between(-300.0, 300.0));
            (time_s, place.floor().as_i64vec2())
        })
        .filter_map(|(time_s, cell)| {
            let columns = (world().width_m() / CELL_M).ceil();
            let cell_m = (world().width_m() / columns) as f32;
            let cell = I64Vec2::new(cell.x.rem_euclid(columns as i64), cell.y);
            School::of_cell(world(), SEED, time_s, cell, cell_m)
                .map(|school| (time_s, school.home_m))
        })
    }

    fn places(fish: &[SeenFish]) -> Vec<Vec2> {
        fish.iter().map(|fish| fish.at_m).collect()
    }

    /// The mean distance from each fish to the nearest other.
    fn spacing_m(fish: &[SeenFish]) -> f32 {
        let places = places(fish);
        let nearest = |at_m: Vec2| {
            places
                .iter()
                .map(|other_m| other_m.distance(at_m))
                .filter(|&distance_m| distance_m > 0.0)
                .fold(f32::INFINITY, f32::min)
        };
        places.iter().map(|&at_m| nearest(at_m)).sum::<f32>() / places.len() as f32
    }

    #[test]
    fn a_school_keeps_together() {
        for (start_s, home_m) in homes().take(4) {
            let mut schools = Schools::default();
            let view_m = Vec2::splat(40.0);
            let mut fish = schools.update(world(), SEED, start_s, home_m, view_m, &[]);
            for frame in 1..=1800 {
                let time_s = start_s + f64::from(frame) / 30.0;
                let before = std::mem::replace(
                    &mut fish,
                    schools.update(world(), SEED, time_s, home_m, view_m, &[]),
                );
                if frame % 30 == 0 {
                    // No fish shows up in the middle of the view.
                    for here in fish.iter().filter(|fish| fish.at_m.length() < 18.0) {
                        assert!(
                            before
                                .iter()
                                .any(|fish| fish.at_m.distance(here.at_m) < 0.1)
                        );
                    }
                }
            }
            let spacing_m = spacing_m(&fish);
            assert!(
                (0.15..0.6).contains(&spacing_m),
                "{spacing_m} m apart at {home_m}"
            );
        }
    }

    #[test]
    fn a_school_turns_back_from_a_beach() {
        for (start_s, home_m) in homes().take(4) {
            let mut schools = Schools::default();
            schools.update(world(), SEED, start_s, home_m, VIEW_M, &[]);
            let school = &mut schools.schools[0];
            // It starts in the west, clear of the beach.
            for fish in &mut school.fish {
                fish.at_m.x = -5.0 - 0.5 * fish.at_m.x.abs();
            }
            // Two metres deep at the home and dry from 5 m east of it on. The
            // school's way leads up to 7.5 m east.
            school.bed_m = std::array::from_fn(|index| {
                0.4 * (BED_SPACING_M * (index % BED_POINTS) as f32 - RANGE_M) - 2.0
            });
            for frame in 1..=3600 {
                school.swim(
                    1.0 / 30.0,
                    start_s + f64::from(frame) / 30.0,
                    0.0,
                    Vec2::ZERO,
                    &[],
                );
                let stranded = school.fish.iter().filter(|fish| fish.at_m.x > 4.0).count();
                assert_eq!(stranded, 0, "after {} s", frame / 30);
            }
        }
    }

    #[test]
    fn a_school_parts_for_a_hull_and_closes_up_behind_it() {
        for (start_s, home_m) in homes().take(5) {
            let mut schools = Schools::default();
            let view_m = Vec2::splat(40.0);
            let mut update = |after_s: f32, hull: &[Hull]| {
                schools.update(
                    world(),
                    SEED,
                    start_s + f64::from(after_s),
                    home_m,
                    view_m,
                    hull,
                )
            };
            let mut fish = update(0.0, &[]);
            let middle_m = places(&fish).iter().sum::<Vec2>() / fish.len() as f32;
            let calm_m = spacing_m(&fish);
            let mut fastest_m_s = 0.0_f32;
            for frame in 1..=300 {
                let after_s = frame as f32 / 30.0;
                let hull = Hull {
                    bow_m: middle_m + Vec2::new(3.0 * after_s - 13.0, 0.0),
                    stern_m: middle_m + Vec2::new(3.0 * after_s - 17.0, 0.0),
                    velocity_m_s: 3.0 * Vec2::X,
                };
                fish = update(after_s, &[hull]);
                let under = fish
                    .iter()
                    .filter(|fish| {
                        let from_stern = fish.at_m - hull.stern_m;
                        (0.5..4.0).contains(&from_stern.x) && from_stern.y.abs() < 0.6
                    })
                    .count();
                assert!(under <= 3, "{under} fish under the hull after {after_s} s");
                fastest_m_s = fish
                    .iter()
                    .map(|fish| fish.fish.speed_m_s)
                    .fold(fastest_m_s, f32::max);
            }
            assert!(fastest_m_s > 2.0, "{fastest_m_s} m/s in flight");
            for frame in 1..=600 {
                fish = update(10.0 + frame as f32 / 30.0, &[]);
            }
            assert!(spacing_m(&fish) < 1.5 * calm_m);
        }
    }

    #[test]
    fn everyone_who_arrives_finds_the_same_schools() {
        let (time_s, home_m) = homes().next().unwrap();
        let mut from_elsewhere = Schools::default();
        from_elsewhere.update(world(), SEED, time_s - 500.0, home_m + 900.0, VIEW_M, &[]);
        let found = from_elsewhere.update(world(), SEED, time_s, home_m, VIEW_M, &[]);
        let new = Schools::default().update(world(), SEED, time_s, home_m, VIEW_M, &[]);
        assert!(!new.is_empty());
        assert_eq!(places(&new), places(&found));
    }

    #[test]
    fn no_school_is_about_by_night_or_in_freezing_water() {
        let mut random = Random(2);
        // Of 40 views over shallows each: by day and by night in warm water,
        // and by day in freezing water.
        let mut views = [0; 3];
        let mut with_fish = [0; 3];
        while views != [40; 3] {
            let at_m = Vec2::new(random.between(-32e3, 32e3), random.between(-32e3, 32e3));
            let elevation_m = game::procedural_terrain_elevation_m(world(), SEED, at_m);
            if !HOME_DEPTHS_M.contains(&-elevation_m) {
                continue;
            }
            let time_s = 60.0 * f64::from(random.between(0.0, 60_000.0));
            let tick = (time_s * TICKS_PER_SECOND as f64) as u64;
            let here = game::procedural_world_environment(world(), SEED, tick, at_m);
            let sun = game::celestial_lighting(here.celestial).sun_direction[2];
            let water_c = here.surface_climate.water_temperature_c;
            let holds = [
                sun > 0.0 && water_c > 15.0,
                sun < -0.1 && water_c > 15.0,
                sun > 0.0 && water_c < 5.0,
            ];
            let Some(kind) = (0..3).find(|&kind| holds[kind] && views[kind] < 40) else {
                continue;
            };
            let fish = Schools::default().update(world(), SEED, time_s, at_m, VIEW_M, &[]);
            views[kind] += 1;
            with_fish[kind] += i32::from(!fish.is_empty());
        }
        assert!(with_fish[0] >= 5, "{with_fish:?}");
        assert_eq!(with_fish[1..], [0, 0]);
    }
}
