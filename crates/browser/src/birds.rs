//! Gulls near coasts: seen, never felt. Each client flies its own few around
//! its view with a small flight model, started as if it had been running.
//!
//! The model flies each bird through the air the wind carries: gliding costs
//! height by a gull's glide polar, flapping buys it back in bursts, and a turn
//! comes from banking, at g tan φ / V. What a bird does next is drawn at
//! random from what gulls do about a boat: pass, wheel, or hang in the wind.
//!
//! Compromises: one species, the herring gull, stands for every coast's gulls;
//! the birds gather about the view, as gulls look over a boat, rather than at
//! a real density, which would show one every few minutes; they keep clear of
//! boats, which are drawn over a bird that still crosses one; and lift along
//! coasts and over waves is one rate that grows with the wind.

use std::f32::consts::{PI, TAU};

use game::WorldEnvironment;
use rapier2d_f64::glamx::Vec2;
use simulation::{TICKS_PER_SECOND, WorldGeometry};

const GRAVITY_M_S2: f32 = 9.81;
/// Beyond this a gull and all but the faintest of its shadow lie outside the
/// view.
const GONE_M: f32 = 120.0;
/// About as fast as a herring gull flies for more than moments.
const TOP_SPEED_M_S: f32 = 14.5;
const STEP_S: f32 = 1.0 / 30.0;
/// How long the birds fly unseen before their first frame.
const WARM_UP_S: f32 = 25.0;
/// How near a gull may pass a boat's middle: a dinghy's half length and half
/// a wingspan, with room.
const BOAT_CLEARANCE_M: f32 = 5.5;

/// What a gull is up to, in metres from the view's centre, which follows the
/// player's boat.
#[derive(Clone, Copy, Debug)]
enum Task {
    /// Fly over a point and beyond.
    Pass { to_m: Vec2 },
    /// Circle a point, `sense` 1 anticlockwise.
    Wheel {
        centre_m: Vec2,
        radius_m: f32,
        sense: f32,
    },
    /// Hang into the wind beside a point.
    Hang { at_m: Vec2 },
    /// Fly off for good.
    Leave { direction: Vec2 },
}

#[derive(Clone, Debug)]
pub(crate) struct Gull {
    /// From the view's centre.
    pub position_m: Vec2,
    pub height_m: f32,
    ground_m: f32,
    pub heading_rad: f32,
    airspeed_m_s: f32,
    /// Positive banks and turns left.
    pub bank_rad: f32,
    bank_rate_rad_s: f32,
    /// The wing beat's strength, 0 gliding to 1 flapping.
    pub beat: f32,
    pub beat_phase_rad: f32,
    beating: bool,
    beat_age_s: f32,
    /// How far the wings are drawn in to lose height, 0 to 1.
    pub tuck: f32,
    pub scale: f32,
    /// Where the head looks, from straight ahead.
    pub gaze_rad: f32,
    task: Task,
    task_left_s: f32,
    cruise_height_m: f32,
    wobble_phase_rad: f32,
}

#[derive(Default)]
pub(crate) struct Gulls {
    pub gulls: Vec<Gull>,
    /// The last frame's clock and view centre.
    seen: Option<(f64, Vec2)>,
    centre_velocity_m_s: Vec2,
    surroundings: Option<Surroundings>,
    /// Whose ground is looked up this frame.
    turn: usize,
    random: Random,
}

/// What the birds need to know of the place, found again every second.
#[derive(Clone, Copy)]
struct Surroundings {
    age_s: f32,
    /// How near land is, 1 beside it to 0, and how far the view has moved
    /// since that was found: many ground heights, so not found every time.
    coast: f32,
    moved_m: Vec2,
    wind_m_s: Vec2,
    count: usize,
}

/// A boat, from the view's centre, and its velocity over the ground.
pub(crate) type BoatToAvoid = (Vec2, Vec2);

