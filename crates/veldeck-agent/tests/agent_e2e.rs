use std::path::PathBuf;
use std::time::Duration;

use tokio::net::TcpListener;
use veldeck_agent::config::AgentConfig;
use veldeck_agent::session::run_session_once;
use veldeck_proto::v1::{
    CapabilityMode, ControlMessage, EnrollResponse, FileReadRequest, FileRequest, FileResponse,
    FileWriteRequest, MetricsSnapshotRequest, PtyFrame, PtyOpenRequest, PtyResize, StreamKind,
    control_message, file_request, file_response, pty_frame,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};
use veldeck_wire::ws::{
    DEFAULT_WS_IDLE_TIMEOUT, DEFAULT_WS_KEEPALIVE_INTERVAL, bridge_tungstenite_ws,
};
use veldeck_wire::{
    IdentityKeypair, LocalHandshakeConfig, MuxMode, handshake_responder, spawn_mux,
};

async fn start_mock_control_plane(
    server_id: IdentityKeypair,
) -> (
    String,
    tokio::task::JoinHandle<(veldeck_wire::MuxHandle, veldeck_wire::MuxIncoming)>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("ws://{addr}/agent/v1/connect");

    let handle = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let (duplex, _ws_driver) =
            bridge_tungstenite_ws(ws, DEFAULT_WS_KEEPALIVE_INTERVAL, DEFAULT_WS_IDLE_TIMEOUT);

        let server_cfg = LocalHandshakeConfig {
            identity: server_id,
            capability_mode: CapabilityMode::Unspecified,
            software_version: "0.1.0-mock-server".into(),
        };

        let (noise_stream, _peer) = handshake_responder(duplex, &server_cfg, |_| Ok(()))
            .await
            .unwrap();
        let (mux_handle, mut incoming, _driver) = spawn_mux(noise_stream, MuxMode::Server);

        // Accept initial enrollment control stream.
        let (header, mut ctrl) = incoming.accept().await.unwrap().unwrap();
        assert_eq!(header.kind, StreamKind::Control as i32);
        let enroll: ControlMessage = read_proto_frame(&mut ctrl).await.unwrap();
        match enroll.payload {
            Some(control_message::Payload::EnrollRequest(req)) => {
                assert_eq!(req.enrollment_token, "test-enroll-token");
                let hi = req.host_info.expect("host_info present");
                assert!(!hi.hostname.is_empty());
                assert!(hi.cpu_cores >= 1);
            }
            other => panic!("expected EnrollRequest, got {other:?}"),
        }
        write_proto_frame(
            &mut ctrl,
            &ControlMessage {
                seq: enroll.seq,
                payload: Some(control_message::Payload::EnrollResponse(EnrollResponse {
                    accepted: true,
                    node_id: "node-e2e-1".into(),
                    error_message: String::new(),
                })),
            },
        )
        .await
        .unwrap();

        (mux_handle, incoming)
    });

    (url, handle)
}

