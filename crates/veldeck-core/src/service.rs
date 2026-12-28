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
    ApplyConfigDto, CaddyStatusDto, ClamAvStatusDto, CommandOutputDto, ComposeProjectDto,
    CreateDockerContainerInput, CronJobDto, DiskUsageItemDto, DockerContainerDetailDto,
    DockerContainerDto, DockerDaemonConfigDto, DockerImageDto, DockerNetworkDto, DockerVolumeDto,
    Fail2banConfigDto, Fail2banStatusDto, FileEntryDto, FileReadDto, FirewallStatusDto,
    GitCommitDto, HostMetricsDto, HostOverviewDto, HostSystemInfoDto, ListeningPortDto,
    MetricsHistoryPointDto, Node, ProcessInfoDto, QuarantineItemDto, SecurityAuditDto,
    SecuritySummaryDto, SystemdUnitDto, UpdateDockerDaemonConfigInput,
};
use crate::ssh::{SshConnectParams, SshConnection};
use crate::tasks::TaskManager;

/// Unified control-plane domain service routing transparently across Agent and SSH transports.
#[derive(Clone)]
pub struct NodeService {
    pub db: Database,
    pub vault: Vault,
    pub hub: AgentHub,
    pub tasks: TaskManager,
}

impl NodeService {
    pub fn new(db: Database, vault: Vault, hub: AgentHub) -> Self {
        let tasks = TaskManager::new(db.clone());
        Self {
            db,
            vault,
            hub,
            tasks,
        }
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

    pub async fn connect_ssh(&self, node_id: &str) -> Result<SshConnection, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "host ops currently require SSH transport mode".into(),
            ));
        }
        self.connect_ssh_for_node(&node).await
    }

    pub async fn system_info(&self, node_id: &str) -> Result<HostSystemInfoDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.system_info().await
    }

    pub async fn list_processes(
        &self,
        node_id: &str,
        limit: usize,
        sort_by: &str,
    ) -> Result<Vec<ProcessInfoDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_processes(limit, sort_by).await
    }

    pub async fn signal_process(
        &self,
        node_id: &str,
        pid: u32,
        signal: &str,
    ) -> Result<(), CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.signal_process(pid, signal).await
    }

    pub async fn list_systemd_units(&self, node_id: &str) -> Result<Vec<SystemdUnitDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_systemd_units().await
    }

    pub async fn systemd_action(
        &self,
        node_id: &str,
        unit: &str,
        action: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.systemd_action(unit, action).await
    }

    pub async fn systemd_logs(
        &self,
        node_id: &str,
        unit: &str,
        lines: u32,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.systemd_logs(unit, lines).await
    }

    pub async fn list_listening_ports(
        &self,
        node_id: &str,
    ) -> Result<Vec<ListeningPortDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_listening_ports().await
    }

    pub async fn list_docker_containers(
        &self,
        node_id: &str,
    ) -> Result<(bool, Vec<DockerContainerDto>), CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_docker_containers().await
    }

    pub async fn docker_action(
        &self,
        node_id: &str,
        container_id: &str,
        action: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.docker_action(container_id, action).await
    }

    pub async fn docker_logs(
        &self,
        node_id: &str,
        container_id: &str,
        tail: u32,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.docker_logs(container_id, tail).await
    }

    pub async fn inspect_docker_container(
        &self,
        node_id: &str,
        container_id: &str,
    ) -> Result<DockerContainerDetailDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.inspect_docker_container(container_id).await
    }

    pub async fn list_docker_networks(
        &self,
        node_id: &str,
    ) -> Result<Vec<DockerNetworkDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_docker_networks().await
    }

    pub async fn create_docker_network(
        &self,
        node_id: &str,
        name: &str,
        driver: Option<&str>,
        subnet: Option<&str>,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.create_docker_network(name, driver, subnet).await
    }

    pub async fn remove_docker_network(
        &self,
        node_id: &str,
        network_id: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.remove_docker_network(network_id).await
    }

    pub async fn prune_docker_networks(&self, node_id: &str) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.prune_docker_networks().await
    }

    pub async fn list_docker_volumes(
        &self,
        node_id: &str,
    ) -> Result<Vec<DockerVolumeDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_docker_volumes().await
    }

    pub async fn create_docker_volume(
        &self,
        node_id: &str,
        name: &str,
        driver: Option<&str>,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.create_docker_volume(name, driver).await
    }

    pub async fn remove_docker_volume(
        &self,
        node_id: &str,
        name: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.remove_docker_volume(name).await
    }

    pub async fn prune_docker_volumes(&self, node_id: &str) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.prune_docker_volumes().await
    }

    pub async fn create_compose_stack(
        &self,
        node_id: &str,
        project_name: &str,
        base_dir: Option<&str>,
        content: &str,
    ) -> Result<(String, String), CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.create_compose_stack(project_name, base_dir, content).await
    }

    pub async fn read_docker_daemon_config(
        &self,
        node_id: &str,
    ) -> Result<DockerDaemonConfigDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.read_docker_daemon_config().await
    }

    pub async fn write_docker_daemon_config(
        &self,
        node_id: &str,
        input: &UpdateDockerDaemonConfigInput,
    ) -> Result<DockerDaemonConfigDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.write_docker_daemon_config(input).await
    }

    pub async fn validate_create_container_input(
        &self,
        input: &CreateDockerContainerInput,
    ) -> Result<String, CoreError> {
        crate::ssh::build_docker_run_command(input)
    }

    pub async fn disk_usage(
        &self,
        node_id: &str,
        path: &str,
    ) -> Result<Vec<DiskUsageItemDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.disk_usage(path).await
    }

    pub async fn download_file_bytes(
        &self,
        node_id: &str,
        path: &str,
    ) -> Result<Vec<u8>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.download_file_bytes(path).await
    }

    pub async fn upload_file_bytes(
        &self,
        node_id: &str,
        path: &str,
        bytes: &[u8],
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.upload_file_bytes(path, bytes).await
    }

    pub async fn upload_file_base64(
        &self,
        node_id: &str,
        path: &str,
        content_base64: &str,
    ) -> Result<(String, usize), CoreError> {
        let bytes = crate::ssh::decode_base64_payload(content_base64)?;
        let size = bytes.len();
        let sha = self.upload_file_bytes(node_id, path, &bytes).await?;
        Ok((sha, size))
    }

    pub async fn file_op(
        &self,
        node_id: &str,
        op: &str,
        path: &str,
        target: Option<&str>,
    ) -> Result<(), CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.file_op(op, path, target).await
    }

    pub async fn list_docker_images(
        &self,
        node_id: &str,
    ) -> Result<Vec<DockerImageDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_docker_images().await
    }

    pub async fn prune_docker_images(&self, node_id: &str, all: bool) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.prune_docker_images(all).await
    }

    pub async fn remove_docker_image(
        &self,
        node_id: &str,
        image_id: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.remove_docker_image(image_id).await
    }

    pub async fn firewall_status(&self, node_id: &str) -> Result<FirewallStatusDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.firewall_status().await
    }

    pub async fn firewall_add_rule(
        &self,
        node_id: &str,
        port: u16,
        proto: &str,
        action: &str,
    ) -> Result<String, CoreError> {
        self.firewall_add_rule_ext(node_id, &port.to_string(), proto, action, None)
            .await
    }

    pub async fn firewall_add_rule_ext(
        &self,
        node_id: &str,
        port_spec: &str,
        proto: &str,
        action: &str,
        source_cidr: Option<&str>,
    ) -> Result<String, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "host ops currently require SSH transport mode".into(),
            ));
        }
        let ssh_port = node.ssh_port.unwrap_or(22) as u16;
        let ssh = self.connect_ssh_for_node(&node).await?;
        ssh.firewall_add_rule_ext(port_spec, proto, action, source_cidr, ssh_port)
            .await
    }

    pub async fn firewall_toggle(&self, node_id: &str, enable: bool) -> Result<String, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "host ops currently require SSH transport mode".into(),
            ));
        }
        let ssh_port = node.ssh_port.unwrap_or(22) as u16;
        let ssh = self.connect_ssh_for_node(&node).await?;
        ssh.firewall_toggle(enable, ssh_port).await
    }

    pub async fn security_audit(&self, node_id: &str) -> Result<SecurityAuditDto, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "security center currently requires SSH transport mode".into(),
            ));
        }
        let ssh_port = node.ssh_port.unwrap_or(22) as u16;
        let ssh = self.connect_ssh_for_node(&node).await?;
        ssh.security_audit(ssh_port).await
    }

    pub async fn security_summary(&self, node_id: &str) -> Result<SecuritySummaryDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        let (fw_res, f2b_res, clam_res, scans_res) = tokio::join!(
            ssh.firewall_status(),
            ssh.fail2ban_status(),
            ssh.clamav_status(),
            self.db.list_security_scans(node_id, 1),
        );
        let fw = fw_res.unwrap_or(FirewallStatusDto {
            backend: "none".into(),
            active: false,
            rules: Vec::new(),
            docker_exposed_ports: Vec::new(),
        });
        let f2b = f2b_res.unwrap_or(Fail2banStatusDto {
            installed: false,
            running: false,
            version: String::new(),
            jails: Vec::new(),
            config: Fail2banConfigDto {
                bantime: "1h".into(),
                findtime: "10m".into(),
                maxretry: 5,
                ignoreip: "127.0.0.1/8 ::1".into(),
            },
            recent_logs: Vec::new(),
            total_banned_all: 0,
            currently_banned_all: 0,
        });
        let clam = clam_res.unwrap_or(ClamAvStatusDto {
            installed: false,
            clamd_running: false,
            freshclam_running: false,
            version: String::new(),
            db_updated_at: String::new(),
            host_memory_mb: 0,
            recommended_mode: "on_demand".into(),
            quarantine_count: 0,
        });
        let last_scan = scans_res.ok().and_then(|mut v| v.drain(..).next());
        Ok(SecuritySummaryDto {
            firewall_backend: fw.backend,
            firewall_active: fw.active,
            firewall_rules_count: fw.rules.len(),
            docker_exposed_count: fw.docker_exposed_ports.len(),
            fail2ban_installed: f2b.installed,
            fail2ban_running: f2b.running,
            fail2ban_banned_now: f2b.currently_banned_all,
            fail2ban_banned_total: f2b.total_banned_all,
            clamav_installed: clam.installed,
            clamav_db_updated_at: clam.db_updated_at,
            clamav_quarantine_count: clam.quarantine_count,
            last_scan,
        })
    }

    pub async fn fail2ban_status(&self, node_id: &str) -> Result<Fail2banStatusDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.fail2ban_status().await
    }

    pub async fn fail2ban_update_config(
        &self,
        node_id: &str,
        cfg: &Fail2banConfigDto,
    ) -> Result<String, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "security center currently requires SSH transport mode".into(),
            ));
        }
        let ssh_port = node.ssh_port.unwrap_or(22) as u16;
        let ssh = self.connect_ssh_for_node(&node).await?;
        ssh.fail2ban_update_config(cfg, ssh_port).await
    }

    pub async fn fail2ban_ban_ip(
        &self,
        node_id: &str,
        jail: &str,
        ip: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.fail2ban_ban_ip(jail, ip).await
    }

    pub async fn fail2ban_unban_ip(
        &self,
        node_id: &str,
        jail: &str,
        ip: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.fail2ban_unban_ip(jail, ip).await
    }

    pub async fn clamav_status(&self, node_id: &str) -> Result<ClamAvStatusDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.clamav_status().await
    }

    pub async fn clamav_quarantine_file(
        &self,
        node_id: &str,
        file_path: &str,
        signature: &str,
    ) -> Result<QuarantineItemDto, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.clamav_quarantine_file(file_path, signature).await
    }

    pub async fn clamav_list_quarantine(
        &self,
        node_id: &str,
    ) -> Result<Vec<QuarantineItemDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.clamav_list_quarantine().await
    }

    pub async fn clamav_restore_quarantine(
        &self,
        node_id: &str,
        qid: &str,
    ) -> Result<String, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.clamav_restore_quarantine(qid).await
    }

    pub async fn clamav_delete_quarantine(
        &self,
        node_id: &str,
        qid: &str,
    ) -> Result<(), CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.clamav_delete_quarantine(qid).await
    }

    pub async fn firewall_delete_rule(
        &self,
        node_id: &str,
        rule_id: &str,
        port_proto: &str,
    ) -> Result<String, CoreError> {
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "host ops currently require SSH transport mode".into(),
            ));
        }
        let ssh_port = node.ssh_port.unwrap_or(22) as u16;
        let ssh = self.connect_ssh_for_node(&node).await?;
        ssh.firewall_delete_rule(rule_id, port_proto, ssh_port).await
    }

    pub async fn list_cron_jobs(&self, node_id: &str) -> Result<Vec<CronJobDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.list_cron_jobs().await
    }

    pub async fn mutate_cron(
        &self,
        node_id: &str,
        op: &str,
        index: Option<usize>,
        schedule: Option<&str>,
        command: Option<&str>,
    ) -> Result<Vec<CronJobDto>, CoreError> {
        let ssh = self.connect_ssh(node_id).await?;
        ssh.mutate_cron(op, index, schedule, command).await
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

    pub async fn host_overview(&self, node_id: &str) -> Result<HostOverviewDto, CoreError> {
        let node = self.db.get_node(node_id).await?;
        let mut overview = if node.transport_mode == "ssh" {
            let ssh = self.connect_ssh_for_node(&node).await?;
            ssh.host_overview().await?
        } else {
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            HostOverviewDto {
                docker_available: false,
                containers_total: 0,
                containers_running: 0,
                containers_stopped: 0,
                containers_unhealthy: 0,
                images_total: 0,
                images_total_bytes: 0,
                systemd_active: 0,
                systemd_failed: 0,
                failed_units: Vec::new(),
                ports_total: 0,
                ports_public: 0,
                cron_total: 0,
                firewall_backend: "none".into(),
                firewall_active: false,
                top_processes_cpu: Vec::new(),
                top_processes_mem: Vec::new(),
                top_containers: Vec::new(),
                recent_tasks: Vec::new(),
                collected_at: now_secs,
            }
        };
        overview.recent_tasks = self
            .tasks
            .list_tasks(Some(node_id), 6)
            .await
            .unwrap_or_default();
        Ok(overview)
    }

    pub async fn metrics_history(
        &self,
        node_id: &str,
        range: &str,
    ) -> Result<Vec<MetricsHistoryPointDto>, CoreError> {
        let _ = self.db.get_node(node_id).await?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let window_secs: i64 = match range.trim() {
            "6h" => 6 * 3600,
            "24h" => 24 * 3600,
            "7d" => 7 * 86400,
            _ => 3600,
        };
        self.db
            .query_metrics_history(node_id, now_ms.saturating_sub(window_secs * 1000), 160)
            .await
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
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode == "ssh" {
            let ssh = self.connect_ssh_for_node(&node).await?;
            return ssh.list_compose_projects().await;
        }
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
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode == "ssh" {
            let ssh = self.connect_ssh_for_node(&node).await?;
            return ssh.compose_action(project_dir, action, tail_lines).await;
        }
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
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode == "ssh" {
            let ssh = self.connect_ssh_for_node(&node).await?;
            return ssh
                .apply_compose(
                    &req.project_dir,
                    &req.content,
                    &req.expected_sha256,
                    req.dry_run_only,
                    req.run_up,
                )
                .await;
        }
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
        let node = self.db.get_node(node_id).await?;
        if node.transport_mode == "ssh" {
            return Ok(Vec::new());
        }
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
