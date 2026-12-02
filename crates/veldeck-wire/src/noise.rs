use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use prost::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use veldeck_proto::PROTOCOL_VERSION_V1;
use veldeck_proto::v1::{CapabilityMode, HandshakeIdentity};

use crate::error::WireError;
use crate::identity::{IdentityKeypair, IdentityPublicKey};

/// Standard Noise XX pattern: mutual authentication with ephemeral X25519 DH
/// (forward secrecy), ChaCha20-Poly1305 AEAD, and BLAKE2s hashing.
pub const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

/// Maximum plaintext chunk encrypted into a single Noise transport frame (16 KiB).
/// Keeping frames <= 16 KiB bounds per-connection memory and keeps PTY latency low.
const MAX_PLAINTEXT_CHUNK: usize = 16 * 1024;
const AEAD_TAG_LEN: usize = 16;
const MAX_HANDSHAKE_FRAME: usize = 4096;
const MAX_TRANSPORT_FRAME: usize = MAX_PLAINTEXT_CHUNK + AEAD_TAG_LEN;

/// Local identity and metadata presented during the Noise XX handshake.
#[derive(Clone)]
pub struct LocalHandshakeConfig {
    pub identity: IdentityKeypair,
    pub capability_mode: CapabilityMode,
    pub software_version: String,
}

/// Cryptographically verified remote peer identity produced by handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPeer {
    pub public_key: IdentityPublicKey,
    pub protocol_version: u32,
    pub capability_mode: CapabilityMode,
    pub software_version: String,
}

/// Perform the client-side (Agent / initiator) Noise XX handshake with Ed25519 binding.
pub async fn handshake_initiator<T, F>(
    mut io: T,
    local: &LocalHandshakeConfig,
    verify_peer: F,
) -> Result<(NoiseStream<T>, VerifiedPeer), WireError>
where
    T: AsyncRead + AsyncWrite + Unpin,
    F: FnOnce(&VerifiedPeer) -> Result<(), WireError>,
{
    let builder = snow::Builder::new(NOISE_PATTERN.parse()?);
    let noise_kp = builder.generate_keypair()?;
    let mut handshake = builder
        .local_private_key(&noise_kp.private)
        .build_initiator()?;

    // Message 1: -> e (empty payload keeps initiator identity private before responder auth)
    let mut out = vec![0u8; MAX_HANDSHAKE_FRAME];
    let len = handshake.write_message(&[], &mut out)?;
    write_u16_frame(&mut io, &out[..len]).await?;

    // Message 2: <- e, ee, s, es (responder sends encrypted HandshakeIdentity)
    let msg2 = read_u16_frame(&mut io, MAX_HANDSHAKE_FRAME).await?;
    let mut payload_buf = vec![0u8; MAX_HANDSHAKE_FRAME];
    let payload_len = handshake.read_message(&msg2, &mut payload_buf)?;
    let remote_static = handshake
        .get_remote_static()
        .ok_or(WireError::MissingRemoteStaticKey)?;
    let peer = verify_identity_payload(&payload_buf[..payload_len], remote_static)?;
    verify_peer(&peer)?;

    // Message 3: -> s, se (initiator sends encrypted HandshakeIdentity)
    let local_payload = encode_identity_payload(local, &noise_kp.public);
    let len = handshake.write_message(&local_payload, &mut out)?;
    write_u16_frame(&mut io, &out[..len]).await?;

    let transport = handshake.into_transport_mode()?;
    Ok((NoiseStream::new(io, transport), peer))
}

/// Perform the server-side (Control Plane / responder) Noise XX handshake with Ed25519 binding.
pub async fn handshake_responder<T, F>(
    mut io: T,
    local: &LocalHandshakeConfig,
    verify_peer: F,
) -> Result<(NoiseStream<T>, VerifiedPeer), WireError>
where
    T: AsyncRead + AsyncWrite + Unpin,
    F: FnOnce(&VerifiedPeer) -> Result<(), WireError>,
{
    let builder = snow::Builder::new(NOISE_PATTERN.parse()?);
    let noise_kp = builder.generate_keypair()?;
    let mut handshake = builder
        .local_private_key(&noise_kp.private)
        .build_responder()?;

    // Message 1: <- e
    let msg1 = read_u16_frame(&mut io, MAX_HANDSHAKE_FRAME).await?;
    let mut payload_buf = vec![0u8; MAX_HANDSHAKE_FRAME];
    let _ = handshake.read_message(&msg1, &mut payload_buf)?;

    // Message 2: -> e, ee, s, es (server sends encrypted HandshakeIdentity)
    let local_payload = encode_identity_payload(local, &noise_kp.public);
    let mut out = vec![0u8; MAX_HANDSHAKE_FRAME];
    let len = handshake.write_message(&local_payload, &mut out)?;
    write_u16_frame(&mut io, &out[..len]).await?;

    // Message 3: <- s, se (agent sends encrypted HandshakeIdentity)
    let msg3 = read_u16_frame(&mut io, MAX_HANDSHAKE_FRAME).await?;
    let payload_len = handshake.read_message(&msg3, &mut payload_buf)?;
    let remote_static = handshake
        .get_remote_static()
        .ok_or(WireError::MissingRemoteStaticKey)?;
    let peer = verify_identity_payload(&payload_buf[..payload_len], remote_static)?;
    verify_peer(&peer)?;

    let transport = handshake.into_transport_mode()?;
    Ok((NoiseStream::new(io, transport), peer))
}

