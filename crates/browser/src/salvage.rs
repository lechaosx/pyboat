use game::{SeaComponents, salvage};
use rapier2d_f64::glamx::Vec2 as Vector;
use simulation::{BoatMotion, DT_SECONDS};

use crate::{BoatScene, Windsock, boat_scene_at, player_motion_intent};

/// How far the simulation catches up after a frame that took long.
const MAXIMUM_CATCH_UP_SECONDS: f64 = 0.25;

/// How high a piece flies that is thrown overboard.
const THROW_HEIGHT_M: f32 = 0.7;

const STROKES_PER_SECOND: f64 = 0.6;

/// A piece of cargo to draw on the water.
#[derive(Clone, Debug, PartialEq)]
pub struct Flotsam {
    pub goods: salvage::Goods,
    pub position_m: Vector,
    pub heading_rad: f32,
    pub sea: SeaComponents,
    pub roll_rad: f32,
    /// The share of its height under water.
    pub immersion: f32,
    /// How deep it has sunk.
    pub sunk_m: f32,
    /// How high it flies over the water.
    pub aloft_m: f32,
}

/// A salvage run that this page simulates by itself.
pub struct SalvageRun {
    run: salvage::Run,
    orders: salvage::Orders,
    unsimulated_seconds: f64,
    /// The latest rams, for the sound.
    impacts: Vec<protocol::HullImpact>,
    next_impact_id: u64,
}

impl SalvageRun {
    /// Lets the player join a run that has been run ahead.
    pub fn new(mut run: salvage::Run, luck: u64) -> Self {
        run.join(luck);
        Self {
            run,
            orders: salvage::Orders::default(),
            unsimulated_seconds: 0.0,
            impacts: Vec::new(),
            next_impact_id: 1,
        }
    }

    pub fn run(&self) -> &salvage::Run {
        &self.run
    }

    pub fn finish(&mut self) {
        self.run.finish();
    }

    /// The player's boat.
    pub fn player(&self) -> usize {
        self.run.player().unwrap_or_default()
    }

    pub fn set_player_input(
        &mut self,
        keyboard_forward: f32,
        keyboard_turn: f32,
        world_x: f32,
        world_y: f32,
    ) {
        self.orders.intent = player_motion_intent(
            Some(self.motion(self.player()).angle_rad),
            keyboard_forward,
            keyboard_turn,
            world_x,
            world_y,
        );
    }

    pub fn set_actions(&mut self, oars: bool, throw: bool) {
        self.orders.oars = oars;
        self.orders.throw = throw;
    }

    pub fn advance(&mut self, elapsed_seconds: f64) {
        self.unsimulated_seconds += elapsed_seconds.clamp(0.0, MAXIMUM_CATCH_UP_SECONDS);
        while self.unsimulated_seconds >= DT_SECONDS {
            self.unsimulated_seconds -= DT_SECONDS;
            self.run.step(self.orders);
            let tick = self.run.tick();
            // The sound looks less often than the simulation steps.
            self.impacts
                .retain(|impact| tick.saturating_sub(impact.tick) <= 30);
            for ram in self.run.rams() {
                self.impacts.push(protocol::HullImpact {
                    id: self.next_impact_id,
                    tick,
                    position_m: ram.position_m.into(),
                    impulse_n_s: ram.impulse_n_s as f32,
                });
                self.next_impact_id += 1;
            }
        }
    }

    pub fn render_clock(&self) -> (u64, f32) {
        (
            self.run.tick(),
            (self.unsimulated_seconds / DT_SECONDS) as f32,
        )
    }

    pub fn camera_m(&self) -> Vector {
        self.motion(self.player()).position_m.as_vec2()
    }

    pub fn rudder_angle_rad(&self) -> f64 {
        self.motion(self.player()).rudder_angle_rad
    }

