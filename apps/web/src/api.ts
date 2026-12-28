export interface User {
  id: string;
  username: string;
  role: "admin" | "operator" | "viewer";
  created_at: number;
}

export interface HealthInfo {
  status: string;
  version: string;
  server_fingerprint: string;
  online_agents: number;
}

export interface NodeItem {
  id: string;
  name: string;
  transport_mode: "agent" | "ssh";
  status: "online" | "offline" | "degraded";
  capability_mode: "observer" | "container" | "full";
  agent_ed25519_pk: string | null;
  ssh_host: string | null;
  ssh_port: number | null;
  ssh_user: string | null;
  ssh_host_key_fp: string | null;
  os_info: string | null;
  agent_version: string | null;
  last_seen_at: number | null;
  created_at: number;
  updated_at: number;
  tags: string[];
}

export interface DiskMetric {
  mount_point: string;
  used_bytes: number;
  total_bytes: number;
  inode_used?: number;
  inode_total?: number;
  inode_used_percent?: number;
}

export interface HostMetrics {
  timestamp_unix_ms: number;
  cpu_usage_percent: number;
  cpu_user_percent?: number;
  cpu_sys_percent?: number;
  cpu_iowait_percent?: number;
  memory_used_bytes: number;
  memory_total_bytes: number;
  memory_available_bytes?: number;
  memory_cached_bytes?: number;
  swap_used_bytes: number;
  swap_total_bytes: number;
  load_avg_1m: number;
  load_avg_5m: number;
  load_avg_15m: number;
  uptime_secs: number;
  net_rx_bytes: number;
  net_tx_bytes: number;
  disk_read_bytes?: number;
  disk_write_bytes?: number;
  tcp_established?: number;
  disks: DiskMetric[];
}

export type MetricsHistoryRange = "live" | "1h" | "6h" | "24h" | "7d";

export interface MetricsHistoryPoint {
  ts_ms: number;
  cpu_pct: number;
  cpu_iowait_pct: number;
  mem_pct: number;
  mem_used_bytes: number;
  mem_total_bytes: number;
  load_1m: number;
  net_rx_bps: number;
  net_tx_bps: number;
  disk_read_bps: number;
  disk_write_bps: number;
  tcp_established: number;
}

export interface OverviewContainerStat {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  cpu_percent: number;
  mem_percent: number;
  mem_usage: string;
}

export interface HostOverview {
  docker_available: boolean;
  containers_total: number;
  containers_running: number;
  containers_stopped: number;
  containers_unhealthy: number;
  images_total: number;
  images_total_bytes: number;
  systemd_active: number;
  systemd_failed: number;
  failed_units: string[];
  ports_total: number;
  ports_public: number;
  cron_total: number;
  firewall_backend: string;
  firewall_active: boolean;
  top_processes_cpu: ProcessInfo[];
  top_processes_mem: ProcessInfo[];
  top_containers: OverviewContainerStat[];
  recent_tasks: ServerAsyncTask[];
  collected_at: number;
}

export interface HostSystemInfo {
  hostname: string;
  os_name: string;
  kernel: string;
  arch: string;
  cpu_model: string;
  cpu_cores: number;
  primary_ip: string;
}

export interface ProcessInfo {
  pid: number;
  user: string;
  cpu_percent: number;
  mem_percent: number;
  rss_bytes: number;
  state: string;
  command: string;
}

export interface SystemdUnit {
  name: string;
  load_state: string;
  active_state: string;
  sub_state: string;
  description: string;
}

export interface ListeningPort {
  proto: string;
  local_addr: string;
  port: number;
  process: string;
  pid: number | null;
}

export interface DockerContainer {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  ports: string;
  cpu_percent: string;
  mem_usage: string;
}

export interface DiskUsageItem {
  path: string;
  size_bytes: number;
}

export interface UpdateSshNodePayload {
  name: string;
  ssh_host: string;
  ssh_port?: number;
  ssh_user: string;
  auth_type?: "private_key" | "password";
  secret?: string;
  tags?: string[];
  reset_host_key_fp?: boolean;
}

