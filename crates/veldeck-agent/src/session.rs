use std::time::Duration;

use rand::Rng;
use veldeck_proto::v1::{
    CapabilityMode, ControlMessage, EnrollRequest, ErrorResponse, FileResponse,
    MetricsSubscribeRequest, PtyFrame, StreamKind, control_message, file_response, pty_frame,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};
use veldeck_wire::ws::{
    DEFAULT_WS_IDLE_TIMEOUT, DEFAULT_WS_KEEPALIVE_INTERVAL, bridge_tungstenite_ws,
};
use veldeck_wire::{
    IdentityKeypair, LocalHandshakeConfig, MuxMode, MuxStream, WireError, handshake_initiator,
    spawn_mux,
};

use crate::caddy::handle_caddy_stream;
use crate::capability::{capability_denied_error, is_stream_allowed};
use crate::compose::handle_compose_stream;
use crate::config::AgentConfig;
use crate::files::handle_file_stream;
use crate::metrics::{MetricsSampler, collect_host_info};
use crate::pty::handle_pty_stream;

const MAX_BACKOFF_SECS: u64 = 30;
const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("WebSocket connection error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),

    #[error("Wire protocol error: {0}")]
    Wire(#[from] WireError),

    #[error("Enrollment rejected: {0}")]
    EnrollmentRejected(String),
}

/// Run the persistent outbound agent loop with exponential backoff and jitter
/// until `shutdown` resolves.
pub async fn run_agent_loop<F>(mut config: AgentConfig, identity: IdentityKeypair, shutdown: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::pin!(shutdown);
    let mut backoff_secs = 1u64;

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                eprintln!("[veldeck-agent] shutdown signal received, stopping");
                break;
            }
            res = run_session_once_mut(&mut config, &identity) => {
                match res {
                    Ok(()) => {
                        eprintln!("[veldeck-agent] session closed by control plane; reconnecting");
                        backoff_secs = 1;
                    }
                    Err(e) => {
                        eprintln!("[veldeck-agent] session error: {e}");
                    }
                }
            }
        }

        let jitter_ms: u64 = rand::thread_rng().gen_range(0..500);
        let sleep_dur = Duration::from_secs(backoff_secs) + Duration::from_millis(jitter_ms);
        eprintln!("[veldeck-agent] retrying in {}ms...", sleep_dur.as_millis());

        tokio::select! {
            _ = &mut shutdown => break,
            _ = tokio::time::sleep(sleep_dur) => {}
        }

        backoff_secs = (backoff_secs * 2).min(MAX_BACKOFF_SECS);
    }
}

/// Establish one outbound WSS -> Noise XX/Ed25519 -> Yamux session and serve
/// inbound streams until the connection terminates.
pub async fn run_session_once(
    config: &AgentConfig,
    identity: &IdentityKeypair,
) -> Result<(), SessionError> {
    let mut owned = config.clone();
    run_session_once_mut(&mut owned, identity).await
}

async fn run_session_once_mut(
    config: &mut AgentConfig,
    identity: &IdentityKeypair,
) -> Result<(), SessionError> {
    let (ws_stream, _http_resp) = tokio_tungstenite::connect_async(&config.server_url).await?;
    let (duplex, ws_driver) = bridge_tungstenite_ws(
        ws_stream,
        DEFAULT_WS_KEEPALIVE_INTERVAL,
        DEFAULT_WS_IDLE_TIMEOUT,
    );

    let local_cfg = LocalHandshakeConfig {
        identity: identity.clone(),
        capability_mode: config.capability_mode,
        software_version: AGENT_VERSION.to_string(),
    };

    let expected_fp = config.server_fingerprint.clone();
    let (noise_stream, server_peer) = handshake_initiator(duplex, &local_cfg, |peer| {
        if let Some(expected) = &expected_fp
            && peer.public_key.to_hex() != *expected
        {
            return Err(WireError::UnauthorizedPeer(format!(
                "server Ed25519 fingerprint mismatch: expected {}, got {}",
                expected,
                peer.public_key.to_hex()
            )));
        }
        Ok(())
    })
    .await?;

    eprintln!(
        "[veldeck-agent] connected to control plane {} (mode={:?})",
        server_peer.public_key, config.capability_mode
    );

    // Notify external A/B update supervisor (if configured) that this binary booted and connected.
    if let Ok(marker_path) = std::env::var("VELDECK_HEALTH_MARKER")
        && !marker_path.trim().is_empty()
    {
        let _ = std::fs::write(marker_path, format!("{AGENT_VERSION}\n"));
    }

    let (mux_handle, mut incoming, mux_driver) = spawn_mux(noise_stream, MuxMode::Client);

    // Perform enrollment handshake if an enrollment token was provided.
    if let Some(token) = &config.enroll_token {
        let mut ctrl = mux_handle
            .open_stream(StreamKind::Control, "enroll")
            .await?;
        let enroll_msg = ControlMessage {
            seq: 1,
            payload: Some(control_message::Payload::EnrollRequest(EnrollRequest {
                enrollment_token: token.clone(),
                host_info: Some(collect_host_info()),
            })),
        };
        write_proto_frame(&mut ctrl, &enroll_msg).await?;
        let reply: ControlMessage = read_proto_frame(&mut ctrl).await?;
        match reply.payload {
            Some(control_message::Payload::EnrollResponse(resp)) if resp.accepted => {
                eprintln!("[veldeck-agent] enrolled as node_id={}", resp.node_id);
                config.enroll_token = None;
            }
            Some(control_message::Payload::EnrollResponse(resp)) => {
                return Err(SessionError::EnrollmentRejected(resp.error_message));
            }
            other => {
                return Err(SessionError::EnrollmentRejected(format!(
                    "unexpected enrollment reply: {other:?}"
                )));
            }
        }
    }

    let local_mode = config.capability_mode;
    let allowed_roots = config.allowed_compose_roots.clone();
    while let Some(stream_res) = incoming.accept().await {
        let (header, stream) = match stream_res {
            Ok(pair) => pair,
            Err(e) => {
                ws_driver.abort();
                mux_driver.abort();
                return Err(SessionError::Wire(e));
            }
        };

        let kind = StreamKind::try_from(header.kind).unwrap_or(StreamKind::Unspecified);
        if !is_stream_allowed(local_mode, kind) {
            tokio::spawn(send_capability_denied(stream, local_mode, kind));
            continue;
        }

        match kind {
            StreamKind::Control => {
                tokio::spawn(handle_control_stream(stream));
            }
            StreamKind::Metrics => {
                tokio::spawn(handle_metrics_stream(stream));
            }
            StreamKind::Pty => {
                tokio::spawn(handle_pty_stream(stream));
            }
            StreamKind::File => {
                tokio::spawn(handle_file_stream(stream));
            }
            StreamKind::Compose => {
                let roots = allowed_roots.clone();
                tokio::spawn(async move {
                    handle_compose_stream(stream, local_mode, &roots).await;
                });
            }
            StreamKind::CaddyRo => {
                tokio::spawn(handle_caddy_stream(stream, local_mode));
            }
            StreamKind::Unspecified => {
                tokio::spawn(send_not_implemented(stream, kind));
            }
        }
    }

    ws_driver.abort();
    mux_driver.abort();
    Ok(())
}

