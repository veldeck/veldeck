use std::future::poll_fn;
use std::task::Poll;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio_util::compat::TokioAsyncReadCompatExt;
use veldeck_proto::v1::{StreamHeader, StreamKind};
use yamux::{Config, Connection, Mode, Stream};

use crate::codec::{read_proto_frame, write_proto_frame};
use crate::error::WireError;

/// Defensive maximum concurrent Yamux streams per connection to bound memory
/// and defend against allocation-exhaustion floods.
pub const DEFAULT_MAX_STREAMS: usize = 128;

/// Bounded internal channel depths to guarantee backpressure propagation.
const OPEN_QUEUE_CAPACITY: usize = 32;
const INBOUND_QUEUE_CAPACITY: usize = 32;

pub fn default_yamux_config() -> Config {
    let mut cfg = Config::default();
    cfg.set_max_num_streams(DEFAULT_MAX_STREAMS);
    cfg
}

/// Cloneable handle used to open new typed outbound streams on an active Yamux session.
#[derive(Clone)]
pub struct MuxHandle {
    open_tx: mpsc::Sender<oneshot::Sender<Result<Stream, WireError>>>,
}

impl MuxHandle {
    /// Open a new outbound Yamux stream and immediately write its typed `StreamHeader`.
    pub async fn open_stream(
        &self,
        kind: StreamKind,
        request_id: impl Into<String>,
    ) -> Result<Stream, WireError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.open_tx
            .send(reply_tx)
            .await
            .map_err(|_| WireError::SessionClosed)?;
        let mut stream = reply_rx.await.map_err(|_| WireError::SessionClosed)??;

        let header = StreamHeader {
            kind: kind as i32,
            request_id: request_id.into(),
        };
        write_proto_frame(&mut stream, &header).await?;
        Ok(stream)
    }
}

/// Receiver for inbound logical streams accepted from the remote peer.
pub struct MuxIncoming {
    inbound_rx: mpsc::Receiver<Result<Stream, WireError>>,
}

impl MuxIncoming {
    /// Accept the next inbound stream and decode its initial `StreamHeader`.
    pub async fn accept(&mut self) -> Option<Result<(StreamHeader, Stream), WireError>> {
        let stream_res = self.inbound_rx.recv().await?;
        match stream_res {
            Err(e) => Some(Err(e)),
            Ok(mut stream) => match read_proto_frame::<_, StreamHeader>(&mut stream).await {
                Ok(header) => Some(Ok((header, stream))),
                Err(e) => Some(Err(e)),
            },
        }
    }
}

/// Spawn a single background task driving a defensive `yamux::Connection` over
/// any Tokio `AsyncRead + AsyncWrite` (typically `NoiseStream<WsByteStream>`).
pub fn spawn_mux<T>(io: T, mode: Mode) -> (MuxHandle, MuxIncoming, tokio::task::JoinHandle<()>)
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut conn = Connection::new(io.compat(), default_yamux_config(), mode);
    let (open_tx, mut open_rx) =
        mpsc::channel::<oneshot::Sender<Result<Stream, WireError>>>(OPEN_QUEUE_CAPACITY);
    let (inbound_tx, inbound_rx) =
        mpsc::channel::<Result<Stream, WireError>>(INBOUND_QUEUE_CAPACITY);

    let driver = tokio::spawn(async move {
        let mut pending_open: Option<oneshot::Sender<Result<Stream, WireError>>> = None;

        loop {
            enum DriverEvent {
                Inbound(Result<Stream, WireError>),
                Opened(Result<Stream, WireError>),
                Closed,
            }

            let event = poll_fn(|cx| {
                // Pull the next outbound request if we aren't already waiting on one.
                if pending_open.is_none()
                    && let Poll::Ready(Some(req)) = open_rx.poll_recv(cx)
                {
                    pending_open = Some(req);
                }

                // Attempt to fulfill a pending outbound stream request first.
                if pending_open.is_some() {
                    match conn.poll_new_outbound(cx) {
                        Poll::Ready(Ok(stream)) => {
                            return Poll::Ready(DriverEvent::Opened(Ok(stream)));
                        }
                        Poll::Ready(Err(e)) => {
                            return Poll::Ready(DriverEvent::Opened(Err(WireError::Yamux(e))));
                        }
                        Poll::Pending => {}
                    }
                }

                // Always poll inbound so Yamux drives window updates, ACKs, and incoming streams.
                match conn.poll_next_inbound(cx) {
                    Poll::Ready(Some(Ok(stream))) => Poll::Ready(DriverEvent::Inbound(Ok(stream))),
                    Poll::Ready(Some(Err(e))) => {
                        Poll::Ready(DriverEvent::Inbound(Err(WireError::Yamux(e))))
                    }
                    Poll::Ready(None) => Poll::Ready(DriverEvent::Closed),
                    Poll::Pending => Poll::Pending,
                }
            })
            .await;

            match event {
                DriverEvent::Opened(res) => {
                    let is_err = res.is_err();
                    if let Some(reply) = pending_open.take() {
                        let _ = reply.send(res);
                    }
                    if is_err {
                        break;
                    }
                }
                DriverEvent::Inbound(res) => {
                    let is_err = res.is_err();
                    if inbound_tx.send(res).await.is_err() || is_err {
                        break;
                    }
                }
                DriverEvent::Closed => {
                    if let Some(reply) = pending_open.take() {
                        let _ = reply.send(Err(WireError::SessionClosed));
                    }
                    break;
                }
            }
        }
    });

    (MuxHandle { open_tx }, MuxIncoming { inbound_rx }, driver)
}
