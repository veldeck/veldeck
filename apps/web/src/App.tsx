import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  Activity,
  Ban,
  Box,
  Bug,
  Check,
  ChevronDown,
  Clock,
  Cog,
  Copy,
  Database as DbIcon,
  FileCode2,
  Flame,
  FolderOpen,
  Globe,
  HardDrive,
  HelpCircle,
  KeyRound,
  Layers,
  ListChecks,
  Loader2,
  LogOut,
  Network,
  PanelLeft,
  Pencil,
  Plus,
  Radio,
  RefreshCw,
  ScrollText,
  Search,
  Server,
  Settings,
  Shield,
  ShieldCheck,
  Sparkles,
  Terminal as TerminalIcon,
  Trash2,
  X,
} from "lucide-react";
import {
  api,
  ApiError,
  formatBytes,
  initDesktopRuntimeIfPresent,
  openDesktopDataDir,
  setRuntimeConnection,
  setSessionToken,
  type AuditLogEntry,
  type BackupFile,
  type DesktopRuntimeConfig,
  type EnrollTokenResponse,
  type HealthInfo,
  type NodeItem,
  type PanelSettings,
  type SetupStatus,
  type User,
} from "./api";
import { MetricsView } from "./components/MetricsView";
import { HostOpsView, type OpsSection } from "./components/HostOpsView";
import { DockerView, type DockerSubTab } from "./components/DockerView";
import { SecurityView, type SecuritySubTab } from "./components/SecurityView";
import { TerminalView } from "./components/TerminalView";
import { FilesView } from "./components/FilesView";
import { ServicesView } from "./components/ServicesView";
import { CopilotView } from "./components/CopilotView";
import { TitleBar } from "./components/TitleBar";
import { useI18n } from "./i18n";
import { TaskCenterDrawer, TopRightToastViewport, useTasks } from "./tasks";

type Tab = "overview" | "docker" | "security" | "caddy" | "files" | "ops" | "terminal" | "copilot";

type WorkbenchTab =
  | { id: string; kind: "node"; nodeId: string }
  | { id: "backups"; kind: "backups" }
  | { id: "audit"; kind: "audit" }
  | { id: "settings"; kind: "settings" };

interface PaletteAction {
  id: string;
  label: string;
  hint?: string;
  run: () => void;
}

