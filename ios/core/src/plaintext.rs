//! Noise plaintexts and chunking (web/protocol/src/chunk.ts). Layout: MSG `0x01|payload`;
//! CHUNK `0x02|msgId u32 BE|index u16 BE|flags u8 (bit0 = last)|data`; REKEY `0x03`.
//! Checked against `plaintext` of web/protocol/vectors.json.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const MAX_NOISE_PLAINTEXT: usize = 65_519;
pub const CHUNK_HEADER_SIZE: usize = 8;
pub const MAX_MSG_PAYLOAD: usize = MAX_NOISE_PLAINTEXT - 1;
pub const MAX_CHUNK_DATA: usize = MAX_NOISE_PLAINTEXT - CHUNK_HEADER_SIZE;
/// `MAX_REQUEST_BYTES` / `MAX_RESPONSE_BYTES` of limits.ts (8 MiB).
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_REASSEMBLY_IN_FLIGHT: usize = 4;
pub const REASSEMBLY_TIMEOUT: Duration = Duration::from_secs(60);

const KIND_MSG: u8 = 0x01;
const KIND_CHUNK: u8 = 0x02;
const KIND_REKEY: u8 = 0x03;
const FLAG_LAST: u8 = 0x01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plaintext {
    Msg(Vec<u8>),
    Chunk {
        msg_id: u32,
        index: u16,
        last: bool,
        data: Vec<u8>,
    },
    Rekey,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlaintextError {
    #[error("empty")]
    Empty,
    #[error("unknown_kind")]
    UnknownKind,
    #[error("too_short")]
    TooShort,
    #[error("too_long")]
    TooLong,
    #[error("rekey_not_empty")]
    RekeyNotEmpty,
}

impl PlaintextError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::UnknownKind => "unknown_kind",
            Self::TooShort => "too_short",
            Self::TooLong => "too_long",
            Self::RekeyNotEmpty => "rekey_not_empty",
        }
    }
}

pub fn encode_plaintext(plaintext: &Plaintext) -> Result<Vec<u8>, PlaintextError> {
    match plaintext {
        Plaintext::Msg(payload) => {
            if payload.len() > MAX_MSG_PAYLOAD {
                return Err(PlaintextError::TooLong);
            }
            let mut out = Vec::with_capacity(1 + payload.len());
            out.push(KIND_MSG);
            out.extend_from_slice(payload);
            Ok(out)
        }
        Plaintext::Chunk {
            msg_id,
            index,
            last,
            data,
        } => {
            if data.len() > MAX_CHUNK_DATA {
                return Err(PlaintextError::TooLong);
            }
            let mut out = Vec::with_capacity(CHUNK_HEADER_SIZE + data.len());
            out.push(KIND_CHUNK);
            out.extend_from_slice(&msg_id.to_be_bytes());
            out.extend_from_slice(&index.to_be_bytes());
            out.push(if *last { FLAG_LAST } else { 0 });
            out.extend_from_slice(data);
            Ok(out)
        }
        Plaintext::Rekey => Ok(vec![KIND_REKEY]),
    }
}

pub fn decode_plaintext(bytes: &[u8]) -> Result<Plaintext, PlaintextError> {
    let Some(&kind) = bytes.first() else {
        return Err(PlaintextError::Empty);
    };
    if bytes.len() > MAX_NOISE_PLAINTEXT {
        return Err(PlaintextError::TooLong);
    }
    match kind {
        KIND_MSG => Ok(Plaintext::Msg(bytes[1..].to_vec())),
        KIND_CHUNK => {
            if bytes.len() < CHUNK_HEADER_SIZE {
                return Err(PlaintextError::TooShort);
            }
            Ok(Plaintext::Chunk {
                msg_id: u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]),
                index: u16::from_be_bytes([bytes[5], bytes[6]]),
                // Other flag bits are ignored (forward compatibility).
                last: bytes[7] & FLAG_LAST != 0,
                data: bytes[CHUNK_HEADER_SIZE..].to_vec(),
            })
        }
        KIND_REKEY if bytes.len() == 1 => Ok(Plaintext::Rekey),
        KIND_REKEY => Err(PlaintextError::RekeyNotEmpty),
        _ => Err(PlaintextError::UnknownKind),
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("message of {0} bytes exceeds the limit")]
pub struct TooLarge(pub usize);