#[tokio::test]
async fn observer_mode_allows_metrics_but_denies_pty_and_files() {
    let server_id = IdentityKeypair::generate();
    let server_fp = server_id.public_key().to_hex();
    let agent_id = IdentityKeypair::generate();

    let (url, server_ready) = start_mock_control_plane(server_id).await;

    let cfg = AgentConfig {
        server_url: url,
        server_fingerprint: Some(server_fp),
        enroll_token: Some("test-enroll-token".into()),
        capability_mode: CapabilityMode::Observer,
        key_file: PathBuf::from("/tmp/unused.key"),
        allowed_compose_roots: Vec::new(),
    };

    let agent_task = tokio::spawn(async move {
        let _ = run_session_once(&cfg, &agent_id).await;
    });

    let (mux, _incoming) = server_ready.await.unwrap();

    // 1. Control metrics snapshot succeeds in Observer mode.
    let mut ctrl = mux
        .open_stream(StreamKind::Control, "metrics-1")
        .await
        .unwrap();
    write_proto_frame(
        &mut ctrl,
        &ControlMessage {
            seq: 1,
            payload: Some(control_message::Payload::MetricsSnapshotRequest(
                MetricsSnapshotRequest {},
            )),
        },
    )
    .await
    .unwrap();
    let resp: ControlMessage = read_proto_frame(&mut ctrl).await.unwrap();
    match resp.payload {
        Some(control_message::Payload::MetricsSnapshot(snap)) => {
            assert!(snap.memory_total_bytes > 0);
            assert!(snap.uptime_secs > 0);
        }
        other => panic!("expected MetricsSnapshot, got {other:?}"),
    }

    // 2. PTY must be denied locally by Observer mode.
    let mut pty = mux.open_stream(StreamKind::Pty, "pty-deny").await.unwrap();
    let pty_reply: PtyFrame = read_proto_frame(&mut pty).await.unwrap();
    match pty_reply.payload {
        Some(pty_frame::Payload::Error(err)) => assert_eq!(err.code, "CAPABILITY_DENIED"),
        other => panic!("expected CAPABILITY_DENIED on PTY, got {other:?}"),
    }

    // 3. File stream must be denied locally by Observer mode.
    let mut file = mux
        .open_stream(StreamKind::File, "file-deny")
        .await
        .unwrap();
    let file_reply: FileResponse = read_proto_frame(&mut file).await.unwrap();
    match file_reply.result {
        Some(file_response::Result::Error(err)) => assert_eq!(err.code, "CAPABILITY_DENIED"),
        other => panic!("expected CAPABILITY_DENIED on File, got {other:?}"),
    }

    agent_task.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn full_mode_runs_real_pty_and_optimistic_lock_files() {
    let server_id = IdentityKeypair::generate();
    let server_fp = server_id.public_key().to_hex();
    let agent_id = IdentityKeypair::generate();

    let (url, server_ready) = start_mock_control_plane(server_id).await;

    let cfg = AgentConfig {
        server_url: url,
        server_fingerprint: Some(server_fp),
        enroll_token: Some("test-enroll-token".into()),
        capability_mode: CapabilityMode::Full,
        key_file: PathBuf::from("/tmp/unused.key"),
        allowed_compose_roots: Vec::new(),
    };

    let agent_task = tokio::spawn(async move {
        let _ = run_session_once(&cfg, &agent_id).await;
    });

    let (mux, _incoming) = server_ready.await.unwrap();

    // 1. Real Linux PTY interactive command + resize.
    let mut pty = mux.open_stream(StreamKind::Pty, "pty-1").await.unwrap();
    write_proto_frame(
        &mut pty,
        &PtyOpenRequest {
            cols: 80,
            rows: 24,
            shell: "/bin/sh".into(),
        },
    )
    .await
    .unwrap();
    write_proto_frame(
        &mut pty,
        &PtyFrame {
            payload: Some(pty_frame::Payload::Resize(PtyResize {
                cols: 120,
                rows: 40,
            })),
        },
    )
    .await
    .unwrap();
    write_proto_frame(
        &mut pty,
        &PtyFrame {
            payload: Some(pty_frame::Payload::Data(
                b"echo VELDECK_PTY_READY && exit 0\n".to_vec(),
            )),
        },
    )
    .await
    .unwrap();

    let mut collected = String::new();
    let mut saw_exit = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(
            Duration::from_secs(2),
            read_proto_frame::<_, PtyFrame>(&mut pty),
        )
        .await
        {
            Ok(Ok(PtyFrame {
                payload: Some(pty_frame::Payload::Data(chunk)),
            })) => {
                collected.push_str(&String::from_utf8_lossy(&chunk));
            }
            Ok(Ok(PtyFrame {
                payload: Some(pty_frame::Payload::ExitCode(code)),
            })) => {
                assert_eq!(code, 0);
                saw_exit = true;
                break;
            }
            _ => break,
        }
    }
    assert!(
        collected.contains("VELDECK_PTY_READY"),
        "PTY output missing marker; got: {collected:?}"
    );
    assert!(saw_exit, "expected clean PTY exit frame");

    // 2. Atomic file write + SHA-256 read + optimistic lock conflict test.
    let tmp_path = format!("/tmp/veldeck-e2e-test-{}.txt", std::process::id());
    let _ = std::fs::remove_file(&tmp_path);

    let mut fs1 = mux
        .open_stream(StreamKind::File, "f-write-1")
        .await
        .unwrap();
    write_proto_frame(
        &mut fs1,
        &FileRequest {
            op: Some(file_request::Op::Write(FileWriteRequest {
                path: tmp_path.clone(),
                content: b"hello veldeck v1\n".to_vec(),
                expected_sha256: String::new(),
            })),
        },
    )
    .await
    .unwrap();
    let wr1: FileResponse = read_proto_frame(&mut fs1).await.unwrap();
    let sha1 = match wr1.result {
        Some(file_response::Result::Write(r)) => r.new_sha256,
        other => panic!("expected write ok, got {other:?}"),
    };

    // Read back and verify hash.
    let mut fs2 = mux.open_stream(StreamKind::File, "f-read-1").await.unwrap();
    write_proto_frame(
        &mut fs2,
        &FileRequest {
            op: Some(file_request::Op::Read(FileReadRequest {
                path: tmp_path.clone(),
                max_bytes: 1024,
            })),
        },
    )
    .await
    .unwrap();
    let rd: FileResponse = read_proto_frame(&mut fs2).await.unwrap();
    match rd.result {
        Some(file_response::Result::Read(r)) => {
            assert_eq!(r.content, b"hello veldeck v1\n");
            assert_eq!(r.sha256, sha1);
        }
        other => panic!("expected read ok, got {other:?}"),
    }

    // Wrong expected_sha256 must fail with FILE_CONFLICT.
    let mut fs3 = mux
        .open_stream(StreamKind::File, "f-conflict")
        .await
        .unwrap();
    write_proto_frame(
        &mut fs3,
        &FileRequest {
            op: Some(file_request::Op::Write(FileWriteRequest {
                path: tmp_path.clone(),
                content: b"stale overwrite\n".to_vec(),
                expected_sha256: "0000000000000000000000000000000000000000000000000000000000000000"
                    .into(),
            })),
        },
    )
    .await
    .unwrap();
    let conflict: FileResponse = read_proto_frame(&mut fs3).await.unwrap();
    match conflict.result {
        Some(file_response::Result::Error(err)) => assert_eq!(err.code, "FILE_CONFLICT"),
        other => panic!("expected FILE_CONFLICT, got {other:?}"),
    }

    // Correct expected_sha256 succeeds atomically.
    let mut fs4 = mux
        .open_stream(StreamKind::File, "f-write-2")
        .await
        .unwrap();
    write_proto_frame(
        &mut fs4,
        &FileRequest {
            op: Some(file_request::Op::Write(FileWriteRequest {
                path: tmp_path.clone(),
                content: b"hello veldeck v2\n".to_vec(),
                expected_sha256: sha1,
            })),
        },
    )
    .await
    .unwrap();
    let wr2: FileResponse = read_proto_frame(&mut fs4).await.unwrap();
    assert!(matches!(wr2.result, Some(file_response::Result::Write(_))));
    assert_eq!(std::fs::read(&tmp_path).unwrap(), b"hello veldeck v2\n");

    let _ = std::fs::remove_file(&tmp_path);
    agent_task.abort();
}
