//! What an old client and a new server must agree on, recorded per protocol
//! version: the bytes of the messages, the world a seed gives, a sail through
//! it, and boats that run aground. To record them anew for a new version, copy
//! the values that the failing test prints.

use game::{
    dinghy_parameters, procedural_match_environment, procedural_terrain_elevation_m, sailor_targets,
};
use physics::prelude::Vector;
use protocol::{
    BoatSnapshot, ClientMessage, CloseReason, HullImpact, PROTOCOL_VERSION, PlayerSummary,
    ServerMessage, WorldGeometry, encode_client_message, encode_server_message,
};
use simulation::{BoatMotion, Environment, MotionIntent, SharedSimulation, TICKS_PER_SECOND};

const SEED: u64 = 42;

const RECORDED_VERSION: u8 = 29;
const RECORDED_MESSAGES: [&str; 8] = [
    "0004416e6e6502",
    "01040000003f000080be",
    "02060000a042010162",
    "030162",
    "00016104000000000040ef40000000000040ef4001",
    "0105010161000000000000f03f000000000000004001016104416e6e650000c040010701000000000000204000000000000022400000000000002440000000000000264000000000000028400000000000002a400000000000002c400000000000002e4000000000000030400000000000003140010000003f01000080be01240101016104416e6e65010162011314000000000000354000000000000036400000b841",
    "0202",
    "031801",
];
const RECORDED_WORLD: [[f64; 8]; 16] = [
    [
        -1285.5757, 1285.9098, 23.9325, 3.9472, 0.1973, 0.2736, -0.6636, -0.0504,
    ],
    [
        -49.1931, 48.4185, 2.5120, -2.5057, 0.4537, -0.2231, -0.3498, 0.3273,
    ],
    [
        -112.4720, 112.5223, 1.5889, 1.6133, -0.3199, -0.0711, 0.0184, -0.0667,
    ],
    [
        -3000.0000, 0.0000, 1.2990, 8.6449, 0.0000, 0.0000, 0.0000, 0.0000,
    ],
    [
        -343.1837, 342.5446, -0.6029, 4.5003, 0.1776, 0.0075, -0.0848, 0.2344,
    ],
    [
        -69.7343, 70.1303, 5.9704, -0.0683, -0.0789, -0.2018, -0.1668, -0.0765,
    ],
    [
        -3000.0000, 2999.4462, 0.1932, -0.6359, 0.0515, 0.0151, 0.0042, -0.0141,
    ],
    [
        -89.8168, 0.0000, 3.9809, -0.3136, 0.0000, 0.0000, 0.0000, 0.0000,
    ],
    [
        -4.0860, 3.7900, 3.8398, -0.3507, -0.1626, -0.0379, -0.5850, 0.2624,
    ],
    [
        -820.9348, 819.9787, -1.7225, 5.3219, 0.1344, 0.0909, -0.2839, 0.1619,
    ],
    [
        -456.7253, 456.7803, 0.6817, -5.2473, -0.3011, 0.0310, -0.2319, 0.6682,
    ],
    [
        -295.5025, 0.0000, -4.6516, 0.7869, 0.0000, 0.0000, 0.0000, 0.0000,
    ],
    [
        -2480.9973, 2481.2860, 9.2494, 6.0476, -0.2329, 0.2348, 0.3124, 0.5158,
    ],
    [
        -123.5129, 123.2132, -10.4946, -6.0395, 1.0585, 0.4546, -0.0824, -0.3489,
    ],
    [
        -827.0775, 825.9390, 6.1414, -3.5129, 0.1712, -0.3101, -0.1021, -0.0819,
    ],
    [
        -1101.7269, 1101.6522, -12.4578, 5.9655, 0.3490, -0.0158, -0.2977, -0.2042,
    ],
];
const RECORDED_SAIL: [[f64; 5]; 2] = [
    [15.0675, 10.8626, -2.5381, 0.5065, -0.5226],
    [19.4302, 2.8655, -0.5998, -0.7800, 0.1716],
];
const RECORDED_GROUNDINGS: [[f64; 3]; 3] = [
    [10.4104, -0.3958, -0.2257],
    [-0.0004, -0.0009, 0.0009],
    [0.9321, 0.7592, -0.1927],
];

