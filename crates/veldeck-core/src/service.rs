use veldeck_proto::v1::{
    CaddyApplyRequest, CaddyRequest, CaddyResponse, CaddyStatusRequest, ComposeActionRequest,
    ComposeApplyRequest, ComposeListProjectsRequest, ComposeRequest, ComposeResponse,
    ControlMessage, FileListRequest, FileReadRequest, FileRequest, FileResponse, FileWriteRequest,
    GitHistoryRequest, GitRollbackRequest, MetricsSnapshotRequest, StreamKind, caddy_request,
    caddy_response, compose_request, compose_response, control_message, file_request,
    file_response,
};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::crypto::Vault;
use crate::db::Database;
use crate::error::CoreError;
use crate::hub::AgentHub;
use crate::models::{
    ApplyConfigDto, CaddyStatusDto, CommandOutputDto, ComposeProjectDto, FileEntryDto, FileReadDto,
    GitCommitDto, HostMetricsDto, Node,
};
use crate::ssh::{SshConnectParams, SshConnection};

/// Unified control-plane domain service routing transparently across Agent and SSH transports.
#[derive(Clone)]
pub struct NodeService {
    pub db: Database,
    pub vault: Vault,
    pub hub: AgentHub,
}

impl NodeService {
    pub fn new(db: Database, vault: Vault, hub: AgentHub) -> Self {
        Self { db, vault, hub }
    }

    pub async fn connect_ssh_for_node(&self, node: &Node) -> Result<SshConnection, CoreError> {
        let host = node
            .ssh_host
            .clone()
            .ok_or_else(|| CoreError::Validation("missing ssh_host".into()))?;
        let user = node
            .ssh_user
            .clone()
            .ok_or_else(|| CoreError::Validation("missing ssh_user".into()))?;
        let port = node.ssh_port.unwrap_or(22) as u16;
        let (auth_type, secret) = self.db.get_ssh_secret(&self.vault, &node.id).await?;

        let conn = SshConnection::connect(&SshConnectParams {
            host,
            port,
            user,
            auth_type,
            secret,
            expected_host_key_fp: node.ssh_host_key_fp.clone(),
        })
        .await?;

        // Persist TOFU host key fingerprint on first successful SSH connection.
        if node.ssh_host_key_fp.is_none()
            && let Some(fp) = &conn.observed_host_key_fp
        {
            let _ = self.db.update_ssh_host_key_fp(&node.id, fp).await;
        }
        Ok(conn)
    }

    pub async fn open_agent_stream(
        &self,
        node_id: &str,
        kind: StreamKind,
        request_id: &str,
    ) -> Result<MuxStream, CoreError> {
        let agent = self
            .hub
            .get(node_id)
            .await
            .ok_or_else(|| CoreError::NodeOffline(format!("agent {node_id} is offline")))?;
        Ok(agent.mux.open_stream(kind, request_id).await?)
    }

    pub async fn metrics_snapshot(&self, node_id: &str) -> Result<HostMetricsDto, CoreError> {
        let node = self.db.get_node(node_id).await?;
        match node.transport_mode.as_str() {
            "agent" => {
                let mut stream = self
                    .open_agent_stream(node_id, StreamKind::Control, "metrics-snap")
                    .await?;
                write_proto_frame(
                    &mut stream,
                    &ControlMessage {
                        seq: 1,
                        payload: Some(control_message::Payload::MetricsSnapshotRequest(
                            MetricsSnapshotRequest {},
                        )),
                    },
                )
                .await?;
                let resp: ControlMessage = read_proto_frame(&mut stream).await?;
                match resp.payload {
                    Some(control_message::Payload::MetricsSnapshot(snap)) => Ok(snap.into()),
                    Some(control_message::Payload::Error(err)) => {
                        Err(map_agent_error(&err.code, &err.message))
                    }
                    _ => Err(CoreError::Upstream("unexpected metrics response".into())),
                }
            }
            "ssh" => {
                let ssh = self.connect_ssh_for_node(&node).await?;
                ssh.metrics_snapshot().await
            }
            other => Err(CoreError::Upstream(format!("unknown transport {other}"))),
        }
    }

    pub async fn list_files(
        &self,
        node_id: &str,
        path: &str,
    ) -> Result<Vec<FileEntryDto>, CoreError> {
        let node = self.db.get_node(node_id).await?;
        match node.transport_mode.as_str() {
            "agent" => {
                let mut stream = self
                    .open_agent_stream(node_id, StreamKind::File, "fs-list")
                    .await?;
                write_proto_frame(
                    &mut stream,
                    &FileRequest {
                        op: Some(file_request::Op::List(FileListRequest {
                            path: path.to_string(),
                        })),
                    },
                )
                .await?;
                let resp: FileResponse = read_proto_frame(&mut stream).await?;
                match resp.result {
                    Some(file_response::Result::List(r)) => {
                        Ok(r.entries.into_iter().map(FileEntryDto::from).collect())
                    }
                    Some(file_response::Result::Error(err)) => {
                        Err(map_agent_error(&err.code, &err.message))
                    }
                    _ => Err(CoreError::Upstream("unexpected file list response".into())),
                }
            }
            "ssh" => {
                let ssh = self.connect_ssh_for_node(&node).await?;
                ssh.list_files(path).await
            }
            other => Err(CoreError::Upstream(format!("unknown transport {other}"))),
        }
    }

