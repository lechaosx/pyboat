use crate::controller::{Controller, Drive, Helm, Settings};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, MotionIntent, SurfaceTargets, flat_plate_force,
    rudder_foil_force, sail_static_motor_stiffness_n_m_rad,
};

pub fn targets(
    parameters: BoatParameters,
    motion: BoatMotion,
    environment: Environment,
    intent: MotionIntent,
    force_trim: bool,
    load_aware_helm: bool,
) -> SurfaceTargets {
    let drive = if force_trim {
        Drive::ForceTrim
    } else {
        Drive::Simple
    };
    let helm = if load_aware_helm {
        Helm::LoadAware
    } else {
        Helm::Direct
    };
    let settings = Settings {
        drive,
        helm,
        ..Settings::PRODUCTION
    };
    Controller::new(parameters.hull.shape, settings, motion, environment)
        .unwrap()
        .orders_for(parameters, motion, environment, intent)
        .surfaces()
}

impl Helm {
    pub(crate) fn target(
        self,
        parameters: BoatParameters,
        motion: BoatMotion,
        environment: Environment,
        turn: f64,
    ) -> f64 {
        let turn = turn.clamp(-1., 1.);
        let water = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.true_water_velocity_m_s - motion.velocity_m_s);
        match self {
            Helm::Direct if parameters.hull.shape == simulation::HullShape::Brig => {
                crate::brig::helm_target_rad(parameters, turn)
            }
            Helm::Direct => -turn * parameters.max_rudder_angle_rad,
            Helm::FlowRelative => {
                flow_relative_helm_target(parameters.max_rudder_angle_rad, water, turn)
            }
            Helm::LoadAware => loaded_helm_target(
                parameters,
                motion.rudder_angle_rad,
                water - parameters.rudder_position_m.perp() * motion.angular_velocity_rad_s,
                turn,
            ),
        }
    }
}

pub(crate) struct BoomTarget {
    pub trim: Option<f64>,
    pub motor: Option<f64>,
    pub sheet_only: bool,
}

impl BoomTarget {
    fn direct(trim: f64) -> Self {
        Self {
            trim: Some(trim),
            motor: Some(trim),
            sheet_only: false,
        }
    }
}

impl Drive {
    pub(crate) fn angle(
        self,
        parameters: BoatParameters,
        motion: BoatMotion,
        environment: Environment,
        intent: MotionIntent,
    ) -> BoomTarget {
        let power = intent.forward.clamp(-1., 1.);
        let simple = || simple_angle(parameters, motion, environment, intent);
        let mast_wind = || {
            Rotation::new(-motion.angle_rad)
                .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s)
                - parameters.mast_position_m.perp() * motion.angular_velocity_rad_s
        };
        let angle = match self {
            // Without an order the sheet runs out and the sail flies. With the wind more from
            // astern than from the side, a loose sail would fill and go on driving the boat,
            // while one held in the middle mostly brakes, so the crew holds it there. Letting
            // it out already where the boom's reach ends would make it beat, because a stopped
            // boat comes to lie with the wind just there.
            // Compromise: this stands in for a crew that lowers the sail. On a run at some 150 to
            // 170 degrees off the wind the sail in the middle still drives, and in 11 to 14 m/s
            // the boat can take more than a minute to stop.
            Drive::Simple
                if intent == MotionIntent::default()
                    && libm::atan2(-mast_wind().y, -mast_wind().x).abs() < 0.75 * PI =>
            {
                return BoomTarget {
                    trim: None,
                    motor: Some(
                        parameters
                            .max_sail_angle_rad
                            .copysign(motion.sail_angle_rad),
                    ),
                    sheet_only: true,
                };
            }
            Drive::Simple => simple(),
            Drive::ForceTrim => {
                return force_trim_target(
                    parameters,
                    motion.sail_angle_rad,
                    mast_wind(),
                    power,
                    simple(),
                );
            }
            Drive::Feather => {
                simple()
                    + (1. - power.abs())
                        * feather_angle(
                            parameters.max_sail_angle_rad,
                            motion.sail_angle_rad,
                            mast_wind(),
                        )
            }
            Drive::Release | Drive::WindRelease | Drive::ShedDrive => {
                return release_sheet_targets(parameters, motion, environment, intent, self);
            }
            Drive::AngleCanvas | Drive::Shared => unreachable!(),
        };
        BoomTarget::direct(angle)
    }
}