export interface DockerImage {
  id: string;
  repository: string;
  tag: string;
  size: string;
  size_bytes: number;
  created_since: string;
  in_use: boolean;
  dangling: boolean;
}

export interface ServerAsyncTask {
  id: string;
  node_id?: string | null;
  actor_id?: string | null;
  category: string;
  title: string;
  target?: string | null;
  status: "running" | "success" | "error";
  summary?: string | null;
  log_text: string;
  error?: string | null;
  created_at: number;
  finished_at?: number | null;
}

export interface DockerMount {
  mount_type: string;
  source: string;
  destination: string;
  mode: string;
  rw: boolean;
}

export interface DockerContainerNet {
  name: string;
  ip_address: string;
  gateway: string;
  mac_address: string;
}

export interface DockerContainerDetail {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  created: string;
  started_at: string;
  restart_policy: string;
  restart_count: number;
  cmd: string[];
  entrypoint: string[];
  working_dir: string;
  env: string[];
  ports: string[];
  mounts: DockerMount[];
  networks: DockerContainerNet[];
  labels: [string, string][];
}

export interface CreateDockerContainerPayload {
  name: string;
  image: string;
  pull_first?: boolean;
  ports?: string[];
  volumes?: string[];
  env?: string[];
  network?: string;
  restart_policy?: string;
  memory_mb?: number;
  cpus?: number;
  cmd?: string;
}

export interface DockerNetwork {
  id: string;
  name: string;
  driver: string;
  scope: string;
  subnet: string;
  gateway: string;
  internal: boolean;
  containers: number;
}

export interface DockerVolume {
  name: string;
  driver: string;
  mountpoint: string;
  created_at: string;
  scope: string;
}

export interface DockerDaemonConfig {
  path: string;
  exists: boolean;
  raw_json: string;
  sha256: string;
  registry_mirrors: string[];
  log_driver: string;
  log_max_size: string;
  log_max_file: string;
}

export interface FirewallRule {
  id: string;
  port_proto: string;
  action: string;
  source: string;
  raw: string;
}

export interface FirewallStatus {
  backend: string;
  active: boolean;
  rules: FirewallRule[];
  docker_exposed_ports?: string[];
}

export interface SecurityCheckItem {
  id: string;
  title: string;
  severity: "pass" | "warn" | "critical";
  detail: string;
  recommendation: string;
}

export interface SecurityAudit {
  score: number;
  checks: SecurityCheckItem[];
  checked_at: number;
}

export interface Fail2banJail {
  name: string;
  currently_failed: number;
  total_failed: number;
  currently_banned: number;
  total_banned: number;
  banned_ips: string[];
}

export interface Fail2banConfig {
  bantime: string;
  findtime: string;
  maxretry: number;
  ignoreip: string;
}

export interface Fail2banStatus {
  installed: boolean;
  running: boolean;
  version: string;
  jails: Fail2banJail[];
  config: Fail2banConfig;
  recent_logs: string[];
  total_banned_all: number;
  currently_banned_all: number;
}

export interface ClamAvThreat {
  file_path: string;
  signature: string;
}

export interface QuarantineItem {
  id: string;
  original_path: string;
  signature: string;
  quarantined_at: number;
  size_bytes: number;
}

export interface ClamAvStatus {
  installed: boolean;
  clamd_running: boolean;
  freshclam_running: boolean;
  version: string;
  db_updated_at: string;
  host_memory_mb: number;
  recommended_mode: "on_demand" | "daemon" | string;
  quarantine_count: number;
}

export interface SecurityScanRun {
  id: string;
  node_id: string;
  task_id?: string | null;
  engine: string;
  target_path: string;
  status: "running" | "clean" | "infected" | "error";
  scanned_files: number;
  infected_count: number;
  threats: ClamAvThreat[];
  summary?: string | null;
  started_at: number;
  finished_at?: number | null;
}

