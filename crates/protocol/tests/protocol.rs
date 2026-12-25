use protocol::{
    BoatSnapshot, ClientMessage, ProtocolError, ServerMessage, SnapshotParts, WorldGeometry,
    decode_client_message, decode_server_message, decode_server_message_with_leave_support,
    encode_client_message, encode_server_message, snapshot_datagrams,
};
use serde::Serialize;

#[test]
fn welcome_message_carries_match_seed_and_world_geometry() {
    let world_geometry = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let expected = ServerMessage::Welcome {
        player_id: "player-3".to_owned(),
        match_seed: 42,
        world_geometry,
    };
    let encoded = encode_server_message(&ServerMessage::Welcome {
        player_id: "player-3".to_owned(),
        match_seed: 42,
        world_geometry,
    })
    .unwrap();
    let decoded = decode_server_message(&encoded).unwrap();

    assert_eq!(decoded, expected);
}

#[test]
fn welcome_advertises_leave_to_new_decoders_and_remains_readable_by_old_decoders() {
    let welcome = ServerMessage::Welcome {
        player_id: "player-3".into(),
        match_seed: 42,
        world_geometry: WorldGeometry::default(),
    };
    let old = postcard::to_extend(&welcome, vec![protocol::PROTOCOL_VERSION]).unwrap();
    let new = encode_server_message(&welcome).unwrap();

    assert_eq!(
        decode_server_message_with_leave_support(&old).unwrap(),
        (welcome.clone(), false)
    );
    assert_eq!(
        decode_server_message_with_leave_support(&new).unwrap(),
        (welcome.clone(), true)
    );
    assert!(new.starts_with(&old));
    assert_eq!(
        postcard::from_bytes::<ServerMessage>(&new[1..]).unwrap(),
        welcome
    );
}

#[test]
fn welcome_message_rejects_invalid_world_geometry_from_the_wire() {
    #[derive(Serialize)]
    struct RawWorldGeometry {
        width_m: f64,
        height_m: f64,
    }

    #[derive(Serialize)]
    enum RawServerMessage {
        Welcome {
            player_id: String,
            match_seed: u64,
            world_geometry: RawWorldGeometry,
        },
    }

    let raw = RawServerMessage::Welcome {
        player_id: "player-3".to_owned(),
        match_seed: 42,
        world_geometry: RawWorldGeometry {
            width_m: 0.0,
            height_m: 40_000.0,
        },
    };
    let mut encoded = vec![protocol::PROTOCOL_VERSION];
    encoded.extend(postcard::to_allocvec(&raw).unwrap());

    assert!(matches!(
        decode_server_message(&encoded),
        Err(ProtocolError::Codec(_))
    ));
}

#[test]
fn input_message_is_compact_and_round_trips() {
    let expected = ClientMessage::Input {
        sequence: 12,
        forward: 0.75,
        turn: -0.25,
    };
    let encoded = encode_client_message(&expected).unwrap();
    let decoded = decode_client_message(&encoded).unwrap();

    assert_eq!(encoded.len(), 11);
    assert_eq!(decoded, expected);
}

#[test]
fn input_rejects_values_outside_the_control_range() {
    let error = encode_client_message(&ClientMessage::Input {
        sequence: 1,
        forward: 1.01,
        turn: 0.0,
    })
    .unwrap_err();

    assert_eq!(error, ProtocolError::InvalidMotionIntent);
}

#[test]
fn viewport_message_is_compact() {
    let expected = ClientMessage::Viewport {
        sequence: 7,
        spectator_target: None,
    };
    let encoded = encode_client_message(&expected).unwrap();
    let decoded = decode_client_message(&encoded).unwrap();

    assert_eq!(encoded.len(), 4);
    assert_eq!(decoded, expected);
}

