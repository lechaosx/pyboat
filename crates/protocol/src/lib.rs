use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};
pub use simulation::WorldGeometry;

// Postcard encodes these enums and structs positionally. Reordering or changing
// fields is a wire-contract change and requires a new version. So is changing
// the world `game` generates from a match seed, because clients predict and
// render that world from the seed in Welcome. Predicted boat geometry must also
// agree between clients and servers.
pub const PROTOCOL_VERSION: u8 = 31;
const LEAVE_BOAT_SUPPORTED: u8 = 1;

/// Precedes, in the address a page connects to, its secret key in hexadecimal.
/// The key returns the boat that an ended connection left adrift. The server
/// sends it to nobody, so only the browser that chose it can ask for that boat.
pub const BOAT_KEY_QUERY: &str = "?boat_key=";

/// How many streams carry the input or the snapshots of a page whose browser has
/// no datagrams. Messages take turns on them, so a lost packet delays those
/// behind it on its own stream and the others go on.
///
/// Streams stay open and carry many messages, each behind its length, because
/// Safari stops receiving where each message has a stream of its own: after about
/// a hundred streams on some systems, and after 16 MiB on all measured (WebKit
/// bugs 317084 and 319818). One reporter saw a single stream that stayed open
/// carry 92 MB (Safari 26 on macOS). Several such streams, and iPhones, are
/// untested. If the data ends there as well, the page connects again after a few
/// seconds of silence.
pub const LANES: usize = 4;

/// A message as streams carry it.
pub fn stream_message(message: &[u8]) -> Vec<u8> {
    let length = u16::try_from(message.len()).expect("messages are shorter than 64 KiB");
    [&length.to_le_bytes(), message].concat()
}

/// Takes the next whole message out of what a stream has `received`.
pub fn take_stream_message(
    received: &mut Vec<u8>,
    maximum_bytes: usize,
) -> Result<Option<Vec<u8>>, ProtocolError> {
    let Some((length, rest)) = received.split_first_chunk() else {
        return Ok(None);
    };
    let length = usize::from(u16::from_le_bytes(*length));
    if length > maximum_bytes {
        return Err(ProtocolError::TooLong(length));
    }
    let Some(message) = rest.get(..length).map(<[u8]>::to_vec) else {
        return Ok(None);
    };
    received.drain(..size_of::<u16>() + length);
    Ok(Some(message))
}

/// Goes before each part of a snapshot: the snapshot's number, the part's index
/// and the number of parts.
const PART_HEADER_BYTES: usize = size_of::<u32>() + 2;

/// The datagrams of at most `maximum_bytes` that carry a snapshot. Each one sent
/// on a connection needs a higher `number` than those before.
pub fn snapshot_datagrams(
    number: u32,
    snapshot: &[u8],
    maximum_bytes: usize,
) -> impl Iterator<Item = Vec<u8>> {
    let parts = snapshot.chunks(maximum_bytes - PART_HEADER_BYTES);
    let count = u8::try_from(parts.len()).expect("snapshots fit 255 datagrams");
    (0..count)
        .zip(parts)
        .map(move |(index, part)| [&number.to_le_bytes(), &[index, count][..], part].concat())
}

/// Puts snapshots together from their datagrams. A newer one replaces one that
/// still misses parts, because waiting for them would only show older boats.
#[derive(Default)]
pub struct SnapshotParts {
    number: u32,
    parts: Vec<Option<Vec<u8>>>,
}

