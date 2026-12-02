pub mod agent_gateway;
pub mod auth;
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
        // Node operations (transparent across Agent & SSH)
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
        // Audit logs
        .route("/api/v1/audit-logs", get(routes::list_audit_logs))
        // Embedded web UI + SPA fallback
        .fallback(serve_embedded_ui)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
