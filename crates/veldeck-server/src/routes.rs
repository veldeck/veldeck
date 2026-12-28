use std::time::Duration;

use axum::Json;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use veldeck_core::CoreError;
use veldeck_core::crypto::ct_eq_str;
use veldeck_core::models::{
    AuditLogEntry, CreateSshNodeInput, FileEntryDto, FileReadDto, HostMetricsDto,
    MetricsHistoryPointDto, Node, PanelSettingsDto, UpdateSshNodeInput, User,
};
use veldeck_core::ssh::CpuStatSample;
use veldeck_proto::v1::{
    MetricsSnapshot, MetricsSubscribeRequest, PtyFrame, PtyOpenRequest, PtyResize, StreamKind,
    pty_frame,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::auth::{ApiError, AuthUser, SESSION_COOKIE_NAME};
use crate::state::{
    AppState, ensure_initial_setup_key, read_initial_setup_key, remove_initial_setup_key,
};

const SESSION_TTL_SECS: i64 = 7 * 24 * 3600;

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub server_fingerprint: String,
    pub online_agents: usize,
}

pub async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        server_fingerprint: state.server_fingerprint(),
        online_agents: state.nodes.hub.online_count().await,
    })
}

#[derive(Serialize)]
pub struct SetupStatusResponse {
    pub initialized: bool,
    pub setup_key_path: Option<String>,
}

pub async fn setup_status(State(state): State<AppState>) -> Result<Json<SetupStatusResponse>, ApiError> {
    let initialized = state.nodes.db.has_real_admin().await?;
    if initialized {
        remove_initial_setup_key(&state.setup_key_path);
        return Ok(Json(SetupStatusResponse {
            initialized: true,
            setup_key_path: None,
        }));
    }

    ensure_initial_setup_key(&state.setup_key_path)?;
    Ok(Json(SetupStatusResponse {
        initialized: false,
        setup_key_path: Some(state.setup_key_path.display().to_string()),
    }))
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub setup_key: String,
    pub username: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Serialize)]
pub struct LoginResponse {
    pub user: User,
    pub expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

async fn issue_session_response(
    state: &AppState,
    user: User,
    audit_action: &str,
) -> Result<Response, ApiError> {
    let (token, expires_at) = state
        .nodes
        .db
        .create_session(&user.id, SESSION_TTL_SECS)
        .await?;

    let _ = state
        .nodes
        .db
        .record_audit(Some(&user.id), None, audit_action, None, "ok", None)
        .await;

    let secure_attr = if state.secure_cookie { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={SESSION_TTL_SECS}{secure_attr}"
    );

    let mut resp = Json(LoginResponse {
        user,
        expires_at,
        token: state.desktop_local_mode.then_some(token),
    })
    .into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(SET_COOKIE, val);
    }
    Ok(resp)
}

pub async fn complete_setup(
    State(state): State<AppState>,
    Json(req): Json<SetupRequest>,
) -> Result<Response, ApiError> {
    if state.nodes.db.has_real_admin().await? {
        return Err(ApiError(CoreError::Conflict(
            "Veldeck is already initialized".into(),
        )));
    }

    let expected = read_initial_setup_key(&state.setup_key_path)?.ok_or_else(|| {
        ApiError(CoreError::Unauthorized(
            "initialization key file not found".into(),
        ))
    })?;
    if !ct_eq_str(req.setup_key.trim(), &expected) {
        return Err(ApiError(CoreError::Unauthorized(
            "invalid initialization key".into(),
        )));
    }

    let user = state
        .nodes
        .db
        .create_initial_admin(&req.username, &req.password)
        .await?;
    remove_initial_setup_key(&state.setup_key_path);

    issue_session_response(&state, user, "auth.setup").await
}

pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let user = state
        .nodes
        .db
        .authenticate_user(req.username.trim(), &req.password)
        .await?;
    issue_session_response(&state, user, "auth.login").await
}

pub async fn logout(State(state): State<AppState>, auth: AuthUser) -> Result<Response, ApiError> {
    if let Some(tok) = auth.raw_session_token {
        state.nodes.db.revoke_session(&tok).await?;
    }
    let cookie = format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
    let mut resp = StatusCode::NO_CONTENT.into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(SET_COOKIE, val);
    }
    Ok(resp)
}

pub async fn me(auth: AuthUser) -> Json<User> {
    Json(auth.user)
}

#[derive(Deserialize)]
pub struct ListNodesQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct ListNodesResponse {
    pub items: Vec<Node>,
}

pub async fn list_nodes(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(q): Query<ListNodesQuery>,
) -> Result<Json<ListNodesResponse>, ApiError> {
    let items = state
        .nodes
        .db
        .list_nodes(q.status.as_deref(), q.limit.unwrap_or(50))
        .await?;
    Ok(Json(ListNodesResponse { items }))
}

