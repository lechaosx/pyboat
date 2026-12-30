//! Computer captains. Every second or two a captain looks at what a player would
//! see and takes what is worth most for the time it costs: a piece adrift, a boat
//! that can be cut off, the way across, or home. They differ in boldness, greed
//! and aim, and treat the player as one boat among others.

use std::f64::consts::{PI, TAU};

use physics::prelude::{Rotation, Vector};
use simulation::{BoatMotion, DT_SECONDS, MotionIntent, TICKS_PER_SECOND};

use super::{AREA_M, Boat, HOLD_KG, Random, Run, angle_between};
use crate::{ZENITH_DAYLIGHT_LUX, celestial_lighting, eye_acuity, world_celestial_conditions};

/// How far they see by day: a circle as large as the player's picture, 40 m by 71 m
/// on a wide screen and 36 m by 78 m on a phone.
const SIGHT_M: f64 = 30.0;
/// As close to the wind as a laden dinghy makes good way.
const CLOSE_HAULED_RAD: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    Cross,
    /// Sails for a piece of cargo, by its id.
    Fetch(u64),
    /// Means to ram a boat, by its id.
    Hunt(u64),
    Flee(u64),
    Home,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Captain {
    pub doing: Doing,
    pub(super) bound_for_m: Vector,
    /// How much another boat's cargo tempts them, against what they have to lose.
    pub(super) boldness: f64,
    /// How often they look around.
    look_ticks: u64,
    /// The water they want under the keel.
    margin_m: f64,
    /// Until when they row backwards off a hull that their bow touched.
    backs_until: u64,
    /// By how much they misjudge where to meet their prey.
    aim_error_rad: f64,
    heading: Option<Vector>,
    /// The side of the wind they beat on: 1 or -1, or 0 when not beating.
    tack: f64,
}

impl Captain {
    pub(super) fn new(random: &mut Random) -> Self {
        Self {
            doing: Doing::Cross,
            bound_for_m: Vector::ZERO,
            boldness: 1.5 * random.chance(),
            look_ticks: 45 + (75.0 * random.chance()) as u64,
            margin_m: 0.5 * random.chance(),
            backs_until: 0,
            aim_error_rad: 0.0,
            heading: None,
            tack: 0.0,
        }
    }

    /// The heading that leads towards `bearing`, which is upwind only by
    /// beating.
    fn course(&mut self, bearing: Vector, wind_m_s: Vector) -> Vector {
        /// Goes about when the goal lies this far on the other side.
        const LAY_LINE_RAD: f64 = 0.5;
        let upwind = -wind_m_s.normalize_or(Vector::X);
        let off_wind_rad = angle_between(upwind, bearing);
        if off_wind_rad.abs() >= CLOSE_HAULED_RAD {
            self.tack = 0.0;
            return bearing;
        }
        if self.tack == 0.0 || off_wind_rad * self.tack < -LAY_LINE_RAD {
            self.tack = 1.0_f64.copysign(off_wind_rad);
        }
        Rotation::new(self.tack * CLOSE_HAULED_RAD).transform_vector(upwind)
    }
}

/// About what a dinghy makes good towards `bearing`.
fn makes_good_m_s(wind_m_s: Vector, bearing: Vector) -> f64 {
    let off_wind_rad = angle_between(-wind_m_s.normalize_or(Vector::X), bearing).abs();
    let share = if off_wind_rad < CLOSE_HAULED_RAD {
        0.18
    } else {
        0.32
    };
    (share * wind_m_s.length()).clamp(0.5, 4.0)
}

impl Boat {
    /// The share of its hold that it has lost.
    fn hurt(&self) -> f64 {
        self.lost_kg / HOLD_KG
    }
}

impl Run {
    pub(super) fn captains_intent(
        &mut self,
        captain: &mut Captain,
        boat: usize,
        motion: BoatMotion,
    ) -> MotionIntent {
        const BACKING_TICKS: u64 = 5 * TICKS_PER_SECOND;
        let state = &self.boats[boat];
        let wind_m_s = state.environment.true_wind_velocity_m_s;
        // They don't all look at once.
        let turn = self.tick + 17 * state.id;
        if turn.is_multiple_of(captain.look_ticks) {
            self.decide(captain, boat, motion);
        }
        let steers_every = if matches!(captain.doing, Doing::Hunt(_)) {
            10
        } else {
            30
        };
        if captain.heading.is_none() || turn.is_multiple_of(steers_every) {
            let bearing = self
                .bearing(captain, motion, wind_m_s)
                .unwrap_or(Vector::from_angle(motion.angle_rad));
            let course = captain.course(bearing, wind_m_s);
            captain.heading = Some(self.clear_course(captain, boat, motion, course, wind_m_s));
        }
        let heading = captain
            .heading
            .unwrap_or(Vector::from_angle(motion.angle_rad));
        if self.bow_touches(boat, motion) {
            captain.backs_until = self.tick + BACKING_TICKS;
        }
        if self.tick < captain.backs_until {
            return MotionIntent {
                forward: -1.0,
                turn: 0.0,
            };
        }
        if self.takes_it_slowly(captain, boat, motion) {
            return MotionIntent::default();
        }
        let turn_rad = angle_between(Vector::from_angle(motion.angle_rad), heading);
        MotionIntent {
            forward: 1.0,
            turn: (2.0 * turn_rad).clamp(-1.0, 1.0),
        }
    }

