use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, HullParameters, MotionIntent, TICKS_PER_SECOND,
    flat_plate_force,
};

use crate::angle_canvas::{DriveTrim, LoadCurve, sail_targets};
use crate::controller::{Drive, Settings};

const AIR_DENSITY_KG_M3: f64 = 1.225;
const SAIL_BASE_DRAG: f64 = 0.02;
const TRIM_ROUNDING: f64 = 1.0e-12;
// Separate canvas crews have a fixed travel time. The rig has no hoist loads.
const FULL_CANVAS_TICKS: u64 = 18 * TICKS_PER_SECOND;

pub const HELM_WHEEL_RADIUS_M: f64 = 0.75;
const TILLER_SWEEP_RADIUS_M: f64 = 3.0;
// Practical Shipbuilding, p. 202, gives 3½ wheel turns to hard over.
// An effective drum radius folds the purchase into the direct sweep.
// https://boatregister.net/Library/Maritime%20History/PracticalShipbuilding_SailingShips.pdf#page=17
const HELM_DRUM_RADIUS_M: f64 = TILLER_SWEEP_RADIUS_M / 42.0;
// BR 67, Admiralty Manual of Seamanship, Fig 3-165 and preceding tackle
// calculations: use the 25 kgf working pull as a stall estimate. Assume a
// brisk walking pace unloaded, neglecting fatigue and regripping.
const HAND_PULL_N: f64 = 245.0;
const HAND_SPEED_M_S: f64 = 1.2;
const HELMSMEN: f64 = 2.0;
const HULL_LENGTH_M: f64 = 37.49;
// Deck plate beam is 504 texels over a 2080-texel stem-to-stern run.
const HULL_BEAM_M: f64 = HULL_LENGTH_M * 504.0 / 2080.0;

fn wheel_ratio() -> f64 {
    TILLER_SWEEP_RADIUS_M / HELM_DRUM_RADIUS_M
}

pub fn wheel_angle_rad(rudder_angle_rad: f64) -> f64 {
    -rudder_angle_rad * wheel_ratio()
}

pub fn helm_target_rad(parameters: BoatParameters, turn_intent: f64) -> f64 {
    let wheel_target =
        turn_intent.clamp(-1.0, 1.0) * wheel_angle_rad(-parameters.max_rudder_angle_rad);
    -wheel_target / wheel_ratio()
}

pub fn parameters() -> BoatParameters {
    // Length, stern draft and displacement follow Niagara. The painted
    // deck sets the beam and plan; the rig and drag are class estimates.
    // https://www.eriemaritimemuseum.org/research-topics/us-brig-niagara
    BoatParameters {
        hull: HullParameters {
            shape: simulation::HullShape::Brig,
            mass_kg: 300_498.0,
            length_m: HULL_LENGTH_M,
            beam_m: HULL_BEAM_M,
            bow_length_m: 9.0,
        },
        sail_mass_kg: 1.0,
        boom_mass_kg: 1.0,
        boom_length_m: 0.6,
        mast_position_m: Vector::ZERO,
        // The shared assembly's single boom carries only its own inertia.
        // The brig's individual sails apply their loads directly at their stations.
        sail_area_m2: 0.0,
        max_sail_actuator_torque_n_m: 0.0,
        keel_area_m2: 75.0,
        hull_reference_area_m2: 24.0,
        hull_drag_coefficient: 0.25,
        hull_lateral_drag_coefficient: 0.06,
        rudder_mass_kg: 1_200.0,
        tiller_mass_kg: 300.0,
        rudder_draw_length_m: 1.7,
        tiller_length_m: TILLER_SWEEP_RADIUS_M,
        rudder_position_m: Vector::new(-HULL_LENGTH_M * 0.5 - 0.06, 0.0),
        // Painted blade area below the loaded waterline, at the plate scale.
        rudder_area_m2: 4.46,
        // The wheel drum puts its rim torque into the rope; the curved sweep
        // takes up the same rope at the tiller. See the c.1780 drawing, p.182:
        // https://www.nationalhistoricships.org.uk/sites/default/files/2023-02/c_fittings.compressed.pdf#page=107
        max_tiller_hand_force_n: HELMSMEN * HAND_PULL_N * HELM_WHEEL_RADIUS_M / HELM_DRUM_RADIUS_M,
        free_tiller_speed_m_s: Some(HAND_SPEED_M_S * HELM_DRUM_RADIUS_M / HELM_WHEEL_RADIUS_M),
        rudder_bearing_damping_n_m_s_rad: 800.0,
        draft_m: 3.2,
        ..crate::dinghy_parameters()
    }
}

struct Tackle {
    hands: u8,
    parts: u8,
}

