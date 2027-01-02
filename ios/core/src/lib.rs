//! Rust core of the zptah iOS app. It speaks the PWA's link to a desktop: Noise IK over the relay WebSocket of
//! the Cloudflare Worker (`/relay/device/:desktopId`), with the PWA's frames, chunking, rekey, envelopes and
//! transcript patches. Swift gets it through UniFFI (`ffi`).

pub mod channel;
pub mod client;
pub mod ffi;
pub mod frame;
pub mod methods;
pub mod noise;
pub mod plaintext;
pub mod session;
pub mod transcript;

uniffi::setup_scaffolding!();

#[cfg(test)]
mod tests;
