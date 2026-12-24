//! A salvage run: laden boats cross a stretch of sea, and what goes wrong for them
//! leaves cargo adrift. The player's crew hauls in what it sails up to.

use std::collections::HashMap;

use physics::prelude::{Rotation, Vector};
use simulation::{
    BoatMotion, BoatParameters, DT_SECONDS, Environment, HullContact, HullLoad, HullParameters,
    MotionIntent, SharedSimulation, SurfaceTargets, TICKS_PER_SECOND, WorldGeometry, apparent_flow,
    flat_plate_force, hull_outline_m, sail_foil_samples, sinkage_m,
};

use crate::{
    SAFE_COLLISION_IMPULSE_N_S, SeaComponents, WorldEnvironment, dinghy_parameters, hull_damage,
    procedural_boat_environment, procedural_water_depth_m, procedural_world_environment,
    sailor_targets, sea_orbital_displacement_m, surface_drift_m_s,
};

/// The load that would sink a boat. Compromise: a dinghy's sides hold over a ton
/// out of flat water, but one laden to a third of that dips its rail in the
/// first wave.
pub const BUOYANCY_KG: f64 = 400.0;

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

/// How often a piece of cargo looks up the wind and water it drifts in.
const DRIFT_TICKS: u64 = TICKS_PER_SECOND / 2;
/// How deep a soaked piece has gone when it is forgotten.
pub const SUNK_M: f64 = 2.5;

const GRAVITY_M_S2: f64 = 9.81;
/// The rail of an empty boat above the water, as drawn.
const FREEBOARD_M: f64 = 0.31;
/// The pieces that lie below the rail. Those on top of them can go overboard.
pub const PIECES_BELOW_RAIL: usize = 4;
/// Wet wood on wet wood.
const DECK_FRICTION: f64 = 0.3;
/// How far a piece slides before it is over the side.
const TO_THE_SIDE_M: f64 = 0.5;
/// The hole that a blow leaves which would destroy the hull. Compromise: chosen so
/// that an empty boat with a middling hole stays afloat for a minute or more.
const HOLE_M2: f64 = 0.006;
/// A bucket of 7 l every ten seconds.
const BAILING_KG_S: f64 = 0.7;

/// How many boats are under way in the area at once, and how far from its
/// middle they come and go.
const TRAFFIC: usize = 4;
const AREA_M: f64 = 130.0;
const UNSEEN_M: f64 = 50.0;
/// How often a boat that isn't the player's looks up its wind and water.
/// Compromise: it feels the waves in steps of a tenth of a second.
const LOOK_UP_TICKS: u64 = 6;
/// How long a boat that went down is kept, for the picture.
const WRECK_SECONDS: f64 = 10.0;

/// Where, when and with what luck a run begins. These are causes only, so
/// after a change to the world or the rules other accidents happen there, or none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub tick: u64,
    /// The middle of the area.
    pub middle_m: [f64; 2],
    /// Who sails there with what until the player comes.
    pub luck: u64,
}

const fn start(tick: u64, x_m: f64, y_m: f64, luck: u64) -> Start {
    Start {
        tick,
        middle_m: [x_m, y_m],
        luck,
    }
}

/// All starts share a world, so that its open-water map is worked out once.
pub const MATCH_SEED: u64 = 3;