pub async fn create_ssh_node(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<CreateSshNodeInput>,
) -> Result<(StatusCode, Json<Node>), ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to add SSH nodes".into(),
        )));
    }
    let node = state
        .nodes
        .db
        .create_ssh_node(&state.nodes.vault, input)
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node.id),
            "node.create_ssh",
            None,
            "ok",
            Some(&node.name),
        )
        .await;
    Ok((StatusCode::CREATED, Json(node)))
}

pub async fn update_ssh_node(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(input): Json<UpdateSshNodeInput>,
) -> Result<Json<Node>, ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to edit SSH nodes".into(),
        )));
    }
    let node = state
        .nodes
        .db
        .update_ssh_node(&state.nodes.vault, &node_id, input)
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node.id),
            "node.update_ssh",
            None,
            "ok",
            Some(&node.name),
        )
        .await;
    Ok(Json(node))
}

pub async fn delete_node(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to delete nodes".into(),
        )));
    }
    state.nodes.hub.kick(&node_id).await;
    state.nodes.db.delete_node(&node_id).await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "node.delete",
            None,
            "ok",
            None,
        )
        .await;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_public_base_url(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(CoreError::Validation(
            "public_url must be a valid http:// or https:// URL".into(),
        ));
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(CoreError::Validation(
            "public_url must start with http:// or https://".into(),
        ));
    }
    if trimmed.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '\'' | '"' | '`' | '$' | ';' | '|' | '&' | '\\' | '<' | '>')
    }) {
        return Err(CoreError::Validation(
            "public_url contains disallowed characters".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_safe_host_header(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return None;
    }
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')
    }) {
        return None;
    }
    Some(trimmed.to_string())
}

const SETTING_PANEL_PUBLIC_URL: &str = "panel.public_url";
const SETTING_AGENT_DOWNLOAD_BASE: &str = "panel.agent_download_base";

async fn resolve_effective_public_url(
    state: &AppState,
    headers: &HeaderMap,
    override_url: Option<&str>,
) -> Result<String, CoreError> {
    if let Some(raw) = override_url.map(str::trim).filter(|s| !s.is_empty()) {
        return validate_public_base_url(raw);
    }
    if let Ok(Some(saved)) = state.nodes.db.get_setting(SETTING_PANEL_PUBLIC_URL).await
        && let Ok(valid) = validate_public_base_url(&saved)
    {
        return Ok(valid);
    }
    let configured = state.public_url.trim().trim_end_matches('/');
    if AppState::is_loopback_or_wildcard_url(configured) && !state.desktop_local_mode
        && let Some(host_val) = headers.get(header::HOST).and_then(|v| v.to_str().ok())
        && let Some(safe_host) = validate_safe_host_header(host_val)
    {
        let proto = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|p| *p == "https" || *p == "http")
            .unwrap_or("http");
        let candidate = format!("{proto}://{safe_host}");
        if !AppState::is_loopback_or_wildcard_url(&candidate) {
            return Ok(candidate);
        }
    }
    Ok(configured.to_string())
}

async fn resolve_agent_download_base(state: &AppState) -> String {
    if let Ok(Some(saved)) = state.nodes.db.get_setting(SETTING_AGENT_DOWNLOAD_BASE).await
        && let Ok(valid) = validate_public_base_url(&saved)
    {
        return valid;
    }
    std::env::var("VELDECK_AGENT_DOWNLOAD_BASE")
        .ok()
        .and_then(|s| validate_public_base_url(&s).ok())
        .unwrap_or_default()
}

pub async fn get_panel_settings(
    State(state): State<AppState>,
    _auth: AuthUser,
    headers: HeaderMap,
) -> Result<Json<PanelSettingsDto>, ApiError> {
    let saved_public_url = state
        .nodes
        .db
        .get_setting(SETTING_PANEL_PUBLIC_URL)
        .await?
        .unwrap_or_default();
    let effective_public_url = resolve_effective_public_url(&state, &headers, None).await?;
    let agent_download_base = resolve_agent_download_base(&state).await;
    Ok(Json(PanelSettingsDto {
        public_url: saved_public_url,
        detected_default_url: state.public_url.trim().trim_end_matches('/').to_string(),
        effective_public_url,
        agent_download_base,
        bundled_agent_arches: state.bundled_agent_arches(),
    }))
}

#[derive(Deserialize)]
pub struct UpdatePanelSettingsRequest {
    pub public_url: Option<String>,
    pub agent_download_base: Option<String>,
}

