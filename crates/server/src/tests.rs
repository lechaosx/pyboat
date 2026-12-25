use super::*;
use protocol::{
    ClientMessage, ServerMessage, SnapshotParts, decode_server_message, encode_client_message,
    stream_message, take_stream_message,
};
use std::{path::Path, time::Duration};
use tokio::time::timeout;
use wtransport::{ClientConfig, Connection, Endpoint, endpoint::endpoint_side::Client};

/// Runs out only if what a test waits for never happens, even on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(30);

fn client(identity: &Identity) -> Endpoint<Client> {
    Endpoint::client(
        ClientConfig::builder()
            .with_bind_default()
            .with_server_certificate_hashes([identity.certificate_chain().as_slice()[0].hash()])
            .build(),
    )
    .unwrap()
}

async fn welcome(connection: &Connection) -> ServerMessage {
    let mut stream = timeout(PATIENCE, connection.accept_uni())
        .await
        .unwrap()
        .unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 512];
    loop {
        if let Some(message) = take_stream_message(&mut bytes, usize::MAX).unwrap() {
            break decode_server_message(&message).unwrap();
        }
        let count = stream.read(&mut buffer).await.unwrap().unwrap();
        bytes.extend_from_slice(&buffer[..count]);
    }
}

async fn next_snapshot(connection: &Connection) -> ServerMessage {
    let mut parts = SnapshotParts::default();
    loop {
        let datagram = connection.receive_datagram().await.unwrap();
        if let Some(snapshot) = parts.accept(&datagram) {
            break decode_server_message(&snapshot).unwrap();
        }
    }
}

/// Connects once the server presents `certificate`, which `endpoint` trusts.
async fn connect_to_installed(
    endpoint: &Endpoint<Client>,
    url: &str,
    certificate: &str,
) -> Connection {
    let start = tokio::time::Instant::now();
    loop {
        match endpoint.connect(url).await {
            Ok(connection) => break connection,
            Err(error) if start.elapsed() > PATIENCE => {
                panic!("no connection with the {certificate} certificate: {error}")
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
}

async fn write_identity(identity: &Identity, certificate: &Path, key: &Path) {
    identity
        .certificate_chain()
        .store_pemfile(certificate)
        .await
        .unwrap();
    identity
        .private_key()
        .store_secret_pemfile(key)
        .await
        .unwrap();
}

/// Off the test's thread, which also runs both ends of the connections: a busy
/// disk can hold up a write until they time out.
async fn replace_preserving_metadata(path: &Path, contents: &str) {
    let path = path.to_owned();
    let mut contents = contents.as_bytes().to_vec();
    assert!(contents.len() < 4096);
    contents.resize(4096, b'\n');
    tokio::task::spawn_blocking(move || {
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, contents).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn certificate_polling_preserves_connections_and_retries_invalid_replacements() {
    let directory = std::env::temp_dir().join(format!(
        "pyboat-poll-{}-{}",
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
    write_identity(&identity, &certificate, &key).await;
    replace_preserving_metadata(
        &certificate,
        &identity.certificate_chain().as_slice()[0].to_pem(),
    )
    .await;
    replace_preserving_metadata(&key, &identity.private_key().to_secret_pem()).await;
    let endpoint = server::endpoint(
        "127.0.0.1:0".parse().unwrap(),
        Identity::load_pemfiles(&certificate, &key).await.unwrap(),
    )
    .unwrap();
    let url = format!("https://{}/game", endpoint.local_addr().unwrap());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let task_certificate = certificate.clone();
    let task_key = key.clone();
    let task = tokio::spawn(async move {
        server::serve_until(&endpoint, async {
            tokio::select! {
                _ = stopped => Ok::<(), io::Error>(()),
                _ = poll_certificates(&endpoint, &task_certificate, &task_key, Duration::from_millis(20)) => unreachable!(),
            }
        }).await.unwrap();
    });
    let first_endpoint = client(&identity);
    let first = first_endpoint.connect(&url).await.unwrap();
    let ServerMessage::Welcome {
        player_id,
        match_seed,
        ..
    } = welcome(&first).await
    else {
        panic!("expected welcome")
    };
    assert_eq!(player_id, "player-1");
    let join = encode_client_message(&ClientMessage::Join {
        nickname: "Sailor".into(),
        input_sequence: 1,
    })
    .unwrap();
    let mut stream = first.open_uni().await.unwrap().await.unwrap();
    stream.write_all(&stream_message(&join)).await.unwrap();
    stream.finish().await.unwrap();
    let (before_tick, boat_id) = timeout(PATIENCE, async {
        loop {
            if let ServerMessage::Snapshot {
                tick,
                controlled_boat_id: Some(boat_id),
                boats,
                ..
            } = next_snapshot(&first).await
                && boats
                    .iter()
                    .any(|boat| boat.id == boat_id && boat.acknowledged_input == Some(0))
            {
                break (tick, boat_id);
            }
        }
    })
    .await
    .unwrap();
    let renewed = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    replace_preserving_metadata(
        &certificate,
        &renewed.certificate_chain().as_slice()[0].to_pem(),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let old_endpoint = client(&identity);
    let old = old_endpoint.connect(&url).await.unwrap();
    assert!(
        matches!(welcome(&old).await, ServerMessage::Welcome { match_seed: seed, .. } if seed == match_seed)
    );
    old.close(0_u32.into(), b"complete");
    tokio::fs::write(&key, b"invalid private key")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let old = old_endpoint.connect(&url).await.unwrap();
    assert!(
        matches!(welcome(&old).await, ServerMessage::Welcome { match_seed: seed, .. } if seed == match_seed)
    );
    old.close(0_u32.into(), b"complete");
    tokio::fs::remove_file(&key).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let old = old_endpoint.connect(&url).await.unwrap();
    assert!(
        matches!(welcome(&old).await, ServerMessage::Welcome { match_seed: seed, .. } if seed == match_seed)
    );
    old.close(0_u32.into(), b"complete");
    renewed
        .private_key()
        .store_secret_pemfile(&key)
        .await
        .unwrap();
    replace_preserving_metadata(&key, &renewed.private_key().to_secret_pem()).await;
    let new_endpoint = client(&renewed);
    let replacement = connect_to_installed(&new_endpoint, &url, "renewed").await;
    assert!(
        matches!(welcome(&replacement).await, ServerMessage::Welcome { match_seed: seed, .. } if seed == match_seed)
    );
    let next_identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    replace_preserving_metadata(
        &certificate,
        &next_identity.certificate_chain().as_slice()[0].to_pem(),
    )
    .await;
    replace_preserving_metadata(&key, &next_identity.private_key().to_secret_pem()).await;
    let next_endpoint = client(&next_identity);
    let next = connect_to_installed(&next_endpoint, &url, "next").await;
    assert!(
        matches!(welcome(&next).await, ServerMessage::Welcome { match_seed: seed, .. } if seed == match_seed)
    );
    timeout(PATIENCE, async {
        loop {
            if let ServerMessage::Snapshot {
                tick,
                controlled_boat_id,
                boats,
                ..
            } = next_snapshot(&first).await
                && tick > before_tick
                && controlled_boat_id.as_ref() == Some(&boat_id)
                && boats.iter().any(|boat| {
                    boat.id == boat_id
                        && boat.nickname == "Sailor"
                        && boat.acknowledged_input == Some(0)
                })
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    first.close(0_u32.into(), b"complete");
    replacement.close(0_u32.into(), b"complete");
    next.close(0_u32.into(), b"complete");
    stop.send(()).unwrap();
    task.await.unwrap();
    tokio::fs::remove_dir_all(directory).await.unwrap();
}
