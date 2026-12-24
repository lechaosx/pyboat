use game::{SeaComponents, salvage};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{BoatMotion, DT_SECONDS};

use crate::{BoatScene, Windsock, boat_scene_at, player_motion_intent};

/// How far the simulation catches up after a frame that took long.
const MAXIMUM_CATCH_UP_SECONDS: f64 = 0.25;

/// A piece of cargo to draw on the water.
#[derive(Clone, Debug, PartialEq)]
pub struct Flotsam {
    pub goods: salvage::Goods,
    pub position_m: Vector,
    pub heading_rad: f32,
    pub sea: SeaComponents,
}

/// A salvage run that this page simulates by itself.
pub struct SalvageRun {
    run: salvage::Run,
    orders: salvage::Orders,
    unsimulated_seconds: f64,
}

impl SalvageRun {
    pub fn new(start: salvage::Start, luck: u64) -> Self {
        Self {
            run: salvage::Run::new(start, luck),
            orders: salvage::Orders::default(),
            unsimulated_seconds: 0.0,
        }
    }

    pub fn run(&self) -> &salvage::Run {
        &self.run
    }

    pub fn set_player_input(
        &mut self,
        keyboard_forward: f32,
        keyboard_turn: f32,
        world_x: f32,
        world_y: f32,
    ) {
        self.orders.intent = player_motion_intent(
            Some(self.motion(0).angle_rad),
            keyboard_forward,
            keyboard_turn,
            world_x,
            world_y,
        );
    }

    pub fn advance(&mut self, elapsed_seconds: f64) {
        self.unsimulated_seconds += elapsed_seconds.clamp(0.0, MAXIMUM_CATCH_UP_SECONDS);
        while self.unsimulated_seconds >= DT_SECONDS {
            self.unsimulated_seconds -= DT_SECONDS;
            self.run.step(self.orders);
        }
    }

    pub fn render_clock(&self) -> (u64, f32) {
        (
            self.run.tick(),
            (self.unsimulated_seconds / DT_SECONDS) as f32,
        )
    }

    pub fn camera_m(&self) -> Vector {
        self.motion(0).position_m.as_vec2()
    }

    pub fn rudder_angle_rad(&self) -> f64 {
        self.motion(0).rudder_angle_rad
    }

    pub fn scenes_at(&self, camera_m: Vector) -> Vec<BoatScene> {
        self.run
            .boats()
            .iter()
            .enumerate()
            .map(|(index, boat)| {
                let mut scene = boat_scene_at(
                    self.run.world(),
                    self.run.start().match_seed,
                    self.run.tick(),
                    camera_m.as_dvec2(),
                    self.run.parameters(index),
                    self.motion(index),
                );
                scene.id = Some(boat.id.to_string());
                scene.is_local = index == 0;
                if scene.is_local {
                    scene.windsock = Some(Windsock {
                        anchor_m: scene.hull_m[0],
                        apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
                    });
                }
                scene.sinkage_m =
                    simulation::sinkage_m(game::dinghy_parameters(), boat.load_kg()) as f32;
                scene.hold.clone_from(&boat.hold);
                scene
            })
            .collect()
    }

    pub fn flotsam(&self) -> Vec<Flotsam> {
        let (_, tick_fraction) = self.render_clock();
        self.run
            .cargo()
            .iter()
            .map(|cargo| Flotsam {
                goods: cargo.goods,
                position_m: self.run.cargo_position_m(cargo, tick_fraction).as_vec2(),
                heading_rad: cargo.heading_rad as f32,
                sea: cargo.sea,
            })
            .collect()
    }

    /// What the player's boat hears, for the audio thread.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn sound_scene(
        &self,
        sampler: &mut crate::sound::SoundSampler,
        now_seconds: f64,
        playback_epoch: u32,
    ) -> Vec<f32> {
        let (tick, fraction) = self.render_clock();
        let boats: Vec<_> = (1..)
            .zip((0..self.run.boats().len()).map(|index| self.motion(index)))
            .collect();
        sampler.sample(
            self.run.world(),
            self.run.start().match_seed,
            tick,
            fraction,
            now_seconds,
            playback_epoch,
            true,
            self.motion(0).position_m,
            &boats,
            &[],
            Some("salvage run"),
        )
    }

    /// A boat's motion between the simulation's ticks.
    fn motion(&self, boat: usize) -> BoatMotion {
        let mut motion = self.run.motion(boat);
        let seconds = self.unsimulated_seconds;
        motion.position_m += motion.velocity_m_s * seconds;
        motion.angle_rad += motion.angular_velocity_rad_s * seconds;
        motion.sail_angle_rad += motion.sail_angular_velocity_rad_s * seconds;
        motion.rudder_angle_rad += motion.rudder_angular_velocity_rad_s * seconds;
        motion
    }
}