pub async fn update_panel_settings(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<UpdatePanelSettingsRequest>,
) -> Result<Json<PanelSettingsDto>, ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to update panel settings".into(),
        )));
    }

    if let Some(raw) = req.public_url {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            state
                .nodes
                .db
                .delete_setting(SETTING_PANEL_PUBLIC_URL)
                .await?;
        } else {
            let valid = validate_public_base_url(trimmed)?;
            state
                .nodes
                .db
                .set_setting(SETTING_PANEL_PUBLIC_URL, &valid)
                .await?;
        }
    }

    if let Some(raw_mirror) = req.agent_download_base {
        let trimmed = raw_mirror.trim();
        if trimmed.is_empty() {
            state
                .nodes
                .db
                .delete_setting(SETTING_AGENT_DOWNLOAD_BASE)
                .await?;
        } else {
            let valid = validate_public_base_url(trimmed)?;
            state
                .nodes
                .db
                .set_setting(SETTING_AGENT_DOWNLOAD_BASE, &valid)
                .await?;
        }
    }

    let saved_public_url = state
        .nodes
        .db
        .get_setting(SETTING_PANEL_PUBLIC_URL)
        .await?
        .unwrap_or_default();
    let effective_public_url = resolve_effective_public_url(&state, &headers, None).await?;
    let agent_download_base = resolve_agent_download_base(&state).await;

    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            None,
            "panel.settings_update",
            Some(&effective_public_url),
            "ok",
            None,
        )
        .await;

    Ok(Json(PanelSettingsDto {
        public_url: saved_public_url,
        detected_default_url: state.public_url.trim().trim_end_matches('/').to_string(),
        effective_public_url,
        agent_download_base,
        bundled_agent_arches: state.bundled_agent_arches(),
    }))
}

fn normalize_agent_mode(raw: Option<&str>) -> Result<&'static str, CoreError> {
    match raw.unwrap_or("observer").trim() {
        "observer" => Ok("observer"),
        "container" => Ok("container"),
        "full" => Ok("full"),
        other => Err(CoreError::Validation(format!(
            "invalid mode '{other}'; expected observer, container, or full"
        ))),
    }
}

#[derive(Deserialize)]
pub struct CreateEnrollTokenRequest {
    pub label: Option<String>,
    pub ttl_secs: Option<i64>,
    pub mode: Option<String>,
    pub public_url: Option<String>,
    pub save_public_url: Option<bool>,
}

#[derive(Serialize)]
pub struct CreateEnrollTokenResponse {
    pub id: String,
    pub token: String,
    pub server_fingerprint: String,
    pub expires_at: i64,
    pub agent_wss_url: String,
    pub effective_public_url: String,
    pub is_loopback_url: bool,
    pub install_script_url: String,
    pub install_command: String,
    pub uninstall_command: String,
    pub run_command: String,
}

pub async fn create_enroll_token(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<CreateEnrollTokenRequest>,
) -> Result<(StatusCode, Json<CreateEnrollTokenResponse>), ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to create enrollment tokens".into(),
        )));
    }
    let mode = normalize_agent_mode(req.mode.as_deref())?;
    let effective_public_url =
        resolve_effective_public_url(&state, &headers, req.public_url.as_deref()).await?;
    if req.save_public_url.unwrap_or(false)
        && req
            .public_url
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty())
    {
        let _ = state
            .nodes
            .db
            .set_setting(SETTING_PANEL_PUBLIC_URL, &effective_public_url)
            .await;
    }
    let is_loopback_url = AppState::is_loopback_or_wildcard_url(&effective_public_url);

    let fp = state.server_fingerprint();
    let created = state
        .nodes
        .db
        .create_enrollment_token(&auth.user.id, req.label, req.ttl_secs.unwrap_or(900), &fp)
        .await?;

    let wss_url = AppState::derive_ws_url(&effective_public_url);
    let has_explicit_public_url = req
        .public_url
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let install_script_url = if has_explicit_public_url {
        let encoded = effective_public_url
            .replace('%', "%25")
            .replace(':', "%3A")
            .replace('/', "%2F");
        format!(
            "{effective_public_url}/agent/v1/install.sh?token={}&mode={mode}&public_url={encoded}",
            created.token
        )
    } else {
        format!(
            "{effective_public_url}/agent/v1/install.sh?token={}&mode={mode}",
            created.token
        )
    };
    let install_command = format!("curl -fsSL '{install_script_url}' | sudo bash");
    let uninstall_command = "sudo systemctl disable --now veldeck-agent 2>/dev/null || true; sudo rm -rf /etc/systemd/system/veldeck-agent.service /etc/veldeck-agent.env /opt/veldeck /var/lib/veldeck-agent && sudo systemctl daemon-reload 2>/dev/null || true".to_string();
    let run_command = format!(
        "veldeck-agent --server {wss_url} --server-fingerprint {} --enroll-token {} --mode {mode}",
        created.server_fingerprint, created.token
    );

    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            None,
            "enroll_token.create",
            None,
            "ok",
            Some(&format!("mode={mode}")),
        )
        .await;

    Ok((
        StatusCode::CREATED,
        Json(CreateEnrollTokenResponse {
            id: created.id,
            token: created.token,
            server_fingerprint: created.server_fingerprint,
            expires_at: created.expires_at,
            agent_wss_url: wss_url,
            effective_public_url,
            is_loopback_url,
            install_script_url,
            install_command,
            uninstall_command,
            run_command,
        }),
    ))
}

