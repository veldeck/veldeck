use std::fs;
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use veldeck_core::CoreError;
use veldeck_core::copilot::{
    CopilotDiagnoseRequest, CopilotDiagnoseResponse, run_readonly_diagnosis,
};
use veldeck_core::db::now_unix_secs;
use veldeck_core::models::{
    ApplyConfigDto, BackupFileDto, CaddyStatusDto, CommandOutputDto, ComposeProjectDto,
    CronJobDto, DiskUsageItemDto, DockerContainerDto, DockerImageDto, FirewallStatusDto,
    GitCommitDto, HostSystemInfoDto, ListeningPortDto, ProcessInfoDto, SystemdUnitDto,
};
use veldeck_proto::v1::{CaddyApplyRequest, ComposeApplyRequest};

use crate::auth::{ApiError, AuthUser};
use crate::state::AppState;

// --- Declarative Compose ---

#[derive(Serialize)]
pub struct ComposeProjectsResponse {
    pub projects: Vec<ComposeProjectDto>,
}

pub async fn list_compose_projects(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<ComposeProjectsResponse>, ApiError> {
    let projects = state.nodes.list_compose_projects(&node_id).await?;
    Ok(Json(ComposeProjectsResponse { projects }))
}

#[derive(Deserialize)]
pub struct ComposeActionBody {
    pub project_dir: String,
    pub action: String,
    pub tail_lines: Option<u32>,
}

pub async fn run_compose_action(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<ComposeActionBody>,
) -> Result<Json<CommandOutputDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let out = state
        .nodes
        .compose_action(
            &node_id,
            &req.project_dir,
            &req.action,
            req.tail_lines.unwrap_or(100),
        )
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            &format!("compose.{}", req.action),
            Some(&req.project_dir),
            "ok",
            Some(&format!("exit={}", out.exit_code)),
        )
        .await;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct ComposeApplyBody {
    pub project_dir: String,
    pub content: String,
    pub expected_sha256: Option<String>,
    pub dry_run_only: Option<bool>,
    pub run_up: Option<bool>,
    pub commit_message: Option<String>,
}

pub async fn apply_compose(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<ComposeApplyBody>,
) -> Result<Json<ApplyConfigDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let dry_run = req.dry_run_only.unwrap_or(false);
    let res = state
        .nodes
        .apply_compose(
            &node_id,
            ComposeApplyRequest {
                project_dir: req.project_dir.clone(),
                content: req.content,
                expected_sha256: req.expected_sha256.unwrap_or_default(),
                dry_run_only: dry_run,
                run_up: req.run_up.unwrap_or(false),
                commit_message: req.commit_message.unwrap_or_default(),
            },
        )
        .await;

    match res {
        Ok(dto) => {
            if !dry_run {
                let _ = state
                    .nodes
                    .db
                    .record_audit(
                        Some(&auth.user.id),
                        Some(&node_id),
                        "compose.apply",
                        Some(&req.project_dir),
                        "ok",
                        Some(&format!("git={}", dto.git_commit)),
                    )
                    .await;
            }
            Ok(Json(dto))
        }
        Err(e) => {
            let label = if matches!(e, CoreError::CapabilityDenied(_)) {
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
                    "compose.apply",
                    Some(&req.project_dir),
                    label,
                    Some(&e.public_message()),
                )
                .await;
            Err(ApiError(e))
        }
    }
}

// --- Git History & Rollback ---

#[derive(Deserialize)]
pub struct GitHistoryQuery {
    pub path: String,
    pub limit: Option<u32>,
}

#[derive(Serialize)]
pub struct GitHistoryListResponse {
    pub commits: Vec<GitCommitDto>,
}

pub async fn get_git_history(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<GitHistoryQuery>,
) -> Result<Json<GitHistoryListResponse>, ApiError> {
    let commits = state
        .nodes
        .git_history(&node_id, &q.path, q.limit.unwrap_or(20))
        .await?;
    Ok(Json(GitHistoryListResponse { commits }))
}

#[derive(Deserialize)]
pub struct GitRollbackBody {
    pub target_path: String,
    pub commit_hash: String,
    pub reload_after: Option<bool>,
}

