use std::path::PathBuf;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use veldeck_agent::config::AgentConfig;
use veldeck_agent::session::run_session_once;
use veldeck_core::{AgentHub, Database, NodeService, Vault};
use veldeck_proto::v1::CapabilityMode;
use veldeck_server::build_router;
use veldeck_server::state::AppState;
use veldeck_wire::IdentityKeypair;

#[cfg(unix)]
#[tokio::test]
async fn real_agent_enrolls_into_real_server_and_serves_metrics_files_pty() {
    let db = Database::connect_in_memory().await.unwrap();
    db.ensure_bootstrap_admin("admin", "secret-pass-123")
        .await
        .unwrap();
    let vault = Vault::new([42u8; 32]);
    let hub = AgentHub::new();
    let server_id = IdentityKeypair::generate();
    let server_fp = server_id.public_key().to_hex();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let local_token = "test-bearer-token-e2e".to_string();
    let state = AppState {
        nodes: NodeService::new(db.clone(), vault, hub.clone()),
        server_identity: server_id,
        public_url: format!("http://{addr}"),
        local_bearer_token: Some(local_token.clone()),
        secure_cookie: false,
    };

    let app = build_router(state.clone());
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 1. Create single-use enrollment token in DB (as admin).
    let admin = db
        .authenticate_user("admin", "secret-pass-123")
        .await
        .unwrap();
    let enroll = db
        .create_enrollment_token(&admin.id, Some("homelab-e2e".into()), 600, &server_fp)
        .await
        .unwrap();

    // 2. Launch real veldeck-agent dialing outbound into real veldeck-server /agent/v1/connect.
    let agent_id = IdentityKeypair::generate();
    let agent_cfg = AgentConfig {
        server_url: format!("ws://{addr}/agent/v1/connect"),
        server_fingerprint: Some(server_fp),
        enroll_token: Some(enroll.token),
        capability_mode: CapabilityMode::Full,
        key_file: PathBuf::from("/tmp/unused-e2e-agent.key"),
        allowed_compose_roots: Vec::new(),
    };
    let agent_task = tokio::spawn(async move {
        let _ = run_session_once(&agent_cfg, &agent_id).await;
    });

    // Wait until the agent completes Noise XX + enrollment and registers in AgentHub.
    let mut node_id = None;
    for _ in 0..40 {
        let nodes = db.list_nodes(Some("online"), 10).await.unwrap();
        if let Some(n) = nodes.first() {
            node_id = Some(n.id.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let node_id = node_id.expect("agent should enroll and become online");

    // 3. Query metrics through NodeService over the live Noise/Yamux reverse tunnel.
    let snap = state.nodes.metrics_snapshot(&node_id).await.unwrap();
    assert!(snap.memory_total_bytes > 0);
    assert!(snap.uptime_secs > 0);

    // 4. Write, read, and conflict-check a file through NodeService.
    let tmp_file = format!("/tmp/veldeck-server-e2e-{}.txt", std::process::id());
    let _ = std::fs::remove_file(&tmp_file);
    let sha1 = state
        .nodes
        .write_file(&node_id, &tmp_file, "server-e2e-v1\n", "")
        .await
        .unwrap();
    let read_back = state.nodes.read_file(&node_id, &tmp_file).await.unwrap();
    assert_eq!(read_back.content, "server-e2e-v1\n");
    assert_eq!(read_back.sha256, sha1);

    let conflict = state
        .nodes
        .write_file(&node_id, &tmp_file, "bad\n", "deadbeef")
        .await
        .unwrap_err();
    assert_eq!(conflict.api_code(), "CONFLICT");
    let _ = std::fs::remove_file(&tmp_file);

    // 5. Connect to live Axum WebSocket PTY endpoint (/api/v1/nodes/{id}/pty).
    let mut ws_req =
        format!("ws://{addr}/api/v1/nodes/{node_id}/pty?cols=80&rows=24&shell=/bin/sh")
            .into_client_request()
            .unwrap();
    ws_req.headers_mut().insert(
        "Authorization",
        format!("Bearer {local_token}").parse().unwrap(),
    );
    let (mut pty_ws, _) = tokio_tungstenite::connect_async(ws_req).await.unwrap();
    pty_ws
        .send(Message::Binary(
            b"echo FULL_STACK_E2E_OK && exit 0\n".to_vec().into(),
        ))
        .await
        .unwrap();

    let mut term_out = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(2), pty_ws.next()).await {
            Ok(Some(Ok(Message::Binary(bytes)))) => {
                term_out.push_str(&String::from_utf8_lossy(&bytes));
            }
            Ok(Some(Ok(Message::Text(txt)))) if txt.contains("\"exit\"") => break,
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
            _ => break,
        }
    }
    assert!(
        term_out.contains("FULL_STACK_E2E_OK"),
        "expected PTY marker over Axum WS, got: {term_out:?}"
    );

    agent_task.abort();
    server_task.abort();
}