#[derive(Deserialize)]
pub struct AgentInstallQuery {
    pub token: String,
    pub mode: Option<String>,
    pub public_url: Option<String>,
}

pub async fn agent_install_script(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AgentInstallQuery>,
) -> Result<Response, ApiError> {
    let mode = normalize_agent_mode(q.mode.as_deref())?;
    let active = state
        .nodes
        .db
        .verify_enrollment_token_active(&q.token)
        .await?;
    if !active {
        return Ok((
            StatusCode::UNAUTHORIZED,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/x-shellscript; charset=utf-8"),
            )],
            "#!/usr/bin/env bash\necho 'Error: Veldeck enrollment token is invalid, expired, or already consumed.' >&2\nexit 1\n",
        )
            .into_response());
    }

    let token = q.token.trim();
    if !token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ApiError(CoreError::Validation(
            "invalid enrollment token format".into(),
        )));
    }

    let http_base = resolve_effective_public_url(&state, &headers, q.public_url.as_deref()).await?;
    let wss_url = AppState::derive_ws_url(&http_base);
    let fp = state.server_fingerprint();
    let download_base = resolve_agent_download_base(&state).await;

    let script = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
  echo "Error: Please run this installer as root (e.g. curl -fsSL ... | sudo bash)." >&2
  exit 1
fi

UNAME_S="$(uname -s)"
if [ "$UNAME_S" != "Linux" ]; then
  echo "Error: veldeck-agent currently targets Linux hosts (detected: $UNAME_S)." >&2
  exit 1
fi

RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
  x86_64|amd64) ARCH="amd64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *)
    echo "Error: Unsupported CPU architecture: $RAW_ARCH" >&2
    exit 1
    ;;
esac

if ! command -v curl >/dev/null 2>&1; then
  echo "Error: curl is required on the target host." >&2
  exit 1
fi

INSTALL_DIR="/opt/veldeck/current"
BIN_PATH="$INSTALL_DIR/veldeck-agent"
TMP_BIN="$BIN_PATH.tmp"
DATA_DIR="/var/lib/veldeck-agent"
ENV_FILE="/etc/veldeck-agent.env"
SERVICE_FILE="/etc/systemd/system/veldeck-agent.service"

SERVER_HTTP='{http_base}'
SERVER_WSS='{wss_url}'
SERVER_FP='{fp}'
ENROLL_TOKEN='{token}'
CAP_MODE='{mode}'
MIRROR_BASE='{download_base}'

mkdir -p "$INSTALL_DIR" "$DATA_DIR"
chmod 700 "$DATA_DIR"

echo "[veldeck] Installing veldeck-agent (arch=$ARCH, mode=$CAP_MODE)..."

DOWNLOADED=0
if [ -n "${{VELDECK_AGENT_BIN_URL:-}}" ]; then
  echo "[veldeck] Downloading agent binary from VELDECK_AGENT_BIN_URL..."
  curl -fsSL "$VELDECK_AGENT_BIN_URL" -o "$TMP_BIN" && DOWNLOADED=1
fi

if [ "$DOWNLOADED" -eq 0 ]; then
  SAME_ORIGIN_URL="${{SERVER_HTTP}}/agent/v1/binary/${{ARCH}}?token=${{ENROLL_TOKEN}}"
  if curl -fsSL "$SAME_ORIGIN_URL" -o "$TMP_BIN" 2>/dev/null; then
    DOWNLOADED=1
  elif [ -n "$MIRROR_BASE" ] && curl -fsSL "${{MIRROR_BASE}}/veldeck-agent-linux-${{ARCH}}" -o "$TMP_BIN" 2>/dev/null; then
    DOWNLOADED=1
  fi
fi

if [ "$DOWNLOADED" -eq 0 ] || [ ! -s "$TMP_BIN" ]; then
  rm -f "$TMP_BIN"
  echo "" >&2
  echo "Error: Could not download veldeck-agent-linux-$ARCH from $SERVER_HTTP." >&2
  echo "Hint: Ensure veldeck-agent-linux-$ARCH is bundled on the Veldeck control plane (agents/ directory or Docker image)," >&2
  echo "      or re-run with VELDECK_AGENT_BIN_URL=<direct-binary-url>." >&2
  exit 1
fi

