//! A salvage run: five minutes of picking up cargo adrift under sail. Cargo is
//! weight: its kilos are its worth, its burden and its share of what keeps the
//! boat afloat.

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, Environment, MotionIntent, SharedSimulation, TICKS_PER_SECOND,
    WorldGeometry,
};

use crate::{
    SeaComponents, dinghy_parameters, procedural_boat_environment, procedural_water_depth_m,
    procedural_world_environment, sailor_targets, sea_orbital_displacement_m, surface_drift_m_s,
};

pub const RUN_SECONDS: u64 = 300;
/// What a boat can hold in cargo and water before it goes down. Compromise: a
/// dinghy's sides hold over a ton out of flat water, but one laden to a third
/// of that dips its rail in the first wave.
pub const BUOYANCY_KG: f64 = 400.0;
/// How far a boat hook reaches from the gunwale.
const HOOK_REACH_M: f64 = 2.0;
/// The time it takes to haul one piece aboard.
const HAUL_TICKS: u64 = TICKS_PER_SECOND;
/// How far around its middle the ground's cargo drifts.
const GROUND_RADIUS_M: f64 = 110.0;
const PIECES_ADRIFT: usize = 24;
/// Pieces appear out of every boat's sight.
const UNSEEN_M: f64 = 45.0;
/// How often a piece of cargo looks up the wind and water it drifts in.
const DRIFT_TICKS: u64 = TICKS_PER_SECOND / 2;

/// Where and when a run takes place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub match_seed: u64,
    pub tick: u64,
    pub middle_m: [f64; 2],
}

