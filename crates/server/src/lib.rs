use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    error::Error,
    future::Future,
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use game::{
    SAFE_COLLISION_IMPULSE_N_S, dinghy_parameters, hull_damage, match_start_m, open_water,
    procedural_match_environment, procedural_water_depth_m, procedural_world_environment,
    sailor_targets, start_roughness,
};
use protocol::{
    BOAT_KEY_QUERY, BoatSnapshot, ClientMessage, CloseReason, LANES, PlayerSummary, ServerMessage,
    VISIBILITY_RADIUS_M, decode_client_message, encode_server_message, snapshot_datagrams,
    stream_message, take_stream_message,
};
use rapier2d::prelude::Vector;
use simulation::{
    BoatMotion, BoatParameters, HullContact, MotionIntent, SharedSimulation, TICKS_PER_SECOND,
    WorldGeometry,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, interval, timeout};
use wtransport::{
    Connection, Endpoint, Identity, ServerConfig, VarInt,
    config::QuicTransportConfig,
    endpoint::{IncomingSession, endpoint_side::Server},
    error::StreamReadError,
    stream::{RecvStream, SendStream},
};

type ConnectionResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

pub type ServerResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

const PHYSICS_BUBBLE_RADIUS_M: f64 = 8.0;
const MAX_PENDING_INPUT_COMMANDS: usize = 15;
// After a stall the match runs the missed ticks at once, for which the players'
// commands are waiting. A longer stall has lost commands, and the match goes on
// from where it stood.
const MAX_CATCH_UP: Duration =
    Duration::from_millis(1000 * MAX_PENDING_INPUT_COMMANDS as u64 / TICKS_PER_SECOND);
// Commands left waiting without a break for this long came earlier than they
// need to. A page that draws slowly also leaves several waiting, but only until
// its next frame, at most 0.25 s later.
const STANDING_DELAY_TICKS: u64 = TICKS_PER_SECOND / 2;
// So many of them are a backlog that came at once, after a silence or a stall.
const BACKLOG_COMMANDS: i64 = MAX_PENDING_INPUT_COMMANDS as i64 / 2;
// A command that misses its tick counts this many times one that makes it. The
// client's clock is put forward when more than one in eleven are late, and then
// after ten late ones, so that a single hiccup moves it by a tick at most.
const LATE_COMMAND_WEIGHT: u32 = 10;
const LATE_COMMAND_LIMIT: u32 = 100;
// A page sends a command every tick while it runs. One that has gone quiet for
// this long is hidden, frozen or cut off, and its last order no longer counts.
const ORDER_LAPSE_TICKS: u64 = TICKS_PER_SECOND;
// Counts from when the server notices the loss, which for a connection that
// falls silent is only after QUIC's idle timeout.
const ADRIFT_TICKS: u64 = 30 * TICKS_PER_SECOND;
const MAX_PENDING_CONNECTION_EVENTS: usize = 256;
// After joining, the game's camera flies for two seconds from the boat watched
// until then to the new one. For that time and a second more, in case the first
// snapshot is late, the client gets boats as far as the start of the flight and
// what is in view there, up to this limit.
// Compromise: the picture widens during the flight and can show sea beyond that,
// where boats are missing. And every new boat brings such a look, so a client
// that keeps leaving and joining again gets it each time, for a boat each.
const MAX_JOIN_FLIGHT_VISIBILITY_RADIUS_M: f64 = 200.0;
const JOIN_FLIGHT_TICKS: u64 = 3 * TICKS_PER_SECOND;
// Room for the datagrams of the largest snapshot that clients accept, 32 KiB. The
// next one is sent only once the connection has taken all of the last.
const DATAGRAM_SEND_BUFFER_BYTES: usize = 40 * 1024;
// Every network that carries QUIC has room for datagrams of this size. A client
// that takes only smaller ones gets its snapshots in streams.
const MINIMUM_DATAGRAM_BYTES: usize = 1000;
// Counts wrecks until they founder and boats adrift until they are removed. A
// view takes in every boat it covers, so only this count bounds the simulation,
// the snapshots and what clients draw.
const MAX_MATCH_BOATS: usize = 64;
// Every boat's player and some who watch a full match until a place is free.
const MAX_ACTIVE_SESSIONS: usize = MAX_MATCH_BOATS + 16;
// So many that a household or a small party can play from behind one address,
// and so few that one address cannot fill the match.
// Compromise: a client whose handshake fails can keep its QUIC connection open
// after its place is free, by leaving the header of a stream unfinished, because
// wtransport gives no handle to close the connection by before a session starts.
// And while all boats are taken, one address can hold every place for watching.
const MAX_ADDRESS_CONNECTIONS: usize = 16;
const MAX_PENDING_CONNECTION_MESSAGES: usize = 16;
const MAX_CLIENT_MESSAGE_BYTES: usize = 1024;
// What a connection may send in streams before the server reads it: every
// message it takes at once, and as much again for HTTP/3's own streams.
const RECEIVE_WINDOW_BYTES: u32 =
    2 * (MAX_PENDING_CONNECTION_MESSAGES * MAX_CLIENT_MESSAGE_BYTES) as u32;
const WEBTRANSPORT_PATH: &str = "/game";
const WEBTRANSPORT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECTION_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);
const SHUTDOWN_CLOSE_TEXT: &[u8] = b"Server shutting down";
const SPAWN_CLEARANCE_M: f64 = 8.0;
const MINIMUM_SPAWN_WATER_DEPTH_M: f64 = 1.5;
const SPAWN_BEARING_CANDIDATES: u32 = 32;
/// The radius of the clear water a new boat starts in, near its upwind side.
/// Among ice floes, open water is often a hole without a way out, and a boat
/// nobody steers yet turns up to 45 degrees off the wind.
const SPAWN_ROOM_M: f64 = 25.0;
/// How far from the fleet a new boat may start, about ten minutes' sail. Deep in
/// the pack nothing nearer may be clear, and a hole that is too small holds a
/// boat longer.
const SPAWN_REACH_M: f64 = 1_000.0;
const BOAT_MAX_HEALTH: f32 = 100.0;
// A wall-sided hull holed low floods at a steady rate: the head across the
// breach is the draft its dry weight alone sets, however much water it has
// shipped, so it founders a fixed time after it is wrecked.
// Compromise: that time is a gameplay choice, a few minutes in which the wreck
// stays part of the scene before it frees its place in the match, rather than
// one derived from a breach and reserve buoyancy. In a full match the oldest
// wreck founders early when a player joins. The swamped hull loses all
// buoyancy, though a light unballasted wooden boat would float awash. A boat
// abandoned intact founders on the same clock, and a wreck leaves the match
// whole on the tick it goes under: it settles no lower before that, the
// browser alone draws it sinking, and it never comes to rest on a shallow bed.
const WRECK_FOUNDERING_TICKS: u64 = 3 * 60 * TICKS_PER_SECOND;

struct Join {
    player_id: String,
    nickname: String,
    input_sequence: i64,
}

enum ConnectionEvent {
    Upgraded {
        connection: Connection,
        key: Option<u128>,
        address_place: Arc<()>,
    },
    Connected {
        player_id: String,
        key: Option<u128>,
        outbound: watch::Sender<Option<OutboundMessage>>,
        registered: oneshot::Sender<()>,
    },
    Join(Join),
    LeaveBoat {
        player_id: String,
        boat_id: String,
    },
    Input {
        player_id: String,
        sequence: i64,
        intent: MotionIntent,
    },
    Viewport {
        player_id: String,
        sequence: i64,
        spectator_target: Option<String>,
    },
    Disconnected {
        player_id: String,
    },
}

#[derive(Clone)]
enum OutboundMessage {
    Snapshot {
        snapshot: ServerMessage,
        players: Arc<Vec<PlayerSummary>>,
        boat_free: bool,
    },
    Close(CloseReason),
}

struct SessionState {
    key: Option<u128>,
    outbound: watch::Sender<Option<OutboundMessage>>,
    boat_id: Option<String>,
    // Only joining sets these. Coming back to a kept boat must not, or a client
    // that reconnects again and again would always see far.
    flight_end_tick: u64,
    flight_radius_m: f64,
    last_viewport: Option<i64>,
    spectator_target: Option<String>,
}

impl SessionState {
    fn has_live_boat(&self, game_match: &GameMatch) -> bool {
        self.boat_id.as_ref().is_some_and(|id| {
            game_match
                .players
                .iter()
                .any(|boat| &boat.id == id && !boat.wreck)
        })
    }

    /// Whether this session's player gets a boat on joining.
    fn can_join(&self, game_match: &GameMatch) -> bool {
        !self.has_live_boat(game_match) && game_match.boat_free()
    }

    /// Gives the player a boat. `can_join` held when the search for `spawn` began,
    /// and until it ended nobody else got a boat.
    fn board(
        &mut self,
        game_match: &mut GameMatch,
        nickname: String,
        input_sequence: i64,
        next_boat_number: &mut u64,
        spawn: Spawn,
    ) {
        let watched_m = self.focus_m(game_match);
        if !game_match.has_player_capacity() {
            game_match.make_room();
        }
        let boat_id = format!("player-{next_boat_number}");
        // The key returns only the player's latest boat.
        for boat in &mut game_match.players {
            if boat.key == self.key {
                boat.key = None;
            }
        }
        game_match.place_player(boat_id.clone(), spawn);
        *next_boat_number += 1;
        let boat = game_match.players.last_mut().unwrap();
        boat.nickname = nickname.trim().into();
        boat.key = self.key;
        // A delayed datagram from the previous boat must not steer its replacement.
        boat.acknowledged_input = input_sequence - 1;
        boat.ordered_input = input_sequence - 1;
        self.boat_id = Some(boat_id);
        let flight_m = self.focus_m(game_match) - watched_m;
        let [x_m, y_m] = game_match
            .world_geometry
            .minimum_image_displacement_m(flight_m.into());
        self.flight_end_tick = game_match.tick + JOIN_FLIGHT_TICKS;
        self.flight_radius_m =
            (x_m.hypot(y_m) + VISIBILITY_RADIUS_M).min(MAX_JOIN_FLIGHT_VISIBILITY_RADIUS_M);
    }

    fn leave_boat(&mut self, game_match: &mut GameMatch, boat_id: &str) {
        if self.boat_id.as_deref() != Some(boat_id) {
            return;
        }
        if let Some(boat) = game_match
            .players
            .iter_mut()
            .find(|boat| boat.id == boat_id)
        {
            boat.make_wreck(game_match.tick);
            boat.key = None;
        }
        self.boat_id = None;
    }

    fn publish_snapshot(
        &self,
        snapshot: ServerMessage,
        players: Arc<Vec<PlayerSummary>>,
        boat_free: bool,
    ) {
        if matches!(
            self.outbound.borrow().as_ref(),
            Some(OutboundMessage::Close(_))
        ) {
            return;
        }
        self.outbound.send_replace(Some(OutboundMessage::Snapshot {
            snapshot,
            players,
            boat_free,
        }));
    }

    fn set_viewport(&mut self, sequence: i64, spectator_target: Option<String>) {
        if self.last_viewport.is_none_or(|last| sequence > last) {
            self.last_viewport = Some(sequence);
            self.spectator_target = spectator_target;
        }
    }

    fn focus_m(&self, game_match: &GameMatch) -> Vector {
        let own = self
            .boat_id
            .as_ref()
            .and_then(|id| game_match.players.iter().position(|boat| &boat.id == id));
        own.filter(|&index| !game_match.players[index].wreck)
            .or_else(|| {
                self.spectator_target.as_ref().and_then(|id| {
                    game_match
                        .players
                        .iter()
                        .position(|boat| &boat.id == id && !boat.wreck)
                })
            })
            .or(own)
            .map(|index| game_match.simulation.motion(index).position_m)
            .unwrap_or_else(|| game_match.spectator_focus())
    }

    fn snapshot(&self, game_match: &GameMatch) -> ServerMessage {
        let mut visible = self.visible_boats(game_match);
        if let Some(index) = self
            .boat_id
            .as_ref()
            .and_then(|id| game_match.players.iter().position(|boat| &boat.id == id))
            && !visible.contains(&index)
        {
            visible.push(index);
        }
        let mut snapshot = game_match.snapshot_for(self.boat_id.as_deref().unwrap_or(""), &visible);
        if let ServerMessage::Snapshot {
            focus_m, impacts, ..
        } = &mut snapshot
        {
            let viewer_m = self.focus_m(game_match);
            *focus_m = viewer_m.into();
            impacts.retain(|impact| {
                let [x_m, y_m] = game_match.world_geometry.minimum_image_displacement_m(
                    (Vector::from(impact.position_m) - viewer_m).into(),
                );
                x_m.hypot(y_m) <= protocol::IMPACT_HEARING_RADIUS_M
            });
        }
        snapshot
    }

    fn visible_boats(&self, game_match: &GameMatch) -> Vec<usize> {
        let in_flight = game_match.tick < self.flight_end_tick && self.has_live_boat(game_match);
        let radius_m = if in_flight {
            self.flight_radius_m
        } else {
            VISIBILITY_RADIUS_M
        };
        game_match
            .simulation
            .boats_within_radius(self.focus_m(game_match), radius_m)
    }
}