pub async fn post_git_rollback(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<GitRollbackBody>,
) -> Result<Json<ApplyConfigDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let dto = state
        .nodes
        .git_rollback(
            &node_id,
            &req.target_path,
            &req.commit_hash,
            req.reload_after.unwrap_or(false),
        )
        .await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "git.rollback",
            Some(&req.target_path),
            "ok",
            Some(&req.commit_hash),
        )
        .await;
    Ok(Json(dto))
}

// --- Caddyfile Write + Read-Only Admin API Status ---

#[derive(Deserialize)]
pub struct CaddyStatusQuery {
    pub admin_addr: Option<String>,
}

pub async fn get_caddy_status(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<CaddyStatusQuery>,
) -> Result<Json<CaddyStatusDto>, ApiError> {
    let status = state
        .nodes
        .caddy_status(
            &node_id,
            q.admin_addr.as_deref().unwrap_or("127.0.0.1:2019"),
        )
        .await?;
    Ok(Json(status))
}

#[derive(Deserialize)]
pub struct CaddyApplyBody {
    pub caddyfile_path: String,
    pub content: String,
    pub expected_sha256: Option<String>,
    pub dry_run_only: Option<bool>,
    pub reload: Option<bool>,
    pub commit_message: Option<String>,
}

pub async fn apply_caddyfile(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CaddyApplyBody>,
) -> Result<Json<ApplyConfigDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let dry_run = req.dry_run_only.unwrap_or(false);
    let dto = state
        .nodes
        .apply_caddyfile(
            &node_id,
            CaddyApplyRequest {
                caddyfile_path: req.caddyfile_path.clone(),
                content: req.content,
                expected_sha256: req.expected_sha256.unwrap_or_default(),
                dry_run_only: dry_run,
                reload: req.reload.unwrap_or(false),
                commit_message: req.commit_message.unwrap_or_default(),
            },
        )
        .await?;
    if !dry_run {
        let _ = state
            .nodes
            .db
            .record_audit(
                Some(&auth.user.id),
                Some(&node_id),
                "caddy.apply",
                Some(&req.caddyfile_path),
                "ok",
                Some(&format!("git={}", dto.git_commit)),
            )
            .await;
    }
    Ok(Json(dto))
}

// --- AI Ops Copilot (Control-plane only, Read-only Diagnose -> Diff Proposal) ---

pub async fn copilot_diagnose(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<CopilotDiagnoseRequest>,
) -> Result<Json<CopilotDiagnoseResponse>, ApiError> {
    let node = state.nodes.db.get_node(&node_id).await?;
    let metrics = state.nodes.metrics_snapshot(&node_id).await.ok();

    let file_data = if let Some(path) = req
        .target_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        state
            .nodes
            .read_file(&node_id, path)
            .await
            .ok()
            .map(|f| (path.to_string(), f.content, f.sha256))
    } else {
        None
    };

    let file_ref = file_data
        .as_ref()
        .map(|(p, c, s)| (p.as_str(), c.as_str(), s.as_str()));

    let diagnosis = run_readonly_diagnosis(&node, metrics.as_ref(), file_ref, &req.prompt);

    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "copilot.diagnose",
            req.target_file.as_deref(),
            "ok",
            Some(&format!("proposals={}", diagnosis.proposals.len())),
        )
        .await;

    Ok(Json(diagnosis))
}

// --- Control Plane Online Backups (SQLite WAL `VACUUM INTO`) ---

#[derive(Serialize)]
pub struct BackupListResponse {
    pub items: Vec<BackupFileDto>,
}

pub async fn list_backups(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<BackupListResponse>, ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required for backups".into(),
        )));
    }
    let mut items = Vec::new();
    if let Ok(rd) = fs::read_dir(&state.backups_dir) {
        for entry in rd.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".db") {
                continue;
            }
            let created_at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            items.push(BackupFileDto {
                filename: name,
                size_bytes: meta.len(),
                created_at,
            });
        }
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    Ok(Json(BackupListResponse { items }))
}

