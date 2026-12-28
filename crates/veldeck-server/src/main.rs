use std::path::PathBuf;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use veldeck_core::{AgentHub, Database, NodeService, Vault};
use veldeck_server::build_router;
use veldeck_server::state::{
    AppState, default_lan_http_url, ensure_initial_setup_key, load_or_create_server_identity,
    remove_initial_setup_key,
};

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
    let bind_port: u16 = bind_addr
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .unwrap_or(8080);
    let public_url = std::env::var("VELDECK_PUBLIC_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_lan_http_url(bind_port, &format!("http://{bind_addr}")));
    let secure_cookie = public_url.starts_with("https://");

    let db = Database::connect(&data_dir.join("veldeck.db")).await?;
    db.mark_all_agents_offline().await?;

    let vault = Vault::load_or_create(&data_dir.join("master.key"))?;
    let server_identity = load_or_create_server_identity(&data_dir.join("server_identity.key"))?;
    let setup_key_path = data_dir.join("initial_setup_key.txt");

    let admin_user = std::env::var("VELDECK_ADMIN_USER").unwrap_or_else(|_| "admin".to_string());
    if let Ok(pass) = std::env::var("VELDECK_ADMIN_PASSWORD")
        && !pass.trim().is_empty()
    {
        if db.ensure_bootstrap_admin(&admin_user, &pass).await? {
            tracing::info!(username = %admin_user, "bootstrap admin account initialized");
        }
        remove_initial_setup_key(&setup_key_path);
    } else if !db.has_real_admin().await? {
        ensure_initial_setup_key(&setup_key_path)?;
        eprintln!("========================================================");
        eprintln!("Veldeck initialization key persisted (until setup completes):");
        eprintln!("  File: {}", setup_key_path.display());
        eprintln!("========================================================");
    } else {
        remove_initial_setup_key(&setup_key_path);
    }

    let state = AppState {
        nodes: NodeService::new(db, vault, AgentHub::new()),
        server_identity,
        public_url: public_url.clone(),
        local_bearer_token: std::env::var("VELDECK_LOCAL_TOKEN").ok(),
        desktop_local_mode: false,
        secure_cookie,
        backups_dir: data_dir.join("backups"),
        setup_key_path,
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