struct Player {
    id: String,
    nickname: String,
    intent: MotionIntent,
    acknowledged_input: i64,
    /// The command that gave `intent`.
    ordered_input: i64,
    pending_inputs: BTreeMap<i64, MotionIntent>,
    /// Before the first command, and again after a silence, ticks use up none.
    awaits_commands: bool,
    late_commands: u32,
    caught_up_tick: u64,
    /// The fewest commands left waiting since then.
    least_waiting: i64,
    last_command_tick: u64,
    key: Option<u128>,
    adrift_tick: Option<u64>,
    health: f32,
    last_hit_tick: Option<u64>,
    wreck: bool,
    wrecked_tick: u64,
}

impl Player {
    /// Takes the order for this tick. Commands are numbered by the ticks of the
    /// client's clock, and each tick of the match uses up one number, whether
    /// its command is here, late or lost. So the time between the two clocks
    /// doesn't follow every delay on the way, which would throw the boat that the
    /// client predicts back and forth. It changes by a tick at a time, until
    /// commands come just early enough; only a backlog is skipped in one go,
    /// because it would delay orders for seconds. A late command still gives the
    /// order from then on.
    fn take_command(&mut self, tick: u64) {
        if self.awaits_commands
            && let Some((first, _)) = self.pending_inputs.first_key_value()
        {
            self.awaits_commands = false;
            self.acknowledged_input = first - 1;
            self.caught_up_tick = tick;
            self.least_waiting = i64::MAX;
        }
        if !self.awaits_commands {
            let newest = self
                .pending_inputs
                .last_key_value()
                .map_or(self.ordered_input, |(&sequence, _)| sequence);
            let waiting = newest - self.acknowledged_input;
            let most = MAX_PENDING_INPUT_COMMANDS as i64;
            let used = if waiting > most {
                waiting - most + 1
            } else if tick - self.caught_up_tick >= STANDING_DELAY_TICKS {
                let least = std::mem::replace(&mut self.least_waiting, i64::MAX);
                self.caught_up_tick = tick;
                if least > BACKLOG_COMMANDS { least } else { 2 }
            } else if self.late_commands >= LATE_COMMAND_LIMIT {
                self.late_commands = 0;
                0
            } else {
                1
            };
            self.acknowledged_input = self.acknowledged_input.saturating_add(used);
            // One command may wait, so that the next can arrive a little late.
            if waiting - used <= 1 {
                self.caught_up_tick = tick;
                self.least_waiting = i64::MAX;
            } else {
                self.least_waiting = self.least_waiting.min(waiting - used);
            }
        }
        let later = self
            .pending_inputs
            .split_off(&self.acknowledged_input.saturating_add(1));
        if let Some((sequence, intent)) =
            std::mem::replace(&mut self.pending_inputs, later).pop_last()
        {
            self.intent = intent;
            self.ordered_input = sequence;
            self.last_command_tick = tick;
        } else if tick - self.last_command_tick >= ORDER_LAPSE_TICKS {
            self.intent = MotionIntent::default();
            self.awaits_commands = true;
        }
    }

    fn make_wreck(&mut self, tick: u64) {
        self.health = 0.0;
        self.wreck = true;
        self.wrecked_tick = tick;
        self.intent = MotionIntent::default();
        self.pending_inputs.clear();
    }
}

struct Spawn {
    position_m: Vector,
    /// Where the match without boats begins, which the search may have moved.
    start_m: Vector,
}

/// Looks for a new boat's place. That can take longer than a tick, so it owns
/// what it needs and runs beside the match.
///
/// Compromise: the place is not checked again when the search ends, so a boat
/// that sailed there in the meantime can be nearer than the clearance and be
/// pushed off or rammed.
struct SpawnSearch {
    match_seed: u64,
    world_geometry: WorldGeometry,
    tick: u64,
    start_m: Vector,
    live_boats_m: Vec<Vector>,
    wrecks_m: Vec<Vector>,
    player_number: u64,
}

impl SpawnSearch {
    /// The last start while it isn't too rough, or else a new one.
    fn calm_start_m(&self) -> Vector {
        if start_roughness(
            self.world_geometry,
            self.match_seed,
            self.tick,
            self.start_m,
        ) < 1.0
        {
            return self.start_m;
        }
        match_start_m(self.world_geometry, self.match_seed, self.tick)
    }

