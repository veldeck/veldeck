use std::path::PathBuf;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use veldeck_core::crypto::random_token_hex;
use veldeck_core::{AgentHub, Database, NodeService, Vault};
use veldeck_server::build_router;
use veldeck_server::state::{AppState, load_or_create_server_identity};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("veldeck_server=info,veldeck_core=info")),
        )
        .init();

    let bind_addr = std::env::var("VELDECK_BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let data_dir =
        PathBuf::from(std::env::var("VELDECK_DATA_DIR").unwrap_or_else(|_| "./data".to_string()));
    let public_url =
        std::env::var("VELDECK_PUBLIC_URL").unwrap_or_else(|_| format!("http://{bind_addr}"));
    let secure_cookie = public_url.starts_with("https://");

    let db = Database::connect(&data_dir.join("veldeck.db")).await?;
    db.mark_all_agents_offline().await?;

    let vault = Vault::load_or_create(&data_dir.join("master.key"))?;
    let server_identity = load_or_create_server_identity(&data_dir.join("server_identity.key"))?;

    let admin_user = std::env::var("VELDECK_ADMIN_USER").unwrap_or_else(|_| "admin".to_string());
    let (admin_pass, generated) = match std::env::var("VELDECK_ADMIN_PASSWORD") {
        Ok(p) if !p.trim().is_empty() => (p, false),
        _ => (random_token_hex(12), true),
    };

    if db.ensure_bootstrap_admin(&admin_user, &admin_pass).await? {
        if generated {
            eprintln!("========================================================");
            eprintln!("Veldeck bootstrap admin created (shown once):");
            eprintln!("  Username: {admin_user}");
            eprintln!("  Password: {admin_pass}");
            eprintln!("========================================================");
        } else {
            tracing::info!(username = %admin_user, "bootstrap admin account initialized");
        }
    }

    let state = AppState {
        nodes: NodeService::new(db, vault, AgentHub::new()),
        server_identity,
        public_url: public_url.clone(),
        local_bearer_token: std::env::var("VELDECK_LOCAL_TOKEN").ok(),
        secure_cookie,
        backups_dir: data_dir.join("backups"),
    };

    tracing::info!(
        bind = %bind_addr,
        public_url = %public_url,
        server_fingerprint = %state.server_fingerprint(),
        "starting veldeck-server"
    );

    let app = build_router(state);
    let listener = TcpListener::bind(&bind_addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