/// Found by the `salvage` example's search.
pub const START: Start = Start {
    match_seed: 3,
    tick: 513_648_000,
    middle_m: [-2_059.0, -1_727.0],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goods {
    Barrel,
    Crate,
}

impl Goods {
    pub fn mass_kg(self) -> f64 {
        match self {
            Self::Barrel => 40.0,
            Self::Crate => 60.0,
        }
    }

    /// Length, width and height; a barrel floats on its side.
    pub fn size_m(self) -> [f64; 3] {
        match self {
            Self::Barrel => [0.8, 0.5, 0.5],
            Self::Crate => [0.65, 0.65, 0.45],
        }
    }

    /// The share of its height under water. Compromise: a barrel's as if it
    /// were a box of the same volume.
    pub fn immersion(self) -> f64 {
        let [length_m, width_m, height_m] = self.size_m();
        let filled = match self {
            Self::Barrel => std::f64::consts::FRAC_PI_4,
            Self::Crate => 1.0,
        };
        self.mass_kg()
            / (dinghy_parameters().water_density_kg_m3 * filled * length_m * width_m * height_m)
    }

    /// The share of the wind at which the drag of the wind on what stands out
    /// of the water balances the water's drag on the rest.
    fn windage(self) -> f64 {
        let parameters = dinghy_parameters();
        let immersion = self.immersion();
        libm::sqrt(
            parameters.air_density_kg_m3 * (1.0 - immersion)
                / (parameters.water_density_kg_m3 * immersion),
        )
    }
}

/// A piece of cargo adrift. It keeps to its place in the mean drift, and the
/// waves sway it about there as they do the drawn water.
#[derive(Clone, Copy, Debug)]
pub struct Cargo {
    pub id: u64,
    pub goods: Goods,
    pub heading_rad: f64,
    pub sea: SeaComponents,
    place_m: Vector,
    drift_m_s: Vector,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orders {
    pub intent: MotionIntent,
}

#[derive(Clone, Debug)]
pub struct Boat {
    pub id: u64,
    pub hold: Vec<Goods>,
    hauling_until: u64,
}

impl Boat {
    pub fn cargo_kg(&self) -> f64 {
        self.hold.iter().map(|goods| goods.mass_kg()).sum()
    }

    pub fn load_kg(&self) -> f64 {
        self.cargo_kg()
    }

    /// Whether the crew hauls nothing more, because a crate would sink the boat.
    pub fn full(&self) -> bool {
        self.load_kg() + Goods::Crate.mass_kg() >= BUOYANCY_KG
    }
}

/// A run under way. Its first boat is the player's.
pub struct Run {
    world: WorldGeometry,
    start: Start,
    tick: u64,
    simulation: SharedSimulation,
    /// In the simulation's order.
    boats: Vec<Boat>,
    cargo: Vec<Cargo>,
    next_id: u64,
    random: u64,
}

impl Run {
    /// `luck` decides what cargo drifts where.
    pub fn new(start: Start, luck: u64) -> Self {
        let world = WorldGeometry::default();
        let mut run = Self {
            world,
            start,
            tick: start.tick,
            simulation: SharedSimulation::new_with_world_geometry(world),
            boats: Vec::new(),
            cargo: Vec::new(),
            next_id: 0,
            random: luck,
        };
        let middle_m = Vector::from(start.middle_m);
        let downwind = run.downwind();
        let player_m = middle_m - 70.0 * downwind;
        run.launch(player_m, downwind);
        // The first pieces lie on the easiest course, the nearest in sight
        // from the start.
        for (ahead_m, aside_m) in [(16.0, 1.0), (31.0, -3.0), (47.0, 4.0)] {
            run.put_adrift(
                Goods::Barrel,
                player_m + ahead_m * downwind + aside_m * downwind.perp(),
            );
        }
        while run.cargo.len() < PIECES_ADRIFT {
            run.add_cargo();
        }
        run
    }

    pub fn world(&self) -> WorldGeometry {
        self.world
    }

    pub fn start(&self) -> Start {
        self.start
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn boats(&self) -> &[Boat] {
        &self.boats
    }

    pub fn motion(&self, boat: usize) -> BoatMotion {
        self.simulation.motion(boat)
    }

    pub fn parameters(&self, boat: usize) -> BoatParameters {
        self.simulation.parameters(boat)
    }

    pub fn cargo(&self) -> &[Cargo] {
        &self.cargo
    }

    /// Where the waves hold `cargo` at a moment.
    pub fn cargo_position_m(&self, cargo: &Cargo, tick_fraction: f32) -> Vector {
        cargo.place_m
            + cargo.drift_m_s * f64::from(tick_fraction) * simulation::DT_SECONDS
            + sea_orbital_displacement_m(
                self.world,
                self.start.match_seed,
                self.tick,
                tick_fraction,
                cargo.place_m.as_vec2(),
                &cargo.sea,
            )
    }

    pub fn seconds_left(&self) -> f64 {
        let end = self.start.tick + RUN_SECONDS * TICKS_PER_SECOND;
        end.saturating_sub(self.tick) as f64 * simulation::DT_SECONDS
    }

    pub fn over(&self) -> bool {
        self.seconds_left() == 0.0
    }

    /// Advances one tick. After the run's end the sea goes on, but nobody
    /// collects.
    pub fn step(&mut self, player: Orders) {
        let orders = [player];
        let mut environments = Vec::with_capacity(self.boats.len());
        let mut targets = Vec::with_capacity(self.boats.len());
        for (boat, orders) in orders.iter().enumerate() {
            let motion = self.simulation.motion(boat);
            let environment = self.environment(motion);
            targets.push(Some(sailor_targets(
                self.simulation.parameters(boat),
                motion,
                environment,
                orders.intent,
            )));
            environments.push(environment);
        }
        self.simulation
            .advance_controlled_with_environments(&environments, &targets);
        self.tick += 1;
        self.drift();
        if !self.over() {
            self.haul();
            if self.cargo.len() < PIECES_ADRIFT {
                self.add_cargo();
            }
        }
    }

    fn environment(&self, motion: BoatMotion) -> Environment {
        procedural_boat_environment(
            self.world,
            self.start.match_seed,
            self.tick,
            motion.position_m,
            motion.angle_rad,
            dinghy_parameters().hull,
        )
    }

    fn drift(&mut self) {
        for index in 0..self.cargo.len() {
            let Cargo { id, place_m, .. } = self.cargo[index];
            if (self.tick + id).is_multiple_of(DRIFT_TICKS) {
                (self.cargo[index].drift_m_s, self.cargo[index].sea) =
                    self.drift_at(self.cargo[index].goods, place_m);
            }
            let cargo = &mut self.cargo[index];
            cargo.place_m = Vector::from(
                self.world
                    .wrap_position_m((place_m + cargo.drift_m_s * simulation::DT_SECONDS).into()),
            );
        }
    }

    fn drift_at(&self, goods: Goods, place_m: Vector) -> (Vector, SeaComponents) {
        let sample = procedural_world_environment(
            self.world,
            self.start.match_seed,
            self.tick,
            place_m.as_vec2(),
        );
        let water_m_s = sample.ocean.current_velocity_m_s.as_dvec2()
            + Vector::from(surface_drift_m_s(
                &sample.wave_forcing,
                f64::from(sample.celestial.geographic_latitude_degrees),
            ));
        let afloat = sample.environment.water_depth_m > goods.size_m()[2];
        let drift_m_s = if afloat {
            water_m_s + goods.windage() * sample.environment.true_wind_velocity_m_s
        } else {
            Vector::ZERO
        };
        (drift_m_s, sample.sea)
    }

    /// Crews with room in the hold take the nearest piece in reach.
    fn haul(&mut self) {
        for boat in 0..self.boats.len() {
            if self.tick < self.boats[boat].hauling_until || self.boats[boat].full() {
                continue;
            }
            let position_m = self.simulation.motion(boat).position_m;
            let nearest = (0..self.cargo.len())
                // The waves' sway takes longer to work out than the distance.
                .filter(|&index| {
                    self.offset_m(position_m, self.cargo[index].place_m)
                        .length()
                        < 12.0
                })
                .map(|index| {
                    let position_m = self.cargo_position_m(&self.cargo[index], 0.0);
                    (index, self.gap_m(boat, position_m))
                })
                .filter(|&(_, gap_m)| gap_m <= HOOK_REACH_M)
                .min_by(|(_, first_m), (_, second_m)| first_m.total_cmp(second_m));
            if let Some((index, _)) = nearest {
                let cargo = self.cargo.swap_remove(index);
                self.boats[boat].hold.push(cargo.goods);
                self.boats[boat].hauling_until = self.tick + HAUL_TICKS;
                self.trim(boat);
            }
        }
    }

    /// Makes the boat as heavy as what is aboard.
    fn trim(&mut self, boat: usize) {
        self.simulation
            .set_load(boat, dinghy_parameters(), self.boats[boat].load_kg());
    }

    /// The water between a boat's side and a place.
    fn gap_m(&self, boat: usize, position_m: Vector) -> f64 {
        let hull = self.simulation.parameters(boat).hull;
        let motion = self.simulation.motion(boat);
        let local_m = Rotation::new(-motion.angle_rad)
            .transform_vector(self.offset_m(motion.position_m, position_m));
        let half_m = (hull.length_m - hull.beam_m) / 2.0;
        let along_m = local_m.x.clamp(-half_m, half_m);
        ((local_m - Vector::new(along_m, 0.0)).length() - hull.beam_m / 2.0).max(0.0)
    }

    fn offset_m(&self, from_m: Vector, to_m: Vector) -> Vector {
        Vector::from(
            self.world
                .minimum_image_displacement_m((to_m - from_m).into()),
        )
    }

    fn downwind(&self) -> Vector {
        procedural_world_environment(
            self.world,
            self.start.match_seed,
            self.start.tick,
            Vector::from(self.start.middle_m).as_vec2(),
        )
        .environment
        .true_wind_velocity_m_s
        .normalize_or(Vector::X)
    }

    fn launch(&mut self, position_m: Vector, forward: Vector) {
        let mut motion = BoatMotion {
            position_m: Vector::from(self.world.wrap_position_m(position_m.into())),
            velocity_m_s: Vector::ZERO,
            angle_rad: libm::atan2(forward.y, forward.x),
            angular_velocity_rad_s: 0.0,
            sail_angle_rad: 0.0,
            sail_angular_velocity_rad_s: 0.0,
            rudder_angle_rad: 0.0,
            rudder_angular_velocity_rad_s: 0.0,
        };
        motion.velocity_m_s = self.environment(motion).true_water_velocity_m_s;
        self.simulation.add_boat(dinghy_parameters(), motion);
        let id = self.new_id();
        self.boats.push(Boat {
            id,
            hold: Vec::new(),
            hauling_until: 0,
        });
    }

    pub fn put_adrift(&mut self, goods: Goods, position_m: Vector) {
        let place_m = Vector::from(self.world.wrap_position_m(position_m.into()));
        let (drift_m_s, sea) = self.drift_at(goods, place_m);
        let id = self.new_id();
        let heading_rad = std::f64::consts::TAU * self.chance();
        self.cargo.push(Cargo {
            id,
            goods,
            heading_rad,
            sea,
            place_m,
            drift_m_s,
        });
    }

    /// Sets one to three pieces adrift together, out of every boat's sight,
    /// toward the side the wind drives cargo from. Now and then no such place
    /// turns up, and the next tick tries again.
    fn add_cargo(&mut self) {
        let bearing_rad = std::f64::consts::TAU * self.chance();
        let distance_m = GROUND_RADIUS_M * libm::sqrt(self.chance());
        let place_m = Vector::from(self.start.middle_m) - 0.3 * GROUND_RADIUS_M * self.downwind()
            + distance_m * Vector::from_angle(bearing_rad);
        let seen = (0..self.boats.len()).any(|boat| {
            self.offset_m(self.simulation.motion(boat).position_m, place_m)
                .length()
                < UNSEEN_M
        });
        let depth_m = procedural_water_depth_m(
            self.world,
            self.start.match_seed,
            self.tick as f64 * simulation::DT_SECONDS,
            place_m.as_vec2(),
        );
        if seen || depth_m < 1.5 {
            return;
        }
        for _ in 0..=(3.0 * self.chance()) as u32 {
            let goods = if self.chance() < 0.6 {
                Goods::Barrel
            } else {
                Goods::Crate
            };
            let aside_m = 8.0 * Vector::new(self.chance() - 0.5, self.chance() - 0.5);
            self.put_adrift(goods, place_m + aside_m);
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// From 0 up to 1, by SplitMix64.
    fn chance(&mut self) -> f64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.random;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((bits ^ (bits >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
}