fn simple_angle(
    parameters: BoatParameters,
    motion: BoatMotion,
    environment: Environment,
    intent: MotionIntent,
) -> f64 {
    let body = Rotation::new(-motion.angle_rad);
    let wind = body.transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
    let raw_from = if wind.length_squared() == 0.0 {
        0.0
    } else {
        libm::atan2(wind.y, wind.x).rem_euclid(TAU) - PI
    };
    let side = if raw_from == 0.0
        || (raw_from.abs() > PI - f64::from(10_f32.to_radians())
            && raw_from * motion.sail_angle_rad < 0.0)
    {
        if motion.sail_angle_rad == 0.0 {
            1.0
        } else {
            motion.sail_angle_rad.signum()
        }
    } else {
        raw_from.signum()
    };
    let from = raw_from.abs().copysign(side);
    let limit = parameters.max_sail_angle_rad;
    // RYA points of sail: tight upwind, eased across/downwind. Half the apparent
    // angle interpolates those endpoints for this flat-plate model, not every real rig.
    // https://www.rya.org.uk/training/do-you-know-your-points-of-sail/
    let drive = (from * 0.5).clamp(-limit, limit);
    let power = intent.forward.clamp(-1.0, 1.0);
    if power < 0.0 {
        let backing_side = if raw_from == 0.0 {
            side
        } else {
            raw_from.signum()
        };
        let back = (raw_from * 0.5 - backing_side * FRAC_PI_2).clamp(-limit, limit);
        -power * back
    } else {
        power * drive
    }
}
fn release_sheet_targets(
    parameters: BoatParameters,
    motion: BoatMotion,
    environment: Environment,
    intent: MotionIntent,
    baseline: Drive,
) -> BoomTarget {
    let power = intent.forward.clamp(-1.0, 1.0);
    let limit = parameters.max_sail_angle_rad;
    let interpolation_limit = match baseline {
        Drive::WindRelease => f64::INFINITY,
        _ => limit,
    };
    let full = simple_angle(
        BoatParameters {
            max_sail_angle_rad: interpolation_limit,
            ..parameters
        },
        motion,
        environment,
        MotionIntent {
            forward: power.signum(),
            ..intent
        },
    );
    let shed_drive = matches!(baseline, Drive::ShedDrive);
    let (sheet, sail) = if power == 0.0 && !shed_drive {
        (None, None)
    } else {
        let wind = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
        let from = libm::atan2(-wind.y, -wind.x);
        // Wrapping about the current boom preserves which stay it drifts toward.
        let turn_to_trailing = (from - motion.sail_angle_rad + PI).rem_euclid(TAU) - PI;
        // Calm and exact upstream alignment give the stationary boom no preferred motion.
        let passive_angle = if wind.length_squared() == 0.0 || turn_to_trailing == -PI {
            motion.sail_angle_rad
        } else {
            motion.sail_angle_rad + turn_to_trailing
        }
        .clamp(-interpolation_limit, interpolation_limit);
        let sheet_in = shed_drive && {
            let load = |angle| {
                flat_plate_force(
                    wind,
                    angle,
                    parameters.air_density_kg_m3,
                    parameters.sail_area_m2,
                    parameters.sail_base_drag_coefficient,
                )
            };
            let released = load(passive_angle);
            let centered = load(0.0);
            centered.x.abs() < released.x.abs()
                && centered.length_squared() <= released.length_squared()
        };
        if power == 0.0 {
            (sheet_in.then_some(0.0), None)
        } else {
            let neutral = if sheet_in { 0.0 } else { passive_angle };
            let angle = Some({
                let trim = neutral * (1.0 - power.abs()) + full * power.abs();
                trim.clamp(-limit, limit)
            });
            (angle, angle)
        }
    };
    BoomTarget {
        trim: sail.or(sheet),
        motor: sail.or(sheet),
        sheet_only: sail.is_none() && sheet.is_some(),
    }
}
fn feather_angle(limit: f64, current: f64, wind: Vector) -> f64 {
    if wind == Vector::ZERO {
        return current.clamp(-limit, limit);
    }
    // Either parallel direction sheds pressure. The nearest one avoids
    // swinging through broadside solely to reduce load.
    let from = libm::atan2(-wind.y, -wind.x);
    let parallel = from - ((from - current) / PI).round() * PI;
    parallel.clamp(-limit, limit)
}