// Estimated fixed teams and perpendicular leads. One purchase stands in for
// all braces on a mast. Niagara Seamanship describes two double blocks on
// the spanker sheet; the quarter tackles mainly steady the boom.
// https://brigniagara.files.wordpress.com/2015/04/niagara-seamanship-1st-edition-complete.pdf
const BRACE: Tackle = Tackle { hands: 4, parts: 2 };
const SHEETS: [Tackle; 2] = [Tackle { hands: 4, parts: 2 }, Tackle { hands: 3, parts: 4 }];

#[cfg(feature = "sailor-trial")]
impl Tackle {
    fn haul(&self, error: f64, radius: f64, moment: impl Fn(f64) -> f64) -> f64 {
        if error == 0.0 {
            return 0.0;
        }
        // BR 67 allows a tenth of the load per sheave. Both purchases
        // have as many sheaves as supporting parts.
        let parts = f64::from(self.parts);
        let stall = f64::from(self.hands) * HAND_PULL_N * parts * radius / (1.0 + 0.1 * parts);
        let rate = error.signum() * HAND_SPEED_M_S / (parts * radius);
        // Balance the linear crew curve against wind torque interpolated
        // from rest to full speed at the current angle. Belaying holds
        // overloads; yard inertia and wind-assisted overspeed are omitted.
        let start = moment(0.0) * error.signum();
        let end = moment(rate) * error.signum();
        let fraction = ((stall + start) / (stall + start - end)).clamp(0.0, 1.0);
        let step = rate.abs() * fraction * simulation::DT_SECONDS;
        error.clamp(-step, step)
    }
}

pub struct Yard {
    pub station_m: f64,
    pub span_m: f64,
    pub area_m2: f64,
    pub brace_limit_rad: f64,
    pub(crate) brace_rate_rad_s: f64,
}

// The controller estimates unloaded travel at the yardarm.
pub const YARDS: [Yard; 2] = [
    Yard {
        station_m: 7.4,
        span_m: 15.0,
        area_m2: 420.0,
        brace_limit_rad: 55.0_f64.to_radians(),
        brace_rate_rad_s: 9.0_f64.to_radians(),
    },
    Yard {
        station_m: -6.4,
        span_m: 17.0,
        area_m2: 550.0,
        brace_limit_rad: 50.0_f64.to_radians(),
        brace_rate_rad_s: 8.0_f64.to_radians(),
    },
];

pub const BOWSPRIT_TIP_XZ_M: [f64; 2] = [22.3, 1.3];
pub const FOREMAST_HEIGHT_M: f64 = 25.5;

pub struct ForeAndAftSail {
    pub luff_xz_m: [[f64; 2]; 2],
    pub chord_m: [f64; 2],
    pub leech_rise_m: f64,
    pub trim_limit_rad: f64,
}

const fn forestay_at_height(height_m: f64) -> [f64; 2] {
    let [bow_x, bow_z] = BOWSPRIT_TIP_XZ_M;
    let span = (height_m - bow_z) / (FOREMAST_HEIGHT_M - bow_z);
    [bow_x + span * (YARDS[0].station_m - bow_x), height_m]
}

// Working jib and gaff spanker, placed below and outside the square-sail
// sweep. The spanker's sheets limit its travel between the aft shrouds.
// https://www.eriemaritimemuseum.org/research-topics/us-brig-niagara
pub const FORE_AND_AFT_SAILS: [ForeAndAftSail; 2] = [
    ForeAndAftSail {
        luff_xz_m: [forestay_at_height(4.3), forestay_at_height(13.4)],
        chord_m: [4.9, 0.0],
        leech_rise_m: 0.0,
        trim_limit_rad: 44.0_f64.to_radians(),
    },
    ForeAndAftSail {
        luff_xz_m: [[YARDS[1].station_m, 2.15], [YARDS[1].station_m, 6.5]],
        chord_m: [8.1, 4.25],
        leech_rise_m: 0.35,
        trim_limit_rad: 19.0_f64.to_radians(),
    },
];

struct TrimArc {
    neutral_rad: f64,
    powered_rad: f64,
    neutral_n: f64,
    powered_n: f64,
    feather_drag_n: f64,
}

impl TrimArc {
    fn angle_at(&self, fraction: f64) -> f64 {
        self.neutral_rad + fraction * (self.powered_rad - self.neutral_rad)
    }
}