    fn run(self) -> Spawn {
        let boats_m = [self.live_boats_m.as_slice(), &self.wrecks_m].concat();
        let world_geometry = self.world_geometry;
        let distance_m = |from_m: Vector, to_m: Vector| {
            Vector::from(world_geometry.minimum_image_displacement_m((to_m - from_m).into()))
                .length()
        };
        let medoid_m = |group_m: &[Vector]| {
            group_m.iter().copied().min_by(|first_m, second_m| {
                let spread_m = |centre_m: Vector| {
                    group_m
                        .iter()
                        .map(|boat_m| distance_m(centre_m, *boat_m))
                        .sum::<f64>()
                };
                spread_m(*first_m).total_cmp(&spread_m(*second_m))
            })
        };
        let mut start_m = self.start_m;
        let mut reach_m = SPAWN_REACH_M;
        // The fleet is the boats chained to its centre by hops no longer than
        // the radius in which a client gets boats. The centre is the medoid
        // of the live boats, or of the wrecks when none is live, so
        // stragglers out of sight neither move nor widen the fleet.
        let mut centre_m = medoid_m(&self.live_boats_m)
            .or_else(|| medoid_m(&boats_m))
            .unwrap_or_else(|| {
                start_m = self.calm_start_m();
                reach_m = f64::INFINITY;
                start_m
            });
        let mut frontier_m = vec![centre_m];
        let mut outside_m = boats_m.clone();
        let mut fleet_radius_m = None;
        while let Some(member_m) = frontier_m.pop() {
            outside_m.retain(|boat_m| {
                let linked = distance_m(member_m, *boat_m) <= VISIBILITY_RADIUS_M;
                if linked {
                    frontier_m.push(*boat_m);
                    fleet_radius_m = Some(
                        fleet_radius_m
                            .unwrap_or(0.0_f64)
                            .max(distance_m(centre_m, *boat_m)),
                    );
                }
                !linked
            });
        }
        let mut minimum_radius_m =
            fleet_radius_m.map_or(0.0, |radius_m| radius_m + SPAWN_CLEARANCE_M);
        let mut random_bits =
            self.match_seed ^ self.player_number.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        random_bits = (random_bits ^ (random_bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        random_bits = (random_bits ^ (random_bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        random_bits ^= random_bits >> 31;
        let initial_bearing_rad =
            std::f64::consts::TAU * ((random_bits >> 40) as f64 / (1_u32 << 24) as f64);
        let mut radius_m = minimum_radius_m;
        let position_m = 'spawn: loop {
            // The first ring is a point.
            let candidates = if radius_m == 0.0 {
                1
            } else {
                SPAWN_BEARING_CANDIDATES
            };
            for candidate in 0..candidates {
                let bearing_rad = initial_bearing_rad
                    + std::f64::consts::TAU * candidate as f64 / SPAWN_BEARING_CANDIDATES as f64;
                let candidate_m =
                    centre_m + Vector::new(bearing_rad.cos(), bearing_rad.sin()) * radius_m;
                let candidate_m =
                    Vector::from(self.world_geometry.wrap_position_m(candidate_m.into()));
                if distance_m(centre_m, candidate_m) < minimum_radius_m
                    || boats_m
                        .iter()
                        .any(|boat_m| distance_m(candidate_m, *boat_m) < SPAWN_CLEARANCE_M)
                {
                    continue;
                }
                let depth_m = |position_m: Vector| {
                    f64::from(procedural_water_depth_m(
                        self.world_geometry,
                        self.match_seed,
                        self.tick as f64 / TICKS_PER_SECOND as f64,
                        position_m.as_vec2(),
                    ))
                };
                // The whole environment takes many times as long to look up.
                if depth_m(candidate_m) < MINIMUM_SPAWN_WATER_DEPTH_M {
                    continue;
                }
                // Compromise: spawning asks for the minimum depth under a
                // trough as deep as the sea's significant height, which one
                // linear wave in about three thousand exceeds (Rayleigh's
                // exp(-8)), rather than under the deepest trough a new boat
                // meets before it leaves.
                let sample = procedural_world_environment(
                    self.world_geometry,
                    self.match_seed,
                    self.tick,
                    candidate_m.as_vec2(),
                );
                let least_depth_m =
                    MINIMUM_SPAWN_WATER_DEPTH_M + f64::from(sample.ocean.significant_wave_height_m);
                let downwind = sample
                    .environment
                    .true_wind_velocity_m_s
                    .normalize_or_zero();
                let room_centre_m = candidate_m + 0.8 * SPAWN_ROOM_M * downwind;
                // Compromise: 5 m apart, the points can miss a small floe.
                let mut room_m = (-5..=5)
                    .flat_map(|row| (-5..=5).map(move |column| (column, row)))
                    .map(|(column, row)| 5.0 * Vector::new(f64::from(column), f64::from(row)))
                    .filter(|offset_m| offset_m.length() <= SPAWN_ROOM_M)
                    .map(|offset_m| room_centre_m + offset_m);
                if sample.environment.water_depth_m >= least_depth_m
                    && room_m.all(|position_m| depth_m(position_m) >= least_depth_m)
                {
                    break 'spawn candidate_m;
                }
            }
            // Wider steps farther out bound the search in a wide pack.
            radius_m += SPAWN_CLEARANCE_M.max(radius_m / 8.0);
            if radius_m > minimum_radius_m + reach_m {
                start_m = self.calm_start_m();
                centre_m = start_m;
                minimum_radius_m = 0.0;
                radius_m = 0.0;
                reach_m = f64::INFINITY;
            }
        };
        Spawn {
            position_m,
            start_m,
        }
    }
}

struct GameMatch {
    parameters: BoatParameters,
    simulation: SharedSimulation,
    players: Vec<Player>,
    // The impulse of a ram that began on the last tick, none for older contacts.
    active_hull_contacts: HashMap<(String, String), Option<f64>>,
    next_impact_id: u64,
    impacts: Vec<protocol::HullImpact>,
    match_seed: u64,
    world_geometry: WorldGeometry,
    /// Where the next boat starts when the match has none.
    start_m: Vector,
    tick: u64,
}

impl GameMatch {
    #[cfg(test)]
    fn new(match_seed: u64) -> Self {
        Self::new_with_world_geometry(match_seed, WorldGeometry::default())
    }

    fn new_with_world_geometry(match_seed: u64, world_geometry: WorldGeometry) -> Self {
        Self {
            parameters: dinghy_parameters(),
            simulation: SharedSimulation::new_with_world_geometry(world_geometry),
            players: Vec::new(),
            active_hull_contacts: HashMap::new(),
            next_impact_id: 1,
            impacts: Vec::new(),
            match_seed,
            world_geometry,
            start_m: match_start_m(world_geometry, match_seed, 0),
            tick: 0,
        }
    }

    fn has_player_capacity(&self) -> bool {
        self.players.len() < MAX_MATCH_BOATS
    }

    /// Whether a player who joins gets a boat.
    fn boat_free(&self) -> bool {
        self.has_player_capacity() || self.players.iter().any(|player| player.wreck)
    }

    /// Removes the oldest wreck.
    fn make_room(&mut self) {
        let oldest = (0..self.players.len())
            .filter(|&boat| self.players[boat].wreck)
            .min_by_key(|&boat| self.players[boat].wrecked_tick);
        if let Some(boat) = oldest {
            self.players.remove(boat);
            self.simulation.remove_boat(boat);
        }
    }

    /// Works out the open water where each boat will be in a while, which a tick
    /// that needs it would otherwise do itself. What it finds is the same.
    fn open_water_ahead(&self) -> impl FnOnce() + use<> {
        const AHEAD_SECONDS: f64 = 20.0;
        let (world_geometry, match_seed) = (self.world_geometry, self.match_seed);
        let places_m: Vec<_> = (0..self.players.len())
            .map(|boat| {
                let motion = self.simulation.motion(boat);
                (motion.position_m + AHEAD_SECONDS * motion.velocity_m_s).as_vec2()
            })
            .collect();
        move || {
            for place_m in places_m {
                open_water(world_geometry, match_seed, place_m);
            }
        }
    }

    fn spawn_search(&self, player_number: u64) -> SpawnSearch {
        let place_m = |boat| self.simulation.motion(boat).position_m;
        let (wrecks, live_boats): (Vec<usize>, Vec<usize>) =
            (0..self.players.len()).partition(|&boat| self.players[boat].wreck);
        SpawnSearch {
            match_seed: self.match_seed,
            world_geometry: self.world_geometry,
            tick: self.tick,
            start_m: self.start_m,
            live_boats_m: live_boats.into_iter().map(place_m).collect(),
            wrecks_m: wrecks.into_iter().map(place_m).collect(),
            player_number,
        }
    }

    fn place_player(&mut self, player_id: String, spawn: Spawn) {
        let Spawn {
            position_m,
            start_m,
        } = spawn;
        self.start_m = start_m;
        let wind = procedural_world_environment(
            self.world_geometry,
            self.match_seed,
            self.tick,
            position_m.as_vec2(),
        )
        .environment
        .true_wind_velocity_m_s;
        let angle_rad = wind.y.atan2(wind.x);
        self.simulation.add_boat(
            self.parameters,
            BoatMotion {
                position_m,
                // At rest in the water, which its current and waves move.
                velocity_m_s: procedural_match_environment(
                    self.world_geometry,
                    self.match_seed,
                    self.tick,
                    position_m,
                    angle_rad,
                )
                .true_water_velocity_m_s,
                angle_rad,
                angular_velocity_rad_s: 0.0,
                sail_angle_rad: 0.0,
                sail_angular_velocity_rad_s: 0.0,
                rudder_angle_rad: 0.0,
                rudder_angular_velocity_rad_s: 0.0,
            },
        );
        self.players.push(Player {
            id: player_id,
            nickname: "Sailor".into(),
            intent: MotionIntent::default(),
            acknowledged_input: 0,
            ordered_input: 0,
            pending_inputs: BTreeMap::new(),
            awaits_commands: true,
            late_commands: 0,
            caught_up_tick: self.tick,
            least_waiting: i64::MAX,
            last_command_tick: self.tick,
            key: None,
            adrift_tick: None,
            health: BOAT_MAX_HEALTH,
            last_hit_tick: None,
            wreck: false,
            wrecked_tick: 0,
        });
    }

    fn remove_player(&mut self, player_id: &str) {
        let Some(player) = self
            .players
            .iter()
            .position(|player| player.id == player_id)
        else {
            return;
        };
        if self.players[player].wreck {
            return;
        }
        self.players.remove(player);
        self.simulation.remove_boat(player);
        self.active_hull_contacts
            .retain(|(first, second), _| first != player_id && second != player_id);
    }

    fn set_adrift(&mut self, player_id: &str) {
        if let Some(player) = self
            .players
            .iter_mut()
            .find(|player| player.id == player_id)
        {
            player.adrift_tick = Some(self.tick);
        }
    }

    /// Hands the boat under `key` to a page that connects again, whose
    /// commands count from one. It may have been wrecked in the meantime.
    fn reclaim(&mut self, key: u128) -> Option<String> {
        let player = self
            .players
            .iter_mut()
            .find(|player| player.key == Some(key))?;
        player.adrift_tick = None;
        player.pending_inputs.clear();
        player.acknowledged_input = 0;
        player.ordered_input = 0;
        player.awaits_commands = true;
        Some(player.id.clone())
    }

    fn set_input(&mut self, player_id: &str, sequence: i64, intent: MotionIntent) {
        let Some(player) = self
            .players
            .iter_mut()
            .find(|player| player.id == player_id)
        else {
            return;
        };
        if player.wreck {
            return;
        }
        if sequence <= player.ordered_input {
            return;
        }
        if player.awaits_commands || sequence > player.acknowledged_input {
            player.late_commands = player.late_commands.saturating_sub(1);
        } else {
            player.late_commands =
                (player.late_commands + LATE_COMMAND_WEIGHT).min(LATE_COMMAND_LIMIT);
        }
        player.pending_inputs.insert(sequence, intent);
        if player.pending_inputs.len() > MAX_PENDING_INPUT_COMMANDS {
            player.pending_inputs.pop_first();
        }
    }

    fn advance(&mut self) {
        for boat in (0..self.players.len()).rev() {
            let player = &self.players[boat];
            let gone = if player.wreck {
                self.tick.saturating_sub(player.wrecked_tick) >= WRECK_FOUNDERING_TICKS
            } else {
                player
                    .adrift_tick
                    .is_some_and(|adrift_tick| self.tick - adrift_tick >= ADRIFT_TICKS)
            };
            if gone {
                self.players.remove(boat);
                self.simulation.remove_boat(boat);
            }
        }
        let mut environments = Vec::with_capacity(self.players.len());
        let mut targets = Vec::with_capacity(self.players.len());
        for (boat, player) in self.players.iter_mut().enumerate() {
            let motion = self.simulation.motion(boat);
            let environment = procedural_match_environment(
                self.world_geometry,
                self.match_seed,
                self.tick,
                motion.position_m,
                motion.angle_rad,
            );
            environments.push(environment);
            if player.wreck {
                targets.push(None);
                continue;
            }
            player.take_command(self.tick);
            targets.push(Some(sailor_targets(
                self.parameters,
                motion,
                environment,
                player.intent,
            )));
        }
        let contacts = self
            .simulation
            .advance_controlled_with_environments(&environments, &targets);
        self.apply_hull_contacts(&contacts);
        self.tick += 1;
    }

    fn apply_collision_damage(&mut self, player_id: &str, impulse_n_s: f64, contact_x_m: f64) {
        let Some(player) = self
            .players
            .iter_mut()
            .find(|player| player.id == player_id)
        else {
            return;
        };
        if player.wreck {
            return;
        }
        let damage = hull_damage(self.parameters.hull, impulse_n_s, contact_x_m);
        if damage == 0.0 {
            return;
        }
        player.health = (player.health - damage as f32).max(0.0);
        player.last_hit_tick = Some(self.tick);
        if player.health == 0.0 {
            player.make_wreck(self.tick);
        }
    }

    fn apply_hull_contacts(&mut self, contacts: &[HullContact]) {
        self.impacts
            .retain(|impact| self.tick.saturating_sub(impact.tick) <= 30);
        let mut active_hull_contacts = HashMap::with_capacity(contacts.len());
        for contact in contacts {
            let first_player_id = self.players[contact.first_boat].id.clone();
            let second_player_id = self.players[contact.second_boat].id.clone();
            let contact_pair = if first_player_id < second_player_id {
                (first_player_id.clone(), second_player_id.clone())
            } else {
                (second_player_id.clone(), first_player_id.clone())
            };
            // Hulls that meet late in a tick spread the blow over that tick and
            // the next. Both count as one ram, whose safe impulse is spent once.
            if let Some(began) = self.active_hull_contacts.get(&contact_pair).copied() {
                if let Some(first_impulse_n_s) = began {
                    let impulse_n_s = contact.impulse_magnitude_n_s
                        + first_impulse_n_s.min(SAFE_COLLISION_IMPULSE_N_S);
                    self.apply_collision_damage(
                        &first_player_id,
                        impulse_n_s,
                        contact.first_contact_local_m.x,
                    );
                    self.apply_collision_damage(
                        &second_player_id,
                        impulse_n_s,
                        contact.second_contact_local_m.x,
                    );
                }
                active_hull_contacts.insert(contact_pair, None);
                continue;
            }
            // Hulls about to touch count as a contact before any force acts
            // between them. The ram begins with the force.
            if contact.impulse_magnitude_n_s == 0.0 {
                continue;
            }
            active_hull_contacts.insert(contact_pair, Some(contact.impulse_magnitude_n_s));
            let motion = self.simulation.motion(contact.first_boat);
            let (sin, cos) = motion.angle_rad.sin_cos();
            let local = contact.first_contact_local_m;
            let position = motion.position_m
                + Vector::new(cos * local.x - sin * local.y, sin * local.x + cos * local.y);
            let impact = protocol::HullImpact {
                id: self.next_impact_id,
                tick: self.tick,
                position_m: position.into(),
                impulse_n_s: contact.impulse_magnitude_n_s as f32,
            };
            self.next_impact_id += 1;
            if self.impacts.len() == 16 {
                self.impacts.remove(0);
            }
            self.impacts.push(impact);
            self.apply_collision_damage(
                &first_player_id,
                contact.impulse_magnitude_n_s,
                contact.first_contact_local_m.x,
            );
            self.apply_collision_damage(
                &second_player_id,
                contact.impulse_magnitude_n_s,
                contact.second_contact_local_m.x,
            );
        }
        self.active_hull_contacts = active_hull_contacts;
    }

    fn live_players(&self) -> Vec<PlayerSummary> {
        self.players
            .iter()
            .filter(|player| !player.wreck)
            .map(|player| PlayerSummary {
                id: player.id.clone(),
                nickname: player.nickname.clone(),
            })
            .collect()
    }

    fn spectator_focus(&self) -> Vector {
        self.players
            .iter()
            .enumerate()
            .min_by(|(_, first), (_, second)| {
                first
                    .wreck
                    .cmp(&second.wreck)
                    .then_with(|| first.id.cmp(&second.id))
            })
            .map(|(index, _)| self.simulation.motion(index).position_m)
            .unwrap_or(self.start_m)
    }

    fn snapshot_for(&self, player_id: &str, visible_boats: &[usize]) -> ServerMessage {
        let viewer = self
            .players
            .iter()
            .position(|player| player.id == player_id);
        let viewer_position_m = viewer
            .map(|index| self.simulation.motion(index).position_m)
            .unwrap_or_else(|| self.spectator_focus());
        let boats = visible_boats
            .iter()
            .map(|&boat| {
                let player = &self.players[boat];
                let motion = self.simulation.motion(boat);
                let include_intent =
                    Vector::from(self.world_geometry.minimum_image_displacement_m(
                        (motion.position_m - viewer_position_m).into(),
                    ))
                    .length_squared()
                        <= PHYSICS_BUBBLE_RADIUS_M * PHYSICS_BUBBLE_RADIUS_M;
                BoatSnapshot {
                    id: player.id.clone(),
                    nickname: player.nickname.clone(),
                    health: player.health,
                    last_hit_tick: player.last_hit_tick,
                    wreck: player.wreck,
                    x: motion.position_m.x,
                    y: motion.position_m.y,
                    vx: motion.velocity_m_s.x,
                    vy: motion.velocity_m_s.y,
                    angle: motion.angle_rad,
                    angular_velocity: motion.angular_velocity_rad_s,
                    sail: motion.sail_angle_rad,
                    sail_angular_velocity: motion.sail_angular_velocity_rad_s,
                    rudder: motion.rudder_angle_rad,
                    rudder_angular_velocity: motion.rudder_angular_velocity_rad_s,
                    forward: include_intent.then_some(player.intent.forward as f32),
                    turn: include_intent.then_some(player.intent.turn as f32),
                    acknowledged_input: (player.id == player_id)
                        .then_some(player.acknowledged_input),
                }
            })
            .collect();
        ServerMessage::Snapshot {
            tick: self.tick,
            controlled_boat_id: viewer.map(|index| self.players[index].id.clone()),
            focus_m: viewer_position_m.into(),
            players: None,
            boats,
            removed_player_ids: Vec::new(),
            impacts: self.impacts.clone(),
        }
    }
}

pub fn endpoint(address: SocketAddr, identity: Identity) -> ServerResult<Endpoint<Server>> {
    Ok(Endpoint::server(tls_config(address, identity)?)?)
}

pub fn tls_config(address: SocketAddr, identity: Identity) -> ServerResult<ServerConfig> {
    use wtransport::tls::rustls::{ServerConfig as TlsConfig, crypto::ring, pki_types};

    // wtransport's identity builder panics on mismatched keys. Renewal must
    // retain the working certificate when replacement files are invalid.
    let certificates = identity
        .certificate_chain()
        .as_slice()
        .iter()
        .map(|certificate| pki_types::CertificateDer::from(certificate.der().to_vec()))
        .collect();
    let key = pki_types::PrivateKeyDer::try_from(identity.private_key().secret_der().to_vec())?;
    let mut tls = TlsConfig::builder_with_provider(std::sync::Arc::new(ring::default_provider()))
        .with_protocol_versions(&[&wtransport::tls::rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(certificates, key)?;
    tls.alpn_protocols = vec![wtransport::tls::WEBTRANSPORT_ALPN.to_vec()];
    let mut transport = QuicTransportConfig::default();
    transport.datagram_send_buffer_size(DATAGRAM_SEND_BUFFER_BYTES);
    transport.receive_window(RECEIVE_WINDOW_BYTES.into());
    Ok(ServerConfig::builder()
        .with_bind_address(address)
        .with_custom_tls_and_transport(tls, transport)
        .keep_alive_interval(Some(Duration::from_secs(3)))
        .build())
}

pub async fn serve_until<F, E>(endpoint: &Endpoint<Server>, shutdown: F) -> ServerResult<()>
where
    F: Future<Output = Result<(), E>>,
    E: Error + Send + Sync + 'static,
{
    serve_with_world_geometry_until(
        endpoint,
        WorldGeometry::default(),
        new_match_seed(),
        shutdown,
    )
    .await
}

pub async fn serve_with_world_geometry_until<F, E>(
    endpoint: &Endpoint<Server>,
    world_geometry: WorldGeometry,
    match_seed: u64,
    shutdown: F,
) -> ServerResult<()>
where
    F: Future<Output = Result<(), E>>,
    E: Error + Send + Sync + 'static,
{
    let (events, mut incoming_events) = mpsc::channel(MAX_PENDING_CONNECTION_EVENTS);
    let mut connections: HashMap<String, SessionState> = HashMap::new();
    // Every connection holds a clone of its address's place until it ends.
    let mut address_places: HashMap<IpAddr, Arc<()>> = HashMap::new();
    let mut game_match = GameMatch::new_with_world_geometry(match_seed, world_geometry);
    let mut next_player_number = 1_u64;
    let mut next_boat_number = 1_u64;
    // One search at a time, for the first who waits, so that it sees every
    // earlier boat and leaves the other processors to the match.
    let mut joins: VecDeque<Join> = VecDeque::new();
    let mut spawn_search = tokio::task::JoinSet::new();
    let mut ticker = interval(Duration::from_secs_f64(1.0 / 60.0));
    let mut upgrades = tokio::task::JoinSet::new();
    let mut sessions = tokio::task::JoinSet::new();
    tokio::pin!(shutdown);
    loop {
        while spawn_search.is_empty()
            && let Some(join) = joins.front()
        {
            if connections
                .get(&join.player_id)
                .is_some_and(|session| session.can_join(&game_match))
            {
                let search = game_match.spawn_search(next_boat_number);
                spawn_search.spawn_blocking(move || search.run());
            } else {
                joins.pop_front();
            }
        }
        tokio::select! {
            result = &mut shutdown => {
                result.map_err(|error| Box::new(error) as Box<dyn Error + Send + Sync>)?;
                for session in connections.values() {
                    session.outbound.send_replace(Some(OutboundMessage::Close(CloseReason::Restarting)));
                }
                drop(timeout(CONNECTION_SHUTDOWN_TIMEOUT, async {
                    while !connections.is_empty() {
                        let Some(event) = incoming_events.recv().await else {
                            break;
                        };
                        if let ConnectionEvent::Disconnected { player_id } = event
                            && let Some(session) = connections.remove(&player_id)
                            && let Some(boat_id) = session.boat_id {
                            game_match.remove_player(&boat_id);
                        }
                    }
                })
                .await);
                endpoint.close(VarInt::from_u32(1), SHUTDOWN_CLOSE_TEXT);
                // Keep the QUIC socket alive while its connection-close
                // frames drain; dropping the endpoint here can strand peers
                // until their idle timeout expires.
                drop(timeout(CONNECTION_SHUTDOWN_TIMEOUT, endpoint.wait_idle()).await);
                return Ok(());
            }
            incoming_session = endpoint.accept(), if upgrades.len() < MAX_PENDING_CONNECTION_EVENTS => {
                address_places.retain(|_, place| Arc::strong_count(place) > 1);
                let address = incoming_session.remote_address().ip();
                let address_place = Arc::clone(address_places.entry(address).or_default());
                if Arc::strong_count(&address_place) > 1 + MAX_ADDRESS_CONNECTIONS {
                    incoming_session.refuse();
                    continue;
                }
                let events = events.clone();
                upgrades.spawn(async move {
                    let upgrade = timeout(WEBTRANSPORT_HANDSHAKE_TIMEOUT, upgrade_connection(incoming_session));
                    match upgrade.await.unwrap_or_else(|elapsed| Err(elapsed.into())) {
                        Ok((connection, key)) => {
                            drop(events.send(ConnectionEvent::Upgraded { connection, key, address_place }).await);
                        }
                        Err(error) => eprintln!("WebTransport connection failed: {error}"),
                    }
                });
            }
            Some(result) = upgrades.join_next(), if !upgrades.is_empty() => {
                if let Err(error) = result {
                    eprintln!("WebTransport connection upgrade task failed: {error}");
                }
            }
            Some(result) = sessions.join_next(), if !sessions.is_empty() => {
                if let Err(error) = result {
                    eprintln!("WebTransport session task failed: {error}");
                }
            }
            Some(result) = spawn_search.join_next(), if !spawn_search.is_empty() => {
                let join = joins.pop_front().unwrap();
                match result {
                    Ok(spawn) => if let Some(session) = connections.get_mut(&join.player_id) {
                        session.board(&mut game_match, join.nickname, join.input_sequence, &mut next_boat_number, spawn);
                    }
                    Err(error) => eprintln!("Search for a new boat's place failed: {error}"),
                }
            }
            Some(event) = incoming_events.recv() => match event {
                ConnectionEvent::Upgraded { connection, key, address_place } => {
                    // A page has one session. The server may not have noticed
                    // yet that the earlier one is dead, so it ends here and
                    // leaves its place to the new one.
                    let replaced = connections
                        .extract_if(|_, session| key.is_some() && session.key == key)
                        .map(|(_, session)| session.boat_id)
                        .collect::<Vec<_>>();
                    for boat_id in replaced.iter().flatten() {
                        game_match.set_adrift(boat_id);
                    }
                    let returns = game_match
                        .players
                        .iter()
                        .any(|boat| key.is_some() && boat.key == key);
                    // Every boat's player can return to a server full of others.
                    let places = MAX_ACTIVE_SESSIONS + if returns { MAX_MATCH_BOATS } else { 0 };
                    if sessions.len() >= places + replaced.len() || connections.len() >= places {
                        upgrades.spawn(async move {
                            let _address_place = address_place;
                            end_session(&connection, CloseReason::MatchFull).await;
                        });
                        continue;
                    }
                    let player_number = next_player_number;
                    let player_id = format!("player-{player_number}");
                    next_player_number += 1;
                    let events = events.clone();
                    sessions.spawn(async move {
                        let _address_place = address_place;
                        let result = handle_connection(
                            connection.clone(),
                            key,
                            player_id,
                            game_match.match_seed,
                            game_match.world_geometry,
                            events,
                        ).await;
                        // A stream whose header the client left unfinished
                        // would keep the connection open.
                        connection.close(VarInt::from_u32(0), b"");
                        if let Err(error) = result {
                            eprintln!("WebTransport connection failed: {error}");
                        }
                    });
                }
                ConnectionEvent::Connected {
                    player_id,
                    key,
                    outbound,
                    registered,
                } => {
                    let boat_id = key.and_then(|key| game_match.reclaim(key));
                    // A page that connected twice in a row steers from its
                    // latest connection.
                    for session in connections.values_mut() {
                        if session.boat_id == boat_id {
                            session.boat_id = None;
                        }
                    }
                    connections.insert(player_id, SessionState { key, outbound, boat_id, flight_end_tick: 0, flight_radius_m: 0.0, last_viewport: None, spectator_target: None });
                    let _registration_result = registered.send(());
                }
                ConnectionEvent::Join(join) => {
                    if joins.iter().all(|waiting| waiting.player_id != join.player_id) {
                        joins.push_back(join);
                    }
                }
                ConnectionEvent::LeaveBoat { player_id, boat_id } => {
                    if let Some(session) = connections.get_mut(&player_id) {
                        session.leave_boat(&mut game_match, &boat_id);
                    }
                }
                ConnectionEvent::Input { player_id, sequence, intent } => {
                    if let Some(boat_id) = connections.get(&player_id).and_then(|session| session.boat_id.as_deref()) {
                        game_match.set_input(boat_id, sequence, intent);
                    }
                }
                ConnectionEvent::Viewport { player_id, sequence, spectator_target } => {
                    if let Some(session) = connections.get_mut(&player_id) { session.set_viewport(sequence, spectator_target); }
                }
                ConnectionEvent::Disconnected { player_id } => {
                    if let Some(session) = connections.remove(&player_id)
                        && let Some(boat_id) = session.boat_id {
                        if session.key.is_none() {
                            game_match.remove_player(&boat_id);
                        } else {
                            game_match.set_adrift(&boat_id);
                        }
                    }
                }
            },
            due = ticker.tick() => {
                if due.elapsed() > MAX_CATCH_UP {
                    ticker.reset();
                }
                game_match.advance();
                if game_match.tick.is_multiple_of(TICKS_PER_SECOND) {
                    // Beside the match, on another processor where there is one.
                    tokio::task::spawn_blocking(game_match.open_water_ahead());
                }
                let players = Arc::new(game_match.live_players());
                let boat_free = game_match.boat_free();
                for session in connections.values() {
                    session.publish_snapshot(session.snapshot(&game_match), Arc::clone(&players), boat_free);
                }
            }
        }
    }
}

async fn upgrade_connection(
    incoming_session: IncomingSession,
) -> ConnectionResult<(Connection, Option<u128>)> {
    let request = incoming_session.await?;
    let (path, key) = match request.path().split_once(BOAT_KEY_QUERY) {
        Some((path, key)) => (path, u128::from_str_radix(key, 16).ok()),
        None => (request.path(), None),
    };
    if path != WEBTRANSPORT_PATH {
        request.not_found().await;
        return Err(io::Error::new(io::ErrorKind::NotFound, "unknown WebTransport path").into());
    }
    Ok((request.accept().await?, key))
}

async fn handle_connection(
    connection: Connection,
    key: Option<u128>,
    player_id: String,
    match_seed: u64,
    world_geometry: WorldGeometry,
    events: mpsc::Sender<ConnectionEvent>,
) -> ConnectionResult<()> {
    let welcome = encode_server_message(&ServerMessage::Welcome {
        player_id: player_id.clone(),
        match_seed,
        world_geometry,
    })?;
    // A client can give no credit for the stream and leave this waiting.
    let stream = timeout(
        WEBTRANSPORT_HANDSHAKE_TIMEOUT,
        open_stream(&connection, &welcome),
    )
    .await??;
    let (outbound, mut outbound_updates) = watch::channel(None);
    let (registered, registration) = oneshot::channel();
    events
        .send(ConnectionEvent::Connected {
            player_id: player_id.clone(),
            key,
            outbound,
            registered,
        })
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "server stopped"))?;
    registration
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "server stopped"))?;
    let (mut incoming_messages, receive_tasks) = receive_messages(&connection);

    let result: ConnectionResult<()> = async {
        let mut sent_players: Option<Arc<Vec<PlayerSummary>>> = None;
        let mut sent_boat_free = true;
        // The streams that nothing is being written to.
        let mut idle_streams = VecDeque::from([stream]);
        let mut writes = tokio::task::JoinSet::new();
        let mut in_datagrams = connection
            .quic_connection()
            .max_datagram_size()
            .is_some_and(|bytes| bytes >= MINIMUM_DATAGRAM_BYTES);
        let datagram_room = connection.quic_connection().datagram_send_buffer_space();
        let mut snapshot_number = 0;
        let mut sent_at = Instant::now();
        loop {
            tokio::select! {
                incoming = incoming_messages.recv() => match incoming {
                    Some(Ok(ClientMessage::Input {
                        sequence,
                        forward,
                        turn,
                    })) => {
                        if events.send(ConnectionEvent::Input {
                            player_id: player_id.clone(),
                            sequence,
                            intent: MotionIntent { forward: f64::from(forward), turn: f64::from(turn) },
                        }).await.is_err() {
                            break Ok(());
                        }
                    }
                    Some(Ok(ClientMessage::Join { nickname, input_sequence })) => {
                        if events.send(ConnectionEvent::Join(Join { player_id: player_id.clone(), nickname, input_sequence })).await.is_err() {
                            break Ok(());
                        }
                    }
                    Some(Ok(ClientMessage::LeaveBoat { boat_id })) => {
                        if events.send(ConnectionEvent::LeaveBoat { player_id: player_id.clone(), boat_id }).await.is_err() {
                            break Ok(());
                        }
                    }
                    Some(Ok(ClientMessage::Viewport {
                        sequence,
                        spectator_target,
                    })) => {
                        if events.send(ConnectionEvent::Viewport {
                            player_id: player_id.clone(),
                            sequence,
                            spectator_target,
                        }).await.is_err() {
                            break Ok(());
                        }
                    }
                    Some(Ok(ClientMessage::NoDatagrams)) => in_datagrams = false,
                    Some(Err(error)) => break Err(error),
                    None => break Ok(()),
                },
                Some(written) = writes.join_next() => {
                    // The receiving side reports a lost connection.
                    if let Ok(stream) = written? {
                        idle_streams.push_back(stream);
                    }
                }
                changed = outbound_updates.changed() => {
                    if changed.is_err() {
                        break Ok(());
                    }
                    let message = outbound_updates.borrow_and_update().clone();
                    match message {
                        Some(OutboundMessage::Snapshot { mut snapshot, players, boat_free }) => {
                            // Snapshots that a line is too slow for queue up
                            // within the network, which lengthens the round
                            // trip. Leaving a quarter of that wait between
                            // them holds the queue to about four.
                            // Compromise: the shortest round trip ever seen
                            // stands in for that of an empty line, so a route
                            // that becomes longer keeps fewer snapshots.
                            let path = connection.quic_connection().stats().path;
                            let queued = path.rtt.saturating_sub(path.min_rtt);
                            if sent_at.elapsed() < queued / 4 {
                                continue;
                            }
                            sent_at = Instant::now();
                            // What must arrive goes in a stream, as soon as
                            // one is idle, and so does every snapshot for a
                            // client without datagrams.
                            let roster_changed = sent_players.as_deref() != Some(players.as_ref());
                            let places_changed = boat_free != sent_boat_free;
                            if !in_datagrams && idle_streams.len() + writes.len() < LANES {
                                let connection = connection.clone();
                                writes.spawn(async move { open_stream(&connection, &[]).await });
                            }
                            let stream = if roster_changed || places_changed || !in_datagrams {
                                idle_streams.pop_front()
                            } else {
                                None
                            };
                            if let Some(mut stream) = stream {
                                let mut messages = Vec::new();
                                if let ServerMessage::Snapshot { tick, players: roster, .. } = &mut snapshot {
                                    if places_changed {
                                        messages = stream_message(&encode_server_message(&ServerMessage::Places { tick: *tick, boat_free })?);
                                    }
                                    *roster = roster_changed.then(|| players.as_ref().clone());
                                }
                                messages.extend(stream_message(&encode_server_message(&snapshot)?));
                                (sent_players, sent_boat_free) = (Some(players), boat_free);
                                // Once what is on its way fills what the
                                // connection can carry, writing waits, and with
                                // all streams waiting a snapshot gives way to
                                // the next tick's.
                                connection.quic_connection().set_send_window(path.cwnd);
                                writes.spawn(async move {
                                    stream.write_all(&messages).await?;
                                    Ok(stream)
                                });
                            } else if in_datagrams && connection.quic_connection().datagram_send_buffer_space() == datagram_room {
                                snapshot_number += 1;
                                let message = encode_server_message(&snapshot)?;
                                let room = connection.max_datagram_size().unwrap_or(MINIMUM_DATAGRAM_BYTES);
                                for datagram in snapshot_datagrams(snapshot_number, &message, room) {
                                    // The next snapshot makes up for a failure,
                                    // and the receiving side reports a lost
                                    // connection.
                                    drop(connection.send_datagram(datagram));
                                }
                            }
                        }
                        Some(OutboundMessage::Close(reason)) => {
                            end_session(&connection, reason).await;
                            break Ok(());
                        }
                        None => {}
                    }
                }
            }
        }
    }
    .await;
    for task in receive_tasks {
        task.abort();
    }
    drop(
        events
            .send(ConnectionEvent::Disconnected { player_id })
            .await,
    );
    if result.is_err() && connection.quic_connection().close_reason().is_none() {
        end_session(&connection, CloseReason::InvalidMessage).await;
    }
    result
}

/// Tells the page why its session ends. The page closes it once it has read
/// that; closing it here at once would throw away what the page has not read.
async fn end_session(connection: &Connection, reason: CloseReason) {
    drop(
        timeout(CONNECTION_SHUTDOWN_TIMEOUT, async {
            let message = encode_server_message(&ServerMessage::Closing(reason))?;
            let _stream = open_stream(connection, &message).await?;
            connection.closed().await;
            ConnectionResult::Ok(())
        })
        .await,
    );
    // Native clients read this text. A shutdown closes the whole endpoint after
    // the same wait, so both use the same words.
    let text: &[u8] = match reason {
        CloseReason::MatchFull => b"Match is full",
        CloseReason::Restarting => SHUTDOWN_CLOSE_TEXT,
        CloseReason::InvalidMessage => b"Invalid message",
    };
    connection.close(VarInt::from_u32(1), text);
}

fn receive_messages(
    connection: &Connection,
) -> (
    mpsc::Receiver<ConnectionResult<ClientMessage>>,
    [tokio::task::JoinHandle<()>; 2],
) {
    let (messages, receiver) = mpsc::channel(MAX_PENDING_CONNECTION_MESSAGES);
    let datagram_connection = connection.clone();
    let datagram_messages = messages.clone();
    let datagram_task = tokio::spawn(async move {
        loop {
            let message: ConnectionResult<ClientMessage> =
                match datagram_connection.receive_datagram().await {
                    Ok(message) if message.len() <= MAX_CLIENT_MESSAGE_BYTES => {
                        decode_client_message(&message).map_err(|error| error.into())
                    }
                    Ok(_) => Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "client datagram exceeds message limit",
                    )
                    .into()),
                    Err(error) => Err(error.into()),
                };
            let failed = message.is_err();
            if datagram_messages.send(message).await.is_err() || failed {
                break;
            }
        }
    });

    let stream_connection = connection.clone();
    let stream_task = tokio::spawn(async move {
        let mut reads = tokio::task::JoinSet::new();
        loop {
            if reads.len() >= MAX_PENDING_CONNECTION_MESSAGES {
                reads.join_next().await;
            }
            match stream_connection.accept_uni().await {
                Ok(stream) => {
                    let messages = messages.clone();
                    reads.spawn(async move {
                        if let Err(error) = receive_stream(stream, &messages).await {
                            drop(messages.send(Err(error)).await);
                        }
                    });
                }
                Err(error) => {
                    drop(messages.send(Err(error.into())).await);
                    break;
                }
            }
        }
    });
    (receiver, [datagram_task, stream_task])
}

