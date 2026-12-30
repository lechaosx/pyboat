//! A Prize Run: everybody for themselves on a stretch of sea around the player. A
//! crew hauls in what its boat sails up to, a ram takes from what the hull it hits can
//! carry, water fills that part, and whoever goes home keeps what is aboard.

mod captain;

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, DT_SECONDS, Environment, HullContact, HullLoad, HullParameters,
    MotionIntent, SharedSimulation, SurfaceTargets, TICKS_PER_SECOND, WorldGeometry, apparent_flow,
    flat_plate_force, laden, sail_foil_samples, sinkage_m,
};

use crate::{
    HullPart, SeaComponents, WorldEnvironment, celestial_lighting, dinghy_parameters,
    procedural_boat_environment, procedural_water_depth_m, procedural_world_environment,
    sailor_targets, sea_orbital_displacement_m, surface_drift_m_s, world_celestial_conditions,
};
use captain::Captain;
pub use captain::Doing;

/// What a sound boat has room for.
pub const HOLD_KG: f64 = 400.0;

/// How long a piece thrown overboard flies.
pub const THROW_TICKS: u64 = TICKS_PER_SECOND * 4 / 5;

/// How far a boat hook on a line reaches from the gunwale.
const HOOK_REACH_M: f64 = 3.5;
/// How fast the crew takes in the line.
const HAUL_M_S: f64 = 1.0;
/// What a hand holds on a wet line, and for how long it holds more.
const GRIP_N: f64 = 200.0;
const STRAIN_TICKS: u64 = TICKS_PER_SECOND / 2;
/// How near its side a boat's crew lifts a piece from, and how long that takes.
const LIFT_REACH_M: f64 = 0.35;
pub const LIFT_TICKS: u64 = 2 * TICKS_PER_SECOND;
/// How long it takes to get a line ready that slipped.
const SLIPPED_TICKS: u64 = 2 * TICKS_PER_SECOND;

/// What the crew keeps up at the oars, and what it can pull at most.
const ROWING_W: f64 = 150.0;
const ROWING_N: f64 = 250.0;
/// What the two push with at most once they have got out of a boat that sits on the
/// ground. The boat is then lighter by their weight.
///
/// Compromise: 750 N each is what MIL-STD-1472F, table XVIII, gives for a back with the
/// feet braced against a wall or on ground that never slips. Unbraced it gives 200 to
/// 300 N, which stands for sand and stones better but would leave more boats stranded.
const PUSHING_N: f64 = 1_500.0;
const CREW_KG: f64 = 150.0;

/// How often a piece of cargo looks up the wind and water it drifts in.
const DRIFT_TICKS: u64 = TICKS_PER_SECOND / 2;
/// How deep a soaked piece has gone when it is forgotten.
pub const SUNK_M: f64 = 2.5;

/// What its hull alone draws, as drawn.
const HULL_DRAFT_M: f64 = 0.19;
/// The blow that a hull takes unharmed, and how much of its hold each newton second
/// beyond it takes where it hits the side.
///
/// Compromise: chosen for the game. An average touch is 106 N s, a bow driven into a
/// side about 260.
const HARMLESS_N_S: f64 = 80.0;
const LOST_KG_PER_N_S: f64 = 0.6;
/// How fast water fills what a hull has lost: a hit of 90 kg gives the boat 30 s to
/// get away. `f64::INFINITY` fills it at once.
///
/// Compromise: chosen, and the same for every hole. Nobody bails or mends.
const FILLING_KG_S: f64 = 3.0;
/// What the water weighs, as a share of the cargo whose room it takes.
const WATER_WEIGHT: f64 = 1.0;
/// How much more a stem takes than the planks of a side, and how much less a stern.
/// Compromise: chosen, so that a ram pays.
const BOW_STRENGTH: f64 = 8.0;
const STERN_STRENGTH: f64 = 0.6;

/// How far from the player boats come and go, and how many others there are, so that
/// each has another about 40 m away.
const AREA_M: f64 = 126.0;
/// How far from the player they are kept: some stray over the edge.
pub const SEA_M: f64 = AREA_M + 30.0;
pub const CAPTAINS: usize = 9;
/// How far a boat or a piece of cargo is out of the player's sight.
const UNSEEN_M: f64 = 50.0;
/// How many pieces the sea holds for each other boat that no boat has lost, and in
/// how many minutes it replaces them, about as fast as they sink.
const DRIFTING_PER_BOAT: f64 = 4.0 / 3.0;
const DRIFTING_MINUTES: f64 = 4.0;
/// How often a boat that isn't the player's looks up its wind and water.
/// Compromise: it feels the waves in steps of a tenth of a second.
const LOOK_UP_TICKS: u64 = 6;
/// How long a boat takes to go under, mast and all. Until then it is in the way.
pub const FOUNDERING_SECONDS: f64 = 6.0;

/// Where, when and with what luck a run begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub tick: u64,
    pub near_m: [f64; 2],
    /// Who sails there with what, and what happens to them.
    pub luck: u64,
}

/// The world of all runs.
pub const MATCH_SEED: u64 = 3;

impl Start {
    /// Open water with a wind to sail in, by day: a night in the realistic picture shows
    /// lanterns and hardly any cargo, sea or hulls. Once a player can find cargo
    /// there by moonlight, runs can start at any hour.
    pub fn find(luck: u64) -> Self {
        const YEAR_HOURS: f64 = 365.0 * 24.0;
        /// Short of the sea ice.
        const LATITUDES: f64 = 0.5;
        const SAILING_WIND_M_S: std::ops::Range<f64> = 4.0..11.0;
        const CLEAR_M: f64 = 60.0;
        let world = WorldGeometry::default();
        let mut random = Random(luck);
        loop {
            let tick = (YEAR_HOURS * random.chance()) as u64 * 3600 * TICKS_PER_SECOND;
            let near_m = [
                (random.chance() - 0.5) * world.width_m(),
                (random.chance() - 0.5) * LATITUDES * world.height_m(),
            ];
            let near = Vector::from(near_m);
            let seconds = tick as f64 * DT_SECONDS;
            let sky = world_celestial_conditions(world, seconds, near.as_vec2());
            if celestial_lighting(sky).sun_direction[2] < 0.2 {
                continue;
            }
            let clear = (0..8).all(|eighth| {
                let place_m = near + CLEAR_M * eighth_of_a_turn(eighth);
                procedural_water_depth_m(world, MATCH_SEED, seconds, place_m.as_vec2()) > 1.5
            });
            if !clear {
                continue;
            }
            let here = procedural_world_environment(world, MATCH_SEED, tick, near.as_vec2());
            let wind_m_s = here.environment.true_wind_velocity_m_s.length();
            if SAILING_WIND_M_S.contains(&wind_m_s) && here.weather.rain_intensity < 0.3 {
                return Self { tick, near_m, luck };
            }
        }
    }
}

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

    /// The share of its height under water while it is dry inside. Compromise: a
    /// barrel's as if it were a box of the same volume.
    fn dry_immersion(self) -> f64 {
        let [length_m, width_m, height_m] = self.size_m();
        let filled = match self {
            Self::Barrel => std::f64::consts::FRAC_PI_4,
            Self::Crate => 1.0,
        };
        self.mass_kg()
            / (dinghy_parameters().water_density_kg_m3 * filled * length_m * width_m * height_m)
    }
}

/// The dinghy. Compromise: its rudder weighs 6 kg instead of 2, taken from the
/// hull. The simulation divides a tick by how fast its lightest part answers the
/// water, for all boats at once, so this halves the cost. Within 30 s of
/// steering it takes a boat 0.2 to 0.7 m off the way of a match's.
pub fn boat_parameters() -> BoatParameters {
    const RUDDER_KG: f64 = 6.0;
    let dinghy = dinghy_parameters();
    BoatParameters {
        rudder_mass_kg: RUDDER_KG,
        hull: HullParameters {
            mass_kg: dinghy.hull.mass_kg - (RUDDER_KG - dinghy.rudder_mass_kg),
            ..dinghy.hull
        },
        ..dinghy
    }
}

