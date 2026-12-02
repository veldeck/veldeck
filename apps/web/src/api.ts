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
}

export interface HostMetrics {
  timestamp_unix_ms: number;
  cpu_usage_percent: number;
  memory_used_bytes: number;
  memory_total_bytes: number;
  swap_used_bytes: number;
  swap_total_bytes: number;
  load_avg_1m: number;
  load_avg_5m: number;
  load_avg_15m: number;
  uptime_secs: number;
  net_rx_bytes: number;
  net_tx_bytes: number;
  disks: DiskMetric[];
}

export interface EnrollTokenResponse {
  id: string;
  token: string;
  server_fingerprint: string;
  expires_at: number;
  agent_wss_url: string;
  run_command: string;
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

export interface DesktopRuntimeConfig {
  mode: "local" | "remote";
  apiBaseUrl: string;
  bearerToken?: string;
}

declare global {
  interface Window {
    __TAURI_INTERNALS__?: {
      invoke?: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
    };
  }
}

let runtimeBaseUrl = "";
let runtimeBearerToken: string | null = null;

export function setRuntimeConnection(baseUrl: string, bearerToken: string | null) {
  runtimeBaseUrl = baseUrl.replace(/\/+$/, "");
  runtimeBearerToken = bearerToken;
}

export function getRuntimeBaseUrl(): string {
  return runtimeBaseUrl;
}

/// Automatically detects Tauri 2 desktop runtime and configures Local Mode (`127.0.0.1:<port>` + token).
export async function initDesktopRuntimeIfPresent(): Promise<DesktopRuntimeConfig | null> {
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return null;
  try {
    const cfg = await invoke<DesktopRuntimeConfig>("get_runtime_config");
    if (cfg && cfg.apiBaseUrl) {
      setRuntimeConnection(cfg.apiBaseUrl, cfg.bearerToken ?? null);
      return cfg;
    }
  } catch {
    // Fallback to browser same-origin mode
  }
  return null;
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
    credentials: runtimeBearerToken ? "omit" : "include",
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
  me: () => request<User>("/api/v1/auth/me"),
  login: (username: string, password: string) =>
    request<{ user: User; expires_at: number }>("/api/v1/auth/login", {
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
  }) =>
    request<NodeItem>("/api/v1/nodes/ssh", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  deleteNode: (id: string) =>
    request<void>(`/api/v1/nodes/${encodeURIComponent(id)}`, { method: "DELETE" }),
  createEnrollToken: (payload: { label?: string; ttl_secs?: number; mode: string }) =>
    request<EnrollTokenResponse>("/api/v1/enroll-tokens", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  nodeMetrics: (id: string) =>
    request<HostMetrics>(`/api/v1/nodes/${encodeURIComponent(id)}/metrics`),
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
};

export function wsUrl(path: string): string {
  if (runtimeBaseUrl) {
    const wsBase = runtimeBaseUrl.replace(/^https:/, "wss:").replace(/^http:/, "ws:");
    return `${wsBase}${path}`;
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

export function formatUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