impl Gulls {
    pub fn update(
        &mut self,
        world_geometry: WorldGeometry,
        match_seed: u64,
        time_s: f64,
        camera_m: Vec2,
        boats: &[BoatToAvoid],
    ) {
        let ground_m = |at_m: Vec2| {
            game::procedural_ground_elevation_m(
                world_geometry,
                match_seed,
                time_s,
                wrapped(world_geometry, camera_m + at_m),
            )
            .max(0.0)
        };
        let moved = self.seen.map(|(then_s, camera_then_m)| {
            let moved = (camera_m - camera_then_m).as_dvec2();
            (
                (time_s - then_s) as f32,
                Vec2::from(
                    world_geometry
                        .minimum_image_displacement_m(moved.to_array())
                        .map(|m| m as f32),
                ),
            )
        });
        self.seen = Some((time_s, camera_m));
        // The world clock steps back a little after a gap in the connection.
        let continues = moved.is_some_and(|(dt, by_m)| dt.abs() < 1.0 && by_m.length() < 30.0);
        if !continues {
            self.random = Random::new(match_seed ^ (time_s / 60.0) as u64);
            self.centre_velocity_m_s = boats
                .iter()
                .min_by(|a, b| a.0.length().total_cmp(&b.0.length()))
                .map_or(Vec2::ZERO, |boat| boat.1);
            let surroundings = Surroundings::at(world_geometry, match_seed, time_s, camera_m, None);
            self.surroundings = Some(surroundings);
            self.gulls.clear();
            for _ in 0..surroundings.count {
                let start_m = Vec2::from_angle(self.random.between(0.0, TAU))
                    * self.random.between(10.0, 50.0);
                let gull = self.arrival(start_m, surroundings.wind_m_s);
                self.gulls.push(gull);
            }
            for gull in &mut self.gulls {
                gull.ground_m = ground_m(gull.position_m);
                gull.height_m += gull.ground_m;
            }
            for _ in 0..(WARM_UP_S / STEP_S) as usize {
                self.step(STEP_S, surroundings.wind_m_s, boats);
            }
            return;
        }
        let (dt, moved_m) = moved.unwrap();
        for gull in &mut self.gulls {
            gull.position_m -= moved_m;
        }
        let mut surroundings = self.surroundings.unwrap();
        surroundings.moved_m += moved_m;
        self.surroundings = Some(surroundings);
        if dt <= 0.0 {
            return;
        }
        self.centre_velocity_m_s += (moved_m / dt - self.centre_velocity_m_s) * dt.min(1.0);
        surroundings.age_s += dt;
        if surroundings.age_s > 1.0 {
            surroundings = Surroundings::at(
                world_geometry,
                match_seed,
                time_s,
                camera_m,
                Some(surroundings).filter(|before| before.moved_m.length() < 50.0),
            );
        }
        self.surroundings = Some(surroundings);
        for gull in &mut self.gulls {
            // The steps carry the bird along with a centre moving steadily.
            gull.position_m += self.centre_velocity_m_s * dt;
        }
        // Looks a second ahead, so a rising shore is climbed in time.
        self.turn = self.turn.wrapping_add(1);
        let turn = self.turn;
        if let Some(gull) = self.gulls.get_mut(turn % 8) {
            let ahead_m = Vec2::from_angle(gull.heading_rad) * gull.airspeed_m_s;
            gull.ground_m = ground_m(gull.position_m + ahead_m);
        }
        self.keep_count(surroundings);
        let steps = (dt / STEP_S).ceil();
        for _ in 0..steps as usize {
            self.step(dt / steps, surroundings.wind_m_s, boats);
        }
        self.gulls.retain(|gull| {
            !matches!(gull.task, Task::Leave { .. }) || gull.position_m.length() < GONE_M
        });
    }

    fn keep_count(&mut self, surroundings: Surroundings) {
        let staying = self
            .gulls
            .iter()
            .filter(|gull| !matches!(gull.task, Task::Leave { .. }))
            .count();
        if staying < surroundings.count {
            let start_m = Vec2::from_angle(self.random.between(0.0, TAU)) * GONE_M;
            let gull = self.arrival(start_m, surroundings.wind_m_s);
            self.gulls.push(gull);
        } else if staying > surroundings.count {
            // Mostly with the wind, against which it might not get away.
            let direction = Vec2::from_angle(self.random.between(0.0, TAU))
                + 0.3 * (surroundings.wind_m_s - self.centre_velocity_m_s);
            if let Some(gull) = self
                .gulls
                .iter_mut()
                .find(|gull| !matches!(gull.task, Task::Leave { .. }))
            {
                gull.task = Task::Leave { direction };
                gull.task_left_s = f32::INFINITY;
                gull.cruise_height_m += 8.0;
            }
        }
    }