export default function App() {
  const { t, toggleLocale } = useI18n();
  const { pushToast, runningCount, openTaskCenter } = useTasks();

  const [desktopCfg, setDesktopCfg] = useState<DesktopRuntimeConfig | null>(null);
  const [showRemoteSwitcher, setShowRemoteSwitcher] = useState(false);
  const [remoteUrlInput, setRemoteUrlInput] = useState("");
  const [setupStatus, setSetupStatus] = useState<SetupStatus | null>(null);
  const [setupKeyInput, setSetupKeyInput] = useState("");
  const [setupPassword, setSetupPassword] = useState("");
  const [setupConfirmPassword, setSetupConfirmPassword] = useState("");
  const [setupError, setSetupError] = useState<string | null>(null);
  const [settingUp, setSettingUp] = useState(false);
  const [copiedKeyPath, setCopiedKeyPath] = useState(false);
  const [user, setUser] = useState<User | null>(null);
  const [health, setHealth] = useState<HealthInfo | null>(null);
  const [authChecked, setAuthChecked] = useState(false);

  const [username, setUsername] = useState("admin");
  const [password, setPassword] = useState("");
  const [loginError, setLoginError] = useState<string | null>(null);
  const [loggingIn, setLoggingIn] = useState(false);

  const [nodes, setNodes] = useState<NodeItem[]>([]);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [nodeFilter, setNodeFilter] = useState("");
  const [openTabs, setOpenTabs] = useState<WorkbenchTab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [nodeSubTabs, setNodeSubTabs] = useState<Record<string, Tab>>({});
  const [visitedSubTabs, setVisitedSubTabs] = useState<Record<string, Partial<Record<Tab, boolean>>>>({});
  const [nodeOpsSections, setNodeOpsSections] = useState<Record<string, OpsSection>>({});
  const [nodeDockerTabs, setNodeDockerTabs] = useState<Record<string, DockerSubTab>>({});
  const [nodeSecurityTabs, setNodeSecurityTabs] = useState<Record<string, SecuritySubTab>>({});
  const [hostSwitcherOpen, setHostSwitcherOpen] = useState(false);
  const [nodeFilesPaths, setNodeFilesPaths] = useState<Record<string, string>>({});
  const [splitTerminalOpen, setSplitTerminalOpen] = useState(false);
  const [splitTerminalHeight, setSplitTerminalHeight] = useState(280);
  const draggingSplitRef = useRef<{ startY: number; startH: number } | null>(null);
  const [auditLogs, setAuditLogs] = useState<AuditLogEntry[]>([]);
  const [backups, setBackups] = useState<BackupFile[]>([]);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [panelSettings, setPanelSettings] = useState<PanelSettings | null>(null);
  const [settingsPublicUrl, setSettingsPublicUrl] = useState("");
  const [settingsAgentMirror, setSettingsAgentMirror] = useState("");
  const [settingsSaving, setSettingsSaving] = useState(false);
  const [settingsMsg, setSettingsMsg] = useState<string | null>(null);
  const [settingsError, setSettingsError] = useState<string | null>(null);

  // Desktop UX overlays
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number; node: NodeItem } | null>(
    null,
  );
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  const paletteInputRef = useRef<HTMLInputElement | null>(null);

  // Modals
  const [showEnroll, setShowEnroll] = useState(false);
  const [enrollLabel, setEnrollLabel] = useState("");
  const [enrollMode, setEnrollMode] = useState<"observer" | "container" | "full">("full");
  const [enrollPublicUrl, setEnrollPublicUrl] = useState("");
  const [enrollSaveAsDefault, setEnrollSaveAsDefault] = useState(false);
  const [enrollGenerating, setEnrollGenerating] = useState(false);
  const [enrollResult, setEnrollResult] = useState<EnrollTokenResponse | null>(null);
  const [copied, setCopied] = useState(false);
  const [copiedUninstall, setCopiedUninstall] = useState(false);
  const [copiedManual, setCopiedManual] = useState(false);

  const [showSsh, setShowSsh] = useState(false);
  const [sshForm, setSshForm] = useState({
    name: "",
    ssh_host: "",
    ssh_port: 22,
    ssh_user: "root",
    auth_type: "private_key" as "private_key" | "password",
    secret: "",
    tagsText: "",
  });
  const [editingSshNode, setEditingSshNode] = useState<NodeItem | null>(null);
  const [editSshForm, setEditSshForm] = useState({
    name: "",
    ssh_host: "",
    ssh_port: 22,
    ssh_user: "root",
    auth_type: "private_key" as "private_key" | "password",
    secret: "",
    tagsText: "",
    reset_host_key_fp: false,
  });
  const [deleteTargetNode, setDeleteTargetNode] = useState<NodeItem | null>(null);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const [pendingTermCmd, setPendingTermCmd] = useState<{
    nodeId: string;
    id: number;
    command: string;
  } | null>(null);
  const [modalError, setModalError] = useState<string | null>(null);

  const openNodeTab = (nodeId: string, subTab?: Tab) => {
    const tabId = `node:${nodeId}`;
    setOpenTabs((prev) =>
      prev.some((tItem) => tItem.id === tabId)
        ? prev
        : [...prev, { id: tabId, kind: "node", nodeId }],
    );
    setActiveTabId(tabId);
    if (subTab) {
      setNodeSubTabs((prev) => ({ ...prev, [nodeId]: subTab }));
    }
  };

  const openNodeDocker = (nodeId: string, sub: DockerSubTab) => {
    setNodeDockerTabs((prev) => ({ ...prev, [nodeId]: sub }));
    openNodeTab(nodeId, "docker");
  };

  const openNodeSecurity = (nodeId: string, sub: SecuritySubTab) => {
    setNodeSecurityTabs((prev) => ({ ...prev, [nodeId]: sub }));
    openNodeTab(nodeId, "security");
  };

  const openNodeOps = (nodeId: string, section: OpsSection) => {
    if (section === "docker") {
      openNodeDocker(nodeId, "containers");
      return;
    }
    setNodeOpsSections((prev) => ({ ...prev, [nodeId]: section }));
    openNodeTab(nodeId, "ops");
  };

  const openNodeFiles = (nodeId: string, path: string) => {
    setNodeFilesPaths((prev) => ({ ...prev, [nodeId]: path }));
    openNodeTab(nodeId, "files");
  };

  const runCommandInTerminal = (nodeId: string, command: string) => {
    openNodeTab(nodeId);
    setSplitTerminalOpen(true);
    setPendingTermCmd({ nodeId, id: Date.now(), command });
  };

  const openEditSshModal = (node: NodeItem) => {
    setModalError(null);
    setEditingSshNode(node);
    setEditSshForm({
      name: node.name,
      ssh_host: node.ssh_host ?? "",
      ssh_port: node.ssh_port ?? 22,
      ssh_user: node.ssh_user ?? "root",
      auth_type: "private_key",
      secret: "",
      tagsText: node.tags.join(", "),
      reset_host_key_fp: false,
    });
  };

  const closeTab = (tabId: string) => {
    if (tabId.startsWith("node:")) {
      const closedNodeId = tabId.slice("node:".length);
      setVisitedSubTabs((prev) => {
        if (!(closedNodeId in prev)) return prev;
        const copy = { ...prev };
        delete copy[closedNodeId];
        return copy;
      });
    }
    setOpenTabs((prev) => {
      const idx = prev.findIndex((tItem) => tItem.id === tabId);
      if (idx === -1) return prev;
      const next = prev.filter((tItem) => tItem.id !== tabId);
      setActiveTabId((cur) => {
        if (cur !== tabId) return cur;
        const fallback = next[idx] ?? next[idx - 1] ?? null;
        return fallback ? fallback.id : null;
      });
      return next;
    });
  };

  const refreshNodes = async () => {
    const res = await api.listNodes();
    setNodes(res.items);
    if (res.items.length > 0) {
      setOpenTabs((prev) => {
        if (prev.length === 0) {
          const firstId = `node:${res.items[0].id}`;
          setActiveTabId(firstId);
          return [{ id: firstId, kind: "node", nodeId: res.items[0].id }];
        }
        return prev;
      });
    }
  };

  const loadInitialState = async () => {
    setLoginError(null);
    void api.health().then(setHealth).catch(() => {});
    try {
      const st = await api.setupStatus();
      setSetupStatus(st);
      if (!st.initialized) {
        setSessionToken(null);
        setUser(null);
        return;
      }
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        setLoginError(
          t("login.engineConnectError", {
            error: err instanceof Error ? err.message : String(err),
          }),
        );
        setSessionToken(null);
        setUser(null);
        return;
      }
    }

    try {
      const u = await api.me();
      setUser(u);
      await refreshNodes();
    } catch {
      setSessionToken(null);
      setUser(null);
    }
  };

  useEffect(() => {
    void (async () => {
      const cfg = await initDesktopRuntimeIfPresent();
      if (cfg) setDesktopCfg(cfg);
      await loadInitialState();
      setAuthChecked(true);
    })();
  }, []);

  useEffect(() => {
    if (!user) return;
    const timer = window.setInterval(() => {
      void refreshNodes().catch(() => {});
    }, 5000);
    return () => window.clearInterval(timer);
  }, [user]);

  // Suppress default browser context menu in Desktop Mode except inside inputs/terminals.
  useEffect(() => {
    if (!desktopCfg) return;
    const onContextMenu = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable], .xterm, [data-allow-context-menu]")) {
        return;
      }
      e.preventDefault();
    };
    window.addEventListener("contextmenu", onContextMenu);
    return () => window.removeEventListener("contextmenu", onContextMenu);
  }, [desktopCfg]);

  // Dismiss custom host context menu on click or Escape.
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [contextMenu]);

  // Global desktop workbench keyboard shortcuts (Ctrl+K, Ctrl+B, Ctrl+`, Ctrl+W, Alt+1..6, Escape).
  useEffect(() => {
    const subTabOrder: Tab[] = ["overview", "docker", "files", "caddy", "terminal", "copilot"];
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k" && user) {
        e.preventDefault();
        setPaletteQuery("");
        setPaletteOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b" && user) {
        e.preventDefault();
        setSidebarOpen((v) => !v);
      } else if (
        (e.ctrlKey || e.metaKey) &&
        (e.key === "`" || e.code === "Backquote") &&
        user &&
        activeTabId?.startsWith("node:")
      ) {
        e.preventDefault();
        setSplitTerminalOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "w" && user && activeTabId) {
        e.preventDefault();
        closeTab(activeTabId);
      } else if (
        e.altKey &&
        !e.ctrlKey &&
        !e.metaKey &&
        user &&
        activeTabId?.startsWith("node:") &&
        ["1", "2", "3", "4", "5", "6"].includes(e.key)
      ) {
        e.preventDefault();
        const nodeId = activeTabId.slice("node:".length);
        const target = subTabOrder[Number(e.key) - 1];
        if (target) {
          setNodeSubTabs((prev) => ({ ...prev, [nodeId]: target }));
        }
      } else if (e.key === "Escape") {
        setPaletteOpen(false);
        setContextMenu(null);
        setShowShortcuts(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [user, activeTabId]);

  useEffect(() => {
    const onMouseMove = (e: MouseEvent) => {
      const drag = draggingSplitRef.current;
      if (!drag) return;
      const next = drag.startH + (drag.startY - e.clientY);
      setSplitTerminalHeight(Math.max(160, Math.min(540, next)));
    };
    const onMouseUp = () => {
      draggingSplitRef.current = null;
    };
    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
    return () => {
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    };
  }, []);

  useEffect(() => {
    if (paletteOpen) {
      window.setTimeout(() => paletteInputRef.current?.focus(), 20);
    }
  }, [paletteOpen]);

  const switchRemoteServer = async () => {
    const target = remoteUrlInput.trim();
    if (!target) return;
    setSessionToken(null);
    setRuntimeConnection(target, null);
    setDesktopCfg((prev) => (prev ? { ...prev, mode: "remote" } : prev));
    setUser(null);
    setHealth(null);
    setSetupStatus(null);
    await loadInitialState();
  };

  const switchToLocalServer = async () => {
    if (!desktopCfg) return;
    setRemoteUrlInput("");
    setSessionToken(null);
    setRuntimeConnection(desktopCfg.apiBaseUrl, null);
    setDesktopCfg({ ...desktopCfg, mode: "local" });
    setUser(null);
    setHealth(null);
    setSetupStatus(null);
    await loadInitialState();
  };

  const handleCompleteSetup = async (e: React.FormEvent) => {
    e.preventDefault();
    setSetupError(null);
    if (setupPassword.length < 8) {
      setSetupError(t("setup.errMinLen"));
      return;
    }
    if (setupPassword !== setupConfirmPassword) {
      setSetupError(t("setup.errMismatch"));
      return;
    }
    setSettingUp(true);
    try {
      const res = await api.completeSetup({
        setup_key: setupKeyInput.trim(),
        username: username.trim(),
        password: setupPassword,
      });
      if (res.token) {
        setSessionToken(res.token);
      }
      setSetupKeyInput("");
      setSetupPassword("");
      setSetupConfirmPassword("");
      setSetupStatus({ initialized: true, setup_key_path: null });
      setUser(res.user);
      await refreshNodes();
    } catch (err) {
      setSetupError(err instanceof ApiError ? err.message : t("setup.errFailed"));
    } finally {
      setSettingUp(false);
    }
  };

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoggingIn(true);
    setLoginError(null);
    try {
      const res = await api.login(username, password);
      if (res.token) {
        setSessionToken(res.token);
      }
      setUser(res.user);
      setPassword("");
      await refreshNodes();
    } catch (err) {
      setLoginError(err instanceof ApiError ? err.message : t("login.failed"));
    } finally {
      setLoggingIn(false);
    }
  };

  const handleLogout = async () => {
    await api.logout().catch(() => {});
    setSessionToken(null);
    setUser(null);
    setNodes([]);
    setOpenTabs([]);
    setActiveTabId(null);
  };

  useEffect(() => {
    if (!showEnroll) return;
    setEnrollSaveAsDefault(false);
    let cancelled = false;
    void api
      .getPanelSettings()
      .then((res) => {
        if (cancelled) return;
        setPanelSettings(res);
        setEnrollPublicUrl(res.effective_public_url || res.detected_default_url || "");
      })
      .catch(() => {
        if (cancelled) return;
        if (desktopCfg?.mode === "remote") {
          setEnrollPublicUrl(desktopCfg.apiBaseUrl);
        } else if (desktopCfg?.mode !== "local" && typeof window !== "undefined") {
          setEnrollPublicUrl(window.location.origin);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [showEnroll, desktopCfg]);

  const handleGenerateEnroll = async () => {
    setModalError(null);
    setEnrollGenerating(true);
    try {
      const res = await api.createEnrollToken({
        label: enrollLabel || undefined,
        ttl_secs: 900,
        mode: enrollMode,
        public_url: enrollPublicUrl.trim() || undefined,
        save_public_url: enrollSaveAsDefault || undefined,
      });
      setEnrollResult(res);
    } catch (err) {
      setModalError(err instanceof ApiError ? err.message : String(err));
    } finally {
      setEnrollGenerating(false);
    }
  };

  const handleCreateSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    setModalError(null);
    const tags = sshForm.tagsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    try {
      const created = await api.createSshNode({
        name: sshForm.name,
        ssh_host: sshForm.ssh_host,
        ssh_port: sshForm.ssh_port,
        ssh_user: sshForm.ssh_user,
        auth_type: sshForm.auth_type,
        secret: sshForm.secret,
        tags,
      });
      setShowSsh(false);
      setSshForm({
        name: "",
        ssh_host: "",
        ssh_port: 22,
        ssh_user: "root",
        auth_type: "private_key",
        secret: "",
        tagsText: "",
      });
      await refreshNodes();
      openNodeTab(created.id, "overview");
    } catch (err) {
      setModalError(err instanceof ApiError ? err.message : String(err));
    }
  };

  const handleUpdateSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingSshNode) return;
    setModalError(null);
    const tags = editSshForm.tagsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    try {
      await api.updateSshNode(editingSshNode.id, {
        name: editSshForm.name,
        ssh_host: editSshForm.ssh_host,
        ssh_port: editSshForm.ssh_port,
        ssh_user: editSshForm.ssh_user,
        auth_type: editSshForm.secret ? editSshForm.auth_type : undefined,
        secret: editSshForm.secret || undefined,
        tags,
        reset_host_key_fp: editSshForm.reset_host_key_fp,
      });
      pushToast({ kind: "success", title: `Updated ${editSshForm.name}` });
      setEditingSshNode(null);
      await refreshNodes();
    } catch (err) {
      setModalError(err instanceof ApiError ? err.message : String(err));
    }
  };

  const handleDeleteNode = async (id: string) => {
    const deletedName = deleteTargetNode?.name ?? id;
    await api.deleteNode(id);
    setDeleteTargetNode(null);
    closeTab(`node:${id}`);
    pushToast({ kind: "success", title: `Removed ${deletedName}` });
    await refreshNodes();
  };

  const openAuditView = async () => {
    setOpenTabs((prev) =>
      prev.some((tItem) => tItem.id === "audit") ? prev : [...prev, { id: "audit", kind: "audit" }],
    );
    setActiveTabId("audit");
    try {
      const res = await api.listAuditLogs();
      setAuditLogs(res.items);
    } catch {
      setAuditLogs([]);
    }
  };

  const openBackupsView = async () => {
    setOpenTabs((prev) =>
      prev.some((tItem) => tItem.id === "backups")
        ? prev
        : [...prev, { id: "backups", kind: "backups" }],
    );
    setActiveTabId("backups");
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
      setBackupMsg(
        t("backups.createdMsg", {
          filename: created.filename,
          size: formatBytes(created.size_bytes),
        }),
      );
      const res = await api.listBackups();
      setBackups(res.items);
    } catch (err) {
      setBackupMsg(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    }
  };

  const openSettingsView = async () => {
    setOpenTabs((prev) =>
      prev.some((tItem) => tItem.id === "settings")
        ? prev
        : [...prev, { id: "settings", kind: "settings" }],
    );
    setActiveTabId("settings");
    setSettingsMsg(null);
    setSettingsError(null);
    try {
      const res = await api.getPanelSettings();
      setPanelSettings(res);
      setSettingsPublicUrl(res.public_url);
      setSettingsAgentMirror(res.agent_download_base);
    } catch (err) {
      setSettingsError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    }
  };

  const handleSavePanelSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    setSettingsSaving(true);
    setSettingsMsg(null);
    setSettingsError(null);
    try {
      const saved = await api.updatePanelSettings({
        public_url: settingsPublicUrl.trim(),
        agent_download_base: settingsAgentMirror.trim(),
      });
      setPanelSettings(saved);
      setSettingsPublicUrl(saved.public_url);
      setSettingsAgentMirror(saved.agent_download_base);
      const msg = t("settings.saved", { url: saved.effective_public_url });
      setSettingsMsg(msg);
      pushToast({
        kind: "success",
        title: t("tabs.settings"),
        summary: saved.effective_public_url,
      });
    } catch (err) {
      const errMsg = err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err);
      setSettingsError(errMsg);
      pushToast({
        kind: "error",
        title: t("tabs.settings"),
        summary: errMsg,
      });
    } finally {
      setSettingsSaving(false);
    }
  };

  const filteredNodes = useMemo(() => {
    const q = nodeFilter.trim().toLowerCase();
    if (!q) return nodes;
    return nodes.filter(
      (n) =>
        n.name.toLowerCase().includes(q) ||
        (n.ssh_host ?? "").toLowerCase().includes(q) ||
        n.transport_mode.toLowerCase().includes(q) ||
        n.tags.some((tag) => tag.toLowerCase().includes(q)),
    );
  }, [nodes, nodeFilter]);

  const activeTab = openTabs.find((tItem) => tItem.id === activeTabId) ?? null;
  const activeNode =
    activeTab?.kind === "node" ? (nodes.find((n) => n.id === activeTab.nodeId) ?? null) : null;
  const currentSubTab: Tab = activeNode ? (nodeSubTabs[activeNode.id] ?? "overview") : "overview";
  const onlineCount = nodes.filter((n) => n.status === "online").length;

  useEffect(() => {
    if (!activeNode) return;
    setVisitedSubTabs((prev) =>
      prev[activeNode.id]?.[currentSubTab]
        ? prev
        : {
            ...prev,
            [activeNode.id]: {
              ...(prev[activeNode.id] ?? {}),
              [currentSubTab]: true,
            },
          },
    );
  }, [activeNode?.id, currentSubTab]);

  const paletteActions = useMemo<PaletteAction[]>(() => {
    const actions: PaletteAction[] = [];
    if (activeNode) {
      actions.push({
        id: "toggle-split-terminal",
        label: t("palette.toggleDrawer"),
        hint: "Ctrl+`",
        run: () => setSplitTerminalOpen((v) => !v),
      });
    }
    for (const node of nodes) {
      actions.push({
        id: `node-overview-${node.id}`,
        label: t("palette.hostOverview", { name: node.name }),
        hint: `${node.transport_mode} · ${node.status}`,
        run: () => openNodeTab(node.id, "overview"),
      });
      if (node.transport_mode === "ssh") {
        actions.push(
          {
            id: `node-procs-${node.id}`,
            label: t("palette.hostOpsProcesses", { name: node.name }),
            hint: "top/kill",
            run: () => openNodeOps(node.id, "processes"),
          },
          {
            id: `node-docker-${node.id}`,
            label: t("palette.hostOpsDocker", { name: node.name }),
            hint: "Docker",
            run: () => openNodeOps(node.id, "docker"),
          },
          {
            id: `node-systemd-${node.id}`,
            label: t("palette.hostOpsSystemd", { name: node.name }),
            hint: "systemd",
            run: () => openNodeOps(node.id, "systemd"),
          },
          {
            id: `node-ports-${node.id}`,
            label: t("palette.hostOpsPorts", { name: node.name }),
            hint: "ss -tulnp",
            run: () => openNodeOps(node.id, "ports"),
          },
          {
            id: `node-fw-${node.id}`,
            label: t("palette.hostOpsFirewall", { name: node.name }),
            hint: "UFW / firewalld",
            run: () => openNodeOps(node.id, "firewall"),
          },
          {
            id: `node-cron-${node.id}`,
            label: t("palette.hostOpsCron", { name: node.name }),
            hint: "crontab",
            run: () => openNodeOps(node.id, "cron"),
          },
        );
      }
      actions.push({
        id: `node-term-${node.id}`,
        label: t("palette.openTerminal", { name: node.name }),
        hint: "Terminal",
        run: () => openNodeTab(node.id, "terminal"),
      });
      actions.push({
        id: `node-files-${node.id}`,
        label: t("palette.openFiles", { name: node.name }),
        hint: t("subtab.files"),
        run: () => openNodeTab(node.id, "files"),
      });
    }
    if (user?.role === "admin") {
      actions.push(
        {
          id: "enroll-agent",
          label: t("palette.enrollAgent"),
          hint: "Admin",
          run: () => {
            setEnrollResult(null);
            setModalError(null);
            setShowEnroll(true);
          },
        },
        {
          id: "add-ssh",
          label: t("palette.addSsh"),
          hint: "Admin",
          run: () => {
            setModalError(null);
            setShowSsh(true);
          },
        },
        {
          id: "open-backups",
          label: t("palette.openBackups"),
          hint: "SQLite WAL",
          run: () => void openBackupsView(),
        },
        {
          id: "open-audit",
          label: t("palette.openAudit"),
          hint: "Audit",
          run: () => void openAuditView(),
        },
        {
          id: "open-settings",
          label: t("palette.openSettings"),
          hint: "Admin",
          run: () => void openSettingsView(),
        },
      );
    }
    actions.push({
      id: "toggle-sidebar",
      label: sidebarOpen ? t("palette.collapseSidebar") : t("palette.expandSidebar"),
      hint: "Ctrl+B",
      run: () => setSidebarOpen((v) => !v),
    });
    if (desktopCfg?.mode === "local") {
      actions.push({
        id: "open-data-dir",
        label: t("palette.openDataDir"),
        hint: "Explorer",
        run: () => void openDesktopDataDir(),
      });
    }
    const q = paletteQuery.trim().toLowerCase();
    if (!q) return actions;
    return actions.filter(
      (a) => a.label.toLowerCase().includes(q) || (a.hint ?? "").toLowerCase().includes(q),
    );
  }, [nodes, user, sidebarOpen, desktopCfg, paletteQuery, t]);

  const renderRemoteSwitcherFooter = () => (
    <div className="space-y-2 border-t border-zinc-800 pt-3">
      <div className="flex items-center justify-between gap-2">
        <div className="font-mono text-[11px] text-zinc-500">
          {health ? `v${health.version} · fp ${health.server_fingerprint.slice(0, 16)}…` : "Veldeck"}
        </div>
        <button
          type="button"
          onClick={toggleLocale}
          title={t("common.langTitle")}
          className="rounded border border-zinc-800 bg-zinc-950 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
        >
          {t("common.langToggle")}
        </button>
      </div>
      {desktopCfg && (
        <div className="text-[11px]">
          <button
            type="button"
            onClick={() => setShowRemoteSwitcher((v) => !v)}
            className="text-zinc-500 hover:text-zinc-300"
          >
            {showRemoteSwitcher ? t("remote.toggleHide") : t("remote.toggleShow")}
          </button>
          {showRemoteSwitcher && (
            <div className="mt-2 flex gap-1.5">
              <input
                value={remoteUrlInput}
                onChange={(e) => setRemoteUrlInput(e.target.value)}
                placeholder="https://deck.example.com"
                className="flex-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs"
              />
              <button
                type="button"
                onClick={() => void switchRemoteServer()}
                className="rounded bg-zinc-800 px-2 py-1 text-zinc-200 hover:bg-zinc-700"
              >
                {t("remote.connect")}
              </button>
              {desktopCfg.mode === "remote" && (
                <button
                  type="button"
                  onClick={() => void switchToLocalServer()}
                  className="rounded bg-zinc-800 px-2 py-1 text-zinc-200 hover:bg-zinc-700"
                >
                  {t("remote.switchLocal")}
                </button>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );

  let bodyContent: ReactNode;

  if (!authChecked) {
    bodyContent = (
      <div className="flex flex-1 items-center justify-center bg-zinc-950 text-sm text-zinc-500">
        {t("common.loading")}
      </div>
    );
  } else if (setupStatus && !setupStatus.initialized) {
    const isDesktopLocal = Boolean(desktopCfg && desktopCfg.mode === "local");
    bodyContent = (
      <div className="flex flex-1 items-center justify-center overflow-y-auto bg-zinc-950 p-4">
        <form
          onSubmit={(e) => void handleCompleteSetup(e)}
          className="w-full max-w-md space-y-4 rounded-xl border border-zinc-800 bg-zinc-900/70 p-6 shadow-2xl"
        >
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-emerald-500/15 text-emerald-400">
              <Server className="h-5 w-5" />
            </div>
            <div>
              <h1 className="text-lg font-semibold tracking-tight text-zinc-100">
                {t("setup.title")}
              </h1>
              <p className="text-xs text-zinc-400">{t("setup.subtitle")}</p>
            </div>
          </div>

          <div className="space-y-2 rounded-lg border border-emerald-500/30 bg-emerald-500/5 p-3 text-xs">
            <div className="font-medium text-emerald-300">{t("setup.keyCardTitle")}</div>
            <p className="text-zinc-400">
              {isDesktopLocal ? t("setup.keyCardDescDesktop") : t("setup.keyCardDescRemote")}
            </p>
            {setupStatus.setup_key_path && (
              <>
                <div className="selectable rounded border border-zinc-800 bg-zinc-950 px-2.5 py-2 font-mono text-[11px] break-all text-zinc-200">
                  {setupStatus.setup_key_path}
                </div>
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      if (!setupStatus.setup_key_path) return;
                      void navigator.clipboard.writeText(setupStatus.setup_key_path);
                      setCopiedKeyPath(true);
                      window.setTimeout(() => setCopiedKeyPath(false), 1500);
                    }}
                    className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-800 px-2.5 py-1 text-[11px] text-zinc-200 hover:bg-zinc-700"
                  >
                    {copiedKeyPath ? (
                      <Check className="h-3 w-3 text-emerald-400" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                    {copiedKeyPath ? t("setup.copiedPath") : t("setup.copyPath")}
                  </button>
                  {isDesktopLocal && (
                    <button
                      type="button"
                      onClick={() => void openDesktopDataDir()}
                      className="flex items-center gap-1 rounded bg-emerald-600/20 px-2.5 py-1 text-[11px] text-emerald-300 hover:bg-emerald-600/30"
                    >
                      <FolderOpen className="h-3 w-3" />
                      {t("setup.openDir")}
                    </button>
                  )}
                </div>
              </>
            )}
          </div>

          {setupError && (
            <div className="rounded border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
              {setupError}
            </div>
          )}

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">{t("setup.keyLabel")}</label>
            <input
              value={setupKeyInput}
              onChange={(e) => setSetupKeyInput(e.target.value)}
              placeholder={t("setup.keyPlaceholder")}
              required
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">{t("setup.adminUserLabel")}</label>
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              required
              minLength={3}
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <label className="text-xs text-zinc-400">{t("setup.passwordLabel")}</label>
              <input
                type="password"
                value={setupPassword}
                onChange={(e) => setSetupPassword(e.target.value)}
                required
                minLength={8}
                className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
              />
            </div>
            <div className="space-y-1.5">
              <label className="text-xs text-zinc-400">{t("setup.confirmPasswordLabel")}</label>
              <input
                type="password"
                value={setupConfirmPassword}
                onChange={(e) => setSetupConfirmPassword(e.target.value)}
                required
                minLength={8}
                className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
              />
            </div>
          </div>

          <button
            type="submit"
            disabled={settingUp}
            className="w-full rounded-lg bg-emerald-600 py-2 text-sm font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
          >
            {settingUp ? t("setup.submitting") : t("setup.submit")}
          </button>

          {renderRemoteSwitcherFooter()}
        </form>
      </div>
    );
  } else if (!user) {
    bodyContent = (
      <div className="flex flex-1 items-center justify-center overflow-y-auto bg-zinc-950 p-4">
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
              <p className="text-xs text-zinc-400">
                {desktopCfg?.mode === "remote"
                  ? t("login.remoteSubtitle")
                  : desktopCfg
                    ? t("login.localSubtitle")
                    : t("login.webSubtitle")}
              </p>
            </div>
          </div>

          {loginError && (
            <div className="rounded border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
              {loginError}
            </div>
          )}

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">{t("login.username")}</label>
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              required
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-zinc-400">{t("login.password")}</label>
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
            {loggingIn ? t("login.submitting") : t("login.submit")}
          </button>

          {renderRemoteSwitcherFooter()}
        </form>
      </div>
    );
  } else {
    bodyContent = (
      <>
        <div className="flex flex-1 overflow-hidden">
          {/* Collapsible 1Panel-Style Left Sidebar */}
          {sidebarOpen && (
            <aside className="flex w-56 shrink-0 flex-col border-r border-zinc-800 bg-zinc-900/35">
              {activeNode ? (
                <>
                  {/* Active Host Selector Card */}
                  <div className="border-b border-zinc-800 p-2">
                    <div className="flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-950/90 px-2.5 py-2">
                      <button
                        type="button"
                        onClick={() => setHostSwitcherOpen((v) => !v)}
                        className="flex min-w-0 flex-1 items-center gap-2 text-left"
                        title={t("nav.switchHost")}
                      >
                        <span
                          className={`h-2 w-2 shrink-0 rounded-full ${
                            activeNode.status === "online" ? "bg-emerald-400" : "bg-zinc-600"
                          }`}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-semibold text-zinc-100">
                            {activeNode.name}
                          </div>
                          <div className="truncate font-mono text-[10px] text-zinc-500">
                            {activeNode.ssh_host
                              ? `${activeNode.ssh_user}@${activeNode.ssh_host}`
                              : activeNode.capability_mode}
                          </div>
                        </div>
                        <ChevronDown
                          className={`h-3.5 w-3.5 shrink-0 text-zinc-400 transition-transform ${
                            hostSwitcherOpen ? "rotate-180" : ""
                          }`}
                        />
                      </button>
                      {user.role === "admin" && activeNode.transport_mode === "ssh" && (
                        <button
                          type="button"
                          onClick={() => openEditSshModal(activeNode)}
                          title={t("nav.editHost")}
                          className="rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                        >
                          <Pencil className="h-3 w-3" />
                        </button>
                      )}
                      {!desktopCfg && (
                        <button
                          type="button"
                          onClick={() => setSidebarOpen(false)}
                          title={t("rail.toggleSidebar")}
                          className="rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                        >
                          <PanelLeft className="h-3.5 w-3.5" />
                        </button>
                      )}
                    </div>

                    {hostSwitcherOpen && (
                      <div className="mt-2 space-y-1.5 rounded-lg border border-zinc-800 bg-zinc-950 p-2 shadow-xl">
                        <div className="flex items-center gap-1.5 rounded border border-zinc-800 bg-zinc-900 px-2 py-1">
                          <Search className="h-3 w-3 shrink-0 text-zinc-500" />
                          <input
                            value={nodeFilter}
                            onChange={(e) => setNodeFilter(e.target.value)}
                            placeholder={t("sidebar.filterPlaceholder")}
                            className="w-full bg-transparent text-[11px] text-zinc-200 placeholder:text-zinc-600 focus:outline-none"
                          />
                        </div>
                        <div className="max-h-44 space-y-0.5 overflow-y-auto">
                          {filteredNodes.map((n) => (
                            <button
                              key={n.id}
                              type="button"
                              onClick={() => {
                                openNodeTab(n.id);
                                setHostSwitcherOpen(false);
                              }}
                              className={`flex w-full items-center gap-2 rounded px-2 py-1 text-left text-[11px] ${
                                n.id === activeNode.id
                                  ? "bg-emerald-500/15 text-emerald-300"
                                  : "text-zinc-300 hover:bg-zinc-900"
                              }`}
                            >
                              <span
                                className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                                  n.status === "online" ? "bg-emerald-400" : "bg-zinc-600"
                                }`}
                              />
                              <span className="truncate flex-1">{n.name}</span>
                              <span className="font-mono text-[9px] text-zinc-500">
                                {n.transport_mode}
                              </span>
                            </button>
                          ))}
                        </div>
                        {user.role === "admin" && (
                          <div className="flex items-center gap-1 border-t border-zinc-800 pt-1.5">
                            <button
                              type="button"
                              onClick={() => {
                                setEnrollResult(null);
                                setModalError(null);
                                setShowEnroll(true);
                                setHostSwitcherOpen(false);
                              }}
                              className="flex-1 rounded bg-emerald-600/20 py-1 text-[10px] font-medium text-emerald-300 hover:bg-emerald-600/30"
                            >
                              {t("sidebar.addAgentBtn")}
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setModalError(null);
                                setShowSsh(true);
                                setHostSwitcherOpen(false);
                              }}
                              className="flex-1 rounded border border-zinc-700 bg-zinc-900 py-1 text-[10px] font-medium text-zinc-300 hover:bg-zinc-800"
                            >
                              {t("sidebar.addSshBtn")}
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setHostSwitcherOpen(false);
                                setDeleteTargetNode(activeNode);
                              }}
                              title={t("nav.removeHost")}
                              className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20"
                            >
                              <Trash2 className="h-3 w-3" />
                            </button>
                          </div>
                        )}
                      </div>
                    )}
                  </div>

                  {/* Flat 1-Click Primary Feature Navigation */}
                  <div className="stable-scroll flex-1 space-y-3 overflow-y-auto p-2 text-xs">
                    {(
                      [
                        {
                          title: t("nav.groupOverview"),
                          items: [
                            {
                              id: "overview",
                              label: t("nav.overview"),
                              icon: Activity,
                              active: currentSubTab === "overview",
                              onClick: () => openNodeTab(activeNode.id, "overview"),
                            },
                          ],
                        },
                        {
                          title: t("nav.groupDocker"),
                          items: [
                            {
                              id: "docker-containers",
                              label: t("nav.dockerContainers"),
                              icon: Box,
                              active:
                                currentSubTab === "docker" &&
                                (nodeDockerTabs[activeNode.id] ?? "containers") === "containers",
                              onClick: () => openNodeDocker(activeNode.id, "containers"),
                            },
                            {
                              id: "docker-images",
                              label: t("nav.dockerImages"),
                              icon: Layers,
                              active:
                                currentSubTab === "docker" &&
                                nodeDockerTabs[activeNode.id] === "images",
                              onClick: () => openNodeDocker(activeNode.id, "images"),
                            },
                            {
                              id: "docker-compose",
                              label: t("nav.dockerCompose"),
                              icon: FileCode2,
                              active:
                                currentSubTab === "docker" &&
                                nodeDockerTabs[activeNode.id] === "compose",
                              onClick: () => openNodeDocker(activeNode.id, "compose"),
                            },
                            {
                              id: "docker-networks",
                              label: t("docker.subNetworks"),
                              icon: Network,
                              active:
                                currentSubTab === "docker" &&
                                nodeDockerTabs[activeNode.id] === "networks",
                              onClick: () => openNodeDocker(activeNode.id, "networks"),
                            },
                            {
                              id: "docker-volumes",
                              label: t("docker.subVolumes"),
                              icon: HardDrive,
                              active:
                                currentSubTab === "docker" &&
                                nodeDockerTabs[activeNode.id] === "volumes",
                              onClick: () => openNodeDocker(activeNode.id, "volumes"),
                            },
                            {
                              id: "docker-daemon",
                              label: t("nav.dockerDaemon"),
                              icon: Settings,
                              active:
                                currentSubTab === "docker" &&
                                nodeDockerTabs[activeNode.id] === "daemon",
                              onClick: () => openNodeDocker(activeNode.id, "daemon"),
                            },
                          ],
                        },
                        {
                          title: t("nav.groupWeb"),
                          items: [
                            {
                              id: "caddy",
                              label: t("nav.caddy"),
                              icon: Globe,
                              active: currentSubTab === "caddy",
                              onClick: () => openNodeTab(activeNode.id, "caddy"),
                            },
                            {
                              id: "systemd",
                              label: t("nav.systemd"),
                              icon: Cog,
                              active:
                                currentSubTab === "ops" &&
                                (nodeOpsSections[activeNode.id] ?? "processes") === "systemd",
                              onClick: () => openNodeOps(activeNode.id, "systemd"),
                            },
                          ],
                        },
                        {
                          title: t("nav.groupHost"),
                          items: [
                            {
                              id: "files",
                              label: t("nav.files"),
                              icon: FolderOpen,
                              active: currentSubTab === "files",
                              onClick: () => openNodeTab(activeNode.id, "files"),
                            },
                            {
                              id: "processes",
                              label: t("nav.processes"),
                              icon: ListChecks,
                              active:
                                currentSubTab === "ops" &&
                                (nodeOpsSections[activeNode.id] ?? "processes") === "processes",
                              onClick: () => openNodeOps(activeNode.id, "processes"),
                            },
                            {
                              id: "ports",
                              label: t("nav.ports"),
                              icon: Radio,
                              active:
                                currentSubTab === "ops" &&
                                nodeOpsSections[activeNode.id] === "ports",
                              onClick: () => openNodeOps(activeNode.id, "ports"),
                            },
                            {
                              id: "cron",
                              label: t("nav.cron"),
                              icon: Clock,
                              active:
                                currentSubTab === "ops" &&
                                nodeOpsSections[activeNode.id] === "cron",
                              onClick: () => openNodeOps(activeNode.id, "cron"),
                            },
                          ],
                        },
                        {
                          title: t("nav.groupSecurity"),
                          items: [
                            {
                              id: "sec-audit",
                              label: t("nav.secAudit"),
                              icon: ShieldCheck,
                              active:
                                currentSubTab === "security" &&
                                (nodeSecurityTabs[activeNode.id] ?? "audit") === "audit",
                              onClick: () => openNodeSecurity(activeNode.id, "audit"),
                            },
                            {
                              id: "sec-firewall",
                              label: t("nav.secFirewall"),
                              icon: Flame,
                              active:
                                currentSubTab === "security" &&
                                nodeSecurityTabs[activeNode.id] === "firewall",
                              onClick: () => openNodeSecurity(activeNode.id, "firewall"),
                            },
                            {
                              id: "sec-fail2ban",
                              label: t("nav.secFail2ban"),
                              icon: Ban,
                              active:
                                currentSubTab === "security" &&
                                nodeSecurityTabs[activeNode.id] === "fail2ban",
                              onClick: () => openNodeSecurity(activeNode.id, "fail2ban"),
                            },
                            {
                              id: "sec-clamav",
                              label: t("nav.secClamav"),
                              icon: Bug,
                              active:
                                currentSubTab === "security" &&
                                nodeSecurityTabs[activeNode.id] === "clamav",
                              onClick: () => openNodeSecurity(activeNode.id, "clamav"),
                            },
                          ],
                        },
                        {
                          title: t("nav.groupTools"),
                          items: [
                            {
                              id: "terminal",
                              label: t("nav.terminal"),
                              icon: TerminalIcon,
                              active: currentSubTab === "terminal",
                              onClick: () => openNodeTab(activeNode.id, "terminal"),
                            },
                            {
                              id: "copilot",
                              label: t("nav.copilot"),
                              icon: Sparkles,
                              active: currentSubTab === "copilot",
                              onClick: () => openNodeTab(activeNode.id, "copilot"),
                            },
                          ],
                        },
                      ] as const
                    ).map((grp) => (
                      <div key={grp.title} className="space-y-0.5">
                        <div className="px-2 pb-0.5 text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
                          {grp.title}
                        </div>
                        {grp.items.map((item) => {
                          const Icon = item.icon;
                          return (
                            <button
                              key={item.id}
                              type="button"
                              onClick={item.onClick}
                              className={`flex w-full items-center gap-2 rounded-md border px-2.5 py-1.5 text-left transition ${
                                item.active
                                  ? "border-emerald-500/30 bg-emerald-500/15 font-medium text-emerald-300"
                                  : "border-transparent text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-100"
                              }`}
                            >
                              <Icon className="h-3.5 w-3.5 shrink-0" />
                              <span className="truncate">{item.label}</span>
                            </button>
                          );
                        })}
                      </div>
                    ))}
                  </div>
                </>
              ) : (
                <>
                  <div className="flex items-center justify-between border-b border-zinc-800 px-3 py-2">
                    <span className="text-[11px] font-semibold uppercase tracking-wider text-zinc-400">
                      {t("sidebar.hosts", { online: onlineCount, total: nodes.length })}
                    </span>
                    {user.role === "admin" && (
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => {
                            setEnrollResult(null);
                            setModalError(null);
                            setShowEnroll(true);
                          }}
                          title={t("rail.enrollAgent")}
                          className="rounded bg-emerald-600/20 px-1.5 py-0.5 text-[10px] font-medium text-emerald-300 hover:bg-emerald-600/30"
                        >
                          {t("sidebar.addAgentBtn")}
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setModalError(null);
                            setShowSsh(true);
                          }}
                          title={t("rail.addSsh")}
                          className="rounded border border-zinc-700 bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium text-zinc-300 hover:bg-zinc-700"
                        >
                          {t("sidebar.addSshBtn")}
                        </button>
                      </div>
                    )}
                    {!desktopCfg && (
                      <button
                        type="button"
                        onClick={() => setSidebarOpen(false)}
                        title={t("rail.toggleSidebar")}
                        className="ml-1 rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                      >
                        <PanelLeft className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>

                  <div className="border-b border-zinc-800/80 p-2">
                    <div className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950 px-2 py-1">
                      <Search className="h-3 w-3 shrink-0 text-zinc-500" />
                      <input
                        value={nodeFilter}
                        onChange={(e) => setNodeFilter(e.target.value)}
                        placeholder={t("sidebar.filterPlaceholder")}
                        className="w-full bg-transparent text-xs text-zinc-200 placeholder:text-zinc-600 focus:outline-none"
                      />
                    </div>
                  </div>

                  <div className="flex-1 space-y-0.5 overflow-y-auto p-1.5">
                    {filteredNodes.map((node) => {
                      const subtitle = node.ssh_host
                        ? `${node.ssh_user}@${node.ssh_host}`
                        : node.os_info ?? node.capability_mode;
                      return (
                        <div
                          key={node.id}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            setContextMenu({ x: e.clientX, y: e.clientY, node });
                          }}
                          className="group flex items-center justify-between rounded-md px-2.5 py-1.5 text-xs text-zinc-400 transition hover:bg-zinc-800/50 hover:text-zinc-200"
                        >
                          <button
                            type="button"
                            onClick={() => openNodeTab(node.id)}
                            className="flex min-w-0 flex-1 items-start gap-2 text-left"
                          >
                            <span
                              className={`mt-1.5 h-2 w-2 shrink-0 rounded-full ${
                                node.status === "online" ? "bg-emerald-400" : "bg-zinc-600"
                              }`}
                            />
                            <span className="min-w-0 flex-1">
                              <span className="flex items-center gap-1.5 truncate">
                                <span className="truncate font-medium">{node.name}</span>
                              </span>
                              <span className="block truncate font-mono text-[10px] text-zinc-500">
                                {subtitle}
                              </span>
                            </span>
                          </button>
                          <span className="ml-1.5 shrink-0 font-mono text-[10px] text-zinc-500">
                            {node.transport_mode}
                          </span>
                        </div>
                      );
                    })}
                    {filteredNodes.length === 0 && (
                      <div className="px-2.5 py-6 text-center text-xs text-zinc-500">
                        {nodes.length === 0 ? t("sidebar.noHosts") : t("sidebar.noMatches")}
                      </div>
                    )}
                  </div>
                </>
              )}

              {(user.role === "admin" || desktopCfg?.mode === "local") && (
                <div className="space-y-0.5 border-t border-zinc-800/80 p-2 text-xs">
                  <div className="px-2 pb-0.5 text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
                    {t("nav.groupControlPlane")}
                  </div>
                  {user.role === "admin" && (
                    <>
                      <button
                        type="button"
                        onClick={() => void openBackupsView()}
                        className={`flex w-full items-center gap-2 rounded-md border px-2.5 py-1.5 text-left transition ${
                          activeTab?.kind === "backups"
                            ? "border-emerald-500/30 bg-emerald-500/15 font-medium text-emerald-300"
                            : "border-transparent text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-100"
                        }`}
                      >
                        <DbIcon className="h-3.5 w-3.5 shrink-0" />
                        <span className="truncate">{t("nav.backups")}</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => void openAuditView()}
                        className={`flex w-full items-center gap-2 rounded-md border px-2.5 py-1.5 text-left transition ${
                          activeTab?.kind === "audit"
                            ? "border-emerald-500/30 bg-emerald-500/15 font-medium text-emerald-300"
                            : "border-transparent text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-100"
                        }`}
                      >
                        <ScrollText className="h-3.5 w-3.5 shrink-0" />
                        <span className="truncate">{t("nav.audit")}</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => void openSettingsView()}
                        className={`flex w-full items-center gap-2 rounded-md border px-2.5 py-1.5 text-left transition ${
                          activeTab?.kind === "settings"
                            ? "border-emerald-500/30 bg-emerald-500/15 font-medium text-emerald-300"
                            : "border-transparent text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-100"
                        }`}
                      >
                        <Settings className="h-3.5 w-3.5 shrink-0" />
                        <span className="truncate">{t("nav.settings")}</span>
                      </button>
                    </>
                  )}
                  {desktopCfg?.mode === "local" && (
                    <button
                      type="button"
                      onClick={() => void openDesktopDataDir()}
                      title={t("rail.openDataDir")}
                      className="flex w-full items-center gap-2 rounded-md border border-transparent px-2.5 py-1.5 text-left text-zinc-400 transition hover:bg-zinc-800/60 hover:text-zinc-100"
                    >
                      <FolderOpen className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">{t("nav.dataDir")}</span>
                    </button>
                  )}
                </div>
              )}

              <div className="flex items-center justify-between gap-2 border-t border-zinc-800 px-3 py-2 text-[11px] text-zinc-400">
                <span className="flex min-w-0 items-center gap-1.5">
                  <Shield className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                  <span className="truncate font-medium text-zinc-200">{user.username}</span>
                  <span className="shrink-0 rounded bg-zinc-800/90 px-1.5 py-0.5 font-mono text-[9px] text-zinc-400">
                    {user.role}
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => void handleLogout()}
                  title={t("rail.logout", { username: user.username })}
                  className="flex shrink-0 items-center gap-1 rounded px-1.5 py-1 text-[11px] text-zinc-400 transition hover:bg-red-500/10 hover:text-red-300"
                >
                  <LogOut className="h-3 w-3" />
                  <span>{t("nav.logout")}</span>
                </button>
              </div>
            </aside>
          )}

          {/* Main Workbench Area */}
          <main className="flex flex-1 flex-col overflow-hidden bg-zinc-950">
            {/* Multi-Tab Strip */}
            {(openTabs.length > 0 || !sidebarOpen) && (
              <div className="flex h-8 shrink-0 items-center overflow-x-auto border-b border-zinc-800 bg-zinc-900/50">
                {!sidebarOpen && (
                  <button
                    type="button"
                    onClick={() => setSidebarOpen(true)}
                    title={t("rail.toggleSidebar")}
                    className="flex h-full shrink-0 items-center gap-1.5 border-r border-zinc-800 px-2.5 text-xs text-zinc-400 transition hover:bg-zinc-900 hover:text-zinc-100"
                  >
                    <PanelLeft className="h-3.5 w-3.5" />
                    <span>{t("nav.sidebar")}</span>
                  </button>
                )}
                {openTabs.map((tabItem) => {
                  const isActive = tabItem.id === activeTabId;
                  const tabNode =
                    tabItem.kind === "node"
                      ? nodes.find((n) => n.id === tabItem.nodeId)
                      : undefined;
                  const title =
                    tabItem.kind === "backups"
                      ? t("tabs.backups")
                      : tabItem.kind === "audit"
                        ? t("tabs.audit")
                        : tabItem.kind === "settings"
                          ? t("tabs.settings")
                          : (tabNode?.name ?? t("tabs.hostFallback"));
                  return (
                    <div
                      key={tabItem.id}
                      onClick={() => setActiveTabId(tabItem.id)}
                      onMouseDown={(e) => {
                        if (e.button === 1) {
                          e.preventDefault();
                          closeTab(tabItem.id);
                        }
                      }}
                      className={`group flex h-full shrink-0 cursor-pointer items-center gap-2 border-r border-zinc-800 px-3 text-xs transition ${
                        isActive
                          ? "border-t-2 border-t-emerald-500 bg-zinc-950 text-zinc-100"
                          : "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                      }`}
                    >
                      {tabItem.kind === "node" && (
                        <span
                          className={`h-1.5 w-1.5 rounded-full ${
                            tabNode?.status === "online" ? "bg-emerald-400" : "bg-zinc-600"
                          }`}
                        />
                      )}
                      {tabItem.kind === "backups" && (
                        <DbIcon className="h-3 w-3 text-emerald-400" />
                      )}
                      {tabItem.kind === "audit" && (
                        <ScrollText className="h-3 w-3 text-emerald-400" />
                      )}
                      {tabItem.kind === "settings" && (
                        <Settings className="h-3 w-3 text-emerald-400" />
                      )}
                      <span className="max-w-36 truncate">{title}</span>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          closeTab(tabItem.id);
                        }}
                        className="rounded p-0.5 text-zinc-500 opacity-70 hover:bg-zinc-800 hover:text-zinc-100 group-hover:opacity-100"
                        title={t("tabs.close")}
                      >
                        <X className="h-3 w-3" />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}

            {/* Tab Content */}
            {activeTab?.kind === "backups" && (
              <div className="stable-scroll flex-1 space-y-4 overflow-y-auto p-6">
                <div className="flex items-center justify-between">
                  <div>
                    <h2 className="text-base font-semibold">{t("backups.title")}</h2>
                    <p className="text-xs text-zinc-400">{t("backups.desc")}</p>
                  </div>
                  <button
                    onClick={() => void handleCreateBackup()}
                    className="rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
                  >
                    {t("backups.create")}
                  </button>
                </div>
                {backupMsg && (
                  <div className="selectable rounded border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 font-mono text-xs text-emerald-300">
                    {backupMsg}
                  </div>
                )}
                <div className="overflow-hidden rounded-lg border border-zinc-800">
                  <table className="w-full text-left text-xs">
                    <thead className="bg-zinc-900 text-zinc-400">
                      <tr>
                        <th className="px-3 py-2">{t("backups.colFile")}</th>
                        <th className="px-3 py-2">{t("backups.colSize")}</th>
                        <th className="px-3 py-2">{t("backups.colCreated")}</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-zinc-800 font-mono selectable">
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
                            {t("backups.empty")}
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {activeTab?.kind === "audit" && (
              <div className="stable-scroll flex-1 overflow-y-auto p-6">
                <h2 className="mb-4 text-base font-semibold">{t("audit.title")}</h2>
                <div className="overflow-hidden rounded-lg border border-zinc-800">
                  <table className="w-full text-left text-xs">
                    <thead className="bg-zinc-900 text-zinc-400">
                      <tr>
                        <th className="px-3 py-2">{t("audit.colTime")}</th>
                        <th className="px-3 py-2">{t("audit.colAction")}</th>
                        <th className="px-3 py-2">{t("audit.colResult")}</th>
                        <th className="px-3 py-2">{t("audit.colTarget")}</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-zinc-800 font-mono selectable">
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
            )}

            {activeTab?.kind === "settings" && (() => {
              const draftPublicUrl = settingsPublicUrl.trim().replace(/\/+$/, "");
              const draftMirrorUrl = settingsAgentMirror.trim().replace(/\/+$/, "");
              const savedPublicUrl = (panelSettings?.public_url ?? "").trim().replace(/\/+$/, "");
              const savedMirrorUrl = (panelSettings?.agent_download_base ?? "").trim().replace(/\/+$/, "");
              const isSettingsDirty =
                Boolean(panelSettings) &&
                (draftPublicUrl !== savedPublicUrl || draftMirrorUrl !== savedMirrorUrl);

              const effectiveBase =
                panelSettings?.effective_public_url ||
                panelSettings?.detected_default_url ||
                (typeof window !== "undefined" ? window.location.origin : "");
              const previewBase =
                draftPublicUrl ||
                panelSettings?.detected_default_url ||
                effectiveBase;

              const toWsEndpoint = (httpUrl: string) => {
                const clean = httpUrl.replace(/\/+$/, "");
                if (clean.startsWith("https://")) return `wss://${clean.slice(8)}/agent/v1/connect`;
                if (clean.startsWith("http://")) return `ws://${clean.slice(7)}/agent/v1/connect`;
                return clean ? `wss://${clean}/agent/v1/connect` : "—";
              };
              const effectiveWs = toWsEndpoint(effectiveBase);
              const previewWs = toWsEndpoint(previewBase);

              return (
                <div className="stable-scroll flex-1 overflow-y-auto p-6">
                  <div className="mx-auto max-w-5xl space-y-5">
                    {/* Header Bar */}
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="flex items-start gap-3">
                        <div className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-emerald-500/30 bg-emerald-500/10 text-emerald-400">
                          <Settings className="h-4 w-4" />
                        </div>
                        <div>
                          <h2 className="text-base font-semibold text-zinc-100">
                            {t("settings.title")}
                          </h2>
                          <p className="mt-0.5 text-xs text-zinc-400">{t("settings.desc")}</p>
                        </div>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => {
                            setEnrollResult(null);
                            setModalError(null);
                            setShowEnroll(true);
                          }}
                          className="flex items-center gap-1.5 rounded-md border border-emerald-500/30 bg-emerald-500/10 px-3 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20"
                        >
                          <Plus className="h-3.5 w-3.5" />
                          {t("settings.previewOpenEnroll")}
                        </button>
                        <button
                          type="button"
                          onClick={() => void openSettingsView()}
                          className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-300 transition hover:border-zinc-600 hover:text-zinc-100"
                        >
                          <RefreshCw className="h-3.5 w-3.5" />
                          {t("common.refresh")}
                        </button>
                      </div>
                    </div>

                    {settingsError && (
                      <div className="rounded-lg border border-red-500/40 bg-red-500/10 px-3.5 py-2.5 text-xs text-red-300">
                        {settingsError}
                      </div>
                    )}
                    {settingsMsg && (
                      <div className="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3.5 py-2.5 text-xs text-emerald-300">
                        {settingsMsg}
                      </div>
                    )}

                    {/* Top 3-Column Network & Distribution Status Strip */}
                    <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                      <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                        <div className="flex items-center justify-between text-[11px] text-zinc-400">
                          <span className="flex items-center gap-1.5">
                            <Globe className="h-3.5 w-3.5 text-emerald-400" />
                            {t("settings.cardEffectiveUrl")}
                          </span>
                          <span
                            className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                              savedPublicUrl
                                ? "bg-emerald-500/15 text-emerald-300"
                                : "bg-sky-500/15 text-sky-300"
                            }`}
                          >
                            {savedPublicUrl
                              ? t("settings.sourceCustom")
                              : t("settings.sourceAutoLan")}
                          </span>
                        </div>
                        <div className="mt-2 flex items-center justify-between gap-2">
                          <span className="selectable truncate font-mono text-xs font-medium text-zinc-100">
                            {effectiveBase || "—"}
                          </span>
                          {effectiveBase && (
                            <button
                              type="button"
                              onClick={() => {
                                void navigator.clipboard.writeText(effectiveBase);
                                pushToast({
                                  kind: "info",
                                  title: t("common.copied"),
                                  summary: effectiveBase,
                                });
                              }}
                              className="shrink-0 rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                              title={t("common.copy")}
                            >
                              <Copy className="h-3 w-3" />
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                        <div className="flex items-center justify-between text-[11px] text-zinc-400">
                          <span className="flex items-center gap-1.5">
                            <Network className="h-3.5 w-3.5 text-violet-400" />
                            {t("settings.cardTunnelEndpoint")}
                          </span>
                        </div>
                        <div className="mt-2 flex items-center justify-between gap-2">
                          <span className="selectable truncate font-mono text-xs text-zinc-200">
                            {effectiveWs}
                          </span>
                          {effectiveBase && (
                            <button
                              type="button"
                              onClick={() => {
                                void navigator.clipboard.writeText(effectiveWs);
                                pushToast({
                                  kind: "info",
                                  title: t("common.copied"),
                                  summary: effectiveWs,
                                });
                              }}
                              className="shrink-0 rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                              title={t("common.copy")}
                            >
                              <Copy className="h-3 w-3" />
                            </button>
                          )}
                        </div>
                      </div>

                      <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                        <div className="flex items-center justify-between text-[11px] text-zinc-400">
                          <span className="flex items-center gap-1.5">
                            <Layers className="h-3.5 w-3.5 text-sky-400" />
                            {t("settings.cardAgentDist")}
                          </span>
                          {desktopCfg?.mode === "local" && (
                            <button
                              type="button"
                              onClick={() => void openDesktopDataDir()}
                              className="flex items-center gap-1 text-[10px] text-zinc-400 hover:text-emerald-300"
                            >
                              <FolderOpen className="h-3 w-3" />
                              {t("settings.openDataDirBtn")}
                            </button>
                          )}
                        </div>
                        <div className="mt-2 flex flex-wrap items-center gap-1.5">
                          {panelSettings && panelSettings.bundled_agent_arches.length > 0 ? (
                            panelSettings.bundled_agent_arches.map((arch) => (
                              <span
                                key={arch}
                                className="rounded border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 font-mono text-[11px] text-emerald-300"
                              >
                                linux-{arch}
                              </span>
                            ))
                          ) : (
                            <span className="rounded border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 text-[11px] text-amber-300">
                              {t("settings.bundledNone")}
                            </span>
                          )}
                        </div>
                      </div>
                    </div>

                    {/* Main 2-Column Content */}
                    <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
                      {/* Left 7 Cols: Structured Configuration Card */}
                      <form
                        onSubmit={(e) => void handleSavePanelSettings(e)}
                        className="overflow-hidden rounded-xl border border-zinc-800 bg-zinc-900/50 lg:col-span-7"
                      >
                        {/* Section 1: Network & Domain */}
                        <div className="space-y-3 p-5">
                          <div className="flex items-start justify-between gap-2">
                            <div>
                              <h3 className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                                <Globe className="h-3.5 w-3.5 text-emerald-400" />
                                {t("settings.sectionNetworkTitle")}
                              </h3>
                              <p className="mt-0.5 text-[11px] text-zinc-400">
                                {t("settings.sectionNetworkDesc")}
                              </p>
                            </div>
                            {panelSettings && settingsPublicUrl.trim() !== "" && (
                              <button
                                type="button"
                                onClick={() => setSettingsPublicUrl("")}
                                className="shrink-0 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 text-[11px] text-emerald-300 transition hover:border-emerald-500/40"
                              >
                                {t("settings.useDefault")}
                              </button>
                            )}
                          </div>

                          <div className="space-y-1.5 pt-1">
                            <label className="text-[11px] font-medium text-zinc-300">
                              {t("settings.publicUrlLabel")}
                            </label>
                            <div className="relative flex items-center">
                              <Globe className="pointer-events-none absolute left-3 h-3.5 w-3.5 text-zinc-500" />
                              <input
                                value={settingsPublicUrl}
                                onChange={(e) => setSettingsPublicUrl(e.target.value)}
                                placeholder={
                                  panelSettings?.detected_default_url ||
                                  t("settings.publicUrlPlaceholder")
                                }
                                className="w-full rounded-md border border-zinc-700 bg-zinc-950 py-2 pl-8 pr-8 font-mono text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-emerald-500 focus:outline-none"
                              />
                              {settingsPublicUrl && (
                                <button
                                  type="button"
                                  onClick={() => setSettingsPublicUrl("")}
                                  className="absolute right-2 rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                                  title={t("settings.useDefault")}
                                >
                                  <X className="h-3.5 w-3.5" />
                                </button>
                              )}
                            </div>
                            <p className="text-[11px] leading-relaxed text-zinc-500">
                              {t("settings.publicUrlHint")}
                            </p>
                            {panelSettings?.detected_default_url && (
                              <div className="flex items-center gap-2 pt-1 text-[11px] text-zinc-400">
                                <span className="rounded border border-zinc-800 bg-zinc-950/80 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                                  {t("settings.detectedDefault", {
                                    url: panelSettings.detected_default_url,
                                  })}
                                </span>
                              </div>
                            )}
                          </div>
                        </div>

                        {/* Section 2: Agent Binary Mirror */}
                        <div className="space-y-3 border-t border-zinc-800/80 p-5">
                          <div>
                            <h3 className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                              <HardDrive className="h-3.5 w-3.5 text-sky-400" />
                              {t("settings.sectionAgentTitle")}
                            </h3>
                            <p className="mt-0.5 text-[11px] text-zinc-400">
                              {t("settings.sectionAgentDesc")}
                            </p>
                          </div>

                          <div className="space-y-1.5">
                            <label className="text-[11px] font-medium text-zinc-300">
                              {t("settings.agentMirrorLabel")}
                            </label>
                            <input
                              value={settingsAgentMirror}
                              onChange={(e) => setSettingsAgentMirror(e.target.value)}
                              placeholder="https://github.com/.../releases/latest/download"
                              className="w-full rounded-md border border-zinc-700 bg-zinc-950 px-3 py-2 font-mono text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-emerald-500 focus:outline-none"
                            />
                            <p className="text-[11px] text-zinc-500">
                              {t("settings.agentMirrorHint")}
                            </p>
                          </div>
                        </div>

                        {/* Sticky Card Footer */}
                        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-zinc-800 bg-zinc-950/70 px-5 py-3">
                          <span className="flex items-center gap-2 text-[11px] text-zinc-400">
                            <span
                              className={`h-2 w-2 rounded-full ${
                                isSettingsDirty ? "bg-amber-400" : "bg-emerald-400"
                              }`}
                            />
                            {isSettingsDirty ? t("settings.dirtyHint") : t("settings.syncedHint")}
                          </span>

                          <div className="flex items-center gap-2">
                            {isSettingsDirty && panelSettings && (
                              <button
                                type="button"
                                onClick={() => {
                                  setSettingsPublicUrl(panelSettings.public_url);
                                  setSettingsAgentMirror(panelSettings.agent_download_base);
                                  setSettingsError(null);
                                  setSettingsMsg(null);
                                }}
                                className="rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-300 transition hover:bg-zinc-800"
                              >
                                {t("settings.discardBtn")}
                              </button>
                            )}
                            <button
                              type="submit"
                              disabled={settingsSaving}
                              className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-4 py-1.5 text-xs font-medium text-white transition hover:bg-emerald-500 disabled:opacity-50"
                            >
                              {settingsSaving && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                              {settingsSaving ? t("settings.saving") : t("settings.save")}
                            </button>
                          </div>
                        </div>
                      </form>

                      {/* Right 5 Cols: Live Preview & Control Plane Identity */}
                      <div className="space-y-4 lg:col-span-5">
                        <div className="rounded-xl border border-zinc-800 bg-zinc-900/50 p-5">
                          <h3 className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                            <TerminalIcon className="h-3.5 w-3.5 text-emerald-400" />
                            {t("settings.previewTitle")}
                          </h3>
                          <p className="mt-1 text-[11px] text-zinc-400">
                            {t("settings.previewDesc")}
                          </p>

                          <div className="mt-4 space-y-3 text-[11px]">
                            <div className="space-y-1">
                              <div className="text-zinc-500">HTTP / Web</div>
                              <div className="selectable truncate rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-200">
                                {previewBase || "—"}
                              </div>
                            </div>
                            <div className="space-y-1">
                              <div className="text-zinc-500">Agent WSS</div>
                              <div className="selectable truncate rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-sky-300">
                                {previewWs}
                              </div>
                            </div>
                            <div className="space-y-1">
                              <div className="text-zinc-500">
                                {t("settings.previewScriptLabel")}
                              </div>
                              <pre className="selectable overflow-x-auto rounded border border-zinc-800 bg-zinc-950 p-2.5 font-mono text-[10px] leading-relaxed text-emerald-300">
                                {`curl -fsSL '${previewBase || "http://<panel-host>"}/agent/v1/install.sh?token=<one-time>&mode=full' | sudo bash`}
                              </pre>
                            </div>
                          </div>

                          {health && (
                            <div className="mt-4 border-t border-zinc-800/80 pt-3.5">
                              <div className="flex items-center justify-between text-[11px] text-zinc-400">
                                <span>{t("settings.previewFpLabel")}</span>
                                <span className="font-mono text-zinc-500">
                                  v{health.version} · {desktopCfg ? desktopCfg.mode : "web"}
                                </span>
                              </div>
                              <div className="mt-1.5 flex items-center justify-between gap-2 rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
                                <span className="selectable truncate font-mono text-[10px] text-zinc-400">
                                  {health.server_fingerprint}
                                </span>
                                <button
                                  type="button"
                                  onClick={() => {
                                    void navigator.clipboard.writeText(health.server_fingerprint);
                                    pushToast({
                                      kind: "info",
                                      title: t("common.copied"),
                                      summary: `${health.server_fingerprint.slice(0, 16)}…`,
                                    });
                                  }}
                                  className="shrink-0 rounded p-0.5 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
                                  title={t("common.copy")}
                                >
                                  <Copy className="h-3 w-3" />
                                </button>
                              </div>
                            </div>
                          )}
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
              );
            })()}

            {activeTab?.kind !== "backups" &&
              activeTab?.kind !== "audit" &&
              activeTab?.kind !== "settings" &&
              !activeNode && (
              <div className="flex flex-1 flex-col items-center justify-center gap-3 text-zinc-500">
                <Server className="h-9 w-9 text-zinc-700" />
                <p className="text-sm">{t("empty.selectHost")}</p>
                {user.role === "admin" && (
                  <div className="flex gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        setEnrollResult(null);
                        setModalError(null);
                        setShowEnroll(true);
                      }}
                      className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      {t("empty.enrollAgent")}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setModalError(null);
                        setShowSsh(true);
                      }}
                      className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-zinc-700"
                    >
                      <KeyRound className="h-3.5 w-3.5" />
                      {t("empty.addSsh")}
                    </button>
                  </div>
                )}
              </div>
            )}

            {openTabs
              .filter(
                (tabItem): tabItem is Extract<WorkbenchTab, { kind: "node" }> =>
                  tabItem.kind === "node",
              )
              .map((tabItem) => {
                const tabNode = nodes.find((n) => n.id === tabItem.nodeId);
                if (!tabNode) return null;
                const isTabActive = activeTab?.id === tabItem.id;
                const subTab: Tab = nodeSubTabs[tabNode.id] ?? "overview";
                const tabVisited = visitedSubTabs[tabNode.id] ?? {};
                const hasVisited = (k: Tab) => subTab === k || Boolean(tabVisited[k]);
                return (
                  <div
                    key={tabItem.id}
                    className={
                      isTabActive ? "flex min-h-0 flex-1 flex-col overflow-hidden" : "hidden"
                    }
                  >
                    <header className="flex h-10 shrink-0 items-center justify-between border-b border-zinc-800 px-5">
                      <div className="flex items-center gap-2 text-xs font-medium text-zinc-200">
                        <span className="font-semibold text-zinc-100">{tabNode.name}</span>
                        <span className="text-zinc-600">/</span>
                        <span className="text-emerald-300">
                          {subTab === "overview" && t("nav.overview")}
                          {subTab === "docker" &&
                            ((nodeDockerTabs[tabNode.id] ?? "containers") === "containers"
                              ? t("nav.dockerContainers")
                              : nodeDockerTabs[tabNode.id] === "images"
                                ? t("nav.dockerImages")
                                : nodeDockerTabs[tabNode.id] === "compose"
                                  ? t("nav.dockerCompose")
                                  : nodeDockerTabs[tabNode.id] === "networks"
                                    ? t("docker.subNetworks")
                                    : nodeDockerTabs[tabNode.id] === "volumes"
                                      ? t("docker.subVolumes")
                                      : t("nav.dockerDaemon"))}
                          {subTab === "caddy" && t("nav.caddy")}
                          {subTab === "files" && t("nav.files")}
                          {subTab === "ops" &&
                            ((nodeOpsSections[tabNode.id] ?? "processes") === "systemd"
                              ? t("nav.systemd")
                              : nodeOpsSections[tabNode.id] === "ports"
                                ? t("nav.ports")
                                : nodeOpsSections[tabNode.id] === "cron"
                                  ? t("nav.cron")
                                  : nodeOpsSections[tabNode.id] === "firewall"
                                    ? t("nav.firewall")
                                    : t("nav.processes"))}
                          {subTab === "security" &&
                            ((nodeSecurityTabs[tabNode.id] ?? "audit") === "audit"
                              ? t("nav.secAudit")
                              : nodeSecurityTabs[tabNode.id] === "firewall"
                                ? t("nav.secFirewall")
                                : nodeSecurityTabs[tabNode.id] === "fail2ban"
                                  ? t("nav.secFail2ban")
                                  : t("nav.secClamav"))}
                          {subTab === "terminal" && t("nav.terminal")}
                          {subTab === "copilot" && t("nav.copilot")}
                        </span>
                      </div>
                      <div className="flex shrink-0 items-center gap-3">
                        <button
                          type="button"
                          onClick={() => setSplitTerminalOpen((v) => !v)}
                          title="Ctrl+`"
                          className={`flex items-center gap-1.5 rounded border px-2 py-0.5 text-[11px] font-medium transition ${
                            subTab === "terminal" ? "invisible pointer-events-none" : ""
                          } ${
                            splitTerminalOpen
                              ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                              : "border-zinc-700 bg-zinc-900 text-zinc-300 hover:border-zinc-600 hover:text-white"
                          }`}
                        >
                          <TerminalIcon className="h-3 w-3" />
                          {t("drawer.toggleBtn")}
                        </button>
                        <span className="font-mono text-[11px] text-zinc-500">
                          {tabNode.transport_mode} · {tabNode.capability_mode}
                        </span>
                      </div>
                    </header>

                    <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
                      <div className="relative min-h-0 flex-1 overflow-hidden">
                        {hasVisited("overview") && (
                          <div
                            className={
                              subTab === "overview"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <MetricsView
                              node={tabNode}
                              active={isTabActive && subTab === "overview"}
                              onOpenFilesPath={(path) => openNodeFiles(tabNode.id, path)}
                            />
                          </div>
                        )}
                        {hasVisited("docker") && (
                          <div
                            className={
                              subTab === "docker"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <DockerView
                              nodeId={tabNode.id}
                              nodeName={tabNode.name}
                              transportMode={tabNode.transport_mode}
                              canOperate={user.role === "admin" || user.role === "operator"}
                              active={isTabActive && subTab === "docker"}
                              subTab={nodeDockerTabs[tabNode.id] ?? "containers"}
                              onSubTabChange={(sub) =>
                                setNodeDockerTabs((prev) => ({
                                  ...prev,
                                  [tabNode.id]: sub,
                                }))
                              }
                              onRunInTerminal={(cmd) => runCommandInTerminal(tabNode.id, cmd)}
                              onOpenFilesPath={(path) => openNodeFiles(tabNode.id, path)}
                            />
                          </div>
                        )}
                        {hasVisited("ops") && (
                          <div
                            className={
                              subTab === "ops"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <HostOpsView
                              nodeId={tabNode.id}
                              nodeName={tabNode.name}
                              transportMode={tabNode.transport_mode}
                              canOperate={user.role === "admin" || user.role === "operator"}
                              active={isTabActive && subTab === "ops"}
                              hideSectionTabs
                              section={nodeOpsSections[tabNode.id] ?? "processes"}
                              onSectionChange={(section) =>
                                setNodeOpsSections((prev) => ({
                                  ...prev,
                                  [tabNode.id]: section,
                                }))
                              }
                              onRunInTerminal={(cmd) => runCommandInTerminal(tabNode.id, cmd)}
                            />
                          </div>
                        )}
                        {hasVisited("security") && (
                          <div
                            className={
                              subTab === "security"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <SecurityView
                              nodeId={tabNode.id}
                              nodeName={tabNode.name}
                              transportMode={tabNode.transport_mode}
                              canOperate={user.role === "admin" || user.role === "operator"}
                              active={isTabActive && subTab === "security"}
                              subTab={nodeSecurityTabs[tabNode.id] ?? "audit"}
                              onSubTabChange={(sub) =>
                                setNodeSecurityTabs((prev) => ({
                                  ...prev,
                                  [tabNode.id]: sub,
                                }))
                              }
                            />
                          </div>
                        )}
                        {hasVisited("terminal") && (
                          <div
                            className={
                              subTab === "terminal"
                                ? "h-full overflow-hidden p-5"
                                : "hidden"
                            }
                          >
                            <TerminalView
                              nodeId={tabNode.id}
                              capabilityMode={tabNode.capability_mode}
                              transportMode={tabNode.transport_mode}
                              active={isTabActive && subTab === "terminal"}
                              pendingCommand={
                                pendingTermCmd?.nodeId === tabNode.id ? pendingTermCmd : null
                              }
                              onCommandConsumed={() => setPendingTermCmd(null)}
                            />
                          </div>
                        )}
                        {hasVisited("files") && (
                          <div
                            className={
                              subTab === "files"
                                ? "h-full overflow-hidden p-5"
                                : "hidden"
                            }
                          >
                            <FilesView
                              nodeId={tabNode.id}
                              nodeName={tabNode.name}
                              initialPath={nodeFilesPaths[tabNode.id]}
                              transportMode={tabNode.transport_mode}
                              canOperate={user.role === "admin" || user.role === "operator"}
                              onOpenTerminalAtPath={(dir) => {
                                const escaped = `'${dir.replace(/'/g, "'\\''")}'`;
                                runCommandInTerminal(tabNode.id, `cd ${escaped}`);
                              }}
                            />
                          </div>
                        )}
                        {hasVisited("caddy") && (
                          <div
                            className={
                              subTab === "caddy"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <ServicesView nodeId={tabNode.id} nodeName={tabNode.name} mode="caddy" />
                          </div>
                        )}
                        {hasVisited("copilot") && (
                          <div
                            className={
                              subTab === "copilot"
                                ? "stable-scroll h-full overflow-y-auto p-5"
                                : "hidden"
                            }
                          >
                            <CopilotView nodeId={tabNode.id} />
                          </div>
                        )}
                      </div>

                      {isTabActive && splitTerminalOpen && (
                        <div
                          style={{ height: splitTerminalHeight }}
                          className={
                            subTab !== "terminal"
                              ? "flex shrink-0 flex-col border-t border-zinc-700 bg-zinc-950"
                              : "hidden"
                          }
                        >
                          <div
                            onMouseDown={(e) => {
                              e.preventDefault();
                              draggingSplitRef.current = {
                                startY: e.clientY,
                                startH: splitTerminalHeight,
                              };
                            }}
                            className="h-1.5 shrink-0 cursor-ns-resize bg-zinc-900 transition hover:bg-emerald-500/40"
                          />
                          <div className="min-h-0 flex-1">
                            <TerminalView
                              nodeId={tabNode.id}
                              capabilityMode={tabNode.capability_mode}
                              transportMode={tabNode.transport_mode}
                              active={isTabActive && splitTerminalOpen && subTab !== "terminal"}
                              compact
                              pendingCommand={
                                pendingTermCmd?.nodeId === tabNode.id ? pendingTermCmd : null
                              }
                              onCommandConsumed={() => setPendingTermCmd(null)}
                              onMaximize={() => {
                                setSplitTerminalOpen(false);
                                openNodeTab(tabNode.id, "terminal");
                              }}
                              onClose={() => setSplitTerminalOpen(false)}
                            />
                          </div>
                        </div>
                      )}
                    </div>
                  </div>
                );
              })}
          </main>
        </div>

        {/* Desktop Status Bar */}
        <footer className="flex h-6 shrink-0 items-center justify-between border-t border-zinc-800 bg-zinc-950 px-3 text-[11px] text-zinc-500">
          <div className="flex items-center gap-3">
            <span className="flex items-center gap-1.5">
              <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
              {desktopCfg?.mode === "remote"
                ? t("status.remote")
                : desktopCfg
                  ? t("status.local")
                  : t("status.web")}
            </span>
            <span>{t("status.onlineCount", { online: onlineCount, total: nodes.length })}</span>
            {activeNode && (
              <span className="font-mono text-zinc-400">
                {activeNode.name} ({activeNode.capability_mode})
              </span>
            )}
          </div>
          <div className="flex items-center gap-2 font-mono text-[10px]">
            <span className="hidden lg:inline text-zinc-600">{t("status.shortcuts")}</span>
            <button
              type="button"
              onClick={() => openTaskCenter()}
              title={t("tasks.title")}
              className={`flex items-center gap-1 rounded border px-1.5 py-0.5 text-[10px] transition ${
                runningCount > 0
                  ? "border-sky-500/40 bg-sky-950/50 text-sky-300"
                  : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
              }`}
            >
              {runningCount > 0 ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Activity className="h-3 w-3 text-emerald-400" />
              )}
              <span>{t("tasks.openButton")}</span>
              {runningCount > 0 && <span>({runningCount})</span>}
            </button>
            <button
              type="button"
              onClick={() => setShowShortcuts(true)}
              title={t("status.helpBtn")}
              className="flex items-center gap-1 rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
            >
              <HelpCircle className="h-3 w-3" />
              <span className="hidden sm:inline">{t("status.helpBtn")}</span>
            </button>
            <button
              type="button"
              onClick={toggleLocale}
              title={t("common.langTitle")}
              className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
            >
              {t("common.langToggle")}
            </button>
            {health && (
              <span>
                v{health.version} · {health.server_fingerprint.slice(0, 12)}
              </span>
            )}
          </div>
        </footer>

        {/* Host Custom Right-Click Context Menu */}
        {contextMenu && (
          <div
            style={{ left: contextMenu.x, top: contextMenu.y }}
            className="fixed z-50 w-44 rounded-lg border border-zinc-700 bg-zinc-900 py-1 text-xs shadow-2xl"
          >
            <div className="border-b border-zinc-800 px-3 py-1.5 font-medium text-zinc-300 truncate">
              {contextMenu.node.name}
            </div>
            {(
              [
                ["overview", t("ctx.overview"), Activity],
                ["terminal", t("ctx.terminal"), TerminalIcon],
                ["files", t("ctx.files"), FileCode2],
                ["caddy", t("nav.caddy"), Globe],
                ["copilot", t("ctx.copilot"), Sparkles],
              ] as const
            ).map(([subTab, label, Icon]) => (
              <button
                key={subTab}
                type="button"
                onClick={() => {
                  openNodeTab(contextMenu.node.id, subTab);
                  setContextMenu(null);
                }}
                className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
              >
                <Icon className="h-3.5 w-3.5 text-zinc-400" />
                {label}
              </button>
            ))}
            {contextMenu.node.transport_mode === "ssh" && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "processes");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <ListChecks className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.processes")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "docker");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <Box className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.docker")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "systemd");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <Cog className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.systemd")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "ports");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <Radio className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.ports")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "firewall");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <Shield className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.firewall")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    openNodeOps(contextMenu.node.id, "cron");
                    setContextMenu(null);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
                >
                  <Clock className="h-3.5 w-3.5 text-zinc-400" />
                  {t("ctx.cron")}
                </button>
              </>
            )}
            {user.role === "admin" && contextMenu.node.transport_mode === "ssh" && (
              <button
                type="button"
                onClick={() => {
                  const target = contextMenu.node;
                  setContextMenu(null);
                  openEditSshModal(target);
                }}
                className="mt-1 flex w-full items-center gap-2 border-t border-zinc-800 px-3 py-1.5 text-left text-zinc-300 hover:bg-zinc-800 hover:text-white"
              >
                <Pencil className="h-3.5 w-3.5 text-zinc-400" />
                {t("ctx.editNode")}
              </button>
            )}
            {user.role === "admin" && (
              <button
                type="button"
                onClick={() => {
                  const target = contextMenu.node;
                  setContextMenu(null);
                  setDeleteTargetNode(target);
                }}
                className="flex w-full items-center gap-2 border-t border-zinc-800 px-3 py-1.5 text-left text-red-400 hover:bg-red-500/10"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {t("ctx.deleteNode")}
              </button>
            )}
          </div>
        )}

        {/* Command Palette (Ctrl+K) */}
        {paletteOpen && (
          <div
            onClick={() => setPaletteOpen(false)}
            className="fixed inset-0 z-50 flex items-start justify-center bg-black/60 pt-20 p-4"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-lg overflow-hidden rounded-xl border border-zinc-700 bg-zinc-900 shadow-2xl"
            >
              <div className="flex items-center gap-2 border-b border-zinc-800 px-3 py-2.5">
                <Search className="h-4 w-4 text-zinc-400" />
                <input
                  ref={paletteInputRef}
                  value={paletteQuery}
                  onChange={(e) => setPaletteQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && paletteActions.length > 0) {
                      e.preventDefault();
                      paletteActions[0].run();
                      setPaletteOpen(false);
                    }
                  }}
                  placeholder={t("palette.placeholder")}
                  className="flex-1 bg-transparent text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
                />
                <kbd className="rounded border border-zinc-700 bg-zinc-950 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400">
                  ESC
                </kbd>
              </div>
              <div className="max-h-72 overflow-y-auto p-1.5">
                {paletteActions.map((act) => (
                  <button
                    key={act.id}
                    type="button"
                    onClick={() => {
                      act.run();
                      setPaletteOpen(false);
                    }}
                    className="flex w-full items-center justify-between rounded-md px-3 py-2 text-left text-xs text-zinc-200 hover:bg-zinc-800"
                  >
                    <span>{act.label}</span>
                    {act.hint && (
                      <span className="font-mono text-[10px] text-zinc-500">{act.hint}</span>
                    )}
                  </button>
                ))}
                {paletteActions.length === 0 && (
                  <div className="px-3 py-6 text-center text-xs text-zinc-500">
                    {t("palette.empty")}
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {/* Enroll Agent Modal */}
        {showEnroll && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
            <div className="w-full max-w-lg space-y-4 rounded-xl border border-zinc-800 bg-zinc-900 p-5">
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold">{t("enroll.title")}</h3>
                <button
                  onClick={() => setShowEnroll(false)}
                  className="text-xs text-zinc-400 hover:text-zinc-200"
                >
                  {t("common.close")}
                </button>
              </div>
              {modalError && <div className="text-xs text-red-400">{modalError}</div>}

              {!enrollResult ? (
                <div className="space-y-3">
                  <div className="space-y-1">
                    <label className="text-xs text-zinc-400">{t("enroll.labelTitle")}</label>
                    <input
                      value={enrollLabel}
                      onChange={(e) => setEnrollLabel(e.target.value)}
                      placeholder={t("enroll.labelPlaceholder")}
                      className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="text-xs text-zinc-400">{t("enroll.modeTitle")}</label>
                    <select
                      value={enrollMode}
                      onChange={(e) =>
                        setEnrollMode(e.target.value as "observer" | "container" | "full")
                      }
                      className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                    >
                      <option value="observer">{t("enroll.modeObserver")}</option>
                      <option value="container">{t("enroll.modeContainer")}</option>
                      <option value="full">{t("enroll.modeFull")}</option>
                    </select>
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs text-zinc-400">{t("enroll.serverUrlTitle")}</label>
                    <input
                      value={enrollPublicUrl}
                      onChange={(e) => setEnrollPublicUrl(e.target.value)}
                      placeholder={t("enroll.serverUrlPlaceholder")}
                      className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 font-mono text-xs"
                    />
                    <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5 text-[11px]">
                      <label className="flex cursor-pointer items-center gap-1.5 text-zinc-400">
                        <input
                          type="checkbox"
                          checked={enrollSaveAsDefault}
                          onChange={(e) => setEnrollSaveAsDefault(e.target.checked)}
                          className="rounded border-zinc-700 bg-zinc-950"
                        />
                        <span>{t("enroll.saveAsDefault")}</span>
                      </label>
                      <button
                        type="button"
                        onClick={() => {
                          setShowEnroll(false);
                          void openSettingsView();
                        }}
                        className="text-emerald-400 hover:text-emerald-300"
                      >
                        {t("enroll.openSettingsLink")} →
                      </button>
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={enrollGenerating}
                    onClick={() => void handleGenerateEnroll()}
                    className="w-full rounded bg-emerald-600 py-2 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    {enrollGenerating ? t("enroll.generating") : t("enroll.generate")}
                  </button>
                </div>
              ) : (
                <div className="space-y-3">
                  {enrollResult.is_loopback_url && (
                    <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px] leading-relaxed text-amber-200">
                      {t("enroll.loopbackWarn", { url: enrollResult.effective_public_url })}
                    </div>
                  )}

                  <p className="text-xs text-zinc-300">{t("enroll.runPrompt")}</p>

                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-[11px] text-zinc-400">
                      <span className="font-medium text-emerald-300">
                        {t("enroll.oneClickLabel")}
                      </span>
                      <span className="font-mono text-zinc-500">
                        {t("enroll.expiresAt", {
                          time: new Date(enrollResult.expires_at * 1000).toLocaleTimeString(),
                        })}
                      </span>
                    </div>
                    <div className="selectable rounded-lg border border-emerald-500/30 bg-zinc-950 p-3 font-mono text-[11px] break-all text-emerald-300">
                      {enrollResult.install_command}
                      <div className="mt-2.5 flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => {
                            void navigator.clipboard.writeText(enrollResult.install_command);
                            setCopied(true);
                            window.setTimeout(() => setCopied(false), 1500);
                          }}
                          className="flex items-center gap-1 rounded bg-emerald-600/20 px-2.5 py-1 text-[11px] font-medium text-emerald-200 hover:bg-emerald-600/30"
                        >
                          {copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
                          {copied ? t("common.copied") : t("enroll.copyCmd")}
                        </button>
                        <button
                          type="button"
                          onClick={() => setEnrollResult(null)}
                          className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
                        >
                          {t("enroll.regenerate")}
                        </button>
                      </div>
                    </div>
                  </div>

                  <details className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-2.5 text-[11px]">
                    <summary className="cursor-pointer select-none font-medium text-zinc-400 hover:text-zinc-200">
                      {t("enroll.advancedToggle")}
                    </summary>
                    <div className="mt-2.5 space-y-2.5">
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-zinc-400">
                          <span>{t("enroll.manualLabel")}</span>
                          <button
                            type="button"
                            onClick={() => {
                              void navigator.clipboard.writeText(enrollResult.run_command);
                              setCopiedManual(true);
                              window.setTimeout(() => setCopiedManual(false), 1500);
                            }}
                            className="text-zinc-300 hover:text-white"
                          >
                            {copiedManual ? t("common.copied") : t("common.copy")}
                          </button>
                        </div>
                        <div className="selectable rounded border border-zinc-800 bg-zinc-900/70 p-2 font-mono text-[10px] break-all text-zinc-300">
                          {enrollResult.run_command}
                        </div>
                      </div>

                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-zinc-400">
                          <span>{t("enroll.uninstallLabel")}</span>
                          <button
                            type="button"
                            onClick={() => {
                              void navigator.clipboard.writeText(enrollResult.uninstall_command);
                              setCopiedUninstall(true);
                              window.setTimeout(() => setCopiedUninstall(false), 1500);
                            }}
                            className="text-zinc-300 hover:text-white"
                          >
                            {copiedUninstall ? t("common.copied") : t("common.copy")}
                          </button>
                        </div>
                        <div className="selectable rounded border border-zinc-800 bg-zinc-900/70 p-2 font-mono text-[10px] break-all text-zinc-400">
                          {enrollResult.uninstall_command}
                        </div>
                      </div>
                    </div>
                  </details>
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
                <h3 className="text-sm font-semibold">{t("ssh.title")}</h3>
                <button
                  type="button"
                  onClick={() => setShowSsh(false)}
                  className="text-xs text-zinc-400 hover:text-zinc-200"
                >
                  {t("common.close")}
                </button>
              </div>
              {modalError && <div className="text-xs text-red-400">{modalError}</div>}

              <div className="grid grid-cols-2 gap-3">
                <input
                  required
                  placeholder={t("ssh.namePlaceholder")}
                  value={sshForm.name}
                  onChange={(e) => setSshForm({ ...sshForm, name: e.target.value })}
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
                <input
                  required
                  placeholder={t("ssh.hostPlaceholder")}
                  value={sshForm.ssh_host}
                  onChange={(e) => setSshForm({ ...sshForm, ssh_host: e.target.value })}
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
                <input
                  required
                  placeholder={t("ssh.userPlaceholder")}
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
                <option value="private_key">{t("ssh.authPrivateKey")}</option>
                <option value="password">{t("ssh.authPassword")}</option>
              </select>

              <textarea
                required
                rows={4}
                placeholder={
                  sshForm.auth_type === "private_key"
                    ? t("ssh.secretKeyPlaceholder")
                    : t("ssh.secretPwPlaceholder")
                }
                value={sshForm.secret}
                onChange={(e) => setSshForm({ ...sshForm, secret: e.target.value })}
                className="w-full rounded border border-zinc-700 bg-zinc-950 p-2.5 font-mono text-xs"
              />

              <input
                placeholder={t("ssh.tagsPlaceholder")}
                value={sshForm.tagsText}
                onChange={(e) => setSshForm({ ...sshForm, tagsText: e.target.value })}
                className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />

              <button
                type="submit"
                className="w-full rounded bg-emerald-600 py-2 text-xs font-medium text-white hover:bg-emerald-500"
              >
                {t("ssh.save")}
              </button>
            </form>
          </div>
        )}

        {/* Edit SSH Node Modal */}
        {editingSshNode && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
            <form
              onSubmit={(e) => void handleUpdateSsh(e)}
              className="w-full max-w-lg space-y-3 rounded-xl border border-zinc-800 bg-zinc-900 p-5"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold">
                  {t("ssh.editTitle", { name: editingSshNode.name })}
                </h3>
                <button
                  type="button"
                  onClick={() => setEditingSshNode(null)}
                  className="text-xs text-zinc-400 hover:text-zinc-200"
                >
                  {t("common.close")}
                </button>
              </div>
              {modalError && <div className="text-xs text-red-400">{modalError}</div>}

              <div className="grid grid-cols-2 gap-3">
                <input
                  required
                  placeholder={t("ssh.namePlaceholder")}
                  value={editSshForm.name}
                  onChange={(e) => setEditSshForm({ ...editSshForm, name: e.target.value })}
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
                <input
                  required
                  placeholder={t("ssh.hostPlaceholder")}
                  value={editSshForm.ssh_host}
                  onChange={(e) => setEditSshForm({ ...editSshForm, ssh_host: e.target.value })}
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
                <input
                  required
                  placeholder={t("ssh.userPlaceholder")}
                  value={editSshForm.ssh_user}
                  onChange={(e) => setEditSshForm({ ...editSshForm, ssh_user: e.target.value })}
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
                <input
                  type="number"
                  required
                  value={editSshForm.ssh_port}
                  onChange={(e) =>
                    setEditSshForm({ ...editSshForm, ssh_port: Number(e.target.value) })
                  }
                  className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                />
              </div>

              <input
                placeholder={t("ssh.tagsPlaceholder")}
                value={editSshForm.tagsText}
                onChange={(e) => setEditSshForm({ ...editSshForm, tagsText: e.target.value })}
                className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
              />

              <div className="space-y-1.5 rounded-lg border border-zinc-800 bg-zinc-950/60 p-2.5 text-xs">
                <div className="text-zinc-400">{t("ssh.hostKeyFp")}</div>
                <div className="selectable truncate font-mono text-[11px] text-zinc-300">
                  {editingSshNode.ssh_host_key_fp || t("ssh.hostKeyUnset")}
                </div>
                {editingSshNode.ssh_host_key_fp && (
                  <label className="flex cursor-pointer items-center gap-2 pt-1 text-[11px] text-amber-300">
                    <input
                      type="checkbox"
                      checked={editSshForm.reset_host_key_fp}
                      onChange={(e) =>
                        setEditSshForm({ ...editSshForm, reset_host_key_fp: e.target.checked })
                      }
                      className="accent-amber-500"
                    />
                    {t("ssh.resetHostKeyFp")}
                  </label>
                )}
              </div>

              <div className="space-y-1.5">
                <div className="text-[11px] text-zinc-400">{t("ssh.editSecretHint")}</div>
                <select
                  value={editSshForm.auth_type}
                  onChange={(e) =>
                    setEditSshForm({
                      ...editSshForm,
                      auth_type: e.target.value as "private_key" | "password",
                    })
                  }
                  className="w-full rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs"
                >
                  <option value="private_key">{t("ssh.authPrivateKey")}</option>
                  <option value="password">{t("ssh.authPassword")}</option>
                </select>
                <textarea
                  rows={3}
                  placeholder={
                    editSshForm.auth_type === "private_key"
                      ? t("ssh.secretKeyPlaceholder")
                      : t("ssh.secretPwPlaceholder")
                  }
                  value={editSshForm.secret}
                  onChange={(e) => setEditSshForm({ ...editSshForm, secret: e.target.value })}
                  className="w-full rounded border border-zinc-700 bg-zinc-950 p-2.5 font-mono text-xs"
                />
              </div>

              <button
                type="submit"
                className="w-full rounded bg-emerald-600 py-2 text-xs font-medium text-white hover:bg-emerald-500"
              >
                {t("ssh.saveChanges")}
              </button>
            </form>
          </div>
        )}

        {/* Confirm Delete Node Modal */}
        {deleteTargetNode && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
            <div className="w-full max-w-sm space-y-4 rounded-xl border border-zinc-800 bg-zinc-900 p-5">
              <div className="space-y-1.5">
                <h3 className="text-sm font-semibold text-red-300">
                  {t("node.deleteConfirmTitle")}
                </h3>
                <p className="text-xs leading-relaxed text-zinc-400">
                  {t("node.deleteConfirmDesc", { name: deleteTargetNode.name })}
                </p>
              </div>
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setDeleteTargetNode(null)}
                  className="rounded border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-700"
                >
                  {t("ops.cancel")}
                </button>
                <button
                  type="button"
                  onClick={() => void handleDeleteNode(deleteTargetNode.id)}
                  className="rounded bg-red-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-red-500"
                >
                  {t("node.deleteConfirmBtn")}
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Keyboard Shortcuts Cheatsheet Modal */}
        {showShortcuts && (
          <div
            onClick={() => setShowShortcuts(false)}
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-md space-y-3 rounded-xl border border-zinc-800 bg-zinc-900 p-5"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold text-zinc-100">{t("shortcuts.title")}</h3>
                <button
                  type="button"
                  onClick={() => setShowShortcuts(false)}
                  className="text-xs text-zinc-400 hover:text-zinc-200"
                >
                  {t("common.close")}
                </button>
              </div>
              <div className="divide-y divide-zinc-800 text-xs">
                {(
                  [
                    ["Ctrl+K", t("shortcuts.palette")],
                    ["Ctrl+B", t("shortcuts.sidebar")],
                    ["Ctrl+`", t("shortcuts.drawer")],
                    ["Alt+1 .. 6", t("shortcuts.subtabs")],
                    ["Ctrl+S", t("shortcuts.saveFile")],
                    ["Ctrl+W", t("shortcuts.closeTab")],
                  ] as const
                ).map(([keys, desc]) => (
                  <div key={keys} className="flex items-center justify-between gap-4 py-2">
                    <span className="text-zinc-300">{desc}</span>
                    <kbd className="shrink-0 rounded border border-zinc-700 bg-zinc-950 px-2 py-0.5 font-mono text-[11px] text-emerald-300">
                      {keys}
                    </kbd>
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}

      </>
    );
  }

  return (
    <div
      className={`flex h-screen flex-col overflow-hidden bg-zinc-950 text-zinc-100 ${
        desktopCfg ? "desktop-shell border border-zinc-800/80" : ""
      }`}
    >
      {desktopCfg && (
        <TitleBar
          mode={desktopCfg.mode}
          authenticated={Boolean(user)}
          sidebarOpen={sidebarOpen}
          onToggleSidebar={() => setSidebarOpen((v) => !v)}
          onOpenPalette={() => {
            setPaletteQuery("");
            setPaletteOpen(true);
          }}
        />
      )}
      {bodyContent}
      <TopRightToastViewport />
      <TaskCenterDrawer
        onOpenAudit={user?.role === "admin" ? () => void openAuditView() : undefined}
      />
    </div>
  );
}
