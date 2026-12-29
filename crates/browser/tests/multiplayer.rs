use browser::{MultiplayerClient, boat_scene};
use game::{dinghy_parameters, procedural_match_environment, sailor_targets};
use protocol::{BoatSnapshot, ClientMessage, PlayerSummary, ServerMessage};
use rapier2d_f64::glamx::Vec2 as Vector;
use rapier2d_f64::prelude::Vector as PhysicsVector;
use simulation::{
    BoatMotion, MotionIntent, SharedSimulation, TICKS_PER_SECOND, WorldGeometry, apparent_flow,
};

const TICK_SECONDS: f64 = 1.0 / TICKS_PER_SECOND as f64;

fn boat(id: &str, x: f64) -> BoatSnapshot {
    BoatSnapshot {
        id: id.to_owned(),
        nickname: "Sailor".into(),
        health: 100.0,
        last_hit_tick: None,
        wreck: false,
        x,
        y: 2.0,
        vx: 3.0,
        vy: 4.0,
        angle: 0.5,
        angular_velocity: 0.1,
        sail: 0.2,
        sail_angular_velocity: -0.1,
        rudder: -0.3,
        rudder_angular_velocity: 0.2,
        forward: Some(0.75),
        turn: Some(-0.25),
        acknowledged_input: (id == "player-1").then_some(4),
    }
}

#[test]
fn multiplayer_client_discards_boats_omitted_from_interest() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![boat("player-1", 0.0), boat("player-2", 10.0)],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    assert_eq!(client.player_id(), Some("player-1"));
    assert!(client.boat("player-2").is_some());
    assert_eq!(client.scenes().len(), 2);

    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![boat("player-1", 1.0)],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    assert!(client.boat("player-2").is_none());
    assert_eq!(client.scenes().len(), 1);
}

#[test]
fn multiplayer_client_emits_clamped_sequenced_input_at_fixed_ticks() {
    let mut client = MultiplayerClient::new();
    client.set_motion_intent(2.0, -2.0);
    assert!(client.take_inputs(TICK_SECONDS).is_empty());
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });

    client.accept(ServerMessage::Snapshot {
        tick: 0,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![boat("player-1", 0.0)],
        removed_player_ids: vec![],
        impacts: Vec::new(),
    });
    client.set_motion_intent(2.0, -2.0);

    assert!(client.take_inputs(TICK_SECONDS / 2.0).is_empty());
    assert_eq!(
        client.take_inputs(TICK_SECONDS / 2.0),
        vec![ClientMessage::Input {
            sequence: 1,
            forward: 1.0,
            turn: -1.0,
        }]
    );
    assert_eq!(
        client.take_inputs(2.0 * TICK_SECONDS),
        vec![
            ClientMessage::Input {
                sequence: 2,
                forward: 1.0,
                turn: -1.0,
            },
            ClientMessage::Input {
                sequence: 3,
                forward: 1.0,
                turn: -1.0,
            },
        ]
    );
}

#[test]
fn multiplayer_client_sends_viewport_only_when_connected_and_changed() {
    let mut client = MultiplayerClient::new();
    client.select_spectator(Some("player-2".into()));
    assert_eq!(client.update_viewport(), None);

    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    assert_eq!(
        client.update_viewport(),
        Some(ClientMessage::Viewport {
            sequence: 1,
            spectator_target: Some("player-2".into()),
        })
    );
    assert_eq!(client.update_viewport(), None);
    client.select_spectator(None);
    assert_eq!(
        client.update_viewport(),
        Some(ClientMessage::Viewport {
            sequence: 2,
            spectator_target: None,
        })
    );

    client.select_spectator(Some("player-2".into()));
    client.disconnect();
    assert_eq!(client.update_viewport(), None);
}