fn trim_arc(
    wind: Vector,
    current: f64,
    direction: f64,
    limit: f64,
    square: bool,
    area_m2: f64,
) -> TrimArc {
    let speed = wind.length();
    if speed == 0.0 {
        return TrimArc {
            neutral_rad: current,
            powered_rad: current,
            neutral_n: 0.0,
            powered_n: 0.0,
            feather_drag_n: 0.0,
        };
    }
    let wind = wind / speed;
    let half_phase = libm::atan2(wind.y, wind.x) * 0.5;
    // The flat-plate force along the hull is proportional to
    // (1+Cd0)ux ± cos(2a - phase), with u a unit wind. Square yards measure
    // their angle from abeam, while fore-and-aft sails start at centerline.
    let sign = if square { 1.0 } else { -1.0 };
    let offset = (1.0 + SAIL_BASE_DRAG) * wind.x;
    let longitudinal_force = |angle: f64| offset + sign * libm::cos(2.0 * (angle - half_phase));
    let pressure = |angle: f64| {
        let angle = angle - 2.0 * half_phase;
        let normal_speed = if square {
            libm::cos(angle)
        } else {
            libm::sin(angle)
        };
        normal_speed.abs()
    };
    let zero = libm::acos((-sign * offset).clamp(-1.0, 1.0)) * 0.5;
    let extrema = [
        -limit,
        limit,
        half_phase,
        half_phase - FRAC_PI_2,
        half_phase + FRAC_PI_2,
    ];
    let choose = |angles: &[f64], [low, high]: [f64; 2], score: &dyn Fn(f64) -> f64, neutral| {
        angles
            .iter()
            .map(|angle| angle.clamp(low, high))
            .min_by(|&a, &b| {
                let a_score = score(a);
                let b_score = score(b);
                if (a_score - b_score).abs() < TRIM_ROUNDING {
                    let (a_load, b_load) = (pressure(a), pressure(b));
                    if neutral && (a_load - b_load).abs() > TRIM_ROUNDING {
                        a_load.total_cmp(&b_load)
                    } else {
                        (current - a).abs().total_cmp(&(current - b).abs())
                    }
                } else {
                    a_score.total_cmp(&b_score)
                }
            })
            .unwrap()
    };
    let mut travel = [-limit, limit];
    let back = choose(&extrema, travel, &longitudinal_force, false);
    let drive = choose(&extrema, travel, &|angle| -longitudinal_force(angle), false);
    let peak = if longitudinal_force(back) >= 0.0 {
        Some(drive)
    } else if longitudinal_force(drive) <= 0.0 {
        Some(back)
    } else {
        None
    };
    // If all trim produces the same force sign, stay on the current
    // side of the strongest load when easing it. Crossing that peak
    // would first add the very force the crew is trying to shed.
    if let Some(peak) = peak {
        if current < peak {
            travel[1] = peak;
        } else if current > peak {
            travel[0] = peak;
        }
    }
    let neutral = choose(
        &[
            extrema[0],
            extrema[1],
            extrema[2],
            extrema[3],
            extrema[4],
            half_phase - zero,
            half_phase + zero,
            half_phase - zero + PI,
            half_phase + zero - PI,
        ],
        travel,
        &|angle| longitudinal_force(angle).abs(),
        true,
    );
    let powered = if direction < 0.0 { back } else { drive };
    let powered = if direction * longitudinal_force(powered) < 0.0 {
        neutral
    } else {
        powered
    };
    let pressure_n = 0.5 * AIR_DENSITY_KG_M3 * area_m2 * speed * speed;
    TrimArc {
        neutral_rad: neutral,
        powered_rad: powered,
        neutral_n: pressure_n * longitudinal_force(neutral),
        powered_n: pressure_n * longitudinal_force(powered),
        feather_drag_n: pressure_n * (SAIL_BASE_DRAG * wind.x.abs() + TRIM_ROUNDING),
    }
}

