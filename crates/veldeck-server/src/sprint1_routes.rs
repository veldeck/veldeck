use axum::Json;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use veldeck_core::models::{
    AsyncTaskDto, CreateDockerContainerInput, DockerContainerDetailDto, DockerDaemonConfigDto,
    DockerNetworkDto, DockerVolumeDto, HostOverviewDto, MetricsHistoryPointDto,
    UpdateDockerDaemonConfigInput,
};
use veldeck_core::ssh::{validate_docker_id, validate_image_ref};
use veldeck_core::{CoreError, SshChannelMsg, TaskStreamEvent};

use crate::auth::{ApiError, AuthUser};
use crate::state::AppState;

// --- Persistent Async Tasks ---

#[derive(Deserialize)]
pub struct ListTasksQuery {
    pub node_id: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct ListTasksResponse {
    pub items: Vec<AsyncTaskDto>,
}

pub async fn list_tasks(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(q): Query<ListTasksQuery>,
) -> Result<Json<ListTasksResponse>, ApiError> {
    let items = state
        .nodes
        .tasks
        .list_tasks(q.node_id.as_deref(), q.limit.unwrap_or(60))
        .await?;
    Ok(Json(ListTasksResponse { items }))
}

pub async fn get_task(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(task_id): Path<String>,
) -> Result<Json<AsyncTaskDto>, ApiError> {
    let task = state.nodes.tasks.get_task(&task_id).await?;
    Ok(Json(task))
}

pub async fn stream_task_ws(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(task_id): Path<String>,
) -> Result<Response, ApiError> {
    let (snapshot, rx) = state.nodes.tasks.subscribe(&task_id).await?;
    Ok(ws.on_upgrade(move |socket| handle_task_stream_ws(socket, snapshot, rx)))
}

async fn handle_task_stream_ws(
    mut socket: WebSocket,
    snapshot: AsyncTaskDto,
    mut rx: Option<tokio::sync::broadcast::Receiver<TaskStreamEvent>>,
) {
    let snap_ev = TaskStreamEvent::Snapshot {
        task: snapshot.clone(),
    };
    if let Ok(txt) = serde_json::to_string(&snap_ev)
        && socket.send(Message::Text(txt.into())).await.is_err()
    {
        return;
    }

    let Some(mut rx) = rx.take() else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };

    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(item) => {
                        let is_done = matches!(item, TaskStreamEvent::Done { .. });
                        if let Ok(txt) = serde_json::to_string(&item)
                            && socket.send(Message::Text(txt.into())).await.is_err()
                        {
                            break;
                        }
                        if is_done {
                            let _ = socket.send(Message::Close(None)).await;
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => {
                        let _ = socket.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
            ws_msg = socket.recv() => {
                if matches!(ws_msg, None | Some(Ok(Message::Close(_))) | Some(Err(_))) {
                    break;
                }
            }
        }
    }
}

// --- Docker Container Inspect, Create & Live Follow Logs ---

#[derive(Serialize)]
pub struct TaskAcceptedResponse {
    pub task_id: String,
    pub task: AsyncTaskDto,
}

pub async fn inspect_docker_container(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path((node_id, cid)): Path<(String, String)>,
) -> Result<Json<DockerContainerDetailDto>, ApiError> {
    let detail = state.nodes.inspect_docker_container(&node_id, &cid).await?;
    Ok(Json(detail))
}

pub async fn create_docker_container(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CreateDockerContainerInput>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let _ = state.nodes.db.get_node(&node_id).await?;
    state.nodes.validate_create_container_input(&req).await?;

    let target = if req.name.trim().is_empty() {
        req.image.trim().to_string()
    } else {
        format!("{} ({})", req.name.trim(), req.image.trim())
    };
    let title = format!("Create container {}", req.name.trim());
    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "docker",
            &title,
            Some(&target),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    let target_bg = target.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.create_docker_container_streaming(&req, |chunk| {
                let tasks = tasks.clone();
                let tid = task_id.clone();
                async move {
                    let _ = tasks.append_log(&tid, &chunk).await;
                }
            })
            .await
        }
        .await;