#[test]
fn after_a_disconnect_boats_sail_on_for_a_second_and_then_drift() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 4.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", 6.0);
    remote.y = 0.0;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let connected_position_m = client.camera_m().unwrap();

    client.disconnect();
    client.set_motion_intent(1.0, 1.0);

    assert!(client.take_inputs(0.25).is_empty());
    assert!(client.camera_m().unwrap().x > connected_position_m.x);
    assert_eq!(client.player_id(), Some("player-1"));
    assert!(client.scenes().iter().all(|boat| !boat.wreck));
    let steered_rad = client.rudder_angle_rad().unwrap().abs();
    assert!(steered_rad > 0.05, "steered {steered_rad}");
    for _ in 0..12 {
        client.take_inputs(0.25);
    }
    let adrift_rad = client.rudder_angle_rad().unwrap().abs();
    assert!(adrift_rad < 0.5 * steered_rad, "{steered_rad} {adrift_rad}");
}

#[test]
fn destroyed_player_spectates_their_passive_wreck_without_sending_input() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 2.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.health = 0.0;
    local.wreck = true;
    local.acknowledged_input = Some(0);
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let initial_position_m = client.camera_m().unwrap();
    client.set_motion_intent(1.0, 1.0);

    assert!(client.take_inputs(0.25).is_empty());
    assert!(client.camera_m().unwrap().x > initial_position_m.x);
    assert_eq!(client.health(), Some(0.0));
    assert!(client.scenes()[0].wreck);
}

#[test]
fn destroyed_player_spectates_the_match_once_their_wreck_founders() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.health = 0.0;
    local.wreck = true;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 2.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: None,
        focus_m: [400.0, 2.0],
        players: None,
        boats: vec![boat("player-2", 400.0)],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.set_motion_intent(1.0, 1.0);

    assert!(client.take_inputs(0.25).is_empty());
    assert_eq!(client.player_id(), None);
    assert_eq!(client.health(), None);
    assert!(client.boat("player-1").is_none());
    assert_eq!(client.camera_m().unwrap().x, 400.0);
    let scenes = client.scenes();
    assert_eq!(scenes.len(), 1);
    assert_eq!(scenes[0].id.as_deref(), Some("player-2"));
}

#[test]
fn wrecks_that_founder_in_view_sink_for_the_players_who_saw_them_afloat() {
    let snapshot = |tick, boats| ServerMessage::Snapshot {
        tick,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 2.0],
        players: None,
        boats,
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    let joined = || {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client
    };
    let wreck = |id, x| BoatSnapshot {
        wreck: true,
        ..boat(id, x)
    };
    let foundering = |client: &MultiplayerClient| {
        client
            .scenes()
            .into_iter()
            .filter(|scene| !scene.is_local)
            .map(|scene| (scene.id.unwrap(), scene.wreck, scene.foundering_seconds))
            .collect::<Vec<_>>()
    };

    let mut client = joined();
    client.accept(snapshot(
        1,
        vec![
            boat("player-1", 0.0),
            wreck("foundering", 10.0),
            wreck("leaving-view", 40.0),
            boat("quitting", 12.0),
        ],
    ));
    client.accept(snapshot(2, vec![boat("player-1", 0.0)]));
    client.take_inputs(0.5);
    assert_eq!(
        foundering(&client),
        [("foundering".to_owned(), true, 0.5)],
        "only a wreck lost within view sinks"
    );
    client.accept(snapshot(3, vec![boat("player-1", 0.0)]));
    assert_eq!(foundering(&client).len(), 1);
    client.take_inputs(10.0);
    assert!(foundering(&client).is_empty());

    let mut client = joined();
    client.accept(snapshot(
        1,
        vec![boat("player-1", 0.0), wreck("foundering", 10.0)],
    ));
    client.accept(snapshot(2, vec![boat("player-1", 0.0)]));
    let mut moved_m = || {
        let bow_m = |client: &MultiplayerClient| {
            let scenes = client.scenes();
            let sinking = scenes.iter().find(|scene| !scene.is_local);
            sinking.unwrap().hull_m[0]
        };
        let before = bow_m(&client);
        client.take_inputs(1.0);
        bow_m(&client).distance(before)
    };
    let first_m = moved_m();
    let later_m = (0..4).map(|_| moved_m()).last().unwrap();
    assert!(
        first_m > 0.0 && later_m < 0.1 * first_m,
        "a sinking wreck stops: {first_m} m in its first second, {later_m} m in its fifth"
    );

    let mut late = joined();
    late.accept(snapshot(3, vec![boat("player-1", 0.0)]));
    assert!(foundering(&late).is_empty());
}