pub async fn create_backup(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<(StatusCode, Json<BackupFileDto>), ApiError> {
    if !auth.user.is_admin() {
        return Err(ApiError(CoreError::Forbidden(
            "admin role required to create backups".into(),
        )));
    }
    let ts = now_unix_secs();
    let filename = format!("veldeck-control-plane-{ts}.db");
    let dest = state.backups_dir.join(&filename);
    let size_bytes = state.nodes.db.create_online_backup(&dest).await?;
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            None,
            "backup.create",
            Some(&filename),
            "ok",
            Some(&format!("{size_bytes} bytes")),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(BackupFileDto {
            filename,
            size_bytes,
            created_at: ts,
        }),
    ))
}

// --- Linux Host Ops (System Info, Processes, systemd, Listening Ports) ---

pub async fn get_system_info(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<HostSystemInfoDto>, ApiError> {
    let info = state.nodes.system_info(&node_id).await?;
    Ok(Json(info))
}

#[derive(Deserialize)]
pub struct ProcessesQuery {
    pub limit: Option<usize>,
    pub sort: Option<String>,
}

#[derive(Serialize)]
pub struct ProcessesResponse {
    pub items: Vec<ProcessInfoDto>,
}

pub async fn list_processes(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<ProcessesQuery>,
) -> Result<Json<ProcessesResponse>, ApiError> {
    let items = state
        .nodes
        .list_processes(
            &node_id,
            q.limit.unwrap_or(150),
            q.sort.as_deref().unwrap_or("cpu"),
        )
        .await?;
    Ok(Json(ProcessesResponse { items }))
}

#[derive(Deserialize)]
pub struct SignalProcessBody {
    pub signal: String,
}

pub async fn signal_process(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((node_id, pid)): Path<(String, u32)>,
    Json(req): Json<SignalProcessBody>,
) -> Result<StatusCode, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state.nodes.signal_process(&node_id, pid, &req.signal).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "process.signal",
            Some(&format!("pid={pid} signal={}", req.signal)),
            status_label,
            detail.as_deref(),
        )
        .await;
    res?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct SystemdUnitsResponse {
    pub items: Vec<SystemdUnitDto>,
}

pub async fn list_systemd_units(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<SystemdUnitsResponse>, ApiError> {
    let items = state.nodes.list_systemd_units(&node_id).await?;
    Ok(Json(SystemdUnitsResponse { items }))
}

#[derive(Deserialize)]
pub struct SystemdActionBody {
    pub unit: String,
    pub action: String,
}

#[derive(Serialize)]
pub struct SystemdActionResponse {
    pub unit: String,
    pub action: String,
    pub output: String,
}

pub async fn run_systemd_action(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<SystemdActionBody>,
) -> Result<Json<SystemdActionResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .systemd_action(&node_id, &req.unit, &req.action)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            &format!("systemd.{}", req.action),
            Some(&req.unit),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(SystemdActionResponse {
        unit: req.unit,
        action: req.action,
        output,
    }))
}

#[derive(Deserialize)]
pub struct SystemdLogsQuery {
    pub unit: String,
    pub lines: Option<u32>,
}

#[derive(Serialize)]
pub struct SystemdLogsResponse {
    pub unit: String,
    pub logs: String,
}

pub async fn get_systemd_logs(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<SystemdLogsQuery>,
) -> Result<Json<SystemdLogsResponse>, ApiError> {
    let logs = state
        .nodes
        .systemd_logs(&node_id, &q.unit, q.lines.unwrap_or(100))
        .await?;
    Ok(Json(SystemdLogsResponse { unit: q.unit, logs }))
}

#[derive(Serialize)]
pub struct ListeningPortsResponse {
    pub items: Vec<ListeningPortDto>,
}