/// One MSG when it fits, else CHUNKs from index 0 with `last` on the final one.
pub fn split_message(
    bytes: &[u8],
    msg_id: u32,
    max_bytes: usize,
) -> Result<Vec<Vec<u8>>, TooLarge> {
    if bytes.len() > max_bytes {
        return Err(TooLarge(bytes.len()));
    }
    let encode = |p: Plaintext| encode_plaintext(&p).expect("sizes checked above");
    if bytes.len() <= MAX_MSG_PAYLOAD {
        return Ok(vec![encode(Plaintext::Msg(bytes.to_vec()))]);
    }
    let chunks: Vec<&[u8]> = bytes.chunks(MAX_CHUNK_DATA).collect();
    if chunks.len() > usize::from(u16::MAX) + 1 {
        return Err(TooLarge(bytes.len()));
    }
    let count = chunks.len();
    Ok(chunks
        .into_iter()
        .enumerate()
        .map(|(index, data)| {
            encode(Plaintext::Chunk {
                msg_id,
                index: index as u16,
                last: index + 1 == count,
                data: data.to_vec(),
            })
        })
        .collect())
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReassemblyError {
    #[error("too_large")]
    TooLarge,
    #[error("too_many_in_flight")]
    TooManyInFlight,
    #[error("timeout")]
    Timeout,
    #[error("out_of_order")]
    OutOfOrder,
    #[error("plaintext: {0}")]
    Plaintext(#[from] PlaintextError),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pushed {
    Message(Vec<u8>),
    Partial,
    Rekey,
}

struct Pending {
    started: Instant,
    next_index: u32,
    data: Vec<u8>,
}

/// Collects CHUNKs by msgId: in order from 0, at most 4 in flight, 8 MiB each, 60 s to complete.
/// Any error ends the session (architecture.md 5.2, 5.4).
pub struct Reassembler {
    max_bytes: usize,
    timeout: Duration,
    pending: HashMap<u32, Pending>,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new(MAX_MESSAGE_BYTES, REASSEMBLY_TIMEOUT)
    }
}

impl Reassembler {
    pub fn new(max_bytes: usize, timeout: Duration) -> Self {
        Self {
            max_bytes,
            timeout,
            pending: HashMap::new(),
        }
    }

    pub fn in_flight(&self) -> usize {
        self.pending.len()
    }

    pub fn check_timeouts(&self, now: Instant) -> Result<(), ReassemblyError> {
        if self
            .pending
            .values()
            .any(|p| now.duration_since(p.started) > self.timeout)
        {
            return Err(ReassemblyError::Timeout);
        }
        Ok(())
    }

    pub fn push(&mut self, bytes: &[u8], now: Instant) -> Result<Pushed, ReassemblyError> {
        self.check_timeouts(now)?;
        match decode_plaintext(bytes)? {
            Plaintext::Rekey => Ok(Pushed::Rekey),
            Plaintext::Msg(payload) => Ok(Pushed::Message(payload)),
            Plaintext::Chunk {
                msg_id,
                index,
                last,
                data,
            } => {
                if !self.pending.contains_key(&msg_id) {
                    if index != 0 {
                        return Err(ReassemblyError::OutOfOrder);
                    }
                    if self.pending.len() >= MAX_REASSEMBLY_IN_FLIGHT {
                        return Err(ReassemblyError::TooManyInFlight);
                    }
                    self.pending.insert(
                        msg_id,
                        Pending {
                            started: now,
                            next_index: 0,
                            data: Vec::new(),
                        },
                    );
                }
                let pending = self.pending.get_mut(&msg_id).expect("inserted above");
                if u32::from(index) != pending.next_index {
                    return Err(ReassemblyError::OutOfOrder);
                }
                if pending.data.len() + data.len() > self.max_bytes {
                    return Err(ReassemblyError::TooLarge);
                }
                pending.data.extend_from_slice(&data);
                pending.next_index += 1;
                if !last {
                    return Ok(Pushed::Partial);
                }
                Ok(Pushed::Message(
                    self.pending.remove(&msg_id).expect("present").data,
                ))
            }
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }
}
