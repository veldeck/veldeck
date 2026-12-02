import { useEffect, useState } from "react";
import {
  Activity,
  Check,
  Copy,
  Database as DbIcon,
  FileCode2,
  KeyRound,
  Layers,
  LogOut,
  Plus,
  ScrollText,
  Server,
  Shield,
  Sparkles,
  Terminal as TerminalIcon,
} from "lucide-react";
import {
  api,
  ApiError,
  formatBytes,
  initDesktopRuntimeIfPresent,
  setRuntimeConnection,
  type AuditLogEntry,
  type BackupFile,
  type DesktopRuntimeConfig,
  type EnrollTokenResponse,
  type HealthInfo,
  type NodeItem,
  type User,
} from "./api";
import { MetricsView } from "./components/MetricsView";
import { TerminalView } from "./components/TerminalView";
import { FilesView } from "./components/FilesView";
import { ServicesView } from "./components/ServicesView";
import { CopilotView } from "./components/CopilotView";

type Tab = "overview" | "terminal" | "files" | "services" | "copilot";
type MainView = "node" | "audit" | "backups";

export default function App() {
  const [desktopCfg, setDesktopCfg] = useState<DesktopRuntimeConfig | null>(null);
  const [remoteUrlInput, setRemoteUrlInput] = useState("");
  const [user, setUser] = useState<User | null>(null);
  const [health, setHealth] = useState<HealthInfo | null>(null);
  const [authChecked, setAuthChecked] = useState(false);

  const [username, setUsername] = useState("admin");
  const [password, setPassword] = useState("");
  const [loginError, setLoginError] = useState<string | null>(null);
  const [loggingIn, setLoggingIn] = useState(false);

  const [nodes, setNodes] = useState<NodeItem[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("overview");
  const [mainView, setMainView] = useState<MainView>("node");
  const [auditLogs, setAuditLogs] = useState<AuditLogEntry[]>([]);
  const [backups, setBackups] = useState<BackupFile[]>([]);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);

  // Modals
  const [showEnroll, setShowEnroll] = useState(false);
  const [enrollLabel, setEnrollLabel] = useState("");
  const [enrollMode, setEnrollMode] = useState<"observer" | "container" | "full">("observer");
  const [enrollResult, setEnrollResult] = useState<EnrollTokenResponse | null>(null);
  const [copied, setCopied] = useState(false);

  const [showSsh, setShowSsh] = useState(false);
  const [sshForm, setSshForm] = useState({
    name: "",
    ssh_host: "",
    ssh_port: 22,
    ssh_user: "root",
    auth_type: "private_key" as "private_key" | "password",
    secret: "",
  });
  const [modalError, setModalError] = useState<string | null>(null);

  const refreshNodes = async () => {
    const res = await api.listNodes();
    setNodes(res.items);
    if (!selectedId && res.items.length > 0) {
      setSelectedId(res.items[0].id);
    }
  };

  useEffect(() => {
    void (async () => {
      const cfg = await initDesktopRuntimeIfPresent();
      if (cfg) setDesktopCfg(cfg);
      void api.health().then(setHealth).catch(() => {});
      try {
        const u = await api.me();
        setUser(u);
        await refreshNodes();
      } catch {
        setUser(null);
      } finally {
        setAuthChecked(true);
      }
    })();
  }, []);

  useEffect(() => {
    if (!user) return;
    const timer = window.setInterval(() => {
      void refreshNodes().catch(() => {});
    }, 5000);
    return () => window.clearInterval(timer);
  }, [user, selectedId]);

  const switchRemoteServer = async () => {
    setRuntimeConnection(remoteUrlInput.trim(), null);
    setUser(null);
    setHealth(null);
    void api.health().then(setHealth).catch(() => {});
  };

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoggingIn(true);
    setLoginError(null);
    try {
      const res = await api.login(username, password);
      setUser(res.user);
      setPassword("");
      await refreshNodes();
    } catch (err) {
      setLoginError(err instanceof ApiError ? err.message : "Login failed");
    } finally {
      setLoggingIn(false);
    }
  };

  const handleLogout = async () => {
    await api.logout().catch(() => {});
    setUser(null);
    setNodes([]);
    setSelectedId(null);
  };

  const handleGenerateEnroll = async () => {
    setModalError(null);
    try {
      const res = await api.createEnrollToken({
        label: enrollLabel || undefined,
        ttl_secs: 900,
        mode: enrollMode,
      });
      setEnrollResult(res);
    } catch (err) {
      setModalError(err instanceof ApiError ? err.message : String(err));
    }
  };

  const handleCreateSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    setModalError(null);
    try {
      const created = await api.createSshNode(sshForm);
      setShowSsh(false);
      setSshForm({
        name: "",
        ssh_host: "",
        ssh_port: 22,
        ssh_user: "root",
        auth_type: "private_key",
        secret: "",
      });
      await refreshNodes();
      setSelectedId(created.id);
      setMainView("node");
    } catch (err) {
      setModalError(err instanceof ApiError ? err.message : String(err));
    }
  };

  const handleDeleteNode = async (id: string) => {
    await api.deleteNode(id);
    if (selectedId === id) setSelectedId(null);
    await refreshNodes();
  };

  const openAuditView = async () => {
    setMainView("audit");
    try {
      const res = await api.listAuditLogs();
      setAuditLogs(res.items);
    } catch {
      setAuditLogs([]);
    }
  };

  const openBackupsView = async () => {
    setMainView("backups");
    setBackupMsg(null);
    try {
      const res = await api.listBackups();
      setBackups(res.items);
    } catch {
      setBackups([]);
    }
  };

  const handleCreateBackup = async () => {
    setBackupMsg(null);
    try {
      const created = await api.createBackup();
      setBackupMsg(`Created online WAL snapshot: ${created.filename} (${formatBytes(created.size_bytes)})`);
      const res = await api.listBackups();
      setBackups(res.items);
    } catch (err) {
      setBackupMsg(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    }
  };

  if (!authChecked) {
    return (
      <div className="flex h-full items-center justify-center bg-zinc-950 text-sm text-zinc-500">
        Loading Veldeck...
      </div>
    );
  }

  if (!user) {
    return (
      <div className="flex min-h-full items-center justify-center bg-zinc-950 p-4">
        <form
          onSubmit={(e) => void handleLogin(e)}
          className="w-full max-w-sm space-y-4 rounded-xl border border-zinc-800 bg-zinc-900/70 p-6 shadow-2xl"
        >
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-emerald-500/15 text-emerald-400">
              <Server className="h-5 w-5" />
            </div>
            <div>
              <h1 className="text-lg font-semibold tracking-tight text-zinc-100">Veldeck</h1>
              <p className="text-xs text-zinc-400">Ultra-lightweight Rust Server Deck</p>
            </div>
          </div>

          {desktopCfg && (
            <div className="space-y-1.5 rounded border border-zinc-800 bg-zinc-950 p-2.5 text-[11px]">
              <div className="text-zinc-400">Desktop Remote Server URL (optional):</div>
              <div className="flex gap-1.5">
                <input
                  value={remoteUrlInput}
                  onChange={(e) => setRemoteUrlInput(e.target.value)}
                  placeholder="https://deck.example.com"
                  className="flex-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 font-mono text-xs"
                />
                <button
                  type="button"
                  onClick={() => void switchRemoteServer()}
                  className="rounded bg-zinc-800 px-2 py-1 text-zinc-200 hover:bg-zinc-700"
                >
                  Use
                </button>
              </div>
            </div>
          )}

          {loginError && (
            <div className="rounded border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
              {loginError}
            </div>
          )}

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">Username</label>
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              required
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">Password</label>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          </div>

          <button
            type="submit"
            disabled={loggingIn}
            className="w-full rounded-lg bg-emerald-600 py-2 text-sm font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
          >
            {loggingIn ? "Signing in..." : "Sign in"}
          </button>

          {health && (
            <div className="border-t border-zinc-800 pt-3 font-mono text-[11px] text-zinc-500">
              v{health.version} · fp {health.server_fingerprint.slice(0, 16)}…
            </div>
          )}
        </form>
      </div>
    );
  }

  const selectedNode = nodes.find((n) => n.id === selectedId) ?? null;

  return (
    <div className="flex h-full bg-zinc-950 text-zinc-100">
      {/* Sidebar */}
      <aside className="flex w-68 shrink-0 flex-col border-r border-zinc-800 bg-zinc-900/40">
        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3.5">
          <div className="flex items-center gap-2">
            <Server className="h-4 w-4 text-emerald-400" />
            <span className="font-semibold tracking-tight">Veldeck</span>
          </div>
          <span className="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400">
            {desktopCfg ? desktopCfg.mode : `v${health?.version ?? "0.1.0"}`}
          </span>
        </div>

        {user.role === "admin" && (
          <div className="grid grid-cols-2 gap-2 border-b border-zinc-800 p-3">
            <button
              onClick={() => {
                setEnrollResult(null);
                setModalError(null);
                setShowEnroll(true);
              }}
              className="flex items-center justify-center gap-1 rounded-md bg-emerald-600 px-2 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
            >
              <Plus className="h-3.5 w-3.5" />
              Agent
            </button>
            <button
              onClick={() => {
                setModalError(null);
                setShowSsh(true);
              }}
              className="flex items-center justify-center gap-1 rounded-md border border-zinc-700 bg-zinc-800 px-2 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-700"
            >
              <KeyRound className="h-3.5 w-3.5" />
              SSH
            </button>
          </div>
        )}

        <div className="flex-1 space-y-1 overflow-y-auto p-2">
          <div className="px-2 py-1 text-[11px] font-medium uppercase tracking-wider text-zinc-500">
            Fleet ({nodes.length})
          </div>
          {nodes.map((node) => (
            <button
              key={node.id}
              onClick={() => {
                setSelectedId(node.id);
                setMainView("node");
              }}
              className={`flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left text-xs transition ${
                mainView === "node" && selectedId === node.id
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:bg-zinc-800/50 hover:text-zinc-200"
              }`}
            >
              <span className="flex items-center gap-2 truncate">
                <span
                  className={`h-2 w-2 shrink-0 rounded-full ${
                    node.status === "online" ? "bg-emerald-400" : "bg-zinc-600"
                  }`}
                />
                <span className="truncate font-medium">{node.name}</span>
              </span>
              <span className="ml-2 shrink-0 font-mono text-[10px] text-zinc-500">
                {node.transport_mode}
              </span>
            </button>
          ))}
          {nodes.length === 0 && (
            <div className="px-2.5 py-6 text-center text-xs text-zinc-500">
              No hosts enrolled yet.
            </div>
          )}
        </div>

        <div className="space-y-1 border-t border-zinc-800 p-2">
          {user.role === "admin" && (
            <>
              <button
                onClick={() => void openBackupsView()}
                className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs ${
                  mainView === "backups"
                    ? "bg-zinc-800 text-zinc-100"
                    : "text-zinc-400 hover:bg-zinc-800/50"
                }`}
              >
                <DbIcon className="h-3.5 w-3.5" />
                Backups
              </button>
              <button
                onClick={() => void openAuditView()}
                className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs ${
                  mainView === "audit"
                    ? "bg-zinc-800 text-zinc-100"
                    : "text-zinc-400 hover:bg-zinc-800/50"
                }`}
              >
                <ScrollText className="h-3.5 w-3.5" />
                Audit Logs
              </button>
            </>
          )}
          <div className="flex items-center justify-between px-2.5 py-1.5 text-xs text-zinc-400">
            <span className="flex items-center gap-1.5 truncate">
              <Shield className="h-3.5 w-3.5 text-emerald-400" />
              {user.username} ({user.role})
            </span>
            <button
              onClick={() => void handleLogout()}
              className="rounded p-1 hover:bg-zinc-800 hover:text-zinc-100"
              title="Sign out"
            >
              <LogOut className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </aside>

      {/* Main content */}
      <main className="flex flex-1 flex-col overflow-hidden">
        {mainView === "backups" ? (
          <div className="flex-1 space-y-4 overflow-y-auto p-6">
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-base font-semibold">Control Plane Backups (SQLite WAL)</h2>
                <p className="text-xs text-zinc-400">
                  Uses SQLite <code>VACUUM INTO</code> for consistent online snapshots. Keep{" "}
                  <code>master.key</code> backed up offline separately.
                </p>
              </div>
              <button
                onClick={() => void handleCreateBackup()}
                className="rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
              >
                Create Online Snapshot
              </button>
            </div>
            {backupMsg && (
              <div className="rounded border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 font-mono text-xs text-emerald-300">
                {backupMsg}
              </div>
            )}
            <div className="overflow-hidden rounded-lg border border-zinc-800">
              <table className="w-full text-left text-xs">
                <thead className="bg-zinc-900 text-zinc-400">
                  <tr>
                    <th className="px-3 py-2">Snapshot File</th>
                    <th className="px-3 py-2">Size</th>
                    <th className="px-3 py-2">Created</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-800 font-mono">
                  {backups.map((b) => (
                    <tr key={b.filename}>
                      <td className="px-3 py-2 text-zinc-200">{b.filename}</td>
                      <td className="px-3 py-2 text-zinc-400">{formatBytes(b.size_bytes)}</td>
                      <td className="px-3 py-2 text-zinc-400">
                        {new Date(b.created_at * 1000).toLocaleString()}
                      </td>
                    </tr>
                  ))}
                  {backups.length === 0 && (
                    <tr>
                      <td colSpan={3} className="px-3 py-6 text-center text-zinc-500">
                        No snapshots created yet.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        ) : mainView === "audit" ? (
          <div className="flex-1 overflow-y-auto p-6">
            <h2 className="mb-4 text-base font-semibold">Audit Logs</h2>
            <div className="overflow-hidden rounded-lg border border-zinc-800">
              <table className="w-full text-left text-xs">
                <thead className="bg-zinc-900 text-zinc-400">
                  <tr>
                    <th className="px-3 py-2">Time</th>
                    <th className="px-3 py-2">Action</th>
                    <th className="px-3 py-2">Result</th>
                    <th className="px-3 py-2">Target / Summary</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-800 font-mono">
                  {auditLogs.map((log) => (
                    <tr key={log.id} className="hover:bg-zinc-900/50">
                      <td className="px-3 py-2 text-zinc-400">
                        {new Date(log.created_at * 1000).toLocaleString()}
                      </td>
                      <td className="px-3 py-2 text-zinc-200">{log.action}</td>
                      <td className="px-3 py-2">
                        <span
                          className={
                            log.result === "ok"
                              ? "text-emerald-400"
                              : log.result === "denied"
                                ? "text-amber-400"
                                : "text-red-400"
                          }
                        >
                          {log.result}
                        </span>
                      </td>
                      <td className="px-3 py-2 text-zinc-400">
                        {log.target_path ?? log.summary ?? "—"}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        ) : !selectedNode ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-2 text-zinc-500">
            <Server className="h-8 w-8 text-zinc-700" />
            <p className="text-sm">Select a host or enroll a new NAT agent / SSH server.</p>
          </div>
        ) : (
          <>
            <header className="flex items-center gap-1 border-b border-zinc-800 px-6 pt-3">
              {(
                [
                  ["overview", "Overview", Activity],
                  ["terminal", "Terminal", TerminalIcon],
                  ["files", "Files", FileCode2],
                  ["services", "Services", Layers],
                  ["copilot", "AI Copilot", Sparkles],
                ] as const
              ).map(([key, label, Icon]) => (
                <button
                  key={key}
                  onClick={() => setTab(key)}
                  className={`flex items-center gap-1.5 border-b-2 px-3 pb-2.5 text-xs font-medium transition ${
                    tab === key
                      ? "border-emerald-500 text-emerald-300"
                      : "border-transparent text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  <Icon className="h-3.5 w-3.5" />
                  {label}
                </button>
              ))}
            </header>

            <div className="flex-1 overflow-y-auto p-6">
              {tab === "overview" && (
                <MetricsView
                  node={selectedNode}
                  isAdmin={user.role === "admin"}
                  onDelete={handleDeleteNode}
                />
              )}
              {tab === "terminal" && (
                <TerminalView
                  nodeId={selectedNode.id}
                  capabilityMode={selectedNode.capability_mode}
                  transportMode={selectedNode.transport_mode}
                />
              )}
              {tab === "files" && <FilesView nodeId={selectedNode.id} />}
              {tab === "services" && <ServicesView nodeId={selectedNode.id} />}
              {tab === "copilot" && <CopilotView nodeId={selectedNode.id} />}
            </div>
          </>
        )}
      </main>

      {/* Enroll Agent Modal */}
      {showEnroll && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
          <div className="w-full max-w-lg space-y-4 rounded-xl border border-zinc-800 bg-zinc-900 p-5">
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold">Enroll Reverse-Tunnel Agent</h3>
              <button
                onClick={() => setShowEnroll(false)}
                className="text-xs text-zinc-400 hover:text-zinc-200"
              >
                Close
              </button>
            </div>
            {modalError && <div className="text-xs text-red-400">{modalError}</div>}

            {!enrollResult ? (
              <div className="space-y-3">
                <div className="space-y-1">
                  <label className="text-xs text-zinc-400">Node Label (optional)</label>
                  <input
                    value={enrollLabel}
                    onChange={(e) => setEnrollLabel(e.target.value)}
                    placeholder="e.g. home-nas"
                    className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                  />
                </div>
                <div className="space-y-1">
                  <label className="text-xs text-zinc-400">Local Capability Mode</label>
                  <select
                    value={enrollMode}
                    onChange={(e) =>
                      setEnrollMode(e.target.value as "observer" | "container" | "full")
                    }
                    className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                  >
                    <option value="observer">observer (read-only telemetry)</option>
                    <option value="container">container (scoped Compose policy)</option>
                    <option value="full">full (PTY, files, full admin)</option>
                  </select>
                </div>
                <button
                  onClick={() => void handleGenerateEnroll()}
                  className="w-full rounded bg-emerald-600 py-2 text-xs font-medium text-white hover:bg-emerald-500"
                >
                  Generate Single-Use Enrollment Command
                </button>
              </div>
            ) : (
              <div className="space-y-3">
                <p className="text-xs text-zinc-400">
                  Run this on the target Linux host (token expires in 15 minutes, single-use):
                </p>
                <div className="relative rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] break-all text-emerald-300">
                  {enrollResult.run_command}
                  <button
                    onClick={() => {
                      void navigator.clipboard.writeText(enrollResult.run_command);
                      setCopied(true);
                      window.setTimeout(() => setCopied(false), 1500);
                    }}
                    className="mt-2 flex items-center gap-1 rounded bg-zinc-800 px-2 py-1 text-[11px] text-zinc-200 hover:bg-zinc-700"
                  >
                    {copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
                    {copied ? "Copied" : "Copy command"}
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Add SSH Node Modal */}
      {showSsh && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
          <form
            onSubmit={(e) => void handleCreateSsh(e)}
            className="w-full max-w-lg space-y-3 rounded-xl border border-zinc-800 bg-zinc-900 p-5"
          >
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold">Add Zero-Install SSH Host</h3>
              <button
                type="button"
                onClick={() => setShowSsh(false)}
                className="text-xs text-zinc-400 hover:text-zinc-200"
              >
                Close
              </button>
            </div>
            {modalError && <div className="text-xs text-red-400">{modalError}</div>}

            <div className="grid grid-cols-2 gap-3">
              <input
                required
                placeholder="Display Name"
                value={sshForm.name}
                onChange={(e) => setSshForm({ ...sshForm, name: e.target.value })}
                className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />
              <input
                required
                placeholder="Host / IP"
                value={sshForm.ssh_host}
                onChange={(e) => setSshForm({ ...sshForm, ssh_host: e.target.value })}
                className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />
              <input
                required
                placeholder="Username"
                value={sshForm.ssh_user}
                onChange={(e) => setSshForm({ ...sshForm, ssh_user: e.target.value })}
                className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />
              <input
                type="number"
                required
                value={sshForm.ssh_port}
                onChange={(e) => setSshForm({ ...sshForm, ssh_port: Number(e.target.value) })}
                className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />
            </div>

            <select
              value={sshForm.auth_type}
              onChange={(e) =>
                setSshForm({
                  ...sshForm,
                  auth_type: e.target.value as "private_key" | "password",
                })
              }
              className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
            >
              <option value="private_key">SSH Private Key (PEM / OpenSSH)</option>
              <option value="password">Password</option>
            </select>

            <textarea
              required
              rows={4}
              placeholder={
                sshForm.auth_type === "private_key"
                  ? "-----BEGIN OPENSSH PRIVATE KEY-----..."
                  : "SSH Password (encrypted at rest with XChaCha20-Poly1305)"
              }
              value={sshForm.secret}
              onChange={(e) => setSshForm({ ...sshForm, secret: e.target.value })}
              className="w-full rounded border border-zinc-700 bg-zinc-950 p-2.5 font-mono text-xs"
            />

            <button
              type="submit"
              className="w-full rounded bg-emerald-600 py-2 text-xs font-medium text-white hover:bg-emerald-500"
            >
              Save SSH Host
            </button>
          </form>
        </div>
      )}
    </div>
  );
}