    fn arrival(&mut self, start_m: Vec2, wind_m_s: Vec2) -> Gull {
        let random = &mut self.random;
        let height_m = random.between(5.0, 14.0);
        let to_m = Vec2::from_angle(random.between(0.0, TAU)) * random.between(6.0, 12.0);
        let mut gull = Gull {
            position_m: start_m,
            height_m,
            ground_m: 0.0,
            heading_rad: 0.0,
            airspeed_m_s: 10.0,
            bank_rad: 0.0,
            bank_rate_rad_s: 0.0,
            beat: 0.0,
            beat_phase_rad: random.between(0.0, TAU),
            beating: false,
            beat_age_s: 0.0,
            tuck: 0.0,
            scale: random.between(0.93, 1.05),
            gaze_rad: 0.0,
            task: Task::Pass { to_m },
            task_left_s: 60.0,
            cruise_height_m: height_m,
            wobble_phase_rad: random.between(0.0, TAU),
        };
        gull.heading_rad = air_for_course(to_m - start_m, wind_m_s, 10.0).to_angle();
        gull
    }

    fn step(&mut self, dt: f32, wind_m_s: Vec2, boats: &[BoatToAvoid]) {
        let positions_m: Vec<Vec2> = self.gulls.iter().map(|gull| gull.position_m).collect();
        let hangs = |gull: &Gull| matches!(gull.task, Task::Hang { .. });
        // One at a time: more, all facing the wind, look like a formation.
        let mut hanging = self.gulls.iter().any(hangs);
        for gull in &mut self.gulls {
            // Gulls in company keep some wingspans apart.
            let apart_m_s = positions_m
                .iter()
                .map(|&other_m| gull.position_m - other_m)
                .filter(|away| (0.01..5.0).contains(&away.length()))
                .map(|away| away.normalize() * (5.0 - away.length()))
                .sum();
            gull.task_left_s -= dt;
            let passed = matches!(gull.task, Task::Pass { to_m }
                if (to_m - gull.position_m).length() < 8.0);
            if gull.task_left_s < 0.0 || passed {
                gull.choose_task(
                    &mut self.random,
                    wind_m_s - self.centre_velocity_m_s,
                    !hanging,
                );
                hanging |= hangs(gull);
            }
            gull.fly(dt, wind_m_s, self.centre_velocity_m_s, apart_m_s, boats);
        }
    }
}

impl Gull {
    /// `wind_m_s` is the wind over the moving view.
    fn choose_task(&mut self, random: &mut Random, wind_m_s: Vec2, may_hang: bool) {
        // Light airs are for circling; a breeze carries a gull that hangs in
        // it, and would sweep a circling one away.
        let wind = wind_m_s.length();
        let away = self.position_m.length() > 45.0;
        let wheels = if wind < 6.5 { 2.5 } else { 0.0 };
        let hangs = if may_hang && (5.5..13.0).contains(&wind) {
            2.5
        } else {
            0.0
        };
        let choice = random.between(0.0, wheels + hangs + 2.5);
        if choice < wheels {
            let radius_m = random.between(8.0, 14.0);
            // Around the boat or beside it, but not across it.
            let reach_m = radius_m - BOAT_CLEARANCE_M;
            let centre_m = if random.between(0.0, 1.0) < 0.5 {
                random.between(0.0, reach_m)
            } else {
                radius_m + BOAT_CLEARANCE_M + random.between(0.0, 2.0)
            };
            self.task = Task::Wheel {
                centre_m: Vec2::from_angle(random.between(0.0, TAU)) * centre_m,
                radius_m,
                sense: if random.between(0.0, 1.0) < 0.5 {
                    -1.0
                } else {
                    1.0
                },
            };
            self.task_left_s = random.between(8.0, 24.0);
            self.cruise_height_m = random.between(5.0, 16.0);
        } else if choice > wheels + hangs {
            // From afar over the view; from near it, out and past.
            let distance_m = if away {
                random.between(0.0, 9.0)
            } else {
                random.between(20.0, 55.0)
            };
            self.task = Task::Pass {
                to_m: Vec2::from_angle(random.between(0.0, TAU)) * distance_m,
            };
            self.task_left_s = 25.0;
            self.cruise_height_m = if random.between(0.0, 1.0) < 0.45 {
                random.between(2.0, 4.5)
            } else {
                random.between(5.0, 16.0)
            };
        } else {
            self.task = Task::Hang {
                at_m: Vec2::from_angle(random.between(0.0, TAU)) * random.between(6.0, 9.5),
            };
            self.task_left_s = random.between(10.0, 26.0);
            self.cruise_height_m = random.between(3.0, 9.0);
        }
    }

