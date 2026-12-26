use std::{
    collections::{HashMap, VecDeque},
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use protocol::{
    BOAT_KEY_QUERY, BoatSnapshot, ClientMessage, CloseReason, PROTOCOL_VERSION, ServerMessage,
    SnapshotParts, decode_server_message, encode_client_message, stream_message,
    take_stream_message,
};
use simulation::WorldGeometry;
use tokio::net::UdpSocket;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant, sleep_until, timeout};
use wtransport::config::QuicTransportConfig;
use wtransport::endpoint::{Endpoint, endpoint_side::Client};
use wtransport::error::ConnectionError;
use wtransport::tls::Sha256Digest;
use wtransport::{ClientConfig, Connection, Identity, SendStream};

// Tests name boats by join order and rely on where each spawns. Under this
// seed, players 2 to 5 spawn about 8, 16, 24 and 32 m from player-1
// whatever the join timing.
const MATCH_SEED: u64 = 42;

// Tests that run the server on the test's own runtime start with the clock
// paused. It then advances only while every task waits, so on a busy machine
// the server's ticks cannot outrun the clients, and deadlines count server
// ticks rather than wall-clock time. A server on another runtime or in another
// process keeps real time, which a paused clock would race past.

struct TestServer {
    address: std::net::SocketAddr,
    certificate_hash: Sha256Digest,
    task: JoinHandle<server::ServerResult<()>>,
}

struct TestClient {
    _endpoint: Endpoint<Client>,
    connection: Connection,
    messages: Mutex<mpsc::UnboundedReceiver<ServerMessage>>,
}

fn server_endpoint() -> (
    Endpoint<wtransport::endpoint::endpoint_side::Server>,
    Sha256Digest,
) {
    let identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    let certificate_hash = identity.certificate_chain().as_slice()[0].hash();
    let endpoint = server::endpoint("127.0.0.1:0".parse().unwrap(), identity).unwrap();
    (endpoint, certificate_hash)
}

fn start_server() -> TestServer {
    start_server_with_world_geometry(WorldGeometry::default())
}

fn start_server_with_world_geometry(world_geometry: WorldGeometry) -> TestServer {
    let (endpoint, certificate_hash) = server_endpoint();
    let address = endpoint.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let never = std::future::pending::<std::io::Result<()>>();
        server::serve_with_world_geometry_until(&endpoint, world_geometry, MATCH_SEED, never).await
    });
    TestServer {
        address,
        certificate_hash,
        task,
    }
}

// How many streams Safari lets the server open on some systems. It never allows
// more, however many end (WebKit bug 319818).
const SAFARI_STREAMS: u32 = 98;

// At an address of its own, because the server limits connections per address.
fn client_config(certificate_hash: Sha256Digest) -> ClientConfig {
    static ADDRESSES: AtomicU32 = AtomicU32::new(u32::from_be_bytes([127, 1, 0, 1]));
    let address = Ipv4Addr::from(ADDRESSES.fetch_add(1, Ordering::Relaxed));
    let mut config = ClientConfig::builder()
        .with_bind_address((address, 0).into())
        .with_server_certificate_hashes([certificate_hash])
        .build();
    config
        .quic_config_mut()
        .transport_config(transport(SAFARI_STREAMS).into());
    config
}

fn transport(streams: u32) -> QuicTransportConfig {
    let mut transport = QuicTransportConfig::default();
    transport.max_concurrent_uni_streams(streams.into());
    transport
}

fn client_endpoint(certificate_hash: Sha256Digest) -> Endpoint<Client> {
    Endpoint::client(client_config(certificate_hash)).unwrap()
}

async fn connect_spectator(server: &TestServer) -> (TestClient, ServerMessage) {
    connect_to(&server_url(server.address), server.certificate_hash.clone()).await
}

fn server_url(address: std::net::SocketAddr) -> String {
    format!("https://127.0.0.1:{}/game", address.port())
}

async fn connect_to(url: &str, certificate_hash: Sha256Digest) -> (TestClient, ServerMessage) {
    connect_with(url, client_config(certificate_hash), true).await
}

// Without `datagrams` the client ignores them, as a page does whose browser has
// none.
async fn connect_with(
    url: &str,
    config: ClientConfig,
    datagrams: bool,
) -> (TestClient, ServerMessage) {
    let endpoint = Endpoint::client(config).unwrap();
    let connection = endpoint.connect(url).await.unwrap();
    // The client never gives back what streams have used up: their number and the
    // bytes in them. Safari does the same where each message has a stream of its
    // own (WebKit bug 319818).
    let quic = connection.quic_connection();
    quic.set_max_concurrent_uni_streams(0_u32.into());
    quic.set_receive_window(0_u32.into());
    let client = TestClient {
        messages: Mutex::new(receive_messages(&connection, datagrams)),
        _endpoint: endpoint,
        connection,
    };
    let welcome = next_message(&client).await;
    (client, welcome)
}

fn receive_messages(
    connection: &Connection,
    datagrams: bool,
) -> mpsc::UnboundedReceiver<ServerMessage> {
    let (sender, messages) = mpsc::unbounded_channel();
    if datagrams {
        let (connection, sender) = (connection.clone(), sender.clone());
        tokio::spawn(async move {
            let mut parts = SnapshotParts::default();
            while let Ok(datagram) = connection.receive_datagram().await {
                if let Some(snapshot) = parts.accept(&datagram) {
                    drop(sender.send(decode_server_message(&snapshot).unwrap()));
                }
            }
        });
    }
    let connection = connection.clone();
    tokio::spawn(async move {
        while let Ok(mut stream) = connection.accept_uni().await {
            let sender = sender.clone();
            tokio::spawn(async move {
                let mut received = Vec::new();
                let mut buffer = [0; 512];
                while let Ok(Some(read)) = stream.read(&mut buffer).await {
                    received.extend_from_slice(&buffer[..read]);
                    while let Some(message) =
                        take_stream_message(&mut received, usize::MAX).unwrap()
                    {
                        drop(sender.send(decode_server_message(&message).unwrap()));
                    }
                }
            });
        }
    });
    messages
}

