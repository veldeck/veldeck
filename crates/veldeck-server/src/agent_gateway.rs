use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::time::Instant;
use veldeck_proto::v1::{
    CapabilityMode, ControlMessage, EnrollResponse, StreamKind, control_message,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};
use veldeck_wire::{LocalHandshakeConfig, MuxMode, handshake_responder, spawn_mux};

use crate::state::AppState;

const WS_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);
const WS_IDLE_TIMEOUT: Duration = Duration::from_secs(55);
const ENROLL_TIMEOUT: Duration = Duration::from_secs(15);
const DUPLEX_BUF: usize = 64 * 1024;
const READ_CHUNK: usize = 16 * 1024;

pub async fn agent_ws_upgrade(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_agent_socket(socket, state))
}

async fn handle_agent_socket(socket: WebSocket, state: AppState) {
    let (duplex, ws_driver) = bridge_axum_ws(socket);

    let local_cfg = LocalHandshakeConfig {
        identity: state.server_identity.clone(),
        capability_mode: CapabilityMode::Unspecified,
        software_version: env!("CARGO_PKG_VERSION").to_string(),
    };

    let (noise_stream, peer) = match handshake_responder(duplex, &local_cfg, |_| Ok(())).await {
        Ok(res) => res,
        Err(e) => {
            tracing::warn!(error = %e, "agent Noise XX handshake failed");
            ws_driver.abort();
            return;
        }
    };

    let agent_pk = peer.public_key.to_hex();
    let (mux_handle, mut incoming, mux_driver) = spawn_mux(noise_stream, MuxMode::Server);

    let node = match state.nodes.db.find_node_by_agent_pk(&agent_pk).await {
        Ok(Some(existing)) => {
            if let Err(e) = state
                .nodes
                .db
                .mark_agent_online(&existing.id, peer.capability_mode, &peer.software_version)
                .await
            {
                tracing::error!(error = %e, node_id = %existing.id, "failed updating agent online state");
                ws_driver.abort();
                mux_driver.abort();
                return;
            }
            existing
        }
        Ok(None) => {
            // Unregistered agent must enroll within ENROLL_TIMEOUT using a valid single-use token.
            let enroll_res = tokio::time::timeout(ENROLL_TIMEOUT, async {
                let (header, mut ctrl) = incoming
                    .accept()
                    .await
                    .ok_or(veldeck_wire::WireError::SessionClosed)??;
                if header.kind != StreamKind::Control as i32 {
                    return Err(veldeck_wire::WireError::UnauthorizedPeer(
                        "first stream for unregistered agent must be Control".into(),
                    ));
                }
                let msg: ControlMessage = read_proto_frame(&mut ctrl).await?;
                Ok((msg, ctrl))
            })
            .await;

            let (msg, mut ctrl) = match enroll_res {
                Ok(Ok(pair)) => pair,
                _ => {
                    tracing::warn!(agent_pk = %agent_pk, "unregistered agent failed enrollment handshake");
                    ws_driver.abort();
                    mux_driver.abort();
                    return;
                }
            };

            let Some(control_message::Payload::EnrollRequest(req)) = msg.payload else {
                let _ = write_proto_frame(
                    &mut ctrl,
                    &ControlMessage {
                        seq: msg.seq,
                        payload: Some(control_message::Payload::EnrollResponse(EnrollResponse {
                            accepted: false,
                            node_id: String::new(),
                            error_message: "expected EnrollRequest".into(),
                        })),
                    },
                )
                .await;
                ws_driver.abort();
                mux_driver.abort();
                return;
            };

            let host_info = req.host_info.unwrap_or_default();
            let hostname = if host_info.hostname.trim().is_empty() {
                format!("agent-{}", &agent_pk[..8])
            } else {
                host_info.hostname
            };
            let os_info = format!("{} ({})", host_info.os_name, host_info.arch);

            match state
                .nodes
                .db
                .consume_enrollment_and_register_agent(
                    &req.enrollment_token,
                    &agent_pk,
                    peer.capability_mode,
                    &hostname,
                    &os_info,
                    &peer.software_version,
                )
                .await
            {
                Ok(registered) => {
                    let _ = write_proto_frame(
                        &mut ctrl,
                        &ControlMessage {
                            seq: msg.seq,
                            payload: Some(control_message::Payload::EnrollResponse(
                                EnrollResponse {
                                    accepted: true,
                                    node_id: registered.id.clone(),
                                    error_message: String::new(),
                                },
                            )),
                        },
                    )
                    .await;
                    let _ = state
                        .nodes
                        .db
                        .record_audit(
                            None,
                            Some(&registered.id),
                            "agent.enroll",
                            None,
                            "ok",
                            Some(&format!("mode={:?}", peer.capability_mode)),
                        )
                        .await;
                    registered
                }
                Err(e) => {
                    let _ = write_proto_frame(
                        &mut ctrl,
                        &ControlMessage {
                            seq: msg.seq,
                            payload: Some(control_message::Payload::EnrollResponse(
                                EnrollResponse {
                                    accepted: false,
                                    node_id: String::new(),
                                    error_message: e.public_message(),
                                },
                            )),
                        },
                    )
                    .await;
                    tracing::warn!(agent_pk = %agent_pk, error = %e, "enrollment rejected");
                    ws_driver.abort();
                    mux_driver.abort();
                    return;
                }
            }
        }
        Err(e) => {
            tracing::error!(error = %e, "DB lookup failed for agent");
            ws_driver.abort();
            mux_driver.abort();
            return;
        }
    };

    let node_id = node.id.clone();
    tracing::info!(node_id = %node_id, name = %node.name, mode = ?peer.capability_mode, "agent connected");

    let mut kick_rx = state
        .nodes
        .hub
        .register(node_id.clone(), agent_pk, peer.capability_mode, mux_handle)
        .await;

    // Keep session alive until either the mux driver ends, inbound stream closes, or admin kicks node.
    tokio::select! {
        _ = &mut kick_rx => {
            tracing::info!(node_id = %node_id, "agent forcefully disconnected by control plane");
        }
        _ = async {
            while let Some(res) = incoming.accept().await {
                match res {
                    Ok((header, mut ctrl)) => {
                        if header.kind == StreamKind::Control as i32 {
                            let nid = node_id.clone();
                            tokio::spawn(async move {
                                if let Ok(Ok(msg)) = tokio::time::timeout(
                                    Duration::from_secs(5),
                                    read_proto_frame::<_, ControlMessage>(&mut ctrl),
                                )
                                .await
                                    && matches!(
                                        msg.payload,
                                        Some(control_message::Payload::EnrollRequest(_))
                                    )
                                {
                                    let _ = write_proto_frame(
                                        &mut ctrl,
                                        &ControlMessage {
                                            seq: msg.seq,
                                            payload: Some(control_message::Payload::EnrollResponse(
                                                EnrollResponse {
                                                    accepted: true,
                                                    node_id: nid,
                                                    error_message: String::new(),
                                                },
                                            )),
                                        },
                                    )
                                    .await;
                                }
                            });
                        }
                    }
                    Err(_) => break,
                }
            }
        } => {}
    }

    state.nodes.hub.unregister(&node_id).await;
    let _ = state.nodes.db.mark_node_status(&node_id, "offline").await;
    ws_driver.abort();
    mux_driver.abort();
    tracing::info!(node_id = %node_id, "agent disconnected");
}

