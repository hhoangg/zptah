//! Relay frames (web/protocol/src/frame.ts): `version(1) | type(1) | channel(u16 BE) | deviceId(16) | body`.
//! Checked against `frames` of web/protocol/vectors.json.

use thiserror::Error;

pub const FRAME_VERSION: u8 = 1;
pub const FRAME_HEADER_SIZE: usize = 20;
pub const MAX_FRAME_BODY: usize = 65_535;
pub const MAX_FRAME_SIZE: usize = FRAME_HEADER_SIZE + MAX_FRAME_BODY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameType {
    Hs1 = 0x01,
    Hs2 = 0x02,
    Transport = 0x03,
    Bye = 0x04,
    Ctrl = 0x10,
    Error = 0x11,
}

impl FrameType {
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0x01 => Self::Hs1,
            0x02 => Self::Hs2,
            0x03 => Self::Transport,
            0x04 => Self::Bye,
            0x10 => Self::Ctrl,
            0x11 => Self::Error,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hs1 => "HS1",
            Self::Hs2 => "HS2",
            Self::Transport => "TRANSPORT",
            Self::Bye => "BYE",
            Self::Ctrl => "CTRL",
            Self::Error => "ERROR",
        }
    }

    /// A device may send only these (`RELAY_RULES.deviceMaySend`); the relay drops anything else.
    pub fn device_may_send(self) -> bool {
        matches!(self, Self::Hs1 | Self::Transport | Self::Bye)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("unknown_version")]
    UnknownVersion,
    #[error("unknown_type")]
    UnknownType,
    #[error("too_short")]
    TooShort,
    #[error("too_long")]
    TooLong,
    #[error("bad_uuid")]
    BadUuid,
}

impl FrameError {
    /// The stable kind string of vectors.json.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::UnknownVersion => "unknown_version",
            Self::UnknownType => "unknown_type",
            Self::TooShort => "too_short",
            Self::TooLong => "too_long",
            Self::BadUuid => "bad_uuid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameType,
    pub channel: u16,
    pub device_id: [u8; 16],
    pub body: Vec<u8>,
}

/// Parses a UUID string (any case) into 16 bytes.
pub fn uuid_to_bytes(uuid: &str) -> Result<[u8; 16], FrameError> {
    let parsed = uuid::Uuid::try_parse(uuid).map_err(|_| FrameError::BadUuid)?;
    // Only the hyphenated 36-character form, like the TypeScript regex.
    if uuid.len() != 36 {
        return Err(FrameError::BadUuid);
    }
    Ok(*parsed.as_bytes())
}

/// Lowercase hyphenated UUID.
pub fn bytes_to_uuid(bytes: &[u8; 16]) -> String {
    uuid::Uuid::from_bytes(*bytes).hyphenated().to_string()
}

pub fn encode_frame(
    kind: FrameType,
    channel: u16,
    device_id: &[u8; 16],
    body: &[u8],
) -> Result<Vec<u8>, FrameError> {
    if body.len() > MAX_FRAME_BODY {
        return Err(FrameError::TooLong);
    }
    let mut out = Vec::with_capacity(FRAME_HEADER_SIZE + body.len());
    out.push(FRAME_VERSION);
    out.push(kind as u8);
    out.extend_from_slice(&channel.to_be_bytes());
    out.extend_from_slice(device_id);
    out.extend_from_slice(body);
    Ok(out)
}

/// Check order: length, version, type (vectors.json).
pub fn decode_frame(bytes: &[u8]) -> Result<Frame, FrameError> {
    if bytes.len() < FRAME_HEADER_SIZE {
        return Err(FrameError::TooShort);
    }
    if bytes.len() > MAX_FRAME_SIZE {
        return Err(FrameError::TooLong);
    }
    if bytes[0] != FRAME_VERSION {
        return Err(FrameError::UnknownVersion);
    }
    let kind = FrameType::from_code(bytes[1]).ok_or(FrameError::UnknownType)?;
    let mut device_id = [0u8; 16];
    device_id.copy_from_slice(&bytes[4..FRAME_HEADER_SIZE]);
    Ok(Frame {
        kind,
        channel: u16::from_be_bytes([bytes[2], bytes[3]]),
        device_id,
        body: bytes[FRAME_HEADER_SIZE..].to_vec(),
    })
}