    /// Whether the boat lies with its bow against another.
    fn bow_touches(&self, boat: usize, motion: BoatMotion) -> bool {
        let id = self.boats[boat].id;
        let ahead = Vector::from_angle(motion.angle_rad);
        self.contacts
            .iter()
            .filter(|(pair, _)| pair.contains(&id))
            .filter_map(|(pair, _)| {
                self.boats
                    .iter()
                    .position(|other| other.id == pair[usize::from(pair[0] == id)])
            })
            .any(|other| {
                let offset_m =
                    self.offset_m(motion.position_m, self.simulation.motion(other).position_m);
                offset_m.normalize_or(ahead).dot(ahead) > 0.7
            })
    }

    /// Lets the sail go to be slow enough for the hook, and while the crew hauls.
    fn takes_it_slowly(&self, captain: &Captain, boat: usize, motion: BoatMotion) -> bool {
        let lifting = self.boats[boat].lift.is_some();
        match captain.doing {
            Doing::Fetch(piece) => {
                lifting
                    || self.boats[boat].hook.is_some()
                    || self.piece(piece).is_some_and(|cargo| {
                        let gap_m = self.offset_m(motion.position_m, cargo.place_m).length();
                        gap_m < 3.5 || gap_m < 6.0 && motion.velocity_m_s.length() > 1.2
                    })
            }
            Doing::Cross => lifting,
            Doing::Hunt(_) | Doing::Flee(_) | Doing::Home => false,
        }
    }

    /// Which way leads to what they want.
    fn bearing(&self, captain: &Captain, motion: BoatMotion, wind_m_s: Vector) -> Option<Vector> {
        let to = |place_m| self.offset_m(motion.position_m, place_m);
        let way_m = match captain.doing {
            Doing::Hunt(prey) => {
                let theirs = self.simulation.motion(self.afloat(prey)?);
                let offset_m = to(theirs.position_m);
                let speed_m_s = motion.velocity_m_s.length().max(1.5);
                let seconds = (1..=20)
                    .map(f64::from)
                    .find(|&seconds| {
                        (offset_m + theirs.velocity_m_s * seconds).length() < speed_m_s * seconds
                    })
                    .unwrap_or(10.0);
                Rotation::new(captain.aim_error_rad)
                    .transform_vector(offset_m + theirs.velocity_m_s * seconds)
            }
            Doing::Fetch(piece) => {
                // To windward of it, from where the boat drifts towards it.
                const ASIDE_M: f64 = 1.8;
                let offset_m = to(self.piece(piece)?.place_m);
                let aside = offset_m.normalize_or(Vector::X).perp();
                offset_m - ASIDE_M * wind_m_s.dot(aside).signum() * aside
            }
            Doing::Flee(from) => {
                let away = -to(self.simulation.motion(self.afloat(from)?).position_m)
                    .normalize_or(Vector::X);
                let upwind = -wind_m_s.normalize_or(Vector::X);
                // Fastest across the wind.
                let judged = |way: &Vector| {
                    let off_wind_rad = angle_between(upwind, *way).abs();
                    let fast = if off_wind_rad < CLOSE_HAULED_RAD {
                        -0.8
                    } else {
                        0.4 * off_wind_rad.sin()
                    };
                    way.dot(away) + fast
                };
                (0..16)
                    .map(|step| Vector::from_angle(f64::from(step) * PI / 8.0))
                    .max_by(|first, second| judged(first).total_cmp(&judged(second)))?
            }
            Doing::Cross | Doing::Home => to(captain.bound_for_m),
        };
        way_m.try_normalize()
    }