impl Yard {
    pub(crate) fn turn_trim(
        &self,
        wind: Vector,
        yaw_rate: f64,
        turn: f64,
        neutral: DriveTrim,
        current_angle: f64,
    ) -> DriveTrim {
        let direction = turn.signum();
        let effort = turn.abs().min(1.0);
        let neutral_angle = neutral.angle_rad.unwrap_or(0.0);
        let signed_load = |trim: DriveTrim| {
            let (force, moment) = self.wind_load(
                wind,
                trim.angle_rad.unwrap_or(neutral_angle),
                yaw_rate,
                trim.canvas,
            );
            (direction * (self.station_m * force.y + moment), force.x)
        };
        let (neutral_yaw, _) = signed_load(neutral);
        let mut best = if neutral_yaw < 0.0 {
            DriveTrim {
                canvas: neutral.canvas * (1.0 - effort),
                ..neutral
            }
        } else {
            neutral
        };
        let (mut best_yaw, mut best_drive) = signed_load(best);
        let release_yaw = best_yaw;
        // In uniform flow, the yard's side force varies as sin(2 * angle - flow bearing).
        // The clipped peak and the travel endpoints cover its reachable extrema.
        let peak =
            0.5 * libm::atan2(wind.y, wind.x) + direction * self.station_m.signum() * FRAC_PI_4;
        let limit = self.brace_limit_rad;
        let wrap = |angle: f64| (angle + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2;
        let valley = wrap(peak + FRAC_PI_2);
        let peak = wrap(peak);
        let low = neutral_angle + effort * (-limit - neutral_angle);
        let high = neutral_angle + effort * (limit - neutral_angle);
        let mut best_uninterrupted = false;
        for angle in [peak.clamp(low, high), low, high] {
            let candidate = DriveTrim {
                angle_rad: Some(angle),
                canvas: neutral.canvas + effort * (1.0 - neutral.canvas),
            };
            let (yaw, drive) = signed_load(candidate);
            let tolerance = TRIM_ROUNDING * best_yaw.abs().max(yaw.abs()).max(1.0);
            // Crossing the side-force minimum spends brace travel shedding turn force.
            let uninterrupted = (angle - valley) * (current_angle - valley) >= 0.0
                && yaw > release_yaw.max(0.0) + tolerance;
            if uninterrupted && !best_uninterrupted
                || uninterrupted == best_uninterrupted
                    && (yaw - best_yaw > tolerance
                        || ((yaw - best_yaw).abs() <= tolerance && drive > best_drive + tolerance))
            {
                (best, best_yaw, best_drive) = (candidate, yaw, drive);
                best_uninterrupted = uninterrupted;
            }
        }
        best
    }

    fn wind_load(
        &self,
        mount_wind: Vector,
        angle: f64,
        yaw_rate: f64,
        canvas: f64,
    ) -> (Vector, f64) {
        let direction = Rotation::new(angle).transform_vector(Vector::Y);
        let sample_distance = self.span_m / (2.0 * 3.0_f64.sqrt());
        let mut force = Vector::ZERO;
        let mut moment = 0.0;
        for offset in [-direction, direction] {
            let point = offset * sample_distance;
            let flow = mount_wind - yaw_rate * Vector::new(-point.y, point.x);
            let load = flat_plate_force(
                flow,
                angle + FRAC_PI_2,
                AIR_DENSITY_KG_M3,
                self.area_m2 * 0.5 * canvas,
                SAIL_BASE_DRAG,
            );
            force += load;
            moment += point.x * load.y - point.y * load.x;
        }
        (force, moment)
    }
}

#[derive(Clone, Debug)]
pub struct BrigRig {
    pub angles_rad: [f64; 2],
    pub fore_and_aft_angles_rad: [f64; 2],
    canvas_ticks: [u64; 4],
}

struct SailPlan {
    yards_rad: [f64; 2],
    fore_and_aft_rad: [f64; 2],
    canvas: f64,
}

impl Default for BrigRig {
    fn default() -> Self {
        Self {
            angles_rad: [0.0; 2],
            fore_and_aft_angles_rad: [0.0; 2],
            canvas_ticks: [FULL_CANVAS_TICKS; 4],
        }
    }
}

impl BrigRig {
    pub fn exposed_canvas(&self) -> f64 {
        let [fore, aft, jib, spanker] = self.canvas_ticks;
        if self.canvas_ticks == [fore; 4] {
            return self.sail_canvas(0);
        }
        let areas = [
            YARDS[0].area_m2,
            YARDS[1].area_m2,
            FORE_AND_AFT_SAILS[0].area_m2(),
            FORE_AND_AFT_SAILS[1].area_m2(),
        ];
        let total: f64 = areas.iter().sum();
        let exposed: f64 = areas
            .into_iter()
            .zip([fore, aft, jib, spanker])
            .map(|(area, ticks)| area * ticks as f64 / FULL_CANVAS_TICKS as f64)
            .sum();
        exposed / total
    }

    pub fn sail_canvas(&self, sail: usize) -> f64 {
        self.canvas_ticks[sail] as f64 / FULL_CANVAS_TICKS as f64
    }

    pub fn targets(
        &self,
        motion: BoatMotion,
        environment: Environment,
        intent: MotionIntent,
    ) -> ([f64; 2], [f64; 2]) {
        let center_wind = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
        let plan = self.sail_plan(center_wind, motion.angular_velocity_rad_s, intent.forward);
        (plan.yards_rad, plan.fore_and_aft_rad)
    }

    fn sail_plan(&self, center_wind: Vector, yaw_rate: f64, forward: f64) -> SailPlan {
        let forward = forward.clamp(-1.0, 1.0);
        let direction = forward.signum();
        let yards: [TrimArc; 2] = std::array::from_fn(|index| {
            let yard = &YARDS[index];
            let wind = center_wind - Vector::new(0.0, yard.station_m * yaw_rate);
            trim_arc(
                wind,
                self.angles_rad[index],
                direction,
                yard.brace_limit_rad,
                true,
                yard.area_m2,
            )
        });
        let fore_and_aft: [TrimArc; 2] = std::array::from_fn(|index| {
            let sail = &FORE_AND_AFT_SAILS[index];
            let wind = center_wind - sail.pressure_luff().perp() * yaw_rate;
            trim_arc(
                wind,
                self.fore_and_aft_angles_rad[index],
                direction,
                sail.trim_limit_rad,
                false,
                sail.area_m2(),
            )
        });
        let (neutral_n, powered_n, feather_drag_n) = yards.iter().chain(&fore_and_aft).fold(
            (0.0, 0.0, 0.0),
            |(neutral, powered, drag), arc| {
                (
                    neutral + direction * arc.neutral_n,
                    powered + direction * arc.powered_n,
                    drag + arc.feather_drag_n,
                )
            },
        );
        // Keep canvas ready when the standing trim already sheds the pressure
        // load. Profile drag is present even with the cloth feathered.
        let neutral_n = if neutral_n.abs() <= feather_drag_n {
            0.0
        } else {
            neutral_n
        };
        let requested_n = forward.abs() * powered_n.max(0.0);
        let (trim, canvas) = if feather_drag_n == 0.0 {
            (0.0, self.exposed_canvas())
        } else if requested_n == 0.0 {
            (0.0, if neutral_n == 0.0 { 1.0 } else { 0.0 })
        } else if requested_n < neutral_n {
            (0.0, requested_n / neutral_n)
        } else if powered_n > neutral_n {
            ((requested_n - neutral_n) / (powered_n - neutral_n), 1.0)
        } else {
            (forward.abs(), 1.0)
        };
        SailPlan {
            yards_rad: yards.map(|arc| arc.angle_at(trim)),
            fore_and_aft_rad: fore_and_aft.map(|arc| arc.angle_at(trim)),
            canvas,
        }
    }

