use futures::{AsyncReadExt, AsyncWriteExt};
use veldeck_proto::v1::{
    CapabilityMode, ControlMessage, EnrollRequest, EnrollResponse, HostInfo, StreamKind,
    control_message,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};
use veldeck_wire::{
    IdentityKeypair, LocalHandshakeConfig, MuxMode, WireError, handshake_initiator,
    handshake_responder, spawn_mux,
};

#[tokio::test]
async fn noise_xx_ed25519_handshake_and_yamux_concurrent_streams() {
    let server_id = IdentityKeypair::generate();
    let agent_id = IdentityKeypair::generate();
    let expected_server_pk = server_id.public_key();
    let expected_agent_pk = agent_id.public_key();

    let (client_io, server_io) = tokio::io::duplex(64 * 1024);

    let server_cfg = LocalHandshakeConfig {
        identity: server_id,
        capability_mode: CapabilityMode::Unspecified,
        software_version: "0.1.0-test".into(),
    };
    let agent_cfg = LocalHandshakeConfig {
        identity: agent_id,
        capability_mode: CapabilityMode::Container,
        software_version: "0.1.0-agent".into(),
    };

    let server_task = tokio::spawn(async move {
        let (stream, peer) = handshake_responder(server_io, &server_cfg, |peer| {
            if peer.public_key != expected_agent_pk {
                return Err(WireError::UnauthorizedPeer("unknown agent".into()));
            }
            Ok(())
        })
        .await
        .expect("server handshake should succeed");

        assert_eq!(peer.capability_mode, CapabilityMode::Container);
        assert_eq!(peer.software_version, "0.1.0-agent");

        let (_handle, mut incoming, _driver) = spawn_mux(stream, MuxMode::Server);

        // Handle two concurrent streams: Control RPC + PTY echo.
        let mut handled = 0;
        while handled < 2 {
            let (header, mut substream) = incoming
                .accept()
                .await
                .expect("stream expected")
                .expect("valid header");
            handled += 1;

            tokio::spawn(async move {
                match StreamKind::try_from(header.kind).unwrap() {
                    StreamKind::Control => {
                        let req: ControlMessage = read_proto_frame(&mut substream).await.unwrap();
                        assert_eq!(req.seq, 1);
                        let resp = ControlMessage {
                            seq: 1,
                            payload: Some(control_message::Payload::EnrollResponse(
                                EnrollResponse {
                                    accepted: true,
                                    node_id: "node-001".into(),
                                    error_message: String::new(),
                                },
                            )),
                        };
                        write_proto_frame(&mut substream, &resp).await.unwrap();
                    }
                    StreamKind::Pty => {
                        let mut buf = [0u8; 32];
                        let n = substream.read(&mut buf).await.unwrap();
                        substream.write_all(&buf[..n]).await.unwrap();
                        substream.flush().await.unwrap();
                    }
                    other => panic!("unexpected stream kind: {other:?}"),
                }
            });
        }
    });

    let (client_stream, server_peer) = handshake_initiator(client_io, &agent_cfg, |peer| {
        if peer.public_key != expected_server_pk {
            return Err(WireError::UnauthorizedPeer(
                "server fingerprint mismatch".into(),
            ));
        }
        Ok(())
    })
    .await
    .expect("client handshake should succeed");

    assert_eq!(server_peer.public_key, expected_server_pk);
    assert_eq!(server_peer.software_version, "0.1.0-test");

    let (mux_handle, _incoming, _driver) = spawn_mux(client_stream, MuxMode::Client);

    // Stream 1: Control enrollment RPC
    let mut ctrl = mux_handle
        .open_stream(StreamKind::Control, "req-enroll-1")
        .await
        .expect("open control stream");

    let enroll = ControlMessage {
        seq: 1,
        payload: Some(control_message::Payload::EnrollRequest(EnrollRequest {
            enrollment_token: "tok-123".into(),
            host_info: Some(HostInfo {
                hostname: "nas-home".into(),
                os_name: "Alpine Linux".into(),
                kernel_version: "6.12".into(),
                arch: "x86_64".into(),
                cpu_cores: 4,
                total_memory_bytes: 512 * 1024 * 1024,
            }),
        })),
    };
    write_proto_frame(&mut ctrl, &enroll).await.unwrap();
    let reply: ControlMessage = read_proto_frame(&mut ctrl).await.unwrap();
    match reply.payload {
        Some(control_message::Payload::EnrollResponse(r)) => {
            assert!(r.accepted);
            assert_eq!(r.node_id, "node-001");
        }
        other => panic!("unexpected control reply: {other:?}"),
    }

    // Stream 2: Interactive PTY echo over the same encrypted Yamux session
    let mut pty = mux_handle
        .open_stream(StreamKind::Pty, "req-pty-1")
        .await
        .expect("open pty stream");
    pty.write_all(b"uname -a\n").await.unwrap();
    pty.flush().await.unwrap();

    let mut echo = vec![0u8; 9];
    pty.read_exact(&mut echo).await.unwrap();
    assert_eq!(&echo, b"uname -a\n");

    server_task.await.unwrap();
}

#[tokio::test]
async fn handshake_rejects_unauthorized_server_fingerprint() {
    let real_server = IdentityKeypair::generate();
    let expected_other_server = IdentityKeypair::generate().public_key();
    let agent = IdentityKeypair::generate();

    let (client_io, server_io) = tokio::io::duplex(16 * 1024);

    let server_cfg = LocalHandshakeConfig {
        identity: real_server,
        capability_mode: CapabilityMode::Unspecified,
        software_version: "0.1.0".into(),
    };
    let agent_cfg = LocalHandshakeConfig {
        identity: agent,
        capability_mode: CapabilityMode::Observer,
        software_version: "0.1.0".into(),
    };

    let server_task = tokio::spawn(async move {
        let _ = handshake_responder(server_io, &server_cfg, |_| Ok(())).await;
    });

    let err = handshake_initiator(client_io, &agent_cfg, |peer| {
        if peer.public_key != expected_other_server {
            return Err(WireError::UnauthorizedPeer(
                "MITM fingerprint mismatch".into(),
            ));
        }
        Ok(())
    })
    .await
    .err()
    .expect("handshake must reject mismatched server key");

    assert!(matches!(err, WireError::UnauthorizedPeer(_)));
    let _ = server_task.await;
}

#[test]
fn ed25519_noise_binding_rejects_tampered_noise_key() {
    let id = IdentityKeypair::generate();
    let real_x25519 = [7u8; 32];
    let tampered_x25519 = [8u8; 32];

    let sig = id.sign_noise_binding(&real_x25519);
    assert!(
        id.public_key()
            .verify_noise_binding(&real_x25519, &sig)
            .is_ok()
    );
    assert!(matches!(
        id.public_key().verify_noise_binding(&tampered_x25519, &sig),
        Err(WireError::InvalidIdentity(_))
    ));
}
