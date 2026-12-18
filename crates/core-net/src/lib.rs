//! LinkForge transport: discovery, QUIC, channels and resumable transfers.
//!
//! * [`discovery`] — mDNS advertisement and browsing.
//! * [`endpoint`] — QUIC endpoint and TLS configuration.
//! * [`session`] — application handshake and the live [`Session`].
//! * [`control_channel`] — request/response and events on bi-stream 0.
//! * [`file_channel`] / [`video_channel`] / [`input_channel`] — data plane.
//! * [`pc_channel`] — PC screen stream to the phone.
//! * [`transfer_store`] — resumable transfer journals.
//! * [`reconnect`] — exponential backoff.
//!
//! Zero cloud: nothing in this crate dials an address that did not come from a
//! QR payload, a pinned peer entry or mDNS on the local link.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod control_channel;
pub mod discovery;
pub mod endpoint;
pub mod error;
pub mod file_channel;
pub mod input_channel;
pub mod pc_channel;
pub mod reconnect;
pub mod session;
mod stream_io;
pub mod transfer_store;
pub mod video_channel;

pub use control_channel::ControlChannel;
pub use error::NetError;
pub use reconnect::{connect_with_retry, Backoff};
pub use session::{HandshakeOptions, PeerProfile, Session};