export interface SecuritySummary {
  firewall_backend: string;
  firewall_active: boolean;
  firewall_rules_count: number;
  docker_exposed_count: number;
  fail2ban_installed: boolean;
  fail2ban_running: boolean;
  fail2ban_banned_now: number;
  fail2ban_banned_total: number;
  clamav_installed: boolean;
  clamav_db_updated_at: string;
  clamav_quarantine_count: number;
  last_scan?: SecurityScanRun | null;
}

export interface ClamAvOverviewResponse {
  status: ClamAvStatus;
  scans: SecurityScanRun[];
  quarantine: QuarantineItem[];
}

export interface CronJob {
  index: number;
  schedule: string;
  command: string;
  enabled: boolean;
  raw: string;
}

export interface EnrollTokenResponse {
  id: string;
  token: string;
  server_fingerprint: string;
  expires_at: number;
  agent_wss_url: string;
  effective_public_url: string;
  is_loopback_url: boolean;
  install_script_url: string;
  install_command: string;
  uninstall_command: string;
  run_command: string;
}

export interface PanelSettings {
  public_url: string;
  detected_default_url: string;
  effective_public_url: string;
  agent_download_base: string;
  bundled_agent_arches: string[];
}

export interface FileEntry {
  name: string;
  is_dir: boolean;
  size: number;
  modified_unix_secs: number;
  mode: number;
}

export interface FileReadResult {
  content: string;
  sha256: string;
  size: number;
}

export interface AuditLogEntry {
  id: number;
  actor_user_id: string | null;
  node_id: string | null;
  action: string;
  target_path: string | null;
  result: string;
  summary: string | null;
  created_at: number;
}

export interface ComposeProject {
  name: string;
  project_dir: string;
  compose_file: string;
  has_git: boolean;
}

export interface CommandOutput {
  exit_code: number;
  stdout: string;
  stderr: string;
}

export interface ApplyConfigResult {
  validated: boolean;
  applied: boolean;
  new_sha256: string;
  git_commit: string;
  output: string;
}

export interface GitCommit {
  hash: string;
  author: string;
  timestamp_unix_secs: number;
  message: string;
}

export interface CaddyStatus {
  reachable: boolean;
  admin_addr: string;
  upstreams_json: string;
  config_summary: string;
}

export interface CopilotFinding {
  severity: "info" | "warn" | "critical";
  title: string;
  detail: string;
}

export interface CopilotProposal {
  title: string;
  target_path: string;
  expected_sha256: string;
  proposed_content: string;
  unified_diff: string;
  requires_mode: string;
}

export interface CopilotDiagnosis {
  mode: string;
  engine: string;
  summary: string;
  findings: CopilotFinding[];
  proposals: CopilotProposal[];
}

export interface BackupFile {
  filename: string;
  size_bytes: number;
  created_at: number;
}

export interface SetupStatus {
  initialized: boolean;
  setup_key_path: string | null;
}

export interface AuthSessionResponse {
  user: User;
  expires_at: number;
  token?: string;
}

export interface DesktopRuntimeConfig {
  mode: "local" | "remote";
  apiBaseUrl: string;
  dataDir?: string;
}

declare global {
  interface Window {
    __TAURI__?: {
      core?: {
        invoke?: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
      };
    };
    __TAURI_INTERNALS__?: {
      invoke?: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
    };
  }
}

const DESKTOP_TOKEN_STORAGE_KEY = "veldeck_desktop_session_token";

let runtimeBaseUrl = "";
let runtimeBearerToken: string | null = null;

function getTauriInvoke() {
  return window.__TAURI__?.core?.invoke ?? window.__TAURI_INTERNALS__?.invoke ?? null;
}

export function setSessionToken(token: string | null) {
  runtimeBearerToken = token;
  if (typeof window !== "undefined") {
    if (token) {
      window.localStorage.setItem(DESKTOP_TOKEN_STORAGE_KEY, token);
    } else {
      window.localStorage.removeItem(DESKTOP_TOKEN_STORAGE_KEY);
    }
  }
}

