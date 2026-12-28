use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use veldeck_core::CoreError;
use veldeck_core::models::{
    ClamAvStatusDto, Fail2banConfigDto, Fail2banStatusDto, QuarantineItemDto, SecurityAuditDto,
    SecurityScanRunDto, SecuritySummaryDto,
};
use veldeck_core::security;

use crate::auth::{ApiError, AuthUser};
use crate::phase2_3_routes::ActionOutputResponse;
use crate::sprint1_routes::TaskAcceptedResponse;
use crate::state::AppState;

// --- Security Overview & Baseline Audit ---

pub async fn get_security_summary(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<SecuritySummaryDto>, ApiError> {
    let summary = state.nodes.security_summary(&node_id).await?;
    Ok(Json(summary))
}

pub async fn get_security_audit(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<SecurityAuditDto>, ApiError> {
    let audit = state.nodes.security_audit(&node_id).await?;
    Ok(Json(audit))
}

// --- System Firewall Install & Toggle ---

pub async fn install_firewall(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let node = state.nodes.db.get_node(&node_id).await?;
    if node.transport_mode != "ssh" {
        return Err(ApiError(CoreError::Validation(
            "security center currently requires SSH transport mode".into(),
        )));
    }
    let ssh_port = node.ssh_port.unwrap_or(22) as u16;
    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "security",
            "Install & enable system firewall",
            Some("ufw / firewalld"),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.firewall_install_streaming(ssh_port, |chunk| {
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
                    .finish_ok(&task_id, Some("Firewall installed and enabled safely"))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "firewall.install",
                        Some("ufw/firewalld"),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let msg = format!("firewall install exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "firewall.install",
                        Some("ufw/firewalld"),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
            Err(e) => {
                let msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "firewall.install",
                        Some("ufw/firewalld"),
                        "error",
                        Some(&msg),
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
pub struct FirewallToggleBody {
    pub enable: bool,
}

pub async fn toggle_firewall(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<FirewallToggleBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state.nodes.firewall_toggle(&node_id, req.enable).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            if req.enable {
                "firewall.enable"
            } else {
                "firewall.disable"
            },
            None,
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

// --- Fail2ban Intrusion Prevention ---

pub async fn get_fail2ban_status(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<Fail2banStatusDto>, ApiError> {
    let st = state.nodes.fail2ban_status(&node_id).await?;
    Ok(Json(st))
}

pub async fn install_fail2ban(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let node = state.nodes.db.get_node(&node_id).await?;
    if node.transport_mode != "ssh" {
        return Err(ApiError(CoreError::Validation(
            "security center currently requires SSH transport mode".into(),
        )));
    }
    let ssh_port = node.ssh_port.unwrap_or(22) as u16;
    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "security",
            "Install & configure Fail2ban",
            Some("fail2ban"),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.fail2ban_install_streaming(ssh_port, |chunk| {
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
                    .finish_ok(&task_id, Some("Fail2ban installed & SSH jail enabled"))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "fail2ban.install",
                        Some("fail2ban"),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let msg = format!("fail2ban install exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "fail2ban.install",
                        Some("fail2ban"),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
            Err(e) => {
                let msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "fail2ban.install",
                        Some("fail2ban"),
                        "error",
                        Some(&msg),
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

pub async fn update_fail2ban_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<Fail2banConfigDto>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state.nodes.fail2ban_update_config(&node_id, &req).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "fail2ban.config_update",
            Some(&format!(
                "maxretry={} findtime={} bantime={}",
                req.maxretry, req.findtime, req.bantime
            )),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

#[derive(Deserialize)]
pub struct Fail2banIpActionBody {
    pub jail: String,
    pub ip: String,
}

pub async fn ban_fail2ban_ip(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<Fail2banIpActionBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .fail2ban_ban_ip(&node_id, &req.jail, &req.ip)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "fail2ban.ban",
            Some(&format!("{}:{}", req.jail, req.ip)),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

pub async fn unban_fail2ban_ip(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<Fail2banIpActionBody>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .fail2ban_unban_ip(&node_id, &req.jail, &req.ip)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "fail2ban.unban",
            Some(&format!("{}:{}", req.jail, req.ip)),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

// --- ClamAV Antivirus & Quarantine ---

#[derive(Serialize)]
pub struct ClamAvOverviewResponse {
    pub status: ClamAvStatusDto,
    pub scans: Vec<SecurityScanRunDto>,
    pub quarantine: Vec<QuarantineItemDto>,
}

pub async fn get_clamav_overview(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<Json<ClamAvOverviewResponse>, ApiError> {
    let status = state.nodes.clamav_status(&node_id).await?;
    let quarantine = if status.installed {
        state.nodes.clamav_list_quarantine(&node_id).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let scans = state.nodes.db.list_security_scans(&node_id, 20).await?;
    Ok(Json(ClamAvOverviewResponse {
        status,
        scans,
        quarantine,
    }))
}

pub async fn install_clamav(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let node = state.nodes.db.get_node(&node_id).await?;
    if node.transport_mode != "ssh" {
        return Err(ApiError(CoreError::Validation(
            "security center currently requires SSH transport mode".into(),
        )));
    }
    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "security",
            "Install ClamAV & download virus DB",
            Some("clamav"),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.clamav_install_streaming(|chunk| {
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
                    .finish_ok(&task_id, Some("ClamAV installed and virus signatures updated"))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.install",
                        Some("clamav"),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let msg = format!("clamav install exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.install",
                        Some("clamav"),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
            Err(e) => {
                let msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.install",
                        Some("clamav"),
                        "error",
                        Some(&msg),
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

pub async fn update_clamav_db(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
) -> Result<(StatusCode, Json<TaskAcceptedResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let node = state.nodes.db.get_node(&node_id).await?;
    if node.transport_mode != "ssh" {
        return Err(ApiError(CoreError::Validation(
            "security center currently requires SSH transport mode".into(),
        )));
    }
    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "security",
            "Update ClamAV virus definitions (freshclam)",
            Some("freshclam"),
        )
        .await?;

    let task_id = task.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.clamav_update_db_streaming(|chunk| {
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
                    .finish_ok(&task_id, Some("ClamAV signatures up to date"))
                    .await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.update_db",
                        Some("freshclam"),
                        "ok",
                        None,
                    )
                    .await;
            }
            Ok(code) => {
                let msg = format!("freshclam exited with code {code}");
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.update_db",
                        Some("freshclam"),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
            Err(e) => {
                let msg = e.public_message();
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.update_db",
                        Some("freshclam"),
                        "error",
                        Some(&msg),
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
pub struct StartClamScanBody {
    pub path: String,
}

#[derive(Serialize)]
pub struct StartClamScanResponse {
    pub task_id: String,
    pub task: veldeck_core::models::AsyncTaskDto,
    pub scan: SecurityScanRunDto,
}

pub async fn start_clamav_scan(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<StartClamScanBody>,
) -> Result<(StatusCode, Json<StartClamScanResponse>), ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let clean_path = security::validate_scan_path(&req.path)?.to_string();
    let node = state.nodes.db.get_node(&node_id).await?;
    if node.transport_mode != "ssh" {
        return Err(ApiError(CoreError::Validation(
            "security center currently requires SSH transport mode".into(),
        )));
    }

    let task = state
        .nodes
        .tasks
        .create_task(
            Some(&node_id),
            Some(&auth.user.id),
            "security",
            &format!("ClamAV scan {clean_path}"),
            Some(&clean_path),
        )
        .await?;

    let scan = state
        .nodes
        .db
        .create_security_scan(&node_id, Some(&task.id), "clamav", &clean_path)
        .await?;

    let task_id = task.id.clone();
    let scan_id = scan.id.clone();
    let state_bg = state.clone();
    let actor_id = auth.user.id.clone();
    let node_bg = node_id.clone();
    let path_bg = clean_path.clone();

    tokio::spawn(async move {
        let tasks = state_bg.nodes.tasks.clone();
        let res = async {
            let ssh = state_bg.nodes.connect_ssh(&node_bg).await?;
            ssh.clamav_scan_streaming(&path_bg, |chunk| {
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
            Ok((code, full_output)) if code == 0 || code == 1 => {
                let (scanned_files, infected_count, threats) =
                    security::parse_clamscan_output(&full_output);
                let scan_status = if infected_count > 0 || code == 1 {
                    "infected"
                } else {
                    "clean"
                };
                let summary = format!(
                    "Scanned {scanned_files} files · {infected_count} threat(s) found"
                );
                let _ = state_bg
                    .nodes
                    .db
                    .finish_security_scan(
                        &scan_id,
                        scan_status,
                        scanned_files,
                        infected_count,
                        &threats,
                        Some(&summary),
                    )
                    .await;
                let _ = state_bg.nodes.tasks.finish_ok(&task_id, Some(&summary)).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.scan",
                        Some(&path_bg),
                        if scan_status == "infected" {
                            "warn"
                        } else {
                            "ok"
                        },
                        Some(&summary),
                    )
                    .await;
            }
            Ok((code, _)) => {
                let msg = format!("clamscan exited with error code {code}");
                let _ = state_bg
                    .nodes
                    .db
                    .finish_security_scan(&scan_id, "error", 0, 0, &[], Some(&msg))
                    .await;
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.scan",
                        Some(&path_bg),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
            Err(e) => {
                let msg = e.public_message();
                let _ = state_bg
                    .nodes
                    .db
                    .finish_security_scan(&scan_id, "error", 0, 0, &[], Some(&msg))
                    .await;
                let _ = state_bg.nodes.tasks.finish_err(&task_id, &msg).await;
                let _ = state_bg
                    .nodes
                    .db
                    .record_audit(
                        Some(&actor_id),
                        Some(&node_bg),
                        "clamav.scan",
                        Some(&path_bg),
                        "error",
                        Some(&msg),
                    )
                    .await;
            }
        }
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(StartClamScanResponse {
            task_id: task.id.clone(),
            task,
            scan,
        }),
    ))
}

#[derive(Deserialize)]
pub struct QuarantineFileBody {
    pub file_path: String,
    pub signature: String,
}

pub async fn quarantine_clamav_file(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(node_id): Path<String>,
    Json(req): Json<QuarantineFileBody>,
) -> Result<Json<QuarantineItemDto>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state
        .nodes
        .clamav_quarantine_file(&node_id, &req.file_path, &req.signature)
        .await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "clamav.quarantine",
            Some(&req.file_path),
            status_label,
            detail.as_deref(),
        )
        .await;
    Ok(Json(res?))
}

pub async fn restore_clamav_quarantine(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((node_id, qid)): Path<(String, String)>,
) -> Result<Json<ActionOutputResponse>, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state.nodes.clamav_restore_quarantine(&node_id, &qid).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "clamav.quarantine_restore",
            Some(&qid),
            status_label,
            detail.as_deref(),
        )
        .await;
    let output = res?;
    Ok(Json(ActionOutputResponse { output }))
}

pub async fn delete_clamav_quarantine(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((node_id, qid)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    if !auth.user.can_operate() {
        return Err(ApiError(CoreError::Forbidden(
            "operator or admin role required".into(),
        )));
    }
    let res = state.nodes.clamav_delete_quarantine(&node_id, &qid).await;
    let status_label = if res.is_ok() { "ok" } else { "error" };
    let detail = res.as_ref().err().map(|e| e.public_message());
    let _ = state
        .nodes
        .db
        .record_audit(
            Some(&auth.user.id),
            Some(&node_id),
            "clamav.quarantine_delete",
            Some(&qid),
            status_label,
            detail.as_deref(),
        )
        .await;
    res?;
    Ok(StatusCode::NO_CONTENT)
}
