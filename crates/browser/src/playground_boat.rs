use game::{
    brig::{self, BrigRig},
    controller::{Controller, Settings},
    dinghy_parameters, procedural_boat_environment, procedural_world_environment,
};
use rapier2d_f64::prelude::Vector;
use simulation::{
    BoatMotion, Environment, HullShape, MotionIntent, SharedSimulation, WorldGeometry,
};

use crate::{BoatScene, Windsock, boat_scene, player_motion_intent};

#[cfg(target_arch = "wasm32")]
mod controller_lab;

#[cfg(target_arch = "wasm32")]
pub(crate) fn configuration(id: &str) -> Result<(HullShape, Settings), &'static str> {
    use game::angle_canvas::CanvasPolicy;
    use game::controller::{Assist, Cap, Drive, Gate, Helm, Neutral, Reverse, Side, Switching};
    let legacy = match id {
        "angle-canvas" => Some(CanvasPolicy::AngleThenCanvas),
        "strict" => Some(CanvasPolicy::Strict),
        "tapered" => Some(CanvasPolicy::Tapered),
        "strict-hold-side" => Some(CanvasPolicy::StrictHoldSide),
        "strict-retained-side" => Some(CanvasPolicy::StrictRetainedSide),
        _ => None,
    };
    if let Some(policy) = legacy {
        return Ok((HullShape::Dinghy, policy.into()));
    }
    let fields = id.split('/').collect::<Vec<_>>();
    let [
        shape,
        drive,
        helm,
        cap,
        side,
        switching,
        gate,
        assist,
        horizon,
        extra @ ..,
    ] = fields.as_slice()
    else {
        return Err("Incomplete controller settings.");
    };
    macro_rules! field {
        ($name:ident, $kind:ident, $($option:ident),+) => {
            match *$name {
                $(stringify!($option) => $kind::$option,)+
                _ => return Err(concat!("Unknown ", stringify!($name), " setting.")),
            }
        };
    }
    let shape = field!(shape, HullShape, Dinghy, Brig);
    let mut settings = Settings {
        drive: field!(
            drive,
            Drive,
            Simple,
            ForceTrim,
            Feather,
            Release,
            WindRelease,
            ShedDrive,
            AngleCanvas,
            Shared
        ),
        helm: field!(helm, Helm, Direct, LoadAware, FlowRelative),
        cap: field!(cap, Cap, None, Strict, Tapered),
        side: field!(
            side,
            Side,
            Original,
            NearBacking,
            HoldBacking,
            RetainBacking,
            Directional,
            Penalized
        ),
        switching: field!(
            switching, Switching, None, Physical, Remembered, Travel, MemoryCost
        ),
        gate: field!(gate, Gate, Off, Zero, Naive, Quadrant, Always),
        assist: field!(
            assist, Assist, Blend, Transfer, Bounded, TurnTrim, Quartic, Forward, Projected, Astern
        ),
        horizon_s: horizon.parse().map_err(|_| "Invalid switching horizon.")?,
        ..Settings::default()
    };
    match extra {
        [] => {}
        [neutral, reverse] => {
            settings.neutral = field!(neutral, Neutral, Standard, Smooth);
            match *reverse {
                "Trim" => {}
                "Path" | "Peak" | "DirectSheets" => {
                    let peak = *reverse == "Peak";
                    if peak && shape != HullShape::Dinghy
                        || *reverse == "DirectSheets" && shape != HullShape::Brig
                    {
                        return Err("Invalid legacy backing mode for this rig.");
                    }
                    settings.guarded_path = true;
                    if shape == HullShape::Dinghy {
                        settings.side = Side::NearBacking;
                        settings.backing_limit = true;
                    }
                    if peak {
                        settings.reverse = Reverse::Peak;
                        settings.gather_neutral = true;
                    }
                    settings.direct_sheets = *reverse != "Path";
                }
                _ => return Err("Unknown reverse setting."),
            }
        }
        [neutral, reverse, cloth, path, limit, sheets] => {
            settings.neutral = field!(neutral, Neutral, Standard, Smooth);
            settings.reverse = field!(reverse, Reverse, Trim, Peak);
            let flag = |value: &str, off: &str, on: &str| {
                if value == off {
                    Ok(false)
                } else if value == on {
                    Ok(true)
                } else {
                    Err("Unknown controller setting.")
                }
            };
            settings.gather_neutral = flag(cloth, "Auto", "Gather")?;
            settings.guarded_path = flag(path, "Direct", "Guarded")?;
            settings.backing_limit = flag(limit, "None", "PeakTorque")?;
            settings.direct_sheets = flag(sheets, "Eased", "Direct")?;
        }
        _ => return Err("Invalid controller settings."),
    }
    settings.validate(shape)?;
    Ok((shape, settings))
}

pub(crate) const BRIG_WINDSOCK_STATION_M: f32 = 16.7;