/// Stretches of sea where something has gone wrong by the time the player comes,
/// found by `examples/salvage_starts.rs`.
pub const STARTS: [Start; 38] = [
    start(1_113_048_000, 11_593.0, -1_769.0, 16_377),
    start(823_176_000, -2_316.0, -8_153.0, 41_916),
    start(481_032_000, -5_462.0, 10_014.0, 91_102),
    start(1_818_720_000, -3_290.0, -1_759.0, 142_744),
    start(285_336_000, -5_062.0, -1_761.0, 202_673),
    start(1_254_744_000, -8_994.0, 14_484.0, 203_649),
    start(1_734_696_000, 11_385.0, -4_521.0, 282_087),
    start(1_474_848_000, 27_841.0, -7_936.0, 292_960),
    start(1_648_512_000, -18_416.0, -1_964.0, 304_523),
    start(1_842_480_000, 21_238.0, -7_006.0, 310_224),
    start(295_488_000, -16_516.0, 1_409.0, 314_354),
    start(277_992_000, 30_188.0, -3_572.0, 323_888),
    start(1_662_984_000, 21_222.0, -9_871.0, 367_113),
    start(1_364_472_000, -5_187.0, -7_762.0, 386_591),
    start(228_744_000, -526.0, 5_560.0, 400_392),
    start(317_952_000, -19_905.0, 9_550.0, 409_157),
    start(1_739_664_000, 27_210.0, 6_570.0, 664_374),
    start(1_758_024_000, -6_209.0, -7_397.0, 688_701),
    start(754_488_000, 28_861.0, -3_602.0, 708_170),
    start(231_552_000, 25_316.0, 6_206.0, 817_823),
    start(1_843_560_000, 27_563.0, -8_160.0, 856_214),
    start(725_760_000, -2_350.0, 3_193.0, 893_424),
    start(1_702_944_000, -30_054.0, -3_430.0, 980_753),
    start(1_824_120_000, -7_903.0, 9_566.0, 999_262),
    start(956_664_000, 21_683.0, -8_565.0, 1_089_461),
    start(655_344_000, 20_119.0, -6_834.0, 1_186_936),
    start(234_792_000, -25_046.0, 6_072.0, 1_377_395),
    start(877_824_000, -29_843.0, 2_411.0, 1_382_785),
    start(1_117_152_000, 29_099.0, 5_483.0, 1_470_271),
    start(1_607_256_000, -11_268.0, 2_937.0, 1_524_122),
    start(642_168_000, 5_942.0, -3_775.0, 1_545_355),
    start(1_719_360_000, 20_262.0, -5_203.0, 1_775_704),
    start(147_744_000, 26_072.0, 7_031.0, 1_981_424),
    start(1_097_280_000, 12_358.0, -4_658.0, 2_021_205),
    start(1_606_176_000, -6_480.0, 8_287.0, 2_072_772),
    start(24_624_000, 11_360.0, -4_648.0, 2_167_270),
    start(447_768_000, -28_999.0, -1_111.0, 2_263_388),
    start(1_548_288_000, 11_153.0, -4_327.0, 2_311_967),
];