    fn fly(
        &mut self,
        dt: f32,
        wind_m_s: Vec2,
        centre_m_s: Vec2,
        apart_m_s: Vec2,
        boats: &[BoatToAvoid],
    ) {
        self.wobble_phase_rad += dt;
        let wobble = self.wobble_phase_rad;
        // Gusts and eddies a bird rides, about a tenth of the wind.
        let gust_m_s = (0.25 + 0.09 * wind_m_s.length())
            * Vec2::new(
                (0.7 * wobble).sin() + (1.7 * wobble + 1.0).sin(),
                (0.9 * wobble + 2.0).sin() + (2.1 * wobble).sin(),
            )
            * 0.6;
        let wind_m_s = wind_m_s + gust_m_s;

        // The air velocity that would do what the task asks.
        let air = Vec2::from_angle(self.heading_rad) * self.airspeed_m_s;
        let over_ground = air + wind_m_s;
        let past_centre = over_ground - centre_m_s;
        let still_wind = wind_m_s - centre_m_s;
        let mut wanted: Vec2 = match self.task {
            Task::Pass { to_m } => air_for_course(to_m - self.position_m, still_wind, 10.5),
            Task::Leave { direction } => air_for_course(direction, still_wind, 11.0),
            Task::Hang { at_m } => (at_m - self.position_m) / 2.2 - still_wind,
            Task::Wheel {
                centre_m,
                radius_m,
                sense,
            } => {
                // Steers for where it will be once it has banked.
                let out = self.position_m + 0.7 * past_centre - centre_m;
                let distance_m = out.length().max(0.1);
                let around = sense * out.perp() / distance_m;
                let inward =
                    -out / distance_m * ((distance_m - radius_m) / radius_m).clamp(-1.0, 1.5);
                air_for_course(around + inward, still_wind, 9.0)
            }
        } + apart_m_s;
        for &(boat_m, boat_m_s) in boats {
            // A course inside the cone of courses that pass too near turns
            // to the cone's edge on the side the bird already passes.
            let to_boat = boat_m - self.position_m;
            let distance_m = to_boat.length();
            let closing = over_ground - boat_m_s;
            if distance_m < BOAT_CLEARANCE_M + 3.0 * closing.length() {
                let near = BOAT_CLEARANCE_M / distance_m.max(0.1);
                let cone = near.min(1.0).asin() + (0.8 * (near - 1.0)).clamp(0.0, 1.2);
                let side = if closing.perp_dot(to_boat) > 0.0 {
                    -1.0
                } else {
                    1.0
                };
                let course = wanted + wind_m_s - boat_m_s;
                let off = side * angle_between(course.to_angle(), to_boat.to_angle());
                if off < cone && off > -cone {
                    let clear = Vec2::from_angle(side * (cone - off)).rotate(course);
                    wanted = clear + boat_m_s - wind_m_s;
                }
            }
        }

        // It banks to turn.
        let error = angle_between(wanted.to_angle(), self.heading_rad);
        let turn = (error / 0.8).clamp(-1.6, 1.6);
        let bank = (self.airspeed_m_s * turn / GRAVITY_M_S2)
            .atan()
            .clamp(-0.95, 0.95)
            + 0.05 * (2.3 * wobble + 0.7).sin() * (0.4 + 0.1 * wind_m_s.length());
        self.bank_rate_rad_s += (24.0 * (bank - self.bank_rad) - 8.0 * self.bank_rate_rad_s) * dt;
        self.bank_rad += self.bank_rate_rad_s * dt;
        self.heading_rad += GRAVITY_M_S2 * self.bank_rad.tan() / self.airspeed_m_s * dt;
        self.gaze_rad += (0.5 * error.clamp(-1.0, 1.0) + 0.3 * (0.6 * wobble).sin().powi(5)
            - self.gaze_rad)
            * (3.0 * dt);

        let speed = wanted.length().clamp(6.8, TOP_SPEED_M_S);
        let faster = (speed - self.airspeed_m_s).clamp(-1.5, 1.5) * 0.8;
        self.airspeed_m_s += faster * dt;

        // A herring gull's glide polar: a best glide of 11 to 1 at 10.5 m/s
        // and a least sink of 0.83 m/s at 8 m/s (after Pennycuick 2008,
        // Modelling the Flying Bird). Banked wings lift more, so drag more.
        let load = 1.0 / self.bank_rad.cos();
        let v = self.airspeed_m_s;
        let sink = 4.1e-4 * v.powi(3) + 5.0 * load * load / v;
        let lift = 0.9 * (1.0 - (-0.012 * wind_m_s.length_squared()).exp());
        let low = self.ground_m + self.cruise_height_m - self.height_m;
        self.beat_age_s += dt;
        if self.beat_age_s > 0.9 && self.beating != (low > if self.beating { -0.6 } else { 0.9 }) {
            self.beating = !self.beating;
            self.beat_age_s = 0.0;
        }
        self.beat += (f32::from(self.beating) - self.beat) * (6.0 * dt).min(1.0);
        self.beat_phase_rad = (self.beat_phase_rad + TAU * 2.9 / self.scale * dt) % TAU;
        self.tuck += ((-0.3 * (low + 2.0)).clamp(0.0, 1.0) - self.tuck) * (2.0 * dt);
        let climb = 2.3 * self.beat + lift - sink - self.tuck - v * faster / GRAVITY_M_S2;
        // Keeps clear of the ground without a jump where the ground does.
        let clear = (3.0 * (self.ground_m + 1.2 - self.height_m)).min(5.0);
        self.height_m += climb.max(clear) * dt;
        self.position_m += past_centre * dt;
    }
}

