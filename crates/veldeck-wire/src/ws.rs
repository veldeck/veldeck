use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

/// Default WebSocket Ping interval: 25 seconds stays safely below Nginx (60s)
/// and Cloudflare (100s) idle timeouts.
pub const DEFAULT_WS_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);

/// Disconnect if no peer activity (Binary/Pong/Ping) is observed within 2 intervals.
pub const DEFAULT_WS_IDLE_TIMEOUT: Duration = Duration::from_secs(55);

const DUPLEX_BUF_SIZE: usize = 64 * 1024;
const READ_CHUNK_SIZE: usize = 16 * 1024;

/// Bridge a `tokio-tungstenite` WebSocket stream into a bounded Tokio `DuplexStream`
/// with automatic Ping/Pong keepalive and idle-timeout enforcement.
pub fn bridge_tungstenite_ws<S>(
    ws: WebSocketStream<S>,
    keepalive_interval: Duration,
    idle_timeout: Duration,
) -> (DuplexStream, tokio::task::JoinHandle<()>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (client_end, mut bridge_end) = tokio::io::duplex(DUPLEX_BUF_SIZE);

    let handle = tokio::spawn(async move {
        let (mut ws_sink, mut ws_stream) = ws.split();
        let mut read_buf = vec![0u8; READ_CHUNK_SIZE];
        let mut ping_tick = tokio::time::interval(keepalive_interval);
        ping_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Consume the immediate first tick so the first ping fires after `keepalive_interval`.
        ping_tick.tick().await;

        let mut last_activity = Instant::now();

        loop {
            tokio::select! {
                biased;

                // Inbound WebSocket frame -> DuplexStream
                ws_msg = ws_stream.next() => {
                    match ws_msg {
                        Some(Ok(Message::Binary(data))) => {
                            last_activity = Instant::now();
                            if !data.is_empty() && bridge_end.write_all(&data).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            last_activity = Instant::now();
                            if ws_sink.send(Message::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Pong(_))) => {
                            last_activity = Instant::now();
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            break;
                        }
                        Some(Ok(Message::Text(_) | Message::Frame(_))) => {
                            last_activity = Instant::now();
                        }
                        Some(Err(_)) => {
                            break;
                        }
                    }
                }

                // Outbound bytes from Noise/Yamux -> WebSocket Binary frame
                read_res = bridge_end.read(&mut read_buf) => {
                    match read_res {
                        Ok(0) | Err(_) => {
                            let _ = ws_sink.send(Message::Close(None)).await;
                            break;
                        }
                        Ok(n) => {
                            let frame = Message::Binary(Bytes::copy_from_slice(&read_buf[..n]));
                            if ws_sink.send(frame).await.is_err() {
                                break;
                            }
                        }
                    }
                }

                // Single-layer WebSocket keepalive
                _ = ping_tick.tick() => {
                    if last_activity.elapsed() >= idle_timeout {
                        let _ = ws_sink.send(Message::Close(None)).await;
                        break;
                    }
                    if ws_sink.send(Message::Ping(Bytes::from_static(b"vd"))).await.is_err() {
                        break;
                    }
                }
            }
        }

        let _ = bridge_end.shutdown().await;
    });

    (client_end, handle)
}