async fn connect(server: &TestServer) -> (TestClient, ServerMessage) {
    let (client, welcome) = connect_spectator(server).await;
    send_reliable(&client.connection, &join_message()).await;
    loop {
        let (_, boats, _) = next_snapshot(&client).await;
        if boats.iter().any(|boat| boat.acknowledged_input.is_some()) {
            break;
        }
    }
    (client, welcome)
}

async fn send_reliable(connection: &Connection, message: &[u8]) {
    let mut stream = connection.open_uni().await.unwrap().await.unwrap();
    stream.write_all(&stream_message(message)).await.unwrap();
    stream.finish().await.unwrap();
}

async fn next_snapshot(client: &TestClient) -> (u64, Vec<BoatSnapshot>, Vec<String>) {
    loop {
        match next_message(client).await {
            ServerMessage::Snapshot {
                tick,
                boats,
                removed_player_ids,
                ..
            } => return (tick, boats, removed_player_ids),
            ServerMessage::Places { .. } => {}
            message => panic!("expected a snapshot, got {message:?}"),
        }
    }
}

async fn next_message(client: &TestClient) -> ServerMessage {
    timeout(Duration::from_secs(1), async {
        client.messages.lock().await.recv().await
    })
    .await
    .expect("the server must send something within a second")
    .expect("the session must stay open")
}

async fn close_reason(client: &TestClient) -> CloseReason {
    loop {
        if let ServerMessage::Closing(reason) = next_message(client).await {
            return reason;
        }
    }
}

// Connects a client whose browser has no datagrams, and gives the stream that
// carries its input.
async fn connect_without_datagrams(url: &str, config: ClientConfig) -> (TestClient, SendStream) {
    let (client, _) = connect_with(url, config, false).await;
    let mut stream = client.connection.open_uni().await.unwrap().await.unwrap();
    let message = encode_client_message(&ClientMessage::NoDatagrams).unwrap();
    stream.write_all(&stream_message(&message)).await.unwrap();
    (client, stream)
}

fn join_message() -> Vec<u8> {
    encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap()
}

async fn controlled_boat(client: &TestClient) -> String {
    timeout(Duration::from_secs(5), async {
        loop {
            if let ServerMessage::Snapshot {
                controlled_boat_id: Some(id),
                ..
            } = next_message(client).await
            {
                break id;
            }
        }
    })
    .await
    .expect("the player must get a boat")
}

fn watch_message(sequence: i64, boat_id: &str) -> Vec<u8> {
    encode_client_message(&ClientMessage::Viewport {
        sequence,
        spectator_target: Some(boat_id.into()),
    })
    .unwrap()
}

// The boat in the middle of a client's next snapshot.
async fn watched_boat(client: &TestClient) -> Option<String> {
    let ServerMessage::Snapshot { focus_m, boats, .. } = next_message(client).await else {
        panic!("expected snapshot message");
    };
    boats
        .into_iter()
        .find(|boat| [boat.x, boat.y] == focus_m)
        .map(|boat| boat.id)
}

async fn wait_until_watching(client: &TestClient, boat_id: &str) {
    timeout(Duration::from_secs(1), async {
        while watched_boat(client).await.as_deref() != Some(boat_id) {}
    })
    .await
    .unwrap();
}

fn close(client: &TestClient) {
    client.connection.close(0_u32.into(), b"test complete");
}

