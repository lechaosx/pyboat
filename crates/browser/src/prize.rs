use game::{SeaComponents, prize};
use rapier2d_f64::{glamx::Vec2 as Vector, prelude::Vector as PhysicsVector};
use simulation::{BoatMotion, DT_SECONDS, MotionIntent};

use crate::{BoatScene, Windsock, boat_scene_at, player_motion_intent};

/// How far the simulation catches up after a frame that took long.
const MAXIMUM_CATCH_UP_SECONDS: f64 = 0.25;

/// How many of a run's first frames simulate one step at most. They build what the run
/// needs, and catching up on that time made the next frame long as well.
const FIRST_FRAMES: u32 = 3;

/// How high a piece flies that is thrown overboard.
const THROW_HEIGHT_M: f32 = 0.7;

const STROKES_PER_SECOND: f64 = 0.6;

/// A piece of cargo to draw on the water.
#[derive(Clone, Debug, PartialEq)]
pub struct Flotsam {
    pub goods: prize::Goods,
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

/// A Prize Run that this page simulates by itself.
pub struct PrizeRun {
    run: prize::Run,
    intent: MotionIntent,
    unsimulated_seconds: f64,
    first_frames: u32,
    /// The latest rams, for the sound.
    impacts: Vec<protocol::HullImpact>,
    next_impact_id: u64,
}

impl PrizeRun {
    pub fn new(start: prize::Start) -> Self {
        Self {
            run: prize::Run::new(start, prize::CAPTAINS),
            intent: MotionIntent::default(),
            unsimulated_seconds: 0.0,
            first_frames: FIRST_FRAMES,
            impacts: Vec::new(),
            next_impact_id: 1,
        }
    }

    pub fn run(&self) -> &prize::Run {
        &self.run
    }

    pub fn go_home(&mut self) {
        self.run.go_home();
    }

    /// How many kilos of cargo are aboard, or were when the run ended; the shares of a
    /// sound boat's hold that cargo takes, that blows have taken, and that water fills
    /// of these; and, as 1 or 0, whether nothing more fits, the boat sits on the
    /// ground, is too heavy to push off and has gone down, and the crew rows.
    pub fn state(&self) -> Vec<f64> {
        let flag = |set: bool| f64::from(u8::from(set));
        let boat = self.run.player().map(|player| &self.run.boats()[player]);
        let end = self.run.end();
        let cargo_kg = end.map_or(boat.map_or(0.0, prize::Boat::cargo_kg), |end| end.cargo_kg);
        vec![
            cargo_kg,
            cargo_kg / prize::HOLD_KG,
            boat.map_or(0.0, |boat| boat.lost_kg / prize::HOLD_KG),
            boat.map_or(0.0, |boat| boat.water_kg / prize::HOLD_KG),
            flag(boat.is_some_and(prize::Boat::full)),
            flag(self.run.aground()),
            flag(self.run.too_heavy()),
            flag(end.is_some_and(|end| end.sunk)),
            flag(boat.is_some_and(|boat| boat.rowing)),
        ]
    }

    pub fn set_player_input(
        &mut self,
        keyboard_forward: f32,
        keyboard_turn: f32,
        world_x: f32,
        world_y: f32,
    ) {
        let angle_rad = self
            .run
            .player()
            .map(|player| self.motion(player).angle_rad);
        self.intent =
            player_motion_intent(angle_rad, keyboard_forward, keyboard_turn, world_x, world_y);
    }

    pub fn advance(&mut self, elapsed_seconds: f64) {
        let most_seconds = if self.first_frames > 0 {
            self.first_frames -= 1;
            DT_SECONDS
        } else {
            MAXIMUM_CATCH_UP_SECONDS
        };
        self.unsimulated_seconds += elapsed_seconds.clamp(0.0, most_seconds);
        while self.unsimulated_seconds >= DT_SECONDS {
            self.unsimulated_seconds -= DT_SECONDS;
            self.run.step(self.intent);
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

    /// Above the player's boat, and over the place where the run ended after that.
    pub fn camera_m(&self) -> Vector {
        self.listener_m().as_vec2()
    }

    fn listener_m(&self) -> PhysicsVector {
        match self.run.player() {
            Some(player) if self.run.end().is_none() => self.motion(player).position_m,
            _ => self.run.middle_m(),
        }
    }

    pub fn rudder_angle_rad(&self) -> f64 {
        self.run
            .player()
            .map_or(0.0, |player| self.motion(player).rudder_angle_rad)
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
                    prize::MATCH_SEED,
                    self.run.tick(),
                    camera_m.as_dvec2(),
                    self.run.parameters(index),
                    self.motion(index),
                );
                scene.id = Some(boat.id.to_string());
                scene.is_local = boat.crew == prize::Crew::Player;
                if scene.is_local {
                    scene.windsock = Some(Windsock {
                        anchor_m: scene.hull_m[0],
                        apparent_wind_velocity_m_s: scene.apparent_wind_velocity_m_s,
                    });
                }
                scene.sinkage_m =
                    simulation::sinkage_m(game::dinghy_parameters(), boat.load_kg()) as f32;
                scene.heel = heel(boat, self.motion(index));
                scene.flooded = (boat.water_kg / prize::HOLD_KG) as f32;
                scene.hole = (boat.lost_kg > 0.0).then(|| {
                    let lost = (boat.lost_kg / prize::HOLD_KG).min(1.0);
                    (boat.struck_m.as_vec2(), lost as f32)
                });
                if boat.rowing {
                    let seconds = self.run.tick() as f64 * DT_SECONDS + self.unsimulated_seconds;
                    scene.stroke = Some((seconds * STROKES_PER_SECOND).fract() as f32);
                }
                scene.hold = boat.hold.clone();
                scene.lift = boat.lift.map(|lift| {
                    let ticks = (self.run.tick() - lift.since) as f32;
                    (
                        lift.cargo.goods,
                        lift.from_m.as_vec2(),
                        ticks / prize::LIFT_TICKS as f32,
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
                let flight = flight_ticks / prize::THROW_TICKS as f32;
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
        let listener_m = self.listener_m();
        let mut boats: Vec<_> = self
            .run
            .boats()
            .iter()
            .enumerate()
            .filter(|(_, boat)| boat.sunk_for(tick).is_none())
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
            prize::MATCH_SEED,
            tick,
            fraction,
            now_seconds,
            playback_epoch,
            true,
            listener_m,
            &boats,
            &self.impacts,
            Some("Prize Run"),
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

/// The tangent of the angle by which the wind in its sail leans a boat, to port. Only
/// drawn. Compromise: it follows the sail's force at once, and cargo and water don't
/// change it.
fn heel(boat: &prize::Boat, motion: BoatMotion) -> f32 {
    /// About as far as a crew lets a dinghy lean, and the force of a wind of 12 m/s
    /// across the boat.
    const FURTHEST: f64 = 0.45;
    const STRONG_N: f64 = 1_000.0;
    let port = PhysicsVector::from_angle(motion.angle_rad).perp();
    (FURTHEST * (boat.sail_n.dot(port) / STRONG_N).tanh()) as f32
}