    /// What a captain wants to do, from what can be seen now.
    fn decide(&mut self, captain: &mut Captain, boat: usize, motion: BoatMotion) {
        let arrived = self
            .offset_m(motion.position_m, captain.bound_for_m)
            .length()
            < 15.0;
        if captain.doing == Doing::Home {
            // Home is where the player no longer sees them.
            if arrived {
                captain.bound_for_m = self.homeward_m(motion);
            }
            return;
        }
        let doing = self.wish(captain, boat, motion);
        if doing != captain.doing {
            captain.doing = doing;
            captain.aim_error_rad = 0.5 * (self.random.chance() - 0.5);
            match doing {
                Doing::Home => captain.bound_for_m = self.homeward_m(motion),
                Doing::Cross => captain.bound_for_m = self.anywhere(),
                Doing::Fetch(_) | Doing::Hunt(_) | Doing::Flee(_) => {}
            }
        } else if doing == Doing::Cross && arrived {
            captain.bound_for_m = self.anywhere();
        }
    }

    fn wish(&self, captain: &Captain, boat: usize, motion: BoatMotion) -> Doing {
        /// What it takes to leave the way across, in kilos a second.
        const WORTH_IT: f64 = 0.12;
        /// They stay with what they do unless something else is worth more by this.
        const STAYING: f64 = 1.4;
        /// What a hunt costs beside the way there: turning, hauling in what falls.
        const AFTER_A_RAM_S: f64 = 35.0;
        const HAULING_S: f64 = 8.0;
        const GRUDGE_KG: f64 = 60.0;
        let me = &self.boats[boat];
        let wind_m_s = me.environment.true_wind_velocity_m_s;
        let (cargo_kg, hurt) = (me.cargo_kg(), me.hurt());
        let mut best = (WORTH_IT, Doing::Cross);
        let mut threat: Option<(f64, u64)> = None;
        let mut weigh = |doing: Doing, worth: f64| {
            let worth = worth * if captain.doing == doing { STAYING } else { 1.0 };
            if worth > best.0 {
                best = (worth, doing);
            }
        };
        for (index, other) in self.boats.iter().enumerate() {
            let theirs = self.simulation.motion(index);
            let offset_m = self.offset_m(motion.position_m, theirs.position_m);
            let distance_m = offset_m.length();
            if index == boat || !other.under_way() || distance_m > SIGHT_M {
                continue;
            }
            let bearing = offset_m.normalize_or(Vector::X);
            let closing_m_s = (motion.velocity_m_s - theirs.velocity_m_s).dot(bearing);
            let bow_on = Vector::from_angle(theirs.angle_rad).dot(-bearing) > 0.9;
            if bow_on
                && closing_m_s > 0.6
                && distance_m < 12.0 * closing_m_s
                && threat.is_none_or(|(nearest_m, _)| distance_m < nearest_m)
            {
                threat = Some((distance_m, other.id));
            }
            // How deep it lies and what is on deck tell its cargo.
            let mut prize_kg = other.cargo_kg();
            if other.hurt() > 0.08 {
                prize_kg *= 1.5;
            }
            if me.rammed_by == Some(other.id) {
                prize_kg += GRUDGE_KG;
            }
            let risk_kg = 0.4 * cargo_kg + 250.0 * hurt;
            // Where it can be cut off: a stern chase between equals never ends.
            let meets_in_s = (1..=25).map(|step| 2.0 * f64::from(step)).find(|&seconds| {
                let way_m = offset_m + theirs.velocity_m_s * seconds;
                let towards = way_m.normalize_or(Vector::X);
                way_m.length() < makes_good_m_s(wind_m_s, towards) * seconds + 2.0
            });
            if let Some(seconds) = meets_in_s {
                weigh(
                    Doing::Hunt(other.id),
                    (captain.boldness * prize_kg - risk_kg) / (seconds + AFTER_A_RAM_S),
                );
            }
        }
        let full = me.full();
        if !full {
            let sight_m = self.sees_cargo_m(motion.position_m);
            for cargo in &self.cargo {
                let offset_m = self.offset_m(motion.position_m, cargo.place_m);
                let distance_m = offset_m.length();
                if distance_m > sight_m
                    || cargo.sunk_m > 0.0
                    || cargo.soaked > 0.9
                    || !me.fits(cargo.goods)
                {
                    continue;
                }
                let bearing = offset_m.normalize_or(Vector::X);
                let seconds = distance_m / makes_good_m_s(wind_m_s, bearing);
                weigh(
                    Doing::Fetch(cargo.id),
                    cargo.goods.mass_kg() / (seconds + HAULING_S),
                );
            }
        }
        // Home with a full hold, or once hurt with something aboard, unless a piece lies
        // on the way.
        let on_the_way = matches!(best.1, Doing::Fetch(_)) && best.0 > 2.0;
        if full || !on_the_way && hurt > 0.3 && cargo_kg > 60.0 {
            return Doing::Home;
        }
        if let Some((_, from)) = threat {
            let at_stake = cargo_kg / 300.0 + 2.0 * hurt;
            if at_stake > captain.boldness || cargo_kg > 100.0 && best.1 != Doing::Hunt(from) {
                return Doing::Flee(from);
            }
        }
        best.1
    }