impl SnapshotParts {
    /// Returns the snapshot that `datagram` completes.
    pub fn accept(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        let (number, rest) = datagram.split_first_chunk()?;
        let number = u32::from_le_bytes(*number);
        let (&[index, count], part) = rest.split_first_chunk()?;
        if number < self.number {
            return None;
        }
        if number > self.number || self.parts.is_empty() {
            self.number = number;
            self.parts = vec![None; count.into()];
        }
        *self.parts.get_mut(usize::from(index))? = Some(part.to_vec());
        let parts = self.parts.iter().flatten();
        (parts.clone().count() == self.parts.len()).then(|| parts.flatten().copied().collect())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    Join {
        nickname: String,
        input_sequence: i64,
    },
    Input {
        sequence: i64,
        forward: f32,
        turn: f32,
    },
    Viewport {
        sequence: i64,
        spectator_target: Option<String>,
    },
    LeaveBoat {
        boat_id: String,
    },
    /// The browser has no datagrams, so snapshots have to come in streams.
    NoDatagrams,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome {
        player_id: String,
        match_seed: u64,
        world_geometry: WorldGeometry,
    },
    Snapshot {
        tick: u64,
        controlled_boat_id: Option<String>,
        focus_m: [f64; 2],
        boats: Vec<BoatSnapshot>,
        players: Option<Vec<PlayerSummary>>,
        removed_player_ids: Vec<String>,
        impacts: Vec<HullImpact>,
    },
    /// The last message of a session that the server ends. A browser does not
    /// learn the reason in the close of the QUIC connection.
    Closing(CloseReason),
    /// Whether a player who joins gets a boat. Holds from `tick` on, and is
    /// true until the first of these messages.
    Places { tick: u64, boat_free: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseReason {
    MatchFull,
    Restarting,
    InvalidMessage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerSummary {
    pub id: String,
    pub nickname: String,
}

/// How far from the boat in view a client gets boats, whatever it asks for,
/// except on the flight after joining. The page's picture is at most 7:3, whose
/// corners are 16.6 m from its middle, and half a boat with its rudder adds
/// 2.3 m. The rest is the way two boats close while the client draws up to
/// 0.25 s ahead of the server: 4.4 m at 8.75 m/s each, the fastest seen in
/// simulated storms.
pub const VISIBILITY_RADIUS_M: f64 = 24.0;

/// How far a player hears a hull impact. Snapshots leave out those beyond it.
pub const IMPACT_HEARING_RADIUS_M: f64 = 180.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HullImpact {
    pub id: u64,
    pub tick: u64,
    pub position_m: [f64; 2],
    pub impulse_n_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoatSnapshot {
    pub id: String,
    pub nickname: String,
    pub health: f32,
    pub last_hit_tick: Option<u64>,
    pub wreck: bool,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub angle: f64,
    pub angular_velocity: f64,
    pub sail: f64,
    pub sail_angular_velocity: f64,
    pub rudder: f64,
    pub rudder_angular_velocity: f64,
    pub forward: Option<f32>,
    pub turn: Option<f32>,
    pub acknowledged_input: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    Codec(String),
    UnsupportedVersion(u8),
    MissingVersion,
    TooLong(usize),
    InvalidMotionIntent,
    InvalidNickname,
    InvalidJoinSequence,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(error) => write!(formatter, "protocol codec error: {error}"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported protocol version {version}")
            }
            Self::MissingVersion => formatter.write_str("protocol message is missing its version"),
            Self::TooLong(bytes) => write!(formatter, "protocol message of {bytes} bytes"),
            Self::InvalidMotionIntent => {
                formatter.write_str("motion intent values must be finite and between -1 and 1")
            }
            Self::InvalidNickname => formatter
                .write_str("nickname must contain 1–24 characters and no control characters"),
            Self::InvalidJoinSequence => {
                formatter.write_str("join input sequence must be positive")
            }
        }
    }
}

impl Error for ProtocolError {}

pub fn decode_client_message(message: &[u8]) -> Result<ClientMessage, ProtocolError> {
    let (message, _) = decode_message(message)?;
    validate_client_message(&message)?;
    Ok(message)
}

pub fn encode_client_message(message: &ClientMessage) -> Result<Vec<u8>, ProtocolError> {
    validate_client_message(message)?;
    encode_message(message)
}

fn validate_client_message(message: &ClientMessage) -> Result<(), ProtocolError> {
    match message {
        ClientMessage::Join { input_sequence, .. } if *input_sequence <= 0 => {
            Err(ProtocolError::InvalidJoinSequence)
        }
        ClientMessage::Join { nickname, .. } if !valid_nickname(nickname) => {
            Err(ProtocolError::InvalidNickname)
        }
        ClientMessage::Input { forward, turn, .. }
            if !forward.is_finite()
                || !turn.is_finite()
                || !(-1.0..=1.0).contains(forward)
                || !(-1.0..=1.0).contains(turn) =>
        {
            Err(ProtocolError::InvalidMotionIntent)
        }
        _ => Ok(()),
    }
}

pub fn valid_nickname(nickname: &str) -> bool {
    !nickname.trim().is_empty()
        && nickname.chars().count() <= 24
        && !nickname.chars().any(char::is_control)
}

pub fn decode_server_message(message: &[u8]) -> Result<ServerMessage, ProtocolError> {
    decode_message(message).map(|(message, _)| message)
}

pub fn decode_server_message_with_leave_support(
    bytes: &[u8],
) -> Result<(ServerMessage, bool), ProtocolError> {
    let (message, trailer) = decode_message(bytes)?;
    let supports_leave = matches!(message, ServerMessage::Welcome { .. })
        && trailer.first() == Some(&LEAVE_BOAT_SUPPORTED);
    Ok((message, supports_leave))
}

pub fn encode_server_message(message: &ServerMessage) -> Result<Vec<u8>, ProtocolError> {
    let mut bytes = encode_message(message)?;
    if matches!(message, ServerMessage::Welcome { .. }) {
        // The v22 decoder ignores bytes after Welcome. Only peers that see
        // this trailer can send LeaveBoat to a server that understands it.
        bytes.push(LEAVE_BOAT_SUPPORTED);
    }
    Ok(bytes)
}

fn encode_message<T: Serialize>(message: &T) -> Result<Vec<u8>, ProtocolError> {
    postcard::to_extend(message, vec![PROTOCOL_VERSION])
        .map_err(|error| ProtocolError::Codec(error.to_string()))
}

fn decode_message<'a, T: Deserialize<'a>>(
    message: &'a [u8],
) -> Result<(T, &'a [u8]), ProtocolError> {
    let (&version, payload) = message.split_first().ok_or(ProtocolError::MissingVersion)?;
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(version));
    }
    postcard::take_from_bytes(payload).map_err(|error| ProtocolError::Codec(error.to_string()))
}