    pub fn scenes_at(&self, camera_m: Vector) -> Vec<BoatScene> {
        let (_, tick_fraction) = self.render_clock();
        self.run
            .boats()
            .iter()
            .enumerate()
            .map(|(index, boat)| {
                let mut scene = boat_scene_at(
                    self.run.world(),
                    salvage::MATCH_SEED,
                    self.run.tick(),
                    camera_m.as_dvec2(),
                    self.run.parameters(index),
                    self.motion(index),
                );
                scene.id = Some(boat.id.to_string());
                scene.is_local = index == self.player();
                if scene.is_local {
                    scene.windsock = Some(Windsock {
                        anchor_m: scene.hull_m[0],
                        apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
                    });
                }
                scene.sinkage_m =
                    simulation::sinkage_m(game::dinghy_parameters(), boat.load_kg()) as f32;
                scene.heel = boat.heel as f32;
                scene.flooded = (boat.water_kg / salvage::BUOYANCY_KG).min(1.0) as f32;
                scene.trader = boat.crew == salvage::Crew::Trader;
                if boat.rowing && !boat.pushing {
                    let seconds = self.run.tick() as f64 * DT_SECONDS + self.unsimulated_seconds;
                    scene.stroke = Some((seconds * STROKES_PER_SECOND).fract() as f32);
                }
                scene.hold = boat.hold.iter().map(|piece| piece.goods).collect();
                scene.slid_m = boat.slid_m.as_vec2();
                scene.lift = boat.lift.map(|lift| {
                    let ticks = (self.run.tick() - lift.since) as f32;
                    (
                        lift.cargo.goods,
                        lift.from_m.as_vec2(),
                        ticks / salvage::LIFT_TICKS as f32,
                    )
                });
                scene.hooked_m = self
                    .run
                    .hooked(index)
                    .map(|cargo| self.run.cargo_position_m(cargo, tick_fraction).as_vec2());
                if let Some(seconds) = boat.sunk_for(self.run.tick()) {
                    scene.wreck = true;
                    scene.foundering_seconds = seconds as f32;
                }
                scene
            })
            .collect()
    }

    pub fn flotsam(&self) -> Vec<Flotsam> {
        let (_, tick_fraction) = self.render_clock();
        self.run
            .cargo()
            .iter()
            .map(|cargo| {
                let flight_ticks = cargo.lands_at.saturating_sub(self.run.tick()) as f32;
                let flight = flight_ticks / salvage::THROW_TICKS as f32;
                let position_m = self.run.cargo_position_m(cargo, tick_fraction);
                Flotsam {
                    goods: cargo.goods,
                    position_m: (position_m - f64::from(flight) * cargo.thrown_m).as_vec2(),
                    heading_rad: cargo.heading_rad as f32,
                    sea: cargo.sea,
                    roll_rad: cargo.roll_rad as f32,
                    immersion: cargo.immersion() as f32,
                    sunk_m: cargo.sunk_m as f32,
                    aloft_m: 4.0 * THROW_HEIGHT_M * flight * (1.0 - flight) + 0.4 * flight,
                }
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
        let listener_m = self.motion(self.player()).position_m;
        let mut boats: Vec<_> = self
            .run
            .boats()
            .iter()
            .enumerate()
            .filter(|(_, boat)| boat.sunk_for(tick).is_none() && boat.crew != salvage::Crew::Trader)
            // An id of 0 would mean no boat.
            .map(|(index, boat)| (boat.id as u32 + 1, self.motion(index)))
            .collect();
        // The first few are heard, the player's own among them.
        boats.sort_by(|(_, first), (_, second)| {
            let [first_m, second_m] = [first, second]
                .map(|motion| self.run.offset_m(listener_m, motion.position_m).length());
            first_m.total_cmp(&second_m)
        });
        sampler.sample(
            self.run.world(),
            salvage::MATCH_SEED,
            tick,
            fraction,
            now_seconds,
            playback_epoch,
            true,
            listener_m,
            &boats,
            &self.impacts,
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