fn encode_identity_payload(local: &LocalHandshakeConfig, noise_x25519_pk: &[u8]) -> Vec<u8> {
    let sig = local.identity.sign_noise_binding(noise_x25519_pk);
    let identity = HandshakeIdentity {
        protocol_version: PROTOCOL_VERSION_V1,
        ed25519_public_key: local.identity.public_key().as_bytes().to_vec(),
        noise_key_signature: sig.to_vec(),
        capability_mode: local.capability_mode as i32,
        software_version: local.software_version.clone(),
    };
    identity.encode_to_vec()
}

fn verify_identity_payload(
    payload: &[u8],
    remote_noise_static: &[u8],
) -> Result<VerifiedPeer, WireError> {
    let msg = HandshakeIdentity::decode(payload)?;
    if msg.protocol_version != PROTOCOL_VERSION_V1 {
        return Err(WireError::UnsupportedProtocolVersion(msg.protocol_version));
    }
    let public_key = IdentityPublicKey::from_bytes(&msg.ed25519_public_key)?;
    public_key.verify_noise_binding(remote_noise_static, &msg.noise_key_signature)?;

    let capability_mode =
        CapabilityMode::try_from(msg.capability_mode).unwrap_or(CapabilityMode::Unspecified);

    Ok(VerifiedPeer {
        public_key,
        protocol_version: msg.protocol_version,
        capability_mode,
        software_version: msg.software_version,
    })
}

async fn write_u16_frame<W: AsyncWrite + Unpin>(
    io: &mut W,
    payload: &[u8],
) -> Result<(), WireError> {
    let len = u16::try_from(payload.len()).map_err(|_| WireError::FrameTooLarge {
        size: payload.len(),
        limit: u16::MAX as usize,
    })?;
    io.write_all(&len.to_be_bytes()).await?;
    io.write_all(payload).await?;
    io.flush().await?;
    Ok(())
}

async fn read_u16_frame<R: AsyncRead + Unpin>(
    io: &mut R,
    limit: usize,
) -> Result<Vec<u8>, WireError> {
    let mut len_buf = [0u8; 2];
    io.read_exact(&mut len_buf).await?;
    let len = u16::from_be_bytes(len_buf) as usize;
    if len > limit {
        return Err(WireError::FrameTooLarge { size: len, limit });
    }
    let mut buf = vec![0u8; len];
    io.read_exact(&mut buf).await?;
    Ok(buf)
}

enum ReadState {
    Header { buf: [u8; 2], pos: usize },
    Body { len: usize, pos: usize },
}

/// Encrypted `AsyncRead + AsyncWrite` byte stream backed by a Noise transport session.
pub struct NoiseStream<T> {
    inner: T,
    transport: snow::TransportState,
    read_state: ReadState,
    read_cipher_buf: Vec<u8>,
    read_plain_buf: Vec<u8>,
    read_plain_pos: usize,
    write_cipher_buf: Vec<u8>,
    write_cipher_pos: usize,
    pending_plaintext_len: usize,
}

