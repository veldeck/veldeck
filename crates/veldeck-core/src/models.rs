use serde::{Deserialize, Serialize};
use veldeck_proto::v1::{CapabilityMode, DiskMetrics, FileEntry, MetricsSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub role: String,
    pub created_at: i64,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }

    pub fn can_operate(&self) -> bool {
        matches!(self.role.as_str(), "admin" | "operator")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub transport_mode: String,
    pub status: String,
    pub capability_mode: String,
    pub agent_ed25519_pk: Option<String>,
    pub ssh_host: Option<String>,
    pub ssh_port: Option<i64>,
    pub ssh_user: Option<String>,
    pub ssh_host_key_fp: Option<String>,
    pub os_info: Option<String>,
    pub agent_version: Option<String>,
    pub last_seen_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSshNodeInput {
    pub name: String,
    pub ssh_host: String,
    pub ssh_port: Option<u16>,
    pub ssh_user: String,
    pub auth_type: String,
    pub secret: String,
    pub ssh_host_key_fp: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnrollmentTokenCreated {
    pub id: String,
    pub token: String,
    pub server_fingerprint: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditLogEntry {
    pub id: i64,
    pub actor_user_id: Option<String>,
    pub node_id: Option<String>,
    pub action: String,
    pub target_path: Option<String>,
    pub result: String,
    pub summary: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskMetricsDto {
    pub mount_point: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
}

impl From<DiskMetrics> for DiskMetricsDto {
    fn from(d: DiskMetrics) -> Self {
        Self {
            mount_point: d.mount_point,
            used_bytes: d.used_bytes,
            total_bytes: d.total_bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostMetricsDto {
    pub timestamp_unix_ms: i64,
    pub cpu_usage_percent: f32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
    pub uptime_secs: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub disks: Vec<DiskMetricsDto>,
}

impl From<MetricsSnapshot> for HostMetricsDto {
    fn from(m: MetricsSnapshot) -> Self {
        Self {
            timestamp_unix_ms: m.timestamp_unix_ms,
            cpu_usage_percent: m.cpu_usage_percent,
            memory_used_bytes: m.memory_used_bytes,
            memory_total_bytes: m.memory_total_bytes,
            swap_used_bytes: m.swap_used_bytes,
            swap_total_bytes: m.swap_total_bytes,
            load_avg_1m: m.load_avg_1m,
            load_avg_5m: m.load_avg_5m,
            load_avg_15m: m.load_avg_15m,
            uptime_secs: m.uptime_secs,
            net_rx_bytes: m.net_rx_bytes,
            net_tx_bytes: m.net_tx_bytes,
            disks: m.disks.into_iter().map(DiskMetricsDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntryDto {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_unix_secs: i64,
    pub mode: u32,
}

impl From<FileEntry> for FileEntryDto {
    fn from(e: FileEntry) -> Self {
        Self {
            name: e.name,
            is_dir: e.is_dir,
            size: e.size,
            modified_unix_secs: e.modified_unix_secs,
            mode: e.mode,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileReadDto {
    pub content: String,
    pub sha256: String,
    pub size: u64,
}

pub fn capability_mode_to_str(mode: CapabilityMode) -> &'static str {
    match mode {
        CapabilityMode::Observer => "observer",
        CapabilityMode::Container => "container",
        CapabilityMode::Full => "full",
        CapabilityMode::Unspecified => "observer",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeProjectDto {
    pub name: String,
    pub project_dir: String,
    pub compose_file: String,
    pub has_git: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandOutputDto {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyConfigDto {
    pub validated: bool,
    pub applied: bool,
    pub new_sha256: String,
    pub git_commit: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommitDto {
    pub hash: String,
    pub author: String,
    pub timestamp_unix_secs: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaddyStatusDto {
    pub reachable: bool,
    pub admin_addr: String,
    pub upstreams_json: String,
    pub config_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFileDto {
    pub filename: String,
    pub size_bytes: u64,
    pub created_at: i64,
}