    pub async fn read_file(&self, node_id: &str, path: &str) -> Result<FileReadDto, CoreError> {
        let node = self.db.get_node(node_id).await?;
        match node.transport_mode.as_str() {
            "agent" => {
                let mut stream = self
                    .open_agent_stream(node_id, StreamKind::File, "fs-read")
                    .await?;
                write_proto_frame(
                    &mut stream,
                    &FileRequest {
                        op: Some(file_request::Op::Read(FileReadRequest {
                            path: path.to_string(),
                            max_bytes: 0,
                        })),
                    },
                )
                .await?;
                let resp: FileResponse = read_proto_frame(&mut stream).await?;
                match resp.result {
                    Some(file_response::Result::Read(r)) => Ok(FileReadDto {
                        content: String::from_utf8_lossy(&r.content).into_owned(),
                        sha256: r.sha256,
                        size: r.size,
                    }),
                    Some(file_response::Result::Error(err)) => {
                        Err(map_agent_error(&err.code, &err.message))
                    }
                    _ => Err(CoreError::Upstream("unexpected file read response".into())),
                }
            }
            "ssh" => {
                let ssh = self.connect_ssh_for_node(&node).await?;
                ssh.read_file(path).await
            }
            other => Err(CoreError::Upstream(format!("unknown transport {other}"))),
        }
    }

    pub async fn write_file(
        &self,
        node_id: &str,
        path: &str,
        content: &str,
        expected_sha256: &str,
    ) -> Result<String, CoreError> {
        let node = self.db.get_node(node_id).await?;
        match node.transport_mode.as_str() {
            "agent" => {
                let mut stream = self
                    .open_agent_stream(node_id, StreamKind::File, "fs-write")
                    .await?;
                write_proto_frame(
                    &mut stream,
                    &FileRequest {
                        op: Some(file_request::Op::Write(FileWriteRequest {
                            path: path.to_string(),
                            content: content.as_bytes().to_vec(),
                            expected_sha256: expected_sha256.to_string(),
                        })),
                    },
                )
                .await?;
                let resp: FileResponse = read_proto_frame(&mut stream).await?;
                match resp.result {
                    Some(file_response::Result::Write(r)) => Ok(r.new_sha256),
                    Some(file_response::Result::Error(err)) => {
                        Err(map_agent_error(&err.code, &err.message))
                    }
                    _ => Err(CoreError::Upstream("unexpected file write response".into())),
                }
            }
            "ssh" => {
                let ssh = self.connect_ssh_for_node(&node).await?;
                ssh.write_file_atomic(path, content, expected_sha256).await
            }
            other => Err(CoreError::Upstream(format!("unknown transport {other}"))),
        }
    }