#[test]
fn what_clients_and_servers_share_changes_only_with_the_protocol_version() {
    let (messages, world, sail, groundings) = (messages(), world(), sail(), groundings());
    let same = messages == RECORDED_MESSAGES
        && close(&world, &RECORDED_WORLD)
        && close(&sail, &RECORDED_SAIL)
        && close(&groundings, &RECORDED_GROUNDINGS);
    let recording = format!(
        "const RECORDED_VERSION: u8 = {PROTOCOL_VERSION};\n\
         const RECORDED_MESSAGES: [&str; {}] = {messages:?};\n\
         const RECORDED_WORLD: [[f64; 8]; {}] = {world:.4?};\n\
         const RECORDED_SAIL: [[f64; 5]; {}] = {sail:.4?};\n\
         const RECORDED_GROUNDINGS: [[f64; 3]; {}] = {groundings:.4?};\n",
        messages.len(),
        world.len(),
        sail.len(),
        groundings.len(),
    );
    assert!(
        same || PROTOCOL_VERSION != RECORDED_VERSION,
        "The messages, the world or the way a boat sails changed, so pages still open on \
         version {PROTOCOL_VERSION} would disagree with the server. Raise PROTOCOL_VERSION in \
         crates/protocol/src/lib.rs, unless it is already higher than on origin/master, the \
         published version. Then replace the recorded values in this file and run cargo \
         fmt:\n\n{recording}",
    );
    assert_eq!(
        PROTOCOL_VERSION, RECORDED_VERSION,
        "Replace the recorded values in this file with the new version's and run cargo \
         fmt:\n\n{recording}",
    );
}

/// Machines round differently in the last digits, which a sail amplifies
/// little; a change to the game moves some value by more than a thousandth.
fn close<const N: usize>(actual: &[[f64; N]], recorded: &[[f64; N]]) -> bool {
    actual.len() == recorded.len()
        && actual
            .as_flattened()
            .iter()
            .zip(recorded.as_flattened())
            .all(|(actual, recorded)| (actual - recorded).abs() <= 0.001 * (1.0 + recorded.abs()))
}

