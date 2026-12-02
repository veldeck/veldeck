use thiserror::Error;

#[derive(Debug, Error)]
pub enum WireError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Noise protocol error: {0}")]
    Noise(#[from] snow::Error),

    #[error("Protobuf decode error: {0}")]
    ProtoDecode(#[from] prost::DecodeError),

    #[error("Protobuf encode error: {0}")]
    ProtoEncode(#[from] prost::EncodeError),

    #[error("Yamux connection error: {0}")]
    Yamux(#[from] yamux::ConnectionError),

    #[error("Unsupported protocol version {0}")]
    UnsupportedProtocolVersion(u32),

    #[error("Invalid Ed25519 key or signature: {0}")]
    InvalidIdentity(String),

    #[error("Peer identity rejected: {0}")]
    UnauthorizedPeer(String),

    #[error("Frame size {size} exceeds limit {limit}")]
    FrameTooLarge { size: usize, limit: usize },

    #[error("Handshake missing remote Noise static key")]
    MissingRemoteStaticKey,

    #[error("Mux session closed")]
    SessionClosed,
}
