import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  Box,
  Check,
  Copy,
  Download,
  Eye,
  EyeOff,
  FileText,
  FolderOpen,
  GitBranch,
  Loader2,
  Pause,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  RotateCw,
  Save,
  Search,
  ShieldCheck,
  Square,
  Terminal as TerminalIcon,
  Trash2,
  WrapText,
  X,
} from "lucide-react";
import {
  api,
  ApiError,
  wsUrl,
  type ComposeProject,
  type CreateDockerContainerPayload,
  type DockerContainer,
  type DockerContainerDetail,
  type DockerDaemonConfig,
  type DockerImage,
  type DockerNetwork,
  type DockerVolume,
  type GitCommit,
} from "../api";
import { useI18n } from "../i18n";
import { useTasks } from "../tasks";

export type DockerSubTab = "containers" | "images" | "compose" | "networks" | "volumes" | "daemon";
type SortDir = "asc" | "desc";
type ContainerSortKey = "name" | "image" | "state" | "mem";
type ImageSortKey = "repository" | "tag" | "status" | "size";

function SortHeader({
  label,
  active,
  dir,
  onClick,
}: {
  label: string;
  active: boolean;
  dir: SortDir;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`group inline-flex items-center gap-1 font-medium transition hover:text-zinc-100 ${
        active ? "text-emerald-300" : "text-zinc-400"
      }`}
    >
      <span>{label}</span>
      {active ? (
        dir === "asc" ? (
          <ArrowUp className="h-3 w-3 shrink-0" />
        ) : (
          <ArrowDown className="h-3 w-3 shrink-0" />
        )
      ) : (
        <ArrowUpDown className="h-3 w-3 shrink-0 opacity-35 transition group-hover:opacity-80" />
      )}
    </button>
  );
}

function SimpleDiff({ before, after }: { before: string; after: string }) {
  const { t } = useI18n();
  const prevLines = before.split("\n");
  const nextLines = after.split("\n");
  const max = Math.max(prevLines.length, nextLines.length);
  const rows: { kind: "same" | "add" | "del"; line: string }[] = [];
  for (let i = 0; i < max; i += 1) {
    const a = prevLines[i];
    const b = nextLines[i];
    if (a === b) {
      rows.push({ kind: "same", line: a ?? "" });
    } else {
      if (a !== undefined) rows.push({ kind: "del", line: a });
      if (b !== undefined) rows.push({ kind: "add", line: b });
    }
  }
  return (
    <div className="max-h-48 overflow-auto rounded-lg border border-zinc-800 bg-zinc-950 font-mono text-[11px]">
      <div className="border-b border-zinc-800 bg-zinc-900 px-3 py-1 text-zinc-400">
        {t("services.diffTitle")}
      </div>
      {rows.map((r, i) => (
        <div
          key={i}
          className={`px-3 py-0.5 whitespace-pre-wrap ${
            r.kind === "add"
              ? "bg-emerald-950/50 text-emerald-300"
              : r.kind === "del"
                ? "bg-red-950/50 text-red-300"
                : "text-zinc-500"
          }`}
        >
          {r.kind === "add" ? "+ " : r.kind === "del" ? "- " : "  "}
          {r.line}
        </div>
      ))}
    </div>
  );
}

interface DockerViewProps {
  nodeId: string;
  nodeName?: string;
  transportMode: "agent" | "ssh";
  canOperate: boolean;
  active?: boolean;
  subTab: DockerSubTab;
  onSubTabChange?: (sub: DockerSubTab) => void;
  onRunInTerminal?: (command: string) => void;
  onOpenFilesPath?: (path: string) => void;
}

