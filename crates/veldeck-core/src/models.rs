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

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSshNodeInput {
    pub name: String,
    pub ssh_host: String,
    pub ssh_port: Option<u16>,
    pub ssh_user: String,
    pub auth_type: Option<String>,
    pub secret: Option<String>,
    pub tags: Option<Vec<String>>,
    pub reset_host_key_fp: Option<bool>,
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
    #[serde(default)]
    pub inode_used: u64,
    #[serde(default)]
    pub inode_total: u64,
    #[serde(default)]
    pub inode_used_percent: f32,
}

impl From<DiskMetrics> for DiskMetricsDto {
    fn from(d: DiskMetrics) -> Self {
        Self {
            mount_point: d.mount_point,
            used_bytes: d.used_bytes,
            total_bytes: d.total_bytes,
            inode_used: 0,
            inode_total: 0,
            inode_used_percent: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostMetricsDto {
    pub timestamp_unix_ms: i64,
    pub cpu_usage_percent: f32,
    #[serde(default)]
    pub cpu_user_percent: f32,
    #[serde(default)]
    pub cpu_sys_percent: f32,
    #[serde(default)]
    pub cpu_iowait_percent: f32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    #[serde(default)]
    pub memory_available_bytes: u64,
    #[serde(default)]
    pub memory_cached_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
    pub uptime_secs: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    #[serde(default)]
    pub disk_read_bytes: u64,
    #[serde(default)]
    pub disk_write_bytes: u64,
    #[serde(default)]
    pub tcp_established: u32,
    pub disks: Vec<DiskMetricsDto>,
}

impl From<MetricsSnapshot> for HostMetricsDto {
    fn from(m: MetricsSnapshot) -> Self {
        Self {
            timestamp_unix_ms: m.timestamp_unix_ms,
            cpu_usage_percent: m.cpu_usage_percent,
            cpu_user_percent: 0.0,
            cpu_sys_percent: 0.0,
            cpu_iowait_percent: 0.0,
            memory_used_bytes: m.memory_used_bytes,
            memory_total_bytes: m.memory_total_bytes,
            memory_available_bytes: m.memory_total_bytes.saturating_sub(m.memory_used_bytes),
            memory_cached_bytes: 0,
            swap_used_bytes: m.swap_used_bytes,
            swap_total_bytes: m.swap_total_bytes,
            load_avg_1m: m.load_avg_1m,
            load_avg_5m: m.load_avg_5m,
            load_avg_15m: m.load_avg_15m,
            uptime_secs: m.uptime_secs,
            net_rx_bytes: m.net_rx_bytes,
            net_tx_bytes: m.net_tx_bytes,
            disk_read_bytes: 0,
            disk_write_bytes: 0,
            tcp_established: 0,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostSystemInfoDto {
    pub hostname: String,
    pub os_name: String,
    pub kernel: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub primary_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfoDto {
    pub pid: u32,
    pub user: String,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub rss_bytes: u64,
    pub state: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemdUnitDto {
    pub name: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningPortDto {
    pub proto: String,
    pub local_addr: String,
    pub port: u16,
    pub process: String,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerDto {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
    pub cpu_percent: String,
    pub mem_usage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskUsageItemDto {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerImageDto {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub created_since: String,
    #[serde(default)]
    pub in_use: bool,
    #[serde(default)]
    pub dangling: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirewallRuleDto {
    pub id: String,
    pub port_proto: String,
    pub action: String,
    pub source: String,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirewallStatusDto {
    pub backend: String,
    pub active: bool,
    pub rules: Vec<FirewallRuleDto>,
    #[serde(default)]
    pub docker_exposed_ports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJobDto {
    pub index: usize,
    pub schedule: String,
    pub command: String,
    pub enabled: bool,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsyncTaskDto {
    pub id: String,
    pub node_id: Option<String>,
    pub actor_id: Option<String>,
    pub category: String,
    pub title: String,
    pub target: Option<String>,
    pub status: String,
    pub summary: Option<String>,
    pub log_text: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerMountDto {
    pub mount_type: String,
    pub source: String,
    pub destination: String,
    pub mode: String,
    pub rw: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerNetDto {
    pub name: String,
    pub ip_address: String,
    pub gateway: String,
    pub mac_address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerDetailDto {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub created: String,
    pub started_at: String,
    pub restart_policy: String,
    pub restart_count: i64,
    pub cmd: Vec<String>,
    pub entrypoint: Vec<String>,
    pub working_dir: String,
    pub env: Vec<String>,
    pub ports: Vec<String>,
    pub mounts: Vec<DockerMountDto>,
    pub networks: Vec<DockerContainerNetDto>,
    pub labels: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDockerContainerInput {
    pub name: String,
    pub image: String,
    #[serde(default)]
    pub pull_first: bool,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub volumes: Vec<String>,
    #[serde(default)]
    pub env: Vec<String>,
    pub network: Option<String>,
    pub restart_policy: Option<String>,
    pub memory_mb: Option<u64>,
    pub cpus: Option<f64>,
    pub cmd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerNetworkDto {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub scope: String,
    pub subnet: String,
    pub gateway: String,
    pub internal: bool,
    pub containers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerVolumeDto {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    pub created_at: String,
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerDaemonConfigDto {
    pub path: String,
    pub exists: bool,
    pub raw_json: String,
    pub sha256: String,
    pub registry_mirrors: Vec<String>,
    pub log_driver: String,
    pub log_max_size: String,
    pub log_max_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDockerDaemonConfigInput {
    pub raw_json: String,
    pub expected_sha256: Option<String>,
    #[serde(default)]
    pub reload: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsHistoryPointDto {
    pub ts_ms: i64,
    pub cpu_pct: f32,
    pub cpu_iowait_pct: f32,
    pub mem_pct: f32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub load_1m: f64,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub tcp_established: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverviewContainerStatDto {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub mem_usage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostOverviewDto {
    pub docker_available: bool,
    pub containers_total: u32,
    pub containers_running: u32,
    pub containers_stopped: u32,
    pub containers_unhealthy: u32,
    pub images_total: u32,
    pub images_total_bytes: u64,
    pub systemd_active: u32,
    pub systemd_failed: u32,
    pub failed_units: Vec<String>,
    pub ports_total: u32,
    pub ports_public: u32,
    pub cron_total: u32,
    pub firewall_backend: String,
    pub firewall_active: bool,
    pub top_processes_cpu: Vec<ProcessInfoDto>,
    pub top_processes_mem: Vec<ProcessInfoDto>,
    pub top_containers: Vec<OverviewContainerStatDto>,
    pub recent_tasks: Vec<AsyncTaskDto>,
    pub collected_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityCheckItemDto {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub detail: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityAuditDto {
    pub score: u32,
    pub checks: Vec<SecurityCheckItemDto>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fail2banJailDto {
    pub name: String,
    pub currently_failed: u32,
    pub total_failed: u64,
    pub currently_banned: u32,
    pub total_banned: u64,
    pub banned_ips: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fail2banConfigDto {
    pub bantime: String,
    pub findtime: String,
    pub maxretry: u32,
    pub ignoreip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fail2banStatusDto {
    pub installed: bool,
    pub running: bool,
    pub version: String,
    pub jails: Vec<Fail2banJailDto>,
    pub config: Fail2banConfigDto,
    pub recent_logs: Vec<String>,
    pub total_banned_all: u64,
    pub currently_banned_all: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClamAvThreatDto {
    pub file_path: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantineItemDto {
    pub id: String,
    pub original_path: String,
    pub signature: String,
    pub quarantined_at: i64,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClamAvStatusDto {
    pub installed: bool,
    pub clamd_running: bool,
    pub freshclam_running: bool,
    pub version: String,
    pub db_updated_at: String,
    pub host_memory_mb: u64,
    pub recommended_mode: String,
    pub quarantine_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityScanRunDto {
    pub id: String,
    pub node_id: String,
    pub task_id: Option<String>,
    pub engine: String,
    pub target_path: String,
    pub status: String,
    pub scanned_files: u64,
    pub infected_count: u64,
    pub threats: Vec<ClamAvThreatDto>,
    pub summary: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecuritySummaryDto {
    pub firewall_backend: String,
    pub firewall_active: bool,
    pub firewall_rules_count: usize,
    pub docker_exposed_count: usize,
    pub fail2ban_installed: bool,
    pub fail2ban_running: bool,
    pub fail2ban_banned_now: u32,
    pub fail2ban_banned_total: u64,
    pub clamav_installed: bool,
    pub clamav_db_updated_at: String,
    pub clamav_quarantine_count: u32,
    pub last_scan: Option<SecurityScanRunDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelSettingsDto {
    pub public_url: String,
    pub detected_default_url: String,
    pub effective_public_url: String,
    pub agent_download_base: String,
    pub bundled_agent_arches: Vec<String>,
}
