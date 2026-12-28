#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::Manager;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tokio::net::TcpListener;
use veldeck_core::{AgentHub, Database, NodeService, Vault};
use veldeck_server::build_router;
use veldeck_server::state::{
    AppState, default_lan_http_url, ensure_initial_setup_key, load_or_create_server_identity,
    remove_initial_setup_key,
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DesktopRuntimeConfig {
    mode: &'static str,
    api_base_url: String,
    data_dir: String,
}

#[tauri::command]
fn get_runtime_config(
    state: tauri::State<'_, Arc<DesktopRuntimeConfig>>,
) -> DesktopRuntimeConfig {
    (**state).clone()
}

#[tauri::command]
fn open_data_dir(state: tauri::State<'_, Arc<DesktopRuntimeConfig>>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");

    cmd.arg(&state.data_dir)
        .spawn()
        .map_err(|e| format!("failed to open data directory: {e}"))?;
    Ok(())
}

#[tauri::command]
fn window_control(window: tauri::Window, action: String) -> Result<bool, String> {
    match action.as_str() {
        "minimize" => {
            window.minimize().map_err(|e| e.to_string())?;
            Ok(false)
        }
        "toggle_maximize" => {
            if window.is_maximized().map_err(|e| e.to_string())? {
                window.unmaximize().map_err(|e| e.to_string())?;
                Ok(false)
            } else {
                window.maximize().map_err(|e| e.to_string())?;
                Ok(true)
            }
        }
        "is_maximized" => window.is_maximized().map_err(|e| e.to_string()),
        "hide" => {
            window.hide().map_err(|e| e.to_string())?;
            Ok(false)
        }
        "show" => {
            window.show().map_err(|e| e.to_string())?;
            let _ = window.set_focus();
            Ok(true)
        }
        "close" => {
            window.close().map_err(|e| e.to_string())?;
            Ok(false)
        }
        "start_dragging" => {
            window.start_dragging().map_err(|e| e.to_string())?;
            Ok(false)
        }
        _ => Err(format!("unknown window action: {action}")),
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn default_uninstall_dirs() -> (PathBuf, PathBuf) {
    #[cfg(target_os = "windows")]
    {
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("dev.veldeck.desktop");
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("dev.veldeck.desktop");
        (roaming, local)
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let roaming = home
            .join("Library")
            .join("Application Support")
            .join("dev.veldeck.desktop");
        let local = home
            .join("Library")
            .join("Caches")
            .join("dev.veldeck.desktop");
        (roaming, local)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let roaming = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join("dev.veldeck.desktop");
        let local = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cache"))
            .join("dev.veldeck.desktop");
        (roaming, local)
    }
}

fn secure_delete_file(path: &Path) {
    if !path.exists() {
        return;
    }
    if let Ok(meta) = std::fs::metadata(path)
        && let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path)
    {
        let zeros = [0u8; 4096];
        let mut remaining = meta.len() as usize;
        while remaining > 0 {
            let chunk = remaining.min(zeros.len());
            if f.write_all(&zeros[..chunk]).is_err() {
                break;
            }
            remaining -= chunk;
        }
        let _ = f.sync_all();
    }
    let _ = std::fs::remove_file(path);
}

fn remove_dir_ignoring_missing(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed to remove {}: {e}", path.display())),
    }
}

fn run_uninstall_cleanup(
    mode: &str,
    roaming_override: Option<PathBuf>,
    local_override: Option<PathBuf>,
) -> Result<(), String> {
    let (def_roaming, def_local) = default_uninstall_dirs();
    let roaming_dir = roaming_override.unwrap_or(def_roaming);
    let local_dir = local_override.unwrap_or(def_local);

    match mode {
        "keep" => {
            let db_path = roaming_dir.join("veldeck.db");
            if db_path.exists() {
                tauri::async_runtime::block_on(async {
                    let db = Database::connect(&db_path)
                        .await
                        .map_err(|e| format!("open db for sanitize: {e}"))?;
                    db.sanitize_ephemeral_auth_for_uninstall()
                        .await
                        .map_err(|e| format!("sanitize db: {e}"))?;
                    Ok::<(), String>(())
                })?;
            }
            let _ = std::fs::remove_file(roaming_dir.join("initial_setup_key.txt"));
            remove_dir_ignoring_missing(&local_dir.join("EBWebView"))?;
            let _ = std::fs::remove_dir(&local_dir);
            Ok(())
        }
        "purge" => {
            secure_delete_file(&roaming_dir.join("master.key"));
            secure_delete_file(&roaming_dir.join("server_identity.key"));
            secure_delete_file(&roaming_dir.join("initial_setup_key.txt"));
            secure_delete_file(&roaming_dir.join("veldeck.db"));
            secure_delete_file(&roaming_dir.join("veldeck.db-wal"));
            secure_delete_file(&roaming_dir.join("veldeck.db-shm"));
            remove_dir_ignoring_missing(&roaming_dir)?;
            remove_dir_ignoring_missing(&local_dir)?;
            Ok(())
        }
        other => Err(format!("invalid cleanup mode '{other}', expected 'keep' or 'purge'")),
    }
}

fn maybe_handle_uninstall_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let mut mode: Option<String> = None;
    let mut roaming_dir: Option<PathBuf> = None;
    let mut local_dir: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--cleanup-on-uninstall" => {
                if let Some(val) = args.get(i + 1) {
                    mode = Some(val.clone());
                    i += 2;
                    continue;
                } else {
                    eprintln!("--cleanup-on-uninstall requires 'keep' or 'purge'");
                    return Some(2);
                }
            }
            "--roaming-dir" => {
                if let Some(val) = args.get(i + 1) {
                    roaming_dir = Some(PathBuf::from(val));
                    i += 2;
                    continue;
                }
            }
            "--local-dir" => {
                if let Some(val) = args.get(i + 1) {
                    local_dir = Some(PathBuf::from(val));
                    i += 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let mode = mode?;
    match run_uninstall_cleanup(&mode, roaming_dir, local_dir) {
        Ok(()) => Some(0),
        Err(e) => {
            eprintln!("uninstall cleanup failed: {e}");
            Some(1)
        }
    }
}

fn main() {
    if let Some(code) = maybe_handle_uninstall_cli() {
        std::process::exit(code);
    }
    tauri::Builder::default()
        .setup(|app| {
            let show_item = MenuItemBuilder::with_id("show", "显示主窗口").build(app)?;
            let hide_item = MenuItemBuilder::with_id("hide", "隐藏到托盘").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "退出 Veldeck").build(app)?;
            let tray_menu = MenuBuilder::new(app)
                .items(&[&show_item, &hide_item, &quit_item])
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("veldeck-tray")
                .tooltip("Veldeck — Rust Server Deck")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => show_main_window(app),
                    "hide" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.hide();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            let data_dir = app
                .path()
                .app_data_dir()
                .expect("resolve Tauri app data dir");
            std::fs::create_dir_all(&data_dir)?;
            let setup_key_path = data_dir.join("initial_setup_key.txt");

            let (api_base_url, handle) = tauri::async_runtime::block_on(async {
                let db = Database::connect(&data_dir.join("veldeck.db"))
                    .await
                    .expect("init local SQLite WAL database");
                let _ = db.mark_all_agents_offline().await;
                if !db
                    .has_real_admin()
                    .await
                    .expect("check admin initialization state")
                {
                    ensure_initial_setup_key(&setup_key_path)
                        .expect("persist initial setup key");
                } else {
                    remove_initial_setup_key(&setup_key_path);
                }

                let vault = Vault::load_or_create(&data_dir.join("master.key"))
                    .expect("init local credential vault");
                let server_identity =
                    load_or_create_server_identity(&data_dir.join("server_identity.key"))
                        .expect("init local server Ed25519 identity");

                let (listener, lan_reachable) = match TcpListener::bind("0.0.0.0:18080").await {
                    Ok(l) => (l, true),
                    Err(_) => match TcpListener::bind("0.0.0.0:0").await {
                        Ok(l) => (l, true),
                        Err(_) => (
                            TcpListener::bind("127.0.0.1:0")
                                .await
                                .expect("bind loopback port for embedded Axum server"),
                            false,
                        ),
                    },
                };
                let addr = listener.local_addr().expect("read local addr");
                let base_url = format!("http://127.0.0.1:{}", addr.port());
                let default_public_url = if lan_reachable {
                    default_lan_http_url(addr.port(), &base_url)
                } else {
                    base_url.clone()
                };

                let state = AppState {
                    nodes: NodeService::new(db, vault, AgentHub::new()),
                    server_identity,
                    public_url: default_public_url,
                    local_bearer_token: None,
                    desktop_local_mode: true,
                    secure_cookie: false,
                    backups_dir: data_dir.join("backups"),
                    setup_key_path,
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
                data_dir: data_dir.display().to_string(),
            });
            app.manage(cfg);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_runtime_config,
            open_data_dir,
            window_control
        ])
        .run(tauri::generate_context!())
        .expect("error while running Veldeck desktop application");
}
