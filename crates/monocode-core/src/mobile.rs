//! Mobile access: a paired phone browses and drives the desktop workspace over
//! the QUIC link in `monocode-mobile-link`. The host here is app-agnostic; the
//! app answers [`host::Event`]s from its own state.
pub mod attachment;
pub mod audit;
pub mod catalog;
pub mod cloud_policy;
pub mod cloud_settings;
pub mod denylist;
pub mod file_transfer;
pub mod folders;
pub mod host;
pub(crate) mod identity_store;
pub mod mentioned_file;
pub mod notify;
pub mod peer_access;
pub mod peer_link;
pub mod peer_push;
pub mod peer_wire;
pub mod policy;
pub mod preview;
pub mod queue;
pub mod relay_log;
mod router;
mod selection;
pub mod terminal;
pub mod watch;
pub mod web_link;

pub use host::{
    Device, Event, Invite, MobileHost, Push, PushRegistration, Request, Status, WatchStart,
};
pub use monocode_mobile_link::Address;
pub use policy::{DeviceContext, DeviceKind, Permission};
pub use web_link::{AccessChange, WebState, WebStatus};