#[test]
fn a_wreck_that_founders_as_the_view_changes_sinks() {
    let snapshot = |tick, own: Option<&str>, boats, players: &[&str]| ServerMessage::Snapshot {
        tick,
        controlled_boat_id: own.map(Into::into),
        focus_m: [0.0, 2.0],
        players: Some(
            players
                .iter()
                .map(|id| PlayerSummary {
                    id: (*id).into(),
                    nickname: "Sailor".into(),
                })
                .collect(),
        ),
        boats,
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    for (change, next) in [
        (
            "the player joins",
            snapshot(2, Some("own"), vec![boat("own", 0.0)], &["watched", "own"]),
        ),
        ("the watched player leaves", snapshot(2, None, vec![], &[])),
    ] {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "session".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        let wreck = BoatSnapshot {
            wreck: true,
            ..boat("wreck", 10.0)
        };
        client.accept(snapshot(1, None, vec![wreck], &["watched"]));
        client.select_spectator(Some("watched".into()));
        client.accept(next);
        client.take_inputs(0.5);
        assert!(
            client.scenes().iter().any(|scene| {
                scene.id.as_deref() == Some("wreck") && scene.foundering_seconds == 0.5
            }),
            "{change}"
        );
    }
}

#[test]
fn multiplayer_client_derives_camera_and_scenes_from_authoritative_state() {
    let mut client = MultiplayerClient::new();
    let world_geometry = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry,
    });
    client.accept(ServerMessage::Snapshot {
        tick: 9,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![boat("player-1", 7.0), boat("player-2", 10.0)],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    assert_eq!(client.tick(), Some(9));
    assert_eq!(client.health(), Some(100.0));
    assert_eq!(client.camera_m().unwrap().x, 7.0);
    assert_eq!(client.camera_m().unwrap().y, 2.0);
    let environment = procedural_match_environment(
        world_geometry,
        42,
        9,
        client.camera_m().unwrap().as_dvec2(),
        0.5,
    );
    assert_ne!(
        environment,
        procedural_match_environment(
            WorldGeometry::default(),
            42,
            9,
            client.camera_m().unwrap().as_dvec2(),
            0.5,
        )
    );
    let scenes = client.scenes();
    assert_eq!(scenes.len(), 2);
    assert_eq!(
        scenes[0].apparent_wind_velocity_m_s,
        apparent_flow(
            environment.true_wind_velocity_m_s,
            PhysicsVector::new(3.0, 4.0)
        )
        .as_vec2(),
    );
}

#[test]
fn multiplayer_client_adds_one_local_apparent_wind_windsock() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 7.0);
    local.y = 2.0;
    client.accept(ServerMessage::Snapshot {
        tick: 9,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone(), boat("player-2", 10.0)],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    let scenes = client.scenes();
    assert_eq!(
        scenes
            .iter()
            .filter(|scene| scene.windsock.is_some())
            .count(),
        1
    );
    let local_scene = scenes.iter().find(|scene| scene.is_local).unwrap();
    let windsock = local_scene.windsock.unwrap();
    let position_m = PhysicsVector::new(local.x, local.y);
    assert_eq!(windsock.anchor_m, local_scene.hull_m[0]);
    assert_eq!(
        windsock.apparent_wind_velocity_m_s,
        apparent_flow(
            procedural_match_environment(WorldGeometry::default(), 42, 9, position_m, local.angle)
                .true_wind_velocity_m_s,
            PhysicsVector::new(local.vx, local.vy),
        )
        .as_vec2()
    );
}

#[test]
fn multiplayer_client_exposes_the_match_configuration() {
    let mut client = MultiplayerClient::new();
    assert_eq!(client.match_seed(), None);
    assert_eq!(client.world_geometry(), None);

    let world_geometry = WorldGeometry::new(80_000.0, 40_000.0).unwrap();

    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry,
    });
    assert_eq!(client.match_seed(), Some(42));
    assert_eq!(client.world_geometry(), Some(world_geometry));
}

