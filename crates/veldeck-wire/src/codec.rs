use futures::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use prost::Message;

use crate::error::WireError;

/// Hard upper bound for a single control/header Protobuf message (1 MiB).
pub const MAX_PROTO_FRAME_SIZE: usize = 1024 * 1024;

/// Write a 4-byte big-endian length-prefixed Protobuf frame to a `futures::io::AsyncWrite`.
pub async fn write_proto_frame<W, M>(writer: &mut W, msg: &M) -> Result<(), WireError>
where
    W: AsyncWrite + Unpin,
    M: Message,
{
    let encoded = msg.encode_to_vec();
    if encoded.len() > MAX_PROTO_FRAME_SIZE {
        return Err(WireError::FrameTooLarge {
            size: encoded.len(),
            limit: MAX_PROTO_FRAME_SIZE,
        });
    }
    let len_bytes = (encoded.len() as u32).to_be_bytes();
    writer.write_all(&len_bytes).await?;
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

/// Read a 4-byte big-endian length-prefixed Protobuf frame from a `futures::io::AsyncRead`.
pub async fn read_proto_frame<R, M>(reader: &mut R) -> Result<M, WireError>
where
    R: AsyncRead + Unpin,
    M: Message + Default,
{
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_PROTO_FRAME_SIZE {
        return Err(WireError::FrameTooLarge {
            size: len,
            limit: MAX_PROTO_FRAME_SIZE,
        });
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(M::decode(payload.as_slice())?)
}