impl<T> NoiseStream<T> {
    fn new(inner: T, transport: snow::TransportState) -> Self {
        Self {
            inner,
            transport,
            read_state: ReadState::Header {
                buf: [0u8; 2],
                pos: 0,
            },
            read_cipher_buf: vec![0u8; MAX_TRANSPORT_FRAME],
            read_plain_buf: Vec::new(),
            read_plain_pos: 0,
            write_cipher_buf: Vec::new(),
            write_cipher_pos: 0,
            pending_plaintext_len: 0,
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for NoiseStream<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;

        loop {
            if this.read_plain_pos < this.read_plain_buf.len() {
                let remaining = &this.read_plain_buf[this.read_plain_pos..];
                let to_copy = remaining.len().min(buf.remaining());
                buf.put_slice(&remaining[..to_copy]);
                this.read_plain_pos += to_copy;
                if this.read_plain_pos == this.read_plain_buf.len() {
                    this.read_plain_buf.clear();
                    this.read_plain_pos = 0;
                }
                return Poll::Ready(Ok(()));
            }

            match &mut this.read_state {
                ReadState::Header { buf: hdr, pos } => {
                    while *pos < 2 {
                        let mut rb = ReadBuf::new(&mut hdr[*pos..]);
                        match Pin::new(&mut this.inner).poll_read(cx, &mut rb) {
                            Poll::Pending => return Poll::Pending,
                            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                            Poll::Ready(Ok(())) => {
                                let n = rb.filled().len();
                                if n == 0 {
                                    if *pos == 0 {
                                        return Poll::Ready(Ok(())); // clean EOF
                                    }
                                    return Poll::Ready(Err(io::Error::new(
                                        io::ErrorKind::UnexpectedEof,
                                        "truncated Noise frame header",
                                    )));
                                }
                                *pos += n;
                            }
                        }
                    }
                    let frame_len = u16::from_be_bytes(*hdr) as usize;
                    if frame_len == 0 || frame_len > MAX_TRANSPORT_FRAME {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("invalid Noise transport frame size: {frame_len}"),
                        )));
                    }
                    this.read_state = ReadState::Body {
                        len: frame_len,
                        pos: 0,
                    };
                }
                ReadState::Body { len, pos } => {
                    let target_len = *len;
                    while *pos < target_len {
                        let mut rb = ReadBuf::new(&mut this.read_cipher_buf[*pos..target_len]);
                        match Pin::new(&mut this.inner).poll_read(cx, &mut rb) {
                            Poll::Pending => return Poll::Pending,
                            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                            Poll::Ready(Ok(())) => {
                                let n = rb.filled().len();
                                if n == 0 {
                                    return Poll::Ready(Err(io::Error::new(
                                        io::ErrorKind::UnexpectedEof,
                                        "truncated Noise frame body",
                                    )));
                                }
                                *pos += n;
                            }
                        }
                    }
                    this.read_plain_buf.resize(target_len, 0);
                    let plain_len = this
                        .transport
                        .read_message(
                            &this.read_cipher_buf[..target_len],
                            &mut this.read_plain_buf,
                        )
                        .map_err(|e| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!("Noise decrypt failed: {e}"),
                            )
                        })?;
                    this.read_plain_buf.truncate(plain_len);
                    this.read_plain_pos = 0;
                    this.read_state = ReadState::Header {
                        buf: [0u8; 2],
                        pos: 0,
                    };
                }
            }
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for NoiseStream<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;

        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }

        // First drain any already-encrypted frame from an earlier Pending write.
        if !this.write_cipher_buf.is_empty() {
            while this.write_cipher_pos < this.write_cipher_buf.len() {
                match Pin::new(&mut this.inner)
                    .poll_write(cx, &this.write_cipher_buf[this.write_cipher_pos..])
                {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                    Poll::Ready(Ok(0)) => {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::WriteZero,
                            "underlying transport closed during Noise write",
                        )));
                    }
                    Poll::Ready(Ok(n)) => this.write_cipher_pos += n,
                }
            }
            let written_plain = this.pending_plaintext_len;
            this.write_cipher_buf.clear();
            this.write_cipher_pos = 0;
            this.pending_plaintext_len = 0;
            return Poll::Ready(Ok(written_plain));
        }

        let chunk_len = buf.len().min(MAX_PLAINTEXT_CHUNK);
        let max_cipher = chunk_len + AEAD_TAG_LEN;
        this.write_cipher_buf.resize(2 + max_cipher, 0);
        let cipher_len = this
            .transport
            .write_message(&buf[..chunk_len], &mut this.write_cipher_buf[2..])
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Noise encrypt failed: {e}"),
                )
            })?;
        this.write_cipher_buf.truncate(2 + cipher_len);
        let hdr = (cipher_len as u16).to_be_bytes();
        this.write_cipher_buf[0] = hdr[0];
        this.write_cipher_buf[1] = hdr[1];
        this.write_cipher_pos = 0;
        this.pending_plaintext_len = chunk_len;

        while this.write_cipher_pos < this.write_cipher_buf.len() {
            match Pin::new(&mut this.inner)
                .poll_write(cx, &this.write_cipher_buf[this.write_cipher_pos..])
            {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "underlying transport closed during Noise write",
                    )));
                }
                Poll::Ready(Ok(n)) => this.write_cipher_pos += n,
            }
        }

        this.write_cipher_buf.clear();
        this.write_cipher_pos = 0;
        this.pending_plaintext_len = 0;
        Poll::Ready(Ok(chunk_len))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        while this.write_cipher_pos < this.write_cipher_buf.len() {
            match Pin::new(&mut this.inner)
                .poll_write(cx, &this.write_cipher_buf[this.write_cipher_pos..])
            {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "underlying transport closed during Noise flush",
                    )));
                }
                Poll::Ready(Ok(n)) => this.write_cipher_pos += n,
            }
        }
        if !this.write_cipher_buf.is_empty() {
            this.write_cipher_buf.clear();
            this.write_cipher_pos = 0;
            this.pending_plaintext_len = 0;
        }
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.as_mut().poll_flush(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {}
        }
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
