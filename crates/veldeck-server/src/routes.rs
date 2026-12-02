use std::time::Duration;

use axum::Json;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use veldeck_core::CoreError;
use veldeck_core::models::{
    AuditLogEntry, CreateSshNodeInput, FileEntryDto, FileReadDto, HostMetricsDto, Node, User,
};
use veldeck_proto::v1::{
    MetricsSnapshot, MetricsSubscribeRequest, PtyFrame, PtyOpenRequest, PtyResize, StreamKind,
    pty_frame,
};
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::auth::{ApiError, AuthUser, SESSION_COOKIE_NAME};
use crate::state::AppState;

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

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Serialize)]
pub struct LoginResponse {
    pub user: User,
    pub expires_at: i64,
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
    let (token, expires_at) = state
        .nodes
        .db
        .create_session(&user.id, SESSION_TTL_SECS)
        .await?;

    let _ = state
        .nodes
        .db
        .record_audit(Some(&user.id), None, "auth.login", None, "ok", None)
        .await;

    let secure_attr = if state.secure_cookie { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={SESSION_TTL_SECS}{secure_attr}"
    );

    let mut resp = Json(LoginResponse { user, expires_at }).into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(SET_COOKIE, val);
    }
    Ok(resp)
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

#[derive(Deserialize)]
pub struct CreateEnrollTokenRequest {
    pub label: Option<String>,
    pub ttl_secs: Option<i64>,
    pub mode: Option<String>,
}

#[derive(Serialize)]
pub struct CreateEnrollTokenResponse {
    pub id: String,
    pub token: String,
    pub server_fingerprint: String,
    pub expires_at: i64,
    pub agent_wss_url: String,
    pub run_command: String,
}

pub async fn create_enroll_token(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateEnrollTokenRequest>,
) -> Result<(StatusCode, Json<CreateEnrollTokenResponse>), ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to create enrollment tokens".into(),
        )));
    }
    let mode = match req.mode.as_deref().unwrap_or("observer") {
        "observer" => "observer",
        "container" => "container",
        "full" => "full",
        other => {
            return Err(ApiError(CoreError::Validation(format!(
                "invalid mode '{other}'; expected observer, container, or full"
            ))));
        }
    };

    let fp = state.server_fingerprint();
    let created = state
        .nodes
        .db
        .create_enrollment_token(&auth.user.id, req.label, req.ttl_secs.unwrap_or(900), &fp)
        .await?;

    let wss_url = state.agent_wss_url();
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
            run_command,
        }),
    ))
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

async fn handle_metrics_ws(mut socket: WebSocket, state: AppState, node: Node, interval_ms: u32) {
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
        // SSH mode graceful fallback: periodic on-demand `/proc` exec while subscribed.
        let mut tick = tokio::time::interval(Duration::from_millis(u64::from(interval_ms)));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    match state.nodes.metrics_snapshot(&node.id).await {
                        Ok(dto) => {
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