export function setRuntimeConnection(baseUrl: string, bearerToken: string | null) {
  runtimeBaseUrl = baseUrl.replace(/\/+$/, "");
  runtimeBearerToken = bearerToken;
}

export function getRuntimeBaseUrl(): string {
  return runtimeBaseUrl;
}

/// Automatically detects Tauri 2 desktop runtime and configures Local Mode (`127.0.0.1:<port>`).
export async function initDesktopRuntimeIfPresent(): Promise<DesktopRuntimeConfig | null> {
  const invoke = getTauriInvoke();
  if (!invoke) return null;
  try {
    const cfg = await invoke<DesktopRuntimeConfig>("get_runtime_config");
    if (cfg && cfg.apiBaseUrl) {
      const savedToken =
        typeof window !== "undefined" ? window.localStorage.getItem(DESKTOP_TOKEN_STORAGE_KEY) : null;
      setRuntimeConnection(cfg.apiBaseUrl, savedToken);
      return cfg;
    }
  } catch {
    // Fallback to browser same-origin mode
  }
  return null;
}

export async function openDesktopDataDir(): Promise<void> {
  const invoke = getTauriInvoke();
  if (!invoke) return;
  await invoke("open_data_dir");
}

export type DesktopWindowAction =
  | "minimize"
  | "toggle_maximize"
  | "close"
  | "hide"
  | "show"
  | "is_maximized"
  | "start_dragging";

export async function desktopWindowControl(action: DesktopWindowAction): Promise<boolean> {
  const invoke = getTauriInvoke();
  if (!invoke) return false;
  return await invoke<boolean>("window_control", { action });
}

export class ApiError extends Error {
  code: string;
  status: number;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
  };
  if (runtimeBearerToken) {
    headers["Authorization"] = `Bearer ${runtimeBearerToken}`;
  }
  const res = await fetch(`${runtimeBaseUrl}${path}`, {
    credentials: runtimeBaseUrl ? "omit" : "include",
    headers: {
      ...headers,
      ...(init?.headers as Record<string, string> | undefined),
    },
    ...init,
  });

  if (res.status === 204) {
    return undefined as T;
  }

  const data = await res.json().catch(() => null);
  if (!res.ok) {
    throw new ApiError(
      res.status,
      data?.code ?? "HTTP_ERROR",
      data?.message ?? `Request failed (${res.status})`,
    );
  }
  return data as T;
}