impl Surroundings {
    fn at(
        world_geometry: WorldGeometry,
        match_seed: u64,
        time_s: f64,
        camera_m: Vec2,
        before: Option<Self>,
    ) -> Self {
        let tick = (time_s * TICKS_PER_SECOND as f64) as u64;
        let here = game::procedural_world_environment(world_geometry, match_seed, tick, camera_m);
        let (coast, moved_m) = before.map_or_else(
            || {
                let coast =
                    coast_nearness(world_geometry, match_seed, camera_m, here.water_height_m);
                (coast, Vec2::ZERO)
            },
            |before| (before.coast, before.moved_m),
        );
        Self {
            age_s: 0.0,
            coast,
            moved_m,
            wind_m_s: here.environment.true_wind_velocity_m_s.as_vec2(),
            count: gull_count(world_geometry, match_seed, time_s, coast, &here),
        }
    }
}

/// From 1 at land to 0 about 2 km off it, by the nearest of a few rings that
/// touches land.
fn coast_nearness(
    world_geometry: WorldGeometry,
    match_seed: u64,
    camera_m: Vec2,
    water_height_m: f32,
) -> f32 {
    [0.0, 100.0, 250.0, 500.0, 1000.0, 1800.0]
        .into_iter()
        .find(|&radius_m| {
            (0..8).any(|direction| {
                let at_m = camera_m + radius_m * Vec2::from_angle(TAU / 8.0 * direction as f32);
                game::procedural_terrain_elevation_m(
                    world_geometry,
                    match_seed,
                    wrapped(world_geometry, at_m),
                ) > water_height_m
            })
        })
        .map_or(0.0, |distance_m| 1.0 - distance_m / 2400.0)
}