#[test]
fn multiplayer_prediction_applies_seeded_grounding_resistance() {
    fn depth_m(match_seed: u64, position_m: Vector) -> f64 {
        procedural_match_environment(
            WorldGeometry::default(),
            match_seed,
            9,
            position_m.as_dvec2(),
            0.0,
        )
        .water_depth_m
    }

    fn predicted_speed_m_s(match_seed: u64, position_m: Vector) -> f32 {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed,
            world_geometry: WorldGeometry::default(),
        });
        let mut local = boat("player-1", f64::from(position_m.x));
        local.y = f64::from(position_m.y);
        local.vx = 1.0;
        local.vy = 0.0;
        local.angle = 0.0;
        local.forward = Some(0.0);
        local.turn = Some(0.0);
        local.acknowledged_input = Some(0);
        client.accept(ServerMessage::Snapshot {
            tick: 9,
            controlled_boat_id: Some("player-1".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![local],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        client.take_inputs(0.25);
        client.scenes()[0].velocity_m_s.length()
    }

    let match_seed = 42;
    let grounded_position_m = (-128..=128)
        .flat_map(|x| (-128..=128).map(move |y| Vector::new(x as f32 * 128.0, y as f32 * 128.0)))
        .find(|&position_m| depth_m(match_seed, position_m) == 0.0)
        .expect("the representative terrain should contain land");
    let deep_position_m = (1..=128)
        .flat_map(|step| {
            [-16.0, 16.0].map(|step_m| grounded_position_m + Vector::new(step_m * step as f32, 0.0))
        })
        .find(|&position_m| depth_m(match_seed, position_m) >= 1.5)
        .expect("open water should lie beside the grounded position");

    assert!(predicted_speed_m_s(match_seed, grounded_position_m) < 0.1);
    assert!(predicted_speed_m_s(match_seed, deep_position_m) > 0.5);
}

#[test]
fn multiplayer_client_marks_recent_hits_and_wrecks_for_rendering() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.health = 70.0;
    local.last_hit_tick = Some(8);
    let mut wreck = boat("player-2", 3.0);
    wreck.health = 0.0;
    wreck.wreck = true;

    client.accept(ServerMessage::Snapshot {
        tick: 9,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, wreck],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    let scenes = client.scenes();
    assert!(scenes[0].is_local);
    assert!(scenes[0].recently_damaged);
    assert!(!scenes[0].wreck);
    assert!(!scenes[1].is_local);
    assert!(!scenes[1].recently_damaged);
    assert!(scenes[1].wreck);
}

#[test]
fn multiplayer_prediction_does_not_control_wrecks() {
    fn client_with_wreck_intent(forward: f32, turn: f32) -> MultiplayerClient {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        let mut local = boat("player-1", 0.0);
        local.y = 0.0;
        local.vx = 0.0;
        local.vy = 0.0;
        local.acknowledged_input = Some(0);
        let mut wreck = boat("player-2", 4.0);
        wreck.y = 0.0;
        wreck.vx = 0.0;
        wreck.vy = 0.0;
        wreck.wreck = true;
        wreck.forward = Some(forward);
        wreck.turn = Some(turn);
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player-1".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![local, wreck],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        client
    }

    let mut idle = client_with_wreck_intent(0.0, 0.0);
    let mut commanded = client_with_wreck_intent(1.0, 1.0);
    idle.take_inputs(0.25);
    commanded.take_inputs(0.25);

    assert_eq!(idle.scenes()[1], commanded.scenes()[1]);
}

#[test]
fn multiplayer_client_predicts_local_input_before_server_acknowledgement() {
    let steered_to = |turn| {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        let mut local = boat("player-1", 0.0);
        local.y = 0.0;
        local.vx = 4.0;
        local.vy = 0.0;
        local.angle = 0.0;
        local.angular_velocity = 0.0;
        local.acknowledged_input = Some(0);
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: Some("player-1".into()),
            focus_m: [0.0, 0.0],
            players: None,
            boats: vec![local],
            removed_player_ids: Vec::new(),
            impacts: Vec::new(),
        });
        client.set_motion_intent(1.0, turn);
        for _ in 0..TICKS_PER_SECOND {
            client.take_inputs(TICK_SECONDS);
        }
        client.camera_m().unwrap()
    };

    let (left, right) = (steered_to(1.0), steered_to(-1.0));
    assert!(
        left.y > right.y + 0.1,
        "steering left leads to {left:?}, right to {right:?}"
    );
}