#[test]
fn empty_snapshot_is_compact_and_round_trips() {
    let expected = ServerMessage::Snapshot {
        tick: 7,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: Vec::new(),
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    let encoded = encode_server_message(&expected).unwrap();
    let decoded = decode_server_message(&encoded).unwrap();

    assert!(encoded.len() < 40);
    assert_eq!(decoded, expected);
}

#[test]
fn boat_damage_state_is_compact_and_round_trips() {
    let message = ServerMessage::Snapshot {
        tick: 12,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![BoatSnapshot {
            id: "player-2".to_owned(),
            nickname: "Sailor".into(),
            health: 75.0,
            last_hit_tick: Some(11),
            wreck: false,
            x: 1.0,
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
            acknowledged_input: None,
        }],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };

    let encoded = encode_server_message(&message).unwrap();
    let decoded = decode_server_message(&encoded).unwrap();

    assert!(encoded.len() < 180);
    assert_eq!(decoded, message);
}

#[test]
fn protocol_rejects_an_unsupported_version() {
    assert_eq!(
        decode_client_message(&[1, 0]),
        Err(ProtocolError::UnsupportedVersion(1))
    );
    assert_eq!(
        decode_server_message(&[14, 1, 7, 0, 0]),
        Err(ProtocolError::UnsupportedVersion(14))
    );
}

#[test]
fn snapshot_preserves_sub_float_motion_precision() {
    let expected = [
        4_100.000_001_f64,
        -32_000.000_001,
        2.000_000_001,
        -3.000_000_001,
        0.500_000_001,
        0.100_000_001,
        0.200_000_001,
        -0.100_000_001,
        -0.300_000_001,
        0.200_000_001,
    ];
    let message = ServerMessage::Snapshot {
        tick: 12,
        controlled_boat_id: Some("player-1".into()),
        focus_m: [0.0, 0.0],
        players: None,
        boats: vec![BoatSnapshot {
            id: "player-2".to_owned(),
            nickname: "Sailor".into(),
            health: 75.0,
            last_hit_tick: None,
            wreck: false,
            x: expected[0],
            y: expected[1],
            vx: expected[2],
            vy: expected[3],
            angle: expected[4],
            angular_velocity: expected[5],
            sail: expected[6],
            sail_angular_velocity: expected[7],
            rudder: expected[8],
            rudder_angular_velocity: expected[9],
            forward: None,
            turn: None,
            acknowledged_input: None,
        }],
        removed_player_ids: Vec::new(),
        impacts: Vec::new(),
    };
    let encoded = encode_server_message(&message).unwrap();
    let ServerMessage::Snapshot { boats, .. } = decode_server_message(&encoded).unwrap() else {
        panic!("expected snapshot");
    };
    let boat = &boats[0];
    let actual = [
        boat.x,
        boat.y,
        boat.vx,
        boat.vy,
        boat.angle,
        boat.angular_velocity,
        boat.sail,
        boat.sail_angular_velocity,
        boat.rudder,
        boat.rudder_angular_velocity,
    ];
    assert_eq!(actual, expected);
}

#[test]
fn join_round_trips_and_rejects_invalid_nicknames() {
    let message = ClientMessage::Join {
        input_sequence: 1,
        nickname: "Captain 🛥".into(),
    };
    assert_eq!(
        decode_client_message(&encode_client_message(&message).unwrap()).unwrap(),
        message
    );
    for nickname in ["".into(), "  ".into(), "a\nb".into(), "🛥".repeat(25)] {
        assert_eq!(
            encode_client_message(&ClientMessage::Join {
                input_sequence: 1,
                nickname
            })
            .unwrap_err(),
            ProtocolError::InvalidNickname
        );
    }
    assert!(
        encode_client_message(&ClientMessage::Join {
            input_sequence: 1,
            nickname: "🛥".repeat(24)
        })
        .is_ok()
    );
}

#[test]
fn join_requires_a_positive_input_sequence_floor() {
    for input_sequence in [0, -1, i64::MIN] {
        assert!(
            encode_client_message(&ClientMessage::Join {
                nickname: "Captain".into(),
                input_sequence
            })
            .is_err()
        );
    }
}

#[test]
fn a_snapshot_in_several_datagrams_counts_once_all_have_arrived() {
    let snapshot = |number: u32| vec![number as u8; 2500];
    let datagrams =
        |number| snapshot_datagrams(number, &snapshot(number), 1000).collect::<Vec<_>>();
    let mut parts = SnapshotParts::default();
    let mut accept = |datagram: &Vec<u8>| parts.accept(datagram);

    let first = datagrams(1);
    assert!(first.iter().all(|datagram| datagram.len() <= 1000));
    assert_eq!(accept(&first[2]), None);
    assert_eq!(accept(&first[0]), None);
    assert_eq!(accept(&first[0]), None);
    assert_eq!(accept(&first[1]), Some(snapshot(1)));

    // One of the second is lost, and one of its others is late.
    let (second, third) = (datagrams(2), datagrams(3));
    assert_eq!(accept(&second[0]), None);
    assert_eq!(accept(&third[0]), None);
    assert_eq!(accept(&second[1]), None);
    assert_eq!(accept(&third[1]), None);
    assert_eq!(accept(&second[2]), None);
    assert_eq!(accept(&third[2]), Some(snapshot(3)));
}