/// How many gulls look over a boat: a few near land by day, fewer as wind and
/// rain send them to shelter, and none by night or over ice.
fn gull_count(
    world_geometry: WorldGeometry,
    match_seed: u64,
    time_s: f64,
    coast: f32,
    here: &WorldEnvironment,
) -> usize {
    let sun = game::celestial_directions_at_height(
        world_geometry,
        game::celestial_orbit(here.celestial),
        here.celestial,
        0.0,
    )
    .0;
    let day = f32::from(sun[2] > -0.05);
    let wind = here.environment.true_wind_velocity_m_s.length() as f32;
    let calm = 1.0 - ((wind - 11.0) / 7.0).clamp(0.0, 1.0);
    // Drizzle bothers no gull; none is about in what counts as heavy rain.
    let dry = 1.0 - (game::rain_rate_mm_h(here.weather.rain_intensity) / 7.6).min(1.0);
    let open = 1.0 - here.surface_climate.polar_ice_closure.clamp(0.0, 1.0);
    // Company comes and goes every few minutes.
    let company = Random::new(match_seed ^ (time_s / 200.0) as u64).between(2.0, 6.0);
    (company * coast * day * calm * dry * open).round() as usize
}

fn wrapped(world_geometry: WorldGeometry, position_m: Vec2) -> Vec2 {
    Vec2::from(
        world_geometry
            .wrap_position_m(position_m.as_dvec2().to_array())
            .map(|m| m as f32),
    )
}

/// The air velocity at `speed`, or faster against the wind, that makes good a
/// course along `course` in `wind_m_s`, or heads into a wind too strong for it.
fn air_for_course(course: Vec2, wind_m_s: Vec2, speed: f32) -> Vec2 {
    let along = course.normalize_or(Vec2::X);
    let speed = speed.max(3.5 - wind_m_s.dot(along)).min(TOP_SPEED_M_S);
    let across = along.perp();
    let drift = -wind_m_s.dot(across);
    let forward = (speed * speed - drift * drift).max(0.0).sqrt();
    (along * forward + across * drift).normalize_or(along) * speed
}

fn angle_between(a: f32, b: f32) -> f32 {
    (a - b + PI).rem_euclid(TAU) - PI
}