#[test]
fn multiplayer_client_does_not_replay_input_from_before_boat_ownership() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    client.set_motion_intent(1.0, 1.0);
    assert!(client.take_inputs(TICK_SECONDS).is_empty());
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 4.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);

    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    assert_eq!(client.camera_m().unwrap().x, 0.0);
}

#[test]
fn multiplayer_client_predicts_nearby_collision_in_one_physics_world() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let center_distance_m = game::dinghy_parameters().hull.length_m / 2.0 + 0.175;
    let mut local = boat("player-1", -center_distance_m);
    local.y = 0.0;
    local.vx = 5.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.sail = 0.0;
    local.sail_angular_velocity = 0.0;
    local.rudder = 0.0;
    local.rudder_angular_velocity = 0.0;
    local.forward = Some(0.0);
    local.turn = Some(0.0);
    local.acknowledged_input = Some(0);
    let mut other = boat("player-2", center_distance_m);
    other.y = 0.0;
    other.vx = -5.0;
    other.vy = 0.0;
    other.angle = std::f64::consts::PI;
    other.angular_velocity = 0.0;
    other.sail = 0.0;
    other.sail_angular_velocity = 0.0;
    other.rudder = 0.0;
    other.rudder_angular_velocity = 0.0;
    other.forward = Some(0.0);
    other.turn = Some(0.0);
    other.acknowledged_input = None;
    let mut solo = MultiplayerClient::new();
    solo.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    solo.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, other],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    client.take_inputs(0.25);
    client.take_inputs(0.25);

    solo.take_inputs(0.25);
    solo.take_inputs(0.25);
    assert!(client.camera_m().unwrap().x < solo.camera_m().unwrap().x);
    assert!(client.scenes()[0].velocity_m_s.length() < solo.scenes()[0].velocity_m_s.length());
}

#[test]
fn multiplayer_prediction_matches_authoritative_cylinder_collision_rules() {
    let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: world,
    });
    let mut local = boat("player-1", 3_997.95);
    local.y = 0.0;
    local.vx = 5.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.sail = 0.0;
    local.sail_angular_velocity = 0.0;
    local.rudder = 0.0;
    local.rudder_angular_velocity = 0.0;
    local.forward = Some(0.0);
    local.turn = Some(0.0);
    local.acknowledged_input = Some(0);
    let mut other = boat("player-2", -3_997.95);
    other.y = 0.0;
    other.vx = -5.0;
    other.vy = 0.0;
    other.angle = std::f64::consts::PI;
    other.angular_velocity = 0.0;
    other.sail = 0.0;
    other.sail_angular_velocity = 0.0;
    other.rudder = 0.0;
    other.rudder_angular_velocity = 0.0;
    other.forward = Some(0.0);
    other.turn = Some(0.0);
    other.acknowledged_input = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, other],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    client.take_inputs(0.25);
    client.take_inputs(0.25);

    assert!(client.scenes()[0].velocity_m_s.length() < 3.0);
}

#[test]
fn multiplayer_client_extrapolates_distant_boats_for_at_most_half_a_second() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);
    let mut distant = boat("player-2", 10.0);
    distant.y = 0.0;
    distant.vx = 2.0;
    distant.vy = 0.0;
    distant.angle = 0.0;
    distant.angular_velocity = 0.0;
    distant.forward = None;
    distant.turn = None;
    distant.acknowledged_input = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, distant],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let initial_bow_x = client.scenes()[1].hull_m[0].x;

    for _ in 0..3 {
        client.take_inputs(0.25);
    }

    let extrapolated_bow_x = client.scenes()[1].hull_m[0].x;
    assert!((extrapolated_bow_x - initial_bow_x - 1.0).abs() < 1.0e-4);
}