/// Every message's bytes after the version, in hexadecimal.
fn messages() -> Vec<String> {
    let client = [
        ClientMessage::Join {
            nickname: "Anne".into(),
            input_sequence: 1,
        },
        ClientMessage::Input {
            sequence: 2,
            forward: 0.5,
            turn: -0.25,
        },
        ClientMessage::Viewport {
            sequence: 3,
            radius: 80.0,
            spectator_target: Some("b".into()),
        },
        ClientMessage::LeaveBoat {
            boat_id: "b".into(),
        },
    ];
    let server = [
        ServerMessage::Welcome {
            player_id: "a".into(),
            match_seed: 4,
            world_geometry: WorldGeometry::default(),
        },
        ServerMessage::Snapshot {
            tick: 5,
            controlled_boat_id: Some("a".into()),
            focus_m: [1.0, 2.0],
            boats: vec![BoatSnapshot {
                id: "a".into(),
                nickname: "Anne".into(),
                health: 6.0,
                last_hit_tick: Some(7),
                wreck: true,
                x: 8.0,
                y: 9.0,
                vx: 10.0,
                vy: 11.0,
                angle: 12.0,
                angular_velocity: 13.0,
                sail: 14.0,
                sail_angular_velocity: 15.0,
                rudder: 16.0,
                rudder_angular_velocity: 17.0,
                forward: Some(0.5),
                turn: Some(-0.25),
                acknowledged_input: Some(18),
            }],
            players: Some(vec![PlayerSummary {
                id: "a".into(),
                nickname: "Anne".into(),
            }]),
            removed_player_ids: vec!["b".into()],
            impacts: vec![HullImpact {
                id: 19,
                tick: 20,
                position_m: [21.0, 22.0],
                impulse_n_s: 23.0,
            }],
        },
        ServerMessage::Closing(CloseReason::InvalidMessage),
        ServerMessage::Places {
            tick: 24,
            boat_free: true,
        },
    ];
    // Where a new message stops these from compiling, add it to the list above
    // too.
    for message in &client {
        match message {
            ClientMessage::Join { .. }
            | ClientMessage::Input { .. }
            | ClientMessage::Viewport { .. }
            | ClientMessage::LeaveBoat { .. } => {}
        }
    }
    for message in &server {
        match message {
            ServerMessage::Welcome { .. }
            | ServerMessage::Snapshot { .. }
            | ServerMessage::Closing(_)
            | ServerMessage::Places { .. } => {}
        }
    }
    client
        .iter()
        .map(|message| encode_client_message(message).unwrap())
        .chain(
            server
                .iter()
                .map(|message| encode_server_message(message).unwrap()),
        )
        .map(|bytes| {
            bytes[1..]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .collect()
}

/// Ground height, depth, wind, water velocity and wave acceleration at places
/// all over the world and times all over the year.
fn world() -> Vec<[f64; 8]> {
    let geometry = WorldGeometry::default();
    (1..=16)
        .map(|index| {
            let fraction = |step: f64| (f64::from(index) * step).fract();
            let position_m = Vector::new(
                (fraction(0.618_034) - 0.5) * geometry.width_m(),
                (fraction(0.754_878) - 0.5) * geometry.height_m(),
            );
            let tick = (fraction(0.569_840) * 365.0 * 86_400.0) as u64 * TICKS_PER_SECOND;
            let environment = procedural_match_environment(geometry, SEED, tick, position_m, 0.7);
            [
                f64::from(procedural_terrain_elevation_m(
                    geometry,
                    SEED,
                    position_m.as_vec2(),
                )),
                environment.water_depth_m,
                environment.true_wind_velocity_m_s.x,
                environment.true_wind_velocity_m_s.y,
                environment.true_water_velocity_m_s.x,
                environment.true_water_velocity_m_s.y,
                environment.wave_acceleration_m_s2.x,
                environment.wave_acceleration_m_s2.y,
            ]
        })
        .collect()
}

/// Displacement, heading, sail and rudder of a boat that sails for ten seconds,
/// turns for ten, and of a wreck in its way.
fn sail() -> Vec<[f64; 5]> {
    let geometry = WorldGeometry::default();
    let start_m = Vector::new(0.0, 6_000.0);
    let mut simulation = SharedSimulation::new_with_world_geometry(geometry);
    let motion = BoatMotion {
        position_m: start_m,
        velocity_m_s: Vector::new(2.0, 0.0),
        angle_rad: 0.0,
        angular_velocity_rad_s: 0.0,
        sail_angle_rad: 0.0,
        sail_angular_velocity_rad_s: 0.0,
        rudder_angle_rad: 0.0,
        rudder_angular_velocity_rad_s: 0.0,
    };
    let parameters = dinghy_parameters();
    let boats = [
        motion,
        BoatMotion {
            position_m: start_m + Vector::new(8.0, 0.5),
            velocity_m_s: Vector::ZERO,
            angle_rad: 1.5,
            ..motion
        },
    ]
    .map(|motion| simulation.add_boat(parameters, motion));
    for tick in 0..20 * TICKS_PER_SECOND {
        let motions = boats.map(|boat| simulation.motion(boat));
        let environments = motions.map(|motion| {
            procedural_match_environment(geometry, SEED, tick, motion.position_m, motion.angle_rad)
        });
        let intent = MotionIntent {
            forward: 1.0,
            turn: if tick < 10 * TICKS_PER_SECOND {
                0.0
            } else {
                1.0
            },
        };
        let targets = sailor_targets(parameters, motions[0], environments[0], intent);
        simulation.advance_controlled_with_environments(&environments, &[Some(targets), None]);
    }
    boats
        .map(|boat| {
            let motion = simulation.motion(boat);
            let sailed_m = motion.position_m - start_m;
            [
                sailed_m.x,
                sailed_m.y,
                motion.angle_rad,
                motion.sail_angle_rad,
                motion.rudder_angle_rad,
            ]
        })
        .to_vec()
}

/// Displacement and heading of three resting boats that set sail in a steady
/// wind, each in shallower water. The ground slows the first and holds the
/// second; the third slips once before it holds. Kinetic friction sets how far
/// the first gets, static friction whether the others move.
fn groundings() -> Vec<[f64; 3]> {
    let parameters = dinghy_parameters();
    [0.95, 0.89, 0.86]
        .map(|depth_in_drafts| {
            let environment = Environment {
                true_wind_velocity_m_s: Vector::new(0.0, 8.0),
                water_depth_m: depth_in_drafts * parameters.draft_m,
                ..Environment::default()
            };
            let mut simulation =
                SharedSimulation::new_with_world_geometry(WorldGeometry::default());
            let boat = simulation.add_boat(
                parameters,
                BoatMotion {
                    position_m: Vector::ZERO,
                    velocity_m_s: Vector::ZERO,
                    angle_rad: 0.0,
                    angular_velocity_rad_s: 0.0,
                    sail_angle_rad: 0.0,
                    sail_angular_velocity_rad_s: 0.0,
                    rudder_angle_rad: 0.0,
                    rudder_angular_velocity_rad_s: 0.0,
                },
            );
            let intent = MotionIntent {
                forward: 1.0,
                turn: 0.0,
            };
            for _ in 0..10 * TICKS_PER_SECOND {
                let targets =
                    sailor_targets(parameters, simulation.motion(boat), environment, intent);
                simulation.advance_controlled_with_environments(&[environment], &[Some(targets)]);
            }
            let motion = simulation.motion(boat);
            [motion.position_m.x, motion.position_m.y, motion.angle_rad]
        })
        .to_vec()
}