/// Opens a stream, which begins with `message` unless that is empty.
async fn open_stream(connection: &Connection, message: &[u8]) -> ConnectionResult<SendStream> {
    let mut stream = connection.open_uni().await?.await?;
    if !message.is_empty() {
        stream.write_all(&stream_message(message)).await?;
    }
    Ok(stream)
}

/// Passes on the messages of a stream as they come.
async fn receive_stream(
    mut stream: RecvStream,
    messages: &mpsc::Sender<ConnectionResult<ClientMessage>>,
) -> ConnectionResult<()> {
    let mut received = Vec::new();
    let mut buffer = [0; 256];
    loop {
        match stream.read(&mut buffer).await {
            Ok(Some(read)) => received.extend_from_slice(&buffer[..read]),
            Ok(None) | Err(StreamReadError::Reset(_)) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        while let Some(message) = take_stream_message(&mut received, MAX_CLIENT_MESSAGE_BYTES)? {
            messages.send(Ok(decode_client_message(&message)?)).await?;
        }
    }
}

fn new_match_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time must be after the Unix epoch")
        .as_nanos() as u64
}

#[cfg(test)]
mod link_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use game::procedural_terrain_elevation_m;

    fn game_match_with_boats(world_geometry: WorldGeometry, positions_m: &[Vector]) -> GameMatch {
        let parameters = dinghy_parameters();
        let mut simulation = SharedSimulation::new_with_world_geometry(world_geometry);
        let mut players = Vec::new();
        for (index, position_m) in positions_m.iter().copied().enumerate() {
            simulation.add_boat(
                parameters,
                BoatMotion {
                    position_m,
                    velocity_m_s: Vector::ZERO,
                    angle_rad: 0.0,
                    angular_velocity_rad_s: 0.0,
                    sail_angle_rad: 0.0,
                    sail_angular_velocity_rad_s: 0.0,
                    rudder_angle_rad: 0.0,
                    rudder_angular_velocity_rad_s: 0.0,
                },
            );
            players.push(Player {
                id: format!("player-{}", index + 1),
                nickname: "Sailor".into(),
                intent: MotionIntent::default(),
                acknowledged_input: 0,
                ordered_input: 0,
                pending_inputs: BTreeMap::new(),
                awaits_commands: true,
                late_commands: 0,
                caught_up_tick: 0,
                least_waiting: i64::MAX,
                last_command_tick: 0,
                key: None,
                adrift_tick: None,
                health: BOAT_MAX_HEALTH,
                last_hit_tick: None,
                wreck: false,
                wrecked_tick: 0,
            });
        }
        GameMatch {
            parameters,
            simulation,
            players,
            active_hull_contacts: HashMap::new(),
            next_impact_id: 1,
            impacts: Vec::new(),
            match_seed: 42,
            world_geometry,
            start_m: Vector::ZERO,
            tick: 0,
        }
    }

    fn ram_result(
        offset_m: Vector,
        speed_m_s: f64,
        half_separation_m: f64,
    ) -> (f64, [f32; 2], [bool; 2]) {
        let world_geometry = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let mut parameters = dinghy_parameters();
        parameters.air_density_kg_m3 = 0.0;
        parameters.water_density_kg_m3 = 0.0;
        let mut simulation = SharedSimulation::new_with_world_geometry(world_geometry);
        for (position_m, velocity_m_s) in [
            (
                offset_m + Vector::new(-half_separation_m, 0.0),
                Vector::new(speed_m_s, 0.0),
            ),
            (
                offset_m + Vector::new(half_separation_m, 0.0),
                Vector::new(-speed_m_s, 0.0),
            ),
        ] {
            simulation.add_boat(
                parameters,
                BoatMotion {
                    position_m,
                    velocity_m_s,
                    angle_rad: 0.0,
                    angular_velocity_rad_s: 0.0,
                    sail_angle_rad: 0.0,
                    sail_angular_velocity_rad_s: 0.0,
                    rudder_angle_rad: 0.0,
                    rudder_angular_velocity_rad_s: 0.0,
                },
            );
        }
        let mut game_match = GameMatch {
            parameters,
            simulation,
            players: (1..=2)
                .map(|number| Player {
                    id: format!("player-{number}"),
                    nickname: "Sailor".into(),
                    intent: MotionIntent::default(),
                    acknowledged_input: 0,
                    ordered_input: 0,
                    pending_inputs: BTreeMap::new(),
                    awaits_commands: true,
                    late_commands: 0,
                    caught_up_tick: 0,
                    least_waiting: i64::MAX,
                    last_command_tick: 0,
                    key: None,
                    adrift_tick: None,
                    health: BOAT_MAX_HEALTH,
                    last_hit_tick: None,
                    wreck: false,
                    wrecked_tick: 0,
                })
                .collect(),
            active_hull_contacts: HashMap::new(),
            next_impact_id: 1,
            impacts: Vec::new(),
            match_seed: 42,
            world_geometry,
            start_m: Vector::ZERO,
            tick: 0,
        };
        let mut maximum_impulse_n_s = 0.0_f64;
        for _ in 0..30 {
            let contacts = game_match.simulation.advance(
                simulation::Environment::default(),
                &[
                    simulation::ActuatorTorques::default(),
                    simulation::ActuatorTorques::default(),
                ],
            );
            maximum_impulse_n_s = contacts
                .iter()
                .fold(maximum_impulse_n_s, |maximum, contact| {
                    maximum.max(contact.impulse_magnitude_n_s)
                });
            game_match.apply_hull_contacts(&contacts);
            game_match.tick += 1;
        }
        if maximum_impulse_n_s > 0.0 {
            assert!(
                !game_match.impacts.is_empty(),
                "solver contacts must reach snapshot audio events"
            );
        }
        (
            maximum_impulse_n_s,
            [game_match.players[0].health, game_match.players[1].health],
            [game_match.players[0].wreck, game_match.players[1].wreck],
        )
    }

    fn session_for(boat_id: &str) -> SessionState {
        let (outbound, _) = watch::channel(None);
        SessionState {
            key: None,
            outbound,
            boat_id: Some(boat_id.into()),
            flight_end_tick: 0,
            flight_radius_m: 0.0,
            last_viewport: None,
            spectator_target: None,
        }
    }

    impl GameMatch {
        fn add_player(&mut self, player_id: String, player_number: u64) {
            let spawn = self.spawn_search(player_number).run();
            self.place_player(player_id, spawn);
        }
    }

    impl SessionState {
        fn join(
            &mut self,
            game_match: &mut GameMatch,
            nickname: String,
            input_sequence: i64,
            next_boat_number: &mut u64,
        ) {
            if self.can_join(game_match) {
                let spawn = game_match.spawn_search(*next_boat_number).run();
                self.board(
                    game_match,
                    nickname,
                    input_sequence,
                    next_boat_number,
                    spawn,
                );
            }
        }
    }

    fn player<'a>(game_match: &'a GameMatch, player_id: &str) -> &'a Player {
        game_match
            .players
            .iter()
            .find(|player| player.id == player_id)
            .unwrap()
    }

    #[test]
    fn respawn_preserves_wreck_and_rejects_delayed_input_for_previous_boat() {
        let mut game_match = GameMatch::new(42);
        let mut session = session_for("");
        session.boat_id = None;
        let mut next = 1;
        session.join(&mut game_match, "First".into(), 1, &mut next);
        session.join(&mut game_match, "Duplicate".into(), 1, &mut next);
        assert_eq!(game_match.players.len(), 1);
        game_match.set_input(
            "player-1",
            9,
            MotionIntent {
                forward: 1.0,
                turn: 1.0,
            },
        );
        game_match.apply_collision_damage("player-1", 2000.0, -1.5);
        session.join(&mut game_match, "Second".into(), 10, &mut next);
        assert_eq!(session.boat_id.as_deref(), Some("player-2"));
        assert_eq!(game_match.players.len(), 2);
        assert!(player(&game_match, "player-1").wreck);
        game_match.set_input(
            "player-2",
            9,
            MotionIntent {
                forward: 1.0,
                turn: 1.0,
            },
        );
        assert!(player(&game_match, "player-2").pending_inputs.is_empty());
        assert_eq!(player(&game_match, "player-2").acknowledged_input, 9);
        game_match.set_input(
            "player-2",
            10,
            MotionIntent {
                forward: 0.5,
                turn: -0.25,
            },
        );
        game_match.advance();
        assert_eq!(player(&game_match, "player-2").acknowledged_input, 10);
        assert_eq!(player(&game_match, "player-2").nickname, "Second");
    }

    #[test]
    fn leave_handles_collision_before_acknowledgement_and_cannot_detach_a_replacement() {
        let mut game_match = game_match_with_boats(
            WorldGeometry::default(),
            &[Vector::ZERO, Vector::new(400.0, 0.0)],
        );
        let mut session = session_for("player-1");
        session.set_viewport(1, Some("player-2".into()));

        session.leave_boat(&mut game_match, "player-2");
        assert_eq!(session.boat_id.as_deref(), Some("player-1"));
        assert!(!player(&game_match, "player-2").wreck);

        game_match.apply_collision_damage("player-1", 2000.0, -1.5);
        session.leave_boat(&mut game_match, "player-1");
        assert_eq!(session.boat_id, None);
        assert_eq!(session.focus_m(&game_match), Vector::new(400.0, 0.0));
        assert!(player(&game_match, "player-1").wreck);
        assert_eq!(player(&game_match, "player-1").last_hit_tick, Some(0));

        let mut next_boat_number = 3;
        session.join(&mut game_match, "Sailor".into(), 2, &mut next_boat_number);
        session.leave_boat(&mut game_match, "player-1");
        assert_eq!(session.boat_id.as_deref(), Some("player-3"));
        assert!(!player(&game_match, "player-3").wreck);
    }

    #[test]
    fn coalesced_outbound_snapshots_retain_latest_live_roster() {
        let mut game_match = game_match_with_boats(
            WorldGeometry::default(),
            &[Vector::ZERO, Vector::new(400.0, 0.0)],
        );
        let session = session_for("");
        let mut receiver = session.outbound.subscribe();
        session.publish_snapshot(
            session.snapshot(&game_match),
            Arc::new(game_match.live_players()),
            true,
        );
        game_match.remove_player("player-1");
        game_match.tick += 1;
        session.publish_snapshot(
            session.snapshot(&game_match),
            Arc::new(game_match.live_players()),
            true,
        );
        let Some(OutboundMessage::Snapshot {
            snapshot: ServerMessage::Snapshot { tick, .. },
            players,
            ..
        }) = receiver.borrow_and_update().clone()
        else {
            panic!("expected latest snapshot");
        };
        assert_eq!(tick, game_match.tick);
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].id, "player-2");
    }

    #[test]
    fn closing_session_cannot_be_overwritten_by_a_later_snapshot() {
        let session = session_for("player-1");
        session
            .outbound
            .send_replace(Some(OutboundMessage::Close(CloseReason::MatchFull)));
        session.publish_snapshot(
            GameMatch::new(42).snapshot_for("", &[]),
            Arc::new(Vec::new()),
            true,
        );
        assert!(matches!(
            session.outbound.borrow().as_ref(),
            Some(OutboundMessage::Close(CloseReason::MatchFull))
        ));
    }

    #[test]
    fn new_players_spawn_safely_clear_of_the_fleet_downwind_at_rest_in_the_water() {
        let world = WorldGeometry::default();
        // Water that its significant trough leaves shallower than the minimum.
        let start_m = GameMatch::new(42).start_m;
        let shallow_m = (0..3_200)
            .map(|index| {
                let bearing_rad = std::f64::consts::TAU * f64::from(index % 32) / 32.0;
                start_m + 10.0 * f64::from(index / 32) * Vector::from_angle(bearing_rad)
            })
            .find(|position_m| {
                let sample = procedural_world_environment(world, 42, 0, position_m.as_vec2());
                let trough_depth_m = sample.environment.water_depth_m
                    - f64::from(sample.ocean.significant_wave_height_m);
                sample.environment.water_depth_m > MINIMUM_SPAWN_WATER_DEPTH_M + 0.2
                    && trough_depth_m < MINIMUM_SPAWN_WATER_DEPTH_M - 0.2
            })
            .unwrap();
        for (start, mut game_match) in [
            ("the match's start", GameMatch::new(42)),
            ("shallow water", game_match_with_boats(world, &[shallow_m])),
        ] {
            for player_number in 1..=5 {
                let new_boat = game_match.players.len();
                game_match.add_player(format!("new-{player_number}"), player_number);

                let spawned = game_match.simulation.motion(new_boat);
                for boat in 0..new_boat {
                    assert!(
                        (spawned.position_m - game_match.simulation.motion(boat).position_m)
                            .length()
                            >= SPAWN_CLEARANCE_M
                    );
                }
                let sample = procedural_world_environment(
                    game_match.world_geometry,
                    game_match.match_seed,
                    game_match.tick,
                    spawned.position_m.as_vec2(),
                );
                let trough_depth_m = sample.environment.water_depth_m
                    - f64::from(sample.ocean.significant_wave_height_m);
                assert!(
                    trough_depth_m >= MINIMUM_SPAWN_WATER_DEPTH_M,
                    "{start}, player {player_number}: {trough_depth_m} m deep under a significant trough"
                );
                let forward = Vector::new(spawned.angle_rad.cos(), spawned.angle_rad.sin());
                assert!(
                    forward.dot(sample.environment.true_wind_velocity_m_s.normalize()) > 0.999_99
                );
                // The boat stores its heading as a rotation, so the heading read
                // back returns only to f64 round-off.
                let water_velocity_m_s = procedural_match_environment(
                    game_match.world_geometry,
                    game_match.match_seed,
                    game_match.tick,
                    spawned.position_m,
                    spawned.angle_rad,
                )
                .true_water_velocity_m_s;
                assert!(
                    (spawned.velocity_m_s - water_velocity_m_s).length() < 1.0e-12,
                    "{start}, player {player_number}: {:?} against {water_velocity_m_s:?}",
                    spawned.velocity_m_s,
                );
            }
        }

        let mut game_match = GameMatch::new(42);
        game_match.add_player("player-1".to_owned(), 1);
        game_match.add_player("player-2".to_owned(), 2);
        let mut repeated_match = GameMatch::new(42);
        repeated_match.add_player("player-1".to_owned(), 1);
        repeated_match.add_player("player-2".to_owned(), 2);
        assert_eq!(
            game_match.simulation.motion(0).position_m,
            repeated_match.simulation.motion(0).position_m,
        );
        assert_eq!(
            game_match.simulation.motion(1).position_m,
            repeated_match.simulation.motion(1).position_m,
        );

        let mut other_match = GameMatch::new(43);
        other_match.add_player("player-1".to_owned(), 1);
        other_match.add_player("player-2".to_owned(), 2);
        assert_ne!(
            game_match.simulation.motion(1).position_m,
            other_match.simulation.motion(1).position_m,
        );
    }

    /// Whatever the seed and hour, an empty match starts off an island: a few
    /// hundred metres from land, in water deep enough all round for a fleet,
    /// with a way out to sea, no rough sea and no strong wind.
    #[test]
    fn matches_start_in_calm_deep_water_near_land() {
        let world = WorldGeometry::default();
        for seed in 0..12_u64 {
            let tick = seed * 730 * 3_600 * TICKS_PER_SECOND;
            let mut game_match = GameMatch::new(seed);
            game_match.tick = tick;
            game_match.add_player("player-1".to_owned(), 1);
            let start_m = game_match.simulation.motion(0).position_m;
            let around = |distance_m: f64| {
                (0..32).map(move |index| {
                    let bearing_rad = std::f64::consts::TAU * f64::from(index) / 32.0;
                    (start_m + distance_m * Vector::from_angle(bearing_rad)).as_vec2()
                })
            };
            let ashore = |position_m| procedural_terrain_elevation_m(world, seed, position_m) > 0.0;
            let nearest_land_m = (1..=40)
                .map(|step| 25.0 * f64::from(step))
                .find(|&distance_m| around(distance_m).any(ashore));
            assert!(
                nearest_land_m.is_some_and(|distance_m| (150.0..=700.0).contains(&distance_m)),
                "seed {seed}: land {nearest_land_m:?} m from {start_m:?}"
            );
            for position_m in around(60.0) {
                let sample = procedural_world_environment(world, seed, tick, position_m);
                assert!(
                    sample.environment.water_depth_m
                        > 3.0 + f64::from(sample.ocean.significant_wave_height_m),
                    "seed {seed}: {} m deep at {position_m:?}",
                    sample.environment.water_depth_m
                );
            }
            let sample = procedural_world_environment(world, seed, tick, start_m.as_vec2());
            let wave_height_m = sample.ocean.significant_wave_height_m;
            assert!(
                wave_height_m < 2.5,
                "seed {seed}: {wave_height_m} m of waves"
            );
            let wind_speed_m_s = sample.weather.wind_velocity_m_s.length();
            assert!(
                wind_speed_m_s < 10.8,
                "seed {seed}: {wind_speed_m_s} m/s of wind"
            );
            let ways_out = (0..32)
                .filter(|&bearing| {
                    !(1..=30)
                        .any(|step| ashore(around(50.0 * f64::from(step)).nth(bearing).unwrap()))
                })
                .count();
            assert!(ways_out >= 8, "seed {seed}: {ways_out} of 32 bearings open");
        }
    }

    #[test]
    fn new_players_can_sail_away_in_the_pack() {
        for player_number in 1..=6 {
            let mut game_match =
                game_match_with_boats(WorldGeometry::default(), &[Vector::new(30_125.0, 27_425.0)]);
            // Summer, with small floes close together.
            game_match.match_seed = 0x5eed;
            game_match.tick = 21_127_331 * TICKS_PER_SECOND;
            game_match.add_player("new".to_owned(), player_number);
            game_match.players.remove(0);
            game_match.simulation.remove_boat(0);

            let start_m = game_match.simulation.motion(0).position_m;
            for _ in 0..40 * TICKS_PER_SECOND {
                let player = &mut game_match.players[0];
                player.intent.forward = 1.0;
                player.last_command_tick = game_match.tick;
                game_match.advance();
            }

            let sailed_m = (game_match.simulation.motion(0).position_m - start_m).length();
            assert!(
                sailed_m > 30.0,
                "player number {player_number} got {sailed_m} m from {start_m}",
            );
        }
    }

    #[test]
    fn new_players_start_elsewhere_when_no_water_near_the_fleet_is_clear() {
        let world = WorldGeometry::default();
        // On the solid ice about the pole, kilometres from its edge.
        let mut game_match = game_match_with_boats(world, &[Vector::new(0.0, 31_000.0)]);
        game_match.start_m = GameMatch::new(42).start_m;

        for player_number in 1..=3 {
            game_match.add_player(format!("new-{player_number}"), player_number);

            let spawned_m = game_match
                .simulation
                .motion(player_number as usize)
                .position_m;
            let start_distance_m = (spawned_m - game_match.start_m).length();
            assert!(
                start_distance_m < 100.0,
                "player number {player_number} spawned {start_distance_m} m from the match's start",
            );
        }
    }

    #[test]
    fn a_straggler_does_not_draw_new_spawns_away_from_the_fleet() {
        let mut first = GameMatch::new(42);
        first.add_player("player-1".to_owned(), 1);
        let first_m = first.simulation.motion(0).position_m;
        // Out of one another's view.
        let fleet_m: Vec<Vector> = (0..4)
            .map(|boat| first_m + Vector::new(30.0 * boat as f64, 0.0))
            .collect();
        let mut boats_m = fleet_m.clone();
        boats_m.push(first_m + Vector::new(0.0, 3_000.0));
        for player_number in 1..=64 {
            let mut game_match = game_match_with_boats(WorldGeometry::default(), &boats_m);

            game_match.add_player("new-player".to_owned(), player_number);

            let spawned_m = game_match.simulation.motion(boats_m.len()).position_m;
            let fleet_distance_m = fleet_m
                .iter()
                .map(|boat_m| (spawned_m - *boat_m).length())
                .fold(f64::INFINITY, f64::min);
            assert!(
                fleet_distance_m < 100.0,
                "player number {player_number} spawned {fleet_distance_m} m from the fleet",
            );
        }
    }

    #[test]
    fn new_players_spawn_outside_the_fleet() {
        let mut first = GameMatch::new(42);
        first.add_player("player-1".to_owned(), 1);
        let centre_m = first.simulation.motion(0).position_m;
        // The ring leaves room within it for a boat clear of every other.
        let mut fleet_m = vec![centre_m];
        fleet_m.extend((0..8).map(|boat| {
            let bearing_rad = std::f64::consts::TAU * boat as f64 / 8.0;
            centre_m + Vector::new(bearing_rad.cos(), bearing_rad.sin()) * 20.0
        }));
        for player_number in 1..=64 {
            let mut game_match = game_match_with_boats(WorldGeometry::default(), &fleet_m);

            game_match.add_player("new-player".to_owned(), player_number);

            // Outside the fleet's convex hull, the fleet spans less than a
            // half-turn of bearings from the new boat.
            let spawned_m = game_match.simulation.motion(fleet_m.len()).position_m;
            let mut bearings_rad: Vec<f64> = fleet_m
                .iter()
                .map(|boat_m| (boat_m.y - spawned_m.y).atan2(boat_m.x - spawned_m.x))
                .collect();
            bearings_rad.sort_by(f64::total_cmp);
            let widest_gap_rad = bearings_rad.windows(2).map(|pair| pair[1] - pair[0]).fold(
                bearings_rad[0] + std::f64::consts::TAU - bearings_rad[bearings_rad.len() - 1],
                f64::max,
            );
            assert!(
                widest_gap_rad > std::f64::consts::PI,
                "player number {player_number} spawned inside the fleet at {spawned_m:?}",
            );
        }
    }

    #[test]
    fn new_players_spawn_by_wrecks_when_no_boat_is_live() {
        let mut first = GameMatch::new(42);
        first.add_player("player-1".to_owned(), 1);
        let wrecks_m: Vec<Vector> = (0..5)
            .map(|boat| first.simulation.motion(0).position_m + Vector::new(5.0 * boat as f64, 0.0))
            .collect();
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &wrecks_m);
        game_match.start_m = wrecks_m[0] + Vector::new(0.0, 3_000.0);
        for player in &mut game_match.players {
            player.make_wreck(0);
        }

        game_match.add_player("new-player".to_owned(), 1);

        let spawned_m = game_match.simulation.motion(wrecks_m.len()).position_m;
        let wreck_distance_m = wrecks_m
            .iter()
            .map(|wreck_m| (spawned_m - *wreck_m).length())
            .fold(f64::INFINITY, f64::min);
        assert!(
            wreck_distance_m < 100.0,
            "spawned {wreck_distance_m} m from the wrecks"
        );
    }

    #[test]
    fn boats_sailing_apart_out_of_view_do_not_widen_the_fleet() {
        let mut first = GameMatch::new(42);
        first.add_player("player-1".to_owned(), 1);
        let start_m = first.simulation.motion(0).position_m;
        let mut boats_m: Vec<Vector> = (0..3)
            .map(|boat| start_m + Vector::new(3.0 * boat as f64, 0.0))
            .collect();
        // Golden-angle bearings keep each boat out of view of every other.
        boats_m.extend((1..=12).map(|boat| {
            let bearing_rad = 2.4 * boat as f64;
            start_m + Vector::new(bearing_rad.cos(), bearing_rad.sin()) * (15.0 * boat as f64)
        }));
        for player_number in 1..=64 {
            let mut game_match = game_match_with_boats(WorldGeometry::default(), &boats_m);

            game_match.add_player("new-player".to_owned(), player_number);

            let start_distance_m =
                (game_match.simulation.motion(boats_m.len()).position_m - start_m).length();
            assert!(
                start_distance_m < 100.0,
                "player number {player_number} spawned {start_distance_m} m from the start",
            );
        }
    }

    #[test]
    fn new_spawns_join_the_main_fleet_across_the_longitude_seam() {
        let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let distance_m = |from_m: Vector, to_m: Vector| {
            Vector::from(world.minimum_image_displacement_m((to_m - from_m).into())).length()
        };
        let seam_m = world.width_m() / 2.0;
        let seam_fleet_m = [
            Vector::new(seam_m - 5.0, 0.0),
            Vector::new(seam_m - 5.0, 10.0),
            Vector::new(5.0 - seam_m, 0.0),
            Vector::new(5.0 - seam_m, 10.0),
        ];
        let smaller_fleet_m = [
            Vector::new(-2_000.0, 0.0),
            Vector::new(-2_000.0, 10.0),
            Vector::new(-1_990.0, 5.0),
        ];
        let boats_m = [seam_fleet_m.as_slice(), smaller_fleet_m.as_slice()].concat();
        for player_number in 1..=64 {
            let mut game_match = game_match_with_boats(world, &boats_m);

            game_match.add_player("new-player".to_owned(), player_number);

            let spawned_m = game_match.simulation.motion(boats_m.len()).position_m;
            let nearest_m = |fleet_m: &[Vector]| {
                fleet_m
                    .iter()
                    .map(|boat_m| distance_m(spawned_m, *boat_m))
                    .fold(f64::INFINITY, f64::min)
            };
            assert!(
                nearest_m(&boats_m) >= SPAWN_CLEARANCE_M && nearest_m(&seam_fleet_m) < 100.0,
                "player number {player_number} spawned at {spawned_m:?}",
            );
        }
    }

    #[test]
    fn collision_damage_respects_bow_side_and_stern_strength() {
        let mut losses = Vec::new();
        for contact_x_m in [1.5, 0.0, -1.5] {
            let mut game_match = GameMatch::new(42);
            game_match.add_player("player-1".to_owned(), 1);
            game_match.apply_collision_damage("player-1", 580.0, contact_x_m);
            losses.push(100.0 - player(&game_match, "player-1").health);
        }

        assert!((losses[0] - 30.0).abs() < 1.0e-5);
        assert!((losses[1] - 60.0).abs() < 1.0e-5);
        assert!((losses[2] - 100.0).abs() < 1.0e-5);
    }

    #[test]
    fn gentle_contacts_publish_one_shared_impact_without_damage() {
        let mut game_match = GameMatch::new(42);
        assert_eq!(game_match.next_impact_id, 1);
        game_match.add_player("player-1".into(), 1);
        game_match.add_player("player-2".into(), 2);
        let contact = HullContact {
            first_boat: 0,
            second_boat: 1,
            impulse_magnitude_n_s: 12.0,
            first_contact_local_m: Vector::new(1.0, 0.0),
            second_contact_local_m: Vector::ZERO,
        };
        game_match.apply_hull_contacts(&[contact]);
        assert_eq!(game_match.players[0].health, BOAT_MAX_HEALTH);
        assert_eq!(game_match.players[0].last_hit_tick, None);
        assert_eq!(game_match.impacts.len(), 1);
        assert_eq!(game_match.impacts[0].impulse_n_s, 12.0);
        game_match.apply_hull_contacts(&[contact]);
        assert_eq!(game_match.impacts.len(), 1);
        game_match.apply_hull_contacts(&[]);
        game_match.tick += 1;
        game_match.apply_hull_contacts(&[contact]);
        assert_eq!(game_match.impacts.len(), 2);
        assert_ne!(game_match.impacts[0].id, game_match.impacts[1].id);
        let message = game_match.snapshot_for("player-1", &[0, 1]);
        let decoded =
            protocol::decode_server_message(&protocol::encode_server_message(&message).unwrap())
                .unwrap();
        assert_eq!(decoded, message);
        if let ServerMessage::Snapshot { impacts, .. } = decoded {
            assert_eq!(impacts.len(), 2);
        }

        game_match.players[0].wreck = true;
        for _ in 0..20 {
            game_match.apply_hull_contacts(&[]);
            game_match.apply_hull_contacts(&[contact]);
        }
        assert_eq!(game_match.impacts.len(), 16);
        game_match.tick += 31;
        game_match.apply_hull_contacts(&[]);
        assert!(game_match.impacts.is_empty());
        let zero = HullContact {
            impulse_magnitude_n_s: 0.0,
            ..contact
        };
        game_match.apply_hull_contacts(&[zero]);
        assert!(game_match.impacts.is_empty());
        game_match.apply_hull_contacts(&[contact]);
        assert_eq!(game_match.impacts.len(), 1);
    }

    #[test]
    fn collision_damage_applies_only_when_contact_begins() {
        let mut game_match = GameMatch::new(42);
        game_match.add_player("player-1".to_owned(), 1);
        game_match.add_player("player-2".to_owned(), 2);
        let contact = HullContact {
            first_boat: 0,
            second_boat: 1,
            impulse_magnitude_n_s: 180.0,
            first_contact_local_m: Vector::ZERO,
            second_contact_local_m: Vector::ZERO,
        };

        // A blow may take the first two ticks of a contact.
        game_match.apply_hull_contacts(&[contact]);
        game_match.apply_hull_contacts(&[contact]);
        let after_first_contact = player(&game_match, "player-1").health;
        game_match.apply_hull_contacts(&[contact]);
        assert_eq!(player(&game_match, "player-1").health, after_first_contact);

        game_match.apply_hull_contacts(&[]);
        game_match.apply_hull_contacts(&[contact]);
        assert!(player(&game_match, "player-1").health < after_first_contact);
    }

    #[test]
    fn a_ram_does_like_damage_wherever_within_a_tick_the_hulls_meet() {
        let speed_m_s = 4.0;
        let losses = (0..12)
            .map(|phase| {
                let start_m = 3.5 + speed_m_s / TICKS_PER_SECOND as f64 * f64::from(phase) / 12.0;
                let positions_m = [Vector::new(-start_m, 0.0), Vector::ZERO];
                let mut game_match = game_match_with_boats(WorldGeometry::default(), &positions_m);
                game_match.simulation = SharedSimulation::new();
                for (position_m, speed_m_s, angle_rad) in [
                    (positions_m[0], speed_m_s, 0.0),
                    (positions_m[1], 0.0, std::f64::consts::FRAC_PI_2),
                ] {
                    game_match.simulation.add_boat(
                        game_match.parameters,
                        BoatMotion {
                            position_m,
                            velocity_m_s: Vector::new(speed_m_s, 0.0),
                            angle_rad,
                            angular_velocity_rad_s: 0.0,
                            sail_angle_rad: 0.0,
                            sail_angular_velocity_rad_s: 0.0,
                            rudder_angle_rad: 0.0,
                            rudder_angular_velocity_rad_s: 0.0,
                        },
                    );
                }
                for _ in 0..30 {
                    let contacts = game_match.simulation.advance_controlled_with_environments(
                        &[simulation::Environment::default(); 2],
                        &[None, None],
                    );
                    game_match.apply_hull_contacts(&contacts);
                    game_match.tick += 1;
                }
                BOAT_MAX_HEALTH - game_match.players[1].health
            })
            .collect::<Vec<_>>();

        let least = losses.iter().copied().fold(f32::INFINITY, f32::min);
        let most = losses.iter().copied().fold(0.0, f32::max);
        assert!(least > 0.5 * most, "the struck boat lost {losses:?}");
    }

    #[test]
    fn hulls_that_stay_in_touch_after_a_ram_do_no_more_damage() {
        let mut game_match = GameMatch::new(42);
        game_match.add_player("player-1".to_owned(), 1);
        game_match.add_player("player-2".to_owned(), 2);
        let ram = HullContact {
            first_boat: 0,
            second_boat: 1,
            impulse_magnitude_n_s: 180.0,
            first_contact_local_m: Vector::ZERO,
            second_contact_local_m: Vector::ZERO,
        };
        game_match.apply_hull_contacts(&[ram]);
        let after_ram = player(&game_match, "player-1").health;

        // The solver may rest for a tick while the hulls still touch.
        game_match.apply_hull_contacts(&[HullContact {
            impulse_magnitude_n_s: 0.0,
            ..ram
        }]);
        game_match.apply_hull_contacts(&[ram]);

        assert_eq!(player(&game_match, "player-1").health, after_ram);
    }

    #[test]
    fn steering_is_prompt_again_soon_after_a_connection_hiccup() {
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &[Vector::ZERO]);
        let mut sent = 0;
        for tick in 1..=90 {
            // The network delivers the commands of ticks 20 to 32 together.
            if !(20..32).contains(&tick) {
                while sent < tick {
                    sent += 1;
                    game_match.set_input("player-1", sent, MotionIntent::default());
                }
            }
            game_match.advance();
        }

        let late = sent - player(&game_match, "player-1").acknowledged_input;
        assert!(late <= 1, "commands apply {late} ticks late");
    }

    #[test]
    fn a_backlog_of_commands_that_came_at_once_does_not_last() {
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &[Vector::ZERO]);
        let mut sent = 0;
        for tick in 0..60 {
            // The match stood still while the page sent on.
            for _ in 0..if tick == 20 { 30 } else { 1 } {
                sent += 1;
                game_match.set_input("player-1", sent, MotionIntent::default());
            }
            game_match.advance();
        }

        let late = sent - player(&game_match, "player-1").acknowledged_input;
        assert!(late <= 1, "commands apply {late} ticks late");
    }

    #[test]
    fn a_page_that_draws_five_frames_a_second_loses_no_commands() {
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &[Vector::ZERO]);
        for tick in 0..120 {
            if tick % 12 == 0 {
                for sequence in tick + 1..=tick + 12 {
                    game_match.set_input("player-1", sequence, MotionIntent::default());
                }
            }
            game_match.advance();

            assert_eq!(player(&game_match, "player-1").acknowledged_input, tick + 1);
        }
    }

    #[test]
    fn snapshots_hold_only_the_impacts_a_viewer_could_hear() {
        let mut game_match = game_match_with_boats(
            WorldGeometry::default(),
            &[0.0, 3.0, 400.0, 403.0].map(|x_m| Vector::new(x_m, 0.0)),
        );
        let contacts = [(0, 1), (2, 3)].map(|(first_boat, second_boat)| HullContact {
            first_boat,
            second_boat,
            impulse_magnitude_n_s: 12.0,
            first_contact_local_m: Vector::ZERO,
            second_contact_local_m: Vector::ZERO,
        });
        game_match.apply_hull_contacts(&contacts);

        let ServerMessage::Snapshot { impacts, .. } = session_for("player-1").snapshot(&game_match)
        else {
            unreachable!();
        };
        assert_eq!(
            impacts
                .iter()
                .map(|impact| impact.position_m)
                .collect::<Vec<_>>(),
            [[0.0, 0.0]]
        );
    }

    // A session that joined beside player-1 while it watched `watched`, in a
    // match with player-2 100 m from player-1.
    fn joined_while_watching(watched: &str) -> (GameMatch, SessionState) {
        let mut game_match = game_match_with_boats(
            WorldGeometry::default(),
            &[Vector::ZERO, Vector::new(100.0, 0.0)],
        );
        let mut session = session_for("");
        session.set_viewport(1, Some(watched.into()));
        session.join(&mut game_match, "Sailor".into(), 1, &mut 3);
        (game_match, session)
    }

    #[test]
    fn the_flight_after_joining_sees_back_to_the_watched_boat_for_three_seconds() {
        let (game_match, session) = joined_while_watching("player-1");
        assert_eq!(session.visible_boats(&game_match), vec![0, 2]);

        let (mut game_match, mut session) = joined_while_watching("player-2");
        assert_eq!(session.visible_boats(&game_match), vec![0, 1, 2]);

        // Joining again in a boat that still sails starts no other flight.
        game_match.tick += 2 * TICKS_PER_SECOND;
        session.join(&mut game_match, "Sailor".into(), 1, &mut 4);
        assert_eq!(session.visible_boats(&game_match), vec![0, 1, 2]);

        game_match.tick += TICKS_PER_SECOND;
        assert_eq!(session.visible_boats(&game_match), vec![0, 2]);
    }

    #[test]
    fn a_flight_ends_with_its_boat() {
        let (mut game_match, mut session) = joined_while_watching("player-2");
        session.leave_boat(&mut game_match, "player-3");
        assert_eq!(session.visible_boats(&game_match), vec![1], "left");

        let (mut game_match, session) = joined_while_watching("player-2");
        game_match.apply_collision_damage("player-3", 2000.0, -1.5);
        assert_eq!(session.visible_boats(&game_match), vec![1], "wrecked");
    }

    #[test]
    fn the_oldest_wreck_makes_room_in_a_full_match() {
        let mut game_match = GameMatch::new(42);
        let mut next = 1;
        let mut visitor = session_for("");
        visitor.boat_id = None;
        for _ in 0..MAX_MATCH_BOATS {
            visitor.join(&mut game_match, "Visitor".into(), 1, &mut next);
            let boat_id = visitor.boat_id.clone().unwrap();
            visitor.leave_boat(&mut game_match, &boat_id);
            game_match.tick += 1;
        }

        let mut newcomer = session_for("");
        newcomer.boat_id = None;
        newcomer.join(&mut game_match, "Newcomer".into(), 1, &mut next);

        assert_eq!(newcomer.boat_id.as_deref(), Some("player-65"));
        assert_eq!(game_match.players.len(), MAX_MATCH_BOATS);
        assert_eq!(game_match.players[0].id, "player-2");
    }

    #[test]
    fn a_silent_players_order_lapses_after_a_second() {
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &[Vector::ZERO]);
        let order = |game_match: &GameMatch| {
            let ServerMessage::Snapshot { boats, .. } = game_match.snapshot_for("player-1", &[0])
            else {
                unreachable!();
            };
            [boats[0].forward, boats[0].turn].map(Option::unwrap)
        };
        game_match.set_input(
            "player-1",
            1,
            MotionIntent {
                forward: 1.0,
                turn: -1.0,
            },
        );
        for _ in 0..TICKS_PER_SECOND / 2 {
            game_match.advance();
        }
        assert_eq!(order(&game_match), [1.0, -1.0]);

        for _ in 0..TICKS_PER_SECOND {
            game_match.advance();
        }
        assert_eq!(order(&game_match), [0.0, 0.0]);
    }

    #[test]
    fn a_blow_split_between_two_ticks_does_the_damage_of_a_whole_one() {
        let health_after = |impulses_n_s: &[f64]| {
            let mut game_match = GameMatch::new(42);
            game_match.add_player("player-1".to_owned(), 1);
            game_match.add_player("player-2".to_owned(), 2);
            for &impulse_magnitude_n_s in impulses_n_s {
                game_match.apply_hull_contacts(&[HullContact {
                    first_boat: 0,
                    second_boat: 1,
                    impulse_magnitude_n_s,
                    first_contact_local_m: Vector::ZERO,
                    second_contact_local_m: Vector::ZERO,
                }]);
            }
            player(&game_match, "player-1").health
        };

        let whole = health_after(&[340.0]);
        assert!(whole < BOAT_MAX_HEALTH);
        for split in [[40.0, 300.0], [140.0, 200.0], [300.0, 40.0]] {
            assert!((health_after(&split) - whole).abs() < 1e-3, "{split:?}");
        }
    }

    #[test]
    fn a_boat_adrift_is_removed_after_half_a_minute() {
        let mut game_match = game_match_with_boats(WorldGeometry::default(), &[Vector::ZERO]);
        game_match.players[0].key = Some(7);
        game_match.set_adrift("player-1");

        game_match.tick = 30 * TICKS_PER_SECOND - 1;
        game_match.advance();
        assert_eq!(game_match.live_players().len(), 1);

        game_match.advance();
        assert!(game_match.players.is_empty());
        assert_eq!(game_match.reclaim(7), None);
    }

    #[test]
    fn a_boat_adrift_keeps_its_place_in_a_full_match() {
        let mut game_match = GameMatch::new(42);
        let mut next = 1;
        for _ in 0..MAX_MATCH_BOATS {
            let mut visitor = session_for("");
            visitor.boat_id = None;
            visitor.join(&mut game_match, "Visitor".into(), 1, &mut next);
            game_match.set_adrift(visitor.boat_id.as_ref().unwrap());
        }
        let mut newcomer = session_for("");
        newcomer.boat_id = None;
        newcomer.join(&mut game_match, "Newcomer".into(), 1, &mut next);
        assert_eq!(newcomer.boat_id, None);

        let tick = game_match.tick;
        game_match.players[63].make_wreck(tick);
        newcomer.join(&mut game_match, "Newcomer".into(), 1, &mut next);
        assert!(newcomer.boat_id.is_some());
        assert!(game_match.players.iter().all(|boat| boat.id != "player-64"));
        assert_eq!(game_match.players.len(), MAX_MATCH_BOATS);
    }

    #[test]
    fn a_player_who_joined_again_cannot_reclaim_their_old_wreck() {
        let mut game_match = GameMatch::new(42);
        let mut next = 1;
        let mut session = session_for("");
        session.boat_id = None;
        session.key = Some(7);
        session.join(&mut game_match, "Sailor".into(), 1, &mut next);
        game_match.apply_collision_damage("player-1", 2000.0, -1.5);
        session.join(&mut game_match, "Sailor".into(), 1, &mut next);

        assert_eq!(game_match.reclaim(7).as_deref(), Some("player-2"));
        game_match.remove_player("player-2");
        assert_eq!(game_match.reclaim(7), None);
    }

    #[test]
    fn longitude_wrapped_interest_excludes_the_opposite_pole() {
        let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let game_match = game_match_with_boats(
            world,
            &[
                Vector::new(3_999.0, 3_999.0),
                Vector::new(-3_999.0, 3_997.0),
                Vector::new(-3_980.0, 3_978.0),
                Vector::new(-3_999.0, -3_999.0),
            ],
        );

        assert_eq!(
            session_for("player-1").visible_boats(&game_match),
            vec![0, 1]
        );
        let ServerMessage::Snapshot { boats, .. } =
            game_match.snapshot_for("player-1", &[0, 1, 2, 3])
        else {
            unreachable!();
        };
        assert!(boats[1].forward.is_some());
        assert!(boats[1].turn.is_some());
        assert!(boats[2].forward.is_none());
        assert!(boats[2].turn.is_none());
        assert!(boats[3].forward.is_none());
        assert!(boats[3].turn.is_none());
    }

    #[test]
    fn spectator_target_controls_interest_but_never_an_alive_players_camera() {
        let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let mut game_match = game_match_with_boats(world, &[Vector::ZERO, Vector::new(400.0, 0.0)]);
        let mut spectator = session_for("");
        spectator.set_viewport(2, Some("player-2".into()));
        assert_eq!(spectator.visible_boats(&game_match), vec![1]);
        spectator.set_viewport(1, Some("player-1".into()));
        assert_eq!(spectator.visible_boats(&game_match), vec![1]);
        let mut owner = session_for("player-1");
        owner.set_viewport(1, Some("player-2".into()));
        assert_eq!(owner.visible_boats(&game_match), vec![0]);
        game_match.players[0].wreck = true;
        assert_eq!(owner.visible_boats(&game_match), vec![1]);
        if let ServerMessage::Snapshot {
            controlled_boat_id,
            boats,
            focus_m,
            ..
        } = owner.snapshot(&game_match)
        {
            assert_eq!(controlled_boat_id.as_deref(), Some("player-1"));
            assert_eq!(focus_m, [400.0, 0.0]);
            assert!(boats.iter().any(|boat| boat.id == "player-1" && boat.wreck));
        } else {
            panic!("expected snapshot");
        }
        game_match.players[1].wreck = true;
        assert_eq!(owner.visible_boats(&game_match), vec![0]);
    }

    #[test]
    fn destroyed_and_abandoned_wrecks_founder_and_free_the_match_capacity() {
        let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let positions = (0..MAX_MATCH_BOATS)
            .map(|boat| Vector::new(10.0 * (boat % 8) as f64, 10.0 * (boat / 8) as f64))
            .collect::<Vec<_>>();
        let mut game_match = game_match_with_boats(world, &positions);
        session_for("player-1").leave_boat(&mut game_match, "player-1");
        for boat in 2..=MAX_MATCH_BOATS {
            game_match.apply_collision_damage(&format!("player-{boat}"), 2000.0, -1.5);
        }
        let spectator = session_for("");

        game_match.tick = WRECK_FOUNDERING_TICKS - 1;
        game_match.advance();
        assert!(!game_match.has_player_capacity());
        assert!(!spectator.visible_boats(&game_match).is_empty());

        game_match.advance();
        assert!(game_match.has_player_capacity());
        assert!(spectator.visible_boats(&game_match).is_empty());
    }

    #[test]
    fn owner_spectates_the_live_match_once_its_wreck_founders() {
        let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
        let mut game_match = game_match_with_boats(world, &[Vector::ZERO, Vector::new(400.0, 0.0)]);
        game_match.apply_collision_damage("player-1", 2000.0, -1.5);
        let owner = session_for("player-1");

        game_match.tick = WRECK_FOUNDERING_TICKS;
        game_match.advance();

        let ServerMessage::Snapshot {
            controlled_boat_id,
            boats,
            focus_m,
            ..
        } = owner.snapshot(&game_match)
        else {
            unreachable!();
        };
        assert_eq!(controlled_boat_id, None);
        assert_eq!(
            boats
                .iter()
                .map(|boat| boat.id.as_str())
                .collect::<Vec<_>>(),
            ["player-2"]
        );
        assert_eq!(focus_m, [boats[0].x, boats[0].y]);
    }

    #[test]
    fn collision_damage_and_wreck_outcome_match_across_the_x_seam() {
        let central = ram_result(Vector::ZERO, 6.0, 2.5);
        let seam = ram_result(Vector::new(4_000.0, 0.0), 6.0, 2.5);

        assert!((central.1[0] - seam.1[0]).abs() < 1.0);
        assert!((central.1[1] - seam.1[1]).abs() < 1.0);
        assert_eq!(central.2, seam.2);
    }

    #[test]
    fn bounded_high_speed_collision_damage_matches_across_the_x_seam() {
        let central = ram_result(Vector::ZERO, 10_000.0, 8.0);
        let seam = ram_result(Vector::new(4_000.0, 0.0), 10_000.0, 8.0);

        assert!(central.0 > 0.0);
        assert!((central.0 - seam.0).abs() < 5.0);
        assert_eq!(central.1, seam.1);
        assert_eq!(central.2, seam.2);
    }

    #[test]
    fn destroyed_boat_becomes_a_spectated_wreck_that_outlives_its_owner() {
        let mut game_match = GameMatch::new(42);
        game_match.add_player("player-1".to_owned(), 1);
        game_match.set_input(
            "player-1",
            1,
            MotionIntent {
                forward: 1.0,
                turn: 1.0,
            },
        );
        game_match.apply_collision_damage("player-1", 2000.0, -1.5);

        let destroyed = player(&game_match, "player-1");
        assert_eq!(destroyed.health, 0.0);
        assert_eq!(destroyed.last_hit_tick, Some(0));
        assert!(destroyed.wreck);
        assert_eq!(destroyed.intent, MotionIntent::default());
        assert!(destroyed.pending_inputs.is_empty());

        game_match.remove_player("player-1");
        assert!(
            game_match
                .players
                .iter()
                .any(|player| player.id == "player-1")
        );
        let ServerMessage::Snapshot { boats, .. } = game_match.snapshot_for("player-1", &[0])
        else {
            unreachable!();
        };
        assert_eq!(boats[0].health, 0.0);
        assert_eq!(boats[0].last_hit_tick, Some(0));
        assert!(boats[0].wreck);

        game_match.advance();
        let ServerMessage::Snapshot { boats, .. } = game_match.snapshot_for("player-1", &[0])
        else {
            unreachable!();
        };
        assert_eq!(boats[0].health, 0.0);
        assert!(boats[0].wreck);
    }
}