pub struct PlaygroundBoat {
    simulation: SharedSimulation,
    pub(crate) geometry: WorldGeometry,
    pub(crate) seed: u64,
    tick: u64,
    input: [f32; 4],
    intent: MotionIntent,
    pub(crate) controller: Controller,
}

impl PlaygroundBoat {
    pub fn spawn(geometry: WorldGeometry, seed: u64, tick: u64, center: Vector) -> Option<Self> {
        Self::spawn_with_heading(geometry, seed, tick, center, 0.0)
    }

    pub fn spawn_with_heading(
        geometry: WorldGeometry,
        seed: u64,
        tick: u64,
        center: Vector,
        heading_offset_deg: f64,
    ) -> Option<Self> {
        Self::spawn_rig(
            geometry,
            seed,
            tick,
            center,
            heading_offset_deg,
            HullShape::Dinghy,
        )
    }
    pub fn spawn_rig(
        geometry: WorldGeometry,
        seed: u64,
        tick: u64,
        center: Vector,
        heading_offset_deg: f64,
        shape: HullShape,
    ) -> Option<Self> {
        let parameters = match shape {
            HullShape::Dinghy => dinghy_parameters(),
            HullShape::Brig => brig::parameters(),
        };
        let (position, wind) = (0..513).find_map(|sample| {
            let radius = if sample == 0 {
                0.0
            } else {
                100.0 * f64::from(sample).sqrt()
            };
            let angle = f64::from(sample) * 2.399_963_229_728_653;
            let position = center + Vector::new(angle.cos(), angle.sin()) * radius;
            let world = procedural_world_environment(geometry, seed, tick, position.as_vec2());
            // Approximate the troughs a new boat could meet while leaving the start.
            let trough_depth_m =
                world.environment.water_depth_m - f64::from(world.ocean.significant_wave_height_m);
            (trough_depth_m > parameters.draft_m + 0.5)
                .then_some((position, world.environment.true_wind_velocity_m_s))
        })?;
        let angle_rad = wind.y.atan2(wind.x) + heading_offset_deg.to_radians();
        let environment =
            procedural_boat_environment(geometry, seed, tick, position, angle_rad, parameters.hull);
        let motion = BoatMotion {
            position_m: position,
            // At rest in the water, which its current and waves move.
            velocity_m_s: environment.true_water_velocity_m_s,
            angle_rad,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.0,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        };
        let mut simulation = SharedSimulation::new_with_world_geometry(geometry);
        simulation.add_boat(parameters, motion);
        Some(Self {
            simulation,
            geometry,
            seed,
            tick,
            input: [0.0; 4],
            intent: MotionIntent::default(),
            controller: Controller::new(shape, Settings::default(), motion, environment).unwrap(),
        })
    }

