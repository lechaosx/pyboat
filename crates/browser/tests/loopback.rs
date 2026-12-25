use browser::MultiplayerClient;
use protocol::{
    ClientMessage, ServerMessage, SnapshotParts, decode_server_message, encode_client_message,
    stream_message, take_stream_message,
};
use simulation::TICKS_PER_SECOND;
use tokio::time::{Duration, timeout};
use wtransport::{ClientConfig, Connection, Endpoint, Identity, RecvStream};

const TICK_SECONDS: f64 = 1.0 / TICKS_PER_SECOND as f64;

struct FromServer {
    connection: Connection,
    stream: RecvStream,
    received: Vec<u8>,
    parts: SnapshotParts,
}

impl FromServer {
    async fn next(&mut self) -> ServerMessage {
        let message = timeout(Duration::from_secs(1), async {
            let mut buffer = [0; 512];
            loop {
                if let Some(message) = take_stream_message(&mut self.received, usize::MAX).unwrap()
                {
                    break message;
                }
                tokio::select! {
                    datagram = self.connection.receive_datagram() => {
                        if let Some(snapshot) = self.parts.accept(&datagram.unwrap()) {
                            break snapshot;
                        }
                    }
                    read = self.stream.read(&mut buffer) => {
                        self.received.extend_from_slice(&buffer[..read.unwrap().unwrap()]);
                    }
                }
            }
        })
        .await
        .unwrap();
        decode_server_message(&message).unwrap()
    }
}

#[tokio::test]
async fn browser_client_predicts_and_reconciles_against_the_real_server() {
    let identity = Identity::self_signed(["127.0.0.1"]).unwrap();
    let certificate_hash = identity.certificate_chain().as_slice()[0].hash();
    let endpoint = server::endpoint("127.0.0.1:0".parse().unwrap(), identity).unwrap();
    let address = endpoint.local_addr().unwrap();
    let server = tokio::spawn(async move {
        server::serve_until(&endpoint, std::future::pending::<std::io::Result<()>>()).await
    });
    let client_endpoint = Endpoint::client(
        ClientConfig::builder()
            .with_bind_default()
            .with_server_certificate_hashes([certificate_hash])
            .build(),
    )
    .unwrap();
    let connection = client_endpoint
        .connect(&format!("https://127.0.0.1:{}/game", address.port()))
        .await
        .unwrap();
    let mut from_server = FromServer {
        stream: connection.accept_uni().await.unwrap(),
        connection: connection.clone(),
        received: Vec::new(),
        parts: SnapshotParts::default(),
    };
    let mut client = MultiplayerClient::new();

    client.accept(from_server.next().await);
    let join = encode_client_message(&ClientMessage::Join {
        input_sequence: 1,
        nickname: "Sailor".into(),
    })
    .unwrap();
    let mut stream = connection.open_uni().await.unwrap().await.unwrap();
    stream.write_all(&stream_message(&join)).await.unwrap();
    stream.finish().await.unwrap();
    while client.player_id().is_none() {
        client.accept(from_server.next().await);
    }
    let player_id = client.player_id().unwrap().to_owned();
    client.set_motion_intent(1.0, 0.5);

    let mut last_sequence = 0;
    let mut received_snapshots = 0;
    let mut skipped_snapshots = 0;
    let authoritative = timeout(Duration::from_secs(2), async {
        loop {
            if last_sequence < 30 {
                for input in client.take_inputs(TICK_SECONDS) {
                    let ClientMessage::Input { sequence, .. } = &input else {
                        panic!("fixed-tick input generation returned a viewport message");
                    };
                    last_sequence = *sequence;
                    let encoded = encode_client_message(&input).unwrap();
                    connection.send_datagram(encoded).unwrap();
                }
            }

            let message = from_server.next().await;
            let local = match &message {
                ServerMessage::Snapshot { boats, .. } => {
                    received_snapshots += 1;
                    boats
                        .iter()
                        .find(|boat| boat.id == player_id)
                        .unwrap()
                        .clone()
                }
                message => panic!("only snapshots follow the welcome, got {message:?}"),
            };
            let fully_acknowledged = local.acknowledged_input == Some(30);
            if received_snapshots % 4 == 0 || fully_acknowledged {
                client.accept(message);
            } else {
                skipped_snapshots += 1;
            }
            if fully_acknowledged {
                break local;
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(last_sequence, 30);
    assert!(skipped_snapshots > 0);
    assert_eq!(
        client.boat(&player_id).unwrap().snapshot.acknowledged_input,
        Some(30)
    );
    assert!(authoritative.x.is_finite() && authoritative.y.is_finite());
    let predicted = client.camera_m().unwrap().as_dvec2();
    assert!(predicted.x.is_finite() && predicted.y.is_finite());
    assert!((predicted.x - authoritative.x).hypot(predicted.y - authoritative.y) < 1.0);

    connection.close(0_u32.into(), b"test complete");
    server.abort();
}
