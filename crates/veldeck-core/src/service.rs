use veldeck_proto::v1::{
    ControlMessage, FileListRequest, FileReadRequest, FileRequest, FileResponse, FileWriteRequest,
    MetricsSnapshotRequest, StreamKind, control_message, file_request, file_response,
};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::crypto::Vault;
use crate::db::Database;
use crate::error::CoreError;
use crate::hub::AgentHub;
use crate::models::{FileEntryDto, FileReadDto, HostMetricsDto, Node};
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
}

fn map_agent_error(code: &str, message: &str) -> CoreError {
    match code {
        "CAPABILITY_DENIED" => CoreError::CapabilityDenied(message.to_string()),
        "FILE_CONFLICT" => CoreError::Conflict(message.to_string()),
        "FILE_TOO_LARGE" | "INVALID_REQUEST" => CoreError::Validation(message.to_string()),
        _ => CoreError::Upstream(format!("{code}: {message}")),
    }
}