fn bridge_axum_ws(socket: WebSocket) -> (DuplexStream, tokio::task::JoinHandle<()>) {
    let (client_end, mut bridge_end) = tokio::io::duplex(DUPLEX_BUF);

    let handle = tokio::spawn(async move {
        let (mut ws_tx, mut ws_rx) = socket.split();
        let mut read_buf = vec![0u8; READ_CHUNK];
        let mut ping_tick = tokio::time::interval(WS_KEEPALIVE_INTERVAL);
        ping_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ping_tick.tick().await;
        let mut last_activity = Instant::now();

        loop {
            tokio::select! {
                biased;

                msg = ws_rx.next() => {
                    match msg {
                        Some(Ok(Message::Binary(data))) => {
                            last_activity = Instant::now();
                            if !data.is_empty() && bridge_end.write_all(&data).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Ping(p))) => {
                            last_activity = Instant::now();
                            if ws_tx.send(Message::Pong(p)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Pong(_))) => {
                            last_activity = Instant::now();
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                        Some(Ok(Message::Text(_))) => {
                            last_activity = Instant::now();
                        }
                    }
                }

                n = bridge_end.read(&mut read_buf) => {
                    match n {
                        Ok(0) | Err(_) => {
                            let _ = ws_tx.send(Message::Close(None)).await;
                            break;
                        }
                        Ok(n) => {
                            let payload = Bytes::copy_from_slice(&read_buf[..n]);
                            if ws_tx.send(Message::Binary(payload)).await.is_err() {
                                break;
                            }
                        }
                    }
                }

                _ = ping_tick.tick() => {
                    if last_activity.elapsed() >= WS_IDLE_TIMEOUT {
                        let _ = ws_tx.send(Message::Close(None)).await;
                        break;
                    }
                    if ws_tx.send(Message::Ping(Bytes::from_static(b"vd"))).await.is_err() {
                        break;
                    }
                }
            }
        }

        let _ = bridge_end.shutdown().await;
    });

    (client_end, handle)
}