#[test]
fn multiplayer_client_smooths_authoritative_position_corrections() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    local.x = 1.0;

    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    assert!(client.camera_m().unwrap().x.abs() < 1.0e-4);
    client.take_inputs(0.1);
    assert!(client.camera_m().unwrap().x > 0.9);
}

#[test]
fn multiplayer_client_smooths_rotation_across_the_angle_wrap() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.angle = std::f64::consts::PI - 0.05;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    local.angle = -std::f64::consts::PI + 0.05;
    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    client.take_inputs(0.05);

    assert!(client.scenes()[0].hull_m[0].x < -1.0);
}

#[test]
fn multiplayer_client_preserves_pose_across_physics_bubble_transitions() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", 10.0);
    remote.y = 0.0;
    remote.vx = 2.0;
    remote.vy = 0.0;
    remote.angle = 0.0;
    remote.angular_velocity = 0.0;
    remote.forward = None;
    remote.turn = None;
    remote.acknowledged_input = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone(), remote.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.take_inputs(0.05);
    let before_enter = client.scenes()[1].hull_m[0];

    remote.x = 7.5;
    remote.forward = Some(0.0);
    remote.turn = Some(0.0);
    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone(), remote.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let at_enter = client.scenes()[1].hull_m[0];
    assert!((at_enter - before_enter).length() < 1.0e-4);

    client.take_inputs(0.05);
    let before_leave = client.scenes()[1].hull_m[0];
    remote.x = 8.5;
    remote.forward = None;
    remote.turn = None;
    client.accept(ServerMessage::Snapshot {
        tick: 3,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let at_leave = client.scenes()[1].hull_m[0];
    assert!((at_leave - before_leave).length() < 1.0e-4);
}

#[test]
fn multiplayer_prediction_renders_the_fractional_tick_without_advancing_physics() {
    let geometry = WorldGeometry::default();
    let seed = 42;
    let tick = 3600;
    let initial = BoatMotion {
        position_m: PhysicsVector::new(0.0, 0.0),
        velocity_m_s: PhysicsVector::new(3.0, 1.0),
        angle_rad: 0.5,
        angular_velocity_rad_s: 0.1,
        sail_angle_rad: 0.2,
        sail_angular_velocity_rad_s: -0.1,
        rudder_angle_rad: -0.3,
        rudder_angular_velocity_rad_s: 0.2,
    };
    let mut snapshot = boat("player-1", initial.position_m.x);
    snapshot.y = initial.position_m.y;
    snapshot.vx = initial.velocity_m_s.x;
    snapshot.vy = initial.velocity_m_s.y;
    snapshot.angle = initial.angle_rad;
    snapshot.angular_velocity = initial.angular_velocity_rad_s;
    snapshot.sail = initial.sail_angle_rad;
    snapshot.sail_angular_velocity = initial.sail_angular_velocity_rad_s;
    snapshot.rudder = initial.rudder_angle_rad;
    snapshot.rudder_angular_velocity = initial.rudder_angular_velocity_rad_s;
    snapshot.acknowledged_input = Some(0);
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".into(),
        match_seed: seed,
        world_geometry: geometry,
    });
    client.accept(ServerMessage::Snapshot {
        tick,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![snapshot],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    let mut reference = SharedSimulation::new_with_world_geometry(geometry);
    reference.add_boat(dinghy_parameters(), initial);
    client.take_inputs(TICK_SECONDS);
    let environment =
        procedural_match_environment(geometry, seed, tick, initial.position_m, initial.angle_rad);
    let targets = sailor_targets(
        dinghy_parameters(),
        initial,
        environment,
        MotionIntent::default(),
    );
    reference.advance_controlled_with_environments(&[environment], &[Some(targets)]);
    let mut expected = reference.motion(0);
    assert!(client.take_inputs(TICK_SECONDS / 2.0).is_empty());
    expected.position_m += expected.velocity_m_s * (TICK_SECONDS / 2.0);
    expected.angle_rad += expected.angular_velocity_rad_s * (TICK_SECONDS / 2.0);
    expected.sail_angle_rad += expected.sail_angular_velocity_rad_s * (TICK_SECONDS / 2.0);
    expected.rudder_angle_rad += expected.rudder_angular_velocity_rad_s * (TICK_SECONDS / 2.0);
    let expected = boat_scene(dinghy_parameters(), expected);
    let actual = &client.scenes()[0];
    assert!(
        (actual.hull_m[0] - expected.hull_m[0]).length() < 1.0e-5,
        "fractional hull displacement: {} m",
        (actual.hull_m[0] - expected.hull_m[0]).length()
    );
    assert!((actual.sail_m[1] - expected.sail_m[1]).length() < 1.0e-5);
    assert!((actual.rudder_m[1] - expected.rudder_m[1]).length() < 1.0e-5);
    assert_eq!(client.take_inputs(TICK_SECONDS / 2.0).len(), 1);
}

#[test]
fn multiplayer_distant_extrapolation_includes_unacknowledged_prediction_time() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".into(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", 100.0);
    remote.forward = None;
    remote.turn = None;
    let snapshot = |tick, local, remote| ServerMessage::Snapshot {
        tick,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    client.accept(snapshot(1, local.clone(), remote.clone()));
    client.take_inputs(12.0 * TICK_SECONDS);
    local.acknowledged_input = Some(6);
    client.accept(snapshot(7, local, remote.clone()));
    client.take_inputs(6.0 * TICK_SECONDS + TICK_SECONDS / 2.0);
    let expected = |seconds| {
        boat_scene(
            dinghy_parameters(),
            BoatMotion {
                position_m: PhysicsVector::new(
                    remote.x + remote.vx * seconds,
                    remote.y + remote.vy * seconds,
                ),
                velocity_m_s: PhysicsVector::new(remote.vx, remote.vy),
                angle_rad: remote.angle + remote.angular_velocity * seconds,
                angular_velocity_rad_s: remote.angular_velocity,
                sail_angle_rad: remote.sail + remote.sail_angular_velocity * seconds,
                sail_angular_velocity_rad_s: remote.sail_angular_velocity,
                rudder_angle_rad: remote.rudder + remote.rudder_angular_velocity * seconds,
                rudder_angular_velocity_rad_s: remote.rudder_angular_velocity,
            },
        )
    };
    let at_prediction_time = expected(12.5 * TICK_SECONDS);
    let actual = &client.scenes()[1];
    assert!(
        (actual.hull_m[0] - at_prediction_time.hull_m[0]).length() < 1.0e-4,
        "prediction-clock mismatch: {} m",
        (actual.hull_m[0] - at_prediction_time.hull_m[0]).length()
    );
    client.take_inputs(0.25);
    client.take_inputs(0.25);
    assert!((client.scenes()[1].hull_m[0] - expected(0.5).hull_m[0]).length() < 1.0e-4);
}

