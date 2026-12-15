use std::f64::consts::{FRAC_PI_2, PI};

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, flat_plate_force, sail_angle_control_torque,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CanvasPolicy {
    #[default]
    AngleThenCanvas,
    Strict,
    Tapered,
    StrictHoldSide,
    StrictRetainedSide,
}

#[derive(Default)]
pub struct DinghyCanvas {
    policy: CanvasPolicy,
    backing: DinghyBacking,
}

impl DinghyCanvas {
    pub fn set_policy(&mut self, policy: CanvasPolicy) {
        if self.policy != policy {
            self.policy = policy;
            self.backing = DinghyBacking::default();
        }
    }

    pub fn targets(
        &mut self,
        parameters: BoatParameters,
        motion: BoatMotion,
        environment: Environment,
        forward: f64,
        exposed_canvas: f64,
    ) -> (Option<f64>, f64) {
        let (_, motor, canvas) =
            self.target_details(parameters, motion, environment, forward, exposed_canvas);
        (motor, canvas)
    }

    pub fn target_details(
        &mut self,
        parameters: BoatParameters,
        motion: BoatMotion,
        environment: Environment,
        forward: f64,
        exposed_canvas: f64,
    ) -> (Option<f64>, Option<f64>, f64) {
        let wind = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
        let mut trim = if self.policy == CanvasPolicy::StrictRetainedSide {
            self.backing
                .targets(parameters, wind, forward, motion.sail_angle_rad)
        } else {
            fore_and_aft_targets(
                wind,
                forward,
                parameters.max_sail_angle_rad,
                parameters.sail_base_drag_coefficient,
            )
        };
        let angle = motion.sail_angle_rad;
        if self.policy == CanvasPolicy::StrictHoldSide
            && forward < 0.0
            && let Some(target) = trim.angle_rad
            && target * angle < 0.0
            && (-wind).to_angle().abs() < PI - 2.0 * parameters.max_sail_angle_rad
            && flat_plate_force(
                wind,
                -target,
                parameters.air_density_kg_m3,
                parameters.sail_area_m2,
                parameters.sail_base_drag_coefficient,
            )
            .x < 0.0
        {
            trim.angle_rad = Some(-target);
        }
        let motor_angle = trim.dinghy_actuator_angle(parameters, wind, exposed_canvas);
        if self.policy != CanvasPolicy::AngleThenCanvas
            && let Some(target) = trim.angle_rad
        {
            // Estimate the full-cloth moment with uniform wind and a triangular sail's pressure arm.
            let full_canvas_force = flat_plate_force(
                wind,
                angle,
                parameters.air_density_kg_m3,
                parameters.sail_area_m2,
                parameters.sail_base_drag_coefficient,
            );
            let arm = Rotation::new(angle) * Vector::new(-parameters.boom_length_m / 3.0, 0.0);
            let full_canvas_torque = arm.perp_dot(full_canvas_force);
            let dry_torque = sail_angle_control_torque(parameters, motion, target);
            let capacity = parameters.max_sail_actuator_torque_n_m;
            trim.canvas = match self.policy {
                CanvasPolicy::Tapered => {
                    let direction = (target - angle).signum();
                    let reserve = (direction * dry_torque).max(0.0);
                    let opposition = (-direction * full_canvas_torque).max(0.0) * trim.canvas;
                    trim.canvas
                        * (1.0
                            - (reserve / capacity)
                                * (1.0 - capacity / capacity.max(reserve + opposition)))
                }
                // Largest exposed fraction f for which abs(dry_torque - f * full_canvas_torque) <= capacity.
                _ if full_canvas_torque != 0.0 => ((capacity
                    + full_canvas_torque.signum() * dry_torque)
                    / full_canvas_torque.abs())
                .clamp(0.0, trim.canvas),
                _ => trim.canvas,
            };
        }
        (trim.angle_rad, motor_angle, trim.canvas)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DriveTrim {
    angle_rad: Option<f64>,
    canvas: f64,
}

impl DriveTrim {
    fn dinghy_actuator_angle(
        &self,
        parameters: BoatParameters,
        wind: Vector,
        exposed_canvas: f64,
    ) -> Option<f64> {
        let trim = self.angle_rad?;
        let parameters = BoatParameters {
            sail_area_m2: parameters.sail_area_m2 * exposed_canvas,
            ..parameters
        };
        let from = libm::atan2(-wind.y, -wind.x);
        Some(crate::sailor_trial::sail_motor_angle_for_trim(
            trim,
            from,
            crate::sailor_trial::uniform_sail_peak_moment(parameters, wind),
            parameters.max_sail_actuator_torque_n_m,
            simulation::sail_static_motor_stiffness_n_m_rad(parameters),
        ))
    }
}

struct LoadCurve {
    offset: f64,
    half_phase: f64,
    side: f64,
    limit_rad: f64,
    profile_drag: f64,
}

impl LoadCurve {
    fn new(wind: Vector, limit_rad: f64, base_drag: f64) -> Self {
        let unit = wind.normalize_or_zero();
        Self {
            offset: (1.0 + base_drag) * unit.x,
            half_phase: 0.5 * libm::atan2(unit.y.abs(), unit.x),
            side: if unit.y < 0.0 { -1.0 } else { 1.0 },
            limit_rad,
            profile_drag: base_drag * unit.x,
        }
    }

    fn load(&self, angle_rad: f64) -> f64 {
        // Hull-axis force in units of dynamic pressure times area.
        self.offset - libm::cos(2.0 * (angle_rad - self.half_phase))
    }

    fn peak(&self, direction: f64) -> f64 {
        let shift = if direction < 0.0 { 0.0 } else { FRAC_PI_2 };
        (self.half_phase - shift).clamp(-self.limit_rad, self.limit_rad)
    }

    fn angle_for(&self, load: f64, start: f64, end: f64) -> f64 {
        let low = start.min(end);
        let high = start.max(end);
        let phase = 0.5 * libm::acos((self.offset - load).clamp(-1.0, 1.0));
        [
            self.half_phase - phase,
            self.half_phase + phase,
            self.half_phase + phase - PI,
        ]
        .map(|angle| angle.clamp(low, high))
        .into_iter()
        .min_by(|a, b| {
            let a_error = (self.load(*a) - load).abs();
            let b_error = (self.load(*b) - load).abs();
            if (a_error - b_error).abs() <= 1.0e-12 {
                (a - start).abs().total_cmp(&(b - start).abs())
            } else {
                a_error.total_cmp(&b_error)
            }
        })
        .unwrap()
    }

    fn backing_extrema(&self, side: f64) -> [f64; 2] {
        // Centerline gives profile drag. Over the dinghy's travel on each side,
        // the other extrema are at a shroud or the sine curve's turning point.
        if side == self.side {
            let eased = if self.load(self.limit_rad) > self.profile_drag {
                self.limit_rad
            } else {
                0.0
            };
            [self.half_phase.min(self.limit_rad), eased]
        } else {
            let powered = if self.load(-self.limit_rad) < self.profile_drag {
                -self.limit_rad
            } else {
                0.0
            };
            [powered, (self.half_phase - FRAC_PI_2).max(-self.limit_rad)]
        }
    }

    fn targets(&self, forward: f64) -> DriveTrim {
        let ahead = self.peak(1.0);
        let back = self.peak(-1.0);
        let free = 2.0 * self.half_phase - PI;
        let (neutral, remaining) = if free >= -self.limit_rad {
            (free, self.profile_drag)
        } else {
            (-self.limit_rad, self.load(-self.limit_rad))
        };
        let make = |angle, canvas| DriveTrim {
            angle_rad: Some(self.side * angle),
            canvas,
        };
        let neutral_canvas = if remaining.abs() <= self.profile_drag.abs() + 1.0e-12 {
            1.0
        } else {
            0.0
        };
        let forward = forward.clamp(-1.0, 1.0);
        if forward == 0.0 {
            return DriveTrim {
                angle_rad: None,
                canvas: neutral_canvas,
            };
        }
        let direction = forward.signum();
        let effort = forward.abs();
        let powered = if forward > 0.0 { ahead } else { back };
        let available = direction * self.load(powered);
        if available <= 0.0 {
            return make(neutral + effort * (powered - neutral), 0.0);
        }
        let request = effort * self.load(powered);
        if neutral_canvas == 0.0 && remaining * direction < 0.0 {
            // The released sail is on a stop that drives the other way.
            // Set the cloth gradually as the boom crosses to its working trim.
            return make(powered, effort);
        }
        if remaining * direction > request.abs() {
            return make(
                neutral,
                if neutral_canvas == 0.0 {
                    request / remaining
                } else {
                    1.0
                },
            );
        }
        make(self.angle_for(request, neutral, powered), 1.0)
    }
}

fn fore_and_aft_targets(wind: Vector, forward: f64, limit_rad: f64, base_drag: f64) -> DriveTrim {
    if wind.length_squared() == 0.0 {
        return DriveTrim {
            angle_rad: None,
            canvas: 1.0,
        };
    }
    let curve = LoadCurve::new(wind, limit_rad, base_drag);
    curve.targets(forward)
}

#[derive(Clone, Copy, Debug, Default)]
struct DinghyBacking(Option<f64>);

impl DinghyBacking {
    fn targets(
        &mut self,
        parameters: BoatParameters,
        wind: Vector,
        forward: f64,
        boom_angle_rad: f64,
    ) -> DriveTrim {
        if forward >= 0.0 {
            self.0 = None;
            return fore_and_aft_targets(
                wind,
                forward,
                parameters.max_sail_angle_rad,
                parameters.sail_base_drag_coefficient,
            );
        }
        let curve = LoadCurve::new(
            wind,
            parameters.max_sail_angle_rad,
            parameters.sail_base_drag_coefficient,
        );
        let side = self.0.get_or_insert(if boom_angle_rad == 0.0 {
            curve.side
        } else {
            boom_angle_rad.signum()
        });
        let gathered = DriveTrim {
            angle_rad: None,
            canvas: 0.0,
        };
        if wind.length_squared() == 0.0 {
            return gathered;
        }
        let useful = |angle| curve.load(angle) < curve.profile_drag.min(0.0) - 1.0e-12;
        let mut extrema = curve.backing_extrema(*side);
        if !useful(extrema[0]) {
            extrema = curve.backing_extrema(-*side);
            if !useful(extrema[0]) {
                return gathered;
            }
            *side = -*side;
        }

        let [powered, eased] = extrema;
        let request = forward.abs().min(1.0) * curve.load(powered);
        let eased_load = curve.load(eased);
        if eased_load < request {
            DriveTrim {
                angle_rad: Some(curve.side * eased),
                canvas: request / eased_load,
            }
        } else {
            DriveTrim {
                angle_rad: Some(curve.side * curve.angle_for(request, eased, powered)),
                canvas: 1.0,
            }
        }
    }
}