pub async fn list_listening_ports(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<ListeningPortsResponse>, ApiError> {
    let items = state.nodes.list_listening_ports(&node_id).await?;
    Ok(Json(ListeningPortsResponse { items }))
}

// --- Docker Container Management (SSH) ---

#[derive(Serialize)]
pub struct DockerContainersResponse {
    pub available: bool,
    pub items: Vec<DockerContainerDto>,
}

pub async fn list_docker_containers(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<DockerContainersResponse>, ApiError> {
    let (available, items) = state.nodes.list_docker_containers(&node_id).await?;
    Ok(Json(DockerContainersResponse { available, items }))
}

#[derive(Deserialize)]
pub struct DockerActionBody {
    pub container_id: String,
    pub action: String,
}

#[derive(Serialize)]
pub struct DockerActionResponse {
    pub container_id: String,
    pub action: String,
    pub output: String,
}

pub async fn run_docker_action(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<DockerActionBody>,
) -> Result<Json<DockerActionResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .docker_action(&node_id, &req.container_id, &req.action)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            &format!("docker.{}", req.action),
            Some(&req.container_id),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(DockerActionResponse {
        container_id: req.container_id,
        action: req.action,
        output,
    }))
}

#[derive(Deserialize)]
pub struct DockerLogsQuery {
    pub container_id: String,
    pub tail: Option<u32>,
}

#[derive(Serialize)]
pub struct DockerLogsResponse {
    pub container_id: String,
    pub logs: String,
}

pub async fn get_docker_logs(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<DockerLogsQuery>,
) -> Result<Json<DockerLogsResponse>, ApiError> {
    let logs = state
        .nodes
        .docker_logs(&node_id, &q.container_id, q.tail.unwrap_or(200))
        .await?;
    Ok(Json(DockerLogsResponse {
        container_id: q.container_id,
        logs,
    }))
}

// --- Disk Usage Analyzer & Extended File Ops (SFTP-style Download/Upload/Ops) ---

#[derive(Deserialize)]
pub struct DiskUsageQuery {
    pub path: String,
}

#[derive(Serialize)]
pub struct DiskUsageResponse {
    pub path: String,
    pub items: Vec<DiskUsageItemDto>,
}

pub async fn get_disk_usage(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<DiskUsageQuery>,
) -> Result<Json<DiskUsageResponse>, ApiError> {
    let items = state.nodes.disk_usage(&node_id, &q.path).await?;
    Ok(Json(DiskUsageResponse { path: q.path, items }))
}

#[derive(Deserialize)]
pub struct FileDownloadQuery {
    pub path: String,
}

pub async fn download_file(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
    Query(q): Query<FileDownloadQuery>,
) -> Result<Response, ApiError> {
    let bytes = state.nodes.download_file_bytes(&node_id, &q.path).await?;
    let raw_name = q.path.rsplit('/').next().unwrap_or("download.bin");
    let safe_name: String = raw_name
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\r' | '\n' | '/'))
        .collect();
    let filename = if safe_name.is_empty() {
        "download.bin".to_string()
    } else {
        safe_name
    };
    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
    }
    Ok(resp)
}

#[derive(Deserialize)]
pub struct UploadFileBody {
    pub path: String,
    pub content_base64: String,
}

#[derive(Serialize)]
pub struct UploadFileResponse {
    pub path: String,
    pub sha256: String,
    pub size: usize,
}

pub async fn upload_file(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<UploadFileBody>,
) -> Result<Json<UploadFileResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .upload_file_base64(&node_id, &req.path, &req.content_base64)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "file.upload",
            Some(&req.path),
            status_label,
            detail.as_deref(),
        )
        .await;
    let (sha256, size) = res?;
    Ok(Json(UploadFileResponse {
        path: req.path,
        sha256,
        size,
    }))
}

#[derive(Deserialize)]
pub struct FileOpBody {
    pub op: String,
    pub path: String,
    pub target: Option<String>,
}

pub async fn run_file_op(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<FileOpBody>,
) -> Result<StatusCode, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .file_op(&node_id, &req.op, &req.path, req.target.as_deref())
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            &format!("file.{}", req.op),
            Some(&req.path),
            status_label,
            detail.as_deref(),
        )
        .await;
    res?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Docker Images (SSH) ---

#[derive(Serialize)]
pub struct DockerImagesResponse {
    pub items: Vec<DockerImageDto>,
}