        match res {
            Ok(0) => {
                let _ = state_bg
                    .nodes
                    .tasks
                    .finish_ok(&task_id, Some(&format!("Created {target_bg}")))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.container_create",
                        Some(&target_bg),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let err_msg = format!("docker create/run exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &err_msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.container_create",
                        Some(&target_bg),
                        "error",
                        Some(&err_msg),
                    )
                    .await;
            }
            Err(e) => {
                let err_msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &err_msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.container_create",
                        Some(&target_bg),
                        "error",
                        Some(&err_msg),
                    )
                    .await;
            }
        }
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(TaskAcceptedResponse {
            task_id: task.id.clone(),
            task,
        }),
    ))
}

#[derive(Deserialize)]
pub struct PullDockerImageBody {
    pub image: String,
}

pub async fn pull_docker_image(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<PullDockerImageBody>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let _ = state.nodes.db.get_node(&node_id).await?;
    let image = validate_image_ref(&req.image)?.to_string();

    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "docker",
            &format!("Pull {image}"),
            Some(&image),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    let image_bg = image.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.pull_docker_image_streaming(&image_bg, |chunk| {
                let tasks = tasks.clone();
                let tid = task_id.clone();
                async move {
                    let _ = tasks.append_log(&tid, &chunk).await;
                }
            })
            .await
        }
        .await;

        match res {
            Ok(0) => {
                let _ = state_bg
                    .nodes
                    .tasks
                    .finish_ok(&task_id, Some(&format!("Pulled {image_bg}")))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.image_pull",
                        Some(&image_bg),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let err_msg = format!("docker pull exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &err_msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.image_pull",
                        Some(&image_bg),
                        "error",
                        Some(&err_msg),
                    )
                    .await;
            }
            Err(e) => {
                let err_msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &err_msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "docker.image_pull",
                        Some(&image_bg),
                        "error",
                        Some(&err_msg),
                    )
                    .await;
            }
        }
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(TaskAcceptedResponse {
            task_id: task.id.clone(),
            task,
        }),
    ))
}

#[derive(Deserialize)]
pub struct StreamDockerLogsQuery {
    pub container_id: String,
    pub tail: Option<u32>,
}

pub async fn stream_docker_logs_ws(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<StreamDockerLogsQuery>,
) -> Result<Response, ApiError> {
    let cid = validate_docker_id(&q.container_id)?.to_string();
    let tail = q.tail.unwrap_or(200);
    let _ = state.nodes.db.get_node(&node_id).await?;
    Ok(ws.on_upgrade(move |socket| handle_docker_logs_ws(socket, state, node_id, cid, tail)))
}