    pub fn angles(&self) -> [f64; 4] {
        let [fore, aft] = self.angles_rad;
        let [jib, spanker] = self.fore_and_aft_angles_rad;
        [fore, aft, jib, spanker]
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ease_trim(
        &self,
        sails: &mut [DriveTrim; 4],
        wind: Vector,
        yaw: f64,
        base: Option<[DriveTrim; 4]>,
        backing: bool,
        effort: f64,
        settings: Settings,
    ) {
        let shared = if settings.drive == Drive::Shared {
            let rest = if settings.gather_neutral {
                0.
            } else {
                self.shared_targets(wind, yaw, 0.)[0].canvas
            };
            Some(effort * sails[0].canvas + (1. - effort) * rest)
        } else {
            None
        };
        let angles = self.angles();
        for (i, sail) in sails.iter_mut().enumerate() {
            let square = i < YARDS.len();
            let (local, limit) = if square {
                let yard = &YARDS[i];
                (
                    wind - Vector::new(0., yaw * yard.station_m),
                    yard.brace_limit_rad,
                )
            } else {
                let boom = &FORE_AND_AFT_SAILS[i - YARDS.len()];
                (
                    wind - boom.pressure_luff().perp() * yaw,
                    boom.trim_limit_rad,
                )
            };
            if local.length_squared() == 0. {
                if let Some(b) = base {
                    *sail = b[i];
                }
                continue;
            }
            let curve = LoadCurve::new(local, limit, square, SAIL_BASE_DRAG);
            if let Some(b) = base {
                curve.project(sail, b[i]);
            } else if backing && settings.guarded_path {
                curve.gather_on_path(sail, angles[i], self.sail_canvas(i));
            }
            if effort < 1. {
                let direct = backing && !square && settings.direct_sheets;
                curve.ease(sail, angles[i], effort, settings.gather_neutral, direct);
            }
        }
        if let Some(canvas) = shared {
            for sail in sails {
                sail.canvas = canvas;
            }
        }
    }

    pub(crate) fn quartic_assist(
        &self,
        sails: &mut [DriveTrim; 4],
        motion: BoatMotion,
        wind: Vector,
        intent: MotionIntent,
    ) {
        let current = self.angles();
        let dir = intent.turn.signum();
        let gain = intent.turn.abs() * intent.forward;
        let yaw = motion.angular_velocity_rad_s;
        let mut lost_fore = 0.;
        let mut neutral_weight = [1.; 4];
        for (i, yard) in YARDS.iter().enumerate() {
            let local = wind - Vector::new(0., yard.station_m * yaw);
            let limit = yard.brace_limit_rad;
            let (available, drag) = LoadCurve::new(local, limit, true, SAIL_BASE_DRAG).peak_drive();
            neutral_weight[i] = ((available - drag) / (gain * 0.05)).clamp(0., 1.);
            let drive = (available / (gain * 0.05)).clamp(0., 1.);
            let mut angle = current[i];
            if let Some(target) = sails[i].angle_rad {
                let slack = (1. - drive) * 2. * limit;
                angle = angle.clamp(target - slack, target + slack);
            }
            sails[i].canvas *= drive;
            if i == 0 {
                lost_fore = 1. - drive;
                sails[i].canvas += lost_fore * gain * 0.5;
            } else {
                // A quartic limit kept low-power tack recoveries in steady
                // wind trials where linear and quadratic travel fell short.
                let travel = 1. - (1. - gain).powi(4);
                angle = dir * (dir * angle).max(limit * (2. * travel * lost_fore - 1.));
            }
            sails[i].angle_rad = Some(angle);
        }
        let ramp = (intent.forward / (0.05 * intent.turn.abs())).min(1.);
        if ramp < 1. {
            let neutral = angle_canvas_targets(wind, yaw, 0.);
            for i in 0..4 {
                sails[i].canvas =
                    (1. - ramp) * neutral_weight[i] * neutral[i].canvas + ramp * sails[i].canvas;
                let limit = if i < 2 {
                    YARDS[i].brace_limit_rad
                } else {
                    FORE_AND_AFT_SAILS[i - 2].trim_limit_rad
                };
                let target = sails[i].angle_rad.unwrap_or(current[i]);
                let slack = (1. - ramp) * 2. * limit;
                let mut angle = current[i].clamp(target - slack, target + slack);
                if let Some(origin) = neutral[i].angle_rad {
                    let loose = 2. * limit * (1. - neutral_weight[i] * (1. - ramp));
                    angle = angle.clamp(origin - loose, origin + loose);
                }
                sails[i].angle_rad = Some(angle);
            }
        }
        // Estimate adverse yaw at full cloth, ignoring trim rate and the
        // changing pressure arm as a boom sail gathers.
        for (i, sail) in sails.iter_mut().enumerate() {
            let (area, station, moment) = if i < 2 {
                let yard = &YARDS[i];
                let local = wind - Vector::new(0., yard.station_m * yaw);
                let (load, spin) = yard.wind_load(local, current[i], yaw, 1.);
                (yard.area_m2, yard.station_m, yard.station_m * load.y + spin)
            } else {
                let boom = &FORE_AND_AFT_SAILS[i - 2];
                let (arm, load) = boom.wind_load(wind, current[i], yaw, 0., 1.);
                (boom.area_m2(), boom.pressure_luff().x, arm.perp_dot(load))
            };
            let scale = 0.5 * AIR_DENSITY_KG_M3 * wind.length_squared() * area * station.abs();
            let adverse = (-dir * moment / (0.05 * scale).max(f64::MIN_POSITIVE)).clamp(0., 1.);
            sail.canvas *= 1. - gain * adverse;
        }
    }

    pub(crate) fn shared_targets(
        &self,
        wind: Vector,
        yaw_rate: f64,
        forward: f64,
    ) -> [DriveTrim; 4] {
        let plan = self.sail_plan(wind, yaw_rate, forward);
        let [fore, aft] = plan.yards_rad;
        let [jib, spanker] = plan.fore_and_aft_rad;
        [fore, aft, jib, spanker].map(|angle| DriveTrim {
            angle_rad: Some(angle),
            canvas: plan.canvas,
        })
    }

    pub fn target_load(
        &self,
        motion: BoatMotion,
        center_wind: Vector,
        targets: [DriveTrim; 4],
    ) -> simulation::HullLoad {
        let current = self.angles();
        let angles = std::array::from_fn(|i| targets[i].angle_rad.unwrap_or(current[i]));
        self.load_at(motion, center_wind, angles, targets.map(|sail| sail.canvas))
    }

    pub fn load_at(
        &self,
        motion: BoatMotion,
        center_wind: Vector,
        angles: [f64; 4],
        canvas: [f64; 4],
    ) -> simulation::HullLoad {
        let hull_yaw = motion.angular_velocity_rad_s;
        let mut force = Vector::ZERO;
        let mut moment = 0.0;
        for (index, yard) in YARDS.iter().enumerate() {
            let wind = center_wind - Vector::new(0.0, yard.station_m * hull_yaw);
            let (load, spin) = yard.wind_load(wind, angles[index], hull_yaw, canvas[index]);
            force += load;
            moment += yard.station_m * load.y + spin;
        }
        for (index, sail) in FORE_AND_AFT_SAILS.iter().enumerate() {
            let index = index + YARDS.len();
            let (arm, load) =
                sail.wind_load(center_wind, angles[index], hull_yaw, 0.0, canvas[index]);
            force += load;
            moment += arm.perp_dot(load);
        }
        simulation::HullLoad {
            force_n: Rotation::new(motion.angle_rad).transform_vector(force),
            yaw_moment_n_m: moment,
        }
    }

    #[cfg(feature = "sailor-trial")]
    pub(crate) fn move_canvas(&mut self, targets: [DriveTrim; 4]) {
        use std::cmp::Ordering;
        for (ticks, target) in self.canvas_ticks.iter_mut().zip(targets) {
            let canvas_target = (target.canvas * FULL_CANVAS_TICKS as f64).round() as u64;
            match (*ticks).cmp(&canvas_target) {
                Ordering::Less => *ticks += 1,
                Ordering::Equal => {}
                Ordering::Greater => *ticks -= 1,
            }
        }
    }

    #[cfg(feature = "sailor-trial")]
    pub(crate) fn step_trim(
        &mut self,
        motion: BoatMotion,
        center_wind: Vector,
        targets: [DriveTrim; 4],
        sheet_effort: f64,
    ) -> (Vector, f64) {
        let mut force = Vector::ZERO;
        let mut moment = 0.0;
        for (index, yard) in YARDS.iter().enumerate() {
            let canvas = self.sail_canvas(index);
            let angle = self.angles_rad[index];
            let wind =
                center_wind - Vector::new(0.0, yard.station_m * motion.angular_velocity_rad_s);
            let remaining = targets[index].angle_rad.unwrap_or(angle) - angle;
            let rotation = BRACE.haul(remaining, yard.span_m * 0.5, |rate| {
                yard.wind_load(wind, angle, motion.angular_velocity_rad_s + rate, canvas)
                    .1
            });
            self.angles_rad[index] = angle + rotation;
            let (load, yaw_moment) = yard.wind_load(
                wind,
                self.angles_rad[index],
                motion.angular_velocity_rad_s + rotation / simulation::DT_SECONDS,
                canvas,
            );
            force += load;
            moment += yard.station_m * load.y + yaw_moment;
        }
        for (index, sail) in FORE_AND_AFT_SAILS.iter().enumerate() {
            let canvas = self.sail_canvas(index + YARDS.len());
            let target = targets[index + YARDS.len()].angle_rad;
            let angle = &mut self.fore_and_aft_angles_rad[index];
            let moment_at = |rate| {
                let (arm, load) = sail.wind_load(
                    center_wind,
                    *angle,
                    motion.angular_velocity_rad_s,
                    rate,
                    canvas,
                );
                (arm - sail.pressure_luff()).perp_dot(load)
            };
            let free = || {
                // Approximate free swing with a damped clew reaching
                // 1.2 m/s at 1.5 kN, independent of the hauling tackle.
                let drift = (moment_at(0.0) / (1_500.0 * sail.chord_m[0])).clamp(-1.0, 1.0) * 1.2
                    / sail.chord_m[0]
                    * simulation::DT_SECONDS;
                drift.clamp(-sail.trim_limit_rad - *angle, sail.trim_limit_rad - *angle)
            };
            let rotation = if let Some(target) = target {
                let hauled = SHEETS[index].haul(target - *angle, sail.chord_m[0], moment_at);
                // Approximate partial engagement by mixing travel, without modelling line tension.
                if sheet_effort == 1. {
                    hauled
                } else {
                    (1. - sheet_effort) * free() + sheet_effort * hauled
                }
            } else {
                free()
            };
            *angle += rotation;
            let (arm, load) = sail.wind_load(
                center_wind,
                *angle,
                motion.angular_velocity_rad_s,
                rotation / simulation::DT_SECONDS,
                canvas,
            );
            force += load;
            moment += arm.perp_dot(load);
        }
        (
            Rotation::new(motion.angle_rad).transform_vector(force),
            moment,
        )
    }
}

pub fn angle_canvas_targets(center_wind: Vector, yaw_rate: f64, forward: f64) -> [DriveTrim; 4] {
    let [fore, aft] = YARDS.map(|yard| {
        let wind = center_wind - Vector::new(0.0, yard.station_m * yaw_rate);
        sail_targets(wind, forward, yard.brace_limit_rad, true, SAIL_BASE_DRAG)
    });
    let [jib, spanker] = FORE_AND_AFT_SAILS.map(|sail| {
        let wind = center_wind - sail.pressure_luff().perp() * yaw_rate;
        sail_targets(wind, forward, sail.trim_limit_rad, false, SAIL_BASE_DRAG)
    });
    [fore, aft, jib, spanker]
}

pub(crate) fn assist_with_yards(
    targets: &mut [DriveTrim; 4],
    center_wind: Vector,
    yaw_rate: f64,
    turn: f64,
) {
    let [Some(fore), Some(aft), ..] = targets.map(|trim| trim.angle_rad) else {
        return;
    };
    let winds = YARDS.map(|yard| center_wind - Vector::new(0.0, yard.station_m * yaw_rate));
    let curves = std::array::from_fn::<_, 2, _>(|index| {
        LoadCurve::new(
            winds[index],
            YARDS[index].brace_limit_rad,
            true,
            SAIL_BASE_DRAG,
        )
    });
    let pressure_area = std::array::from_fn::<_, 2, _>(|index| {
        0.5 * AIR_DENSITY_KG_M3
            * winds[index].length_squared()
            * YARDS[index].area_m2
            * targets[index].canvas
    });
    let [
        [fore_back, fore_drive, fore_ahead],
        [aft_back, aft_drive, aft_ahead],
    ] = std::array::from_fn(|index| curves[index].drive_range([fore, aft][index]));
    let [fore_pressure, aft_pressure] = pressure_area;
    // Both yards must accept the same transfer. Opposite drive changes preserve net drive.
    let minimum =
        ((fore_back - fore_drive) * fore_pressure).max((aft_drive - aft_ahead) * aft_pressure);
    let maximum =
        ((fore_ahead - fore_drive) * fore_pressure).min((aft_drive - aft_back) * aft_pressure);
    let yaw_at = |angles: [f64; 2]| -> f64 {
        YARDS
            .iter()
            .enumerate()
            .map(|(index, yard)| {
                let (force, moment) =
                    yard.wind_load(winds[index], angles[index], yaw_rate, targets[index].canvas);
                yard.station_m * force.y + moment
            })
            .sum()
    };
    let base_yaw = yaw_at([fore, aft]);
    let mut best_gain = 0.0;
    let mut best_angles = [fore, aft];
    let effort = turn.abs().min(1.0);
    for transfer in [minimum * effort, maximum * effort] {
        if transfer.abs() <= TRIM_ROUNDING * fore_pressure.max(aft_pressure) {
            continue;
        }
        let angles = [
            curves[0].drive_angle(fore_drive + transfer / fore_pressure),
            curves[1].drive_angle(aft_drive - transfer / aft_pressure),
        ];
        let gain = (yaw_at(angles) - base_yaw) * turn.signum();
        if gain > best_gain {
            best_gain = gain;
            best_angles = angles;
        }
    }
    targets[0].angle_rad = Some(best_angles[0]);
    targets[1].angle_rad = Some(best_angles[1]);
}

impl ForeAndAftSail {
    fn area_m2(&self) -> f64 {
        let [lower, upper] = self.chord_m;
        let [[_, foot_z], [_, head_z]] = self.luff_xz_m;
        0.5 * (lower + upper) * (head_z - foot_z)
    }

