use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};
pub use simulation::WorldGeometry;

// Postcard encodes these enums and structs positionally. Reordering or changing
// fields is a wire-contract change and requires a new version. So is changing
// the world `game` generates from a match seed, because clients predict and
// render that world from the seed in Welcome. Predicted boat geometry must also
// agree between clients and servers.
pub const PROTOCOL_VERSION: u8 = 30;
const LEAVE_BOAT_SUPPORTED: u8 = 1;

/// Precedes, in the address a page connects to, its secret key in hexadecimal.
/// The key returns the boat that an ended connection left adrift. The server
/// sends it to nobody, so only the browser that chose it can ask for that boat.
pub const BOAT_KEY_QUERY: &str = "?boat_key=";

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
