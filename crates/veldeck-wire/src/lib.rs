pub mod codec;
pub mod error;
pub mod identity;
pub mod mux;
pub mod noise;
#[cfg(feature = "ws-tungstenite")]
pub mod ws;

pub use error::WireError;
pub use identity::{IdentityKeypair, IdentityPublicKey};
pub use mux::{MuxHandle, MuxIncoming, spawn_mux};
pub use noise::{
    LocalHandshakeConfig, NOISE_PATTERN, NoiseStream, VerifiedPeer, handshake_initiator,
    handshake_responder,
};
pub use veldeck_proto as proto;
pub use yamux::{Mode as MuxMode, Stream as MuxStream};
