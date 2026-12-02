#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use serde::Serialize;
use tauri::Manager;
use tokio::net::TcpListener;
use veldeck_core::crypto::random_token_hex;
use veldeck_core::{AgentHub, Database, NodeService, Vault};
use veldeck_server::build_router;
use veldeck_server::state::{AppState, load_or_create_server_identity};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DesktopRuntimeConfig {
    mode: &'static str,
    api_base_url: String,
    bearer_token: String,
}

#[tauri::command]
fn get_runtime_config(
    state: tauri::State<'_, Arc<DesktopRuntimeConfig>>,
) -> DesktopRuntimeConfig {
    (**state).clone()
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("resolve Tauri app data dir");
            std::fs::create_dir_all(&data_dir)?;

            // Generate a per-launch 256-bit Bearer token so only this desktop Webview
            // can invoke the embedded localhost Axum server.
            let local_token = random_token_hex(32);

            let (api_base_url, handle) = tauri::async_runtime::block_on(async {
                let db = Database::connect(&data_dir.join("veldeck.db"))
                    .await
                    .expect("init local SQLite WAL database");
                let _ = db.mark_all_agents_offline().await;
                let vault = Vault::load_or_create(&data_dir.join("master.key"))
                    .expect("init local credential vault");
                let server_identity =
                    load_or_create_server_identity(&data_dir.join("server_identity.key"))
                        .expect("init local server Ed25519 identity");

                let listener = TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind loopback port for embedded Axum server");
                let addr = listener.local_addr().expect("read local addr");
                let base_url = format!("http://{addr}");

                let state = AppState {
                    nodes: NodeService::new(db, vault, AgentHub::new()),
                    server_identity,
                    public_url: base_url.clone(),
                    local_bearer_token: Some(local_token.clone()),
                    secure_cookie: false,
                    backups_dir: data_dir.join("backups"),
                };

                let router = build_router(state);
                let task = tokio::spawn(async move {
                    let _ = axum::serve(listener, router).await;
                });
                (base_url, task)
            });

            let _ = handle;
            let cfg = Arc::new(DesktopRuntimeConfig {
                mode: "local",
                api_base_url,
                bearer_token: local_token,
            });
            app.manage(cfg);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_runtime_config])
        .run(tauri::generate_context!())
        .expect("error while running Veldeck desktop application");
}
