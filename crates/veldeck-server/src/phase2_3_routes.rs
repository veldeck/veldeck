use std::fs;
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use veldeck_core::CoreError;
use veldeck_core::copilot::{
    CopilotDiagnoseRequest, CopilotDiagnoseResponse, run_readonly_diagnosis,
};
use veldeck_core::db::now_unix_secs;
use veldeck_core::models::{
    ApplyConfigDto, BackupFileDto, CaddyStatusDto, CommandOutputDto, ComposeProjectDto,
    GitCommitDto,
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