    fn pressure_luff(&self) -> Vector {
        let [[foot, _], [head, _]] = self.luff_xz_m;
        let [lower, upper] = self.chord_m;
        let span_centroid = (lower + 2.0 * upper) / (3.0 * (lower + upper));
        Vector::new(foot + span_centroid * (head - foot), 0.0)
    }

    fn wind_load(
        &self,
        wind: Vector,
        angle: f64,
        hull_yaw: f64,
        sail_yaw: f64,
        canvas: f64,
    ) -> (Vector, Vector) {
        // A resultant at the trapezoid's centroid captures the opposing bow
        // and stern lever arms without subdividing either fore-and-aft sail.
        let [lower, upper] = self.chord_m;
        let chord_centroid =
            (lower * lower + lower * upper + upper * upper) / (3.0 * (lower + upper));
        let offset = Rotation::new(angle) * Vector::new(-chord_centroid * canvas, 0.0);
        let arm = self.pressure_luff() + offset;
        let area = self.area_m2() * canvas;
        let flow = wind - arm.perp() * hull_yaw - offset.perp() * sail_yaw;
        (
            arm,
            flat_plate_force(flow, angle, AIR_DENSITY_KG_M3, area, SAIL_BASE_DRAG),
        )
    }
}

impl BrigRig {
    pub(crate) fn assist_turn(
        &self,
        sails: &mut [DriveTrim; 4],
        wind: Vector,
        yaw: f64,
        dir: f64,
        g: f64,
        astern: bool,
    ) {
        let now = self.angles();
        let data = std::array::from_fn(|i| {
            let a = sails[i].angle_rad.unwrap_or(now[i]);
            let (area, station, moment, force, side, limit, planned) = if i < 2 {
                let yard = &YARDS[i];
                let local = wind - Vector::new(0., yard.station_m * yaw);
                let (load, spin) = yard.wind_load(local, now[i], yaw, 1.);
                (
                    yard.area_m2,
                    yard.station_m,
                    yard.station_m * load.y + spin,
                    load.x,
                    load.y,
                    yard.brace_limit_rad,
                    if g < 0. {
                        let (f, h) = yard.wind_load(local, a, yaw, 1.);
                        yard.station_m * f.y + h
                    } else {
                        0.
                    },
                )
            } else {
                let boom = &FORE_AND_AFT_SAILS[i - 2];
                let (arm, load) = boom.wind_load(wind, now[i], yaw, 0., 1.);
                (
                    boom.area_m2(),
                    boom.pressure_luff().x,
                    arm.perp_dot(load),
                    load.x,
                    load.y,
                    -boom.trim_limit_rad,
                    if g < 0. {
                        let (r, f) = boom.wind_load(wind, a, yaw, 0., 1.);
                        r.perp_dot(f)
                    } else {
                        0.
                    },
                )
            };
            let scale = 0.5 * AIR_DENSITY_KG_M3 * wind.length_squared() * area * station.abs();
            (
                now[i],
                dir * moment,
                scale,
                force,
                dir * side,
                limit,
                0.5 * AIR_DENSITY_KG_M3 * wind.length_squared() * area,
                station,
                dir * planned,
                {
                    let t = if i < 2 { &BRACE } else { &SHEETS[i - 2] };
                    let u = f64::from(t.parts);
                    f64::from(t.hands) * HAND_PULL_N * u / (1. + 0.1 * u)
                },
            )
        });
        crate::allocate(
            sails,
            data,
            dir,
            g,
            wind.x,
            wind.y,
            wind.length(),
            std::array::from_fn(|i| self.sail_canvas(i)),
            astern,
        );
    }
}