async fn handle_docker_logs_ws(
    socket: WebSocket,
    state: AppState,
    node_id: String,
    cid: String,
    tail: u32,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let ssh = match state.nodes.connect_ssh(&node_id).await {
        Ok(c) => c,
        Err(e) => {
            let msg = serde_json::json!({
                "type": "error",
                "message": e.public_message(),
            })
            .to_string();
            let _ = ws_tx.send(Message::Text(msg.into())).await;
            let _ = ws_tx.send(Message::Close(None)).await;
            return;
        }
    };
    let mut channel = match ssh.open_docker_logs_stream(&cid, tail).await {
        Ok(c) => c,
        Err(e) => {
            let msg = serde_json::json!({
                "type": "error",
                "message": e.public_message(),
            })
            .to_string();
            let _ = ws_tx.send(Message::Text(msg.into())).await;
            let _ = ws_tx.send(Message::Close(None)).await;
            return;
        }
    };

    loop {
        tokio::select! {
            ssh_msg = channel.wait() => {
                match ssh_msg {
                    Some(SshChannelMsg::Data { data }) | Some(SshChannelMsg::ExtendedData { data, .. }) => {
                        let chunk = String::from_utf8_lossy(&data).into_owned();
                        if !chunk.is_empty() {
                            let msg = serde_json::json!({ "type": "log", "chunk": chunk }).to_string();
                            if ws_tx.send(Message::Text(msg.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(SshChannelMsg::ExitStatus { exit_status }) => {
                        let msg = serde_json::json!({ "type": "exit", "code": exit_status }).to_string();
                        let _ = ws_tx.send(Message::Text(msg.into())).await;
                        let _ = ws_tx.send(Message::Close(None)).await;
                        break;
                    }
                    Some(SshChannelMsg::Eof | SshChannelMsg::Close) | None => {
                        let _ = ws_tx.send(Message::Close(None)).await;
                        break;
                    }
                    _ => {}
                }
            }
            ws_msg = ws_rx.next() => {
                if matches!(ws_msg, None | Some(Ok(Message::Close(_))) | Some(Err(_))) {
                    break;
                }
            }
        }
    }
    let _ = channel.close().await;
}

// --- Docker Networks & Volumes ---

#[derive(Serialize)]
pub struct DockerNetworksResponse {
    pub items: Vec<DockerNetworkDto>,
}

pub async fn list_docker_networks(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<DockerNetworksResponse>, ApiError> {
    let items = state.nodes.list_docker_networks(&node_id).await?;
    Ok(Json(DockerNetworksResponse { items }))
}

#[derive(Deserialize)]
pub struct CreateDockerNetworkBody {
    pub name: String,
    pub driver: Option<String>,
    pub subnet: Option<String>,
}

#[derive(Serialize)]
pub struct SimpleOutputResponse {
    pub output: String,
}

pub async fn create_docker_network(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CreateDockerNetworkBody>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state
        .nodes
        .create_docker_network(
            &node_id,
            &req.name,
            req.driver.as_deref(),
            req.subnet.as_deref(),
        )
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.network_create",
            Some(&req.name),
            "ok",
            None,
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

pub async fn remove_docker_network(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((node_id, net_id)): Path<(String, String)>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state
        .nodes
        .remove_docker_network(&node_id, &net_id)
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.network_remove",
            Some(&net_id),
            "ok",
            None,
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

pub async fn prune_docker_networks(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state.nodes.prune_docker_networks(&node_id).await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.network_prune",
            None,
            "ok",
            Some(output.trim()),
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

#[derive(Serialize)]
pub struct DockerVolumesResponse {
    pub items: Vec<DockerVolumeDto>,
}

pub async fn list_docker_volumes(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<DockerVolumesResponse>, ApiError> {
    let items = state.nodes.list_docker_volumes(&node_id).await?;
    Ok(Json(DockerVolumesResponse { items }))
}

#[derive(Deserialize)]
pub struct CreateDockerVolumeBody {
    pub name: String,
    pub driver: Option<String>,
}

pub async fn create_docker_volume(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CreateDockerVolumeBody>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state
        .nodes
        .create_docker_volume(&node_id, &req.name, req.driver.as_deref())
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.volume_create",
            Some(&req.name),
            "ok",
            None,
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

pub async fn remove_docker_volume(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((node_id, name)): Path<(String, String)>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state.nodes.remove_docker_volume(&node_id, &name).await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.volume_remove",
            Some(&name),
            "ok",
            None,
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

pub async fn prune_docker_volumes(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<SimpleOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let output = state.nodes.prune_docker_volumes(&node_id).await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.volume_prune",
            None,
            "ok",
            Some(output.trim()),
        )
        .await;
    Ok(Json(SimpleOutputResponse { output }))
}

// --- Compose Create Stack + Daemon Config ---

#[derive(Deserialize)]
pub struct CreateComposeStackBody {
    pub project_name: String,
    pub base_dir: Option<String>,
    pub content: String,
    #[serde(default)]
    pub run_up: bool,
}

#[derive(Serialize)]
pub struct CreateComposeStackResponse {
    pub project_dir: String,
    pub compose_file: String,
    pub task_id: Option<String>,
}

pub async fn create_compose_stack(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CreateComposeStackBody>,
) -> Result<Json<CreateComposeStackResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let (project_dir, compose_file) = state
        .nodes
        .create_compose_stack(&node_id, &req.project_name, req.base_dir.as_deref(), &req.content)
        .await?;

    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "compose.create",
            Some(&compose_file),
            "ok",
            None,
        )
        .await;

    let task_id = if req.run_up {
        let task = state
            .nodes
            .tasks
            .create_task(
                Some(&node_id),
                Some(&auth.user.id),
                "services",
                &format!("Compose up {}", req.project_name.trim()),
                Some(&project_dir),
            )
            .await?;
        let tid = task.id.clone();
        let tid_bg = tid.clone();
        let state_bg = state.clone();
        let node_bg = node_id.clone();
        let dir_bg = project_dir.clone();
        let actor_id = auth.user.id.clone();
        tokio::spawn(async move {
            let tasks = state_bg.nodes.tasks.clone();
            let res = async {
                let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
                ssh.run_compose_up_streaming(&dir_bg, |chunk| {
                    let tasks = tasks.clone();
                    let t = tid_bg.clone();
                    async move {
                        let _ = tasks.append_log(&t, &chunk).await;
                    }
                })
                .await
            }
            .await;

            match res {
                Ok(0) => {
                    let _ = state_bg
                        .nodes
                        .tasks
                        .finish_ok(&tid_bg, Some(&format!("Started stack {dir_bg}")))
                        .await;
                    let _ = state_bg
                        .nodes
                        .db
                        .record_audit(
                            Some(&actor_id),
                            Some(&node_bg),
                            "compose.up",
                            Some(&dir_bg),
                            "ok",
                            None,
                        )
                        .await;
                }
                Ok(code) => {
                    let err_msg = format!("docker compose up exited with code {code}");
                    let _ = state_bg.nodes.tasks.finish_err(&tid_bg, &err_msg).await;
                }
                Err(e) => {
                    let err_msg = e.public_message();
                    let _ = state_bg.nodes.tasks.finish_err(&tid_bg, &err_msg).await;
                }
            }
        });
        Some(tid)
    } else {
        None
    };

    Ok(Json(CreateComposeStackResponse {
        project_dir,
        compose_file,
        task_id,
    }))
}

pub async fn get_docker_daemon_config(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<DockerDaemonConfigDto>, ApiError> {
    let cfg = state.nodes.read_docker_daemon_config(&node_id).await?;
    Ok(Json(cfg))
}

pub async fn update_docker_daemon_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<UpdateDockerDaemonConfigInput>,
) -> Result<Json<DockerDaemonConfigDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let cfg = state
        .nodes
        .write_docker_daemon_config(&node_id, &req)
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.daemon_config_update",
            Some("/etc/docker/daemon.json"),
            "ok",
            Some(if req.reload { "reloaded" } else { "saved" }),
        )
        .await;
    Ok(Json(cfg))
}

// --- Overview v2 & Metrics History ---

pub async fn get_host_overview(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<HostOverviewDto>, ApiError> {
    let overview = state.nodes.host_overview(&node_id).await?;
    Ok(Json(overview))
}

#[derive(Deserialize)]
pub struct MetricsHistoryQuery {
    pub range: Option<String>,
}

#[derive(Serialize)]
pub struct MetricsHistoryResponse {
    pub range: String,
    pub items: Vec<MetricsHistoryPointDto>,
}

pub async fn get_metrics_history(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<MetricsHistoryQuery>,
) -> Result<Json<MetricsHistoryResponse>, ApiError> {
    let range = match q.range.as_deref().map(str::trim) {
        Some("6h") => "6h".to_string(),
        Some("24h") => "24h".to_string(),
        Some("7d") => "7d".to_string(),
        _ => "1h".to_string(),
    };
    let items = state.nodes.metrics_history(&node_id, &range).await?;
    Ok(Json(MetricsHistoryResponse { range, items }))
}
