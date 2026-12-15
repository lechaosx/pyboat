use game::{
    angle_canvas::{CanvasPolicy, DinghyCanvas},
    dinghy_parameters, procedural_match_environment, procedural_world_environment,
};
use rapier2d_f64::prelude::Vector;
use simulation::{
    BoatMotion, DT_SECONDS, Environment, MotionIntent, SharedSimulation, WorldGeometry,
};

use crate::{BoatScene, Windsock, boat_scene, player_motion_intent};

#[cfg(target_arch = "wasm32")]
mod controller_lab;

#[cfg(target_arch = "wasm32")]
pub(crate) fn canvas_policy(id: &str) -> Option<CanvasPolicy> {
    match id {
        "angle-canvas" => Some(CanvasPolicy::AngleThenCanvas),
        "strict" => Some(CanvasPolicy::Strict),
        "tapered" => Some(CanvasPolicy::Tapered),
        "strict-hold-side" => Some(CanvasPolicy::StrictHoldSide),
        "strict-retained-side" => Some(CanvasPolicy::StrictRetainedSide),
        _ => None,
    }
}

pub struct PlaygroundBoat {
    simulation: SharedSimulation,
    pub(crate) geometry: WorldGeometry,
    pub(crate) seed: u64,
    tick: u64,
    input: [f32; 4],
    intent: MotionIntent,
    dinghy_canvas: DinghyCanvas,
    sail_canvas: f64,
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
        let parameters = dinghy_parameters();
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
        let motion = BoatMotion {
            position_m: position,
            // At rest in the water, which its current and waves move.
            velocity_m_s: procedural_match_environment(geometry, seed, tick, position, angle_rad)
                .true_water_velocity_m_s,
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
            dinghy_canvas: DinghyCanvas::default(),
            sail_canvas: 1.0,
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
        procedural_match_environment(
            self.geometry,
            self.seed,
            self.tick,
            motion.position_m,
            motion.angle_rad,
        )
    }
    pub fn set_player_input(&mut self, input: [f32; 4]) {
        self.input = input;
    }
    pub fn set_canvas_policy(&mut self, policy: CanvasPolicy) {
        self.dinghy_canvas.set_policy(policy);
    }
    pub fn sail_canvas(&self) -> f64 {
        self.sail_canvas
    }
    pub fn rebase(&mut self, geometry: WorldGeometry, seed: u64, tick: u64) {
        if geometry != self.geometry {
            let motion = self.motion();
            self.simulation = SharedSimulation::new_with_world_geometry(geometry);
            self.simulation.add_boat(dinghy_parameters(), motion);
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
        let parameters = dinghy_parameters();
        let (sail_angle, canvas_target) = self.dinghy_canvas.targets(
            parameters,
            self.motion(),
            environment,
            self.intent.forward,
            self.sail_canvas,
        );
        // The prototype shortens the luff at one metre per second.
        let travel = DT_SECONDS / (2.0 * parameters.sail_area_m2 / parameters.boom_length_m);
        self.sail_canvas =
            canvas_target.clamp(self.sail_canvas - travel, self.sail_canvas + travel);
        self.simulation.advance_playground_boat(
            environment,
            sail_angle,
            -self.intent.turn * parameters.max_rudder_angle_rad,
            parameters.sail_area_m2 * self.sail_canvas,
        );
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
        let mut scene = boat_scene(dinghy_parameters(), motion);
        scene.sail_canvas = self.sail_canvas as f32;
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
            anchor_m: scene.hull_m[0],
            apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
        });
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        boat.set_canvas_policy(CanvasPolicy::Strict);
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
        boat.set_canvas_policy(CanvasPolicy::StrictRetainedSide);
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