/// SplitMix64.
#[derive(Default)]
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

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

    fn world() -> WorldGeometry {
        WorldGeometry::new(64_000.0, 64_000.0).unwrap()
    }

    fn arriving(time_s: f64, camera_m: Vec2) -> Gulls {
        let mut gulls = Gulls::default();
        gulls.update(world(), SEED, time_s, camera_m, &[]);
        gulls
    }

    fn elevation_m(at_m: Vec2) -> f32 {
        game::procedural_terrain_elevation_m(world(), SEED, wrapped(world(), at_m))
    }

    /// Shallow water near `x_m` with gulls over it, and when.
    fn coast_with_gulls(x_m: f32) -> (f64, Vec2) {
        (0..3000)
            .map(|step| (3600.0 * f64::from(step), -30_000.0 + 20.0 * step as f32))
            .map(|(time_s, y_m)| (time_s, Vec2::new(x_m, y_m)))
            .find(|&(time_s, at_m)| {
                (-6.0..-1.0).contains(&elevation_m(at_m)) && arriving(time_s, at_m).gulls.len() >= 2
            })
            .expect("a coast with gulls")
    }

    #[test]
    fn gulls_show_in_fair_daylight_near_land_and_nowhere_else() {
        let mut random = Random::new(1);
        let mut anywhere = || Vec2::new(random.between(-32e3, 32e3), random.between(-32e3, 32e3));
        let coastal = |at_m: &Vec2| {
            (-6.0..-1.0).contains(&elevation_m(*at_m))
                && [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y]
                    .into_iter()
                    .any(|side| elevation_m(*at_m + 100.0 * side) > 3.0)
        };
        let mut coasts: Vec<Vec2> = std::iter::repeat_with(&mut anywhere)
            .filter(coastal)
            .take(20)
            .collect();
        let polar = std::iter::repeat_with(&mut anywhere)
            .filter(|at_m| at_m.y.abs() > 30e3 && coastal(at_m));
        coasts.extend(polar.take(2));
        let mut met = [
            ("fair", 0),
            ("night", 0),
            ("gale", 0),
            ("downpour", 0),
            ("ice", 0),
        ];
        for hours in 0..400 {
            for &coast_m in &coasts {
                let time_s = 7000.0 * f64::from(hours);
                let tick = (time_s * TICKS_PER_SECOND as f64) as u64;
                let here = game::procedural_world_environment(world(), SEED, tick, coast_m);
                let sun = game::celestial_lighting(here.celestial).sun_direction[2];
                let wind_m_s = here.environment.true_wind_velocity_m_s.length();
                let rain = game::rain_rate_mm_h(here.weather.rain_intensity);
                let ice = here.surface_climate.polar_ice_closure;
                let holds = [
                    sun > 0.0 && wind_m_s < 9.0 && rain == 0.0 && ice == 0.0,
                    sun < -0.1,
                    wind_m_s > 18.0,
                    rain > 7.6,
                    ice >= 1.0,
                ];
                for ((name, met), holds) in met.iter_mut().zip(holds) {
                    if holds && *met < 20 {
                        *met += 1;
                        let count = arriving(time_s, coast_m).gulls.len();
                        assert!(
                            if *name == "fair" {
                                (1..=6).contains(&count)
                            } else {
                                count == 0
                            },
                            "{count} gulls in {name} at {coast_m}, {time_s} s"
                        );
                    }
                }
            }
        }
        assert!(met.iter().all(|&(_, met)| met > 0), "{met:?}");

        let open_sea = std::iter::repeat_with(&mut anywhere)
            .filter(|&at_m| {
                (-10..=10).all(|x| {
                    (-10..=10)
                        .all(|y| elevation_m(at_m + 250.0 * Vec2::new(x as f32, y as f32)) < -5.0)
                })
            })
            .take(5);
        for at_m in open_sea {
            for hour in 0..24 {
                let time_s = 3600.0 * f64::from(hour);
                assert_eq!(
                    arriving(time_s, at_m).gulls.len(),
                    0,
                    "at {at_m}, {time_s} s"
                );
            }
        }
    }

    #[test]
    fn everyone_who_arrives_finds_the_same_gulls() {
        let (time_s, camera_m) = coast_with_gulls(-7872.0);
        let places = |gulls: &Gulls| -> Vec<_> {
            gulls
                .gulls
                .iter()
                .map(|gull| (gull.position_m, gull.height_m))
                .collect()
        };
        let new = arriving(time_s, camera_m);
        let mut from_elsewhere = arriving(time_s - 500.0, camera_m + Vec2::new(900.0, 0.0));
        from_elsewhere.update(world(), SEED, time_s, camera_m, &[]);
        assert_eq!(places(&new), places(&from_elsewhere));
        let other_match = {
            let mut gulls = Gulls::default();
            gulls.update(world(), SEED + 1, time_s, camera_m, &[]);
            gulls
        };
        assert_ne!(places(&new), places(&other_match));
    }

    #[test]
    fn gulls_fly_on_as_the_view_crosses_the_seam() {
        let (start_s, start_m) = coast_with_gulls(31_990.0);
        let mut gulls = arriving(start_s, start_m);
        let mut camera_m = start_m;
        for frame in 1..=240 {
            let before: Vec<_> = gulls.gulls.iter().map(|gull| gull.position_m).collect();
            let moved_m = Vec2::new(0.1, 0.0);
            camera_m = wrapped(world(), camera_m + moved_m);
            gulls.update(
                world(),
                SEED,
                start_s + f64::from(frame) / 60.0,
                camera_m,
                &[],
            );
            for (gull, before_m) in gulls.gulls.iter().zip(before) {
                let flown_m = (gull.position_m + moved_m - before_m).length();
                assert!(flown_m < 0.7, "a gull jumped {flown_m} m in frame {frame}");
            }
        }
        assert!(camera_m.x < 0.0, "the view crossed the seam");
    }

    #[test]
    fn gulls_hold_still_over_the_ground_while_the_clock_stands_or_steps_back() {
        let (start_s, start_m) = coast_with_gulls(-7872.0);
        for ticks_back in [0, 2, 12] {
            let mut gulls = arriving(start_s, start_m);
            let before: Vec<_> = gulls.gulls.iter().map(|gull| gull.position_m).collect();
            let moved_m = Vec2::new(0.1, 0.0);
            let time_s = start_s - f64::from(ticks_back) / TICKS_PER_SECOND as f64;
            gulls.update(world(), SEED, time_s, start_m + moved_m, &[]);
            assert_eq!(gulls.gulls.len(), before.len());
            for (gull, before_m) in gulls.gulls.iter().zip(before) {
                let jumped_m = (gull.position_m + moved_m - before_m).length();
                assert!(jumped_m < 0.01, "{jumped_m} m at {ticks_back} ticks back");
            }
        }
    }

    #[test]
    fn a_steep_shore_lifts_no_gull_in_a_jump() {
        let mut random = Random::new(2);
        let shores = std::iter::repeat_with(|| {
            Vec2::new(random.between(-32e3, 32e3), random.between(-32e3, 32e3))
        })
        .filter(|&at_m| {
            (-6.0..-1.0).contains(&elevation_m(at_m)) && elevation_m(at_m + 25.0 * Vec2::X) > 4.0
        })
        .filter_map(|at_m| {
            (0..24)
                .map(|hour| 3600.0 * f64::from(hour))
                .find(|&time_s| arriving(time_s, at_m).gulls.len() >= 2)
                .map(|time_s| (time_s, at_m))
        })
        .take(20);
        for (start_s, shore_m) in shores {
            let mut gulls = arriving(start_s, shore_m);
            for frame in 1..=3600 {
                let before: Vec<_> = gulls.gulls.iter().map(|gull| gull.height_m).collect();
                let count = before.len();
                gulls.update(
                    world(),
                    SEED,
                    start_s + f64::from(frame) / 60.0,
                    shore_m,
                    &[],
                );
                if gulls.gulls.len() < count {
                    continue;
                }
                for (gull, before_m) in gulls.gulls.iter().zip(before) {
                    let climbed_m = gull.height_m - before_m;
                    assert!(
                        climbed_m < 0.12,
                        "{climbed_m} m in frame {frame} at {shore_m}, {start_s} s"
                    );
                }
            }
        }
    }

    #[test]
    fn a_strong_wind_keeps_no_gull_after_dusk() {
        let sun = |time_s, at_m| {
            let conditions = game::world_celestial_conditions(world(), time_s, at_m);
            game::celestial_lighting(conditions).sun_direction[2]
        };
        let wind_m_s = |time_s: f64, at_m| {
            let tick = (time_s * TICKS_PER_SECOND as f64) as u64;
            game::procedural_world_environment(world(), SEED, tick, at_m)
                .environment
                .true_wind_velocity_m_s
                .length()
        };
        let mut random = Random::new(3);
        let dusks = std::iter::repeat_with(|| {
            let at_m = Vec2::new(random.between(-32e3, 32e3), random.between(-20e3, 20e3));
            (60.0 * f64::from(random.between(0.0, 60_000.0)), at_m)
        })
        .filter(|&(time_s, at_m)| {
            (-0.05..-0.04).contains(&sun(time_s, at_m))
                && sun(time_s + 120.0, at_m) < -0.05
                && (-6.0..-1.0).contains(&elevation_m(at_m))
                && (6.0..15.0).contains(&wind_m_s(time_s, at_m))
                && !arriving(time_s, at_m).gulls.is_empty()
        })
        .take(10);
        for (time_s, at_m) in dusks {
            let mut gulls = arriving(time_s, at_m);
            let dusk_s = (0..=120)
                .map(f64::from)
                .find(|&after_s| sun(time_s + after_s, at_m) < -0.05)
                .unwrap();
            for frame in 1..=((dusk_s + 30.0) * 20.0) as u32 {
                gulls.update(world(), SEED, time_s + f64::from(frame) / 20.0, at_m, &[]);
            }
            assert!(gulls.gulls.is_empty(), "at {at_m}, {time_s} s");
        }
    }
}
