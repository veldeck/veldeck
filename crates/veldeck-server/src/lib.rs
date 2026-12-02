pub mod agent_gateway;
pub mod auth;
pub mod phase2_3_routes;
pub mod routes;
pub mod state;
pub mod static_ui;

use axum::Router;
use axum::routing::{delete, get, post};
use tower_http::trace::TraceLayer;

use crate::agent_gateway::agent_ws_upgrade;
use crate::state::AppState;
use crate::static_ui::serve_embedded_ui;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        // Reverse-tunnel agent WebSocket gateway
        .route("/agent/v1/connect", get(agent_ws_upgrade))
        // Public health & auth
        .route("/api/v1/health", get(routes::health))
        .route("/api/v1/auth/login", post(routes::login))
        .route("/api/v1/auth/logout", post(routes::logout))
        .route("/api/v1/auth/me", get(routes::me))
        // Fleet & enrollment
        .route("/api/v1/nodes", get(routes::list_nodes))
        .route("/api/v1/nodes/ssh", post(routes::create_ssh_node))
        .route("/api/v1/nodes/{id}", delete(routes::delete_node))
        .route("/api/v1/enroll-tokens", post(routes::create_enroll_token))
        // Node operations (Phase 1)
        .route("/api/v1/nodes/{id}/metrics", get(routes::node_metrics))
        .route(
            "/api/v1/nodes/{id}/metrics/stream",
            get(routes::node_metrics_stream),
        )
        .route("/api/v1/nodes/{id}/pty", get(routes::node_pty_ws))
        .route(
            "/api/v1/nodes/{id}/files",
            get(routes::get_files).put(routes::put_file),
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
        .with_state(state)
}