/// A piece of cargo adrift. It keeps to its place in the mean drift, and the
/// waves sway it about there as they do the drawn water.
#[derive(Clone, Copy, Debug)]
pub struct Cargo {
    pub id: u64,
    pub goods: Goods,
    pub heading_rad: f64,
    /// How far a barrel has rolled.
    pub roll_rad: f64,
    pub sea: SeaComponents,
    /// How far it has filled with water, up to 1.
    pub soaked: f64,
    /// How deep it has gone since it was soaked.
    pub sunk_m: f64,
    /// The way it was thrown, and when it hit the water.
    pub thrown_m: Vector,
    pub lands_at: u64,
    soaking_seconds: f64,
    pub place_m: Vector,
    drift_m_s: Vector,
    /// What lines and hulls make it do beside its drift.
    way_m_s: Vector,
    spin_rad_s: f64,
}

impl Cargo {
    /// The share of its height under water.
    pub fn immersion(&self) -> f64 {
        let dry = self.goods.dry_immersion();
        dry + (1.0 - dry) * self.soaked
    }

    /// The share of the wind at which the drag of the wind on what stands out
    /// of the water balances the water's drag on the rest.
    fn windage(&self) -> f64 {
        let parameters = dinghy_parameters();
        let immersion = self.immersion();
        (parameters.air_density_kg_m3 * (1.0 - immersion)
            / (parameters.water_density_kg_m3 * immersion))
            .sqrt()
    }

    /// The water's drag on it at a speed, with a blunt body's coefficient of 1.
    fn drag_n(&self, speed_m_s: f64) -> f64 {
        let [length_m, width_m, height_m] = self.goods.size_m();
        let area_m2 = (length_m + width_m) / 2.0 * height_m * self.immersion();
        0.5 * dinghy_parameters().water_density_kg_m3 * area_m2 * speed_m_s * speed_m_s
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crew {
    Player,
    Captain(Captain),
    /// A wreck since a tick.
    Gone(u64),
}

/// How the player's run ended: at home or on the ground of the sea, and what was
/// aboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    pub sunk: bool,
    pub cargo_kg: f64,
}

#[derive(Clone, Copy, Debug)]
struct Hook {
    cargo: u64,
    strained_ticks: u64,
}

/// A piece on its way from the sea into the boat.
#[derive(Clone, Copy, Debug)]
pub struct Lift {
    pub cargo: Cargo,
    /// Where it came alongside, from the boat's middle, forward and to port.
    pub from_m: Vector,
    pub since: u64,
}

#[derive(Clone, Debug)]
pub struct Boat {
    pub id: u64,
    /// Empty, with its board as it is.
    pub parameters: BoatParameters,
    pub crew: Crew,
    pub hold: Vec<Goods>,
    /// What blows have taken from the hold for good. A boat that has lost all of it sinks.
    pub lost_kg: f64,
    /// How much of that water fills. It rises until it fills all.
    pub water_kg: f64,
    /// Where the latest blow hit, forward and to port.
    pub struck_m: Vector,
    /// The boat that dealt it.
    pub rammed_by: Option<u64>,
    /// What the wind does to the sail.
    pub sail_n: Vector,
    environment: Environment,
    pub lift: Option<Lift>,
    hook: Option<Hook>,
    idle_from: u64,
    /// When it last moved.
    moved_at: u64,
    /// For how long the sail hasn't moved the boat as ordered.
    slack_ticks: u64,
    pub rowing: bool,
    /// Whether the crew stands beside the boat and pushes.
    pub pushing: bool,
    /// For how long it pushed without moving the boat.
    vain_ticks: u64,
}

impl Boat {
    pub fn cargo_kg(&self) -> f64 {
        self.hold.iter().map(|goods| goods.mass_kg()).sum()
    }

    /// What cargo and water weigh.
    pub fn load_kg(&self) -> f64 {
        self.cargo_kg() + WATER_WEIGHT * self.water_kg
    }

    /// Whether there is room for it once water fills what is lost.
    fn fits(&self, goods: Goods) -> bool {
        self.cargo_kg() + self.lost_kg + goods.mass_kg() <= HOLD_KG
    }

    /// Whether not even a barrel fits.
    pub fn full(&self) -> bool {
        !self.fits(Goods::Barrel)
    }

    /// Whether it touches the ground with its crew aboard.
    fn on_ground(&self) -> bool {
        self.environment.water_depth_m < laden(self.parameters, self.load_kg()).draft_m
    }

    fn under_way(&self) -> bool {
        !matches!(self.crew, Crew::Gone(_))
    }

    /// How long ago the boat went down.
    pub fn sunk_for(&self, tick: u64) -> Option<f64> {
        match self.crew {
            Crew::Gone(since) => Some((tick - since) as f64 * DT_SECONDS),
            _ => None,
        }
    }
}

/// Where two hulls met, and how hard.
#[derive(Clone, Copy, Debug)]
pub struct Ram {
    pub position_m: Vector,
    pub impulse_n_s: f64,
}

/// The player's run and the sea around it.
pub struct Run {
    world: WorldGeometry,
    /// Where the player is, or was when the run ended.
    middle_m: Vector,
    tick: u64,
    simulation: SharedSimulation,
    /// In the simulation's order.
    boats: Vec<Boat>,
    cargo: Vec<Cargo>,
    /// The hulls that touch, by the boats' ids, with the impulse of each ram that
    /// began on the last tick and none for older contacts.
    contacts: Vec<([u64; 2], Option<f64>)>,
    rams: Vec<Ram>,
    /// The id of the player's boat.
    player: u64,
    captains: usize,
    end: Option<End>,
    next_id: u64,
    random: Random,
}

impl Run {
    /// Puts the player to sea among so many `captains`, or alone.
    pub fn new(start: Start, captains: usize) -> Self {
        let world = WorldGeometry::default();
        let mut run = Self {
            world,
            middle_m: start.near_m.into(),
            tick: start.tick,
            simulation: SharedSimulation::new_with_world_geometry(world),
            boats: Vec::new(),
            cargo: Vec::new(),
            contacts: Vec::new(),
            rams: Vec::new(),
            player: 0,
            captains,
            end: None,
            next_id: 0,
            random: Random(start.luck),
        };
        for _ in 0..captains {
            for _ in 0..20 {
                let place_m = run.anywhere();
                if run.has_room(place_m) {
                    run.send_captain(place_m);
                    break;
                }
            }
        }
        for _ in 0..(DRIFTING_PER_BOAT * captains as f64) as usize {
            let place_m = run.anywhere();
            run.wash_up(place_m);
        }
        let (place_m, forward) = run.vantage();
        run.launch(Crew::Player, Vec::new(), place_m, Vector::ZERO, forward);
        run.player = run.next_id;
        run.middle_m = place_m;
        run
    }

    /// Where the player begins: in clear water with something worth sailing to in
    /// sight, and bound for it.
    fn vantage(&mut self) -> (Vector, Vector) {
        /// Near enough for a phone's narrow view.
        const PIECE_M: f64 = 13.0;
        const BOAT_M: f64 = 19.0;
        const ROOM_M: f64 = 17.0;
        const AROUND_M: f64 = 60.0;
        let near_m = self.middle_m;
        let wind = self
            .sample(near_m)
            .environment
            .true_wind_velocity_m_s
            .normalize_or(Vector::X);
        let mut best = (f64::INFINITY, near_m, wind.perp());
        for _ in 0..200 {
            let place_m = near_m + AROUND_M * self.random.in_disc();
            if self.room_m(place_m) < ROOM_M
                || (0..8)
                    .any(|eighth| self.depth_m(place_m + 10.0 * eighth_of_a_turn(eighth)) < 1.5)
            {
                continue;
            }
            let pieces = self
                .cargo
                .iter()
                .map(|cargo| (cargo.place_m, PIECE_M, 20.0 * cargo.soaked));
            let boats =
                (0..self.boats.len()).map(|boat| (self.motion(boat).position_m, BOAT_M, 5.0));
            for (goal_m, wanted_m, drawback) in pieces.chain(boats) {
                let offset_m = self.offset_m(place_m, goal_m);
                let bearing = offset_m.normalize_or(Vector::X);
                // To windward a boat gets there only by beating.
                let upwind = (-wind).dot(bearing).max(0.4) - 0.4;
                let badness = (offset_m.length() - wanted_m).abs() + drawback + 40.0 * upwind;
                if badness < best.0 {
                    best = (badness, place_m, bearing);
                }
            }
        }
        (best.1, best.2)
    }

    /// The player's boat, which someone else sails after the run, until it is gone.
    pub fn player(&self) -> Option<usize> {
        self.boats.iter().position(|boat| boat.id == self.player)
    }