chmod 0755 "$TMP_BIN"
if ! "$TMP_BIN" --version >/dev/null 2>&1; then
  rm -f "$TMP_BIN"
  echo "Error: Downloaded binary failed --version sanity check." >&2
  exit 1
fi
mv -f "$TMP_BIN" "$BIN_PATH"

umask 077
cat > "$ENV_FILE" <<EOF
VELDECK_SERVER=$SERVER_WSS
VELDECK_SERVER_FINGERPRINT=$SERVER_FP
VELDECK_ENROLL_TOKEN=$ENROLL_TOKEN
VELDECK_MODE=$CAP_MODE
VELDECK_KEY_FILE=$DATA_DIR/identity.key
EOF
chmod 600 "$ENV_FILE"

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  cat > "$SERVICE_FILE" <<'EOF'
[Unit]
Description=Veldeck Reverse-Tunnel Agent
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
EnvironmentFile=/etc/veldeck-agent.env
RuntimeDirectory=veldeck-agent
Environment=VELDECK_HEALTH_MARKER=/run/veldeck-agent/healthy
ExecStart=/opt/veldeck/current/veldeck-agent
Restart=always
RestartSec=3
NoNewPrivileges=true
ProtectSystem=full
PrivateTmp=true

[Install]
WantedBy=multi-user.target
EOF
  systemctl daemon-reload
  systemctl enable --now veldeck-agent
  systemctl restart veldeck-agent
  sleep 2
  echo "[veldeck] Service status: $(systemctl is-active veldeck-agent || true)"
  systemctl status veldeck-agent --no-pager -n 10 || true
else
  echo "[veldeck] systemd not detected; starting veldeck-agent in background via nohup..."
  set -a
  . "$ENV_FILE"
  set +a
  nohup "$BIN_PATH" >/var/log/veldeck-agent.log 2>&1 &
  sleep 2
  echo "[veldeck] Started veldeck-agent (logs: /var/log/veldeck-agent.log)"
fi

echo "[veldeck] Installation & enrollment setup complete."
"#
    );

    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/x-shellscript; charset=utf-8"),
        )],
        script,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct AgentBinaryQuery {
    pub token: String,
}

pub async fn download_agent_binary(
    State(state): State<AppState>,
    Path(arch): Path<String>,
    Query(q): Query<AgentBinaryQuery>,
) -> Result<Response, ApiError> {
    let clean_arch = match arch.trim() {
        "amd64" => "amd64",
        "arm64" => "arm64",
        other => {
            return Err(ApiError(CoreError::Validation(format!(
                "unsupported agent architecture '{other}'; expected amd64 or arm64"
            ))));
        }
    };
    let active = state
        .nodes
        .db
        .verify_enrollment_token_active(&q.token)
        .await?;
    if !active {
        return Err(ApiError(CoreError::Unauthorized(
            "enrollment token is invalid, expired, or already consumed".into(),
        )));
    }

    let bin_path = state.resolve_agent_binary(clean_arch).ok_or_else(|| {
        ApiError(CoreError::NotFound(format!(
            "veldeck-agent-linux-{clean_arch} is not bundled on the control plane"
        )))
    })?;

    let bytes = tokio::fs::read(&bin_path)
        .await
        .map_err(|e| ApiError(CoreError::Io(e)))?;
    let disp = format!("attachment; filename=\"veldeck-agent-linux-{clean_arch}\"");

    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(val) = HeaderValue::from_str(&disp) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
    }
    Ok(resp)
}