#[tokio::test(start_paused = true)]
async fn leaving_detaches_the_boat_keeps_the_wreck_and_allows_a_new_join() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    let (joined_tick, _, _) = next_snapshot(&client).await;

    let leave = encode_client_message(&ClientMessage::LeaveBoat {
        boat_id: "player-1".into(),
    })
    .unwrap();
    send_reliable(&client.connection, &leave).await;
    timeout(Duration::from_secs(2), async {
        let mut saw_roster = false;
        let mut saw_wreck = false;
        while !saw_roster || !saw_wreck {
            if let ServerMessage::Snapshot {
                tick,
                controlled_boat_id: None,
                boats,
                players,
                ..
            } = next_message(&client).await
                && tick > joined_tick
            {
                if let Some(players) = players {
                    assert!(players.is_empty());
                    saw_roster = true;
                }
                if let Some(wreck) = boats.iter().find(|boat| boat.id == "player-1") {
                    assert!(wreck.wreck);
                    assert_eq!(wreck.health, 0.0);
                    assert_eq!(wreck.last_hit_tick, None);
                    assert_eq!(wreck.acknowledged_input, None);
                    saw_wreck = true;
                }
            }
        }
    })
    .await
    .expect("leaving must be acknowledged without closing the session");

    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 2,
    })
    .unwrap();
    send_reliable(&client.connection, &join).await;
    timeout(Duration::from_secs(2), async {
        loop {
            let (_, boats, _) = next_snapshot(&client).await;
            if let Some(boat) = boats.iter().find(|boat| boat.acknowledged_input == Some(1)) {
                assert_eq!(boat.id, "player-2");
                assert_eq!(boat.nickname, "Sailor");
                assert!(!boat.wreck);
                break;
            }
        }
    })
    .await
    .expect("the same session must be able to spawn a new boat");

    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn concurrent_connections_receive_distinct_ids_and_one_match_configuration() {
    let server = start_server();
    let (first, first_welcome) = connect(&server).await;
    let (second, second_welcome) = connect(&server).await;

    let ServerMessage::Welcome {
        player_id: first_player_id,
        match_seed: first_match_seed,
        world_geometry: first_world_geometry,
    } = first_welcome
    else {
        panic!("expected first welcome message");
    };
    let ServerMessage::Welcome {
        player_id: second_player_id,
        match_seed: second_match_seed,
        world_geometry: second_world_geometry,
    } = second_welcome
    else {
        panic!("expected second welcome message");
    };
    assert_eq!(first_player_id, "player-1");
    assert_eq!(second_player_id, "player-2");
    assert_eq!(first_match_seed, second_match_seed);
    assert_eq!(first_world_geometry, WorldGeometry::default());
    assert_eq!(first_world_geometry, second_world_geometry);

    close(&first);
    close(&second);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn server_welcome_propagates_selected_cylindrical_world_geometry() {
    let world_geometry = WorldGeometry::new(80_000.0, 40_000.0).unwrap();
    let server = start_server_with_world_geometry(world_geometry);
    let (client, welcome) = connect(&server).await;

    let ServerMessage::Welcome {
        world_geometry: received,
        ..
    } = welcome
    else {
        panic!("expected welcome message");
    };
    assert_eq!(received, world_geometry);

    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn server_runs_an_authoritative_match_and_removes_disconnected_boats() {
    let server = start_server();
    let (first, _) = connect(&server).await;

    let (initial_tick, initial_boats, initial_removed) = next_snapshot(&first).await;
    let initial = initial_boats
        .iter()
        .find(|boat| boat.id == "player-1")
        .unwrap();
    assert_eq!(initial.acknowledged_input, Some(0));
    assert!(initial_removed.is_empty());

    let input = encode_client_message(&ClientMessage::Input {
        sequence: 7,
        forward: 1.0,
        turn: 0.25,
    })
    .unwrap();
    first.connection.send_datagram(input).unwrap();
    let (acknowledged_tick, acknowledged) = timeout(Duration::from_secs(1), async {
        loop {
            let (tick, boats, _) = next_snapshot(&first).await;
            let local = boats
                .into_iter()
                .find(|boat| boat.id == "player-1")
                .unwrap();
            if local.acknowledged_input == Some(7) {
                break (tick, local);
            }
        }
    })
    .await
    .unwrap();
    assert!(acknowledged_tick > initial_tick);
    assert_eq!(acknowledged.forward, Some(1.0));
    assert_eq!(acknowledged.turn, Some(0.25));

    let mut rudders = Vec::new();
    for (sequence, turn) in [(8, 1.0), (9, -1.0)] {
        let input = encode_client_message(&ClientMessage::Input {
            sequence,
            forward: 1.0,
            turn,
        })
        .unwrap();
        first.connection.send_datagram(input).unwrap();
        let steered = timeout(Duration::from_secs(3), async {
            let mut ordered_tick = None;
            loop {
                let (tick, boats, _) = next_snapshot(&first).await;
                let local = boats
                    .into_iter()
                    .find(|boat| boat.id == "player-1")
                    .unwrap();
                // The order lapses 60 ticks after its command.
                if local.turn == Some(turn) && tick >= *ordered_tick.get_or_insert(tick) + 50 {
                    break local;
                }
            }
        })
        .await
        .unwrap();
        rudders.push(steered.rudder);
    }
    assert!(
        rudders[0].min(rudders[1]) < -0.1 && rudders[0].max(rudders[1]) > 0.1,
        "steering left, then right turned the rudder to {rudders:?}"
    );

    let (second, _) = connect(&server).await;
    timeout(Duration::from_secs(1), async {
        loop {
            let (_, boats, _) = next_snapshot(&first).await;
            if boats.iter().any(|boat| boat.id == "player-2") {
                break;
            }
        }
    })
    .await
    .unwrap();
    close(&second);

    timeout(Duration::from_secs(1), async {
        loop {
            let (_, boats, removed) = next_snapshot(&first).await;
            assert!(removed.is_empty());
            if boats.iter().all(|boat| boat.id != "player-2") {
                break;
            }
        }
    })
    .await
    .unwrap();

    close(&first);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn snapshots_are_complete_current_interest_sets() {
    let server = start_server();
    let mut clients = Vec::new();
    for _ in 0..5 {
        clients.push(connect(&server).await.0);
    }

    let (registered_tick, _, _) = next_snapshot(&clients[4]).await;
    // The flight after joining, in which a client sees farther, is over by then.
    let boats = timeout(Duration::from_secs(4), async {
        loop {
            let (tick, boats, _) = next_snapshot(&clients[0]).await;
            if tick >= registered_tick + 180 {
                break boats;
            }
        }
    })
    .await
    .unwrap();
    let ids = boats
        .iter()
        .map(|boat| boat.id.as_str())
        .collect::<Vec<_>>();
    assert!(ids.contains(&"player-1"));
    assert!(ids.contains(&"player-2"));
    assert!(ids.contains(&"player-3"));
    assert!(!ids.contains(&"player-5"));
    let by_id = boats
        .iter()
        .map(|boat| (boat.id.as_str(), boat))
        .collect::<HashMap<_, _>>();
    assert_eq!(by_id["player-1"].acknowledged_input, Some(0));
    assert_eq!(by_id["player-3"].forward, None);
    assert_eq!(by_id["player-3"].turn, None);
    if let Some(boat) = by_id.get("player-4") {
        assert_eq!(boat.forward, None);
        assert_eq!(boat.turn, None);
    }

    close(&clients[4]);
    close(&clients[3]);
    timeout(Duration::from_secs(1), async {
        loop {
            let (_, boats, removed) = next_snapshot(&clients[0]).await;
            assert!(removed.is_empty());
            if boats.iter().all(|boat| boat.id != "player-4") {
                break;
            }
        }
    })
    .await
    .unwrap();

    for client in clients.iter().take(3) {
        close(client);
    }
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_client_sees_no_further_than_the_game_shows() {
    let server = start_server();
    let url = format!("{}{BOAT_KEY_QUERY}7", server_url(server.address));
    let (player, _) = connect_to(&url, server.certificate_hash.clone()).await;
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    send_reliable(&player.connection, &join).await;
    while next_snapshot(&player).await.1.is_empty() {}
    let mut fleet = Vec::new();
    for _ in 0..4 {
        fleet.push(connect(&server).await.0);
    }
    let (joined_tick, _, _) = next_snapshot(&fleet[3]).await;
    // Over half a second, from three seconds after the last boat joined.
    let farthest_boat_m = async |client: &TestClient| {
        let mut farthest_m = 0.0_f64;
        let mut checked = 0;
        while checked < 30 {
            let ServerMessage::Snapshot {
                tick,
                focus_m,
                boats,
                ..
            } = next_message(client).await
            else {
                panic!("expected snapshot message");
            };
            if tick > joined_tick + 180 {
                assert!(boats.len() > 1);
                for boat in &boats {
                    farthest_m = farthest_m.max((boat.x - focus_m[0]).hypot(boat.y - focus_m[1]));
                }
                checked += 1;
            }
        }
        farthest_m
    };

    let sailing_m = farthest_boat_m(&player).await;
    assert!(sailing_m < 25.0, "sailing: {sailing_m} m");

    let (spectator, _) = connect_spectator(&server).await;
    let watching_m = farthest_boat_m(&spectator).await;
    assert!(watching_m < 25.0, "watching: {watching_m} m");

    let (returned, _) = connect_to(&url, server.certificate_hash.clone()).await;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(1) {
        let (_, boats, _) = next_snapshot(&returned).await;
        assert!(boats.iter().any(|boat| boat.acknowledged_input.is_some()));
        assert!(
            boats.iter().all(|boat| boat.id != "player-5"),
            "coming back shows the farthest boat"
        );
    }
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn stale_viewport_stream_cannot_overwrite_a_newer_update() {
    let server = start_server();
    let _fleet = [connect(&server).await, connect(&server).await];
    let (spectator, _) = connect_spectator(&server).await;
    let mut stale_stream = spectator
        .connection
        .open_uni()
        .await
        .unwrap()
        .await
        .unwrap();
    let stale = stream_message(&watch_message(-1, "player-1"));
    let (last, first) = stale.split_last().unwrap();
    stale_stream.write_all(first).await.unwrap();
    send_reliable(&spectator.connection, &watch_message(0, "player-2")).await;
    wait_until_watching(&spectator, "player-2").await;

    stale_stream.write_all(&[*last]).await.unwrap();
    for _ in 0..30 {
        assert_eq!(
            watched_boat(&spectator).await.as_deref(),
            Some("player-2"),
            "a stale viewport update changed the watched boat",
        );
    }
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn input_backlog_keeps_only_the_newest_quarter_second() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    let (initial_tick, _, _) = next_snapshot(&client).await;

    for sequence in 1..=100 {
        let input = encode_client_message(&ClientMessage::Input {
            sequence,
            forward: if sequence == 100 { -1.0 } else { 1.0 },
            turn: 0.0,
        })
        .unwrap();
        client.connection.send_datagram(input).unwrap();
    }

    let (acknowledged_tick, acknowledged) = timeout(Duration::from_secs(3), async {
        loop {
            let (tick, boats, _) = next_snapshot(&client).await;
            let local = boats
                .into_iter()
                .find(|boat| boat.id == "player-1")
                .unwrap();
            if local.acknowledged_input == Some(100) {
                break (tick, local);
            }
        }
    })
    .await
    .unwrap();

    assert!(acknowledged_tick <= initial_tick + 30);
    assert_eq!(acknowledged.forward, Some(-1.0));

    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn unfinished_reliable_stream_does_not_block_input_datagrams() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    next_snapshot(&client).await;

    let mut unfinished = client.connection.open_uni().await.unwrap().await.unwrap();
    unfinished.write_all(&[PROTOCOL_VERSION]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(25)).await;

    let input = encode_client_message(&ClientMessage::Input {
        sequence: 1,
        forward: 1.0,
        turn: 0.0,
    })
    .unwrap();
    client.connection.send_datagram(input).unwrap();

    timeout(Duration::from_secs(1), async {
        loop {
            let (_, boats, _) = next_snapshot(&client).await;
            let local = boats
                .into_iter()
                .find(|boat| boat.id == "player-1")
                .unwrap();
            if local.acknowledged_input == Some(1) {
                break;
            }
        }
    })
    .await
    .unwrap();

    drop(unfinished);
    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_player_without_datagrams_watches_and_steers() {
    let server = start_server();
    let (_other, _) = connect(&server).await;
    let url = server_url(server.address);
    let config = client_config(server.certificate_hash.clone());
    let (client, mut inputs) = connect_without_datagrams(&url, config).await;
    for _ in 0..60 {
        assert!(!next_snapshot(&client).await.1.is_empty());
    }

    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    send_reliable(&client.connection, &join).await;
    let mut rudders = Vec::new();
    for (sequences, turn) in [(1..=180, 1.0), (181..=360, -1.0)] {
        let mut rudder = 0.0;
        for sequence in sequences {
            let input = encode_client_message(&ClientMessage::Input {
                sequence,
                forward: 1.0,
                turn,
            })
            .unwrap();
            inputs.write_all(&stream_message(&input)).await.unwrap();
            let (_, boats, _) = next_snapshot(&client).await;
            if let Some(boat) = boats
                .iter()
                .find(|boat| boat.acknowledged_input.is_some_and(|input| input > 0))
            {
                let behind = sequence - boat.acknowledged_input.unwrap();
                assert!(behind < 10, "the server is {behind} commands behind");
                rudder = boat.rudder;
            }
        }
        rudders.push(rudder);
    }
    assert!(
        rudders[0].min(rudders[1]) < -0.1 && rudders[0].max(rudders[1]) > 0.1,
        "steering left, then right turned the rudder to {rudders:?}"
    );
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_refuses_datagrams_gets_its_snapshots_in_streams() {
    let server = start_server();
    let mut transport = transport(SAFARI_STREAMS);
    transport.datagram_receive_buffer_size(None);
    let mut config = client_config(server.certificate_hash.clone());
    config.quic_config_mut().transport_config(transport.into());
    let (client, _) = connect_with(&server_url(server.address), config, false).await;
    for _ in 0..200 {
        next_snapshot(&client).await;
    }
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_player_whose_browser_takes_no_more_from_streams_returns_to_their_boat() {
    let server = start_server();
    let url = format!("{}{BOAT_KEY_QUERY}7", server_url(server.address));
    let config = || {
        let mut transport = transport(SAFARI_STREAMS);
        // Stands in for the 16 MiB that Safari took with a stream for each message.
        transport.receive_window(100_000_u32.into());
        let mut config = client_config(server.certificate_hash.clone());
        config.quic_config_mut().transport_config(transport.into());
        config
    };
    let (player, _inputs) = connect_without_datagrams(&url, config()).await;
    send_reliable(&player.connection, &join_message()).await;
    let boat = controlled_boat(&player).await;
    let mut messages = player.messages.lock().await;
    while let Ok(Some(_)) = timeout(Duration::from_secs(5), messages.recv()).await {}
    assert!(player.connection.quic_connection().close_reason().is_none());

    let (returned, _inputs) = connect_without_datagrams(&url, config()).await;
    assert_eq!(controlled_boat(&returned).await, boat);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn messages_that_arrive_together_all_count() {
    let server = start_server();
    let config = client_config(server.certificate_hash.clone());
    let (client, _) = connect_with(&server_url(server.address), config, false).await;
    let mut stream = client.connection.open_uni().await.unwrap().await.unwrap();
    let no_datagrams = encode_client_message(&ClientMessage::NoDatagrams).unwrap();
    let together = [
        stream_message(&no_datagrams),
        stream_message(&join_message()),
    ];
    stream.write_all(&together.concat()).await.unwrap();
    controlled_boat(&client).await;
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn the_list_of_players_arrives_after_changing_while_the_stream_was_blocked() {
    let server = start_server();
    let mut transport = transport(SAFARI_STREAMS);
    // Room for the welcome and the first list, which is empty.
    transport.stream_receive_window(200_u32.into());
    let mut config = client_config(server.certificate_hash.clone());
    config.quic_config_mut().transport_config(transport.into());
    let endpoint = Endpoint::client(config).unwrap();
    let watching = endpoint.connect(server_url(server.address)).await.unwrap();
    let _players = [connect(&server).await, connect(&server).await];
    tokio::time::sleep(Duration::from_secs(1)).await;

    let mut messages = receive_messages(&watching, true);
    timeout(Duration::from_secs(5), async {
        loop {
            if let ServerMessage::Snapshot {
                players: Some(players),
                ..
            } = messages.recv().await.unwrap()
                && players.len() == 2
            {
                break;
            }
        }
    })
    .await
    .expect("the newest list must arrive");
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_long_message_ends_the_session() {
    let server = start_server();
    let (client, _) = connect_spectator(&server).await;
    let mut message = encode_client_message(&ClientMessage::Input {
        sequence: 1,
        forward: 1.0,
        turn: 0.0,
    })
    .unwrap();
    message.resize(1025, 0);
    send_reliable(&client.connection, &message).await;
    timeout(Duration::from_secs(5), client.connection.closed())
        .await
        .unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn reset_reliable_stream_does_not_block_later_viewport_updates() {
    let server = start_server();
    let _fleet = [connect(&server).await, connect(&server).await];
    let (spectator, _) = connect_spectator(&server).await;

    let mut reset_stream = spectator
        .connection
        .open_uni()
        .await
        .unwrap()
        .await
        .unwrap();
    reset_stream.write_all(&[PROTOCOL_VERSION]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    reset_stream.reset(0_u32.into()).unwrap();

    send_reliable(&spectator.connection, &watch_message(1, "player-2")).await;
    wait_until_watching(&spectator, "player-2").await;
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn server_rejects_client_messages_larger_than_one_kibibyte() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    send_reliable(&client.connection, &vec![0; 1025]).await;

    assert_eq!(close_reason(&client).await, CloseReason::InvalidMessage);
    // The server gives the page a second to read the reason.
    timeout(Duration::from_secs(5), client.connection.closed())
        .await
        .unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn unsupported_reliable_protocol_version_closes_the_session() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    let mut viewport = encode_client_message(&ClientMessage::Viewport {
        sequence: 1,
        spectator_target: None,
    })
    .unwrap();
    viewport[0] = PROTOCOL_VERSION - 1;
    send_reliable(&client.connection, &viewport).await;

    // The server gives the page a second to read the reason.
    timeout(Duration::from_secs(5), client.connection.closed())
        .await
        .unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn failed_session_does_not_consume_player_identity() {
    let server = start_server();
    let endpoint = client_endpoint(server.certificate_hash.clone());
    let invalid = endpoint
        .connect(&format!(
            "https://127.0.0.1:{}/wrong",
            server.address.port()
        ))
        .await;
    assert!(invalid.is_err());

    let (client, welcome) = connect(&server).await;
    assert!(matches!(
        welcome,
        ServerMessage::Welcome { player_id, .. } if player_id == "player-1"
    ));
    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn shutdown_signal_stops_server_and_closes_connections() {
    let (endpoint, certificate_hash) = server_endpoint();
    let address = endpoint.local_addr().unwrap();
    let (shutdown, shutdown_signal) = oneshot::channel();
    let task = tokio::spawn(async move { server::serve_until(&endpoint, shutdown_signal).await });
    let server = TestServer {
        address,
        certificate_hash,
        task,
    };
    let (client, _) = connect(&server).await;

    shutdown.send(()).unwrap();
    assert_eq!(close_reason(&client).await, CloseReason::Restarting);
    close(&client);
    timeout(Duration::from_secs(1), server.task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn shutdown_flushes_close_before_server_runtime_stops() {
    let (address_sender, address_receiver) = std::sync::mpsc::sync_channel(1);
    let (shutdown, shutdown_signal) = oneshot::channel();
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let (endpoint, certificate_hash) = server_endpoint();
                address_sender
                    .send((endpoint.local_addr().unwrap(), certificate_hash))
                    .unwrap();
                server::serve_until(&endpoint, shutdown_signal).await
            })
    });
    let (address, certificate_hash) = address_receiver.recv().unwrap();
    let (client, _) = connect_to(&server_url(address), certificate_hash).await;
    // The first snapshot shows that the match knows the session and ends it too.
    next_snapshot(&client).await;

    shutdown.send(()).unwrap();
    server.join().unwrap().unwrap();

    let close = timeout(Duration::from_secs(1), client.connection.closed())
        .await
        .unwrap();
    let ConnectionError::ApplicationClosed(close) = close else {
        panic!("expected application close, got {close:?}");
    };
    assert_eq!(close.code(), 1_u32.into());
    assert_eq!(close.reason(), b"Server shutting down");
}

#[cfg(unix)]
#[tokio::test]
async fn sigterm_gracefully_stops_the_server_process() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;

    let directory = std::env::temp_dir().join(format!(
        "pyboat-reload-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    tokio::fs::create_dir(&directory).await.unwrap();
    let certificate = directory.join("cert.pem");
    let key = directory.join("key.pem");
    let identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    identity
        .certificate_chain()
        .store_pemfile(&certificate)
        .await
        .unwrap();
    identity
        .private_key()
        .store_secret_pemfile(&key)
        .await
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
        .arg("127.0.0.1:0")
        .arg(&certificate)
        .arg(&key)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = timeout(Duration::from_secs(5), stdout.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let url = ready.strip_prefix("Server listening on ").unwrap();
    let certificate_hash = identity.certificate_chain().as_slice()[0].hash();
    let (client, first_welcome) = connect_to(url, certificate_hash).await;
    let ServerMessage::Welcome { player_id, .. } = first_welcome else {
        panic!("expected welcome");
    };
    assert_eq!(player_id, "player-1");
    let _snapshot = next_snapshot(&client).await;
    assert!(child.try_wait().unwrap().is_none());
    assert!(
        Command::new("kill")
            .arg("-TERM")
            .arg(child.id().unwrap().to_string())
            .status()
            .await
            .unwrap()
            .success()
    );
    assert!(
        timeout(Duration::from_secs(3), child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    tokio::fs::remove_dir_all(directory).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn connection_starts_as_spectator_without_spawning_a_boat() {
    let server = start_server();
    let (client, _) = connect_spectator(&server).await;
    let (_, boats, _) = next_snapshot(&client).await;
    assert!(boats.is_empty(), "connecting alone must not create a boat");
    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn one_address_cannot_take_every_place() {
    let server = start_server();
    let url = server_url(server.address);
    let crowd = client_endpoint(server.certificate_hash.clone());
    let mut held = Vec::new();
    for _ in 0..64 {
        held.extend(crowd.connect(&url).await);
    }

    let endpoint = client_endpoint(server.certificate_hash.clone());
    let connection = endpoint.connect(&url).await.unwrap();
    timeout(Duration::from_secs(1), connection.receive_datagram())
        .await
        .unwrap()
        .expect("a player from another address must get in");

    // A place is free again as soon as its connection ends.
    held.pop().unwrap().close(0_u32.into(), b"");
    tokio::time::sleep(Duration::from_secs(1)).await;
    crowd.connect(&url).await.unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn unfinished_handshakes_give_their_places_back() {
    let server = start_server();
    let mut handshakes = tokio::task::JoinSet::new();
    for _ in 0..16 {
        // The server's answers never arrive.
        let address = relay(server.address, Duration::ZERO, 0.001, Default::default()).await;
        let endpoint = client_endpoint(server.certificate_hash.clone());
        handshakes.spawn(async move { endpoint.connect(server_url(address)).await.is_ok() });
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    // From the address the relays share.
    let address = relay(
        server.address,
        Duration::ZERO,
        f64::INFINITY,
        Default::default(),
    )
    .await;
    let url = server_url(address);
    let endpoint = client_endpoint(server.certificate_hash.clone());
    assert!(endpoint.connect(&url).await.is_err());

    tokio::time::sleep(Duration::from_secs(5)).await;
    endpoint.connect(&url).await.unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_replaced_session_ends_although_a_stream_header_is_unfinished() {
    let server = start_server();
    let url = format!("{}{BOAT_KEY_QUERY}7", server_url(server.address));
    let (replaced, _) = connect_to(&url, server.certificate_hash.clone()).await;
    let quic = replaced.connection.quic_connection();
    let mut unfinished = quic.open_uni().await.unwrap();
    unfinished.write_all(&[0x40]).await.unwrap();
    next_snapshot(&replaced).await;

    let _latest = connect_to(&url, server.certificate_hash.clone()).await;
    let closed = timeout(Duration::from_secs(5), replaced.connection.closed())
        .await
        .unwrap();
    // This client also closes by itself once its session ends.
    assert!(
        matches!(closed, ConnectionError::ApplicationClosed(_)),
        "{closed}"
    );
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn one_returning_player_cannot_hold_connections_without_limit() {
    let server = start_server();
    let url = format!("{}{BOAT_KEY_QUERY}7", server_url(server.address));
    let (player, _) = connect_to(&url, server.certificate_hash.clone()).await;
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    send_reliable(&player.connection, &join).await;
    while next_snapshot(&player).await.1.is_empty() {}

    let mut connecting = tokio::task::JoinSet::new();
    for _ in 0..200 {
        // The server may open its HTTP/3 stream but none for the welcome.
        let mut transport = QuicTransportConfig::default();
        transport.max_concurrent_uni_streams(1_u32.into());
        let mut config = client_config(server.certificate_hash.clone());
        config.quic_config_mut().transport_config(transport.into());
        let endpoint = Endpoint::client(config).unwrap();
        let url = url.clone();
        connecting.spawn(async move { (endpoint.connect(&url).await.unwrap(), endpoint) });
    }
    let stalled = connecting.join_all().await;
    let open = || {
        let open = stalled
            .iter()
            .filter(|(connection, _)| connection.quic_connection().close_reason().is_none());
        open.count()
    };
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(open() <= 144, "{} connections with one key", open());
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(open(), 0, "waiting for their welcome");
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn the_server_stores_little_that_it_has_not_read() {
    let server = start_server();
    let (client, _) = connect_spectator(&server).await;
    // While these messages stay unfinished, the server reads no later one.
    let mut unfinished = Vec::new();
    for _ in 0..24 {
        let mut stream = client.connection.open_uni().await.unwrap().await.unwrap();
        stream.write_all(&[PROTOCOL_VERSION]).await.unwrap();
        unfinished.push(stream);
    }

    let mut stream = client.connection.open_uni().await.unwrap().await.unwrap();
    timeout(Duration::from_secs(5), stream.write_all(&[0; 100_000]))
        .await
        .expect_err("the server took in 100 kB that nobody reads");
    close(&client);
    server.task.abort();
}

// Carries UDP between one client and the server with `delay` each way. What
// exceeds `bytes_per_second` towards the client queues without limit, and what
// arrives while the line is `cut` is lost.
async fn relay(
    server: std::net::SocketAddr,
    delay: Duration,
    bytes_per_second: f64,
    cut: Arc<AtomicBool>,
) -> std::net::SocketAddr {
    let outer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let inner = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = outer.local_addr().unwrap();
    tokio::spawn(async move {
        let mut client = None;
        let mut line_free = Instant::now();
        let mut up = VecDeque::<(Instant, Vec<u8>)>::new();
        let mut down = VecDeque::<(Instant, Vec<u8>)>::new();
        let mut from_client = [0; 2048];
        let mut from_server = [0; 2048];
        loop {
            let up_due = up.front().map_or_else(Instant::now, |packet| packet.0);
            let down_due = down.front().map_or_else(Instant::now, |packet| packet.0);
            tokio::select! {
                Ok((size, sender)) = outer.recv_from(&mut from_client) => {
                    client = Some(sender);
                    if cut.load(Ordering::Relaxed) {
                        continue;
                    }
                    up.push_back((Instant::now() + delay, from_client[..size].to_vec()));
                }
                Ok((size, _)) = inner.recv_from(&mut from_server) => {
                    if cut.load(Ordering::Relaxed) {
                        continue;
                    }
                    line_free = line_free.max(Instant::now())
                        + Duration::from_secs_f64(size as f64 / bytes_per_second);
                    down.push_back((line_free + delay, from_server[..size].to_vec()));
                }
                () = sleep_until(up_due), if !up.is_empty() => {
                    inner.send_to(&up.pop_front().unwrap().1, server).await.unwrap();
                }
                () = sleep_until(down_due), if !down.is_empty() => {
                    outer.send_to(&down.pop_front().unwrap().1, client.unwrap()).await.unwrap();
                }
            }
        }
    });
    address
}

// How many ticks old each snapshot is as it reaches a player 40 ms away who
// sees at least `boats` boats. This begins with an outage, in the flight after
// joining.
async fn snapshot_ages(
    boats: usize,
    bytes_per_second: f64,
    datagrams: bool,
    outage: Duration,
) -> Vec<i64> {
    let server = start_server();
    // The longest name, so that few boats exceed a datagram.
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "🚢".repeat(24),
        input_sequence: 1,
    })
    .unwrap();
    let cut = Arc::new(AtomicBool::new(false));
    let mut fleet = Vec::new();
    for _ in 1..boats {
        let client = connect_spectator(&server).await.0;
        send_reliable(&client.connection, &join).await;
        fleet.push(client);
    }
    // The flight reaches little farther than the boat watched before. Where boats
    // spawn depends on the waves at the tick their joins arrive, so a player who
    // sees too few stays in the fleet and another one joins.
    let player = loop {
        assert!(
            fleet.len() < boats + 8,
            "no player saw {boats} boats after joining"
        );
        let address = relay(
            server.address,
            Duration::from_millis(40),
            bytes_per_second,
            Arc::clone(&cut),
        )
        .await;
        let url = server_url(address);
        let player = if datagrams {
            connect_to(&url, server.certificate_hash.clone()).await.0
        } else {
            let config = client_config(server.certificate_hash.clone());
            connect_without_datagrams(&url, config).await.0
        };
        let watched = format!("player-{}", fleet.len());
        send_reliable(&player.connection, &watch_message(1, &watched)).await;
        wait_until_watching(&player, &watched).await;
        send_reliable(&player.connection, &join).await;
        let seen = timeout(Duration::from_secs(2), async {
            loop {
                let (_, seen, _) = next_snapshot(&player).await;
                if seen.iter().any(|boat| boat.acknowledged_input.is_some()) {
                    break seen.len();
                }
            }
        })
        .await
        .expect("the player should get a boat");
        if seen >= boats {
            break player;
        }
        fleet.push(player);
    };

    let (nearby, _) = connect_spectator(&server).await;
    let start = Instant::now();
    let (start_tick, _, _) = next_snapshot(&nearby).await;
    let mut ages = Vec::new();
    while player.messages.lock().await.try_recv().is_ok() {}
    if !outage.is_zero() {
        cut.store(true, Ordering::Relaxed);
        tokio::time::sleep(outage).await;
        cut.store(false, Ordering::Relaxed);
        // QUIC tries a silent line again only after about the time that it has
        // been silent for.
        let mut messages = player.messages.lock().await;
        while messages.try_recv().is_ok() {}
        timeout(2 * outage, messages.recv()).await.unwrap();
    }
    while start.elapsed() < 3 * outage + Duration::from_millis(2500) {
        let (tick, _, _) = next_snapshot(&player).await;
        let now_tick = start_tick as i64 + (start.elapsed().as_secs_f64() * 60.0) as i64;
        ages.push(now_tick - tick as i64);
    }
    server.task.abort();
    ages
}

#[tokio::test(start_paused = true)]
async fn snapshots_over_one_datagram_keep_their_rate_over_a_distance() {
    let ages = snapshot_ages(8, f64::INFINITY, true, Duration::ZERO).await;
    assert!(
        ages.len() > 125,
        "{} snapshots arrived in 150 ticks",
        ages.len()
    );
}

#[tokio::test(start_paused = true)]
async fn a_slow_connection_receives_recent_snapshots() {
    // Snapshots of two boats fit a datagram, those of eight do not. Neither
    // connection carries sixty of them a second.
    for datagrams in [true, false] {
        for (boats, bytes_per_second) in [(2, 10_000.0), (8, 40_000.0)] {
            let ages = snapshot_ages(boats, bytes_per_second, datagrams, Duration::ZERO).await;
            let oldest = ages.iter().max().unwrap();
            assert!(
                *oldest < 60,
                "{boats} boats, datagrams {datagrams}: a snapshot arrived {oldest} ticks old"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_outage_leaves_few_old_snapshots_waiting() {
    for datagrams in [true, false] {
        let ages = snapshot_ages(8, 40_000.0, datagrams, Duration::from_millis(1500)).await;
        let old = ages.iter().filter(|age| **age > 60).count();
        assert!(
            old < 30 && ages.len() > 60,
            "datagrams {datagrams}: ages in ticks after an outage: {ages:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_match_catches_up_after_a_short_stall_but_not_a_long_one() {
    let server = start_server();
    let (client, _) = connect(&server).await;
    for (stall, expected_ticks) in [
        (Duration::from_millis(200), 72),
        (Duration::from_secs(5), 60),
    ] {
        let (before_tick, _, _) = next_snapshot(&client).await;
        tokio::time::advance(stall).await;
        let resumed = Instant::now();
        let mut latest_tick = before_tick;
        while resumed.elapsed() < Duration::from_secs(1) {
            latest_tick = next_snapshot(&client).await.0;
        }

        let ticks = latest_tick - before_tick;
        assert!(
            ticks.abs_diff(expected_ticks) <= 10,
            "{ticks} ticks in the second after a stall of {stall:?}"
        );
    }
    close(&client);
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_player_whose_connection_drops_gets_their_boat_back() {
    let server = start_server();
    let (watcher, _) = connect_spectator(&server).await;
    let connect_with_key = async |key: u128| {
        let url = format!("{}{BOAT_KEY_QUERY}{key:032x}", server_url(server.address));
        connect_to(&url, server.certificate_hash.clone()).await.0
    };
    let input = |sequence| {
        encode_client_message(&ClientMessage::Input {
            sequence,
            forward: 1.0,
            turn: 0.0,
        })
        .unwrap()
    };
    // The controlled boat, once the server has applied command `sequence`.
    let controlled_boat = async |client: &TestClient, sequence| {
        timeout(Duration::from_secs(1), async {
            loop {
                let (_, boats, _) = next_snapshot(client).await;
                if let Some(boat) = boats
                    .into_iter()
                    .find(|boat| boat.acknowledged_input == Some(sequence))
                {
                    break boat.id;
                }
            }
        })
        .await
        .unwrap()
    };
    // The server first believes the old connection is still open; then the page
    // closes it, as it does when it is reloaded.
    for closes in [false, true] {
        let player = connect_with_key(7).await;
        let join = encode_client_message(&ClientMessage::Join {
            nickname: "Sailor".into(),
            input_sequence: 1,
        })
        .unwrap();
        send_reliable(&player.connection, &join).await;
        let boat_id = controlled_boat(&player, 0).await;
        player.connection.send_datagram(input(40)).unwrap();
        assert_eq!(controlled_boat(&player, 40).await, boat_id);
        if closes {
            close(&player);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }

        let stranger = connect_with_key(8).await;
        let (_, boats, _) = next_snapshot(&stranger).await;
        let boat = boats.iter().find(|boat| boat.id == boat_id).unwrap();
        assert_eq!(boat.acknowledged_input, None);

        let returned = connect_with_key(7).await;
        assert_eq!(controlled_boat(&returned, 0).await, boat_id);
        returned.connection.send_datagram(input(1)).unwrap();
        assert_eq!(controlled_boat(&returned, 1).await, boat_id);

        close(&returned);
        timeout(Duration::from_secs(40), async {
            while !next_snapshot(&watcher).await.1.is_empty() {}
        })
        .await
        .unwrap();
        close(&stranger);
    }
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn players_who_join_at_once_each_get_one_boat_clear_of_the_others() {
    let server = start_server();
    let mut clients = Vec::new();
    for _ in 0..6 {
        clients.push(connect_spectator(&server).await.0);
    }
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    for client in &clients {
        send_reliable(&client.connection, &join).await;
        send_reliable(&client.connection, &join).await;
    }

    let mut starts_m = Vec::<[f64; 2]>::new();
    for client in &clients {
        let boat = timeout(Duration::from_secs(2), async {
            loop {
                let (_, boats, _) = next_snapshot(client).await;
                if let Some(boat) = boats
                    .into_iter()
                    .find(|boat| boat.acknowledged_input.is_some())
                {
                    break boat;
                }
            }
        })
        .await
        .unwrap();
        for [x_m, y_m] in &starts_m {
            let distance_m = (boat.x - x_m).hypot(boat.y - y_m);
            // They start 8 m apart and drift in the waves until they are seen.
            assert!(distance_m > 6.0, "{distance_m} m apart");
        }
        starts_m.push([boat.x, boat.y]);
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (newcomer, _) = connect_spectator(&server).await;
    let ServerMessage::Snapshot { players, .. } = next_message(&newcomer).await else {
        panic!("expected a snapshot");
    };
    assert_eq!(players.unwrap().len(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_visitor_to_a_full_match_watches_and_learns_when_a_boat_is_free() {
    let server = start_server();
    let mut players = Vec::new();
    for _ in 0..64 {
        players.push(connect(&server).await.0);
    }
    let boat_free = async |client: &TestClient| {
        timeout(Duration::from_secs(1), async {
            loop {
                if let ServerMessage::Places { boat_free, .. } = next_message(client).await {
                    break boat_free;
                }
            }
        })
        .await
        .unwrap()
    };
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Visitor".into(),
        input_sequence: 1,
    })
    .unwrap();

    let (visitor, _) = connect_spectator(&server).await;
    assert!(!boat_free(&visitor).await);
    send_reliable(&visitor.connection, &join).await;
    for _ in 0..30 {
        if let ServerMessage::Snapshot {
            controlled_boat_id, ..
        } = next_message(&visitor).await
        {
            assert_eq!(controlled_boat_id, None);
        }
    }

    close(&players[0]);
    assert!(boat_free(&visitor).await);
    send_reliable(&visitor.connection, &join).await;
    timeout(Duration::from_secs(1), async {
        while !matches!(
            next_message(&visitor).await,
            ServerMessage::Snapshot {
                controlled_boat_id: Some(_),
                ..
            }
        ) {}
    })
    .await
    .unwrap();
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_full_server_says_so_to_the_next_visitor() {
    let server = start_server();
    let mut visitors = Vec::new();
    for _ in 0..80 {
        visitors.push(connect_spectator(&server).await.0);
    }

    let (_, message) = connect_spectator(&server).await;
    assert_eq!(message, ServerMessage::Closing(CloseReason::MatchFull));
    server.task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_player_returns_although_their_dead_connection_fills_the_last_place() {
    let server = start_server();
    let url = format!("{}{BOAT_KEY_QUERY}7", server_url(server.address));
    let connect = async || connect_to(&url, server.certificate_hash.clone()).await.0;
    let dead = connect().await;
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    send_reliable(&dead.connection, &join).await;
    timeout(Duration::from_secs(2), async {
        while !next_snapshot(&dead)
            .await
            .1
            .iter()
            .any(|boat| boat.acknowledged_input.is_some())
        {}
    })
    .await
    .unwrap();
    let mut spectators = Vec::new();
    for _ in 1..80 {
        spectators.push(connect_spectator(&server).await.0);
    }

    let returned = connect().await;
    next_snapshot(&returned).await;
    // Someone takes the place of a page that is reloaded.
    close(&returned);
    tokio::time::sleep(Duration::from_secs(1)).await;
    spectators.push(connect_spectator(&server).await.0);
    let returned = connect().await;
    let (_, boats, _) = next_snapshot(&returned).await;
    assert!(boats.iter().any(|boat| boat.acknowledged_input.is_some()));
    server.task.abort();
}