    pub fn motion(&self) -> BoatMotion {
        self.simulation.motion(0)
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn intent(&self) -> MotionIntent {
        self.intent
    }
    pub fn environment(&self) -> Environment {
        let motion = self.motion();
        procedural_boat_environment(
            self.geometry,
            self.seed,
            self.tick,
            motion.position_m,
            motion.angle_rad,
            self.controller.parameters().hull,
        )
    }
    pub fn set_player_input(&mut self, input: [f32; 4]) {
        self.input = input;
    }
    pub fn set_settings(&mut self, settings: Settings) -> Result<(), &'static str> {
        self.controller.set_settings(settings)
    }
    pub fn brig(&self) -> Option<&BrigRig> {
        self.controller.brig()
    }
    pub fn sail_canvas(&self) -> f64 {
        self.controller.canvas()
    }
    pub fn rebase(&mut self, geometry: WorldGeometry, seed: u64, tick: u64) {
        if geometry != self.geometry {
            let motion = self.motion();
            self.simulation = SharedSimulation::new_with_world_geometry(geometry);
            self.simulation
                .add_boat(self.controller.parameters(), motion);
        }
        self.geometry = geometry;
        self.seed = seed;
        self.tick = tick;
    }
    pub fn step(&mut self) {
        self.step_in_environment(self.environment());
    }
    fn step_in_environment(&mut self, environment: Environment) {
        self.intent = player_motion_intent(
            Some(self.motion().angle_rad),
            self.input[0],
            self.input[1],
            self.input[2],
            self.input[3],
        );
        self.controller
            .step(&mut self.simulation, environment, self.intent);
        self.tick += 1;
    }
    pub fn scene(&self) -> BoatScene {
        self.scene_near_camera(self.motion().position_m)
    }
    pub fn scene_near_camera(&self, camera: Vector) -> BoatScene {
        let mut motion = self.motion();
        motion.position_m = camera
            + Vector::from(
                self.geometry
                    .minimum_image_displacement_m((motion.position_m - camera).into()),
            );
        let mut scene = boat_scene(self.controller.parameters(), motion);
        scene.sail_canvas = self.sail_canvas() as f32;
        scene.id = Some("playground-boat".into());
        scene.is_local = true;
        let sample = procedural_world_environment(
            self.geometry,
            self.seed,
            self.tick,
            motion.position_m.as_vec2(),
        );
        scene.apparent_wind_velocity_m_s =
            (sample.environment.true_wind_velocity_m_s - motion.velocity_m_s).as_vec2();
        scene.sea = Some(sample.sea);
        scene.windsock = Some(Windsock {
            anchor_m: if self.brig().is_some() {
                motion.position_m.as_vec2()
                    + rapier2d_f64::glamx::Vec2::from_angle(motion.angle_rad as f32)
                        * BRIG_WINDSOCK_STATION_M
            } else {
                scene.hull_m[0]
            },
            apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
        });
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game::{angle_canvas::CanvasPolicy, procedural_match_environment};
    use rapier2d_f64::prelude::Rotation;
    use simulation::TICKS_PER_SECOND;

    #[test]
    fn every_tick_uses_production_environment_and_current_heading_intent() {
        let geometry = WorldGeometry::default();
        let mut boat = PlaygroundBoat::spawn(geometry, 7, 3600, Vector::ZERO).unwrap();
        let input = [1.0, 0.0, 0.25, 0.4];
        boat.set_player_input(input);
        let mut reference = PlaygroundBoat::spawn(geometry, 7, 3600, Vector::ZERO).unwrap();
        reference.set_player_input(input);
        for _ in 0..6 {
            let motion = boat.motion();
            let expected = player_motion_intent(
                Some(motion.angle_rad),
                input[0],
                input[1],
                input[2],
                input[3],
            );
            let environment = procedural_match_environment(
                geometry,
                7,
                boat.tick(),
                motion.position_m,
                motion.angle_rad,
            );
            assert_eq!(boat.environment(), environment);
            boat.step();
            reference.step_in_environment(environment);
            assert_eq!(boat.intent(), expected);
            assert_eq!(boat.motion(), reference.motion());
            assert_eq!(boat.sail_canvas(), reference.sail_canvas());
            assert_eq!(boat.tick(), reference.tick());
        }
    }

    fn backing_boat() -> PlaygroundBoat {
        let geometry = WorldGeometry::default();
        let mut boat = PlaygroundBoat::spawn(geometry, 7, 3600, Vector::ZERO).unwrap();
        let motion = BoatMotion {
            position_m: Vector::ZERO,
            velocity_m_s: Vector::ZERO,
            angle_rad: 0.0,
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 30.0_f64.to_radians(),
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        };
        boat.simulation = SharedSimulation::new_with_world_geometry(geometry);
        boat.simulation.add_boat(dinghy_parameters(), motion);
        boat.set_player_input([-1.0, 0.0, 0.0, 0.0]);
        boat
    }

    fn step_with_apparent_wind(boat: &mut PlaygroundBoat, wind_from_deg: f64) {
        let motion = boat.motion();
        let wind_from = Vector::from_angle(wind_from_deg.to_radians());
        boat.step_in_environment(Environment {
            true_wind_velocity_m_s: motion.velocity_m_s
                - 15.9 * (Rotation::new(motion.angle_rad) * wind_from),
            water_depth_m: f64::INFINITY,
            ..Environment::default()
        });
    }

    #[test]
    fn strict_cap_lets_the_boom_cross_under_beam_wind_load() {
        let mut boat = backing_boat();
        boat.set_settings(CanvasPolicy::Strict.into()).unwrap();
        for _ in 0..4 * TICKS_PER_SECOND {
            step_with_apparent_wind(&mut boat, 53.0);
        }
        let boom_deg = boat.motion().sail_angle_rad.to_degrees();
        assert!(boom_deg < -10.0, "boom stopped at {boom_deg:.2}°");
        let canvas = boat.sail_canvas();
        assert!((0.0..1.0).contains(&canvas), "exposed canvas {canvas}");
        boat.rebase(WorldGeometry::new(32_000.0, 48_000.0).unwrap(), 8, 7200);
        assert_eq!(boat.sail_canvas(), canvas);
    }

    #[test]
    fn retained_side_backs_through_a_headwind_shift() {
        let mut boat = backing_boat();
        boat.set_settings(CanvasPolicy::StrictRetainedSide.into())
            .unwrap();
        for frame in 0..5 * TICKS_PER_SECOND {
            let wind_from_deg = if frame < 2 * TICKS_PER_SECOND {
                5.0
            } else {
                -5.0
            };
            step_with_apparent_wind(&mut boat, wind_from_deg);
            let boom_deg = boat.motion().sail_angle_rad.to_degrees();
            assert!(
                boom_deg > 0.0,
                "boom crossed to {boom_deg:.2}° at tick {frame}"
            );
        }
        let motion = boat.motion();
        let along_hull = motion
            .velocity_m_s
            .dot(Vector::from_angle(motion.angle_rad));
        assert!(along_hull < 0.0, "speed along hull was {along_hull:.2} m/s");
    }
}
