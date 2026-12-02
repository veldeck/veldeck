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
  const res = await fetch(path, {
    credentials: "include",
    headers: {
      "Content-Type": "application/json",
      ...(init?.headers ?? {}),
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
  listAuditLogs: () => request<{ items: AuditLogEntry[] }>("/api/v1/audit-logs?limit=100"),
};

export function wsUrl(path: string): string {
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