pub async fn node_metrics(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<HostMetricsDto>, ApiError> {
    let snap = state.nodes.metrics_snapshot(&node_id).await?;
    Ok(Json(snap))
}

#[derive(Deserialize)]
pub struct MetricsStreamQuery {
    pub interval_ms: Option<u32>,
}

pub async fn node_metrics_stream(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<MetricsStreamQuery>,
) -> Result<Response, ApiError> {
    let node = state.nodes.db.get_node(&node_id).await?;
    let interval_ms = q.interval_ms.unwrap_or(2000).clamp(1000, 30_000);
    Ok(ws.on_upgrade(move |socket| handle_metrics_ws(socket, state, node, interval_ms)))
}

async fn maybe_persist_metric_sample(
    state: &AppState,
    node_id: &str,
    dto: &HostMetricsDto,
    prev_counters: &mut Option<(i64, u64, u64, u64, u64)>,
    last_persisted_ms: &mut i64,
    persist_count: &mut u64,
) {
    let mut net_rx_bps = 0.0;
    let mut net_tx_bps = 0.0;
    let mut disk_read_bps = 0.0;
    let mut disk_write_bps = 0.0;

    if let Some((prev_ts, prev_rx, prev_tx, prev_dr, prev_dw)) = *prev_counters
        && dto.timestamp_unix_ms > prev_ts
    {
        let dt_sec = (dto.timestamp_unix_ms - prev_ts) as f64 / 1000.0;
        if dt_sec > 0.0 {
            net_rx_bps = dto.net_rx_bytes.saturating_sub(prev_rx) as f64 / dt_sec;
            net_tx_bps = dto.net_tx_bytes.saturating_sub(prev_tx) as f64 / dt_sec;
            disk_read_bps = dto.disk_read_bytes.saturating_sub(prev_dr) as f64 / dt_sec;
            disk_write_bps = dto.disk_write_bytes.saturating_sub(prev_dw) as f64 / dt_sec;
        }
    }
    *prev_counters = Some((
        dto.timestamp_unix_ms,
        dto.net_rx_bytes,
        dto.net_tx_bytes,
        dto.disk_read_bytes,
        dto.disk_write_bytes,
    ));

    if dto.timestamp_unix_ms.saturating_sub(*last_persisted_ms) < 15_000 {
        return;
    }

    let mem_pct = if dto.memory_total_bytes > 0 {
        ((dto.memory_used_bytes as f64 / dto.memory_total_bytes as f64) * 100.0) as f32
    } else {
        0.0
    };
    let pt = MetricsHistoryPointDto {
        ts_ms: dto.timestamp_unix_ms,
        cpu_pct: dto.cpu_usage_percent,
        cpu_iowait_pct: dto.cpu_iowait_percent,
        mem_pct,
        mem_used_bytes: dto.memory_used_bytes,
        mem_total_bytes: dto.memory_total_bytes,
        load_1m: dto.load_avg_1m,
        net_rx_bps,
        net_tx_bps,
        disk_read_bps,
        disk_write_bps,
        tcp_established: dto.tcp_established,
    };

    if state.nodes.db.insert_metrics_history(node_id, &pt).await.is_ok() {
        *last_persisted_ms = dto.timestamp_unix_ms;
        *persist_count = persist_count.saturating_add(1);
        if *persist_count % 40 == 0 {
            let cutoff_ms = dto.timestamp_unix_ms.saturating_sub(7 * 86_400_000);
            let _ = state.nodes.db.prune_metrics_history_older_than(cutoff_ms).await;
        }
    }
}

async fn handle_metrics_ws(mut socket: WebSocket, state: AppState, node: Node, interval_ms: u32) {
    let mut prev_counters: Option<(i64, u64, u64, u64, u64)> = None;
    let mut last_persisted_ms = 0i64;
    let mut persist_count = 0u64;

    if node.transport_mode == "agent" {
        let Ok(mut stream) = state
            .nodes
            .open_agent_stream(&node.id, StreamKind::Metrics, "metrics-sub")
            .await
        else {
            let _ = socket.send(Message::Close(None)).await;
            return;
        };
        if write_proto_frame(&mut stream, &MetricsSubscribeRequest { interval_ms })
            .await
            .is_err()
        {
            return;
        }
        loop {
            tokio::select! {
                snap = read_proto_frame::<_, MetricsSnapshot>(&mut stream) => {
                    match snap {
                        Ok(s) => {
                            let dto: HostMetricsDto = s.into();
                            maybe_persist_metric_sample(
                                &state,
                                &node.id,
                                &dto,
                                &mut prev_counters,
                                &mut last_persisted_ms,
                                &mut persist_count,
                            ).await;
                            if let Ok(json) = serde_json::to_string(&dto)
                                && socket.send(Message::Text(json.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                client_msg = socket.recv() => {
                    if matches!(client_msg, None | Some(Ok(Message::Close(_))) | Some(Err(_))) {
                        break;
                    }
                }
            }
        }
    } else {
        // SSH mode: reuse one persistent SSH connection for the duration of the stream
        // and carry forward `/proc/stat` totals to avoid sleeping between ticks.
        let mut conn = match state.nodes.connect_ssh(&node.id).await {
            Ok(c) => c,
            Err(_) => {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
        };
        let mut prev_cpu: Option<CpuStatSample> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(u64::from(interval_ms)));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let sample = match conn.metrics_snapshot_with_prev(prev_cpu).await {
                        Ok(res) => Ok(res),
                        Err(_) => {
                            // Single transparent reconnect if the SSH channel/session dropped.
                            if let Ok(reconnected) = state.nodes.connect_ssh(&node.id).await {
                                conn = reconnected;
                                conn.metrics_snapshot_with_prev(prev_cpu).await
                            } else {
                                break;
                            }
                        }
                    };
                    match sample {
                        Ok((dto, next_cpu)) => {
                            prev_cpu = next_cpu;
                            maybe_persist_metric_sample(
                                &state,
                                &node.id,
                                &dto,
                                &mut prev_counters,
                                &mut last_persisted_ms,
                                &mut persist_count,
                            ).await;
                            if let Ok(json) = serde_json::to_string(&dto)
                                && socket.send(Message::Text(json.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                client_msg = socket.recv() => {
                    if matches!(client_msg, None | Some(Ok(Message::Close(_))) | Some(Err(_))) {
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
pub struct PtyQuery {
    pub cols: Option<u32>,
    pub rows: Option<u32>,
    pub shell: Option<String>,
}

#[derive(Deserialize)]
struct WsPtyControlMsg {
    #[serde(rename = "type")]
    msg_type: String,
    cols: Option<u32>,
    rows: Option<u32>,
}

pub async fn node_pty_ws(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<PtyQuery>,
) -> Result<Response, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required for PTY".into(),
        )));
    }
    let node = state.nodes.db.get_node(&node_id).await?;
    let cols = q.cols.unwrap_or(100).clamp(20, 500);
    let rows = q.rows.unwrap_or(30).clamp(5, 200);
    let shell = q.shell.unwrap_or_default();

    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node.id),
            "pty.open",
            None,
            "ok",
            Some(&format!("{cols}x{rows}")),
        )
        .await;

    Ok(ws.on_upgrade(move |socket| handle_pty_ws(socket, state, node, cols, rows, shell)))
}

async fn handle_pty_ws(
    socket: WebSocket,
    state: AppState,
    node: Node,
    cols: u32,
    rows: u32,
    shell: String,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();

    if node.transport_mode == "agent" {
        let mut stream = match state
            .nodes
            .open_agent_stream(&node.id, StreamKind::Pty, "pty-web")
            .await
        {
            Ok(s) => s,
            Err(e) => {
                let err_json = serde_json::json!({
                    "type": "error",
                    "code": e.api_code(),
                    "message": e.public_message()
                })
                .to_string();
                let _ = ws_tx.send(Message::Text(err_json.into())).await;
                let _ = ws_tx.send(Message::Close(None)).await;
                return;
            }
        };

        if write_proto_frame(&mut stream, &PtyOpenRequest { cols, rows, shell })
            .await
            .is_err()
        {
            return;
        }

        let (mut pty_rx, mut pty_tx) = futures::AsyncReadExt::split(stream);
        loop {
            tokio::select! {
                frame = read_proto_frame::<_, PtyFrame>(&mut pty_rx) => {
                    match frame {
                        Ok(PtyFrame { payload: Some(pty_frame::Payload::Data(bytes)) }) => {
                            if ws_tx.send(Message::Binary(Bytes::from(bytes))).await.is_err() {
                                break;
                            }
                        }
                        Ok(PtyFrame { payload: Some(pty_frame::Payload::ExitCode(code)) }) => {
                            let msg = serde_json::json!({"type": "exit", "code": code}).to_string();
                            let _ = ws_tx.send(Message::Text(msg.into())).await;
                            let _ = ws_tx.send(Message::Close(None)).await;
                            break;
                        }
                        Ok(PtyFrame { payload: Some(pty_frame::Payload::Error(err)) }) => {
                            let msg = serde_json::json!({
                                "type": "error",
                                "code": err.code,
                                "message": err.message
                            }).to_string();
                            let _ = ws_tx.send(Message::Text(msg.into())).await;
                            let _ = ws_tx.send(Message::Close(None)).await;
                            break;
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
                ws_msg = ws_rx.next() => {
                    match ws_msg {
                        Some(Ok(Message::Binary(data))) => {
                            let frame = PtyFrame {
                                payload: Some(pty_frame::Payload::Data(data.to_vec())),
                            };
                            if write_proto_frame(&mut pty_tx, &frame).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Text(txt))) => {
                            if let Ok(ctrl) = serde_json::from_str::<WsPtyControlMsg>(txt.as_str())
                                && ctrl.msg_type == "resize"
                            {
                                let frame = PtyFrame {
                                    payload: Some(pty_frame::Payload::Resize(PtyResize {
                                        cols: ctrl.cols.unwrap_or(cols),
                                        rows: ctrl.rows.unwrap_or(rows),
                                    })),
                                };
                                if write_proto_frame(&mut pty_tx, &frame).await.is_err() {
                                    break;
                                }
                            } else {
                                let frame = PtyFrame {
                                    payload: Some(pty_frame::Payload::Data(txt.as_bytes().to_vec())),
                                };
                                if write_proto_frame(&mut pty_tx, &frame).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                        _ => {}
                    }
                }
            }
        }
    } else {
        // SSH interactive PTY
        let ssh = match state.nodes.connect_ssh_for_node(&node).await {
            Ok(c) => c,
            Err(e) => {
                let msg = serde_json::json!({
                    "type": "error",
                    "code": e.api_code(),
                    "message": e.public_message()
                })
                .to_string();
                let _ = ws_tx.send(Message::Text(msg.into())).await;
                return;
            }
        };
        let mut channel = match ssh.open_pty_channel(cols, rows).await {
            Ok(c) => c,
            Err(e) => {
                let msg = serde_json::json!({
                    "type": "error",
                    "code": e.api_code(),
                    "message": e.public_message()
                })
                .to_string();
                let _ = ws_tx.send(Message::Text(msg.into())).await;
                return;
            }
        };

        loop {
            tokio::select! {
                ssh_msg = channel.wait() => {
                    match ssh_msg {
                        Some(veldeck_core::SshChannelMsg::Data { data }) => {
                            if ws_tx.send(Message::Binary(Bytes::copy_from_slice(&data))).await.is_err() {
                                break;
                            }
                        }
                        Some(veldeck_core::SshChannelMsg::ExitStatus { exit_status }) => {
                            let msg = serde_json::json!({"type": "exit", "code": exit_status}).to_string();
                            let _ = ws_tx.send(Message::Text(msg.into())).await;
                            break;
                        }
                        Some(veldeck_core::SshChannelMsg::Eof | veldeck_core::SshChannelMsg::Close) | None => break,
                        _ => {}
                    }
                }
                ws_msg = ws_rx.next() => {
                    match ws_msg {
                        Some(Ok(Message::Binary(data))) => {
                            if channel.data(&data[..]).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Text(txt))) => {
                            if let Ok(ctrl) = serde_json::from_str::<WsPtyControlMsg>(txt.as_str())
                                && ctrl.msg_type == "resize"
                            {
                                let _ = channel.window_change(
                                    ctrl.cols.unwrap_or(cols),
                                    ctrl.rows.unwrap_or(rows),
                                    0,
                                    0,
                                ).await;
                            } else if channel.data(txt.as_bytes()).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                        _ => {}
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
pub struct FilesQuery {
    pub path: String,
    pub op: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum FilesGetResponse {
    List {
        path: String,
        entries: Vec<FileEntryDto>,
    },
    Read {
        path: String,
        file: FileReadDto,
    },
}

pub async fn get_files(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<FilesQuery>,
) -> Result<Json<FilesGetResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    if q.path.trim().is_empty() {
        return Err(ApiError(CoreError::Validation(
            "path query parameter is required".into(),
        )));
    }

    match q.op.as_deref().unwrap_or("list") {
        "list" => {
            let entries = state.nodes.list_files(&node_id, &q.path).await?;
            Ok(Json(FilesGetResponse::List {
                path: q.path,
                entries,
            }))
        }
        "read" => {
            let file = state.nodes.read_file(&node_id, &q.path).await?;
            Ok(Json(FilesGetResponse::Read { path: q.path, file }))
        }
        other => Err(ApiError(CoreError::Validation(format!(
            "invalid op '{other}'; expected list or read"
        )))),
    }
}

#[derive(Deserialize)]
pub struct WriteFileRequest {
    pub path: String,
    pub content: String,
    pub expected_sha256: Option<String>,
}

#[derive(Serialize)]
pub struct WriteFileResponse {
    pub path: String,
    pub new_sha256: String,
}

pub async fn put_file(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<WriteFileRequest>,
) -> Result<Json<WriteFileResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    if req.path.trim().is_empty() {
        return Err(ApiError(CoreError::Validation("path is required".into())));
    }

    let expected = req.expected_sha256.unwrap_or_default();
    let res = state
        .nodes
        .write_file(&node_id, &req.path, &req.content, &expected)
        .await;

    match res {
        Ok(new_sha256) => {
            let _ = state
                .nodes
                .db
                .record_audit(
                    Some(&auth.user.id),
                    Some(&node_id),
                    "file.write",
                    Some(&req.path),
                    "ok",
                    None,
                )
                .await;
            Ok(Json(WriteFileResponse {
                path: req.path,
                new_sha256,
            }))
        }
        Err(e) => {
            let result_label = if matches!(e, CoreError::CapabilityDenied(_)) {
                "denied"
            } else {
                "error"
            };
            let _ = state
                .nodes
                .db
                .record_audit(
                    Some(&auth.user.id),
                    Some(&node_id),
                    "file.write",
                    Some(&req.path),
                    result_label,
                    Some(&e.public_message()),
                )
                .await;
            Err(ApiError(e))
        }
    }
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub node_id: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct AuditListResponse {
    pub items: Vec<AuditLogEntry>,
}

pub async fn list_audit_logs(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<AuditQuery>,
) -> Result<Json<AuditListResponse>, ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to view audit logs".into(),
        )));
    }
    let items = state
        .nodes
        .db
        .list_audit_logs(q.node_id.as_deref(), q.limit.unwrap_or(50))
        .await?;
    Ok(Json(AuditListResponse { items }))
}