fn flow_relative_helm_target(limit: f64, water: Vector, turn: f64) -> f64 {
    // The chord correction has little authority at low speed. Using the full
    // speed also tapers the correction when either side is equally plausible.
    const CALM_SPEED_M_S: f64 = 0.25;
    let neutral = libm::atan2(
        water.x * water.y,
        water.length_squared() + CALM_SPEED_M_S.powi(2),
    )
    .clamp(-limit, limit);
    (1.0 - turn.abs()) * neutral - turn * limit
}

pub(crate) fn uniform_sail_peak_moment(parameters: BoatParameters, wind: Vector) -> f64 {
    // In uniform wind the triangular sail's pressure center is one third of the boom from its mast.
    parameters.air_density_kg_m3
        * parameters.sail_area_m2
        * wind.length_squared()
        * parameters.boom_length_m
        / 3.0
}

pub(crate) fn sail_motor_angle_for_trim(
    trim: f64,
    wind_from: f64,
    peak_moment: f64,
    capacity: f64,
    stiffness: f64,
) -> f64 {
    let moment = -peak_moment * libm::sin(trim - wind_from);
    trim - moment.clamp(-capacity, capacity) / stiffness
}

fn force_trim_target(
    parameters: BoatParameters,
    sail_angle: f64,
    wind: Vector,
    power: f64,
    simple_target: f64,
) -> BoomTarget {
    let limit = parameters.max_sail_angle_rad;
    let capacity = parameters.max_sail_actuator_torque_n_m;
    let peak_moment = uniform_sail_peak_moment(parameters, wind);
    if peak_moment == 0.0 {
        return BoomTarget::direct(0.0);
    }
    let stiffness = sail_static_motor_stiffness_n_m_rad(parameters);
    let from = libm::atan2(-wind.y, -wind.x);
    let current = sail_angle.clamp(-limit, limit);
    let motor_target = |trim: f64| BoomTarget {
        trim: Some(trim),
        motor: Some(sail_motor_angle_for_trim(
            trim,
            from,
            peak_moment,
            capacity,
            stiffness,
        )),
        sheet_only: false,
    };
    // Boat-axis pressure varies as cos(2θ − φ) − cos(φ). Base drag is constant across trim.
    let surge = |angle: f64| libm::cos(2.0 * angle - from);
    if peak_moment <= capacity {
        let endpoint = if power == 0.0 {
            0.0
        } else if power < 0.0 && FRAC_PI_2 - from.abs() * 0.5 >= limit && current != 0.0 {
            // Both backing angles fall outside the shrouds. Keep the existing side through headwind.
            limit.copysign(current)
        } else {
            simple_target / power.abs()
        };
        let want = surge(0.0) + power.abs() * (surge(endpoint) - surge(0.0));
        return motor_target(trim_for_surge(from, 0.0, endpoint, want));
    }

    let inverted = from - from.signum() * PI;
    let hold_width = libm::asin(capacity / peak_moment);
    let from_inverted = (current - inverted).abs();
    let holds_inverted = peak_moment < stiffness && from_inverted < hold_width;
    let pinned_away_from_wind = from_inverted < FRAC_PI_2
        && from_inverted > hold_width
        && current * (current - inverted) > 0.0;
    if pinned_away_from_wind {
        let stop = limit.copysign(current - inverted);
        return if power > 0.0 {
            // Sustained drive can pull the boom across once the load falls below the hand-force limit.
            BoomTarget::direct(stop * (1.0 - power) + simple_target)
        } else {
            motor_target(stop)
        };
    }

    let (feather, width) = if holds_inverted {
        // Wind pushing the boom away from an inverted feather can run it out to the shrouds.
        // Use half the effort for steady trim and keep the other half to recover from disturbances.
        (inverted, libm::asin(0.5 * capacity / peak_moment))
    } else {
        (from, hold_width)
    };
    let low = (feather - width).clamp(-limit, limit);
    let high = (feather + width).clamp(-limit, limit);
    let neutral = feather.clamp(low, high);
    let phase = (2.0 * neutral - from) / PI;
    let before = ((from + (phase.ceil() - 1.0) * PI) * 0.5).clamp(low, neutral);
    let after = ((from + (phase.floor() + 1.0) * PI) * 0.5).clamp(neutral, high);
    let neutral_surge = surge(neutral);
    let benefit = |angle| (surge(angle) - neutral_surge) * power.signum();
    let left = benefit(before);
    let right = benefit(after);
    let endpoint = if left > right && left > 0.0 {
        before
    } else if right > 0.0 {
        after
    } else {
        neutral
    };
    let local_surge = surge(endpoint);
    let mut fraction = power.abs();
    if holds_inverted && power > 0.0 {
        let drive = simple_target / power;
        let drive_surge = surge(drive);
        if drive_surge > local_surge && drive * current < 0.0 {
            // Keep at least the first half of the stick on the current side. Stronger drive
            // can pull the boom across to make use of the next point of sail.
            let handoff = 0.5 + 0.5 * (local_surge - neutral_surge) / (drive_surge - neutral_surge);
            if power > handoff {
                let crossing = (power - handoff) / (1.0 - handoff);
                let local = motor_target(endpoint).motor.unwrap();
                return BoomTarget {
                    trim: Some(endpoint + crossing * (drive - endpoint)),
                    motor: Some(local + crossing * (drive - local)),
                    sheet_only: false,
                };
            }
            fraction /= handoff;
        }
    }
    let want = neutral_surge + fraction * (local_surge - neutral_surge);
    motor_target(trim_for_surge(from, neutral, endpoint, want))
}

