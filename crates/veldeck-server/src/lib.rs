pub mod agent_gateway;
pub mod auth;
pub mod phase2_3_routes;
pub mod routes;
pub mod security_routes;
pub mod sprint1_routes;
pub mod state;
pub mod static_ui;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, Method, header};
use axum::routing::{delete, get, patch, post};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::agent_gateway::agent_ws_upgrade;
use crate::state::AppState;
use crate::static_ui::serve_embedded_ui;

pub fn build_router(state: AppState) -> Router {
    let is_local_desktop = state.desktop_local_mode || state.local_bearer_token.is_some();
    let router = Router::new()
        // Reverse-tunnel agent WebSocket gateway & one-click enrollment installer
        .route("/agent/v1/connect", get(agent_ws_upgrade))
        .route("/agent/v1/install.sh", get(routes::agent_install_script))
        .route("/agent/v1/binary/{arch}", get(routes::download_agent_binary))
        // Public health & auth
        .route("/api/v1/health", get(routes::health))
        .route("/api/v1/auth/setup-status", get(routes::setup_status))
        .route("/api/v1/auth/setup", post(routes::complete_setup))
        .route("/api/v1/auth/login", post(routes::login))
        .route("/api/v1/auth/logout", post(routes::logout))
        .route("/api/v1/auth/me", get(routes::me))
        .route(
            "/api/v1/settings/panel",
            get(routes::get_panel_settings).put(routes::update_panel_settings),
        )
        // Fleet & enrollment
        .route("/api/v1/nodes", get(routes::list_nodes))
        .route("/api/v1/nodes/ssh", post(routes::create_ssh_node))
        .route("/api/v1/nodes/{id}/ssh", patch(routes::update_ssh_node))
        .route("/api/v1/nodes/{id}", delete(routes::delete_node))
        .route("/api/v1/enroll-tokens", post(routes::create_enroll_token))
        // Node operations (Phase 1)
        .route("/api/v1/nodes/{id}/metrics", get(routes::node_metrics))
        .route(
            "/api/v1/nodes/{id}/metrics/stream",
            get(routes::node_metrics_stream),
        )
        .route(
            "/api/v1/nodes/{id}/metrics/history",
            get(sprint1_routes::get_metrics_history),
        )
        .route(
            "/api/v1/nodes/{id}/overview",
            get(sprint1_routes::get_host_overview),
        )
        .route("/api/v1/nodes/{id}/pty", get(routes::node_pty_ws))
        .route(
            "/api/v1/nodes/{id}/files",
            get(routes::get_files).put(routes::put_file),
        )
        .route(
            "/api/v1/nodes/{id}/files/download",
            get(phase2_3_routes::download_file),
        )
        .route(
            "/api/v1/nodes/{id}/files/upload",
            post(phase2_3_routes::upload_file).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/v1/nodes/{id}/files/op",
            post(phase2_3_routes::run_file_op),
        )
        // Host Ops (System Info, Processes, Docker, systemd, Listening Ports, Disk Usage)
        .route(
            "/api/v1/nodes/{id}/system-info",
            get(phase2_3_routes::get_system_info),
        )
        .route(
            "/api/v1/nodes/{id}/disk-usage",
            get(phase2_3_routes::get_disk_usage),
        )
        .route(
            "/api/v1/nodes/{id}/docker/containers",
            get(phase2_3_routes::list_docker_containers),
        )
        .route(
            "/api/v1/nodes/{id}/docker/action",
            post(phase2_3_routes::run_docker_action),
        )
        .route(
            "/api/v1/nodes/{id}/docker/logs",
            get(phase2_3_routes::get_docker_logs),
        )
        .route(
            "/api/v1/nodes/{id}/docker/images",
            get(phase2_3_routes::list_docker_images),
        )
        .route(
            "/api/v1/nodes/{id}/docker/images/prune",
            post(phase2_3_routes::prune_docker_images),
        )
        .route(
            "/api/v1/nodes/{id}/docker/images/remove",
            post(phase2_3_routes::remove_docker_image),
        )
        .route(
            "/api/v1/nodes/{id}/docker/containers/{cid}/inspect",
            get(sprint1_routes::inspect_docker_container),
        )
        .route(
            "/api/v1/nodes/{id}/docker/containers",
            post(sprint1_routes::create_docker_container),
        )
        .route(
            "/api/v1/nodes/{id}/docker/logs/stream",
            get(sprint1_routes::stream_docker_logs_ws),
        )
        .route(
            "/api/v1/nodes/{id}/docker/images/pull",
            post(sprint1_routes::pull_docker_image),
        )
        .route(
            "/api/v1/nodes/{id}/docker/networks",
            get(sprint1_routes::list_docker_networks).post(sprint1_routes::create_docker_network),
        )
        .route(
            "/api/v1/nodes/{id}/docker/networks/prune",
            post(sprint1_routes::prune_docker_networks),
        )
        .route(
            "/api/v1/nodes/{id}/docker/networks/{net_id}",
            delete(sprint1_routes::remove_docker_network),
        )
        .route(
            "/api/v1/nodes/{id}/docker/volumes",
            get(sprint1_routes::list_docker_volumes).post(sprint1_routes::create_docker_volume),
        )
        .route(
            "/api/v1/nodes/{id}/docker/volumes/prune",
            post(sprint1_routes::prune_docker_volumes),
        )
        .route(
            "/api/v1/nodes/{id}/docker/volumes/{name}",
            delete(sprint1_routes::remove_docker_volume),
        )
        .route(
            "/api/v1/nodes/{id}/docker/daemon-config",
            get(sprint1_routes::get_docker_daemon_config)
                .put(sprint1_routes::update_docker_daemon_config),
        )
        .route(
            "/api/v1/nodes/{id}/compose/create",
            post(sprint1_routes::create_compose_stack),
        )
        .route("/api/v1/tasks", get(sprint1_routes::list_tasks))
        .route("/api/v1/tasks/{task_id}", get(sprint1_routes::get_task))
        .route("/api/v1/tasks/{task_id}/stream", get(sprint1_routes::stream_task_ws))
        .route(
            "/api/v1/nodes/{id}/firewall",
            get(phase2_3_routes::get_firewall_status),
        )
        .route(
            "/api/v1/nodes/{id}/firewall/rule",
            post(phase2_3_routes::add_firewall_rule),
        )
        .route(
            "/api/v1/nodes/{id}/firewall/delete",
            post(phase2_3_routes::delete_firewall_rule),
        )
        .route(
            "/api/v1/nodes/{id}/firewall/install",
            post(security_routes::install_firewall),
        )
        .route(
            "/api/v1/nodes/{id}/firewall/toggle",
            post(security_routes::toggle_firewall),
        )
        .route(
            "/api/v1/nodes/{id}/security/summary",
            get(security_routes::get_security_summary),
        )
        .route(
            "/api/v1/nodes/{id}/security/audit",
            get(security_routes::get_security_audit),
        )
        .route(
            "/api/v1/nodes/{id}/security/fail2ban",
            get(security_routes::get_fail2ban_status),
        )
        .route(
            "/api/v1/nodes/{id}/security/fail2ban/install",
            post(security_routes::install_fail2ban),
        )
        .route(
            "/api/v1/nodes/{id}/security/fail2ban/config",
            axum::routing::put(security_routes::update_fail2ban_config),
        )
        .route(
            "/api/v1/nodes/{id}/security/fail2ban/ban",
            post(security_routes::ban_fail2ban_ip),
        )
        .route(
            "/api/v1/nodes/{id}/security/fail2ban/unban",
            post(security_routes::unban_fail2ban_ip),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav",
            get(security_routes::get_clamav_overview),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/install",
            post(security_routes::install_clamav),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/update-db",
            post(security_routes::update_clamav_db),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/scan",
            post(security_routes::start_clamav_scan),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/quarantine",
            post(security_routes::quarantine_clamav_file),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/quarantine/{qid}/restore",
            post(security_routes::restore_clamav_quarantine),
        )
        .route(
            "/api/v1/nodes/{id}/security/clamav/quarantine/{qid}",
            delete(security_routes::delete_clamav_quarantine),
        )
        .route(
            "/api/v1/nodes/{id}/cron",
            get(phase2_3_routes::list_cron_jobs).post(phase2_3_routes::mutate_cron_job),
        )
        .route(
            "/api/v1/nodes/{id}/processes",
            get(phase2_3_routes::list_processes),
        )
        .route(
            "/api/v1/nodes/{id}/processes/{pid}/signal",
            post(phase2_3_routes::signal_process),
        )
        .route(
            "/api/v1/nodes/{id}/systemd/units",
            get(phase2_3_routes::list_systemd_units),
        )
        .route(
            "/api/v1/nodes/{id}/systemd/action",
            post(phase2_3_routes::run_systemd_action),
        )
        .route(
            "/api/v1/nodes/{id}/systemd/logs",
            get(phase2_3_routes::get_systemd_logs),
        )
        .route(
            "/api/v1/nodes/{id}/ports",
            get(phase2_3_routes::list_listening_ports),
        )
        // Declarative Compose, Caddy & Git (Phase 2)
        .route(
            "/api/v1/nodes/{id}/compose/projects",
            get(phase2_3_routes::list_compose_projects),
        )
        .route(
            "/api/v1/nodes/{id}/compose/action",
            post(phase2_3_routes::run_compose_action),
        )
        .route(
            "/api/v1/nodes/{id}/compose/apply",
            post(phase2_3_routes::apply_compose),
        )
        .route(
            "/api/v1/nodes/{id}/git/history",
            get(phase2_3_routes::get_git_history),
        )
        .route(
            "/api/v1/nodes/{id}/git/rollback",
            post(phase2_3_routes::post_git_rollback),
        )
        .route(
            "/api/v1/nodes/{id}/caddy/status",
            get(phase2_3_routes::get_caddy_status),
        )
        .route(
            "/api/v1/nodes/{id}/caddy/apply",
            post(phase2_3_routes::apply_caddyfile),
        )
        // AI Ops Copilot & Online Backups (Phase 3)
        .route(
            "/api/v1/nodes/{id}/copilot/diagnose",
            post(phase2_3_routes::copilot_diagnose),
        )
        .route(
            "/api/v1/backups",
            get(phase2_3_routes::list_backups).post(phase2_3_routes::create_backup),
        )
        // Audit logs
        .route("/api/v1/audit-logs", get(routes::list_audit_logs))
        // Embedded web UI + SPA fallback
        .fallback(serve_embedded_ui)
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    if is_local_desktop {
        let cors = CorsLayer::new()
            .allow_origin([
                HeaderValue::from_static("http://tauri.localhost"),
                HeaderValue::from_static("https://tauri.localhost"),
                HeaderValue::from_static("tauri://localhost"),
                HeaderValue::from_static("http://localhost:5173"),
                HeaderValue::from_static("http://127.0.0.1:5173"),
            ])
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
            .allow_credentials(true);
        router.layer(cors)
    } else {
        router
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use veldeck_core::{AgentHub, Database, NodeService, Vault};
    use veldeck_wire::IdentityKeypair;

    async fn send_http(port: u16, req: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).to_string()
    }

    #[tokio::test]
    async fn first_run_setup_key_lifecycle_and_desktop_auth() {
        let dir = std::env::temp_dir().join(format!(
            "veldeck-setup-test-{}-{}",
            std::process::id(),
            veldeck_core::crypto::random_token_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let db = Database::connect(&dir.join("veldeck.db")).await.unwrap();
        let setup_key_path = dir.join("initial_setup_key.txt");
        let state = AppState {
            nodes: NodeService::new(db, Vault::new([7u8; 32]), AgentHub::new()),
            server_identity: IdentityKeypair::generate(),
            public_url: "http://127.0.0.1:0".into(),
            local_bearer_token: None,
            desktop_local_mode: true,
            secure_cookie: false,
            backups_dir: dir.join("backups"),
            setup_key_path: setup_key_path.clone(),
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = build_router(state);
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        // 1. setup-status creates persisted key file and returns initialized: false.
        let status_resp = send_http(
            port,
            &format!("GET /api/v1/auth/setup-status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://tauri.localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(status_resp.starts_with("HTTP/1.1 200 OK"), "{status_resp}");
        assert!(
            status_resp
                .to_ascii_lowercase()
                .contains("access-control-allow-origin: http://tauri.localhost"),
            "{status_resp}"
        );
        assert!(status_resp.contains("\"initialized\":false"), "{status_resp}");
        assert!(setup_key_path.exists());
        let key = std::fs::read_to_string(&setup_key_path).unwrap().trim().to_string();
        assert!(key.starts_with("vdk-init-"));

        // 2. Wrong setup key -> 401 and key file remains.
        let bad_body = serde_json::json!({
            "setup_key": "vdk-init-wrong",
            "username": "admin",
            "password": "StrongPassword123!"
        })
        .to_string();
        let bad_resp = send_http(
            port,
            &format!(
                "POST /api/v1/auth/setup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                bad_body.len(),
                bad_body
            ),
        )
        .await;
        assert!(bad_resp.starts_with("HTTP/1.1 401"), "{bad_resp}");
        assert!(setup_key_path.exists());

        // 3. Correct setup key -> 200 OK with token, removes key file, allows /auth/me.
        let ok_body = serde_json::json!({
            "setup_key": key,
            "username": "admin",
            "password": "StrongPassword123!"
        })
        .to_string();
        let ok_resp = send_http(
            port,
            &format!(
                "POST /api/v1/auth/setup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ok_body.len(),
                ok_body
            ),
        )
        .await;
        assert!(ok_resp.starts_with("HTTP/1.1 200 OK"), "{ok_resp}");
        assert!(!setup_key_path.exists());
        let body_json: serde_json::Value =
            serde_json::from_str(ok_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let token = body_json["token"].as_str().unwrap();

        let me_resp = send_http(
            port,
            &format!(
                "GET /api/v1/auth/me HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(me_resp.starts_with("HTTP/1.1 200 OK"), "{me_resp}");
        assert!(me_resp.contains("\"username\":\"admin\""), "{me_resp}");

        // 4. Second setup attempt -> 409 Conflict.
        let again_resp = send_http(
            port,
            &format!(
                "POST /api/v1/auth/setup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ok_body.len(),
                ok_body
            ),
        )
        .await;
        assert!(again_resp.starts_with("HTTP/1.1 409"), "{again_resp}");

        // 5. Enrollment token generates one-click install script and gates /agent/v1/install.sh.
        let enroll_body = serde_json::json!({
            "label": "edge-node-1",
            "mode": "full",
            "public_url": "https://deck.example.com"
        })
        .to_string();
        let enroll_resp = send_http(
            port,
            &format!(
                "POST /api/v1/enroll-tokens HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                enroll_body.len(),
                enroll_body
            ),
        )
        .await;
        assert!(enroll_resp.starts_with("HTTP/1.1 201"), "{enroll_resp}");
        let enroll_json: serde_json::Value =
            serde_json::from_str(enroll_resp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let enroll_tok = enroll_json["token"].as_str().unwrap();
        assert!(enroll_json["install_command"].as_str().unwrap().contains("curl -fsSL"));
        assert!(enroll_json["uninstall_command"].as_str().unwrap().contains("veldeck-agent"));
        assert_eq!(enroll_json["is_loopback_url"], serde_json::json!(false));

        let script_resp = send_http(
            port,
            &format!(
                "GET /agent/v1/install.sh?token={enroll_tok}&mode=full&public_url=https://deck.example.com HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(script_resp.starts_with("HTTP/1.1 200 OK"), "{script_resp}");
        assert!(script_resp.contains("CAP_MODE='full'"), "{script_resp}");
        assert!(script_resp.contains("SERVER_WSS='wss://deck.example.com/agent/v1/connect'"), "{script_resp}");
        assert!(script_resp.contains("systemctl enable --now veldeck-agent"), "{script_resp}");

        let bogus_script_resp = send_http(
            port,
            &format!(
                "GET /agent/v1/install.sh?token=vdk_invalid&mode=full HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(bogus_script_resp.starts_with("HTTP/1.1 401"), "{bogus_script_resp}");

        // 6. Panel settings persist custom domain and make enroll-tokens default to it.
        let put_settings_body = serde_json::json!({
            "public_url": "https://panel.mycorp.com"
        })
        .to_string();
        let put_settings_resp = send_http(
            port,
            &format!(
                "PUT /api/v1/settings/panel HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                put_settings_body.len(),
                put_settings_body
            ),
        )
        .await;
        assert!(put_settings_resp.starts_with("HTTP/1.1 200 OK"), "{put_settings_resp}");
        assert!(put_settings_resp.contains("\"effective_public_url\":\"https://panel.mycorp.com\""), "{put_settings_resp}");

        let default_enroll_body = serde_json::json!({ "mode": "observer" }).to_string();
        let default_enroll_resp = send_http(
            port,
            &format!(
                "POST /api/v1/enroll-tokens HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                default_enroll_body.len(),
                default_enroll_body
            ),
        )
        .await;
        assert!(default_enroll_resp.starts_with("HTTP/1.1 201"), "{default_enroll_resp}");
        assert!(default_enroll_resp.contains("\"effective_public_url\":\"https://panel.mycorp.com\""), "{default_enroll_resp}");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