async fn handle_control_stream(mut stream: MuxStream) {
    let mut sampler = MetricsSampler::new();
    while let Ok(msg) = read_proto_frame::<_, ControlMessage>(&mut stream).await {
        let reply = match msg.payload {
            Some(control_message::Payload::MetricsSnapshotRequest(_)) => ControlMessage {
                seq: msg.seq,
                payload: Some(control_message::Payload::MetricsSnapshot(sampler.sample())),
            },
            _ => ControlMessage {
                seq: msg.seq,
                payload: Some(control_message::Payload::Error(ErrorResponse {
                    code: "UNSUPPORTED_CONTROL_OP".into(),
                    message: "control payload not supported by this agent".into(),
                })),
            },
        };
        if write_proto_frame(&mut stream, &reply).await.is_err() {
            break;
        }
    }
}

async fn handle_metrics_stream(mut stream: MuxStream) {
    let req: MetricsSubscribeRequest = match read_proto_frame(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };
    let interval_ms = u64::from(req.interval_ms.clamp(500, 30_000));
    let mut sampler = MetricsSampler::new();
    let mut tick = tokio::time::interval(Duration::from_millis(interval_ms));

    loop {
        tick.tick().await;
        let snap = sampler.sample();
        if write_proto_frame(&mut stream, &snap).await.is_err() {
            break;
        }
    }
}

async fn send_capability_denied(mut stream: MuxStream, mode: CapabilityMode, kind: StreamKind) {
    let err = capability_denied_error(mode, kind);
    match kind {
        StreamKind::Pty => {
            let _ = write_proto_frame(
                &mut stream,
                &PtyFrame {
                    payload: Some(pty_frame::Payload::Error(err)),
                },
            )
            .await;
        }
        StreamKind::File => {
            let _ = write_proto_frame(
                &mut stream,
                &FileResponse {
                    result: Some(file_response::Result::Error(err)),
                },
            )
            .await;
        }
        StreamKind::Compose => {
            let _ = write_proto_frame(
                &mut stream,
                &veldeck_proto::v1::ComposeResponse {
                    result: Some(veldeck_proto::v1::compose_response::Result::Error(err)),
                },
            )
            .await;
        }
        StreamKind::CaddyRo => {
            let _ = write_proto_frame(
                &mut stream,
                &veldeck_proto::v1::CaddyResponse {
                    result: Some(veldeck_proto::v1::caddy_response::Result::Error(err)),
                },
            )
            .await;
        }
        _ => {
            let _ = write_proto_frame(
                &mut stream,
                &ControlMessage {
                    seq: 0,
                    payload: Some(control_message::Payload::Error(err)),
                },
            )
            .await;
        }
    }
}

async fn send_not_implemented(mut stream: MuxStream, kind: StreamKind) {
    let _ = write_proto_frame(
        &mut stream,
        &ControlMessage {
            seq: 0,
            payload: Some(control_message::Payload::Error(ErrorResponse {
                code: "NOT_IMPLEMENTED".into(),
                message: format!("stream kind {kind:?} is scheduled for Phase 2"),
            })),
        },
    )
    .await;
}
