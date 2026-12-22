use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, HullShape, MotionIntent, SurfaceTargets,
    flat_plate_force, sail_hinge_moment_of_inertia_kg_m2,
};

use crate::{
    angle_canvas::{DinghyBacking, DriveTrim, LoadCurve, fore_and_aft_targets},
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
    NearBacking,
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
    Quartic,
    Forward,
    Projected,
    Astern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Neutral {
    Standard,
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reverse {
    Trim,
    Peak,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub drive: Drive,
    pub neutral: Neutral,
    pub reverse: Reverse,
    pub gather_neutral: bool,
    pub guarded_path: bool,
    pub backing_limit: bool,
    pub direct_sheets: bool,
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
        neutral: Neutral::Standard,
        reverse: Reverse::Trim,
        gather_neutral: false,
        guarded_path: false,
        backing_limit: false,
        direct_sheets: false,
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
        if matches!(
            self.assist,
            Assist::Forward | Assist::Projected | Assist::Astern
        ) {
            let research = Self {
                neutral: Neutral::Smooth,
                guarded_path: true,
                side: if brig {
                    Side::Original
                } else {
                    Side::NearBacking
                },
                backing_limit: !brig,
                gate: Gate::Always,
                assist: self.assist,
                ..Self::default()
            };
            if self != research {
                return Err("Select a Research preset for the tested settings.");
            }
        }
        match self.drive {
            Drive::Shared if !brig => return Err("Sharing canvas requires multiple sails."),
            Drive::AngleCanvas | Drive::Shared => {}
            _ if brig => return Err("The brig uses individual or shared canvas."),
            _ => {}
        }
        if brig && self.cap != Cap::None {
            return Err("Canvas caps require the dinghy boom motor.");
        }
        if brig
            && (self.reverse == Reverse::Peak
                || self.backing_limit
                || matches!(
                    self.side,
                    Side::NearBacking | Side::HoldBacking | Side::RetainBacking
                ))
        {
            return Err("This backing choice needs a dinghy boom.");
        }
        if self.direct_sheets && self.neutral != Neutral::Smooth {
            return Err("Direct backing sheets change only the smooth neutral transition.");
        }
        if self.switching != Switching::None
            && !matches!(self.side, Side::Directional | Side::Penalized)
        {
            return Err("Switching preference requires a score for both sides.");
        }
        if self.drive == Drive::Shared
            && (self.guarded_path || matches!(self.assist, Assist::Quartic | Assist::TurnTrim))
        {
            return Err("This choice needs individually controlled canvas.");
        }
        if self.side == Side::RetainBacking
            && self.drive != Drive::AngleCanvas
            && self.reverse != Reverse::Peak
        {
            return Err(
                "Remembered backing solves the angle and canvas on the chosen side. Use angle then canvas or peak backing.",
            );
        }
        if !brig
            && matches!(
                self.assist,
                Assist::Transfer | Assist::TurnTrim | Assist::Quartic
            )
        {
            return Err("This strategy needs two square yards.");
        }
        if self.gate == Gate::Zero
            && self.gather_neutral
            && (self.drive == Drive::Shared || self.assist == Assist::Transfer)
        {
            return Err("This turn strategy needs canvas at zero drive.");
        }
        if self.assist == Assist::Quartic && self.gate == Gate::Zero {
            return Err("Quartic assist acts only on forward turns.");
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
    pub rudder: f64,
    pub sheet_effort: f64,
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
        // Within the band, ease into a fixed signed order. This gives up
        // exact fractional drive to avoid switching trims at tiny inputs.
        const BAND: f64 = 0.05;
        let sheet_effort = if settings.neutral == Neutral::Smooth {
            (intent.forward.abs() / BAND).min(1.)
        } else {
            1.
        };
        let forward = if sheet_effort > 0. && sheet_effort < 1. {
            intent.forward.signum() * BAND
        } else {
            intent.forward
        };
        let backing = forward < 0.;
        let peak = backing && settings.reverse == Reverse::Peak;
        let mut sheet_only = false;
        let mut drive_motor = None;
        let yaw = motion.angular_velocity_rad_s;
        let weight = settings.gate.weight(intent);

        let mut sails = if let Some(rig) = &self.brig {
            if settings.drive == Drive::Shared {
                rig.shared_targets(wind, yaw, forward)
            } else {
                brig::angle_canvas_targets(wind, yaw, forward)
            }
        } else {
            let mut sails = [DriveTrim {
                angle_rad: None,
                canvas: 0.,
            }; 4];
            sails[0] = if settings.drive == Drive::AngleCanvas || peak {
                let mut trim = self.backing.trim(
                    p,
                    motion,
                    wind,
                    if peak { -1. } else { forward },
                    settings.side,
                );
                if peak {
                    if trim.canvas == 0. {
                        trim.angle_rad = None;
                    }
                    trim.canvas *= -forward;
                }
                trim
            } else {
                self.backing = DinghyBacking::default();
                let target = settings.drive.angle(
                    BoatParameters {
                        sail_area_m2: p.sail_area_m2 * self.canvas,
                        ..p
                    },
                    motion,
                    env,
                    MotionIntent { forward, ..intent },
                );
                sheet_only = target.sheet_only;
                drive_motor = target.motor;
                DriveTrim {
                    angle_rad: target.trim,
                    canvas: 1.,
                }
            };
            sails
        };
        let rig = TrimContext {
            water: motion.velocity_m_s - env.true_water_velocity_m_s,
            p,
            brig: self.brig.as_ref(),
            exposed: self.canvas,
            sheet_effort,
            motion,
            wind,
            intent,
        };
        let original = sails[0];
        let guarded = backing && settings.guarded_path;
        let scored = matches!(settings.side, Side::Directional | Side::Penalized);
        // A guarded crossing must be measured on the selected drive side.
        if guarded && scored {
            rig.choose_sides(&mut sails, settings, &mut self.sides, 0.);
        }
        if let Some(brig) = &self.brig {
            if settings.assist == Assist::Quartic && weight > 0. && forward > 0. {
                brig.quartic_assist(
                    &mut sails,
                    motion,
                    wind,
                    MotionIntent {
                        forward,
                        turn: weight.copysign(intent.turn),
                    },
                );
            }
            if sheet_effort < 1. || guarded {
                brig.ease_trim(&mut sails, wind, yaw, None, backing, sheet_effort, settings);
            }
        } else if wind.length_squared() > 0. && (sheet_effort < 1. || backing) {
            let sail = &mut sails[0];
            let curve = LoadCurve::new(
                wind,
                p.max_sail_angle_rad,
                false,
                p.sail_base_drag_coefficient,
            );
            if backing
                && settings.side == Side::HoldBacking
                && !peak
                && settings.drive != Drive::AngleCanvas
            {
                sail.hold_backing(p, motion, wind);
            }
            if backing && settings.side == Side::NearBacking {
                curve.near_backing(sail, motion.sail_angle_rad, self.canvas, -forward, peak);
            }
            if backing {
                rig.guard_boom(&curve, sail, settings);
            }
            if sheet_effort < 1. {
                curve.ease(
                    sail,
                    motion.sail_angle_rad,
                    sheet_effort,
                    settings.gather_neutral,
                    backing && settings.direct_sheets,
                );
            }
        }
        if settings.gather_neutral && forward == 0. {
            for sail in &mut sails {
                sail.canvas = 0.;
            }
        }
        let (sails, sheet_effort) = rig.resolve(sails, settings, &mut self.sides, weight);
        let changed = peak || sails[0].angle_rad != original.angle_rad;
        if changed {
            drive_motor = sails[0].angle_rad;
            sheet_only = false;
        }
        let motor = if self.brig.is_some() {
            None
        } else if settings.drive == Drive::ForceTrim && changed {
            let mast_wind = wind - p.mast_position_m.perp() * yaw;
            sails[0].dinghy_actuator_angle(p, mast_wind, self.canvas)
        } else if settings.drive == Drive::AngleCanvas {
            sails[0].dinghy_actuator_angle(p, wind, self.canvas)
        } else {
            drive_motor
        };
        Orders {
            sheet_effort,
            sails,
            motor,
            sheet_only,
            rudder: settings.helm.target(p, motion, env, intent.turn),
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
                    rig.step_trim(motion, wind, orders.sails, orders.sheet_effort)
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
            orders.sheet_effort,
            orders.rudder,
            p.sail_area_m2 * self.canvas,
            load,
        );
        orders
    }
}

struct TrimContext<'a> {
    water: Vector,
    p: BoatParameters,
    brig: Option<&'a BrigRig>,
    exposed: f64,
    sheet_effort: f64,
    motion: BoatMotion,
    wind: Vector,
    intent: MotionIntent,
}

impl TrimContext<'_> {
    fn guard_boom(&self, curve: &LoadCurve, sail: &mut DriveTrim, settings: Settings) {
        if settings.guarded_path {
            curve.gather_on_path(sail, self.motion.sail_angle_rad, self.exposed);
        }
        if settings.backing_limit {
            // Uniform wind at peak torque ignores boom motion and yaw.
            // Conservative near feather, but avoids blowing back through drive.
            let limit = self.p.max_sail_actuator_torque_n_m
                / crate::sailor_trial::uniform_sail_peak_moment(self.p, self.wind);
            sail.canvas = sail.canvas.min(limit);
        }
    }

    fn guard_assist(
        &self,
        sails: &mut [DriveTrim; 4],
        base: [DriveTrim; 4],
        settings: Settings,
    ) -> bool {
        if self.intent.forward >= 0. || !(settings.guarded_path || settings.backing_limit) {
            return false;
        }
        let assisted = *sails;
        if let Some(brig) = self.brig {
            brig.ease_trim(
                sails,
                self.wind,
                self.motion.angular_velocity_rad_s,
                None,
                true,
                1.,
                settings,
            );
        } else if self.wind.length_squared() > 0. {
            let curve = LoadCurve::new(
                self.wind,
                self.p.max_sail_angle_rad,
                false,
                self.p.sail_base_drag_coefficient,
            );
            self.guard_boom(&curve, &mut sails[0], settings);
        }
        let blocked =
            self.brig.is_none() && assisted[0].angle_rad.is_some() && sails[0].angle_rad.is_none();
        // Keep the guard from cancelling a turn at the first trace of reverse.
        for (i, sail) in sails.iter_mut().enumerate() {
            let before = assisted[i];
            if before == base[i] {
                *sail = before;
            } else if self.sheet_effort < 1. {
                // The base already includes its eased guard. Limit only the extra cloth.
                let extra = (before.canvas - base[i].canvas.max(sail.canvas)).max(0.);
                sail.canvas = before.canvas - self.sheet_effort * extra;
                sail.angle_rad = before.angle_rad;
            }
        }
        blocked
    }

    fn resolve(
        &self,
        base: [DriveTrim; 4],
        settings: Settings,
        memory: &mut [f64; 4],
        weight: f64,
    ) -> ([DriveTrim; 4], f64) {
        let finalize = |mut sails: [DriveTrim; 4], memory: &mut [f64; 4], contribution: f64| {
            if matches!(settings.side, Side::Directional | Side::Penalized)
                && (!(settings.guarded_path && self.intent.forward < 0.)
                    || contribution > 0. && weight > self.intent.forward.abs())
            {
                self.choose_sides(&mut sails, settings, memory, contribution);
            }
            let mut effort = self.sheet_effort;
            if self.brig.is_none() {
                if settings.guarded_path
                    && self.intent.forward < 0.
                    && base[0].angle_rad.is_none()
                    && contribution > 0.
                {
                    effort = contribution;
                } else {
                    effort += (1. - effort) * contribution;
                }
            }
            if contribution > 0. && sails != base && self.guard_assist(&mut sails, base, settings) {
                // Fade the motor out before the guard releases the boom.
                effort *= 1. - self.sheet_effort;
            }
            sails[0].cap(self.p, self.motion, self.wind, settings.cap);
            (sails, effort)
        };
        if weight == 0.0 {
            return finalize(base, memory, 0.0);
        }
        let strategy = settings.assist;
        let yaw = self.motion.angular_velocity_rad_s;
        let direction = self.intent.turn.signum();
        let wind = self.wind;
        if matches!(
            strategy,
            Assist::Forward | Assist::Projected | Assist::Astern
        ) {
            let (base, effort) = finalize(base, memory, 0.);
            let astern = strategy == Assist::Astern && self.intent.forward < 0.;
            let direction = if astern { -direction } else { direction };
            let g = if astern {
                // Compromise: hull surge stands in for local flow over the rudder.
                // The 1 m/s fade suppresses low-speed noise but misses flow due to yaw.
                let v = -self.water.dot(Vector::from_angle(self.motion.angle_rad));
                self.intent.forward * weight * v.max(0.) / (1. + self.water.length_squared()).sqrt()
            } else if self.intent.forward < 0. && strategy == Assist::Projected {
                // Compromise: turn dominance stands in for willingness to trade backing for yaw.
                // Full keyboard diagonals never engage it.
                let u = (-self.intent.forward / weight).min(1.).powi(3);
                -weight * self.sheet_effort * ((1. - u).powi(2) * (1. + 2. * u))
            } else {
                self.intent.forward.max(0.) * weight
            };
            if g == 0. {
                return (base, effort);
            }
            let mut out = base;
            if let Some(b) = self.brig {
                b.assist_turn(&mut out, wind, yaw, direction, g, astern);
            } else {
                let p = self.p;
                let scale = 0.5
                    * p.air_density_kg_m3
                    * p.sail_area_m2
                    * wind.length_squared()
                    * (p.mast_position_m.x.abs() + p.boom_length_m / 3.);
                let angle = self.motion.sail_angle_rad;
                let (f, m) = self.dinghy_load(angle, 1.);
                let desired = out[0].angle_rad.unwrap_or(angle);
                crate::allocate(
                    std::array::from_mut(&mut out[0]),
                    [(
                        angle,
                        direction * m,
                        scale,
                        f.x,
                        direction * f.y,
                        -p.max_sail_angle_rad,
                        0.5 * p.air_density_kg_m3 * p.sail_area_m2 * wind.length_squared(),
                        p.mast_position_m.x - p.boom_length_m / 3.,
                        if g < 0. {
                            direction * self.dinghy_load(desired, 1.).1
                        } else {
                            0.
                        },
                        p.max_sail_actuator_torque_n_m / (p.boom_length_m / 3.),
                    )],
                    direction,
                    g,
                    wind.x,
                    wind.y,
                    wind.length(),
                    [self.exposed],
                    astern,
                );
            }

            if g < 0. {
                if let Some(brig) = self.brig {
                    brig.ease_trim(&mut out, wind, yaw, Some(base), true, 1., settings);
                } else if wind.length_squared() > 0. {
                    LoadCurve::new(
                        wind,
                        self.p.max_sail_angle_rad,
                        false,
                        self.p.sail_base_drag_coefficient,
                    )
                    .project(&mut out[0], base[0]);
                }
            }
            return (out, effort);
        }
        if strategy == Assist::Quartic {
            return finalize(
                base,
                memory,
                if self.intent.forward > 0. { weight } else { 0. },
            );
        }
        if strategy == Assist::Transfer {
            let (mut sails, effort) = finalize(base, memory, 0.);
            let unassisted = sails;
            brig::assist_with_yards(&mut sails, wind, yaw, direction * weight);
            if sails != unassisted {
                let transfer = sails;
                self.guard_assist(&mut sails, unassisted, settings);
                if sails != transfer {
                    return (unassisted, effort);
                }
            }
            return (sails, effort);
        }
        let mut end = base;
        let mut anchor = [self.motion.sail_angle_rad; 4];
        if let Some(rig) = self.brig {
            anchor = rig.angles();
            let neutral = if strategy == Assist::TurnTrim {
                base
            } else {
                brig::angle_canvas_targets(wind, yaw, 0.)
            };
            for (k, yard) in YARDS.iter().enumerate() {
                let local = wind - Vector::new(0., yard.station_m * yaw);
                if strategy == Assist::TurnTrim || local.length_squared() > 0.0 {
                    let turn = if strategy == Assist::TurnTrim {
                        direction * weight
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
                return finalize(base, memory, 0.);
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
                let mut start = base[k];
                if self.brig.is_none() && self.sheet_effort < 1. {
                    // A released boom has no drive target. Anchor the turn at its
                    // actual position as the sheet loses authority on either tack.
                    let now = self.motion.sail_angle_rad;
                    let drive = self.sheet_effort
                        / (self.sheet_effort + (1. - self.sheet_effort) * weight * fraction);
                    start.angle_rad = Some(now + drive * (start.angle_rad.unwrap_or(now) - now));
                }
                result[k] = blend(start, end[k], anchor[k], weight * fraction);
                if settings.drive == Drive::Shared {
                    result[k].canvas = base[k].canvas;
                }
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
        let (drive, moment) = load(best.0);
        let mut best_gain = 0.;
        for fraction in [1., 0.5, 0.25, 0.125, 0.0625] {
            let mut sides = prior;
            let candidate = finalize(trial(fraction), &mut sides, weight * fraction);
            let (x, z) = load(candidate.0);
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