/// The place in `STARTS` of the next run, any but the `previous` one's. `luck`
/// goes from 0 up to 1.
pub fn next_start(previous: Option<usize>, luck: f64) -> usize {
    let others = STARTS.len() - usize::from(previous.is_some());
    let drawn = (luck * others as f64) as usize;
    drawn + usize::from(previous.is_some_and(|previous| drawn >= previous))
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orders {
    pub intent: MotionIntent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crew {
    Player,
    Skipper(Skipper),
    /// A wreck since a tick.
    Gone(u64),
}

/// Someone sailing cargo across the area. They look ahead now and then, judge the
/// depth by eye, and don't see what their sail hides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skipper {
    pub bound_for_m: Vector,
    /// The water they want under the keel.
    pub margin_m: f64,
    /// The lean, as `Boat::heel`, at which they let the sail go, and whether they
    /// have.
    pub nerve: f64,
    eased: bool,
    heading: Vector,
    /// The side of the wind they beat on: 1 or -1, or 0 when not beating.
    tack: f64,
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
    pub water_kg: f64,
    /// The share of the hull that blows have destroyed.
    pub damage: f64,
    /// The tangent of the angle at which it leans, to port.
    pub heel: f64,
    /// How the loosest piece on top moves over the deck, forward and to port.
    pub slid_m: Vector,
    slid_m_s: Vector,
    environment: Environment,
    pub lift: Option<Lift>,
    hook: Option<Hook>,
    idle_from: u64,
    /// When it last moved.
    moved_at: u64,
}

impl Boat {
    pub fn cargo_kg(&self) -> f64 {
        self.hold.iter().map(|goods| goods.mass_kg()).sum()
    }

    pub fn load_kg(&self) -> f64 {
        self.cargo_kg() + self.water_kg
    }

    /// Whether the crew hauls nothing more, because a crate would sink the boat.
    pub fn full(&self) -> bool {
        self.load_kg() + Goods::Crate.mass_kg() >= BUOYANCY_KG
    }

    fn afloat(&self) -> bool {
        !matches!(self.crew, Crew::Gone(_))
    }

    /// How long ago the boat went down.
    pub fn sunk_for(&self, tick: u64) -> Option<f64> {
        match self.crew {
            Crew::Gone(since) => Some((tick - since) as f64 * DT_SECONDS),
            _ => None,
        }
    }

    /// The torque that rights the boat for each radian it leans: the shift of its
    /// buoyancy, by its waterplane's second moment, less what its weights above the
    /// centre of buoyancy and the water that runs to the low side take away.
    /// Compromise: as for small angles, whatever the angle. No boat capsizes: water
    /// over the rail sinks it instead.
    fn stiffness_n_m(&self) -> f64 {
        /// The waterline is narrower than the rail.
        const WATERLINE_SHARE: f64 = 0.85;
        const HULL_HEIGHT_M: f64 = 0.35;
        const CARGO_HEIGHT_M: f64 = 0.45;
        /// The water aboard that covers the floor, and the floor's share of the
        /// waterplane's second moment.
        const FLOOR_WET_KG: f64 = 40.0;
        const FLOOR_SHARE: f64 = 0.5;
        let outline = hull_outline_m(self.parameters.hull);
        let second_moment_m4 = libm::pow(WATERLINE_SHARE, 3.0) / 12.0
            * (0..outline.len())
                .map(|index| {
                    // The outline runs clockwise.
                    let (b, a) = (outline[index], outline[(index + 1) % outline.len()]);
                    a.perp_dot(b) * (a.y * a.y + a.y * b.y + b.y * b.y)
                })
                .sum::<f64>();
        let wet = (self.water_kg / FLOOR_WET_KG).min(1.0);
        GRAVITY_M_S2
            * (self.parameters.water_density_kg_m3 * second_moment_m4 * (1.0 - FLOOR_SHARE * wet)
                - simulation::total_mass_kg(self.parameters) * HULL_HEIGHT_M
                - self.cargo_kg() * CARGO_HEIGHT_M)
    }
}

/// Where two hulls met, and how hard.
#[derive(Clone, Copy, Debug)]
pub struct Ram {
    pub position_m: Vector,
    pub impulse_n_s: f64,
}

/// A run under way.
pub struct Run {
    world: WorldGeometry,
    /// The middle of the area.
    middle_m: Vector,
    began: u64,
    tick: u64,
    simulation: SharedSimulation,
    /// In the simulation's order.
    boats: Vec<Boat>,
    cargo: Vec<Cargo>,
    /// The impulse of each ram that began on the last tick, by the boats' ids;
    /// none for older contacts.
    contacts: HashMap<(u64, u64), Option<f64>>,
    rams: Vec<Ram>,
    /// The id of the player's boat, once it is there.
    player: Option<u64>,
    finished: bool,
    next_id: u64,
    random: u64,
}

impl Run {
    /// The area of a `start` without the player, who can `join` after `run_ahead`.
    pub fn new(start: Start) -> Self {
        let world = WorldGeometry::default();
        Self {
            world,
            middle_m: start.middle_m.into(),
            began: start.tick,
            tick: start.tick,
            simulation: SharedSimulation::new_with_world_geometry(world),
            boats: Vec::new(),
            cargo: Vec::new(),
            contacts: HashMap::new(),
            rams: Vec::new(),
            player: None,
            finished: false,
            next_id: 0,
            random: start.luck,
        }
    }

    /// Puts the player across the wind from the piece with the most others around
    /// it, or from a boat under way if there is none, near enough to be there at
    /// once and bound for it. From here on `luck` decides who comes with what.
    pub fn join(&mut self, luck: u64) {
        const FROM_PIECE_M: f64 = 18.0;
        self.random = luck;
        let under_way = self
            .boats
            .iter()
            .position(|boat| matches!(boat.crew, Crew::Skipper(_)));
        let piece_m = self
            .find()
            .map(|(piece_m, _)| piece_m)
            .or_else(|| under_way.map(|boat| self.simulation.motion(boat).position_m))
            .unwrap_or(self.middle_m);
        let across = self.wind().perp();
        // Clear of shoals and of other boats.
        let room = |side: &Vector| {
            let place_m = piece_m + FROM_PIECE_M * *side;
            self.boats
                .iter()
                .enumerate()
                .map(|(boat, _)| {
                    self.offset_m(place_m, self.simulation.motion(boat).position_m)
                        .length()
                        / 25.0
                })
                .fold(f64::from(self.depth_m(place_m)) / 1.5, f64::min)
        };
        let side = if room(&-across) > room(&across) {
            -across
        } else {
            across
        };
        self.launch(
            Crew::Player,
            Vec::new(),
            piece_m + FROM_PIECE_M * side,
            Vector::ZERO,
            -side,
        );
        self.player = self.boats.last().map(|boat| boat.id);
        // Otherwise the same start would go the same way for everybody.
        for boat in 0..self.boats.len() {
            let (margin_m, nerve) = self.temper();
            if let Crew::Skipper(skipper) = &mut self.boats[boat].crew {
                skipper.margin_m = margin_m;
                skipper.nerve = nerve;
            }
        }
    }

    /// Lives through the time before the player comes, one tick with each call and
    /// until this gives true: until a few pieces are adrift together, or for as
    /// long as that may take.
    pub fn run_ahead(&mut self) -> bool {
        const AT_LEAST_TICKS: u64 = 30 * TICKS_PER_SECOND;
        const AT_MOST_TICKS: u64 = 90 * TICKS_PER_SECOND;
        const ENOUGH: usize = 3;
        let ticks = self.tick - self.began;
        if ticks >= AT_MOST_TICKS
            || ticks >= AT_LEAST_TICKS
                && ticks.is_multiple_of(TICKS_PER_SECOND)
                && self.find().is_some_and(|(_, together)| together >= ENOUGH)
        {
            return true;
        }
        self.step(Orders::default());
        false
    }

    /// The piece in safe water with the most others around it, and how many float
    /// there together.
    pub fn find(&self) -> Option<(Vector, usize)> {
        const AROUND_M: f64 = 40.0;
        const FRESH: f64 = 0.6;
        self.cargo
            .iter()
            .filter(|cargo| cargo.soaked < FRESH && self.depth_m(cargo.place_m) > 1.2)
            .map(|cargo| {
                let together = self
                    .cargo
                    .iter()
                    .filter(|other| self.offset_m(cargo.place_m, other.place_m).length() < AROUND_M)
                    .count();
                (cargo.place_m, together)
            })
            .max_by_key(|&(_, together)| together)
    }

    pub fn player(&self) -> Option<usize> {
        self.boats
            .iter()
            .position(|boat| Some(boat.id) == self.player)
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

    /// Ends the run with what is aboard or on its way there.
    pub fn finish(&mut self) {
        self.finished = true;
        if let Some(player) = self.player()
            && let Some(lift) = self.boats[player].lift.take()
        {
            self.boats[player].hold.push(lift.cargo.goods);
            self.trim(player);
        }
    }

    /// Whether the player's boat is lost.
    pub fn lost(&self) -> bool {
        self.player()
            .is_some_and(|player| !self.boats[player].afloat())
    }

    /// Whether the player's boat sits on the ground and hardly moves.
    pub fn aground(&self) -> bool {
        self.player()
            .is_some_and(|player| self.sits_aground(player, 4 * TICKS_PER_SECOND))
    }

    /// Whether the boat has sat on the ground for so long.
    fn sits_aground(&self, boat: usize, ticks: u64) -> bool {
        let Boat {
            environment,
            moved_at,
            ..
        } = self.boats[boat];
        environment.water_depth_m < self.simulation.parameters(boat).draft_m
            && self.tick >= moved_at + ticks
    }

    pub fn over(&self) -> bool {
        self.finished || self.lost()
    }

    /// Advances one tick. After the run's end the sea goes on, but nobody
    /// collects.
    pub fn step(&mut self, player: Orders) {
        let count = self.boats.len();
        let mut environments = Vec::with_capacity(count);
        let mut targets = Vec::with_capacity(count);
        let mut hull_loads = Vec::with_capacity(count);
        let mut motions = Vec::with_capacity(count);
        for boat in 0..count {
            let motion = self.simulation.motion(boat);
            if self.boats[boat].crew == Crew::Player
                || (self.tick + self.boats[boat].id).is_multiple_of(LOOK_UP_TICKS)
            {
                self.boats[boat].environment = self.environment(motion);
            }
            if motion.velocity_m_s.length() > 0.3 {
                self.boats[boat].moved_at = self.tick;
            }
            let environment = self.boats[boat].environment;
            if self.boats[boat].crew == Crew::Player {
                self.lift_board(boat, environment.water_depth_m);
            }
            let intent = match self.boats[boat].crew {
                Crew::Player => Some(player.intent),
                Crew::Skipper(mut skipper) => {
                    let intent = self.skippers_intent(&mut skipper, boat, motion);
                    self.boats[boat].crew = Crew::Skipper(skipper);
                    Some(intent)
                }
                Crew::Gone(_) => None,
            };
            targets.push(intent.map(|intent| self.targets(boat, motion, intent)));
            hull_loads.push(self.haul(boat, motion, environment));
            environments.push(environment);
            motions.push(motion);
        }
        let contacts =
            self.simulation
                .advance_with_hull_loads(&environments, &targets, &hull_loads);
        self.tick += 1;
        self.drift();
        self.fend_off();
        self.hole(&contacts);
        for (boat, before) in motions.into_iter().enumerate() {
            if self.boats[boat].afloat() {
                self.lean(boat, before);
                self.flood(boat);
            }
        }
        self.sink();
        self.direct_traffic();
        if let Some(player) = self.player()
            && !self.over()
        {
            self.tend_line(player);
        }
    }

    /// Leans the boat under its sail and slides what lies loose on top of its
    /// cargo.
    fn lean(&mut self, boat: usize, before: BoatMotion) {
        /// The sail's middle above the water, a third up its luff, and the keel's
        /// below it.
        const LEVER_M: f64 = 2.3 + 0.3;
        /// A sailor who sits out, 0.7 m to windward of the middle.
        const SITTING_OUT_N_M: f64 = 75.0 * GRAVITY_M_S2 * 0.7;
        const LEANING_SECONDS: f64 = 0.5;
        let motion = self.simulation.motion(boat);
        let parameters = self.simulation.parameters(boat);
        let environment = self.boats[boat].environment;
        let port = Vector::from_angle(motion.angle_rad).perp();
        let sail_n: Vector = sail_foil_samples(parameters)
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
            .sum();
        let side_n_m = sail_n.dot(port) * LEVER_M;
        let heeling_n_m = side_n_m.signum() * (side_n_m.abs() - SITTING_OUT_N_M).max(0.0);
        // Compromise: chosen. Cargo and water can take all of its stability, and
        // then a real boat would fall over; this one goes on leaning with the wind.
        let stiffness_n_m = self.boats[boat].stiffness_n_m().max(300.0);
        let state = &mut self.boats[boat];
        let settled = (heeling_n_m / stiffness_n_m).clamp(-1.0, 1.0);
        state.heel += (settled - state.heel) * DT_SECONDS / LEANING_SECONDS;

        // What lies on the deck is pulled down its slope, which is the waves' and
        // the boat's own, and stays behind when the boat is stopped.
        let hull_m_s2 = (motion.velocity_m_s - before.velocity_m_s) / DT_SECONDS;
        let pull_m_s2 = Rotation::new(-motion.angle_rad)
            .transform_vector(environment.wave_acceleration_m_s2 - hull_m_s2)
            + Vector::new(0.0, GRAVITY_M_S2 * state.heel);
        let friction_m_s2 = DECK_FRICTION * GRAVITY_M_S2;
        let slipping_m_s = state.slid_m_s + pull_m_s2 * DT_SECONDS;
        state.slid_m_s = slipping_m_s - slipping_m_s.clamp_length_max(friction_m_s2 * DT_SECONDS);
        state.slid_m += state.slid_m_s * DT_SECONDS;
        if state.slid_m_s == Vector::ZERO {
            // The crew shoves it back.
            state.slid_m *= 1.0 - DT_SECONDS / 3.0;
        }
        if state.hold.len() <= PIECES_BELOW_RAIL {
            state.slid_m = Vector::ZERO;
            state.slid_m_s = Vector::ZERO;
        } else if state.slid_m.length() > TO_THE_SIDE_M {
            let side = state.slid_m.y.signum();
            state.slid_m = Vector::ZERO;
            state.slid_m_s = Vector::ZERO;
            self.throw_out(boat, side);
        }
    }

    fn throw_out(&mut self, boat: usize, side: f64) {
        /// How far from the rail a piece lands.
        const REACH_M: f64 = 0.8;
        let Some(goods) = self.boats[boat].hold.pop() else {
            return;
        };
        let motion = self.simulation.motion(boat);
        let half_beam_m = self.boats[boat].parameters.hull.beam_m / 2.0;
        let along = Vector::from_angle(motion.angle_rad);
        self.put_adrift(
            goods,
            motion.position_m + side * (half_beam_m + REACH_M) * along.perp(),
        );
        if let Some(cargo) = self.cargo.last_mut() {
            cargo.thrown_m = side * (half_beam_m + REACH_M) * along.perp();
            cargo.lands_at = self.tick + THROW_TICKS;
        }
        self.boats[boat].idle_from = self.tick + 4 * TICKS_PER_SECOND;
        self.trim(boat);
    }

    /// Water comes in over a rail that dips and through holes; the crew bails.
    fn flood(&mut self, boat: usize) {
        /// How much of the rail dips at once.
        const RAIL_M: f64 = 2.0;
        const DISCHARGE: f64 = 0.6;
        const HEAD_M: f64 = 0.2;
        let state = &mut self.boats[boat];
        let density = state.parameters.water_density_kg_m3;
        let head_m = state.parameters.hull.beam_m / 2.0 * state.heel.abs()
            + sinkage_m(state.parameters, state.load_kg())
            - FREEBOARD_M;
        let falling = (2.0 * GRAVITY_M_S2).sqrt();
        let over_m3_s = 2.0 / 3.0 * DISCHARGE * falling * RAIL_M * libm::pow(head_m.max(0.0), 1.5);
        let through_m3_s = DISCHARGE * falling * HEAD_M.sqrt() * HOLE_M2 * state.damage;
        let before_kg = state.water_kg;
        state.water_kg = (before_kg
            + (density * (over_m3_s + through_m3_s) - BAILING_KG_S) * DT_SECONDS)
            .max(0.0);
        if self.boats[boat].water_kg != before_kg {
            self.trim(boat);
        }
        // To stay afloat, the skippers throw cargo out.
        if matches!(self.boats[boat].crew, Crew::Skipper(_))
            && self.boats[boat].water_kg > 60.0
            && self.tick >= self.boats[boat].idle_from
        {
            self.throw_out(boat, 1.0);
        }
    }

    /// Holes the boats that the step's rams have hit.
    fn hole(&mut self, contacts: &[HullContact]) {
        self.rams.clear();
        let mut under_way = HashMap::with_capacity(contacts.len());
        for contact in contacts {
            let sides = [
                (contact.first_boat, contact.first_contact_local_m),
                (contact.second_boat, contact.second_contact_local_m),
            ];
            let pair = (self.boats[sides[0].0].id, self.boats[sides[1].0].id);
            let mut impulse_n_s = contact.impulse_magnitude_n_s;
            // Hulls that meet late in a tick spread the blow over that tick and
            // the next. Both count as one ram, whose safe impulse is spent once.
            let blow = match self.contacts.get(&pair) {
                Some(None) => None,
                Some(Some(first_n_s)) => {
                    impulse_n_s += first_n_s.min(SAFE_COLLISION_IMPULSE_N_S);
                    None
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
                    Some(impulse_n_s)
                }
            };
            if self.contacts.get(&pair) != Some(&None) {
                for (boat, contact_m) in sides {
                    let hull = self.boats[boat].parameters.hull;
                    self.boats[boat].damage += hull_damage(hull, impulse_n_s, contact_m.x) / 100.0;
                }
            }
            under_way.insert(pair, blow);
        }
        self.contacts = under_way;
    }

    /// Boats that carry more than keeps them afloat go down, and their cargo
    /// floats off.
    fn sink(&mut self) {
        for boat in 0..self.boats.len() {
            if !self.boats[boat].afloat() || self.boats[boat].load_kg() < BUOYANCY_KG {
                continue;
            }
            self.boats[boat].crew = Crew::Gone(self.tick);
            self.boats[boat].hook = None;
            let middle_m = self.simulation.motion(boat).position_m;
            let lifted = self.boats[boat].lift.take().map(|lift| lift.cargo.goods);
            let stowed = std::mem::take(&mut self.boats[boat].hold);
            for goods in stowed.into_iter().chain(lifted) {
                let aside_m = Vector::from_angle(std::f64::consts::TAU * self.chance())
                    * (1.0 + 2.0 * self.chance());
                self.put_adrift(goods, middle_m + aside_m);
            }
        }
    }

    /// Lets boats leave that are across, and wrecks that have gone down, and
    /// others come.
    fn direct_traffic(&mut self) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let player_m = self
            .player()
            .map(|player| self.simulation.motion(player).position_m);
        let unseen = |run: &Self, place_m: Vector| {
            player_m.is_none_or(|player_m| run.offset_m(player_m, place_m).length() > UNSEEN_M)
        };
        for boat in (0..self.boats.len()).rev() {
            let position_m = self.simulation.motion(boat).position_m;
            let gone = match self.boats[boat].crew {
                Crew::Player => false,
                Crew::Skipper(skipper) => {
                    let across = self.offset_m(position_m, skipper.bound_for_m).length() < 25.0
                        || self.offset_m(self.middle_m, position_m).length() > AREA_M + 40.0;
                    across && unseen(self, position_m)
                }
                // The player's stays, as the picture does.
                Crew::Gone(since) => {
                    Some(self.boats[boat].id) != self.player
                        && (self.tick - since) as f64 * DT_SECONDS > WRECK_SECONDS
                }
            };
            if gone {
                self.simulation.remove_boat(boat);
                self.boats.remove(boat);
            }
        }
        let under_way = self
            .boats
            .iter()
            .filter(|boat| match boat.crew {
                Crew::Skipper(_) => self.tick < boat.moved_at + 60 * TICKS_PER_SECOND,
                _ => false,
            })
            .count();
        if under_way >= TRAFFIC || self.boats.len() > TRAFFIC + 3 {
            return;
        }
        let middle_m = self.middle_m;
        let from = Vector::from_angle(std::f64::consts::TAU * self.chance());
        let to = -Rotation::new(2.0 * (self.chance() - 0.5)).transform_vector(from);
        let (from_m, to_m) = (middle_m + AREA_M * from, middle_m + AREA_M * to);
        // The first ones are already on their way.
        let from_m = if self.tick < self.began + 10 * TICKS_PER_SECOND {
            from_m.lerp(to_m, 0.7 * self.chance())
        } else {
            from_m
        };
        let clear = (0..self.boats.len()).all(|boat| {
            self.offset_m(self.simulation.motion(boat).position_m, from_m)
                .length()
                > 20.0
        });
        if !clear || !unseen(self, from_m) || self.depth_m(from_m) < 1.5 || self.depth_m(to_m) < 1.5
        {
            return;
        }
        let laden_kg = 160.0 + 200.0 * self.chance();
        let mut hold = Vec::new();
        while hold
            .iter()
            .map(|goods: &Goods| goods.mass_kg())
            .sum::<f64>()
            < laden_kg - 30.0
        {
            hold.push(self.goods());
        }
        let (margin_m, nerve) = self.temper();
        let skipper = Skipper {
            bound_for_m: to_m,
            margin_m,
            nerve,
            eased: false,
            heading: -from,
            tack: 0.0,
        };
        self.launch(Crew::Skipper(skipper), hold, from_m, Vector::ZERO, -from);
    }

    /// How careful a skipper is: the `Skipper`'s margin and nerve.
    fn temper(&mut self) -> (f64, f64) {
        (0.6 * self.chance() - 0.1, 0.12 + 0.3 * self.chance())
    }

    fn goods(&mut self) -> Goods {
        if self.chance() < 0.6 {
            Goods::Barrel
        } else {
            Goods::Crate
        }
    }

    fn skippers_intent(
        &mut self,
        skipper: &mut Skipper,
        boat: usize,
        motion: BoatMotion,
    ) -> MotionIntent {
        const LOOKOUT_TICKS: u64 = 90;
        const STUCK_TICKS: u64 = 15 * TICKS_PER_SECOND;
        if self.sits_aground(boat, STUCK_TICKS) && self.tick >= self.boats[boat].idle_from {
            // A lighter boat floats off.
            self.throw_out(boat, 1.0);
        }
        if (self.tick + 17 * self.boats[boat].id).is_multiple_of(LOOKOUT_TICKS) {
            skipper.eased = self.boats[boat].heel.abs() > skipper.nerve;
            let wind_m_s = self.boats[boat].environment.true_wind_velocity_m_s;
            let bearing = self
                .offset_m(motion.position_m, skipper.bound_for_m)
                .normalize_or(Vector::X);
            let course = skipper.course(bearing, wind_m_s);
            skipper.heading = self.clear_course(skipper, boat, motion, course, wind_m_s);
        }
        let turn_rad = angle_between(Vector::from_angle(motion.angle_rad), skipper.heading);
        if skipper.eased {
            return MotionIntent::default();
        }
        MotionIntent {
            forward: 1.0,
            turn: (2.0 * turn_rad).clamp(-1.0, 1.0),
        }
    }

    /// The nearest direction to `course` that looks clear of shallows and boats.
    fn clear_course(
        &self,
        skipper: &Skipper,
        boat: usize,
        motion: BoatMotion,
        course: Vector,
        wind_m_s: Vector,
    ) -> Vector {
        let wanted_m = self.simulation.parameters(boat).draft_m + skipper.margin_m;
        let lee = wind_m_s.normalize_or(Vector::X);
        let clear = |course: &Vector| {
            let deep = [6.0, 13.0, 22.0].iter().all(|&ahead_m| {
                f64::from(self.depth_m(motion.position_m + ahead_m * *course)) > wanted_m
            });
            let free = (0..self.boats.len())
                .filter(|&other| other != boat)
                .all(|other| {
                    let offset_m =
                        self.offset_m(motion.position_m, self.simulation.motion(other).position_m);
                    let hidden =
                        offset_m.length() > 5.0 && offset_m.normalize_or(-lee).dot(lee) > 0.6;
                    let ahead_m = offset_m.dot(*course);
                    hidden
                        || !(0.0..15.0).contains(&ahead_m)
                        || course.perp_dot(offset_m).abs() > 3.5
                });
            deep && free
        };
        [0.0, 0.5, -0.5, 1.0, -1.0, 1.6, -1.6, 2.4, -2.4]
            .into_iter()
            .map(|aside_rad| Rotation::new(aside_rad).transform_vector(course))
            .find(clear)
            .unwrap_or(-course)
    }

    /// What the sailor does. Without an order the sheet runs out and the sail
    /// flies, so that the boat stops and stands up. Compromise: this departs from
    /// a match, where the sailor then holds the sail amidships, which would push
    /// a boat that can lean over the hardest.
    fn targets(&self, boat: usize, motion: BoatMotion, intent: MotionIntent) -> SurfaceTargets {
        let parameters = self.simulation.parameters(boat);
        let targets = sailor_targets(parameters, motion, self.boats[boat].environment, intent);
        if intent == MotionIntent::default() {
            SurfaceTargets {
                sheet_target_angle_rad: parameters
                    .max_sail_angle_rad
                    .copysign(motion.sail_angle_rad),
                sail_target_angle_rad: None,
                ..targets
            }
        } else {
            targets
        }
    }

    fn environment(&self, motion: BoatMotion) -> Environment {
        procedural_boat_environment(
            self.world,
            MATCH_SEED,
            self.tick,
            motion.position_m,
            motion.angle_rad,
            dinghy_parameters().hull,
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

    /// Throws the hook at the nearest piece in reach, lifts one that has come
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
        if self.boats[boat].full() || self.tick < self.boats[boat].idle_from {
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

    /// Lifts the board of the player's boat where it would touch the ground, so
    /// that the boat slides on, but also sideways, over shoals that hold the
    /// skippers' boats with their fixed keels.
    /// Compromise: the rudder keeps its grip.
    fn lift_board(&mut self, boat: usize, water_depth_m: f64) {
        /// What the hull alone draws, as drawn.
        const HULL_DRAFT_M: f64 = 0.19;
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
        let Boat { parameters, .. } = self.boats[boat];
        self.simulation
            .set_load(boat, parameters, self.boats[boat].load_kg());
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

    fn depth_m(&self, place_m: Vector) -> f32 {
        procedural_water_depth_m(
            self.world,
            MATCH_SEED,
            self.tick as f64 * DT_SECONDS,
            place_m.as_vec2(),
        )
    }

    /// Where the wind in the area blows to.
    fn wind(&self) -> Vector {
        procedural_world_environment(self.world, MATCH_SEED, self.tick, self.middle_m.as_vec2())
            .environment
            .true_wind_velocity_m_s
            .normalize_or(Vector::X)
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
            water_kg: 0.0,
            damage: 0.0,
            heel: 0.0,
            slid_m: Vector::ZERO,
            slid_m_s: Vector::ZERO,
            environment: Environment::default(),
            lift: None,
            hook: None,
            idle_from: 0,
            moved_at: self.tick,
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
        self.boats[boat].environment = self.environment(self.simulation.motion(boat));
        self.trim(boat);
    }

    pub fn put_adrift(&mut self, goods: Goods, position_m: Vector) {
        // Casks are tighter than crates. Compromise: real ones float for days, but
        // then nothing would hurry the player or clear the sea.
        let soaking_minutes = match goods {
            Goods::Barrel => 7.0 + 2.0 * self.chance(),
            Goods::Crate => 5.0 + 2.0 * self.chance(),
        };
        let id = self.new_id();
        let heading_rad = std::f64::consts::TAU * self.chance();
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

    /// From 0 up to 1, by SplitMix64.
    fn chance(&mut self) -> f64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.random;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((bits ^ (bits >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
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

impl Skipper {
    /// The heading that leads towards `bearing`, which is upwind only by
    /// beating.
    fn course(&mut self, bearing: Vector, wind_m_s: Vector) -> Vector {
        /// As close to the wind as a laden dinghy makes good way.
        const CLOSE_HAULED_RAD: f64 = 0.9;
        /// Goes about when the goal lies this far on the other side.
        const LAY_LINE_RAD: f64 = 0.5;
        let upwind = -wind_m_s.normalize_or(Vector::X);
        let off_wind_rad = angle_between(upwind, bearing);
        if off_wind_rad.abs() >= CLOSE_HAULED_RAD {
            self.tack = 0.0;
            return bearing;
        }
        if self.tack == 0.0 || off_wind_rad * self.tack < -LAY_LINE_RAD {
            self.tack = 1.0_f64.copysign(off_wind_rad);
        }
        Rotation::new(self.tack * CLOSE_HAULED_RAD).transform_vector(upwind)
    }
}

/// The turn from one direction to another, counterclockwise.
fn angle_between(from: Vector, to: Vector) -> f64 {
    libm::atan2(from.perp_dot(to), from.dot(to))
}