    /// How far off a captain finds cargo adrift: as far as the light lets the eye see
    /// that much detail. Boats show their lanterns wherever daylight is gone.
    /// Compromise: clouds take no light away, and depths are known by night too.
    fn sees_cargo_m(&self, from_m: Vector) -> f64 {
        /// What it takes to find a crate, in cycles per degree. In the realistic picture
        /// they fade from sight as civil twilight ends.
        const DETAIL: f64 = 16.0;
        let seconds = self.tick as f64 * DT_SECONDS;
        let sky = world_celestial_conditions(self.world, seconds, from_m.as_vec2());
        let light_lux = celestial_lighting(sky).ambient_intensity * ZENITH_DAYLIGHT_LUX;
        // The eye adapts to surroundings that reflect a fifth of the light.
        let luminance_cd_m2 = 0.2 * f64::from(light_lux) / PI;
        SIGHT_M * (eye_acuity(luminance_cd_m2) / DETAIL).min(1.0)
    }

    /// A place far out of the player's sight over deep water, the easiest to get to
    /// without coming by the player.
    pub(super) fn homeward_m(&self, motion: BoatMotion) -> Vector {
        const FAR_M: f64 = 2.0 * AREA_M;
        let from_m = motion.position_m;
        let away = (self.offset_m(self.middle_m, from_m) + Vector::from_angle(motion.angle_rad))
            .normalize_or(Vector::X);
        let wind = self
            .sample(from_m)
            .environment
            .true_wind_velocity_m_s
            .normalize_or(Vector::X);
        let judged = |way: &Vector| {
            let deep = (1..=8)
                .take_while(|&step| self.depth_m(from_m + 20.0 * f64::from(step) * *way) > 1.5)
                .count();
            way.dot(away) + 0.5 * way.dot(wind) + deep as f64
        };
        let way = (0..16)
            .map(|step| Vector::from_angle(TAU * f64::from(step) / 16.0))
            .max_by(|first, second| judged(first).total_cmp(&judged(second)))
            .unwrap_or(away);
        from_m + FAR_M * way
    }

    /// The nearest direction to `course` that looks clear of shallows and boats,
    /// except of the prey. They don't see what their sail hides.
    fn clear_course(
        &self,
        captain: &Captain,
        boat: usize,
        motion: BoatMotion,
        course: Vector,
        wind_m_s: Vector,
    ) -> Vector {
        let wanted_m = self.simulation.parameters(boat).draft_m + captain.margin_m;
        let lee = wind_m_s.normalize_or(Vector::X);
        let clear = |course: &Vector| {
            let deep = [6.0, 13.0, 22.0].iter().all(|&ahead_m| {
                f64::from(self.depth_m(motion.position_m + ahead_m * *course)) > wanted_m
            });
            let free = (0..self.boats.len())
                .filter(|&other| {
                    other != boat && captain.doing != Doing::Hunt(self.boats[other].id)
                })
                .all(|other| {
                    let offset_m =
                        self.offset_m(motion.position_m, self.simulation.motion(other).position_m);
                    let hidden =
                        offset_m.length() > 5.0 && offset_m.normalize_or(-lee).dot(lee) > 0.6;
                    let ahead_m = offset_m.dot(*course);
                    hidden
                        || !(0.0..15.0).contains(&ahead_m)
                        || course.perp_dot(offset_m).abs() > 3.5
                });
            deep && free
        };
        [0.0, 0.5, -0.5, 1.0, -1.0, 1.6, -1.6, 2.4, -2.4]
            .into_iter()
            .map(|aside_rad| Rotation::new(aside_rad).transform_vector(course))
            .find(clear)
            .unwrap_or(-course)
    }

    fn afloat(&self, id: u64) -> Option<usize> {
        self.boats
            .iter()
            .position(|boat| boat.id == id && boat.under_way())
    }

    fn piece(&self, id: u64) -> Option<&super::Cargo> {
        self.cargo.iter().find(|cargo| cargo.id == id)
    }
}