pub async fn list_docker_images(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<DockerImagesResponse>, ApiError> {
    let items = state.nodes.list_docker_images(&node_id).await?;
    Ok(Json(DockerImagesResponse { items }))
}

#[derive(Serialize)]
pub struct ActionOutputResponse {
    pub output: String,
}

#[derive(Deserialize, Default)]
pub struct PruneDockerImagesBody {
    #[serde(default)]
    pub all: bool,
}

fn summarize_action_output(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let last_line = trimmed
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(trimmed)
        .trim();
    let clipped: String = last_line.chars().take(240).collect();
    Some(clipped)
}

pub async fn prune_docker_images(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    body: Option<Json<PruneDockerImagesBody>>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let all = body.map(|b| b.0.all).unwrap_or(false);
    let action = if all {
        "docker.image_prune_all"
    } else {
        "docker.image_prune"
    };
    let target = if all { "all_unused" } else { "dangling" };
    let res = state.nodes.prune_docker_images(&node_id, all).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = match &res {
        Ok(out) => summarize_action_output(out),
        Err(e) => Some(e.public_message()),
    };
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            action,
            Some(target),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

#[derive(Deserialize)]
pub struct RemoveDockerImageBody {
    pub image_id: String,
}

pub async fn remove_docker_image(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<RemoveDockerImageBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .remove_docker_image(&node_id, &req.image_id)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = match &res {
        Ok(out) => summarize_action_output(out),
        Err(e) => Some(e.public_message()),
    };
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "docker.image_remove",
            Some(&req.image_id),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

// --- Host Firewall (UFW / firewalld with SSH anti-lockout) ---

pub async fn get_firewall_status(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<FirewallStatusDto>, ApiError> {
    let status = state.nodes.firewall_status(&node_id).await?;
    Ok(Json(status))
}

#[derive(Deserialize)]
pub struct AddFirewallRuleBody {
    pub port: Option<u16>,
    pub port_spec: Option<String>,
    pub proto: String,
    pub action: String,
    pub source: Option<String>,
}

pub async fn add_firewall_rule(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<AddFirewallRuleBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let port_spec = if let Some(spec) = req.port_spec.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        spec.to_string()
    } else if let Some(p) = req.port {
        p.to_string()
    } else {
        return Err(ApiError(CoreError::Validation(
            "either port or port_spec is required".into(),
        )));
    };
    let res = state
        .nodes
        .firewall_add_rule_ext(
            &node_id,
            &port_spec,
            &req.proto,
            &req.action,
            req.source.as_deref(),
        )
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let target_label = match req.source.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(src) => format!("{} {}/{} from {}", req.action, port_spec, req.proto, src),
        None => format!("{} {}/{}", req.action, port_spec, req.proto),
    };
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "firewall.rule_add",
            Some(&target_label),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

#[derive(Deserialize)]
pub struct DeleteFirewallRuleBody {
    pub rule_id: String,
    pub port_proto: String,
}

pub async fn delete_firewall_rule(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<DeleteFirewallRuleBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .firewall_delete_rule(&node_id, &req.rule_id, &req.port_proto)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "firewall.rule_delete",
            Some(&req.port_proto),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

// --- Cron Scheduled Tasks (SSH) ---

#[derive(Serialize)]
pub struct CronListResponse {
    pub items: Vec<CronJobDto>,
}

pub async fn list_cron_jobs(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<CronListResponse>, ApiError> {
    let items = state.nodes.list_cron_jobs(&node_id).await?;
    Ok(Json(CronListResponse { items }))
}

#[derive(Deserialize)]
pub struct MutateCronBody {
    pub op: String,
    pub index: Option<usize>,
    pub schedule: Option<String>,
    pub command: Option<String>,
}

pub async fn mutate_cron_job(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<MutateCronBody>,
) -> Result<Json<CronListResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .mutate_cron(
            &node_id,
            &req.op,
            req.index,
            req.schedule.as_deref(),
            req.command.as_deref(),
        )
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            &format!("cron.{}", req.op),
            req.command.as_deref(),
            status_label,
            detail.as_deref(),
        )
        .await;
    let items = res?;
    Ok(Json(CronListResponse { items }))
}