    pub async fn list_compose_projects(
        &self,
        node_id: &str,
    ) -> Result<Vec<ComposeProjectDto>, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::Compose, "compose-list")
            .await?;
        write_proto_frame(
            &mut stream,
            &ComposeRequest {
                op: Some(compose_request::Op::ListProjects(
                    ComposeListProjectsRequest {},
                )),
            },
        )
        .await?;
        let resp: ComposeResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(compose_response::Result::ListProjects(r)) => Ok(r
                .projects
                .into_iter()
                .map(|p| ComposeProjectDto {
                    name: p.name,
                    project_dir: p.project_dir,
                    compose_file: p.compose_file,
                    has_git: p.has_git,
                })
                .collect()),
            Some(compose_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected compose list response".into(),
            )),
        }
    }

    pub async fn compose_action(
        &self,
        node_id: &str,
        project_dir: &str,
        action: &str,
        tail_lines: u32,
    ) -> Result<CommandOutputDto, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::Compose, "compose-act")
            .await?;
        write_proto_frame(
            &mut stream,
            &ComposeRequest {
                op: Some(compose_request::Op::Action(ComposeActionRequest {
                    project_dir: project_dir.to_string(),
                    action: action.to_string(),
                    tail_lines,
                })),
            },
        )
        .await?;
        let resp: ComposeResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(compose_response::Result::CommandOutput(r)) => Ok(CommandOutputDto {
                exit_code: r.exit_code,
                stdout: r.stdout,
                stderr: r.stderr,
            }),
            Some(compose_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected compose action response".into(),
            )),
        }
    }

    pub async fn apply_compose(
        &self,
        node_id: &str,
        req: ComposeApplyRequest,
    ) -> Result<ApplyConfigDto, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::Compose, "compose-apply")
            .await?;
        write_proto_frame(
            &mut stream,
            &ComposeRequest {
                op: Some(compose_request::Op::Apply(req)),
            },
        )
        .await?;
        let resp: ComposeResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(compose_response::Result::Apply(r)) => Ok(ApplyConfigDto {
                validated: r.validated,
                applied: r.applied,
                new_sha256: r.new_sha256,
                git_commit: r.git_commit,
                output: r.output,
            }),
            Some(compose_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected compose apply response".into(),
            )),
        }
    }

    pub async fn git_history(
        &self,
        node_id: &str,
        target_path: &str,
        limit: u32,
    ) -> Result<Vec<GitCommitDto>, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::Compose, "git-history")
            .await?;
        write_proto_frame(
            &mut stream,
            &ComposeRequest {
                op: Some(compose_request::Op::GitHistory(GitHistoryRequest {
                    target_path: target_path.to_string(),
                    limit,
                })),
            },
        )
        .await?;
        let resp: ComposeResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(compose_response::Result::GitHistory(r)) => Ok(r
                .commits
                .into_iter()
                .map(|c| GitCommitDto {
                    hash: c.hash,
                    author: c.author,
                    timestamp_unix_secs: c.timestamp_unix_secs,
                    message: c.message,
                })
                .collect()),
            Some(compose_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected git history response".into(),
            )),
        }
    }

    pub async fn git_rollback(
        &self,
        node_id: &str,
        target_path: &str,
        commit_hash: &str,
        reload_after: bool,
    ) -> Result<ApplyConfigDto, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::Compose, "git-rollback")
            .await?;
        write_proto_frame(
            &mut stream,
            &ComposeRequest {
                op: Some(compose_request::Op::GitRollback(GitRollbackRequest {
                    target_path: target_path.to_string(),
                    commit_hash: commit_hash.to_string(),
                    reload_after,
                })),
            },
        )
        .await?;
        let resp: ComposeResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(compose_response::Result::Apply(r)) => Ok(ApplyConfigDto {
                validated: r.validated,
                applied: r.applied,
                new_sha256: r.new_sha256,
                git_commit: r.git_commit,
                output: r.output,
            }),
            Some(compose_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected git rollback response".into(),
            )),
        }
    }

    pub async fn caddy_status(
        &self,
        node_id: &str,
        admin_addr: &str,
    ) -> Result<CaddyStatusDto, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::CaddyRo, "caddy-status")
            .await?;
        write_proto_frame(
            &mut stream,
            &CaddyRequest {
                op: Some(caddy_request::Op::Status(CaddyStatusRequest {
                    admin_addr: admin_addr.to_string(),
                })),
            },
        )
        .await?;
        let resp: CaddyResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(caddy_response::Result::Status(r)) => Ok(CaddyStatusDto {
                reachable: r.reachable,
                admin_addr: r.admin_addr,
                upstreams_json: r.upstreams_json,
                config_summary: r.config_summary,
            }),
            Some(caddy_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected caddy status response".into(),
            )),
        }
    }

    pub async fn apply_caddyfile(
        &self,
        node_id: &str,
        req: CaddyApplyRequest,
    ) -> Result<ApplyConfigDto, CoreError> {
        let mut stream = self
            .open_agent_stream(node_id, StreamKind::CaddyRo, "caddy-apply")
            .await?;
        write_proto_frame(
            &mut stream,
            &CaddyRequest {
                op: Some(caddy_request::Op::Apply(req)),
            },
        )
        .await?;
        let resp: CaddyResponse = read_proto_frame(&mut stream).await?;
        match resp.result {
            Some(caddy_response::Result::Apply(r)) => Ok(ApplyConfigDto {
                validated: r.validated,
                applied: r.applied,
                new_sha256: r.new_sha256,
                git_commit: r.git_commit,
                output: r.output,
            }),
            Some(caddy_response::Result::Error(err)) => {
                Err(map_agent_error(&err.code, &err.message))
            }
            _ => Err(CoreError::Upstream(
                "unexpected caddy apply response".into(),
            )),
        }
    }
}

fn map_agent_error(code: &str, message: &str) -> CoreError {
    match code {
        "CAPABILITY_DENIED" | "POLICY_DENIED" => CoreError::CapabilityDenied(message.to_string()),
        "FILE_CONFLICT" => CoreError::Conflict(message.to_string()),
        "FILE_TOO_LARGE" | "INVALID_REQUEST" | "VALIDATION_ERROR" => {
            CoreError::Validation(message.to_string())
        }
        _ => CoreError::Upstream(format!("{code}: {message}")),
    }
}