fn trim_for_surge(from: f64, neutral: f64, endpoint: f64, surge: f64) -> f64 {
    if endpoint == neutral {
        return neutral;
    }
    // Select the inverse cosine root on the arc between neutral and the endpoint.
    let halfway_phase = neutral + endpoint - from;
    let revolution = (halfway_phase / TAU).round() * TAU;
    ((from + revolution + libm::acos(surge.clamp(-1.0, 1.0)).copysign(halfway_phase - revolution))
        * 0.5)
        .clamp(neutral.min(endpoint), neutral.max(endpoint))
}

fn loaded_helm_target(
    parameters: BoatParameters,
    rudder_angle: f64,
    water: Vector,
    turn: f64,
) -> f64 {
    let limit = parameters.max_rudder_angle_rad;
    let capacity = parameters.max_rudder_actuator_torque_n_m();
    let broadside_force_per_speed_squared = rudder_foil_force(
        Vector::Y,
        0.0,
        parameters.water_density_kg_m3,
        parameters.rudder_area_m2,
        parameters.rudder_area_m2,
        parameters.rudder_draw_length_m,
        parameters.rudder_base_drag_coefficient,
    )
    .y;
    let peak_moment = broadside_force_per_speed_squared
        * water.length_squared()
        * parameters.rudder_draw_length_m
        * 0.5;
    if peak_moment == 0.0 {
        return -turn * limit;
    }
    let sternway = water.x > 0.0;
    let streamwise = if sternway { water } else { -water };
    let aligned = libm::atan2(streamwise.y, streamwise.x);
    let peak_load_in_travel = peak_moment * libm::sin((aligned.abs() + limit).min(FRAC_PI_2));
    let available = if sternway {
        // Astern, crossing the effort limit can sweep the blade to the stop. Retain
        // more recovery effort as the maximum load in the rudder's travel increases.
        capacity * (capacity / peak_load_in_travel).min(1.0)
    } else {
        capacity
    };
    let width = libm::asin((available / peak_moment).min(1.0));
    let (low, high) = if peak_moment <= capacity {
        (-limit, limit)
    } else {
        (
            (aligned - width).clamp(-limit, limit),
            (aligned + width).clamp(-limit, limit),
        )
    };
    let neutral = 0.0_f64.clamp(low, high);
    let endpoint = if turn > 0.0 { low } else { high };
    let angle = neutral + turn.abs() * (endpoint - neutral);
    let moment =
        if sternway { peak_moment } else { -peak_moment } * libm::sin(rudder_angle - aligned);
    let stiffness = capacity / (limit / 10.0);
    angle - moment.clamp(-capacity, capacity) / stiffness
}