#[test]
fn multiplayer_client_preserves_visual_velocity_across_kinematic_corrections() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    let mut local = boat("player-1", 0.0);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.angle = 0.0;
    local.angular_velocity = 0.0;
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", 10.0);
    remote.y = 0.0;
    remote.vx = 2.0;
    remote.vy = 0.0;
    remote.angle = 0.0;
    remote.angular_velocity = 0.0;
    remote.forward = None;
    remote.turn = None;
    remote.acknowledged_input = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone(), remote.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.take_inputs(0.05);
    let before = client.scenes()[1].hull_m[0].x;

    remote.x = 10.05;
    remote.vx = -2.0;
    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    client.take_inputs(0.001);

    assert!(client.scenes()[1].hull_m[0].x > before);
}

#[test]
fn multiplayer_correction_stays_local_when_authority_crosses_a_seam() {
    let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: world,
    });
    let mut local = boat("player-1", 3_999.9);
    local.y = 0.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.acknowledged_input = Some(0);
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local.clone()],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });
    local.x = -3_999.9;
    client.accept(ServerMessage::Snapshot {
        tick: 2,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    client.take_inputs(0.05);

    let position_m = client.camera_m().unwrap();
    let displacement_m = Vector::from(
        world
            .minimum_image_displacement_m(
                (position_m - Vector::new(3_999.9, 0.0)).as_dvec2().into(),
            )
            .map(|v| v as f32),
    );
    assert!(displacement_m.length() < 0.2);
}

#[test]
fn multiplayer_renders_longitude_neighbors_in_the_local_minimum_image() {
    let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: world,
    });
    let mut local = boat("player-1", 3_999.0);
    local.y = 100.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", -3_999.0);
    remote.y = 100.0;
    remote.vx = 0.0;
    remote.vy = 0.0;
    remote.forward = None;
    remote.turn = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    let scenes = client.scenes();
    assert!((scenes[1].hull_m[0] - scenes[0].hull_m[0]).length() < 4.0);
}