    /// Where the player is, or was when the run ended.
    pub fn middle_m(&self) -> Vector {
        self.middle_m
    }

    /// How the run ended, or `None` while it goes on.
    pub fn end(&self) -> Option<End> {
        self.end
    }

    pub fn world(&self) -> WorldGeometry {
        self.world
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

    /// The rams that began on the last tick.
    pub fn rams(&self) -> &[Ram] {
        &self.rams
    }

    /// The piece at the end of a boat's line.
    pub fn hooked(&self, boat: usize) -> Option<&Cargo> {
        let hook = self.boats[boat].hook?;
        self.cargo.iter().find(|cargo| cargo.id == hook.cargo)
    }

    /// Where the waves hold `cargo` at a moment.
    pub fn cargo_position_m(&self, cargo: &Cargo, tick_fraction: f32) -> Vector {
        cargo.place_m
            + (cargo.drift_m_s + cargo.way_m_s) * f64::from(tick_fraction) * DT_SECONDS
            + sea_orbital_displacement_m(
                self.world,
                MATCH_SEED,
                self.tick,
                tick_fraction,
                cargo.place_m.as_vec2(),
                &cargo.sea,
            )
    }

    /// Takes the player home with what is aboard. The boat sails off with someone else
    /// at the helm, so that nothing vanishes and others can still ram it.
    pub fn go_home(&mut self) {
        let Some(boat) = self.player().filter(|_| self.end.is_none()) else {
            return;
        };
        if let Some(lift) = self.boats[boat].lift.take() {
            self.boats[boat].hold.push(lift.cargo.goods);
            self.trim(boat);
        }
        let mut captain = Captain::new(&mut self.random);
        captain.doing = Doing::Home;
        captain.bound_for_m = self.homeward_m(self.simulation.motion(boat));
        self.finish(boat, false);
        self.boats[boat].crew = Crew::Captain(captain);
    }

    /// Every way out of a run leads through here.
    fn finish(&mut self, boat: usize, sunk: bool) {
        self.end = Some(End {
            sunk,
            cargo_kg: self.boats[boat].cargo_kg(),
        });
    }

    /// Whether the player's boat sits on the ground and hardly moves.
    pub fn aground(&self) -> bool {
        self.player()
            .is_some_and(|player| self.sits_aground(player, 4 * TICKS_PER_SECOND))
    }

    /// Whether the player's crew pushes the boat in vain for what is aboard.
    pub fn too_heavy(&self) -> bool {
        self.player().is_some_and(|player| {
            let boat = &self.boats[player];
            boat.vain_ticks > TICKS_PER_SECOND && !boat.hold.is_empty()
        })
    }

    /// Whether the boat has sat on the ground for so long.
    fn sits_aground(&self, boat: usize, ticks: u64) -> bool {
        let boat = &self.boats[boat];
        boat.on_ground() && self.tick >= boat.moved_at + ticks
    }

    /// Advances one tick, with the player's order as long as the run goes on.
    pub fn step(&mut self, order: MotionIntent) {
        let count = self.boats.len();
        let mut environments = Vec::with_capacity(count);
        let mut targets = Vec::with_capacity(count);
        let mut hull_loads = Vec::with_capacity(count);
        for boat in 0..count {
            let motion = self.simulation.motion(boat);
            let looks_up = match self.boats[boat].crew {
                Crew::Player => true,
                _ => (self.tick + self.boats[boat].id).is_multiple_of(LOOK_UP_TICKS),
            };
            if looks_up {
                self.boats[boat].environment = self.environment(boat, motion);
            }
            if motion.velocity_m_s.length() > 0.3 {
                self.boats[boat].moved_at = self.tick;
            }
            let environment = self.boats[boat].environment;
            let intent = match self.boats[boat].crew {
                Crew::Player => Some(order),
                Crew::Captain(mut captain) => {
                    let intent = self.captains_intent(&mut captain, boat, motion);
                    self.boats[boat].crew = Crew::Captain(captain);
                    Some(intent)
                }
                Crew::Gone(_) => None,
            };
            let mut load = self.haul(boat, motion, environment);
            if let Some(intent) = intent {
                self.lift_board(boat, environment.water_depth_m);
                let push = self.row(boat, motion, environment, intent);
                load.force_n += push.force_n;
                load.yaw_moment_n_m += push.yaw_moment_n_m;
            }
            targets.push(intent.map(|intent| self.targets(boat, motion, intent)));
            hull_loads.push(load);
            environments.push(environment);
        }
        let contacts =
            self.simulation
                .advance_with_hull_loads(&environments, &targets, &hull_loads);
        self.tick += 1;
        self.drift();
        self.fend_off();
        self.ram(&contacts);
        self.sink();
        for boat in 0..count {
            if self.boats[boat].under_way() {
                self.flood(boat, DT_SECONDS);
                self.lighten(boat);
                self.tend_line(boat);
            }
        }
        if self.end.is_none()
            && let Some(player) = self.player()
        {
            self.middle_m = self.simulation.motion(player).position_m;
        }
        self.direct_traffic();
        self.drift_in();
    }

    /// The crew rows by itself where the sail doesn't take the boat as ordered: in a
    /// calm, or straight to windward. On the ground, whatever the order, it gets out,
    /// pushes towards deeper water and turns the bow there.
    fn row(
        &mut self,
        boat: usize,
        motion: BoatMotion,
        environment: Environment,
        intent: MotionIntent,
    ) -> HullLoad {
        /// A sail that shivers or hangs pulls less than this.
        const SLACK_N: f64 = 30.0;
        const PATIENCE_TICKS: u64 = TICKS_PER_SECOND * 3 / 2;
        /// How slow the boat gets before they take the oars or get out, and how fast
        /// before they stop.
        const SLOW_M_S: f64 = 0.4;
        const FAST_M_S: f64 = 0.8;
        /// Below this a push is in vain.
        const MOVED_M_S: f64 = 0.05;
        /// How far from its middle they turn the boat by.
        const TURNING_ARM_M: f64 = 0.5;
        let ahead = Vector::from_angle(motion.angle_rad);
        let sail_n = sail_n(self.simulation.parameters(boat), motion, environment);
        let state = &mut self.boats[boat];
        state.sail_n = sail_n;
        let on_ground = state.on_ground();
        let ordered = intent.forward.signum() * ahead;
        let through_m_s = motion.velocity_m_s - environment.true_water_velocity_m_s;
        let slow_enough =
            |at_it: bool, speed_m_s: f64| speed_m_s < if at_it { FAST_M_S } else { SLOW_M_S };
        let slack = intent.forward != 0.0
            && !on_ground
            && sail_n.dot(ordered) < SLACK_N
            && slow_enough(state.rowing, through_m_s.dot(ordered));
        // Waves carry the boat to and fro meanwhile.
        state.slack_ticks = if slack {
            (state.slack_ticks + 1).min(PATIENCE_TICKS)
        } else {
            state.slack_ticks.saturating_sub(1)
        };
        state.rowing = match state.slack_ticks {
            0 => false,
            PATIENCE_TICKS => true,
            _ => state.rowing,
        };
        let pushing = on_ground
            && intent != MotionIntent::default()
            && slow_enough(state.pushing, motion.velocity_m_s.length());
        let changed = state.pushing != pushing;
        state.pushing = pushing;
        state.vain_ticks = if pushing && motion.velocity_m_s.length() < MOVED_M_S {
            state.vain_ticks + 1
        } else {
            0
        };
        let (rowing, length_m) = (state.rowing, state.parameters.hull.length_m);
        if changed {
            self.trim(boat);
        }
        let push = |way: Vector, along_m_s: f64, most_n: f64| {
            way * ROWING_W / (along_m_s.max(0.0) + ROWING_W / most_n)
        };
        if rowing {
            return HullLoad {
                force_n: push(ordered, through_m_s.dot(ordered), ROWING_N),
                yaw_moment_n_m: 0.0,
            };
        }
        if !pushing {
            return HullLoad::default();
        }
        let deeper = self
            .towards_deeper(motion.position_m, length_m)
            .normalize_or(-ahead);
        HullLoad {
            force_n: push(deeper, motion.velocity_m_s.dot(deeper), PUSHING_N),
            yaw_moment_n_m: PUSHING_N
                * TURNING_ARM_M
                * angle_between(ahead, deeper).clamp(-1.0, 1.0),
        }
    }

    /// A crew that pushes in vain throws a piece out, to windward, from where the boat
    /// drifts away.
    fn lighten(&mut self, boat: usize) {
        const VAIN_TICKS: u64 = 4 * TICKS_PER_SECOND;
        /// How long it leaves the sea alone then.
        const HANDS_OFF_TICKS: u64 = 8 * TICKS_PER_SECOND;
        const REACH_M: f64 = 1.6;
        if self.boats[boat].vain_ticks < VAIN_TICKS {
            return;
        }
        let Some(goods) = self.boats[boat].hold.pop() else {
            return;
        };
        let port = Vector::from_angle(self.simulation.motion(boat).angle_rad).perp();
        let wind_m_s = self.boats[boat].environment.true_wind_velocity_m_s;
        self.toss(boat, goods, -REACH_M * wind_m_s.dot(port).signum() * port);
        self.boats[boat].idle_from = self.tick + HANDS_OFF_TICKS;
        self.boats[boat].vain_ticks = 0;
    }

    /// Sends a piece flying from a boat to where it lands.
    fn toss(&mut self, boat: usize, goods: Goods, thrown_m: Vector) {
        let from_m = self.simulation.motion(boat).position_m;
        self.put_adrift(goods, from_m + thrown_m);
        if let Some(cargo) = self.cargo.last_mut() {
            cargo.thrown_m = thrown_m;
            cargo.lands_at = self.tick + THROW_TICKS;
        }
        self.trim(boat);
    }

    /// Harms the boats that the step's rams have hit.
    fn ram(&mut self, contacts: &[HullContact]) {
        self.rams.clear();
        let mut touching = Vec::with_capacity(contacts.len());
        for contact in contacts {
            let sides = [
                (contact.first_boat, contact.first_contact_local_m),
                (contact.second_boat, contact.second_contact_local_m),
            ];
            let pair = sides.map(|(boat, _)| self.boats[boat].id);
            let impulse_n_s = contact.impulse_magnitude_n_s;
            let before = self.contacts.iter().find(|(boats, _)| *boats == pair);
            // Hulls that meet late in a tick spread the blow over that tick and
            // the next. Both count as one ram.
            let first_n_s = match before.map(|(_, blow)| *blow) {
                Some(None) => {
                    touching.push((pair, None));
                    continue;
                }
                Some(Some(first_n_s)) => {
                    touching.push((pair, None));
                    first_n_s
                }
                // Hulls about to touch count as a contact before any force acts.
                None if impulse_n_s == 0.0 => continue,
                None => {
                    let motion = self.simulation.motion(contact.first_boat);
                    self.rams.push(Ram {
                        position_m: motion.position_m
                            + Rotation::new(motion.angle_rad)
                                .transform_vector(contact.first_contact_local_m),
                        impulse_n_s,
                    });
                    touching.push((pair, Some(impulse_n_s)));
                    0.0
                }
            };
            let harm_n_s = |blow_n_s: f64| (blow_n_s - HARMLESS_N_S).max(0.0);
            let blow_n_s = first_n_s + impulse_n_s;
            let harm_n_s = harm_n_s(blow_n_s) - harm_n_s(first_n_s);
            for (index, (boat, contact_m)) in sides.into_iter().enumerate() {
                self.harm(boat, harm_n_s, contact_m, pair[1 - index]);
            }
        }
        self.contacts = touching;
    }

    /// Takes from a boat's hold by a blow at `contact_m`.
    fn harm(&mut self, boat: usize, harm_n_s: f64, contact_m: Vector, rammed_by: u64) {
        if harm_n_s == 0.0 {
            return;
        }
        let state = &mut self.boats[boat];
        let strength = match HullPart::hit(state.parameters.hull, contact_m.x) {
            HullPart::Bow => BOW_STRENGTH,
            HullPart::Side => 1.0,
            HullPart::Stern => STERN_STRENGTH,
        };
        state.lost_kg += LOST_KG_PER_N_S * harm_n_s / strength;
        state.struck_m = contact_m;
        state.rammed_by = Some(rammed_by);
    }

    /// Water fills what the hull has lost. Cargo whose room it needs goes overboard at
    /// the side that was struck: the lightest piece that makes room for all the water
    /// still to come, or else the heaviest and then more.
    fn flood(&mut self, boat: usize, seconds: f64) {
        /// How far from the rail a piece lands.
        const REACH_M: f64 = 0.8;
        let state = &mut self.boats[boat];
        // A piece can come aboard after the water has risen.
        if state.water_kg >= state.lost_kg && state.cargo_kg() + state.water_kg <= HOLD_KG {
            return;
        }
        state.water_kg = (state.water_kg + FILLING_KG_S * seconds).min(state.lost_kg);
        self.trim(boat);
        let port = Vector::from_angle(self.simulation.motion(boat).angle_rad).perp();
        while self.boats[boat].cargo_kg() + self.boats[boat].water_kg > HOLD_KG {
            let state = &mut self.boats[boat];
            let short_kg = state.cargo_kg() + state.lost_kg - HOLD_KG;
            let spare_kg = |piece: &usize| state.hold[*piece].mass_kg() - short_kg;
            let piece = (0..state.hold.len()).min_by(|first, second| {
                let [first_kg, second_kg] = [first, second].map(spare_kg);
                (first_kg < 0.0)
                    .cmp(&(second_kg < 0.0))
                    .then(first_kg.abs().total_cmp(&second_kg.abs()))
            });
            let Some(piece) = piece else {
                return;
            };
            let goods = state.hold.remove(piece);
            let side = state.struck_m.y.signum();
            let half_beam_m = state.parameters.hull.beam_m / 2.0;
            self.toss(boat, goods, side * (half_beam_m + REACH_M) * port);
            self.boats[boat].idle_from = self.tick + 4 * TICKS_PER_SECOND;
        }
    }

    /// Boats that have lost their whole hold go down, and their cargo floats off.
    fn sink(&mut self) {
        for boat in 0..self.boats.len() {
            let state = &self.boats[boat];
            if !state.under_way() || state.lost_kg < HOLD_KG {
                continue;
            }
            if state.crew == Crew::Player {
                self.finish(boat, true);
            }
            self.boats[boat].crew = Crew::Gone(self.tick);
            self.boats[boat].hook = None;
            let middle_m = self.simulation.motion(boat).position_m;
            let lifted = self.boats[boat].lift.take().map(|lift| lift.cargo.goods);
            let stowed = std::mem::take(&mut self.boats[boat].hold);
            for goods in stowed.into_iter().chain(lifted) {
                let aside_m = Vector::from_angle(std::f64::consts::TAU * self.random.chance())
                    * (1.0 + 2.0 * self.random.chance());
                self.put_adrift(goods, middle_m + aside_m);
            }
        }
    }

    /// Forgets what is far from the player, and wrecks that have gone down, and sends
    /// another boat for each one missing.
    fn direct_traffic(&mut self) {
        for boat in (0..self.boats.len()).rev() {
            let position_m = self.simulation.motion(boat).position_m;
            let away_m = self.offset_m(self.middle_m, position_m).length();
            let sunk = self.boats[boat]
                .sunk_for(self.tick)
                .is_some_and(|seconds| seconds >= FOUNDERING_SECONDS);
            if away_m > SEA_M || sunk {
                self.simulation.remove_boat(boat);
                self.boats.remove(boat);
            }
        }
        if !self.tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let cargo = std::mem::take(&mut self.cargo);
        self.cargo = cargo
            .into_iter()
            .filter(|cargo| self.offset_m(self.middle_m, cargo.place_m).length() < SEA_M)
            .collect();
        let others = self
            .boats
            .iter()
            .filter(|boat| matches!(boat.crew, Crew::Captain(_)))
            .count();
        if others < self.captains {
            let edge_m = self.edge_m();
            if self.has_room(edge_m) {
                self.send_captain(edge_m);
            }
        }
    }

    /// A computer captain sails in with what they have gathered elsewhere.
    fn send_captain(&mut self, from_m: Vector) {
        /// How full they come, as shares of the hold: laden enough that a ram often
        /// costs them cargo, with room for another piece.
        const LADEN: [f64; 2] = [0.5, 0.9];
        /// They are under way when the player first sees them.
        const WAY_M_S: f64 = 1.5;
        let mut captain = Captain::new(&mut self.random);
        let mut hold = Vec::new();
        let [least, most] = LADEN;
        let mut room_kg = HOLD_KG * (least + (most - least) * self.random.chance());
        loop {
            let goods = self.goods();
            room_kg -= goods.mass_kg();
            if room_kg < 0.0 {
                break;
            }
            hold.push(goods);
        }
        captain.bound_for_m = self.anywhere();
        let forward = self
            .offset_m(from_m, captain.bound_for_m)
            .normalize_or(Vector::X);
        self.launch(
            Crew::Captain(captain),
            hold,
            from_m,
            WAY_M_S * forward,
            forward,
        );
    }

    /// Now and then a piece turns up out of the player's sight that nobody around
    /// has lost: anywhere, to replace those that sink, and ahead, where new sea
    /// comes within reach.
    fn drift_in(&mut self) {
        let wanted = DRIFTING_PER_BOAT * self.captains as f64;
        let way_m_s = self
            .player()
            .filter(|_| self.end.is_none())
            .map_or(0.0, |player| {
                self.simulation.motion(player).velocity_m_s.length()
            });
        let sinking = wanted / (60.0 * DRIFTING_MINUTES);
        let coming = wanted / (std::f64::consts::PI * AREA_M * AREA_M) * 2.0 * AREA_M * way_m_s;
        let drawn = self.random.chance() / DT_SECONDS;
        let place_m = if drawn < sinking {
            self.anywhere()
        } else if drawn < sinking + coming {
            self.edge_m()
        } else {
            return;
        };
        if self.offset_m(self.middle_m, place_m).length() > UNSEEN_M {
            self.wash_up(place_m);
        }
    }

    /// A piece that has been adrift for a while, unless there is land.
    fn wash_up(&mut self, place_m: Vector) {
        if self.depth_m(place_m) < 1.0 {
            return;
        }
        let goods = self.goods();
        self.put_adrift(goods, place_m);
        let soaked = 0.7 * self.random.chance();
        if let Some(cargo) = self.cargo.last_mut() {
            cargo.soaked = soaked;
        }
    }

    /// A place around the player.
    fn anywhere(&mut self) -> Vector {
        self.middle_m + AREA_M * self.random.in_disc()
    }

    /// Where boats and cargo come in from, more of them from ahead, as the player
    /// sails towards them.
    fn edge_m(&mut self) -> Vector {
        /// About how fast the others sail.
        const USUAL_M_S: f64 = 2.5;
        let way_m_s = self.player().map_or(Vector::ZERO, |player| {
            self.simulation.motion(player).velocity_m_s
        });
        let from = Vector::from_angle(std::f64::consts::TAU * self.random.chance());
        let from = (from + 0.8 * way_m_s / USUAL_M_S).normalize_or(from);
        self.middle_m + AREA_M * from
    }

    /// Whether another boat can be there.
    fn has_room(&self, place_m: Vector) -> bool {
        self.room_m(place_m) > 15.0 && self.depth_m(place_m) > 1.5
    }

    /// How far the nearest boat is from a place.
    fn room_m(&self, place_m: Vector) -> f64 {
        (0..self.boats.len())
            .map(|boat| {
                self.offset_m(place_m, self.simulation.motion(boat).position_m)
                    .length()
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn goods(&mut self) -> Goods {
        if self.random.chance() < 0.6 {
            Goods::Barrel
        } else {
            Goods::Crate
        }
    }

    /// What the sailor does. While the crew pushes the boat off the ground, they let
    /// it stop.
    fn targets(&self, boat: usize, motion: BoatMotion, intent: MotionIntent) -> SurfaceTargets {
        let intent = if self.boats[boat].pushing {
            MotionIntent::default()
        } else {
            intent
        };
        let parameters = self.simulation.parameters(boat);
        sailor_targets(parameters, motion, self.boats[boat].environment, intent)
    }

    fn environment(&self, boat: usize, motion: BoatMotion) -> Environment {
        procedural_boat_environment(
            self.world,
            MATCH_SEED,
            self.tick,
            motion.position_m,
            motion.angle_rad,
            self.boats[boat].parameters.hull,
        )
    }

    fn drift(&mut self) {
        for index in 0..self.cargo.len() {
            if (self.tick + self.cargo[index].id).is_multiple_of(DRIFT_TICKS) {
                self.look_up_drift(index);
            }
            self.cargo[index].float(self.world, DT_SECONDS);
        }
        self.cargo.retain(|cargo| cargo.sunk_m < SUNK_M);
    }

    fn look_up_drift(&mut self, index: usize) {
        let cargo = self.cargo[index];
        let sample = self.sample(cargo.place_m);
        let water_m_s = sample.ocean.current_velocity_m_s.as_dvec2()
            + Vector::from(surface_drift_m_s(
                &sample.wave_forcing,
                f64::from(sample.celestial.geographic_latitude_degrees),
            ));
        let afloat = sample.environment.water_depth_m > cargo.goods.size_m()[2] * cargo.immersion();
        self.cargo[index].drift_m_s = if afloat {
            water_m_s + cargo.windage() * sample.environment.true_wind_velocity_m_s
        } else {
            Vector::ZERO
        };
        self.cargo[index].sea = sample.sea;
    }

    fn sample(&self, place_m: Vector) -> WorldEnvironment {
        procedural_world_environment(self.world, MATCH_SEED, self.tick, place_m.as_vec2())
    }

    /// Hulls push aside the pieces they run over. Compromise: the hulls don't
    /// feel it.
    fn fend_off(&mut self) {
        const PIECE_RADIUS_M: f64 = 0.25;
        /// How fast what lies over a hull slides off it.
        const SLIDE_M_S: f64 = 0.6;
        for boat in 0..self.boats.len() {
            let motion = self.simulation.motion(boat);
            let near_m = self.boats[boat].parameters.hull.length_m;
            for index in 0..self.cargo.len() {
                let offset_m = self.offset_m(motion.position_m, self.cargo[index].place_m);
                if offset_m.length() > near_m
                    || self.cargo[index].sunk_m > 0.0
                    || self.tick < self.cargo[index].lands_at
                {
                    continue;
                }
                let position_m = self.cargo_position_m(&self.cargo[index], 0.0);
                let (side_m, gap_m) = self.side_m(boat, position_m);
                let overlap_m = PIECE_RADIUS_M - gap_m;
                if overlap_m <= 0.0 {
                    continue;
                }
                let arm_m = self.offset_m(motion.position_m, side_m);
                let outward = Rotation::new(motion.angle_rad)
                    .transform_vector(self.outward(boat, position_m));
                let hull_m_s = motion.velocity_m_s + motion.angular_velocity_rad_s * arm_m.perp();
                let cargo = &mut self.cargo[index];
                cargo.place_m += outward * overlap_m.min(SLIDE_M_S * DT_SECONDS);
                let closing_m_s = (hull_m_s - cargo.drift_m_s - cargo.way_m_s).dot(outward);
                if closing_m_s > 0.0 {
                    cargo.way_m_s += outward * closing_m_s;
                    // The hull's side drags along what it touches.
                    let sliding_m_s =
                        (hull_m_s - cargo.drift_m_s - cargo.way_m_s).dot(outward.perp());
                    cargo.spin_rad_s = sliding_m_s;
                }
            }
        }
    }

    /// What the line does to the boat. The crew takes it in, so the piece comes
    /// nearer at `HAUL_M_S`. That moves the piece through the water, whose drag
    /// on it, growing with the square of the speed, pulls at the hands and at
    /// the boat. More than the hands can hold makes the line slip.
    fn haul(&mut self, boat: usize, motion: BoatMotion, environment: Environment) -> HullLoad {
        /// How long a piece takes to follow the line's pull.
        const FOLLOW_SECONDS: f64 = 0.3;
        let Some(mut hook) = self.boats[boat].hook else {
            return HullLoad::default();
        };
        let Some(index) = self.cargo.iter().position(|cargo| cargo.id == hook.cargo) else {
            self.boats[boat].hook = None;
            return HullLoad::default();
        };
        let position_m = self.cargo_position_m(&self.cargo[index], 0.0);
        let (side_m, _) = self.side_m(boat, position_m);
        let arm_m = self.offset_m(motion.position_m, side_m);
        let to_side = self.offset_m(position_m, side_m).normalize_or(Vector::ZERO);
        let side_m_s = motion.velocity_m_s + motion.angular_velocity_rad_s * arm_m.perp()
            - environment.true_water_velocity_m_s;
        let wanted_m_s = side_m_s + HAUL_M_S * to_side;
        let cargo = &mut self.cargo[index];
        cargo.way_m_s += (wanted_m_s - cargo.way_m_s) * (DT_SECONDS / FOLLOW_SECONDS).min(1.0);
        let pull_n = cargo.drag_n(cargo.way_m_s.length());
        hook.strained_ticks = if pull_n > GRIP_N {
            hook.strained_ticks + 1
        } else {
            0
        };
        if hook.strained_ticks >= STRAIN_TICKS {
            self.boats[boat].hook = None;
            self.boats[boat].idle_from = self.tick + SLIPPED_TICKS;
        } else {
            self.boats[boat].hook = Some(hook);
        }
        let force_n = -cargo.way_m_s.normalize_or(Vector::ZERO) * pull_n.min(GRIP_N);
        HullLoad {
            force_n,
            yaw_moment_n_m: arm_m.perp_dot(force_n),
        }
    }

    /// Throws the hook at the nearest piece in reach that fits, lifts one that has come
    /// alongside, and stows it.
    fn tend_line(&mut self, boat: usize) {
        if let Some(lift) = self.boats[boat].lift {
            if self.tick >= lift.since + LIFT_TICKS {
                self.boats[boat].lift = None;
                self.boats[boat].hold.push(lift.cargo.goods);
                self.trim(boat);
            }
            return;
        }
        if self.tick < self.boats[boat].idle_from {
            return;
        }
        if let Some(hook) = self.boats[boat].hook {
            let Some(index) = self.cargo.iter().position(|cargo| cargo.id == hook.cargo) else {
                return;
            };
            let position_m = self.cargo_position_m(&self.cargo[index], 0.0);
            if self.side_m(boat, position_m).1 <= LIFT_REACH_M {
                let motion = self.simulation.motion(boat);
                let from_m = Rotation::new(-motion.angle_rad)
                    .transform_vector(self.offset_m(motion.position_m, position_m));
                self.boats[boat].hook = None;
                self.boats[boat].lift = Some(Lift {
                    cargo: self.cargo.swap_remove(index),
                    from_m,
                    since: self.tick,
                });
            }
            return;
        }
        let boat_m = self.simulation.motion(boat).position_m;
        let near_m = self.boats[boat].parameters.hull.length_m + HOOK_REACH_M + 3.0;
        let nearest = self
            .cargo
            .iter()
            .filter(|cargo| cargo.sunk_m == 0.0 && self.tick >= cargo.lands_at)
            .filter(|cargo| self.boats[boat].fits(cargo.goods))
            // The waves' sway takes longer to work out than the distance.
            .filter(|cargo| self.offset_m(boat_m, cargo.place_m).length() < near_m)
            .map(|cargo| {
                let position_m = self.cargo_position_m(cargo, 0.0);
                (cargo.id, self.side_m(boat, position_m).1)
            })
            .filter(|&(_, gap_m)| gap_m <= HOOK_REACH_M)
            .min_by(|(_, first_m), (_, second_m)| first_m.total_cmp(second_m));
        self.boats[boat].hook = nearest.map(|(cargo, _)| Hook {
            cargo,
            strained_ticks: 0,
        });
    }

    /// Lifts the board where it would touch the ground, so that the boat slides on,
    /// but also sideways. Compromise: the rudder keeps its grip.
    fn lift_board(&mut self, boat: usize, water_depth_m: f64) {
        const CLEARANCE_M: f64 = 0.03;
        let lowered = boat_parameters();
        let free_m = water_depth_m - sinkage_m(lowered, self.boats[boat].load_kg()) - CLEARANCE_M;
        let draft_m = free_m.clamp(HULL_DRAFT_M, lowered.draft_m);
        let parameters = &mut self.boats[boat].parameters;
        if parameters.draft_m != draft_m {
            parameters.draft_m = draft_m;
            parameters.keel_area_m2 = lowered.keel_area_m2 * draft_m / lowered.draft_m;
            self.trim(boat);
        }
    }

    /// Makes the boat as heavy as what is aboard.
    fn trim(&mut self, boat: usize) {
        let state = &self.boats[boat];
        let ashore_kg = if state.pushing { CREW_KG } else { 0.0 };
        self.simulation
            .set_load(boat, state.parameters, state.load_kg() - ashore_kg);
    }

    /// The place on a boat's side nearest to `position_m`, and how much water
    /// lies between them; less than none where the place is over the hull.
    pub fn side_m(&self, boat: usize, position_m: Vector) -> (Vector, f64) {
        let motion = self.simulation.motion(boat);
        let half_beam_m = self.boats[boat].parameters.hull.beam_m / 2.0;
        let off_spine_m = self.off_spine_m(boat, position_m);
        let outward = self.outward(boat, position_m);
        let gap_m = off_spine_m.length() - half_beam_m;
        let turned = Rotation::new(motion.angle_rad).transform_vector(outward);
        (position_m - gap_m * turned, gap_m)
    }

    /// Away from a boat's middle line toward a place, in the boat's own frame.
    fn outward(&self, boat: usize, position_m: Vector) -> Vector {
        self.off_spine_m(boat, position_m).normalize_or(Vector::Y)
    }

    fn off_spine_m(&self, boat: usize, position_m: Vector) -> Vector {
        let hull = self.boats[boat].parameters.hull;
        let motion = self.simulation.motion(boat);
        let local_m = Rotation::new(-motion.angle_rad)
            .transform_vector(self.offset_m(motion.position_m, position_m));
        let half_m = (hull.length_m - hull.beam_m) / 2.0;
        local_m - Vector::new(local_m.x.clamp(-half_m, half_m), 0.0)
    }

    pub fn offset_m(&self, from_m: Vector, to_m: Vector) -> Vector {
        Vector::from(
            self.world
                .minimum_image_displacement_m((to_m - from_m).into()),
        )
    }

    /// Where the water gets deeper within `reach_m`.
    fn towards_deeper(&self, place_m: Vector, reach_m: f64) -> Vector {
        (0..8)
            .map(|eighth| {
                let way = eighth_of_a_turn(eighth);
                f64::from(self.depth_m(place_m + reach_m * way)) * way
            })
            .sum()
    }

    fn depth_m(&self, place_m: Vector) -> f32 {
        procedural_water_depth_m(
            self.world,
            MATCH_SEED,
            self.tick as f64 * DT_SECONDS,
            place_m.as_vec2(),
        )
    }

    fn launch(
        &mut self,
        crew: Crew,
        hold: Vec<Goods>,
        position_m: Vector,
        velocity_m_s: Vector,
        forward: Vector,
    ) {
        let parameters = boat_parameters();
        let position_m = Vector::from(self.world.wrap_position_m(position_m.into()));
        let angle_rad = libm::atan2(forward.y, forward.x);
        let id = self.new_id();
        self.boats.push(Boat {
            id,
            parameters,
            crew,
            hold,
            lost_kg: 0.0,
            water_kg: 0.0,
            struck_m: Vector::ZERO,
            rammed_by: None,
            sail_n: Vector::ZERO,
            environment: Environment::default(),
            lift: None,
            hook: None,
            idle_from: 0,
            moved_at: self.tick,
            slack_ticks: 0,
            rowing: false,
            pushing: false,
            vain_ticks: 0,
        });
        self.simulation.add_boat(
            parameters,
            BoatMotion {
                position_m,
                velocity_m_s,
                angle_rad,
                angular_velocity_rad_s: 0.0,
                sail_angle_rad: 0.0,
                sail_angular_velocity_rad_s: 0.0,
                rudder_angle_rad: 0.0,
                rudder_angular_velocity_rad_s: 0.0,
            },
        );
        let boat = self.boats.len() - 1;
        self.boats[boat].environment = self.environment(boat, self.simulation.motion(boat));
        self.trim(boat);
    }

    pub fn put_adrift(&mut self, goods: Goods, position_m: Vector) {
        // Casks are tighter than crates. Compromise: real ones float for days, but
        // then nothing would hurry the player or clear the sea.
        let soaking_minutes = match goods {
            Goods::Barrel => 7.0 + 2.0 * self.random.chance(),
            Goods::Crate => 5.0 + 2.0 * self.random.chance(),
        };
        let id = self.new_id();
        let heading_rad = std::f64::consts::TAU * self.random.chance();
        self.cargo.push(Cargo {
            id,
            goods,
            heading_rad,
            roll_rad: 0.0,
            sea: self.sample(position_m).sea,
            soaked: 0.0,
            sunk_m: 0.0,
            thrown_m: Vector::ZERO,
            lands_at: 0,
            soaking_seconds: 60.0 * soaking_minutes,
            place_m: Vector::from(self.world.wrap_position_m(position_m.into())),
            drift_m_s: Vector::ZERO,
            way_m_s: Vector::ZERO,
            spin_rad_s: 0.0,
        });
        self.look_up_drift(self.cargo.len() - 1);
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

impl Cargo {
    fn float(&mut self, world: WorldGeometry, seconds: f64) {
        /// How long a piece turns after a hull has brushed it.
        const SPIN_SECONDS: f64 = 2.0;
        /// Slow enough to be seen going.
        const SINKING_M_S: f64 = 0.4;
        self.place_m = Vector::from(
            world
                .wrap_position_m((self.place_m + (self.drift_m_s + self.way_m_s) * seconds).into()),
        );
        let along = Vector::from_angle(self.heading_rad);
        self.roll_rad += self.way_m_s.dot(along.perp()) / (self.goods.size_m()[1] / 2.0) * seconds;
        self.heading_rad += self.spin_rad_s * seconds;
        self.spin_rad_s *= libm::exp(-seconds / SPIN_SECONDS);
        // The drag slows the piece and as much water again that moves with it.
        let speed_m_s = self.way_m_s.length();
        if speed_m_s > 0.0 {
            let slowing = self.drag_n(speed_m_s) / (2.0 * self.goods.mass_kg()) * seconds;
            self.way_m_s *= 1.0 / (1.0 + slowing / speed_m_s);
        }
        self.soaked = (self.soaked + seconds / self.soaking_seconds).min(1.0);
        if self.soaked == 1.0 {
            self.sunk_m += SINKING_M_S * seconds;
        }
    }
}

/// SplitMix64.
#[derive(Clone, Copy, Debug)]
struct Random(u64);

impl Random {
    /// From 0 up to 1.
    fn chance(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((bits ^ (bits >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Anywhere in a disc of radius 1, evenly.
    fn in_disc(&mut self) -> Vector {
        Vector::from_angle(std::f64::consts::TAU * self.chance()) * self.chance().sqrt()
    }
}

fn eighth_of_a_turn(eighth: u8) -> Vector {
    Vector::from_angle(f64::from(eighth) * std::f64::consts::FRAC_PI_4)
}

/// What the wind does to the sail.
fn sail_n(parameters: BoatParameters, motion: BoatMotion, environment: Environment) -> Vector {
    sail_foil_samples(parameters)
        .into_iter()
        .map(|(_, area_m2)| {
            flat_plate_force(
                apparent_flow(environment.true_wind_velocity_m_s, motion.velocity_m_s),
                motion.angle_rad + motion.sail_angle_rad,
                parameters.air_density_kg_m3,
                area_m2,
                parameters.sail_base_drag_coefficient,
            )
        })
        .sum()
}

/// The turn from one direction to another, counterclockwise.
fn angle_between(from: Vector, to: Vector) -> f64 {
    libm::atan2(from.perp_dot(to), from.dot(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn start(tick: u64, x_m: f64, y_m: f64) -> Start {
        Start {
            tick,
            near_m: [x_m, y_m],
            luck: 7,
        }
    }

    /// Deep water in a wind of 6 to 8 m/s, and in one of 12 m/s.
    const BREEZE: Start = start(2_566_944_000, -25_397.0, -5_835.0);
    const STRONG_WIND: Start = start(2_229_066_000, 29.0, 9_972.0);

    /// The player's boat lying still with so many crates.
    fn stowed(start: Start, crates: usize) -> (Run, usize) {
        let mut run = Run::new(start, 0);
        run.boats[0].hold = vec![Goods::Crate; crates];
        run.trim(0);
        (run, 0)
    }

    fn lie_still(run: &mut Run, seconds: u64) {
        for _ in 0..seconds * TICKS_PER_SECOND {
            run.step(MotionIntent::default());
        }
    }

    fn ahead() -> MotionIntent {
        MotionIntent {
            forward: 1.0,
            turn: 0.0,
        }
    }

    #[test]
    fn a_laden_boat_stays_dry_and_keeps_its_cargo_in_a_strong_wind() {
        let (mut run, boat) = stowed(STRONG_WIND, 6);
        for _ in 0..60 * TICKS_PER_SECOND {
            run.step(ahead());
        }
        assert_eq!(run.boats[boat].hold.len(), 6);
        assert_eq!(run.boats[boat].lost_kg, 0.0);
    }

    #[test]
    fn a_crew_rows_straight_to_windward_and_leaves_the_rest_to_the_sail() {
        let rowed = |off_wind_rad: f64| {
            let mut run = Run::new(BREEZE, 0);
            let wind_m_s = run.boats[0].environment.true_wind_velocity_m_s;
            let forward = Rotation::new(off_wind_rad).transform_vector(-wind_m_s.normalize());
            run.launch(
                Crew::Player,
                Vec::new(),
                run.middle_m + Vector::new(30.0, 0.0),
                Vector::ZERO,
                forward,
            );
            let from_m = run.motion(1).position_m;
            let mut ticks = 0;
            for _ in 0..40 * TICKS_PER_SECOND {
                let heading = Vector::from_angle(run.motion(1).angle_rad);
                let mut intent = ahead();
                intent.turn = angle_between(heading, forward).clamp(-1.0, 1.0);
                run.step(intent);
                ticks += u64::from(run.boats[1].rowing);
            }
            let made_good_m = run.offset_m(from_m, run.motion(1).position_m).dot(forward);
            (ticks as f64 * DT_SECONDS, made_good_m)
        };
        let (seconds, made_good_m) = rowed(0.0);
        assert!(seconds > 0.0, "never to windward");
        assert!(made_good_m > 3.0, "{made_good_m} m to windward");
        let (seconds, _) = rowed(1.6);
        assert_eq!(seconds, 0.0, "across the wind");
    }

    /// A boat with so many crates that lies still, and an empty one, both after that
    /// rams it amidships.
    fn rammed(crates: usize, speed_m_s: f64) -> (Run, [usize; 2]) {
        let (mut run, prey) = stowed(BREEZE, crates);
        let motion = run.motion(prey);
        let abeam = Vector::from_angle(motion.angle_rad).perp();
        run.launch(
            Crew::Gone(run.tick),
            Vec::new(),
            motion.position_m + 3.5 * abeam,
            -speed_m_s * abeam,
            -abeam,
        );
        for _ in 0..3 * TICKS_PER_SECOND {
            run.step(MotionIntent::default());
            if !run.rams.is_empty() {
                // The blow can last into the next tick.
                run.step(MotionIntent::default());
                return (run, [prey, 1]);
            }
        }
        panic!("they miss each other");
    }

    #[test]
    fn a_ram_costs_the_side_it_hits_far_more_than_the_bow_that_deals_it() {
        let (run, boats) = rammed(4, 3.5);
        let [prey, rammer] = boats.map(|boat| run.boats[boat].lost_kg);
        assert!(prey > 0.1 * HOLD_KG, "{prey} kg");
        assert!(prey > 5.0 * rammer, "{rammer} kg");
        let touch = rammed(4, 0.3).0.boats[0].lost_kg;
        assert!(touch < 0.02 * HOLD_KG, "{touch} kg");
    }

    /// What a boat with so many crates keeps after a ram once water has risen, in steps
    /// of so many seconds, and how much heavier it got.
    fn keeps(crates: usize, step_seconds: f64) -> (usize, f64) {
        let mass_kg = |run: &Run| simulation::total_mass_kg(run.parameters(0));
        let before_kg = mass_kg(&stowed(BREEZE, crates).0);
        let (mut run, [prey, _]) = rammed(crates, 3.5);
        while run.boats[prey].water_kg < run.boats[prey].lost_kg {
            run.flood(prey, step_seconds);
        }
        assert_eq!(run.cargo.len() + run.boats[prey].hold.len(), crates);
        for cargo in &run.cargo {
            let offset_m = run.offset_m(run.motion(1).position_m, cargo.place_m);
            assert!(
                offset_m.length() < 4.0,
                "it floats by the side that was hit"
            );
        }
        (run.boats[prey].hold.len(), mass_kg(&run) - before_kg)
    }

    #[test]
    fn water_makes_a_rammed_boat_heavier_and_throws_cargo_out_only_for_want_of_room() {
        let (left, heavier_kg) = keeps(2, DT_SECONDS);
        assert_eq!(left, 2, "there is room to spare");
        assert!(heavier_kg > 20.0, "{heavier_kg} kg");
        assert!(keeps(6, DT_SECONDS).0 < 6);
    }

    #[test]
    fn water_that_comes_all_at_once_does_the_same() {
        for crates in [2, 6] {
            assert_eq!(keeps(crates, f64::INFINITY), keeps(crates, DT_SECONDS));
        }
    }

    #[test]
    fn water_takes_the_room_of_no_more_cargo_than_it_must() {
        use Goods::{Barrel, Crate};
        for step_seconds in [DT_SECONDS, f64::INFINITY] {
            let left = |lost_kg: f64| {
                let (mut run, boat) = stowed(BREEZE, 0);
                run.boats[boat].hold = vec![Crate, Barrel, Crate, Barrel];
                run.boats[boat].lost_kg = lost_kg;
                while run.boats[boat].water_kg < lost_kg {
                    run.flood(boat, step_seconds);
                }
                run.boats[boat].hold.clone()
            };
            assert_eq!(left(200.0), [Crate, Barrel, Crate, Barrel]);
            assert_eq!(left(230.0), [Crate, Crate, Barrel], "a barrel is enough");
            assert_eq!(left(255.0), [Barrel, Crate, Barrel], "it takes a crate");
            assert_eq!(left(290.0), [Crate, Barrel], "it takes one of each");
        }
    }

    #[test]
    fn a_piece_that_comes_aboard_after_a_blow_finds_no_room_either() {
        for step_seconds in [DT_SECONDS, f64::INFINITY] {
            for lost_kg in [5.0, 60.0] {
                let (mut run, boat) = stowed(BREEZE, 5);
                run.boats[boat].hold.push(Goods::Barrel);
                let abeam = Vector::from_angle(run.motion(boat).angle_rad).perp();
                run.put_adrift(Goods::Crate, run.motion(boat).position_m + 1.2 * abeam);
                while run.boats[boat].lift.is_none() {
                    run.step(MotionIntent::default());
                }
                run.boats[boat].lost_kg = lost_kg;
                while run.boats[boat].water_kg < lost_kg {
                    run.flood(boat, step_seconds);
                }
                lie_still(&mut run, 4);
                let state = &run.boats[boat];
                assert!(state.lift.is_none(), "it is aboard by now");
                let aboard_kg = state.cargo_kg() + state.water_kg;
                assert!(
                    aboard_kg <= HOLD_KG,
                    "{aboard_kg} kg after {lost_kg} kg lost"
                );
            }
        }
    }

    #[test]
    fn a_crew_hauls_in_only_what_still_fits() {
        let hauls = |lost_kg: f64| {
            let (mut run, boat) = stowed(BREEZE, 1);
            run.boats[boat].lost_kg = lost_kg;
            let motion = run.motion(boat);
            let abeam = Vector::from_angle(motion.angle_rad).perp();
            run.put_adrift(Goods::Crate, motion.position_m + 2.5 * abeam);
            lie_still(&mut run, 10);
            run.boats[boat].hold.len()
        };
        assert_eq!(hauls(275.0), 2);
        assert_eq!(hauls(285.0), 1);
    }

    #[test]
    fn what_a_boat_carried_floats_where_it_went_down() {
        let (mut run, boat) = stowed(BREEZE, 3);
        run.boats[boat].lost_kg = HOLD_KG;
        run.step(MotionIntent::default());
        let cargo_kg = 3.0 * Goods::Crate.mass_kg();
        let sunk = true;
        assert_eq!(run.end, Some(End { sunk, cargo_kg }));
        assert_eq!(run.cargo.len(), 3);
        for cargo in &run.cargo {
            assert!(run.offset_m(run.middle_m, cargo.place_m).length() < 4.0);
        }
    }

    #[test]
    fn a_captain_fetches_the_piece_in_sight() {
        let mut run = Run::new(BREEZE, 0);
        let wind_m_s = run.boats[0].environment.true_wind_velocity_m_s;
        let across = wind_m_s.normalize().perp();
        let from_m = run.middle_m + 60.0 * across;
        run.captains = 1;
        run.send_captain(from_m);
        run.boats[1].hold.clear();
        run.trim(1);
        run.put_adrift(Goods::Crate, from_m + 20.0 * across);
        for _ in 0..90 {
            lie_still(&mut run, 1);
            if !run.boats[1].hold.is_empty() {
                return;
            }
        }
        panic!("the piece is still adrift");
    }

    /// What a bold captain makes of a crate, or of a laden boat, 15 m away.
    fn wants(start: Start, boat: bool) -> Doing {
        let (mut run, _) = stowed(start, if boat { 4 } else { 0 });
        let mut place_m = run.middle_m;
        if !boat {
            place_m += Vector::new(80.0, 0.0);
            run.put_adrift(Goods::Crate, place_m);
        }
        run.send_captain(place_m + Vector::new(15.0, 0.0));
        run.boats[1].hold.clear();
        let Crew::Captain(captain) = &mut run.boats[1].crew else {
            unreachable!()
        };
        captain.boldness = 1.5;
        lie_still(&mut run, 3);
        match run.boats[1].crew {
            Crew::Captain(captain) => captain.doing,
            _ => unreachable!(),
        }
    }

    #[test]
    fn by_night_captains_find_boats_by_their_lanterns_but_not_the_cargo_adrift() {
        let night = Start {
            tick: BREEZE.tick + 12 * 3_600 * TICKS_PER_SECOND,
            ..BREEZE
        };
        assert!(matches!(wants(BREEZE, false), Doing::Fetch(_)));
        assert!(matches!(wants(BREEZE, true), Doing::Hunt(_)));
        assert_eq!(wants(night, false), Doing::Cross);
        assert!(matches!(wants(night, true), Doing::Hunt(_)));
    }

    #[test]
    fn a_captain_who_has_rammed_a_boat_comes_clear_of_it() {
        let (mut run, prey) = stowed(BREEZE, 4);
        let motion = run.motion(prey);
        let abeam = Vector::from_angle(motion.angle_rad).perp();
        run.send_captain(motion.position_m + 15.0 * abeam);
        let Crew::Captain(captain) = &mut run.boats[1].crew else {
            unreachable!()
        };
        captain.boldness = 1.5;
        for _ in 0..60 * TICKS_PER_SECOND {
            run.step(MotionIntent::default());
            if !run.rams.is_empty() {
                break;
            }
        }
        assert!(!run.rams.is_empty(), "no ram");
        for _ in 0..15 {
            lie_still(&mut run, 1);
            let apart_m = run.offset_m(run.motion(0).position_m, run.motion(1).position_m);
            if apart_m.length() > 5.0 {
                return;
            }
        }
        panic!("they still lie together");
    }

    #[test]
    fn a_captain_going_home_sails_on_while_the_player_follows() {
        let mut run = Run::new(BREEZE, 0);
        run.go_home();
        let from_m = run.motion(0).position_m;
        for _ in 0..5 {
            for _ in 0..60 {
                lie_still(&mut run, 1);
                run.middle_m = run.motion(0).position_m;
            }
        }
        let away_m = run.offset_m(from_m, run.motion(0).position_m).length();
        assert!(away_m > 350.0, "{away_m} m away after five minutes");
    }

    #[test]
    fn a_wreck_that_has_gone_from_sight_is_gone() {
        let (mut run, boat) = stowed(BREEZE, 1);
        run.boats[boat].lost_kg = HOLD_KG;
        for _ in 0..8 * TICKS_PER_SECOND {
            run.step(MotionIntent::default());
            for wreck in &run.boats {
                let sunk_for_s = wreck.sunk_for(run.tick).unwrap();
                assert!(
                    sunk_for_s < FOUNDERING_SECONDS,
                    "still there after {sunk_for_s} s"
                );
            }
        }
        assert!(run.boats.is_empty());
    }

    #[test]
    fn captains_arrive_with_room_for_more() {
        for luck in 0..8 {
            let mut run = Run::new(Start { luck, ..BREEZE }, CAPTAINS);
            // By then each has looked around.
            lie_still(&mut run, 3);
            for boat in &run.boats {
                if let Crew::Captain(captain) = boat.crew {
                    assert_ne!(
                        captain.doing,
                        Doing::Home,
                        "luck {luck}: {} kg",
                        boat.cargo_kg()
                    );
                }
            }
        }
    }
}
