use std::f64::consts::{FRAC_PI_2, PI};

use crate::controller::{Cap, Settings, Side};
use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, flat_plate_force, sail_angle_control_torque,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveTrim {
    pub angle_rad: Option<f64>,
    pub canvas: f64,
}

impl DriveTrim {
    pub fn dinghy_actuator_angle(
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

pub(crate) struct LoadCurve {
    offset: f64,
    half_phase: f64,
    side: f64,
    limit_rad: f64,
    square: bool,
    profile_drag: f64,
}

impl LoadCurve {
    pub(crate) fn new(wind: Vector, limit_rad: f64, square: bool, base_drag: f64) -> Self {
        let unit = wind.normalize_or_zero();
        Self {
            offset: (1.0 + base_drag) * unit.x,
            half_phase: 0.5 * libm::atan2(unit.y.abs(), unit.x),
            side: if unit.y < 0.0 { -1.0 } else { 1.0 },
            limit_rad,
            square,
            profile_drag: base_drag * unit.x,
        }
    }

    fn sign(&self) -> f64 {
        if self.square { 1.0 } else { -1.0 }
    }

    fn load(&self, angle_rad: f64) -> f64 {
        // Hull-axis force in units of dynamic pressure times area.
        // A square yard's zero is abeam.
        self.offset + self.sign() * libm::cos(2.0 * (angle_rad - self.half_phase))
    }

    fn peak(&self, direction: f64) -> f64 {
        let shift = if self.sign() * direction > 0.0 {
            0.0
        } else {
            FRAC_PI_2
        };
        (self.half_phase - shift).clamp(-self.limit_rad, self.limit_rad)
    }

    fn angle_for(&self, load: f64, start: f64, end: f64) -> f64 {
        let low = start.min(end);
        let high = start.max(end);
        let phase = 0.5 * libm::acos(((load - self.offset) / self.sign()).clamp(-1.0, 1.0));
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

    pub(crate) fn drive_range(&self, angle_rad: f64) -> [f64; 3] {
        let [back, drive, ahead] =
            [self.peak(-1.0), self.side * angle_rad, self.peak(1.0)].map(|angle| self.load(angle));
        // Taper both directions to zero at the side-force extremum.
        let room = (drive - self.offset).abs();
        [back.max(drive - room), drive, ahead.min(drive + room)]
    }

    pub(crate) fn drive_angle(&self, load: f64) -> f64 {
        self.side * self.angle_for(load, self.peak(-1.0), self.peak(1.0))
    }

    pub(crate) fn peak_drive(&self) -> (f64, f64) {
        (self.load(self.peak(1.)), self.profile_drag)
    }

    pub(crate) fn near_backing(
        &self,
        sail: &mut DriveTrim,
        angle: f64,
        exposed: f64,
        request: f64,
        peak: bool,
    ) {
        // With cloth set, accept weaker backing at the near stop to avoid
        // hauling through peak drive. A bare boom can cross unloaded.
        let now = angle * self.side;
        let crest = self.peak(1.);
        let back = self.peak(-1.);
        let outer = if self.load(crest) <= 0. {
            now * back < 0.
        } else {
            (now - crest) * (back - crest) < 0. && exposed > 1e-6
        };
        if outer && self.load(-self.limit_rad) < self.profile_drag.min(0.) - 1e-8 {
            let target = if peak {
                -self.limit_rad
            } else {
                self.angle_for(request * self.load(back), crest, -self.limit_rad)
            };
            sail.angle_rad = Some(target * self.side);
            sail.canvas = if peak { request } else { 1. };
        }
    }

    // Compromise: leave an eighth of the estimated angular margin to zero drive.
    // The local wind can still change while the sail moves.
    pub(crate) fn project(&self, sail: &mut DriveTrim, base: DriveTrim) {
        if let (Some(a), Some(target)) = (base.angle_rad, sail.angle_rad) {
            let trough = self.half_phase - if self.square { FRAC_PI_2 } else { 0. };
            let distance = ((self.side * a - trough + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2).abs();
            let room = 0.875 * (0.5 * libm::acos(self.offset.clamp(-1., 1.)) - distance).max(0.);
            sail.angle_rad = Some(target.clamp(a - room, a + room));
        }
    }

    pub(crate) fn gather_on_path(&self, sail: &mut DriveTrim, angle: f64, exposed: f64) {
        let Some(target) = sail.angle_rad.map(|a| a * self.side) else {
            return;
        };
        let now = angle * self.side;
        let crest = self.peak(1.);
        let across = (target - crest) * (now - crest) < 0.;
        if self.load(now) > 1e-6 || across && self.load(crest) > 0. {
            sail.canvas = 0.;
            if across && exposed > 1e-6 {
                sail.angle_rad = None;
            }
        }
    }

    pub(crate) fn ease(
        &self,
        sail: &mut DriveTrim,
        current: f64,
        effort: f64,
        gather: bool,
        direct: bool,
    ) {
        let rest = if self.square {
            let (lo, hi) = (self.peak(-1.), self.peak(1.));
            self.angle_for(0f64.clamp(self.load(lo), self.load(hi)), lo, hi)
        } else {
            (2. * self.half_phase - PI).max(-self.limit_rad)
        };
        let residual = self.load(rest) - if self.square { 0. } else { self.profile_drag };
        // Taper over two percent of pressure times area to soften the
        // cloth step where a released sail starts driving at its stop.
        let cloth = if gather {
            0.
        } else {
            (1. - residual.abs() / 0.02).clamp(0., 1.)
        };
        let neutral = (1. - effort) * cloth;
        sail.canvas = neutral + effort * sail.canvas;
        // A projected angle can strand a bare sheet short of backing.
        if direct || !self.square && sail.angle_rad.is_none() {
            return;
        }
        // Uncommitted travel spans the whole interval. Projecting the
        // actual angle avoids creeping toward a stop under repeated orders.
        let active = if sail.angle_rad.is_some() { effort } else { 0. };
        let center = neutral * rest * self.side + active * sail.angle_rad.unwrap_or(0.);
        let slack = (1. - neutral - active).max(0.) * self.limit_rad;
        sail.angle_rad = Some(current.clamp(center - slack, center + slack));
    }

    fn targets(&self, forward: f64) -> DriveTrim {
        let ahead = self.peak(1.0);
        let back = self.peak(-1.0);
        let (neutral, remaining) = if self.square {
            let load = 0.0_f64.clamp(self.load(back), self.load(ahead));
            (self.angle_for(load, back, ahead), load)
        } else {
            let free = 2.0 * self.half_phase - PI;
            if free >= -self.limit_rad {
                (free, self.profile_drag)
            } else {
                (-self.limit_rad, self.load(-self.limit_rad))
            }
        };
        let make = |angle, canvas| DriveTrim {
            angle_rad: (!self.square || canvas > 0.0).then_some(self.side * angle),
            canvas,
        };
        let neutral_canvas = if remaining.abs() <= self.profile_drag.abs() + 1.0e-12 {
            1.0
        } else {
            0.0
        };
        let forward = forward.clamp(-1.0, 1.0);
        if forward == 0.0 {
            let mut trim = make(neutral, neutral_canvas);
            if !self.square {
                trim.angle_rad = None;
            }
            return trim;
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

pub fn fore_and_aft_targets(
    wind: Vector,
    forward: f64,
    limit_rad: f64,
    base_drag: f64,
) -> DriveTrim {
    sail_targets(wind, forward, limit_rad, false, base_drag)
}

pub(crate) fn sail_targets(
    wind: Vector,
    forward: f64,
    limit_rad: f64,
    square: bool,
    base_drag: f64,
) -> DriveTrim {
    if wind.length_squared() == 0.0 {
        return DriveTrim {
            angle_rad: None,
            canvas: 1.0,
        };
    }
    let curve = LoadCurve::new(wind, limit_rad, square, base_drag);
    curve.targets(forward)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DinghyBacking(Option<f64>);

impl DinghyBacking {
    pub fn targets(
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
            false,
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
        let settings = Settings::from(self.policy);
        let wind = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
        let mut trim = self
            .backing
            .trim(parameters, motion, wind, forward, settings.side);
        let motor = trim.dinghy_actuator_angle(parameters, wind, exposed_canvas);
        trim.cap(parameters, motion, wind, settings.cap);
        (trim.angle_rad, motor, trim.canvas)
    }
}

impl From<CanvasPolicy> for Settings {
    fn from(policy: CanvasPolicy) -> Self {
        let (cap, side) = match policy {
            CanvasPolicy::AngleThenCanvas => (Cap::None, Side::Original),
            CanvasPolicy::Strict => (Cap::Strict, Side::Original),
            CanvasPolicy::Tapered => (Cap::Tapered, Side::Original),
            CanvasPolicy::StrictHoldSide => (Cap::Strict, Side::HoldBacking),
            CanvasPolicy::StrictRetainedSide => (Cap::Strict, Side::RetainBacking),
        };
        Self {
            cap,
            side,
            ..Default::default()
        }
    }
}

impl DinghyBacking {
    pub(crate) fn trim(
        &mut self,
        parameters: BoatParameters,
        motion: BoatMotion,
        wind: Vector,
        forward: f64,
        side: Side,
    ) -> DriveTrim {
        let mut trim = if side == Side::RetainBacking {
            self.targets(parameters, wind, forward, motion.sail_angle_rad)
        } else {
            fore_and_aft_targets(
                wind,
                forward,
                parameters.max_sail_angle_rad,
                parameters.sail_base_drag_coefficient,
            )
        };
        if side == Side::HoldBacking && forward < 0. {
            trim.hold_backing(parameters, motion, wind);
        }
        trim
    }
}
impl DriveTrim {
    pub(crate) fn hold_backing(
        &mut self,
        parameters: BoatParameters,
        motion: BoatMotion,
        wind: Vector,
    ) {
        let angle = motion.sail_angle_rad;
        if let Some(target) = self.angle_rad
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
            self.angle_rad = Some(-target);
        }
    }

    pub(crate) fn cap(
        &mut self,
        parameters: BoatParameters,
        motion: BoatMotion,
        wind: Vector,
        cap: Cap,
    ) {
        let angle = motion.sail_angle_rad;
        if cap != Cap::None
            && let Some(target) = self.angle_rad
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
            self.canvas = match cap {
                Cap::Tapered => {
                    let direction = (target - angle).signum();
                    let reserve = (direction * dry_torque).max(0.0);
                    let opposition = (-direction * full_canvas_torque).max(0.0) * self.canvas;
                    self.canvas
                        * (1.0
                            - (reserve / capacity)
                                * (1.0 - capacity / capacity.max(reserve + opposition)))
                }
                // Largest exposed fraction f for which abs(dry_torque - f * full_canvas_torque) <= capacity.
                _ if full_canvas_torque != 0.0 => ((capacity
                    + full_canvas_torque.signum() * dry_torque)
                    / full_canvas_torque.abs())
                .clamp(0.0, self.canvas),
                _ => self.canvas,
            };
        }
    }
}
