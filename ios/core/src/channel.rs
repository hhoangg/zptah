//! Encrypted message channel after the handshake (web/app/src/link/secure-channel.ts): split into MSG or
//! CHUNKs, encrypt each, insert a REKEY (sent under the old key) every 2^16 messages or hour.

use crate::noise::{NoiseError, Transport};
use crate::plaintext::{
    encode_plaintext, split_message, Plaintext, Pushed, Reassembler, ReassemblyError, TooLarge,
    MAX_MESSAGE_BYTES,
};
use std::time::{Duration, Instant};
use thiserror::Error;

pub const REKEY_AFTER_MESSAGES: u64 = 1 << 16;
pub const REKEY_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Error)]
pub enum ChannelError {
    #[error("noise: {0}")]
    Noise(#[from] NoiseError),
    #[error("reassembly: {0}")]
    Reassembly(#[from] ReassemblyError),
    #[error("{0}")]
    TooLarge(#[from] TooLarge),
}

pub struct SecureChannel {
    transport: Transport,
    reassembler: Reassembler,
    rekey_after_messages: u64,
    rekey_after: Duration,
    sent_since_rekey: u64,
    rekeyed_at: Instant,
    next_msg_id: u32,
    pub rekeys_sent: u32,
    pub rekeys_received: u32,
}

impl SecureChannel {
    pub fn new(transport: Transport, now: Instant) -> Self {
        Self::with_schedule(transport, now, REKEY_AFTER_MESSAGES, REKEY_AFTER)
    }

    pub fn with_schedule(
        transport: Transport,
        now: Instant,
        rekey_after_messages: u64,
        rekey_after: Duration,
    ) -> Self {
        Self {
            transport,
            reassembler: Reassembler::default(),
            rekey_after_messages,
            rekey_after,
            sent_since_rekey: 0,
            rekeyed_at: now,
            next_msg_id: 0,
            rekeys_sent: 0,
            rekeys_received: 0,
        }
    }

    /// The TRANSPORT bodies for one serialized message, in order.
    pub fn seal(&mut self, message: &[u8], now: Instant) -> Result<Vec<Vec<u8>>, ChannelError> {
        let msg_id = self.next_msg_id;
        self.next_msg_id = self.next_msg_id.wrapping_add(1);
        let mut bodies = Vec::new();
        for plaintext in split_message(message, msg_id, MAX_MESSAGE_BYTES)? {
            if self.sent_since_rekey >= self.rekey_after_messages
                || now.duration_since(self.rekeyed_at) >= self.rekey_after
            {
                let rekey = encode_plaintext(&Plaintext::Rekey).expect("REKEY encodes");
                bodies.push(self.seal_one(&rekey)?);
                self.transport.rekey_outgoing();
                self.sent_since_rekey = 0;
                self.rekeyed_at = now;
                self.rekeys_sent += 1;
            }
            bodies.push(self.seal_one(&plaintext)?);
        }
        Ok(bodies)
    }

    fn seal_one(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let body = self.transport.encrypt(plaintext)?;
        self.sent_since_rekey += 1;
        Ok(body)
    }

    /// Decrypts one TRANSPORT body. `Some(bytes)` is a complete message.
    pub fn open(&mut self, body: &[u8], now: Instant) -> Result<Option<Vec<u8>>, ChannelError> {
        let plaintext = self.transport.decrypt(body)?;
        match self.reassembler.push(&plaintext, now)? {
            Pushed::Message(bytes) => Ok(Some(bytes)),
            Pushed::Partial => Ok(None),
            Pushed::Rekey => {
                self.transport.rekey_incoming();
                self.rekeys_received += 1;
                Ok(None)
            }
        }
    }

    pub fn check_timeouts(&self, now: Instant) -> Result<(), ReassemblyError> {
        self.reassembler.check_timeouts(now)
    }
}