export function DockerView({
  nodeId,
  nodeName,
  transportMode,
  canOperate,
  active = true,
  subTab,
  onRunInTerminal,
  onOpenFilesPath,
}: DockerViewProps) {
  const { t } = useI18n();
  const { runTask, trackServerTask, isBusy, pushToast } = useTasks();

  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [loadedTabs, setLoadedTabs] = useState<Partial<Record<DockerSubTab, boolean>>>({});
  const loadedTabsRef = useRef<Partial<Record<DockerSubTab, boolean>>>({});
  const reqSeqRef = useRef<Record<DockerSubTab, number>>({
    containers: 0,
    images: 0,
    compose: 0,
    networks: 0,
    volumes: 0,
    daemon: 0,
  });

  // Containers & Images
  const [dockerAvailable, setDockerAvailable] = useState(true);
  const [containers, setContainers] = useState<DockerContainer[]>([]);
  const [images, setImages] = useState<DockerImage[]>([]);
  const [query, setQuery] = useState("");
  const [stateFilter, setStateFilter] = useState<"all" | "running" | "stopped">("all");
  const [cSortKey, setCSortKey] = useState<ContainerSortKey>("state");
  const [cSortDir, setCSortDir] = useState<SortDir>("desc");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [confirmRemoveCid, setConfirmRemoveCid] = useState<string | null>(null);

  // Images pull & sort
  const [iSortKey, setISortKey] = useState<ImageSortKey>("size");
  const [iSortDir, setISortDir] = useState<SortDir>("desc");
  const [pullImageInput, setPullImageInput] = useState("");
  const [confirmPruneAll, setConfirmPruneAll] = useState(false);

  // Create container drawer
  const [createOpen, setCreateOpen] = useState(false);
  const [cName, setCName] = useState("");
  const [cImage, setCImage] = useState("");
  const [cPullFirst, setCPullFirst] = useState(true);
  const [cRestart, setCRestart] = useState("unless-stopped");
  const [cNetwork, setCNetwork] = useState("");
  const [cPorts, setCPorts] = useState<string[]>([""]);
  const [cVolumes, setCVolumes] = useState<string[]>([""]);
  const [cEnv, setCEnv] = useState<string[]>([""]);
  const [cMemoryMb, setCMemoryMb] = useState("");
  const [cCpus, setCCpus] = useState("");
  const [cCmd, setCCmd] = useState("");

  // Inspect & Live Logs drawer
  const [detailCid, setDetailCid] = useState<string | null>(null);
  const [detailTab, setDetailTab] = useState<"logs" | "overview" | "mounts" | "env">("logs");
  const [detailLoading, setDetailLoading] = useState(false);
  const [detail, setDetail] = useState<DockerContainerDetail | null>(null);
  const [liveLogs, setLiveLogs] = useState("");
  const [followLogs, setFollowLogs] = useState(true);
  const [logsWrap, setLogsWrap] = useState(true);
  const [logFilter, setLogFilter] = useState("");
  const [maskSecrets, setMaskSecrets] = useState(true);
  const [logStreamStatus, setLogStreamStatus] = useState<"connecting" | "live" | "closed">(
    "connecting",
  );
  const logBoxRef = useRef<HTMLPreElement | null>(null);
  const logWsRef = useRef<WebSocket | null>(null);

  // Compose state
  const [projects, setProjects] = useState<ComposeProject[]>([]);
  const [projectDir, setProjectDir] = useState("/opt/stacks/demo");
  const [composeOriginal, setComposeOriginal] = useState("");
  const [composeDraft, setComposeDraft] = useState("");
  const [composeSha, setComposeSha] = useState("");
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [composeLog, setComposeLog] = useState("");
  const [composeBusy, setComposeBusy] = useState(false);
  const [newStackOpen, setNewStackOpen] = useState(false);
  const [newStackName, setNewStackName] = useState("");
  const [newStackBase, setNewStackBase] = useState("/opt/stacks");
  const [newStackYaml, setNewStackYaml] = useState(
    "services:\n  app:\n    image: nginx:1.27-alpine\n    restart: unless-stopped\n    ports:\n      - \"8080:80\"\n",
  );

  // Networks & Volumes
  const [networks, setNetworks] = useState<DockerNetwork[]>([]);
  const [netCreateOpen, setNetCreateOpen] = useState(false);
  const [netName, setNetName] = useState("");
  const [netDriver, setNetDriver] = useState("bridge");
  const [netSubnet, setNetSubnet] = useState("");

  const [volumes, setVolumes] = useState<DockerVolume[]>([]);
  const [volCreateOpen, setVolCreateOpen] = useState(false);
  const [volName, setVolName] = useState("");
  const [volDriver, setVolDriver] = useState("local");

  // Daemon Config
  const [daemonCfg, setDaemonCfg] = useState<DockerDaemonConfig | null>(null);
  const [daemonMode, setDaemonMode] = useState<"form" | "raw">("form");
  const [daemonMirrors, setDaemonMirrors] = useState("");
  const [daemonLogDriver, setDaemonLogDriver] = useState("json-file");
  const [daemonMaxSize, setDaemonMaxSize] = useState("50m");
  const [daemonMaxFile, setDaemonMaxFile] = useState("3");
  const [daemonRaw, setDaemonRaw] = useState("{\n}\n");

  const syncFormFromDaemon = (cfg: DockerDaemonConfig) => {
    setDaemonCfg(cfg);
    setDaemonRaw(cfg.raw_json);
    setDaemonMirrors(cfg.registry_mirrors.join("\n"));
    setDaemonLogDriver(cfg.log_driver || "json-file");
    setDaemonMaxSize(cfg.log_max_size || "50m");
    setDaemonMaxFile(cfg.log_max_file || "3");
  };

  const buildRawFromDaemonForm = (): string => {
    let base: Record<string, unknown> = {};
    try {
      const parsed = JSON.parse(daemonRaw);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        base = { ...parsed };
      }
    } catch {
      base = {};
    }
    const mirrors = daemonMirrors
      .split("\n")
      .map((s) => s.trim())
      .filter(Boolean);
    if (mirrors.length > 0) base["registry-mirrors"] = mirrors;
    else delete base["registry-mirrors"];

    if (daemonLogDriver.trim()) base["log-driver"] = daemonLogDriver.trim();
    else delete base["log-driver"];

    const existingOpts =
      base["log-opts"] && typeof base["log-opts"] === "object" && !Array.isArray(base["log-opts"])
        ? { ...(base["log-opts"] as Record<string, unknown>) }
        : {};
    if (daemonMaxSize.trim()) existingOpts["max-size"] = daemonMaxSize.trim();
    else delete existingOpts["max-size"];
    if (daemonMaxFile.trim()) existingOpts["max-file"] = daemonMaxFile.trim();
    else delete existingOpts["max-file"];

    if (Object.keys(existingOpts).length > 0) base["log-opts"] = existingOpts;
    else delete base["log-opts"];

    return `${JSON.stringify(base, null, 2)}\n`;
  };

  const loadComposeFile = async (dir: string, explicitFile?: string) => {
    setComposeBusy(true);
    setComposeLog("");
    const candidate =
      explicitFile || `${dir.replace(/\/+$/, "")}/compose.yaml`;
    try {
      const res = await api.readFile(nodeId, candidate);
      setComposeOriginal(res.file.content);
      setComposeDraft(res.file.content);
      setComposeSha(res.file.sha256);
      const hist = await api.gitHistory(nodeId, dir).catch(() => ({ commits: [] }));
      setCommits(hist.commits);
    } catch (err) {
      if (!explicitFile) {
        try {
          const alt = await api.readFile(nodeId, `${dir.replace(/\/+$/, "")}/docker-compose.yml`);
          setComposeOriginal(alt.file.content);
          setComposeDraft(alt.file.content);
          setComposeSha(alt.file.sha256);
          const hist = await api.gitHistory(nodeId, dir).catch(() => ({ commits: [] }));
          setCommits(hist.commits);
          return;
        } catch {
          // fall through
        }
      }
      setComposeLog(err instanceof ApiError ? `${err.code}: ${err.message}` : String(err));
    } finally {
      setComposeBusy(false);
    }
  };

  const loadTab = async (target: DockerSubTab, silent = false) => {
    if (transportMode !== "ssh") return;
    const seq = ++reqSeqRef.current[target];
    if (!silent) setLoading(true);
    setError(null);
    try {
      if (target === "containers" || target === "images") {
        const [cRes, iRes, nRes] = await Promise.all([
          api.listDockerContainers(nodeId),
          api.listDockerImages(nodeId).catch(() => ({ items: [] })),
          api.listDockerNetworks(nodeId).catch(() => ({ items: [] })),
        ]);
        if (reqSeqRef.current[target] !== seq) return;
        setDockerAvailable(cRes.available);
        setContainers(cRes.items);
        setImages(iRes.items);
        setNetworks(nRes.items);
        loadedTabsRef.current.containers = true;
        loadedTabsRef.current.images = true;
        setLoadedTabs((prev) => ({ ...prev, containers: true, images: true }));
      } else if (target === "compose") {
        const res = await api.listComposeProjects(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setProjects(res.projects);
        if (res.projects.length > 0 && !loadedTabsRef.current.compose) {
          setProjectDir(res.projects[0].project_dir);
          void loadComposeFile(res.projects[0].project_dir, res.projects[0].compose_file);
        }
        loadedTabsRef.current.compose = true;
        setLoadedTabs((prev) => ({ ...prev, compose: true }));
      } else if (target === "networks") {
        const res = await api.listDockerNetworks(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setNetworks(res.items);
        loadedTabsRef.current.networks = true;
        setLoadedTabs((prev) => ({ ...prev, networks: true }));
      } else if (target === "volumes") {
        const res = await api.listDockerVolumes(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setVolumes(res.items);
        loadedTabsRef.current.volumes = true;
        setLoadedTabs((prev) => ({ ...prev, volumes: true }));
      } else if (target === "daemon") {
        const cfg = await api.getDockerDaemonConfig(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        syncFormFromDaemon(cfg);
        loadedTabsRef.current.daemon = true;
        setLoadedTabs((prev) => ({ ...prev, daemon: true }));
      }
    } catch (err) {
      if (reqSeqRef.current[target] === seq) {
        setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
      }
    } finally {
      if (!silent && reqSeqRef.current[target] === seq) setLoading(false);
    }
  };

  useEffect(() => {
    loadedTabsRef.current = {};
    setLoadedTabs({});
    setSelectedIds(new Set());
    setConfirmRemoveCid(null);
    setConfirmPruneAll(false);
    setDetailCid(null);
    setDetail(null);
    setCreateOpen(false);
  }, [nodeId]);

  useEffect(() => {
    if (!active) return;
    void loadTab(subTab, Boolean(loadedTabsRef.current[subTab]));
  }, [nodeId, subTab, transportMode, active]);

  // Live Follow Logs WebSocket inside container detail drawer
  useEffect(() => {
    if (!detailCid || !active) {
      if (logWsRef.current) {
        logWsRef.current.close();
        logWsRef.current = null;
      }
      return;
    }
    if (!followLogs) {
      if (logWsRef.current) {
        logWsRef.current.close();
        logWsRef.current = null;
      }
      setLogStreamStatus("closed");
      return;
    }

    setLiveLogs("");
    setLogStreamStatus("connecting");
    const ws = new WebSocket(
      wsUrl(
        `/api/v1/nodes/${encodeURIComponent(nodeId)}/docker/logs/stream?container_id=${encodeURIComponent(detailCid)}&tail=200`,
      ),
    );
    logWsRef.current = ws;

    ws.onopen = () => setLogStreamStatus("live");
    ws.onmessage = (evt) => {
      try {
        const msg = JSON.parse(evt.data);
        if (msg.type === "log" && typeof msg.chunk === "string") {
          setLiveLogs((prev) => {
            const next = prev + msg.chunk;
            return next.length > 300_000 ? next.slice(next.length - 250_000) : next;
          });
        } else if (msg.type === "error" && typeof msg.message === "string") {
          setLiveLogs((prev) => `${prev}\n[ERROR] ${msg.message}\n`);
          setLogStreamStatus("closed");
        } else if (msg.type === "exit") {
          setLogStreamStatus("closed");
        }
      } catch {
        // ignore
      }
    };
    ws.onclose = () => setLogStreamStatus("closed");
    ws.onerror = () => setLogStreamStatus("closed");

    return () => {
      ws.close();
      logWsRef.current = null;
    };
  }, [detailCid, followLogs, nodeId, active]);

  useEffect(() => {
    if (followLogs && detailTab === "logs" && logBoxRef.current) {
      logBoxRef.current.scrollTop = logBoxRef.current.scrollHeight;
    }
  }, [liveLogs, followLogs, detailTab]);

  const openContainerDetail = async (
    c: DockerContainer,
    tab: "logs" | "overview" | "mounts" | "env" = "overview",
  ) => {
    setDetailCid(c.id);
    setDetailTab(tab);
    setFollowLogs(tab === "logs");
    setDetailLoading(true);
    try {
      const res = await api.inspectDockerContainer(nodeId, c.id);
      setDetail(res);
    } catch (err) {
      pushToast({
        kind: "error",
        title: `Inspect ${c.name}`,
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    } finally {
      setDetailLoading(false);
    }
  };

  const handleContainerAction = async (
    c: DockerContainer,
    action: "start" | "stop" | "restart" | "pause" | "unpause" | "remove" | "force_remove",
  ) => {
    setConfirmRemoveCid(null);
    await runTask(
      {
        key: `docker-${nodeId}-${c.id}-${action}`,
        title: `Docker ${action} · ${c.name}`,
        category: "docker",
        target: `${c.name} (${c.id.slice(0, 12)})`,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: `${c.name}: ${action}`,
          output: res.output,
        }),
      },
      async () => {
        const res = await api.dockerAction(nodeId, c.id, action);
        if (action === "remove" || action === "force_remove") {
          if (detailCid === c.id) setDetailCid(null);
        } else if (detailCid === c.id) {
          void api.inspectDockerContainer(nodeId, c.id).then(setDetail).catch(() => {});
        }
        await loadTab("containers", true);
        return res;
      },
    );
  };

  const handleBatchAction = async (action: "start" | "stop" | "restart") => {
    const targets = containers.filter((c) => selectedIds.has(c.id));
    if (targets.length === 0) return;
    await runTask(
      {
        key: `docker-batch-${nodeId}-${action}`,
        title: `Docker batch ${action} (${targets.length})`,
        category: "docker",
        target: targets.map((c) => c.name).join(", "),
        nodeId,
        nodeName,
        successResult: (logs) => ({
          summary: `${action} × ${targets.length}`,
          output: logs.join("\n"),
        }),
      },
      async () => {
        const outputs: string[] = [];
        for (const c of targets) {
          const r = await api.dockerAction(nodeId, c.id, action);
          outputs.push(`${c.name}: ${r.output || "OK"}`);
        }
        setSelectedIds(new Set());
        await loadTab("containers", true);
        return outputs;
      },
    );
  };

  const handleCreateContainer = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!cImage.trim()) return;
    const payload: CreateDockerContainerPayload = {
      name: cName.trim(),
      image: cImage.trim(),
      pull_first: cPullFirst,
      restart_policy: cRestart || undefined,
      network: cNetwork.trim() || undefined,
      ports: cPorts.map((s) => s.trim()).filter(Boolean),
      volumes: cVolumes.map((s) => s.trim()).filter(Boolean),
      env: cEnv.map((s) => s.trim()).filter(Boolean),
      memory_mb: cMemoryMb.trim() ? Number(cMemoryMb) : undefined,
      cpus: cCpus.trim() ? Number(cCpus) : undefined,
      cmd: cCmd.trim() || undefined,
    };
    try {
      const res = await api.createDockerContainer(nodeId, payload);
      setCreateOpen(false);
      setCName("");
      setCImage("");
      setCPorts([""]);
      setCVolumes([""]);
      setCEnv([""]);
      setCMemoryMb("");
      setCCpus("");
      setCCmd("");
      trackServerTask(res.task_id, {
        key: `docker-create-${nodeId}`,
        title: `${t("docker.createContainer")} · ${payload.name || payload.image}`,
        category: "docker",
        target: `${payload.name || "(auto)"} (${payload.image})`,
        nodeId,
        nodeName,
        openDrawer: true,
        onDone: (ok) => {
          if (ok) void loadTab("containers", true);
        },
      });
    } catch (err) {
      pushToast({
        kind: "error",
        title: t("docker.createContainer"),
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    }
  };

  const handlePullImage = async (e: React.FormEvent) => {
    e.preventDefault();
    const img = pullImageInput.trim();
    if (!img) return;
    try {
      const res = await api.pullDockerImage(nodeId, img);
      setPullImageInput("");
      trackServerTask(res.task_id, {
        key: `docker-pull-${nodeId}-${img}`,
        title: `${t("docker.pullImage")} · ${img}`,
        category: "docker",
        target: img,
        nodeId,
        nodeName,
        openDrawer: true,
        onDone: (ok) => {
          if (ok) void loadTab("images", true);
        },
      });
    } catch (err) {
      pushToast({
        kind: "error",
        title: `${t("docker.pullImage")} · ${img}`,
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    }
  };

  const handlePruneImages = async (all: boolean) => {
    setConfirmPruneAll(false);
    const title = all ? t("ops.dockerPruneAll") : t("ops.dockerPruneDangling");
    await runTask(
      {
        key: `docker-prune-${all ? "all" : "dangling"}-${nodeId}`,
        title,
        category: "docker",
        target: all ? "docker image prune -a -f" : "docker image prune -f",
        nodeId,
        nodeName,
        successResult: (res) => {
          const trimmed = res.output.trim();
          const lines = trimmed
            .split("\n")
            .map((l) => l.trim())
            .filter(Boolean);
          const last = lines[lines.length - 1] ?? "";
          const zero = /\bTotal reclaimed space:\s*0B\b/i.test(trimmed) || !trimmed;
          return {
            summary:
              zero && !all
                ? t("ops.dockerPruneZeroHint")
                : t("ops.dockerPruneDone", { detail: last || "0B" }),
            output: res.output || "Total reclaimed space: 0B",
          };
        },
      },
      async () => {
        const res = await api.pruneDockerImages(nodeId, all);
        await loadTab("images", true);
        return res;
      },
    );
  };

  const handleRemoveImage = async (img: DockerImage) => {
    const label = img.repository === "<none>" ? img.id.slice(0, 12) : `${img.repository}:${img.tag}`;
    await runTask(
      {
        key: `docker-rmi-${nodeId}-${img.id}`,
        title: t("ops.dockerImgDeleted", { id: label }),
        category: "docker",
        target: `${label} (${img.id.slice(0, 12)})`,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: t("ops.dockerImgDeleted", { id: label }),
          output: res.output,
        }),
      },
      async () => {
        const res = await api.removeDockerImage(nodeId, img.id);
        await loadTab("images", true);
        return res;
      },
    );
  };

  const handleCreateStack = async (runUp: boolean) => {
    if (!newStackName.trim() || !newStackYaml.trim()) return;
    try {
      const res = await api.createComposeStack(nodeId, {
        project_name: newStackName.trim(),
        base_dir: newStackBase.trim() || "/opt/stacks",
        content: newStackYaml,
        run_up: runUp,
      });
      setNewStackOpen(false);
      setProjectDir(res.project_dir);
      setComposeOriginal(newStackYaml);
      setComposeDraft(newStackYaml);
      setNewStackName("");
      if (res.task_id) {
        trackServerTask(res.task_id, {
          key: `compose-create-${nodeId}`,
          title: `Compose up · ${res.project_dir}`,
          category: "services",
          target: res.compose_file,
          nodeId,
          nodeName,
          openDrawer: true,
          onDone: () => {
            void loadTab("compose", true);
          },
        });
      } else {
        pushToast({
          kind: "success",
          title: t("docker.createStack"),
          summary: res.compose_file,
          nodeName,
        });
        void loadTab("compose", true);
      }
    } catch (err) {
      pushToast({
        kind: "error",
        title: t("docker.createStack"),
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    }
  };

  const handleComposeApply = async (dryRunOnly: boolean, runUp: boolean) => {
    setComposeBusy(true);
    setComposeLog("");
    const title = dryRunOnly ? `${t("services.validate")} · ${projectDir}` : t("services.composeApplied");
    await runTask(
      {
        key: dryRunOnly ? `svc-compose-val-${nodeId}` : `svc-compose-up-${nodeId}`,
        title,
        category: "services",
        target: projectDir,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: `[${dryRunOnly ? t("services.dryRunOk") : t("services.applied")}] ${res.git_commit ? `git=${res.git_commit}` : ""}`,
          output: res.output,
        }),
      },
      async () => {
        try {
          const res = await api.applyCompose(nodeId, {
            project_dir: projectDir,
            content: composeDraft,
            expected_sha256: composeSha,
            dry_run_only: dryRunOnly,
            run_up: runUp,
          });
          if (res.applied) {
            setComposeOriginal(composeDraft);
            setComposeSha(res.new_sha256);
            const hist = await api.gitHistory(nodeId, projectDir).catch(() => ({ commits: [] }));
            setCommits(hist.commits);
          }
          setComposeLog(
            `[${dryRunOnly ? t("services.dryRunOk") : t("services.applied")}] ${res.git_commit ? `git=${res.git_commit} ` : ""}${res.output}`,
          );
          return res;
        } catch (err) {
          setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
          throw err;
        } finally {
          setComposeBusy(false);
        }
      },
    );
  };

  const handleComposeAction = async (action: string) => {
    setComposeBusy(true);
    setComposeLog("");
    const title = t("services.composeActionOk", { action });
    await runTask(
      {
        key: `svc-compose-act-${nodeId}-${action}`,
        title,
        category: "services",
        target: projectDir,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: `${title} (exit=${res.exit_code})`,
          output: `${res.stdout}${res.stderr}`,
        }),
      },
      async () => {
        try {
          const res = await api.runComposeAction(nodeId, projectDir, action);
          setComposeLog(`exit=${res.exit_code}\n${res.stdout}${res.stderr}`);
          return res;
        } catch (err) {
          setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
          throw err;
        } finally {
          setComposeBusy(false);
        }
      },
    );
  };

  const handleRollback = async (hash: string) => {
    setComposeBusy(true);
    await runTask(
      {
        key: `svc-rollback-${nodeId}-${hash}`,
        title: `${t("services.rollback")} · ${hash.slice(0, 8)}`,
        category: "services",
        target: projectDir,
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: `git=${res.git_commit}`, output: res.output }),
      },
      async () => {
        try {
          const res = await api.gitRollback(nodeId, projectDir, hash, false);
          setComposeLog(t("services.rollbackDone", { commit: res.git_commit, output: res.output }));
          await loadComposeFile(projectDir);
          return res;
        } catch (err) {
          setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
          throw err;
        } finally {
          setComposeBusy(false);
        }
      },
    );
  };

  const handleCreateNetwork = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!netName.trim()) return;
    await runTask(
      {
        key: `docker-net-create-${nodeId}`,
        title: `${t("docker.createNetwork")} · ${netName.trim()}`,
        category: "docker",
        target: netName.trim(),
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: netName.trim(), output: res.output }),
      },
      async () => {
        const res = await api.createDockerNetwork(nodeId, {
          name: netName.trim(),
          driver: netDriver,
          subnet: netSubnet.trim() || undefined,
        });
        setNetName("");
        setNetSubnet("");
        setNetCreateOpen(false);
        await loadTab("networks", true);
        return res;
      },
    );
  };

  const handleRemoveNetwork = async (net: DockerNetwork) => {
    await runTask(
      {
        key: `docker-net-rm-${nodeId}-${net.id}`,
        title: `${t("common.remove")} · ${net.name}`,
        category: "docker",
        target: net.name,
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: net.name, output: res.output }),
      },
      async () => {
        const res = await api.removeDockerNetwork(nodeId, net.id);
        await loadTab("networks", true);
        return res;
      },
    );
  };

  const handlePruneNetworks = async () => {
    await runTask(
      {
        key: `docker-net-prune-${nodeId}`,
        title: t("docker.netPrune"),
        category: "docker",
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: res.output.trim() || "OK", output: res.output }),
      },
      async () => {
        const res = await api.pruneDockerNetworks(nodeId);
        await loadTab("networks", true);
        return res;
      },
    );
  };

  const handleCreateVolume = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!volName.trim()) return;
    await runTask(
      {
        key: `docker-vol-create-${nodeId}`,
        title: `${t("docker.createVolume")} · ${volName.trim()}`,
        category: "docker",
        target: volName.trim(),
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: volName.trim(), output: res.output }),
      },
      async () => {
        const res = await api.createDockerVolume(nodeId, {
          name: volName.trim(),
          driver: volDriver.trim() || "local",
        });
        setVolName("");
        setVolCreateOpen(false);
        await loadTab("volumes", true);
        return res;
      },
    );
  };

  const handleRemoveVolume = async (vol: DockerVolume) => {
    await runTask(
      {
        key: `docker-vol-rm-${nodeId}-${vol.name}`,
        title: `${t("common.remove")} · ${vol.name}`,
        category: "docker",
        target: vol.name,
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: vol.name, output: res.output }),
      },
      async () => {
        const res = await api.removeDockerVolume(nodeId, vol.name);
        await loadTab("volumes", true);
        return res;
      },
    );
  };

  const handlePruneVolumes = async () => {
    await runTask(
      {
        key: `docker-vol-prune-${nodeId}`,
        title: t("docker.volPrune"),
        category: "docker",
        nodeId,
        nodeName,
        successResult: (res) => ({ summary: res.output.trim() || "OK", output: res.output }),
      },
      async () => {
        const res = await api.pruneDockerVolumes(nodeId);
        await loadTab("volumes", true);
        return res;
      },
    );
  };

  const handleSaveDaemon = async (reload: boolean) => {
    const raw = daemonMode === "form" ? buildRawFromDaemonForm() : daemonRaw;
    if (daemonMode === "form") setDaemonRaw(raw);
    await runTask(
      {
        key: `docker-daemon-${nodeId}`,
        title: reload ? t("docker.daemonSaveReload") : t("docker.daemonSaveOnly"),
        category: "docker",
        target: "/etc/docker/daemon.json",
        nodeId,
        nodeName,
        successResult: (cfg) => ({
          summary: `${t("docker.daemonSaved")} (SHA-256: ${cfg.sha256.slice(0, 12)}…)`,
          output: cfg.raw_json,
        }),
      },
      async () => {
        const cfg = await api.updateDockerDaemonConfig(nodeId, {
          raw_json: raw,
          expected_sha256: daemonCfg?.sha256 || undefined,
          reload,
        });
        syncFormFromDaemon(cfg);
        return cfg;
      },
    );
  };

  const filteredContainers = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = containers.filter((c) => {
      if (stateFilter === "running" && c.state !== "running") return false;
      if (stateFilter === "stopped" && c.state === "running") return false;
      if (!q) return true;
      return (
        c.name.toLowerCase().includes(q) ||
        c.image.toLowerCase().includes(q) ||
        c.ports.toLowerCase().includes(q) ||
        c.id.toLowerCase().includes(q)
      );
    });
    const factor = cSortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      let cmp = 0;
      if (cSortKey === "image") cmp = a.image.localeCompare(b.image);
      else if (cSortKey === "state") cmp = a.state.localeCompare(b.state);
      else if (cSortKey === "mem") cmp = a.mem_usage.localeCompare(b.mem_usage);
      else cmp = a.name.localeCompare(b.name);
      return cmp * factor;
    });
    return list;
  }, [containers, query, stateFilter, cSortKey, cSortDir]);

  const imageStats = useMemo(() => {
    let inUse = 0;
    let dangling = 0;
    let unused = 0;
    for (const img of images) {
      if (img.in_use) inUse += 1;
      else if (img.dangling) dangling += 1;
      else unused += 1;
    }
    return { total: images.length, inUse, dangling, unused, prunableAll: unused + dangling };
  }, [images]);

  const filteredImages = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = q
      ? images.filter(
          (i) =>
            i.repository.toLowerCase().includes(q) ||
            i.tag.toLowerCase().includes(q) ||
            i.id.toLowerCase().includes(q),
        )
      : [...images];
    const factor = iSortDir === "asc" ? 1 : -1;
    const rank = (img: DockerImage) => (img.in_use ? 0 : img.dangling ? 2 : 1);
    list.sort((a, b) => {
      let cmp = 0;
      if (iSortKey === "tag") cmp = a.tag.localeCompare(b.tag);
      else if (iSortKey === "status") cmp = rank(a) - rank(b);
      else if (iSortKey === "size") cmp = (a.size_bytes ?? 0) - (b.size_bytes ?? 0);
      else cmp = a.repository.localeCompare(b.repository) || a.tag.localeCompare(b.tag);
      return cmp * factor;
    });
    return list;
  }, [images, query, iSortKey, iSortDir]);

  const filteredLogText = useMemo(() => {
    const q = logFilter.trim().toLowerCase();
    if (!q) return liveLogs;
    return liveLogs
      .split("\n")
      .filter((line) => line.toLowerCase().includes(q))
      .join("\n");
  }, [liveLogs, logFilter]);

  const formatEnvLine = (line: string) => {
    if (!maskSecrets) return line;
    const idx = line.indexOf("=");
    if (idx === -1) return line;
    const key = line.slice(0, idx);
    if (/(pass|secret|token|key|pwd|auth)/i.test(key)) {
      return `${key}=••••••••`;
    }
    return line;
  };

  if (transportMode !== "ssh") {
    return (
      <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-400">
        {t("ops.sshRequired")}
      </div>
    );
  }

  const refreshBtn = (
    <button
      type="button"
      onClick={() => void loadTab(subTab)}
      disabled={loading}
      className="flex shrink-0 items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
    >
      <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
      {t("common.refresh")}
    </button>
  );

  return (
    <div className="space-y-4">
      {error && (
        <div className="rounded-md border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
          {error}
        </div>
      )}

      {!dockerAvailable && (subTab === "containers" || subTab === "images") && (
        <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-400">
          {t("ops.dockerUnavailable")}
        </div>
      )}

      {/* CONTAINERS */}
      {subTab === "containers" && dockerAvailable && (
        <div className="space-y-3">
          <div className="flex min-h-[36px] flex-wrap items-center gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("ops.dockerSearch")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>
            <div className="flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-950 p-1 text-xs">
              {(
                [
                  ["all", t("docker.stateAll")],
                  ["running", t("docker.stateRunning")],
                  ["stopped", t("docker.stateStopped")],
                ] as const
              ).map(([k, lbl]) => (
                <button
                  key={k}
                  type="button"
                  onClick={() => setStateFilter(k)}
                  className={`rounded px-2 py-0.5 transition ${
                    stateFilter === k ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {lbl}
                </button>
              ))}
            </div>
            {canOperate && (
              <button
                type="button"
                onClick={() => setCreateOpen(true)}
                className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
              >
                <Plus className="h-3.5 w-3.5" />
                {t("docker.createContainer")}
              </button>
            )}
            {refreshBtn}
          </div>

          {canOperate && selectedIds.size > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/30 bg-emerald-950/25 px-3 py-2 text-xs">
              <span className="font-medium text-emerald-300">
                {t("docker.batchSelected", { count: selectedIds.size })}
              </span>
              <div className="flex items-center gap-1.5">
                {(["start", "stop", "restart"] as const).map((act) => {
                  const busyKey = `docker-batch-${nodeId}-${act}`;
                  const label =
                    act === "start"
                      ? t("docker.batchStart")
                      : act === "stop"
                        ? t("docker.batchStop")
                        : t("docker.batchRestart");
                  return (
                    <button
                      key={act}
                      type="button"
                      disabled={isBusy(busyKey)}
                      onClick={() => void handleBatchAction(act)}
                      className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-60"
                    >
                      {isBusy(busyKey) && <Loader2 className="h-3 w-3 animate-spin" />}
                      {label}
                    </button>
                  );
                })}
                <button
                  type="button"
                  onClick={() => setSelectedIds(new Set())}
                  className="rounded px-2 py-1 text-[11px] text-zinc-400 hover:text-zinc-200"
                >
                  {t("ops.cancel")}
                </button>
              </div>
            </div>
          )}

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  {canOperate && (
                    <th className="w-8 px-3 py-2">
                      <input
                        type="checkbox"
                        checked={
                          filteredContainers.length > 0 &&
                          filteredContainers.every((c) => selectedIds.has(c.id))
                        }
                        onChange={(e) => {
                          if (e.target.checked) {
                            setSelectedIds(new Set(filteredContainers.map((c) => c.id)));
                          } else {
                            setSelectedIds(new Set());
                          }
                        }}
                        className="accent-emerald-500"
                      />
                    </th>
                  )}
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerColName")}
                      active={cSortKey === "name"}
                      dir={cSortDir}
                      onClick={() => {
                        if (cSortKey === "name") setCSortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setCSortKey("name");
                          setCSortDir("asc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerColImage")}
                      active={cSortKey === "image"}
                      dir={cSortDir}
                      onClick={() => {
                        if (cSortKey === "image") setCSortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setCSortKey("image");
                          setCSortDir("asc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerColState")}
                      active={cSortKey === "state"}
                      dir={cSortDir}
                      onClick={() => {
                        if (cSortKey === "state") setCSortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setCSortKey("state");
                          setCSortDir("desc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">CPU</th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerColMem")}
                      active={cSortKey === "mem"}
                      dir={cSortDir}
                      onClick={() => {
                        if (cSortKey === "mem") setCSortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setCSortKey("mem");
                          setCSortDir("desc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">{t("ops.dockerColPorts")}</th>
                  <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {filteredContainers.map((c) => {
                  const running = c.state === "running";
                  const paused = c.state === "paused";
                  const badgeStyle = running
                    ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                    : paused
                      ? "bg-amber-500/15 text-amber-300 border-amber-500/30"
                      : "bg-zinc-800 text-zinc-400 border-zinc-700";
                  return (
                    <tr key={c.id} className="hover:bg-zinc-900/60">
                      {canOperate && (
                        <td className="px-3 py-2">
                          <input
                            type="checkbox"
                            checked={selectedIds.has(c.id)}
                            onChange={(e) => {
                              setSelectedIds((prev) => {
                                const next = new Set(prev);
                                if (e.target.checked) next.add(c.id);
                                else next.delete(c.id);
                                return next;
                              });
                            }}
                            className="accent-emerald-500"
                          />
                        </td>
                      )}
                      <td className="px-3 py-2">
                        <button
                          type="button"
                          onClick={() => void openContainerDetail(c, "overview")}
                          className="font-medium text-zinc-100 hover:text-emerald-300 text-left"
                        >
                          {c.name}
                        </button>
                      </td>
                      <td className="max-w-[190px] truncate px-3 py-2 text-zinc-400" title={c.image}>
                        {c.image}
                      </td>
                      <td className="px-3 py-2">
                        <span className={`rounded border px-1.5 py-0.2 font-sans text-[10px] ${badgeStyle}`}>
                          {c.state}
                        </span>
                        <div className="mt-0.5 font-sans text-[10px] text-zinc-500">{c.status}</div>
                      </td>
                      <td className="whitespace-nowrap px-3 py-2 text-emerald-300">{c.cpu_percent}</td>
                      <td className="whitespace-nowrap px-3 py-2 text-sky-300">{c.mem_usage}</td>
                      <td className="max-w-[160px] truncate px-3 py-2 text-zinc-400" title={c.ports}>
                        {c.ports || "—"}
                      </td>
                      <td className="whitespace-nowrap px-3 py-2 text-right font-sans">
                        <div className="inline-flex items-center gap-1">
                          {canOperate && (
                            <>
                              {!running && !paused && (
                                <button
                                  type="button"
                                  disabled={isBusy(`docker-${nodeId}-${c.id}-start`)}
                                  onClick={() => void handleContainerAction(c, "start")}
                                  className="rounded border border-emerald-500/30 bg-emerald-500/10 p-1 text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-60"
                                  title={t("ops.sysStart")}
                                >
                                  {isBusy(`docker-${nodeId}-${c.id}-start`) ? (
                                    <Loader2 className="h-3 w-3 animate-spin" />
                                  ) : (
                                    <Play className="h-3 w-3" />
                                  )}
                                </button>
                              )}
                              {paused && (
                                <button
                                  type="button"
                                  disabled={isBusy(`docker-${nodeId}-${c.id}-unpause`)}
                                  onClick={() => void handleContainerAction(c, "unpause")}
                                  className="rounded border border-emerald-500/30 bg-emerald-500/10 p-1 text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-60"
                                  title={t("docker.unpause")}
                                >
                                  <Play className="h-3 w-3" />
                                </button>
                              )}
                              {running && (
                                <button
                                  type="button"
                                  disabled={isBusy(`docker-${nodeId}-${c.id}-pause`)}
                                  onClick={() => void handleContainerAction(c, "pause")}
                                  className="rounded border border-amber-500/30 bg-amber-500/10 p-1 text-amber-300 hover:bg-amber-500/20 disabled:opacity-60"
                                  title={t("docker.pause")}
                                >
                                  <Pause className="h-3 w-3" />
                                </button>
                              )}
                              <button
                                type="button"
                                disabled={isBusy(`docker-${nodeId}-${c.id}-restart`)}
                                onClick={() => void handleContainerAction(c, "restart")}
                                className="rounded border border-zinc-700 bg-zinc-900 p-1 text-zinc-200 hover:bg-zinc-800 disabled:opacity-60"
                                title={t("ops.sysRestart")}
                              >
                                {isBusy(`docker-${nodeId}-${c.id}-restart`) ? (
                                  <Loader2 className="h-3 w-3 animate-spin" />
                                ) : (
                                  <RotateCw className="h-3 w-3" />
                                )}
                              </button>
                              {running && (
                                <button
                                  type="button"
                                  disabled={isBusy(`docker-${nodeId}-${c.id}-stop`)}
                                  onClick={() => void handleContainerAction(c, "stop")}
                                  className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                                  title={t("ops.sysStop")}
                                >
                                  {isBusy(`docker-${nodeId}-${c.id}-stop`) ? (
                                    <Loader2 className="h-3 w-3 animate-spin" />
                                  ) : (
                                    <Square className="h-3 w-3" />
                                  )}
                                </button>
                              )}
                            </>
                          )}
                          <button
                            type="button"
                            onClick={() => void openContainerDetail(c, "logs")}
                            className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-0.5 text-[11px] text-zinc-300 hover:border-zinc-600 hover:text-white"
                          >
                            <FileText className="h-3 w-3" />
                            {t("ops.dockerLogs")}
                          </button>
                          <button
                            type="button"
                            onClick={() => void openContainerDetail(c, "overview")}
                            className="rounded border border-zinc-700 bg-zinc-950 px-2 py-0.5 text-[11px] text-zinc-300 hover:border-zinc-600 hover:text-white"
                          >
                            {t("docker.details")}
                          </button>
                          {running && onRunInTerminal && (
                            <button
                              type="button"
                              onClick={() =>
                                onRunInTerminal(`docker exec -it ${c.name} sh || docker exec -it ${c.name} bash`)
                              }
                              className="flex items-center gap-1 rounded border border-cyan-500/30 bg-cyan-500/10 px-2 py-0.5 text-[11px] text-cyan-300 hover:bg-cyan-500/20"
                            >
                              <TerminalIcon className="h-3 w-3" />
                              {t("ops.dockerExec")}
                            </button>
                          )}
                          {canOperate &&
                            (confirmRemoveCid === c.id ? (
                              <span className="inline-flex items-center gap-1">
                                <button
                                  type="button"
                                  onClick={() =>
                                    void handleContainerAction(c, running ? "force_remove" : "remove")
                                  }
                                  className="rounded bg-red-600 px-1.5 py-0.5 text-[10px] font-medium text-white hover:bg-red-500"
                                >
                                  {running ? t("docker.forceRemoveContainer") : t("docker.confirmRemove")}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmRemoveCid(null)}
                                  className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300"
                                >
                                  ×
                                </button>
                              </span>
                            ) : (
                              <button
                                type="button"
                                onClick={() => setConfirmRemoveCid(c.id)}
                                className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20"
                                title={t("docker.removeContainer")}
                              >
                                <Trash2 className="h-3 w-3" />
                              </button>
                            ))}
                        </div>
                      </td>
                    </tr>
                  );
                })}
                {filteredContainers.length === 0 && (
                  <tr>
                    <td colSpan={canOperate ? 8 : 7} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedTabs.containers ? t("ops.loading") : t("ops.dockerEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* IMAGES */}
      {subTab === "images" && dockerAvailable && (
        <div className="space-y-3">
          <div className="flex min-h-[36px] flex-wrap items-center gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("ops.dockerImgSearch")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>

            {canOperate && (
              <form onSubmit={(e) => void handlePullImage(e)} className="flex items-center gap-1.5">
                <input
                  value={pullImageInput}
                  onChange={(e) => setPullImageInput(e.target.value)}
                  placeholder={t("docker.pullPlaceholder")}
                  className="w-56 rounded-md border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
                />
                <button
                  type="submit"
                  disabled={!pullImageInput.trim() || isBusy(`docker-pull-${nodeId}-${pullImageInput.trim()}`)}
                  className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {t("docker.pullImage")}
                </button>
              </form>
            )}

            {canOperate && (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={
                    isBusy(`docker-prune-dangling-${nodeId}`) || isBusy(`docker-prune-all-${nodeId}`)
                  }
                  onClick={() => void handlePruneImages(false)}
                  className="flex items-center gap-1.5 rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-1.5 text-xs text-amber-300 hover:bg-amber-500/20 disabled:opacity-60"
                >
                  {isBusy(`docker-prune-dangling-${nodeId}`) ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Trash2 className="h-3.5 w-3.5" />
                  )}
                  {t("ops.dockerPruneDangling")}
                </button>
                <button
                  type="button"
                  disabled={
                    imageStats.prunableAll === 0 ||
                    isBusy(`docker-prune-dangling-${nodeId}`) ||
                    isBusy(`docker-prune-all-${nodeId}`)
                  }
                  onClick={() => setConfirmPruneAll(true)}
                  className="flex items-center gap-1.5 rounded-md border border-red-500/30 bg-red-500/10 px-3 py-1.5 text-xs text-red-300 hover:bg-red-500/20 disabled:opacity-50"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {t("ops.dockerPruneAll")} ({imageStats.prunableAll})
                </button>
              </div>
            )}
            {refreshBtn}
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-zinc-800/80 bg-zinc-900/40 px-3 py-1.5 text-[11px] text-zinc-400">
            <span>
              {t("ops.dockerImgSummary", {
                total: imageStats.total,
                inUse: imageStats.inUse,
                unused: imageStats.unused,
                dangling: imageStats.dangling,
              })}
            </span>
          </div>

          {confirmPruneAll && canOperate && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-red-500/35 bg-red-500/10 px-3.5 py-2.5 text-xs text-red-200">
              <div className="flex items-center gap-2">
                <AlertTriangle className="h-4 w-4 shrink-0 text-red-400" />
                <span>{t("ops.dockerPruneAllConfirm", { count: imageStats.prunableAll })}</span>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={isBusy(`docker-prune-all-${nodeId}`)}
                  onClick={() => void handlePruneImages(true)}
                  className="inline-flex items-center gap-1.5 rounded bg-red-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-red-500 disabled:opacity-60"
                >
                  {isBusy(`docker-prune-all-${nodeId}`) && <Loader2 className="h-3 w-3 animate-spin" />}
                  {t("ops.sysConfirmAction")}
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmPruneAll(false)}
                  className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-800"
                >
                  {t("ops.cancel")}
                </button>
              </div>
            </div>
          )}

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerImgRepo")}
                      active={iSortKey === "repository"}
                      dir={iSortDir}
                      onClick={() => {
                        if (iSortKey === "repository") setISortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setISortKey("repository");
                          setISortDir("asc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerImgTag")}
                      active={iSortKey === "tag"}
                      dir={iSortDir}
                      onClick={() => {
                        if (iSortKey === "tag") setISortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setISortKey("tag");
                          setISortDir("asc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerImgStatus")}
                      active={iSortKey === "status"}
                      dir={iSortDir}
                      onClick={() => {
                        if (iSortKey === "status") setISortDir((d) => (d === "asc" ? "desc" : "asc"));
                        else {
                          setISortKey("status");
                          setISortDir("asc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">ID</th>
                  <th className="px-3 py-2">
                    <SortHeader
                      label={t("ops.dockerImgSize")}
                      active={iSortKey === "size"}
                      dir={iSortDir}
                      onClick={() => {
                        if (iSortKey === "size") setISortDir((d) => (d === "desc" ? "asc" : "desc"));
                        else {
                          setISortKey("size");
                          setISortDir("desc");
                        }
                      }}
                    />
                  </th>
                  <th className="px-3 py-2">{t("ops.dockerImgCreated")}</th>
                  {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {filteredImages.map((img) => {
                  const rmiBusy = isBusy(`docker-rmi-${nodeId}-${img.id}`);
                  return (
                    <tr key={`${img.id}-${img.repository}-${img.tag}`} className="hover:bg-zinc-900/60">
                      <td className="px-3 py-2 text-zinc-100">{img.repository}</td>
                      <td className="px-3 py-2 text-cyan-300">{img.tag}</td>
                      <td className="px-3 py-2 font-sans">
                        {img.in_use ? (
                          <span
                            title={t("ops.dockerImgInUseHint")}
                            className="rounded border border-emerald-500/30 bg-emerald-500/15 px-1.5 py-0.5 text-[10px] text-emerald-300"
                          >
                            {t("ops.dockerImgInUse")}
                          </span>
                        ) : img.dangling ? (
                          <span className="rounded border border-amber-500/30 bg-amber-500/15 px-1.5 py-0.5 text-[10px] text-amber-300">
                            {t("ops.dockerImgDangling")}
                          </span>
                        ) : (
                          <span className="rounded border border-zinc-700 bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-300">
                            {t("ops.dockerImgUnused")}
                          </span>
                        )}
                      </td>
                      <td className="px-3 py-2 text-zinc-500">{img.id.slice(0, 12)}</td>
                      <td className="px-3 py-2 text-zinc-300">{img.size}</td>
                      <td className="px-3 py-2 text-zinc-400">{img.created_since}</td>
                      {canOperate && (
                        <td className="px-3 py-2 text-right font-sans">
                          <button
                            type="button"
                            disabled={rmiBusy}
                            onClick={() => void handleRemoveImage(img)}
                            className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                            title={img.in_use ? t("ops.dockerImgInUseHint") : t("ops.dockerImgDelete")}
                          >
                            {rmiBusy ? <Loader2 className="h-3 w-3 animate-spin" /> : <Trash2 className="h-3 w-3" />}
                          </button>
                        </td>
                      )}
                    </tr>
                  );
                })}
                {filteredImages.length === 0 && (
                  <tr>
                    <td colSpan={canOperate ? 7 : 6} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedTabs.images ? t("ops.loading") : t("ops.dockerImgEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* COMPOSE STACKS */}
      {subTab === "compose" && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <div className="space-y-3 lg:col-span-8">
            <div className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
              <input
                value={projectDir}
                onChange={(e) => setProjectDir(e.target.value)}
                placeholder="/opt/stacks/my-app"
                className="flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
              />
              <button
                type="button"
                onClick={() => void loadComposeFile(projectDir)}
                disabled={composeBusy}
                className="rounded border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-700"
              >
                {t("services.loadCompose")}
              </button>
              {canOperate && (
                <>
                  <button
                    type="button"
                    onClick={() => setNewStackOpen(true)}
                    className="flex items-center gap-1 rounded border border-emerald-500/40 bg-emerald-500/10 px-3 py-1.5 text-xs text-emerald-300 hover:bg-emerald-500/20"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    {t("docker.createStack")}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleComposeApply(true, false)}
                    disabled={composeBusy || !composeDraft}
                    className="flex items-center gap-1 rounded border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 text-xs text-sky-300 hover:bg-sky-500/20 disabled:opacity-50"
                  >
                    {isBusy(`svc-compose-val-${nodeId}`) ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ShieldCheck className="h-3.5 w-3.5" />
                    )}
                    {t("services.validate")}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleComposeApply(false, true)}
                    disabled={composeBusy || !composeDraft}
                    className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    {isBusy(`svc-compose-up-${nodeId}`) ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Check className="h-3.5 w-3.5" />
                    )}
                    {t("services.commitUp")}
                  </button>
                </>
              )}
              {refreshBtn}
            </div>

            {projects.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-[11px] text-zinc-400">{t("services.discoveredStacks")}</div>
                <div className="flex flex-wrap gap-2">
                  {projects.map((p) => (
                    <button
                      key={`${p.name}-${p.project_dir}`}
                      type="button"
                      onClick={() => {
                        setProjectDir(p.project_dir);
                        void loadComposeFile(p.project_dir, p.compose_file);
                      }}
                      className={`rounded-md border px-2.5 py-1.5 text-left transition ${
                        projectDir === p.project_dir
                          ? "border-emerald-500/50 bg-emerald-500/10 text-emerald-200"
                          : "border-zinc-800 bg-zinc-900 text-zinc-300 hover:border-zinc-700"
                      }`}
                    >
                      <div className="font-mono text-xs font-medium">{p.name}</div>
                      <div className="max-w-[220px] truncate font-mono text-[10px] text-zinc-500">
                        {p.compose_file}
                      </div>
                    </button>
                  ))}
                </div>
              </div>
            )}

            <textarea
              value={composeDraft}
              onChange={(e) => setComposeDraft(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && composeDraft && !composeBusy) {
                  e.preventDefault();
                  void handleComposeApply(false, false);
                }
              }}
              rows={14}
              spellCheck={false}
              placeholder="services:&#10;  app:&#10;    image: nginx:1.27-alpine&#10;    restart: unless-stopped"
              className="w-full rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />

            {composeDraft !== composeOriginal && (
              <SimpleDiff before={composeOriginal} after={composeDraft} />
            )}

            {canOperate && (
              <div className="flex flex-wrap gap-2">
                {(["ps", "logs", "restart", "pull", "down"] as const).map((act) => (
                  <button
                    key={act}
                    type="button"
                    onClick={() => void handleComposeAction(act)}
                    disabled={composeBusy}
                    className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 font-mono text-xs text-zinc-300 hover:bg-zinc-800 disabled:opacity-50"
                  >
                    {isBusy(`svc-compose-act-${nodeId}-${act}`) ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <Play className="h-3 w-3" />
                    )}
                    compose {act}
                  </button>
                ))}
              </div>
            )}

            {composeLog && (
              <pre className="selectable max-h-56 overflow-auto rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] whitespace-pre-wrap text-zinc-300">
                {composeLog}
              </pre>
            )}
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 lg:col-span-4">
            <h3 className="mb-3 flex items-center gap-1.5 text-xs font-semibold text-zinc-300">
              <GitBranch className="h-3.5 w-3.5 text-emerald-400" />
              {t("services.gitHistory")}
            </h3>
            <div className="space-y-2">
              {commits.map((c) => (
                <div key={c.hash} className="rounded border border-zinc-800 bg-zinc-950 p-2 text-xs">
                  <div className="flex items-center justify-between">
                    <span className="font-mono text-emerald-400">{c.hash.slice(0, 7)}</span>
                    {canOperate && (
                      <button
                        type="button"
                        onClick={() => void handleRollback(c.hash)}
                        className="flex items-center gap-1 text-[11px] text-zinc-400 hover:text-amber-300"
                      >
                        <RotateCcw className="h-3 w-3" />
                        {t("services.rollback")}
                      </button>
                    )}
                  </div>
                  <div className="mt-1 truncate text-zinc-300">{c.message}</div>
                </div>
              ))}
              {commits.length === 0 && (
                <p className="text-xs text-zinc-500">{t("services.gitEmpty")}</p>
              )}
            </div>
          </div>
        </div>
      )}

      {/* NETWORKS */}
      {subTab === "networks" && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("docker.netName")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>
            {canOperate && (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setNetCreateOpen((v) => !v)}
                  className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
                >
                  <Plus className="h-3.5 w-3.5" />
                  {t("docker.createNetwork")}
                </button>
                <button
                  type="button"
                  disabled={isBusy(`docker-net-prune-${nodeId}`)}
                  onClick={() => void handlePruneNetworks()}
                  className="flex items-center gap-1.5 rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-1.5 text-xs text-amber-300 hover:bg-amber-500/20 disabled:opacity-60"
                >
                  {isBusy(`docker-net-prune-${nodeId}`) ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Trash2 className="h-3.5 w-3.5" />
                  )}
                  {t("docker.netPrune")}
                </button>
              </div>
            )}
            {refreshBtn}
          </div>

          {netCreateOpen && canOperate && (
            <form
              onSubmit={(e) => void handleCreateNetwork(e)}
              className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/60 p-3 text-xs"
            >
              <input
                required
                value={netName}
                onChange={(e) => setNetName(e.target.value)}
                placeholder={t("docker.netName")}
                className="w-44 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
              />
              <select
                value={netDriver}
                onChange={(e) => setNetDriver(e.target.value)}
                className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 text-zinc-200"
              >
                <option value="bridge">bridge</option>
                <option value="overlay">overlay</option>
                <option value="macvlan">macvlan</option>
                <option value="ipvlan">ipvlan</option>
              </select>
              <input
                value={netSubnet}
                onChange={(e) => setNetSubnet(e.target.value)}
                placeholder={t("docker.netSubnetPlaceholder")}
                className="w-48 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
              />
              <button
                type="submit"
                disabled={isBusy(`docker-net-create-${nodeId}`)}
                className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 font-medium text-white hover:bg-emerald-500 disabled:opacity-60"
              >
                {isBusy(`docker-net-create-${nodeId}`) && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                OK
              </button>
            </form>
          )}

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  <th className="px-3 py-2">{t("docker.netName")}</th>
                  <th className="px-3 py-2">ID</th>
                  <th className="px-3 py-2">{t("docker.netDriver")}</th>
                  <th className="px-3 py-2">{t("docker.netColSubnet")}</th>
                  <th className="px-3 py-2">{t("docker.netColContainers")}</th>
                  {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {networks
                  .filter((n) => !query.trim() || n.name.toLowerCase().includes(query.trim().toLowerCase()))
                  .map((net) => {
                    const builtin = net.name === "bridge" || net.name === "host" || net.name === "none";
                    return (
                      <tr key={net.id || net.name} className="hover:bg-zinc-900/60">
                        <td className="px-3 py-2 text-zinc-100">{net.name}</td>
                        <td className="px-3 py-2 text-zinc-500">{net.id}</td>
                        <td className="px-3 py-2 text-cyan-300">{net.driver}</td>
                        <td className="px-3 py-2 text-zinc-300">
                          {net.subnet || "—"} {net.gateway ? `(${net.gateway})` : ""}
                        </td>
                        <td className="px-3 py-2 text-zinc-400">{net.containers}</td>
                        {canOperate && (
                          <td className="px-3 py-2 text-right font-sans">
                            {!builtin && (
                              <button
                                type="button"
                                disabled={isBusy(`docker-net-rm-${nodeId}-${net.id}`)}
                                onClick={() => void handleRemoveNetwork(net)}
                                className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                                title={t("common.remove")}
                              >
                                <Trash2 className="h-3 w-3" />
                              </button>
                            )}
                          </td>
                        )}
                      </tr>
                    );
                  })}
                {networks.length === 0 && (
                  <tr>
                    <td colSpan={canOperate ? 6 : 5} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedTabs.networks ? t("ops.loading") : t("docker.netEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* VOLUMES */}
      {subTab === "volumes" && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("docker.volName")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>
            {canOperate && (
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setVolCreateOpen((v) => !v)}
                  className="flex items-center gap-1.5 rounded-md bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
                >
                  <Plus className="h-3.5 w-3.5" />
                  {t("docker.createVolume")}
                </button>
                <button
                  type="button"
                  disabled={isBusy(`docker-vol-prune-${nodeId}`)}
                  onClick={() => void handlePruneVolumes()}
                  className="flex items-center gap-1.5 rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-1.5 text-xs text-amber-300 hover:bg-amber-500/20 disabled:opacity-60"
                >
                  {isBusy(`docker-vol-prune-${nodeId}`) ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Trash2 className="h-3.5 w-3.5" />
                  )}
                  {t("docker.volPrune")}
                </button>
              </div>
            )}
            {refreshBtn}
          </div>

          {volCreateOpen && canOperate && (
            <form
              onSubmit={(e) => void handleCreateVolume(e)}
              className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/60 p-3 text-xs"
            >
              <input
                required
                value={volName}
                onChange={(e) => setVolName(e.target.value)}
                placeholder={t("docker.volName")}
                className="w-56 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
              />
              <input
                value={volDriver}
                onChange={(e) => setVolDriver(e.target.value)}
                placeholder={t("docker.volDriver")}
                className="w-32 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
              />
              <button
                type="submit"
                disabled={isBusy(`docker-vol-create-${nodeId}`)}
                className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 font-medium text-white hover:bg-emerald-500 disabled:opacity-60"
              >
                {isBusy(`docker-vol-create-${nodeId}`) && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                OK
              </button>
            </form>
          )}

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  <th className="px-3 py-2">{t("docker.volName")}</th>
                  <th className="px-3 py-2">{t("docker.volDriver")}</th>
                  <th className="px-3 py-2">{t("docker.volColMount")}</th>
                  <th className="px-3 py-2">{t("ops.dockerImgCreated")}</th>
                  {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {volumes
                  .filter((v) => !query.trim() || v.name.toLowerCase().includes(query.trim().toLowerCase()))
                  .map((vol) => (
                    <tr key={vol.name} className="hover:bg-zinc-900/60">
                      <td className="max-w-[200px] truncate px-3 py-2 text-zinc-100" title={vol.name}>
                        {vol.name}
                      </td>
                      <td className="px-3 py-2 text-cyan-300">{vol.driver}</td>
                      <td className="max-w-[320px] truncate px-3 py-2">
                        {onOpenFilesPath && vol.mountpoint.startsWith("/") ? (
                          <button
                            type="button"
                            onClick={() => onOpenFilesPath(vol.mountpoint)}
                            className="inline-flex items-center gap-1 text-zinc-300 hover:text-emerald-300"
                            title={t("docker.openMountDir")}
                          >
                            <FolderOpen className="h-3 w-3 shrink-0" />
                            <span className="truncate">{vol.mountpoint}</span>
                          </button>
                        ) : (
                          <span className="text-zinc-400">{vol.mountpoint || "—"}</span>
                        )}
                      </td>
                      <td className="px-3 py-2 text-zinc-500">{vol.created_at || "—"}</td>
                      {canOperate && (
                        <td className="px-3 py-2 text-right font-sans">
                          <button
                            type="button"
                            disabled={isBusy(`docker-vol-rm-${nodeId}-${vol.name}`)}
                            onClick={() => void handleRemoveVolume(vol)}
                            className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                            title={t("common.remove")}
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>
                        </td>
                      )}
                    </tr>
                  ))}
                {volumes.length === 0 && (
                  <tr>
                    <td colSpan={canOperate ? 5 : 4} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedTabs.volumes ? t("ops.loading") : t("docker.volEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {/* DAEMON CONFIG */}
      {subTab === "daemon" && (
        <div className="space-y-4 rounded-xl border border-zinc-800 bg-zinc-900/50 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h3 className="text-sm font-semibold text-zinc-100">/etc/docker/daemon.json</h3>
              {daemonCfg && !daemonCfg.exists && (
                <p className="mt-0.5 text-xs text-amber-300">{t("docker.daemonMissingHint")}</p>
              )}
            </div>
            <div className="flex items-center gap-2">
              <div className="flex rounded-md border border-zinc-800 bg-zinc-950 p-0.5 text-xs">
                <button
                  type="button"
                  onClick={() => setDaemonMode("form")}
                  className={`rounded px-2.5 py-1 ${
                    daemonMode === "form" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400"
                  }`}
                >
                  {t("docker.daemonFormMode")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    if (daemonMode === "form") setDaemonRaw(buildRawFromDaemonForm());
                    setDaemonMode("raw");
                  }}
                  className={`rounded px-2.5 py-1 ${
                    daemonMode === "raw" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400"
                  }`}
                >
                  {t("docker.daemonRawJson")}
                </button>
              </div>
              {canOperate && (
                <>
                  <button
                    type="button"
                    disabled={isBusy(`docker-daemon-${nodeId}`)}
                    onClick={() => void handleSaveDaemon(false)}
                    className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-60"
                  >
                    <Save className="h-3.5 w-3.5" />
                    {t("docker.daemonSaveOnly")}
                  </button>
                  <button
                    type="button"
                    disabled={isBusy(`docker-daemon-${nodeId}`)}
                    onClick={() => void handleSaveDaemon(true)}
                    className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-60"
                  >
                    {isBusy(`docker-daemon-${nodeId}`) ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <RotateCw className="h-3.5 w-3.5" />
                    )}
                    {t("docker.daemonSaveReload")}
                  </button>
                </>
              )}
              {refreshBtn}
            </div>
          </div>

          {daemonMode === "form" ? (
            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              <div className="space-y-1.5 md:col-span-2">
                <label className="text-xs text-zinc-400">{t("docker.daemonMirrors")}</label>
                <textarea
                  value={daemonMirrors}
                  onChange={(e) => setDaemonMirrors(e.target.value)}
                  rows={4}
                  placeholder="https://docker.1ms.run&#10;https://mirror.ccs.tencentyun.com"
                  className="w-full rounded-md border border-zinc-700 bg-zinc-950 p-2.5 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
                />
              </div>
              <div className="space-y-1.5">
                <label className="text-xs text-zinc-400">{t("docker.daemonLogDriver")}</label>
                <select
                  value={daemonLogDriver}
                  onChange={(e) => setDaemonLogDriver(e.target.value)}
                  className="w-full rounded-md border border-zinc-700 bg-zinc-950 px-2.5 py-2 text-xs text-zinc-100"
                >
                  <option value="json-file">json-file</option>
                  <option value="local">local</option>
                  <option value="journald">journald</option>
                  <option value="none">none</option>
                </select>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1.5">
                  <label className="text-xs text-zinc-400">{t("docker.daemonMaxSize")}</label>
                  <input
                    value={daemonMaxSize}
                    onChange={(e) => setDaemonMaxSize(e.target.value)}
                    placeholder="50m"
                    className="w-full rounded-md border border-zinc-700 bg-zinc-950 px-2.5 py-2 font-mono text-xs text-zinc-100"
                  />
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs text-zinc-400">{t("docker.daemonMaxFile")}</label>
                  <input
                    value={daemonMaxFile}
                    onChange={(e) => setDaemonMaxFile(e.target.value)}
                    placeholder="3"
                    className="w-full rounded-md border border-zinc-700 bg-zinc-950 px-2.5 py-2 font-mono text-xs text-zinc-100"
                  />
                </div>
              </div>
            </div>
          ) : (
            <textarea
              value={daemonRaw}
              onChange={(e) => setDaemonRaw(e.target.value)}
              rows={14}
              spellCheck={false}
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 p-3 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
          )}
        </div>
      )}

      {/* CREATE CONTAINER DRAWER */}
      {createOpen && (
        <div className="fixed inset-0 z-50 flex justify-end bg-black/60 backdrop-blur-[1px]">
          <div className="flex-1" onClick={() => setCreateOpen(false)} />
          <aside className="flex h-full w-full max-w-[540px] flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl">
            <div className="flex items-center justify-between border-b border-zinc-800 px-5 py-3.5">
              <h3 className="text-sm font-semibold text-zinc-100">{t("docker.createContainer")}</h3>
              <button onClick={() => setCreateOpen(false)} className="text-zinc-500 hover:text-zinc-200">
                <X className="h-4 w-4" />
              </button>
            </div>
            <form onSubmit={(e) => void handleCreateContainer(e)} className="flex-1 space-y-4 overflow-y-auto p-5 text-xs">
              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formName")}</label>
                  <input
                    value={cName}
                    onChange={(e) => setCName(e.target.value)}
                    placeholder={t("docker.formNamePlaceholder")}
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                  />
                </div>
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formImage")} *</label>
                  <input
                    required
                    value={cImage}
                    onChange={(e) => setCImage(e.target.value)}
                    placeholder={t("docker.formImagePlaceholder")}
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                  />
                </div>
              </div>

              <label className="flex cursor-pointer items-center gap-2 text-zinc-300">
                <input
                  type="checkbox"
                  checked={cPullFirst}
                  onChange={(e) => setCPullFirst(e.target.checked)}
                  className="accent-emerald-500"
                />
                {t("docker.formPullFirst")}
              </label>

              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formRestartPolicy")}</label>
                  <select
                    value={cRestart}
                    onChange={(e) => setCRestart(e.target.value)}
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-zinc-100"
                  >
                    <option value="unless-stopped">unless-stopped</option>
                    <option value="always">always</option>
                    <option value="on-failure">on-failure</option>
                    <option value="no">no</option>
                  </select>
                </div>
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formNetwork")}</label>
                  <select
                    value={cNetwork}
                    onChange={(e) => setCNetwork(e.target.value)}
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                  >
                    <option value="">{t("docker.formNetworkDefault")}</option>
                    {networks.map((n) => (
                      <option key={n.name} value={n.name}>
                        {n.name} ({n.driver})
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              {/* Dynamic Ports */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <label className="text-zinc-400">{t("docker.formPorts")}</label>
                  <button
                    type="button"
                    onClick={() => setCPorts((p) => [...p, ""])}
                    className="text-[11px] text-emerald-400 hover:underline"
                  >
                    + {t("docker.formAddRow")}
                  </button>
                </div>
                {cPorts.map((val, i) => (
                  <div key={i} className="flex gap-1.5">
                    <input
                      value={val}
                      onChange={(e) => setCPorts((p) => p.map((x, idx) => (idx === i ? e.target.value : x)))}
                      placeholder={t("docker.formPortsPlaceholder")}
                      className="flex-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 font-mono text-zinc-100"
                    />
                    {cPorts.length > 1 && (
                      <button
                        type="button"
                        onClick={() => setCPorts((p) => p.filter((_, idx) => idx !== i))}
                        className="rounded border border-zinc-800 px-2 text-zinc-400 hover:text-red-300"
                      >
                        ×
                      </button>
                    )}
                  </div>
                ))}
              </div>

              {/* Dynamic Volumes */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <label className="text-zinc-400">{t("docker.formVolumes")}</label>
                  <button
                    type="button"
                    onClick={() => setCVolumes((p) => [...p, ""])}
                    className="text-[11px] text-emerald-400 hover:underline"
                  >
                    + {t("docker.formAddRow")}
                  </button>
                </div>
                {cVolumes.map((val, i) => (
                  <div key={i} className="flex gap-1.5">
                    <input
                      value={val}
                      onChange={(e) => setCVolumes((p) => p.map((x, idx) => (idx === i ? e.target.value : x)))}
                      placeholder={t("docker.formVolumesPlaceholder")}
                      className="flex-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 font-mono text-zinc-100"
                    />
                    {cVolumes.length > 1 && (
                      <button
                        type="button"
                        onClick={() => setCVolumes((p) => p.filter((_, idx) => idx !== i))}
                        className="rounded border border-zinc-800 px-2 text-zinc-400 hover:text-red-300"
                      >
                        ×
                      </button>
                    )}
                  </div>
                ))}
              </div>

              {/* Dynamic Env */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <label className="text-zinc-400">{t("docker.formEnv")}</label>
                  <button
                    type="button"
                    onClick={() => setCEnv((p) => [...p, ""])}
                    className="text-[11px] text-emerald-400 hover:underline"
                  >
                    + {t("docker.formAddRow")}
                  </button>
                </div>
                {cEnv.map((val, i) => (
                  <div key={i} className="flex gap-1.5">
                    <input
                      value={val}
                      onChange={(e) => setCEnv((p) => p.map((x, idx) => (idx === i ? e.target.value : x)))}
                      placeholder={t("docker.formEnvPlaceholder")}
                      className="flex-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 font-mono text-zinc-100"
                    />
                    {cEnv.length > 1 && (
                      <button
                        type="button"
                        onClick={() => setCEnv((p) => p.filter((_, idx) => idx !== i))}
                        className="rounded border border-zinc-800 px-2 text-zinc-400 hover:text-red-300"
                      >
                        ×
                      </button>
                    )}
                  </div>
                ))}
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formMemory")}</label>
                  <input
                    type="number"
                    min={1}
                    value={cMemoryMb}
                    onChange={(e) => setCMemoryMb(e.target.value)}
                    placeholder="512"
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                  />
                </div>
                <div className="space-y-1">
                  <label className="text-zinc-400">{t("docker.formCpus")}</label>
                  <input
                    type="number"
                    step="0.25"
                    min="0.1"
                    value={cCpus}
                    onChange={(e) => setCCpus(e.target.value)}
                    placeholder="1.0"
                    className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                  />
                </div>
              </div>

              <div className="space-y-1">
                <label className="text-zinc-400">{t("docker.formCmd")}</label>
                <input
                  value={cCmd}
                  onChange={(e) => setCCmd(e.target.value)}
                  placeholder={t("docker.formCmdPlaceholder")}
                  className="w-full rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-zinc-100"
                />
              </div>

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={() => setCreateOpen(false)}
                  className="rounded border border-zinc-700 px-3 py-1.5 text-zinc-300 hover:bg-zinc-900"
                >
                  {t("ops.cancel")}
                </button>
                <button
                  type="submit"
                  className="rounded bg-emerald-600 px-4 py-1.5 font-medium text-white hover:bg-emerald-500"
                >
                  {t("docker.formSubmit")}
                </button>
              </div>
            </form>
          </aside>
        </div>
      )}

      {/* CONTAINER DETAIL & LIVE FOLLOW LOGS DRAWER */}
      {detailCid && (
        <div className="fixed inset-0 z-50 flex justify-end bg-black/60 backdrop-blur-[1px]">
          <div className="flex-1" onClick={() => setDetailCid(null)} />
          <aside className="flex h-full w-full max-w-[620px] flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl">
            <div className="flex items-center justify-between border-b border-zinc-800 px-5 py-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <Box className="h-4 w-4 text-emerald-400" />
                  <h3 className="truncate font-mono text-sm font-semibold text-zinc-100">
                    {detail?.name || detailCid.slice(0, 12)}
                  </h3>
                  {detail && (
                    <span className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-300">
                      {detail.state}
                    </span>
                  )}
                </div>
                {detail && <div className="mt-0.5 truncate font-mono text-[11px] text-zinc-500">{detail.image}</div>}
              </div>
              <button onClick={() => setDetailCid(null)} className="text-zinc-500 hover:text-zinc-200">
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="flex items-center gap-1 border-b border-zinc-800 bg-zinc-900/40 px-4 py-2 text-xs">
              {(
                [
                  ["logs", t("docker.tabLiveLogs")],
                  ["overview", t("docker.tabOverview")],
                  ["mounts", t("docker.tabMounts")],
                  ["env", t("docker.tabEnv")],
                ] as const
              ).map(([k, lbl]) => (
                <button
                  key={k}
                  type="button"
                  onClick={() => setDetailTab(k)}
                  className={`rounded px-2.5 py-1 transition ${
                    detailTab === k ? "bg-zinc-800 font-medium text-emerald-300" : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {lbl}
                </button>
              ))}
            </div>

            <div className="flex min-h-0 flex-1 flex-col overflow-hidden p-4">
              {detailTab === "logs" ? (
                <div className="flex min-h-0 flex-1 flex-col gap-2">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => setFollowLogs((v) => !v)}
                        className={`flex items-center gap-1 rounded border px-2 py-1 text-[11px] ${
                          followLogs
                            ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                            : "border-zinc-700 bg-zinc-900 text-zinc-300"
                        }`}
                      >
                        <span
                          className={`h-1.5 w-1.5 rounded-full ${
                            logStreamStatus === "live" ? "bg-emerald-400 animate-pulse" : "bg-zinc-500"
                          }`}
                        />
                        {followLogs ? t("docker.followLogs") : t("docker.pauseFollow")}
                      </button>
                      <button
                        type="button"
                        onClick={() => setLogsWrap((w) => !w)}
                        className={`flex items-center gap-1 rounded border px-2 py-1 text-[11px] ${
                          logsWrap ? "border-emerald-500/40 text-emerald-300" : "border-zinc-700 text-zinc-400"
                        }`}
                      >
                        <WrapText className="h-3 w-3" />
                        {t("ops.logWrap")}
                      </button>
                    </div>
                    <div className="flex items-center gap-1.5">
                      <input
                        value={logFilter}
                        onChange={(e) => setLogFilter(e.target.value)}
                        placeholder={t("ops.dockerLogFilter")}
                        className="w-36 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-100"
                      />
                      <button
                        type="button"
                        onClick={() => {
                          void navigator.clipboard.writeText(filteredLogText);
                          pushToast({ kind: "info", title: t("common.copied"), nodeName });
                        }}
                        className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
                      >
                        <Copy className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          const blob = new Blob([filteredLogText], { type: "text/plain;charset=utf-8" });
                          const url = URL.createObjectURL(blob);
                          const a = document.createElement("a");
                          a.href = url;
                          a.download = `${detail?.name || detailCid}.log`;
                          a.click();
                          URL.revokeObjectURL(url);
                        }}
                        title={t("docker.downloadLogs")}
                        className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
                      >
                        <Download className="h-3 w-3" />
                      </button>
                    </div>
                  </div>
                  <pre
                    ref={logBoxRef}
                    className={`selectable flex-1 overflow-auto rounded-lg border border-zinc-800 bg-zinc-900/60 p-3 font-mono text-[11px] leading-relaxed text-zinc-200 ${
                      logsWrap ? "whitespace-pre-wrap" : "whitespace-pre"
                    }`}
                  >
                    {filteredLogText || "—"}
                  </pre>
                </div>
              ) : detailLoading || !detail ? (
                <div className="py-12 text-center text-xs text-zinc-500">{t("ops.loading")}</div>
              ) : detailTab === "overview" ? (
                <div className="space-y-4 overflow-y-auto text-xs">
                  <div className="grid grid-cols-2 gap-3 rounded-lg border border-zinc-800 bg-zinc-900/40 p-3 font-mono text-[11px]">
                    <div>
                      <div className="text-zinc-500">ID</div>
                      <div className="text-zinc-200">{detail.id}</div>
                    </div>
                    <div>
                      <div className="text-zinc-500">{t("docker.formRestartPolicy")}</div>
                      <div className="text-zinc-200">
                        {detail.restart_policy} (restarts: {detail.restart_count})
                      </div>
                    </div>
                    <div>
                      <div className="text-zinc-500">WorkingDir</div>
                      <div className="text-zinc-200">{detail.working_dir || "/"}</div>
                    </div>
                    <div>
                      <div className="text-zinc-500">StartedAt</div>
                      <div className="truncate text-zinc-200">{detail.started_at || "—"}</div>
                    </div>
                    <div className="col-span-2">
                      <div className="text-zinc-500">Entrypoint / Cmd</div>
                      <div className="break-all text-cyan-300">
                        {[...detail.entrypoint, ...detail.cmd].join(" ") || "—"}
                      </div>
                    </div>
                  </div>

                  {detail.ports.length > 0 && (
                    <div className="rounded-lg border border-zinc-800 bg-zinc-900/40 p-3">
                      <div className="mb-1.5 font-medium text-zinc-300">{t("ops.dockerColPorts")}</div>
                      <div className="flex flex-wrap gap-1.5 font-mono text-[11px]">
                        {detail.ports.map((p) => (
                          <span key={p} className="rounded border border-zinc-700 bg-zinc-950 px-2 py-0.5 text-emerald-300">
                            {p}
                          </span>
                        ))}
                      </div>
                    </div>
                  )}

                  {detail.networks.length > 0 && (
                    <div className="rounded-lg border border-zinc-800 bg-zinc-900/40 p-3">
                      <div className="mb-2 font-medium text-zinc-300">{t("docker.subNetworks")}</div>
                      <div className="space-y-1.5 font-mono text-[11px]">
                        {detail.networks.map((n) => (
                          <div key={n.name} className="flex justify-between rounded bg-zinc-950 px-2.5 py-1.5">
                            <span className="text-zinc-200">{n.name}</span>
                            <span className="text-sky-300">{n.ip_address || "—"}</span>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              ) : detailTab === "mounts" ? (
                <div className="space-y-2 overflow-y-auto text-xs">
                  {detail.mounts.length === 0 ? (
                    <p className="py-8 text-center text-zinc-500">{t("docker.noMounts")}</p>
                  ) : (
                    detail.mounts.map((m, idx) => (
                      <div key={idx} className="rounded-lg border border-zinc-800 bg-zinc-900/40 p-3 font-mono text-[11px]">
                        <div className="flex items-center justify-between">
                          <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-300">{m.mount_type}</span>
                          <span className={m.rw ? "text-emerald-300" : "text-amber-300"}>
                            {m.rw ? "rw" : "ro"}
                          </span>
                        </div>
                        <div className="mt-2 break-all text-zinc-200">
                          {onOpenFilesPath && m.source.startsWith("/") ? (
                            <button
                              type="button"
                              onClick={() => {
                                setDetailCid(null);
                                onOpenFilesPath(m.source);
                              }}
                              className="inline-flex items-center gap-1 text-left hover:text-emerald-300"
                            >
                              <FolderOpen className="h-3 w-3 shrink-0" />
                              {m.source}
                            </button>
                          ) : (
                            m.source
                          )}
                        </div>
                        <div className="mt-1 text-zinc-500">→ {m.destination}</div>
                      </div>
                    ))
                  )}
                </div>
              ) : (
                <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
                  <div className="flex items-center justify-between">
                    <button
                      type="button"
                      onClick={() => setMaskSecrets((m) => !m)}
                      className="flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-300"
                    >
                      {maskSecrets ? <Eye className="h-3 w-3" /> : <EyeOff className="h-3 w-3" />}
                      {t("docker.maskSecrets")}
                    </button>
                  </div>
                  <div className="flex-1 space-y-1 overflow-y-auto rounded-lg border border-zinc-800 bg-zinc-900/40 p-3 font-mono text-[11px]">
                    {detail.env.length === 0 ? (
                      <p className="py-6 text-center font-sans text-zinc-500">{t("docker.noEnv")}</p>
                    ) : (
                      detail.env.map((e, idx) => (
                        <div key={idx} className="selectable break-all border-b border-zinc-800/50 py-1 text-zinc-300">
                          {formatEnvLine(e)}
                        </div>
                      ))
                    )}
                  </div>
                </div>
              )}
            </div>
          </aside>
        </div>
      )}

      {/* NEW COMPOSE STACK MODAL */}
      {newStackOpen && (
        <div
          onClick={() => setNewStackOpen(false)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl space-y-3 rounded-xl border border-zinc-800 bg-zinc-900 p-5 text-xs"
          >
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold text-zinc-100">{t("docker.createStack")}</h3>
              <button onClick={() => setNewStackOpen(false)} className="text-zinc-400 hover:text-zinc-200">
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1">
                <label className="text-zinc-400">{t("docker.stackName")} *</label>
                <input
                  value={newStackName}
                  onChange={(e) => setNewStackName(e.target.value)}
                  placeholder="my-web-stack"
                  className="w-full rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
                />
              </div>
              <div className="space-y-1">
                <label className="text-zinc-400">{t("docker.stackBaseDir")}</label>
                <input
                  value={newStackBase}
                  onChange={(e) => setNewStackBase(e.target.value)}
                  className="w-full rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-zinc-100"
                />
              </div>
            </div>
            <textarea
              value={newStackYaml}
              onChange={(e) => setNewStackYaml(e.target.value)}
              rows={12}
              spellCheck={false}
              className="w-full rounded-lg border border-zinc-700 bg-zinc-950 p-3 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => void handleCreateStack(false)}
                disabled={!newStackName.trim()}
                className="rounded border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-zinc-200 hover:bg-zinc-700 disabled:opacity-50"
              >
                {t("docker.stackSaveOnly")}
              </button>
              <button
                type="button"
                onClick={() => void handleCreateStack(true)}
                disabled={!newStackName.trim()}
                className="rounded bg-emerald-600 px-3.5 py-1.5 font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
              >
                {t("docker.stackSaveUp")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
