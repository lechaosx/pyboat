use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, HullShape, MotionIntent, SurfaceTargets,
    flat_plate_force, sail_hinge_moment_of_inertia_kg_m2,
};

use crate::{
    angle_canvas::{DinghyBacking, DriveTrim, fore_and_aft_targets},
    brig::{self, BrigRig, FORE_AND_AFT_SAILS, YARDS},
    dinghy_parameters,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Simple,
    ForceTrim,
    Feather,
    Release,
    WindRelease,
    ShedDrive,
    AngleCanvas,
    Shared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Helm {
    Direct,
    LoadAware,
    FlowRelative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    None,
    Strict,
    Tapered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Original,
    HoldBacking,
    RetainBacking,
    Directional,
    Penalized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switching {
    None,
    Physical,
    Remembered,
    Travel,
    MemoryCost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Off,
    Zero,
    Naive,
    Quadrant,
    Always,
}

impl Gate {
    fn weight(self, intent: MotionIntent) -> f64 {
        let drive = intent.forward.abs().min(1.0);
        let turn = intent.turn.abs().min(1.0);
        match self {
            Self::Off => 0.0,
            Self::Zero if drive == 0.0 => turn,
            Self::Zero => 0.0,
            Self::Naive => turn * (1.0 - drive),
            Self::Quadrant => (turn - drive).max(0.0),
            Self::Always => turn,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assist {
    Blend,
    Transfer,
    Bounded,
    TurnTrim,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub drive: Drive,
    pub helm: Helm,
    pub cap: Cap,
    pub side: Side,
    pub switching: Switching,
    pub horizon_s: f64,
    pub gate: Gate,
    pub assist: Assist,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            drive: Drive::AngleCanvas,
            ..Self::PRODUCTION
        }
    }
}

impl Settings {
    pub const PRODUCTION: Self = Self {
        drive: Drive::Simple,
        helm: Helm::Direct,
        cap: Cap::None,
        side: Side::Original,
        switching: Switching::None,
        horizon_s: 4.0,
        gate: Gate::Off,
        assist: Assist::Blend,
    };

    pub fn validate(self, shape: HullShape) -> Result<(), &'static str> {
        if !self.horizon_s.is_finite() || self.horizon_s <= 0.0 {
            return Err("Switching horizon must be positive and finite.");
        }
        let brig = shape == HullShape::Brig;
        match self.drive {
            Drive::Shared if !brig => return Err("Sharing canvas requires multiple sails."),
            Drive::AngleCanvas | Drive::Shared => {}
            _ if brig => return Err("The brig uses individual or shared canvas."),
            _ => {}
        }
        if brig && self.cap != Cap::None {
            return Err("Canvas caps require the dinghy boom motor.");
        }
        if matches!(self.side, Side::HoldBacking | Side::RetainBacking)
            && (brig || self.drive != Drive::AngleCanvas)
        {
            return Err("Backing-side rules require the dinghy's angle-then-canvas drive.");
        }
        if self.switching != Switching::None
            && !matches!(self.side, Side::Directional | Side::Penalized)
        {
            return Err("Switching preference requires a score for both sides.");
        }
        if self.drive == Drive::ForceTrim
            && (self.side != Side::Original || self.gate != Gate::Off || self.cap != Cap::None)
        {
            return Err("Force trim already solves the loaded motor command for a full sail.");
        }
        if self.drive == Drive::Shared && self.gate != Gate::Off {
            return Err("Yard assistance needs individually controlled canvas.");
        }
        if self.assist == Assist::Transfer && (!brig || self.side != Side::Original) {
            return Err("Drive transfer requires the original trim branches of two square sails.");
        }
        if self.assist == Assist::TurnTrim && (!brig || self.gate != Gate::Zero) {
            return Err("The brig's fractional turn trim requires the zero-drive gate.");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orders {
    /// Dinghy uses slot zero. Brig order is fore yard, main yard, jib, spanker.
    pub sails: [DriveTrim; 4],
    pub motor: Option<f64>,
    pub sheet_only: bool,
    /// `None` lets go of the tiller.
    pub rudder: Option<f64>,
}

impl Orders {
    pub(crate) fn surfaces(self) -> SurfaceTargets {
        SurfaceTargets {
            sheet_target_angle_rad: self.motor.unwrap_or_default(),
            sail_target_angle_rad: if self.sheet_only { None } else { self.motor },
            rudder_target_angle_rad: self.rudder,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Controller {
    settings: Settings,
    brig: Option<BrigRig>,
    canvas: f64,
    backing: DinghyBacking,
    sides: [f64; 4],
}

impl Controller {
    pub(crate) fn production() -> Self {
        Self {
            settings: Settings::PRODUCTION,
            brig: None,
            canvas: 1.0,
            backing: DinghyBacking::default(),
            sides: [0.; 4],
        }
    }

    pub fn new(
        shape: HullShape,
        settings: Settings,
        motion: BoatMotion,
        environment: Environment,
    ) -> Result<Self, &'static str> {
        settings.validate(shape)?;
        let brig = (shape == HullShape::Brig).then(|| {
            let mut rig = BrigRig::default();
            (rig.angles_rad, rig.fore_and_aft_angles_rad) =
                rig.targets(motion, environment, MotionIntent::default());
            rig
        });
        Ok(Self {
            settings,
            brig,
            ..Self::production()
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) -> Result<(), &'static str> {
        settings.validate(self.parameters().hull.shape)?;
        if settings.side != Side::RetainBacking {
            self.backing = DinghyBacking::default();
        }
        if !matches!(settings.side, Side::Directional | Side::Penalized) {
            self.sides = [0.; 4];
        }
        self.settings = settings;
        Ok(())
    }

    pub fn brig(&self) -> Option<&BrigRig> {
        self.brig.as_ref()
    }

    pub fn parameters(&self) -> BoatParameters {
        if self.brig.is_some() {
            brig::parameters()
        } else {
            dinghy_parameters()
        }
    }

    pub fn canvas(&self) -> f64 {
        self.brig
            .as_ref()
            .map_or(self.canvas, BrigRig::exposed_canvas)
    }

    pub fn orders(
        &mut self,
        motion: BoatMotion,
        environment: Environment,
        intent: MotionIntent,
    ) -> Orders {
        self.orders_for(self.parameters(), motion, environment, intent)
    }

    pub(crate) fn orders_for(
        &mut self,
        p: BoatParameters,
        motion: BoatMotion,
        env: Environment,
        intent: MotionIntent,
    ) -> Orders {
        let settings = self.settings;
        let wind = Rotation::new(-motion.angle_rad)
            .transform_vector(env.true_wind_velocity_m_s - motion.velocity_m_s);
        let mut sheet_only = false;
        let mut drive_motor = None;
        let mut sails = if let Some(rig) = &self.brig {
            if settings.drive == Drive::Shared {
                rig.shared_targets(wind, motion.angular_velocity_rad_s, intent.forward)
            } else {
                brig::angle_canvas_targets(wind, motion.angular_velocity_rad_s, intent.forward)
            }
        } else {
            let mut sails = [DriveTrim {
                angle_rad: None,
                canvas: 0.0,
            }; 4];
            sails[0] = if settings.drive == Drive::AngleCanvas {
                self.backing
                    .trim(p, motion, wind, intent.forward, settings.side)
            } else {
                let target = settings.drive.angle(p, motion, env, intent);
                sheet_only = target.sheet_only;
                drive_motor = target.motor;
                DriveTrim {
                    angle_rad: target.trim,
                    canvas: 1.,
                }
            };
            sails
        };
        let weight = settings.gate.weight(intent);
        let rig = TrimContext {
            p,
            brig: self.brig.as_ref(),
            motion,
            wind,
            intent,
        };
        let original = sails[0];
        sails = rig.resolve(sails, settings, &mut self.sides, weight);
        if sails[0].angle_rad != original.angle_rad {
            drive_motor = sails[0].angle_rad;
            sheet_only = false;
        }
        let motor = if self.brig.is_some() {
            None
        } else if settings.drive == Drive::AngleCanvas {
            sails[0].dinghy_actuator_angle(p, wind, self.canvas)
        } else {
            drive_motor
        };
        // A loose sail that the wind presses against a shroud goes on driving the boat. The
        // crew then lets go of the tiller too, and the boat rounds up until the sail flies.
        // Between quick taps of the tiller the boom doesn't get that far, so the rudder still
        // ends each turn. The boom rests within a degree or so of its stop.
        let still_driven = settings.drive == Drive::Simple
            && sheet_only
            && motion.sail_angle_rad.abs() > p.max_sail_angle_rad - 0.02;
        Orders {
            sails,
            motor,
            sheet_only,
            rudder: (!still_driven).then(|| settings.helm.target(p, motion, env, intent.turn)),
        }
    }

    #[cfg(feature = "sailor-trial")]
    pub fn step(
        &mut self,
        simulation: &mut simulation::SharedSimulation,
        environment: Environment,
        intent: MotionIntent,
    ) -> Orders {
        let p = self.parameters();
        let motion = simulation.motion(0);
        let orders = self.orders_for(p, motion, environment, intent);
        let load = if let Some(rig) = &mut self.brig {
            let wind = Rotation::new(-motion.angle_rad)
                .transform_vector(environment.true_wind_velocity_m_s - motion.velocity_m_s);
            rig.move_canvas(orders.sails);
            let (force_n, yaw_moment_n_m) =
                if self.settings.drive == Drive::Shared && rig.exposed_canvas() == 0.0 {
                    (Vector::ZERO, 0.)
                } else {
                    rig.step_trim(motion, wind, orders.sails)
                };
            Some(simulation::HullLoad {
                force_n,
                yaw_moment_n_m,
            })
        } else {
            // The dinghy crew shortens the luff at one metre per second.
            let travel = simulation::DT_SECONDS / (2.0 * p.sail_area_m2 / p.boom_length_m);
            self.canvas = orders.sails[0]
                .canvas
                .clamp(self.canvas - travel, self.canvas + travel);
            None
        };
        simulation.advance_playground_rig(
            environment,
            orders.motor.map(|_| orders.surfaces()),
            orders.rudder,
            p.sail_area_m2 * self.canvas,
            load,
        );
        orders
    }
}

struct TrimContext<'a> {
    p: BoatParameters,
    brig: Option<&'a BrigRig>,
    motion: BoatMotion,
    wind: Vector,
    intent: MotionIntent,
}

impl TrimContext<'_> {
    fn resolve(
        &self,
        mut base: [DriveTrim; 4],
        settings: Settings,
        memory: &mut [f64; 4],
        weight: f64,
    ) -> [DriveTrim; 4] {
        let finalize = |mut sails: [DriveTrim; 4], memory: &mut [f64; 4], weight| {
            if matches!(settings.side, Side::Directional | Side::Penalized) {
                self.choose_sides(&mut sails, settings, memory, weight);
            }
            sails[0].cap(self.p, self.motion, self.wind, settings.cap);
            sails
        };
        if weight == 0.0 {
            return finalize(base, memory, 0.0);
        }
        let strategy = settings.assist;
        let yaw = self.motion.angular_velocity_rad_s;
        let direction = self.intent.turn.signum();
        let wind = self.wind;
        if strategy == Assist::Transfer {
            brig::assist_with_yards(&mut base, wind, yaw, direction * weight);
            return base;
        }
        let mut end = base;
        let mut anchor = [self.motion.sail_angle_rad; 4];
        if let Some(rig) = self.brig {
            anchor = rig.angles();
            let neutral = brig::angle_canvas_targets(wind, yaw, 0.);
            for (k, yard) in YARDS.iter().enumerate() {
                let local = wind - Vector::new(0., yard.station_m * yaw);
                if strategy == Assist::TurnTrim || local.length_squared() > 0.0 {
                    let turn = if strategy == Assist::TurnTrim {
                        self.intent.turn
                    } else {
                        direction
                    };
                    end[k] = yard.turn_trim(local, yaw, turn, neutral[k], anchor[k]);
                }
            }
            if strategy == Assist::TurnTrim {
                return finalize(end, memory, weight);
            }
        } else {
            if wind.length_squared() == 0. {
                return finalize(base, memory, weight);
            }
            anchor[0] = passive_dinghy_angle(self.p, wind, self.motion.sail_angle_rad);
            end[0] = self.turn_endpoint();
        }
        let trial = |fraction: f64| {
            let mut result = base;
            for k in 0..if self.brig.is_some() { 2 } else { 1 } {
                if self.brig.is_some()
                    && (wind - Vector::new(0., YARDS[k].station_m * yaw)).length_squared() == 0.0
                {
                    continue;
                }
                result[k] = blend(base[k], end[k], anchor[k], weight * fraction);
            }
            result
        };
        if strategy == Assist::Blend {
            return finalize(trial(1.), memory, weight);
        }
        let load = |sails: [DriveTrim; 4]| {
            if let Some(rig) = self.brig {
                let load = rig.target_load(self.motion, wind, sails);
                let force = Rotation::new(-self.motion.angle_rad) * load.force_n;
                (force.x, load.yaw_moment_n_m)
            } else {
                let (force, moment) =
                    self.dinghy_load(sails[0].angle_rad.unwrap_or(anchor[0]), sails[0].canvas);
                (force.x, moment)
            }
        };
        // Diagnostic bound on modeled drive at target trim. A moving rig can
        // exceed it while sails travel at different rates.
        let full = if self.intent.forward < 0. { -1. } else { 1. };
        let powered = if self.brig.is_some() {
            brig::angle_canvas_targets(wind, yaw, full)
        } else {
            [fore_and_aft_targets(
                wind,
                full,
                self.p.max_sail_angle_rad,
                self.p.sail_base_drag_coefficient,
            ); 4]
        };
        let budget = 0.05 * weight * load(powered).0.abs();
        // Each candidate starts with the same history. Only the chosen
        // candidate can commit a side change to the next tick.
        let prior = *memory;
        let mut best = finalize(base, memory, 0.0);
        let (drive, moment) = load(best);
        let mut best_gain = 0.;
        for fraction in [1., 0.5, 0.25, 0.125, 0.0625] {
            let mut sides = prior;
            let candidate = finalize(trial(fraction), &mut sides, weight);
            let (x, z) = load(candidate);
            let gain = (z - moment) * direction;
            if (x - drive).abs() <= budget + 1e-8 && gain > best_gain {
                best_gain = gain;
                best = candidate;
                *memory = sides;
            }
        }
        best
    }

    fn dinghy_load(&self, angle: f64, canvas: f64) -> (Vector, f64) {
        let p = self.p;
        let force = flat_plate_force(
            self.wind,
            angle,
            p.air_density_kg_m3,
            p.sail_area_m2 * canvas,
            p.sail_base_drag_coefficient,
        );
        let arm = p.mast_position_m - Vector::from_angle(angle) * (p.boom_length_m / 3.);
        (force, arm.perp_dot(force))
    }

    fn turn_endpoint(&self) -> DriveTrim {
        let p = self.p;
        let direction = self.intent.turn.signum();
        // Start at the lateral-force peak. The pressure arm can cross the
        // hull reference as the boom rotates, reversing the moment.
        let lateral = direction * (p.mast_position_m.x - p.boom_length_m / 3.).signum();
        let peak = 0.5 * libm::atan2(self.wind.y, self.wind.x) - lateral * FRAC_PI_4;
        let angle = ((peak + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2)
            .clamp(-p.max_sail_angle_rad, p.max_sail_angle_rad);
        if direction * self.dinghy_load(angle, 1.).1 > 0. {
            DriveTrim {
                angle_rad: Some(angle),
                canvas: 1.,
            }
        } else {
            DriveTrim {
                angle_rad: None,
                canvas: 0.,
            }
        }
    }

    fn choose_sides(
        &self,
        sails: &mut [DriveTrim; 4],
        settings: Settings,
        memory: &mut [f64; 4],
        weight: f64,
    ) {
        let current = self
            .brig
            .map_or([self.motion.sail_angle_rad; 4], BrigRig::angles);
        let n = if self.brig.is_some() { 4 } else { 1 };
        for (k, sail) in sails[..n].iter_mut().enumerate() {
            let turning =
                weight > 0. && self.intent.turn.abs() > self.intent.forward.abs() && k < 2;
            let target = sail.angle_rad.unwrap_or(0.);
            if sail.canvas < 1e-7 || target.abs() < 1e-8 || (!turning && self.intent.forward == 0.)
            {
                memory[k] = 0.;
                continue;
            }
            let score = |angle: f64| {
                let (force, moment, lever) = if let Some(rig) = self.brig {
                    let mut cloth = [0.; 4];
                    cloth[k] = sail.canvas;
                    let load = rig.load_at(self.motion, self.wind, [angle; 4], cloth);
                    (
                        Rotation::new(-self.motion.angle_rad) * load.force_n,
                        load.yaw_moment_n_m,
                        7.,
                    )
                } else {
                    let (force, moment) = self.dinghy_load(angle, sail.canvas);
                    (force, moment, self.p.boom_length_m / 3.)
                };
                let (useful, waste) = if turning {
                    (self.intent.turn.signum() * moment / lever, force.x.abs())
                } else {
                    (self.intent.forward.signum() * force.x, force.y.abs())
                };
                let score = if settings.side == Side::Penalized {
                    useful - 2. * waste
                } else {
                    useful
                };
                (useful, score)
            };
            let (u, a) = score(target);
            let (v, b) = score(-target);
            if u > 1e-6 && v > 1e-6 {
                let other = match settings.switching {
                    Switching::None => b > a + 1e-8,
                    Switching::Physical if current[k].abs() >= 1e-8 => {
                        current[k].signum() != target.signum()
                    }
                    Switching::Remembered if memory[k] != 0. => memory[k] != target.signum(),
                    Switching::Physical | Switching::Remembered => b > a + 1e-8,
                    Switching::Travel | Switching::MemoryCost => {
                        let from = if settings.switching == Switching::MemoryCost && memory[k] != 0.
                        {
                            target.abs() * memory[k]
                        } else {
                            current[k]
                        };
                        let extra = self.travel_time(k, -target - from)
                            - self.travel_time(k, target - from);
                        (b - a) * settings.horizon_s > u.max(v) * extra + 1e-8
                    }
                };
                if other {
                    sail.angle_rad = Some(-target);
                }
            }
            memory[k] = sail.angle_rad.unwrap().signum();
        }
    }

    fn travel_time(&self, k: usize, delta: f64) -> f64 {
        // Unloaded travel, assuming a stationary boom and maximum acceleration
        // then braking. Rig load and any existing angular speed are omitted.
        if self.brig.is_some() {
            let rate = if k < 2 {
                YARDS[k].brace_rate_rad_s
            } else {
                1.2 / FORE_AND_AFT_SAILS[k - 2].chord_m[0]
            };
            delta.abs() / rate
        } else {
            2. * (sail_hinge_moment_of_inertia_kg_m2(self.p) * delta.abs()
                / self.p.max_sail_actuator_torque_n_m)
                .sqrt()
        }
    }
}
fn passive_dinghy_angle(parameters: BoatParameters, wind: Vector, current: f64) -> f64 {
    let from = libm::atan2(-wind.y, -wind.x);
    let trailing = (from - current + PI).rem_euclid(std::f64::consts::TAU) - PI;
    let angle = if wind.length_squared() == 0.0 || trailing == -PI {
        current
    } else {
        current + trailing
    };
    angle.clamp(
        -parameters.max_sail_angle_rad,
        parameters.max_sail_angle_rad,
    )
}

fn blend(drive: DriveTrim, turn: DriveTrim, anchor: f64, weight: f64) -> DriveTrim {
    if weight == 0.0 {
        return drive;
    }
    let start = drive.angle_rad.unwrap_or(anchor);
    let end = turn.angle_rad.unwrap_or(start);
    let canvas = drive.canvas + weight * (turn.canvas - drive.canvas);
    DriveTrim {
        angle_rad: (canvas > 0.0 || drive.angle_rad.is_some())
            .then_some(start + weight * (end - start)),
        canvas,
    }
}