#[test]
fn multiplayer_does_not_fold_north_and_south_poles_together() {
    let world = WorldGeometry::new(8_000.0, 8_000.0).unwrap();
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "player-1".to_owned(),
        match_seed: 42,
        world_geometry: world,
    });
    let mut local = boat("player-1", 0.0);
    local.y = 3_999.0;
    local.vx = 0.0;
    local.vy = 0.0;
    local.acknowledged_input = Some(0);
    let mut remote = boat("player-2", 0.0);
    remote.y = -3_999.0;
    remote.vx = 0.0;
    remote.vy = 0.0;
    remote.forward = None;
    remote.turn = None;
    client.accept(ServerMessage::Snapshot {
        tick: 1,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![local, remote],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    });

    let scenes = client.scenes();
    assert!((scenes[1].hull_m[0] - scenes[0].hull_m[0]).length() > 7_000.0);
}

#[test]
fn welcome_alone_does_not_assign_a_boat_or_emit_controls() {
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "session-1".into(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    });
    assert_eq!(client.player_id(), None);
    assert!(client.take_inputs(TICK_SECONDS).is_empty());
}

#[test]
fn spectator_and_spawn_camera_show_neighbors_across_the_longitude_seam() {
    let world = WorldGeometry::new(8000.0, 8000.0).unwrap();
    let mut client = MultiplayerClient::new();
    client.accept(ServerMessage::Welcome {
        player_id: "session".into(),
        match_seed: 42,
        world_geometry: world,
    });
    let mut first = boat("player-1", 3999.0);
    first.y = 0.0;
    let mut second = boat("player-2", -3997.0);
    second.y = 0.0;
    for owner in [None, Some("player-2".to_owned())] {
        client.accept(ServerMessage::Snapshot {
            tick: 1,
            controlled_boat_id: owner,
            focus_m: [3999.0, 0.0],
            players: None,
            boats: vec![first.clone(), second.clone()],
            removed_player_ids: vec![],
            impacts: Vec::new(),
        });
        for camera in [
            Vector::new(3999.0, 0.0),
            Vector::new(-4000.0, 0.0),
            Vector::new(-3997.0, 0.0),
        ] {
            for scene in client.scenes_at(camera) {
                assert!(
                    (scene.hull_m[0].x - camera.x).abs() < 10.0,
                    "boat {:?} misplaced at {:?} for camera {camera:?}",
                    scene.id,
                    scene.hull_m[0]
                );
            }
        }
    }
}

#[test]
fn news_of_a_full_match_turns_a_player_away_only_with_a_snapshot_without_their_boat() {
    let snapshot = |tick, boat_id: Option<&str>| ServerMessage::Snapshot {
        tick,
        controlled_boat_id: boat_id.map(Into::into),
        focus_m: [0.0, 0.0],
        players: None,
        boats: boat_id.map(|id| boat(id, 0.0)).into_iter().collect(),
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    for (boat_id, turned_away) in [(Some("player-1"), false), (None, true)] {
        let mut client = MultiplayerClient::new();
        client.accept(ServerMessage::Welcome {
            player_id: "player-1".to_owned(),
            match_seed: 42,
            world_geometry: WorldGeometry::default(),
        });
        client.accept(snapshot(1, None));
        client.accept(ServerMessage::Places {
            tick: 2,
            boat_free: false,
        });
        assert!(!client.turned_away());
        client.accept(snapshot(2, boat_id));
        assert_eq!(client.turned_away(), turned_away);
    }
}