export const api = {
  health: () => request<HealthInfo>("/api/v1/health"),
  setupStatus: () => request<SetupStatus>("/api/v1/auth/setup-status"),
  completeSetup: (payload: { setup_key: string; username: string; password: string }) =>
    request<AuthSessionResponse>("/api/v1/auth/setup", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  me: () => request<User>("/api/v1/auth/me"),
  login: (username: string, password: string) =>
    request<AuthSessionResponse>("/api/v1/auth/login", {
      method: "POST",
      body: JSON.stringify({ username, password }),
    }),
  logout: () => request<void>("/api/v1/auth/logout", { method: "POST" }),
  listNodes: () => request<{ items: NodeItem[] }>("/api/v1/nodes?limit=100"),
  createSshNode: (payload: {
    name: string;
    ssh_host: string;
    ssh_port: number;
    ssh_user: string;
    auth_type: "private_key" | "password";
    secret: string;
    tags?: string[];
  }) =>
    request<NodeItem>("/api/v1/nodes/ssh", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  updateSshNode: (id: string, payload: UpdateSshNodePayload) =>
    request<NodeItem>(`/api/v1/nodes/${encodeURIComponent(id)}/ssh`, {
      method: "PATCH",
      body: JSON.stringify(payload),
    }),
  deleteNode: (id: string) =>
    request<void>(`/api/v1/nodes/${encodeURIComponent(id)}`, { method: "DELETE" }),
  createEnrollToken: (payload: {
    label?: string;
    ttl_secs?: number;
    mode: string;
    public_url?: string;
    save_public_url?: boolean;
  }) =>
    request<EnrollTokenResponse>("/api/v1/enroll-tokens", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  getPanelSettings: () => request<PanelSettings>("/api/v1/settings/panel"),
  updatePanelSettings: (payload: { public_url?: string; agent_download_base?: string }) =>
    request<PanelSettings>("/api/v1/settings/panel", {
      method: "PUT",
      body: JSON.stringify(payload),
    }),
  nodeMetrics: (id: string) =>
    request<HostMetrics>(`/api/v1/nodes/${encodeURIComponent(id)}/metrics`),
  systemInfo: (id: string) =>
    request<HostSystemInfo>(`/api/v1/nodes/${encodeURIComponent(id)}/system-info`),
  listProcesses: (id: string, limit = 150, sort = "cpu") =>
    request<{ items: ProcessInfo[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/processes?limit=${limit}&sort=${encodeURIComponent(sort)}`,
    ),
  signalProcess: (id: string, pid: number, signal: "TERM" | "KILL") =>
    request<void>(`/api/v1/nodes/${encodeURIComponent(id)}/processes/${pid}/signal`, {
      method: "POST",
      body: JSON.stringify({ signal }),
    }),
  listSystemdUnits: (id: string) =>
    request<{ items: SystemdUnit[] }>(`/api/v1/nodes/${encodeURIComponent(id)}/systemd/units`),
  systemdAction: (id: string, unit: string, action: "start" | "stop" | "restart" | "reload") =>
    request<{ unit: string; action: string; output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/systemd/action`,
      {
        method: "POST",
        body: JSON.stringify({ unit, action }),
      },
    ),
  systemdLogs: (id: string, unit: string, lines = 100) =>
    request<{ unit: string; logs: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/systemd/logs?unit=${encodeURIComponent(unit)}&lines=${lines}`,
    ),
  listPorts: (id: string) =>
    request<{ items: ListeningPort[] }>(`/api/v1/nodes/${encodeURIComponent(id)}/ports`),
  listDockerContainers: (id: string) =>
    request<{ available: boolean; items: DockerContainer[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/containers`,
    ),
  dockerAction: (
    id: string,
    containerId: string,
    action: "start" | "stop" | "restart" | "pause" | "unpause" | "remove" | "force_remove",
  ) =>
    request<{ container_id: string; action: string; output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/action`,
      {
        method: "POST",
        body: JSON.stringify({ container_id: containerId, action }),
      },
    ),
  inspectDockerContainer: (id: string, containerId: string) =>
    request<DockerContainerDetail>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/containers/${encodeURIComponent(containerId)}/inspect`,
    ),
  createDockerContainer: (id: string, payload: CreateDockerContainerPayload) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/containers`,
      {
        method: "POST",
        body: JSON.stringify(payload),
      },
    ),
  pullDockerImage: (id: string, image: string) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/images/pull`,
      {
        method: "POST",
        body: JSON.stringify({ image }),
      },
    ),
  listDockerNetworks: (id: string) =>
    request<{ items: DockerNetwork[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/networks`,
    ),
  createDockerNetwork: (
    id: string,
    payload: { name: string; driver?: string; subnet?: string },
  ) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/networks`,
      {
        method: "POST",
        body: JSON.stringify(payload),
      },
    ),
  removeDockerNetwork: (id: string, netId: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/networks/${encodeURIComponent(netId)}`,
      { method: "DELETE" },
    ),
  pruneDockerNetworks: (id: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/networks/prune`,
      { method: "POST" },
    ),
  listDockerVolumes: (id: string) =>
    request<{ items: DockerVolume[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/volumes`,
    ),
  createDockerVolume: (id: string, payload: { name: string; driver?: string }) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/volumes`,
      {
        method: "POST",
        body: JSON.stringify(payload),
      },
    ),
  removeDockerVolume: (id: string, name: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/volumes/${encodeURIComponent(name)}`,
      { method: "DELETE" },
    ),
  pruneDockerVolumes: (id: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/volumes/prune`,
      { method: "POST" },
    ),
  createComposeStack: (
    id: string,
    payload: { project_name: string; base_dir?: string; content: string; run_up?: boolean },
  ) =>
    request<{ project_dir: string; compose_file: string; task_id: string | null }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/compose/create`,
      {
        method: "POST",
        body: JSON.stringify(payload),
      },
    ),
  getDockerDaemonConfig: (id: string) =>
    request<DockerDaemonConfig>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/daemon-config`,
    ),
  updateDockerDaemonConfig: (
    id: string,
    payload: { raw_json: string; expected_sha256?: string; reload?: boolean },
  ) =>
    request<DockerDaemonConfig>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/daemon-config`,
      {
        method: "PUT",
        body: JSON.stringify(payload),
      },
    ),
  dockerLogs: (id: string, containerId: string, tail = 200) =>
    request<{ container_id: string; logs: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/logs?container_id=${encodeURIComponent(containerId)}&tail=${tail}`,
    ),
  listDockerImages: (id: string) =>
    request<{ items: DockerImage[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/images`,
    ),
  pruneDockerImages: (id: string, all = false) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/images/prune`,
      {
        method: "POST",
        body: JSON.stringify({ all }),
      },
    ),
  removeDockerImage: (id: string, imageId: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/docker/images/remove`,
      {
        method: "POST",
        body: JSON.stringify({ image_id: imageId }),
      },
    ),
  firewallStatus: (id: string) =>
    request<FirewallStatus>(`/api/v1/nodes/${encodeURIComponent(id)}/firewall`),
  addFirewallRule: (id: string, port: number, proto: "tcp" | "udp", action: "allow" | "deny") =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/firewall/rule`, {
      method: "POST",
      body: JSON.stringify({ port, proto, action }),
    }),
  addFirewallRuleExt: (
    id: string,
    payload: {
      port_spec: string;
      proto: "tcp" | "udp";
      action: "allow" | "deny";
      source?: string;
    },
  ) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/firewall/rule`, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  deleteFirewallRule: (id: string, ruleId: string, portProto: string) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/firewall/delete`, {
      method: "POST",
      body: JSON.stringify({ rule_id: ruleId, port_proto: portProto }),
    }),
  installFirewall: (id: string) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/firewall/install`,
      { method: "POST" },
    ),
  toggleFirewall: (id: string, enable: boolean) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/firewall/toggle`, {
      method: "POST",
      body: JSON.stringify({ enable }),
    }),
  securitySummary: (id: string) =>
    request<SecuritySummary>(`/api/v1/nodes/${encodeURIComponent(id)}/security/summary`),
  securityAudit: (id: string) =>
    request<SecurityAudit>(`/api/v1/nodes/${encodeURIComponent(id)}/security/audit`),
  fail2banStatus: (id: string) =>
    request<Fail2banStatus>(`/api/v1/nodes/${encodeURIComponent(id)}/security/fail2ban`),
  installFail2ban: (id: string) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/fail2ban/install`,
      { method: "POST" },
    ),
  updateFail2banConfig: (id: string, cfg: Fail2banConfig) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/security/fail2ban/config`, {
      method: "PUT",
      body: JSON.stringify(cfg),
    }),
  banFail2banIp: (id: string, jail: string, ip: string) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/security/fail2ban/ban`, {
      method: "POST",
      body: JSON.stringify({ jail, ip }),
    }),
  unbanFail2banIp: (id: string, jail: string, ip: string) =>
    request<{ output: string }>(`/api/v1/nodes/${encodeURIComponent(id)}/security/fail2ban/unban`, {
      method: "POST",
      body: JSON.stringify({ jail, ip }),
    }),
  clamavOverview: (id: string) =>
    request<ClamAvOverviewResponse>(`/api/v1/nodes/${encodeURIComponent(id)}/security/clamav`),
  installClamav: (id: string) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/install`,
      { method: "POST" },
    ),
  updateClamavDb: (id: string) =>
    request<{ task_id: string; task: ServerAsyncTask }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/update-db`,
      { method: "POST" },
    ),
  startClamavScan: (id: string, path: string) =>
    request<{ task_id: string; task: ServerAsyncTask; scan: SecurityScanRun }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/scan`,
      {
        method: "POST",
        body: JSON.stringify({ path }),
      },
    ),
  quarantineClamavFile: (id: string, filePath: string, signature: string) =>
    request<QuarantineItem>(`/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/quarantine`, {
      method: "POST",
      body: JSON.stringify({ file_path: filePath, signature }),
    }),
  restoreClamavQuarantine: (id: string, qid: string) =>
    request<{ output: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/quarantine/${encodeURIComponent(qid)}/restore`,
      { method: "POST" },
    ),
  deleteClamavQuarantine: (id: string, qid: string) =>
    request<void>(
      `/api/v1/nodes/${encodeURIComponent(id)}/security/clamav/quarantine/${encodeURIComponent(qid)}`,
      { method: "DELETE" },
    ),
  listCronJobs: (id: string) =>
    request<{ items: CronJob[] }>(`/api/v1/nodes/${encodeURIComponent(id)}/cron`),
  mutateCron: (
    id: string,
    payload: {
      op: "add" | "toggle" | "delete";
      index?: number;
      schedule?: string;
      command?: string;
    },
  ) =>
    request<{ items: CronJob[] }>(`/api/v1/nodes/${encodeURIComponent(id)}/cron`, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  diskUsage: (id: string, path: string) =>
    request<{ path: string; items: DiskUsageItem[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/disk-usage?path=${encodeURIComponent(path)}`,
    ),
  uploadFile: (id: string, path: string, contentBase64: string) =>
    request<{ path: string; sha256: string; size: number }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/files/upload`,
      {
        method: "POST",
        body: JSON.stringify({ path, content_base64: contentBase64 }),
      },
    ),
  fileOp: (
    id: string,
    op: "mkdir" | "rename" | "delete" | "chmod",
    path: string,
    target?: string,
  ) =>
    request<void>(`/api/v1/nodes/${encodeURIComponent(id)}/files/op`, {
      method: "POST",
      body: JSON.stringify({ op, path, target }),
    }),
  downloadFile: async (id: string, path: string) => {
    const headers: Record<string, string> = {};
    if (runtimeBearerToken) {
      headers["Authorization"] = `Bearer ${runtimeBearerToken}`;
    }
    const res = await fetch(
      `${runtimeBaseUrl}/api/v1/nodes/${encodeURIComponent(id)}/files/download?path=${encodeURIComponent(path)}`,
      {
        credentials: runtimeBaseUrl ? "omit" : "include",
        headers,
      },
    );
    if (!res.ok) {
      const data = await res.json().catch(() => null);
      throw new ApiError(
        res.status,
        data?.code ?? "HTTP_ERROR",
        data?.message ?? `Download failed (${res.status})`,
      );
    }
    const blob = await res.blob();
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = path.split("/").pop() || "download.bin";
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  },
  listFiles: (id: string, path: string) =>
    request<{ path: string; entries: FileEntry[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/files?op=list&path=${encodeURIComponent(path)}`,
    ),
  readFile: (id: string, path: string) =>
    request<{ path: string; file: FileReadResult }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/files?op=read&path=${encodeURIComponent(path)}`,
    ),
  writeFile: (id: string, path: string, content: string, expectedSha256: string) =>
    request<{ path: string; new_sha256: string }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/files`,
      {
        method: "PUT",
        body: JSON.stringify({ path, content, expected_sha256: expectedSha256 }),
      },
    ),
  listComposeProjects: (id: string) =>
    request<{ projects: ComposeProject[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/compose/projects`,
    ),
  runComposeAction: (id: string, projectDir: string, action: string, tailLines = 100) =>
    request<CommandOutput>(`/api/v1/nodes/${encodeURIComponent(id)}/compose/action`, {
      method: "POST",
      body: JSON.stringify({ project_dir: projectDir, action, tail_lines: tailLines }),
    }),
  applyCompose: (
    id: string,
    payload: {
      project_dir: string;
      content: string;
      expected_sha256?: string;
      dry_run_only?: boolean;
      run_up?: boolean;
      commit_message?: string;
    },
  ) =>
    request<ApplyConfigResult>(`/api/v1/nodes/${encodeURIComponent(id)}/compose/apply`, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  gitHistory: (id: string, path: string) =>
    request<{ commits: GitCommit[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/git/history?path=${encodeURIComponent(path)}&limit=20`,
    ),
  gitRollback: (id: string, targetPath: string, commitHash: string, reloadAfter = false) =>
    request<ApplyConfigResult>(`/api/v1/nodes/${encodeURIComponent(id)}/git/rollback`, {
      method: "POST",
      body: JSON.stringify({
        target_path: targetPath,
        commit_hash: commitHash,
        reload_after: reloadAfter,
      }),
    }),
  caddyStatus: (id: string, adminAddr = "127.0.0.1:2019") =>
    request<CaddyStatus>(
      `/api/v1/nodes/${encodeURIComponent(id)}/caddy/status?admin_addr=${encodeURIComponent(adminAddr)}`,
    ),
  applyCaddyfile: (
    id: string,
    payload: {
      caddyfile_path: string;
      content: string;
      expected_sha256?: string;
      dry_run_only?: boolean;
      reload?: boolean;
      commit_message?: string;
    },
  ) =>
    request<ApplyConfigResult>(`/api/v1/nodes/${encodeURIComponent(id)}/caddy/apply`, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  copilotDiagnose: (id: string, prompt: string, targetFile?: string) =>
    request<CopilotDiagnosis>(`/api/v1/nodes/${encodeURIComponent(id)}/copilot/diagnose`, {
      method: "POST",
      body: JSON.stringify({ prompt, target_file: targetFile || undefined }),
    }),
  listBackups: () => request<{ items: BackupFile[] }>("/api/v1/backups"),
  createBackup: () => request<BackupFile>("/api/v1/backups", { method: "POST" }),
  listAuditLogs: () => request<{ items: AuditLogEntry[] }>("/api/v1/audit-logs?limit=100"),
  listTasks: (nodeId?: string, limit = 60) => {
    const qs = new URLSearchParams();
    if (nodeId) qs.set("node_id", nodeId);
    qs.set("limit", String(limit));
    return request<{ items: ServerAsyncTask[] }>(`/api/v1/tasks?${qs.toString()}`);
  },
  getTask: (taskId: string) =>
    request<ServerAsyncTask>(`/api/v1/tasks/${encodeURIComponent(taskId)}`),
  hostOverview: (id: string) =>
    request<HostOverview>(`/api/v1/nodes/${encodeURIComponent(id)}/overview`),
  metricsHistory: (id: string, range: Exclude<MetricsHistoryRange, "live">) =>
    request<{ range: string; items: MetricsHistoryPoint[] }>(
      `/api/v1/nodes/${encodeURIComponent(id)}/metrics/history?range=${encodeURIComponent(range)}`,
    ),
};

export function wsUrl(path: string): string {
  if (runtimeBaseUrl) {
    const wsBase = runtimeBaseUrl.replace(/^https:/, "wss:").replace(/^http:/, "ws:");
    const tokenQuery = runtimeBearerToken
      ? `${path.includes("?") ? "&" : "?"}token=${encodeURIComponent(runtimeBearerToken)}`
      : "";
    return `${wsBase}${path}${tokenQuery}`;
  }
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${window.location.host}${path}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / Math.pow(1024, idx)).toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}

export function formatBytesPerSec(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 B/s";
  const units = ["B/s", "KiB/s", "MiB/s", "GiB/s"];
  const idx = Math.min(Math.floor(Math.log(bps) / Math.log(1024)), units.length - 1);
  return `${(bps / Math.pow(1024, idx)).toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}

export function formatUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
