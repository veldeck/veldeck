import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  Box,
  Clock,
  Cog,
  Copy,
  FileText,
  ListChecks,
  Loader2,
  Pause,
  Play,
  Plus,
  Radio,
  RefreshCw,
  RotateCw,
  Search,
  Shield,
  Skull,
  Square,
  Terminal as TerminalIcon,
  Trash2,
  WrapText,
  X,
} from "lucide-react";
import {
  api,
  ApiError,
  formatBytes,
  type CronJob,
  type DockerContainer,
  type DockerImage,
  type FirewallStatus,
  type ListeningPort,
  type ProcessInfo,
  type SystemdUnit,
} from "../api";
import { useI18n } from "../i18n";
import { useTasks } from "../tasks";

export type OpsSection = "processes" | "docker" | "systemd" | "ports" | "firewall" | "cron";
type ProcSortKey = "pid" | "user" | "cpu" | "mem" | "rss" | "state" | "command";
type DockerSortKey = "name" | "image" | "state" | "mem";
type ImageSortKey = "repository" | "tag" | "status" | "size";
type PortSortKey = "proto" | "port" | "local_addr" | "process";
type SortDir = "asc" | "desc";

const CRITICAL_SYSTEMD_UNITS = new Set([
  "ssh.service",
  "sshd.service",
  "networking.service",
  "systemd-networkd.service",
  "networkmanager.service",
  "ufw.service",
  "firewalld.service",
  "tailscaled.service",
]);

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

interface HostOpsViewProps {
  nodeId: string;
  nodeName?: string;
  transportMode: "agent" | "ssh";
  canOperate: boolean;
  active?: boolean;
  hideSectionTabs?: boolean;
  section: OpsSection;
  onSectionChange: (section: OpsSection) => void;
  onRunInTerminal?: (command: string) => void;
}

export function HostOpsView({
  nodeId,
  nodeName,
  transportMode,
  canOperate,
  active = true,
  hideSectionTabs = false,
  section,
  onSectionChange,
  onRunInTerminal,
}: HostOpsViewProps) {
  const { t } = useI18n();
  const { runTask, isBusy, pushToast } = useTasks();
  const [loading, setLoading] = useState(false);
  const [loadedSections, setLoadedSections] = useState<Partial<Record<OpsSection, boolean>>>({});
  const loadedSectionsRef = useRef<Partial<Record<OpsSection, boolean>>>({});
  const reqSeqRef = useRef<Record<OpsSection, number>>({
    processes: 0,
    docker: 0,
    systemd: 0,
    ports: 0,
    firewall: 0,
    cron: 0,
  });
  const [error, setError] = useState<string | null>(null);
  const [logWrap, setLogWrap] = useState(true);

  // Processes state
  const [processes, setProcesses] = useState<ProcessInfo[]>([]);
  const [procQuery, setProcQuery] = useState("");
  const [procSortKey, setProcSortKey] = useState<ProcSortKey>("cpu");
  const [procSortDir, setProcSortDir] = useState<SortDir>("desc");
  const [autoRefreshProcs, setAutoRefreshProcs] = useState(true);
  const [pendingSignal, setPendingSignal] = useState<{
    pid: number;
    signal: "TERM" | "KILL";
  } | null>(null);

  // Docker state (Containers + Images)
  const [dockerSubTab, setDockerSubTab] = useState<"containers" | "images">("containers");
  const [dockerAvailable, setDockerAvailable] = useState<boolean>(true);
  const [containers, setContainers] = useState<DockerContainer[]>([]);
  const [images, setImages] = useState<DockerImage[]>([]);
  const [dockerQuery, setDockerQuery] = useState("");
  const [dockerSortKey, setDockerSortKey] = useState<DockerSortKey>("state");
  const [dockerSortDir, setDockerSortDir] = useState<SortDir>("desc");
  const [imageSortKey, setImageSortKey] = useState<ImageSortKey>("size");
  const [imageSortDir, setImageSortDir] = useState<SortDir>("desc");
  const [confirmPruneAll, setConfirmPruneAll] = useState(false);
  const [selectedDockerLogs, setSelectedDockerLogs] = useState<{
    id: string;
    name: string;
    logs: string;
  } | null>(null);
  const [dockerLogFilter, setDockerLogFilter] = useState("");
  const [loadingDockerLogs, setLoadingDockerLogs] = useState(false);

  // systemd state
  const [units, setUnits] = useState<SystemdUnit[]>([]);
  const [unitQuery, setUnitQuery] = useState("");
  const [unitFilter, setUnitFilter] = useState<"all" | "active" | "failed" | "inactive">("all");
  const [pendingSystemdConfirm, setPendingSystemdConfirm] = useState<{
    unit: string;
    action: "stop" | "restart";
  } | null>(null);
  const [selectedLogs, setSelectedLogs] = useState<{ unit: string; logs: string } | null>(null);
  const [loadingLogs, setLoadingLogs] = useState(false);

  // Ports state
  const [ports, setPorts] = useState<ListeningPort[]>([]);
  const [portQuery, setPortQuery] = useState("");
  const [portSortKey, setPortSortKey] = useState<PortSortKey>("port");
  const [portSortDir, setPortSortDir] = useState<SortDir>("asc");

  // Firewall state
  const [firewall, setFirewall] = useState<FirewallStatus | null>(null);
  const [fwPort, setFwPort] = useState("");
  const [fwProto, setFwProto] = useState<"tcp" | "udp">("tcp");
  const [fwAction, setFwAction] = useState<"allow" | "deny">("allow");

  // Cron state
  const [cronJobs, setCronJobs] = useState<CronJob[]>([]);
  const [cronSchedule, setCronSchedule] = useState("0 3 * * *");
  const [cronCmd, setCronCmd] = useState("");
  const [cronAppendLog, setCronAppendLog] = useState(true);

  const procBackendSort =
    procSortKey === "mem" || procSortKey === "rss" || procSortKey === "pid" || procSortKey === "user"
      ? procSortKey
      : "cpu";

  const loadSection = async (target: OpsSection, silent = false, sortOverride?: string) => {
    if (transportMode !== "ssh") return;
    const seq = ++reqSeqRef.current[target];
    if (!silent) setLoading(true);
    setError(null);
    try {
      if (target === "processes") {
        const res = await api.listProcesses(nodeId, 150, sortOverride ?? procBackendSort);
        if (reqSeqRef.current[target] !== seq) return;
        setProcesses(res.items);
      } else if (target === "docker") {
        const [cRes, iRes] = await Promise.all([
          api.listDockerContainers(nodeId),
          api.listDockerImages(nodeId).catch(() => ({ items: [] })),
        ]);
        if (reqSeqRef.current[target] !== seq) return;
        setDockerAvailable(cRes.available);
        setContainers(cRes.items);
        setImages(iRes.items);
      } else if (target === "systemd") {
        const res = await api.listSystemdUnits(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setUnits(res.items);
      } else if (target === "ports") {
        const res = await api.listPorts(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setPorts(res.items);
      } else if (target === "firewall") {
        const res = await api.firewallStatus(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setFirewall(res);
      } else if (target === "cron") {
        const res = await api.listCronJobs(nodeId);
        if (reqSeqRef.current[target] !== seq) return;
        setCronJobs(res.items);
      }
      loadedSectionsRef.current[target] = true;
      setLoadedSections((prev) => (prev[target] ? prev : { ...prev, [target]: true }));
    } catch (err) {
      if (reqSeqRef.current[target] === seq) {
        setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
      }
    } finally {
      if (!silent && reqSeqRef.current[target] === seq) setLoading(false);
    }
  };

  useEffect(() => {
    loadedSectionsRef.current = {};
    setLoadedSections({});
  }, [nodeId]);

  useEffect(() => {
    if (!active) return;
    setPendingSignal(null);
    setPendingSystemdConfirm(null);
    setConfirmPruneAll(false);
    void loadSection(section, Boolean(loadedSectionsRef.current[section]));
  }, [nodeId, section, transportMode, active]);

  useEffect(() => {
    if (!active || transportMode !== "ssh" || section !== "processes") return;
    if (!loadedSectionsRef.current.processes) return;
    void loadSection("processes", true, procBackendSort);
  }, [nodeId, transportMode, active, section, procBackendSort]);

  useEffect(() => {
    if (!active || transportMode !== "ssh" || section !== "processes" || !autoRefreshProcs) return;
    const timer = window.setInterval(() => {
      void loadSection("processes", true);
    }, 5000);
    return () => window.clearInterval(timer);
  }, [nodeId, section, transportMode, autoRefreshProcs, procBackendSort, active]);

  const toggleProcSort = (key: ProcSortKey) => {
    if (procSortKey === key) {
      setProcSortDir((d) => (d === "desc" ? "asc" : "desc"));
    } else {
      setProcSortKey(key);
      setProcSortDir(key === "cpu" || key === "mem" || key === "rss" ? "desc" : "asc");
    }
  };

  const toggleDockerSort = (key: DockerSortKey) => {
    if (dockerSortKey === key) {
      setDockerSortDir((d) => (d === "desc" ? "asc" : "desc"));
    } else {
      setDockerSortKey(key);
      setDockerSortDir(key === "state" ? "desc" : "asc");
    }
  };

  const togglePortSort = (key: PortSortKey) => {
    if (portSortKey === key) {
      setPortSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setPortSortKey(key);
      setPortSortDir("asc");
    }
  };

  const toggleImageSort = (key: ImageSortKey) => {
    if (imageSortKey === key) {
      setImageSortDir((d) => (d === "desc" ? "asc" : "desc"));
    } else {
      setImageSortKey(key);
      setImageSortDir(key === "size" ? "desc" : "asc");
    }
  };

  const handleSignalProcess = async (pid: number, signal: "TERM" | "KILL") => {
    setError(null);
    const sigLabel = `SIG${signal}`;
    await runTask(
      {
        key: `proc-${nodeId}-${pid}-${signal}`,
        title: t("ops.procSignaled", { pid, sig: sigLabel }),
        category: "process",
        target: `PID ${pid}`,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: t("ops.procSignaled", { pid, sig: sigLabel }),
        }),
      },
      async () => {
        await api.signalProcess(nodeId, pid, signal);
        setPendingSignal(null);
        await loadSection("processes", true);
      },
    );
  };

  const handleDockerAction = async (
    container: DockerContainer,
    action: "start" | "stop" | "restart",
  ) => {
    setError(null);
    const title = t("ops.dockerActionOk", { name: container.name, action });
    await runTask(
      {
        key: `docker-${nodeId}-${container.id}-${action}`,
        title,
        category: "docker",
        target: `${container.name} (${container.id.slice(0, 12)})`,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: title,
          output: res.output,
        }),
      },
      async () => {
        const res = await api.dockerAction(nodeId, container.id, action);
        await loadSection("docker", true);
        return res;
      },
    );
  };

  const summarizePruneOutput = (raw: string, all: boolean): string => {
    const trimmed = raw.trim();
    const lines = trimmed
      .split("\n")
      .map((l) => l.trim())
      .filter(Boolean);
    const lastLine = lines[lines.length - 1] ?? "";
    const isZero = /\bTotal reclaimed space:\s*0B\b/i.test(trimmed) || !trimmed;
    if (isZero && !all) {
      return t("ops.dockerPruneZeroHint");
    }
    return t("ops.dockerPruneDone", { detail: lastLine || "0B" });
  };

  const handlePruneImages = async (all = false) => {
    setError(null);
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
        successResult: (res) => ({
          summary: summarizePruneOutput(res.output, all),
          output: res.output || "Total reclaimed space: 0B",
        }),
      },
      async () => {
        const res = await api.pruneDockerImages(nodeId, all);
        await loadSection("docker", true);
        return res;
      },
    );
  };

  const handleRemoveImage = async (img: DockerImage) => {
    setError(null);
    const imgLabel = img.repository === "<none>" ? img.id.slice(0, 12) : `${img.repository}:${img.tag}`;
    await runTask(
      {
        key: `docker-rmi-${nodeId}-${img.id}`,
        title: t("ops.dockerImgDeleted", { id: imgLabel }),
        category: "docker",
        target: `${imgLabel} (${img.id.slice(0, 12)})`,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: t("ops.dockerImgDeleted", { id: imgLabel }),
          output: res.output,
        }),
      },
      async () => {
        const res = await api.removeDockerImage(nodeId, img.id);
        await loadSection("docker", true);
        return res;
      },
    );
  };

  const openDockerLogs = async (container: DockerContainer) => {
    setLoadingDockerLogs(true);
    setError(null);
    try {
      const res = await api.dockerLogs(nodeId, container.id, 200);
      setSelectedDockerLogs({ id: container.id, name: container.name, logs: res.logs });
    } catch (err) {
      setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setLoadingDockerLogs(false);
    }
  };

  const handleSystemdAction = async (
    unit: string,
    action: "start" | "stop" | "restart",
    bypassConfirm = false,
  ) => {
    if (
      !bypassConfirm &&
      (action === "stop" || action === "restart") &&
      CRITICAL_SYSTEMD_UNITS.has(unit.toLowerCase())
    ) {
      setPendingSystemdConfirm({ unit, action });
      return;
    }
    setPendingSystemdConfirm(null);
    setError(null);
    const title = t("ops.sysActionOk", { unit, action });
    await runTask(
      {
        key: `sys-${nodeId}-${unit}-${action}`,
        title,
        category: "systemd",
        target: unit,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: title,
          output: res.output,
        }),
      },
      async () => {
        const res = await api.systemdAction(nodeId, unit, action);
        await loadSection("systemd", true);
        return res;
      },
    );
  };

  const openUnitLogs = async (unit: string) => {
    setLoadingLogs(true);
    setError(null);
    try {
      const res = await api.systemdLogs(nodeId, unit, 100);
      setSelectedLogs(res);
    } catch (err) {
      setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setLoadingLogs(false);
    }
  };

  const handleAddFirewallRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const port = Number(fwPort);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return;
    setError(null);
    const proto = fwProto;
    const action = fwAction;
    const title = t("ops.fwRuleAdded", { port, proto });
    await runTask(
      {
        key: `fw-add-${nodeId}`,
        title,
        category: "firewall",
        target: `${action} ${port}/${proto}`,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: res.output?.trim() || `${action} ${port}/${proto}`,
          output: res.output,
        }),
      },
      async () => {
        const res = await api.addFirewallRule(nodeId, port, proto, action);
        setFwPort("");
        await loadSection("firewall", true);
        return res;
      },
    );
  };

  const handleDeleteFirewallRule = async (ruleId: string, portProto: string) => {
    setError(null);
    const title = t("ops.fwRuleDeleted", { rule: portProto });
    await runTask(
      {
        key: `fw-del-${nodeId}-${ruleId}-${portProto}`,
        title,
        category: "firewall",
        target: portProto,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: res.output?.trim() || title,
          output: res.output,
        }),
      },
      async () => {
        const res = await api.deleteFirewallRule(nodeId, ruleId, portProto);
        await loadSection("firewall", true);
        return res;
      },
    );
  };

  const handleAddCronJob = async (e: React.FormEvent) => {
    e.preventDefault();
    let cmd = cronCmd.trim();
    if (!cmd) return;
    if (cronAppendLog && !cmd.includes(">>") && !cmd.includes("> /")) {
      cmd = `${cmd} >> /var/log/veldeck-cron.log 2>&1`;
    }
    setError(null);
    const schedule = cronSchedule.trim();
    const title = t("ops.cronAdded", { schedule });
    await runTask(
      {
        key: `cron-add-${nodeId}`,
        title,
        category: "cron",
        target: `${schedule} ${cmd}`,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: title,
          output: `${schedule} ${cmd}`,
        }),
      },
      async () => {
        const res = await api.mutateCron(nodeId, {
          op: "add",
          schedule,
          command: cmd,
        });
        setCronJobs(res.items);
        setCronCmd("");
        return res;
      },
    );
  };

  const handleMutateCron = async (op: "toggle" | "delete", index: number) => {
    setError(null);
    const title = op === "toggle" ? t("ops.cronToggled") : t("ops.cronDeleted");
    await runTask(
      {
        key: `cron-${op}-${nodeId}-${index}`,
        title,
        category: "cron",
        target: `#${index}`,
        nodeId,
        nodeName,
        successResult: () => ({ summary: title }),
      },
      async () => {
        const res = await api.mutateCron(nodeId, { op, index });
        setCronJobs(res.items);
        return res;
      },
    );
  };

  const filteredProcesses = useMemo(() => {
    const q = procQuery.trim().toLowerCase();
    const list = q
      ? processes.filter(
          (p) =>
            String(p.pid).includes(q) ||
            p.user.toLowerCase().includes(q) ||
            p.command.toLowerCase().includes(q),
        )
      : [...processes];
    const factor = procSortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      let cmp = 0;
      switch (procSortKey) {
        case "pid":
          cmp = a.pid - b.pid;
          break;
        case "user":
          cmp = a.user.localeCompare(b.user);
          break;
        case "mem":
          cmp = a.mem_percent - b.mem_percent;
          break;
        case "rss":
          cmp = a.rss_bytes - b.rss_bytes;
          break;
        case "state":
          cmp = a.state.localeCompare(b.state);
          break;
        case "command":
          cmp = a.command.localeCompare(b.command);
          break;
        case "cpu":
        default:
          cmp = a.cpu_percent - b.cpu_percent;
          break;
      }
      return cmp * factor;
    });
    return list;
  }, [processes, procQuery, procSortKey, procSortDir]);

  const filteredContainers = useMemo(() => {
    const q = dockerQuery.trim().toLowerCase();
    const list = q
      ? containers.filter(
          (c) =>
            c.name.toLowerCase().includes(q) ||
            c.image.toLowerCase().includes(q) ||
            c.ports.toLowerCase().includes(q) ||
            c.id.toLowerCase().includes(q),
        )
      : [...containers];
    const factor = dockerSortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      let cmp = 0;
      if (dockerSortKey === "image") cmp = a.image.localeCompare(b.image);
      else if (dockerSortKey === "state") cmp = a.state.localeCompare(b.state);
      else if (dockerSortKey === "mem") cmp = a.mem_usage.localeCompare(b.mem_usage);
      else cmp = a.name.localeCompare(b.name);
      return cmp * factor;
    });
    return list;
  }, [containers, dockerQuery, dockerSortKey, dockerSortDir]);

  const imageStats = useMemo(() => {
    let inUse = 0;
    let dangling = 0;
    let unused = 0;
    for (const img of images) {
      if (img.in_use) inUse += 1;
      else if (img.dangling) dangling += 1;
      else unused += 1;
    }
    return {
      total: images.length,
      inUse,
      dangling,
      unused,
      prunableAll: unused + dangling,
    };
  }, [images]);

  const filteredImages = useMemo(() => {
    const q = dockerQuery.trim().toLowerCase();
    const list = q
      ? images.filter(
          (i) =>
            i.repository.toLowerCase().includes(q) ||
            i.tag.toLowerCase().includes(q) ||
            i.id.toLowerCase().includes(q),
        )
      : [...images];
    const factor = imageSortDir === "asc" ? 1 : -1;
    const statusRank = (img: DockerImage) => (img.in_use ? 0 : img.dangling ? 2 : 1);
    list.sort((a, b) => {
      let cmp = 0;
      if (imageSortKey === "tag") cmp = a.tag.localeCompare(b.tag);
      else if (imageSortKey === "status") cmp = statusRank(a) - statusRank(b);
      else if (imageSortKey === "size") cmp = (a.size_bytes ?? 0) - (b.size_bytes ?? 0);
      else cmp = a.repository.localeCompare(b.repository) || a.tag.localeCompare(b.tag);
      return cmp * factor;
    });
    return list;
  }, [images, dockerQuery, imageSortKey, imageSortDir]);

  const filteredDockerLogs = useMemo(() => {
    if (!selectedDockerLogs) return "";
    const q = dockerLogFilter.trim().toLowerCase();
    if (!q) return selectedDockerLogs.logs;
    return selectedDockerLogs.logs
      .split("\n")
      .filter((line) => line.toLowerCase().includes(q))
      .join("\n");
  }, [selectedDockerLogs, dockerLogFilter]);

  const filteredUnits = useMemo(() => {
    const q = unitQuery.trim().toLowerCase();
    return units.filter((u) => {
      if (unitFilter === "active" && u.active_state !== "active") return false;
      if (unitFilter === "failed" && u.active_state !== "failed") return false;
      if (
        unitFilter === "inactive" &&
        u.active_state !== "inactive" &&
        u.active_state !== "deactivating"
      ) {
        return false;
      }
      if (!q) return true;
      return u.name.toLowerCase().includes(q) || u.description.toLowerCase().includes(q);
    });
  }, [units, unitQuery, unitFilter]);

  const filteredPorts = useMemo(() => {
    const q = portQuery.trim().toLowerCase();
    const list = q
      ? ports.filter(
          (p) =>
            String(p.port).includes(q) ||
            p.local_addr.toLowerCase().includes(q) ||
            p.proto.toLowerCase().includes(q) ||
            p.process.toLowerCase().includes(q),
        )
      : [...ports];
    const factor = portSortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      let cmp = 0;
      switch (portSortKey) {
        case "proto":
          cmp = a.proto.localeCompare(b.proto) || a.port - b.port;
          break;
        case "local_addr":
          cmp = a.local_addr.localeCompare(b.local_addr) || a.port - b.port;
          break;
        case "process":
          cmp = a.process.localeCompare(b.process) || a.port - b.port;
          break;
        case "port":
        default:
          cmp = a.port - b.port || a.proto.localeCompare(b.proto);
          break;
      }
      return cmp * factor;
    });
    return list;
  }, [ports, portQuery, portSortKey, portSortDir]);

  if (transportMode !== "ssh") {
    return (
      <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-400">
        {t("ops.sshRequired")}
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        {!hideSectionTabs ? (
          <div className="flex flex-wrap items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-900/70 p-1">
            {(
              [
                ["processes", t("ops.tabProcesses"), ListChecks, processes.length || null],
                ["docker", t("ops.tabDocker"), Box, containers.length || null],
                ["systemd", t("ops.tabSystemd"), Cog, units.length || null],
                ["ports", t("ops.tabPorts"), Radio, ports.length || null],
                ["firewall", t("ops.tabFirewall"), Shield, firewall?.rules.length ?? null],
                ["cron", t("ops.tabCron"), Clock, cronJobs.length || null],
              ] as const
            ).map(([key, label, Icon, badge]) => (
              <button
                key={key}
                type="button"
                onClick={() => onSectionChange(key)}
                className={`flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium transition ${
                  section === key
                    ? "bg-emerald-600/20 text-emerald-300"
                    : "text-zinc-400 hover:text-zinc-100"
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                <span>{label}</span>
                {badge !== null && badge > 0 && (
                  <span className="rounded bg-zinc-800/80 px-1 py-0.2 font-mono text-[10px] text-zinc-400">
                    {badge}
                  </span>
                )}
              </button>
            ))}
          </div>
        ) : (
          <div className="text-xs text-zinc-400 font-mono">
            {section === "processes" && `${processes.length} processes`}
            {section === "systemd" && `${units.length} systemd units`}
            {section === "ports" && `${ports.length} listening sockets`}
            {section === "firewall" &&
              (firewall ? `${firewall.backend.toUpperCase()} (${firewall.rules.length})` : "")}
            {section === "cron" && `${cronJobs.length} cron jobs`}
          </div>
        )}

        <button
          type="button"
          onClick={() => void loadSection(section)}
          disabled={loading}
          className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
          {t("common.refresh")}
        </button>
      </div>

      {error && (
        <div className="rounded-md border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs text-red-300">
          {error}
        </div>
      )}

      {section === "processes" && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={procQuery}
                onChange={(e) => setProcQuery(e.target.value)}
                placeholder={t("ops.procSearch")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>
            <label className="flex cursor-pointer items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-300">
              <input
                type="checkbox"
                checked={autoRefreshProcs}
                onChange={(e) => setAutoRefreshProcs(e.target.checked)}
                className="accent-emerald-500"
              />
              {t("ops.autoRefresh")}
            </label>
          </div>

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.procColPid")} active={procSortKey === "pid"} dir={procSortDir} onClick={() => toggleProcSort("pid")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.procColUser")} active={procSortKey === "user"} dir={procSortDir} onClick={() => toggleProcSort("user")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label="CPU%" active={procSortKey === "cpu"} dir={procSortDir} onClick={() => toggleProcSort("cpu")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label="MEM%" active={procSortKey === "mem"} dir={procSortDir} onClick={() => toggleProcSort("mem")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label="RSS" active={procSortKey === "rss"} dir={procSortDir} onClick={() => toggleProcSort("rss")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.procColState")} active={procSortKey === "state"} dir={procSortDir} onClick={() => toggleProcSort("state")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.procColCmd")} active={procSortKey === "command"} dir={procSortDir} onClick={() => toggleProcSort("command")} />
                  </th>
                  {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {filteredProcesses.map((proc) => {
                  const isConfirming = pendingSignal?.pid === proc.pid;
                  return (
                    <tr key={proc.pid} className="hover:bg-zinc-900/60">
                      <td className="px-3 py-1.5 text-zinc-300">{proc.pid}</td>
                      <td className="px-3 py-1.5 text-zinc-400">{proc.user}</td>
                      <td className="px-3 py-1.5 text-emerald-300">{proc.cpu_percent.toFixed(1)}%</td>
                      <td className="px-3 py-1.5 text-sky-300">{proc.mem_percent.toFixed(1)}%</td>
                      <td className="px-3 py-1.5 text-zinc-300">{formatBytes(proc.rss_bytes)}</td>
                      <td className="px-3 py-1.5 text-zinc-500">{proc.state}</td>
                      <td className="max-w-md truncate px-3 py-1.5 text-zinc-200" title={proc.command}>
                        {proc.command}
                      </td>
                      {canOperate && (
                        <td className="whitespace-nowrap px-3 py-1.5 text-right font-sans">
                          {proc.pid > 1 &&
                            (isConfirming ? (
                              <span className="inline-flex items-center gap-1">
                                <button
                                  type="button"
                                  disabled={isBusy(`proc-${nodeId}-${proc.pid}-${pendingSignal.signal}`)}
                                  onClick={() => void handleSignalProcess(proc.pid, pendingSignal.signal)}
                                  className="inline-flex items-center gap-1 rounded bg-red-600 px-2 py-0.5 text-[11px] font-medium text-white hover:bg-red-500 disabled:opacity-60"
                                >
                                  {isBusy(`proc-${nodeId}-${proc.pid}-${pendingSignal.signal}`) && (
                                    <Loader2 className="h-3 w-3 animate-spin" />
                                  )}
                                  {pendingSignal.signal === "KILL" ? t("ops.procConfirmKill") : t("ops.procConfirmTerm")}
                                </button>
                                <button
                                  type="button"
                                  disabled={isBusy(`proc-${nodeId}-${proc.pid}-${pendingSignal.signal}`)}
                                  onClick={() => setPendingSignal(null)}
                                  className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-700 disabled:opacity-60"
                                >
                                  {t("ops.cancel")}
                                </button>
                              </span>
                            ) : (
                              <span className="inline-flex items-center gap-1">
                                <button
                                  type="button"
                                  onClick={() => setPendingSignal({ pid: proc.pid, signal: "TERM" })}
                                  className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[11px] text-zinc-300 hover:border-amber-500/40 hover:text-amber-300"
                                >
                                  SIGTERM
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setPendingSignal({ pid: proc.pid, signal: "KILL" })}
                                  title="SIGKILL"
                                  className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20"
                                >
                                  <Skull className="h-3 w-3" />
                                </button>
                              </span>
                            ))}
                        </td>
                      )}
                    </tr>
                  );
                })}
                {filteredProcesses.length === 0 && (
                  <tr>
                    <td colSpan={canOperate ? 8 : 7} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedSections.processes ? t("ops.loading") : t("ops.procEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {section === "docker" && (
        <div className="space-y-3">
          {!dockerAvailable ? (
            <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-400">
              {t("ops.dockerUnavailable")}
            </div>
          ) : (
            <>
              <div className="flex min-h-[36px] flex-wrap items-center gap-2">
                <div className="flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-950 p-1 text-xs">
                  <button
                    type="button"
                    onClick={() => setDockerSubTab("containers")}
                    className={`rounded px-2.5 py-1 transition ${
                      dockerSubTab === "containers" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {t("ops.dockerSubContainers")} ({containers.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => setDockerSubTab("images")}
                    className={`rounded px-2.5 py-1 transition ${
                      dockerSubTab === "images" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {t("ops.dockerSubImages")} ({images.length})
                  </button>
                </div>
                <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
                  <Search className="h-3.5 w-3.5 text-zinc-500" />
                  <input
                    value={dockerQuery}
                    onChange={(e) => setDockerQuery(e.target.value)}
                    placeholder={dockerSubTab === "images" ? t("ops.dockerImgSearch") : t("ops.dockerSearch")}
                    className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
                  />
                </div>
                {dockerSubTab === "images" && canOperate && (
                  <div className="flex min-h-[36px] flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={
                        isBusy(`docker-prune-dangling-${nodeId}`) ||
                        isBusy(`docker-prune-all-${nodeId}`)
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
                      {isBusy(`docker-prune-all-${nodeId}`) ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      {t("ops.dockerPruneAll")} ({imageStats.prunableAll})
                    </button>
                  </div>
                )}
              </div>

              {dockerSubTab === "images" && (
                <div className="space-y-2">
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
                          {isBusy(`docker-prune-all-${nodeId}`) && (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          )}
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
                </div>
              )}

              {dockerSubTab === "containers" ? (
                <>
                  {selectedDockerLogs && (
                    <div className="rounded-lg border border-zinc-700 bg-zinc-950 p-3">
                      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                        <span className="font-mono text-xs font-medium text-cyan-300">
                          {t("ops.dockerLogsTitle", { name: selectedDockerLogs.name })}
                        </span>
                        <div className="flex items-center gap-1.5">
                          <input
                            value={dockerLogFilter}
                            onChange={(e) => setDockerLogFilter(e.target.value)}
                            placeholder={t("ops.dockerLogFilter")}
                            className="w-40 rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-100"
                          />
                          <button
                            type="button"
                            onClick={() => setLogWrap((w) => !w)}
                            className={`flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
                              logWrap ? "border-emerald-500/40 text-emerald-300" : "border-zinc-800 text-zinc-400"
                            }`}
                          >
                            <WrapText className="h-3 w-3" />
                            {t("ops.logWrap")}
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              void navigator.clipboard.writeText(filteredDockerLogs);
                              pushToast({ kind: "info", title: t("common.copied"), nodeName });
                            }}
                            className="flex items-center gap-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800"
                          >
                            <Copy className="h-3 w-3" />
                            {t("common.copy")}
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              void openDockerLogs({
                                id: selectedDockerLogs.id,
                                name: selectedDockerLogs.name,
                                image: "",
                                state: "",
                                status: "",
                                ports: "",
                                cpu_percent: "",
                                mem_usage: "",
                              })
                            }
                            disabled={loadingDockerLogs}
                            className="rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800"
                          >
                            {t("common.refresh")}
                          </button>
                          <button
                            type="button"
                            onClick={() => setSelectedDockerLogs(null)}
                            className="rounded p-0.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>
                      <pre
                        className={`selectable max-h-64 overflow-auto rounded bg-zinc-900/60 p-2.5 font-mono text-[11px] leading-relaxed text-zinc-300 ${
                          logWrap ? "whitespace-pre-wrap" : "whitespace-pre"
                        }`}
                      >
                        {filteredDockerLogs || "—"}
                      </pre>
                    </div>
                  )}

                  <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
                    <table className="w-full text-left text-xs">
                      <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                        <tr>
                          <th className="px-3 py-2">
                            <SortHeader label={t("ops.dockerColName")} active={dockerSortKey === "name"} dir={dockerSortDir} onClick={() => toggleDockerSort("name")} />
                          </th>
                          <th className="px-3 py-2">
                            <SortHeader label={t("ops.dockerColImage")} active={dockerSortKey === "image"} dir={dockerSortDir} onClick={() => toggleDockerSort("image")} />
                          </th>
                          <th className="px-3 py-2">
                            <SortHeader label={t("ops.dockerColState")} active={dockerSortKey === "state"} dir={dockerSortDir} onClick={() => toggleDockerSort("state")} />
                          </th>
                          <th className="px-3 py-2">CPU</th>
                          <th className="px-3 py-2">
                            <SortHeader label={t("ops.dockerColMem")} active={dockerSortKey === "mem"} dir={dockerSortDir} onClick={() => toggleDockerSort("mem")} />
                          </th>
                          <th className="px-3 py-2">{t("ops.dockerColPorts")}</th>
                          <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>
                        </tr>
                      </thead>
                      <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                        {filteredContainers.map((c) => {
                          const running = c.state === "running";
                          const badgeStyle = running
                            ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                            : "bg-zinc-800 text-zinc-400 border-zinc-700";
                          return (
                            <tr key={c.id} className="hover:bg-zinc-900/60">
                              <td className="px-3 py-2 font-medium text-zinc-100">{c.name}</td>
                              <td className="max-w-[200px] truncate px-3 py-2 text-zinc-400" title={c.image}>
                                {c.image}
                              </td>
                              <td className="px-3 py-2">
                                <span className={`rounded border px-1.5 py-0.2 font-sans text-[10px] ${badgeStyle}`}>
                                  {c.state}
                                </span>
                                <div className="mt-0.5 font-sans text-[10px] text-zinc-500">{c.status}</div>
                              </td>
                              <td className="px-3 py-2 text-emerald-300">{c.cpu_percent}</td>
                              <td className="px-3 py-2 text-sky-300">{c.mem_usage}</td>
                              <td className="max-w-[180px] truncate px-3 py-2 text-zinc-400" title={c.ports}>
                                {c.ports || "—"}
                              </td>
                              <td className="whitespace-nowrap px-3 py-2 text-right font-sans">
                                <div className="inline-flex items-center gap-1">
                                  {canOperate && (
                                    <>
                                      {!running && (
                                        <button
                                          type="button"
                                          disabled={isBusy(`docker-${nodeId}-${c.id}-start`)}
                                          onClick={() => void handleDockerAction(c, "start")}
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
                                      <button
                                        type="button"
                                        disabled={isBusy(`docker-${nodeId}-${c.id}-restart`)}
                                        onClick={() => void handleDockerAction(c, "restart")}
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
                                          onClick={() => void handleDockerAction(c, "stop")}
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
                                    disabled={loadingDockerLogs}
                                    onClick={() => void openDockerLogs(c)}
                                    className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-0.5 text-[11px] text-zinc-300 hover:border-zinc-600 hover:text-white disabled:opacity-60"
                                  >
                                    {loadingDockerLogs ? (
                                      <Loader2 className="h-3 w-3 animate-spin" />
                                    ) : (
                                      <FileText className="h-3 w-3" />
                                    )}
                                    {t("ops.dockerLogs")}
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
                                </div>
                              </td>
                            </tr>
                          );
                        })}
                        {filteredContainers.length === 0 && (
                          <tr>
                            <td colSpan={7} className="px-3 py-8 text-center font-sans text-zinc-500">
                              {loading || !loadedSections.docker ? t("ops.loading") : t("ops.dockerEmpty")}
                            </td>
                          </tr>
                        )}
                      </tbody>
                    </table>
                  </div>
                </>
              ) : (
                <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
                  <table className="w-full text-left text-xs">
                    <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                      <tr>
                        <th className="px-3 py-2">
                          <SortHeader label={t("ops.dockerImgRepo")} active={imageSortKey === "repository"} dir={imageSortDir} onClick={() => toggleImageSort("repository")} />
                        </th>
                        <th className="px-3 py-2">
                          <SortHeader label={t("ops.dockerImgTag")} active={imageSortKey === "tag"} dir={imageSortDir} onClick={() => toggleImageSort("tag")} />
                        </th>
                        <th className="px-3 py-2">
                          <SortHeader label={t("ops.dockerImgStatus")} active={imageSortKey === "status"} dir={imageSortDir} onClick={() => toggleImageSort("status")} />
                        </th>
                        <th className="px-3 py-2">ID</th>
                        <th className="px-3 py-2">
                          <SortHeader label={t("ops.dockerImgSize")} active={imageSortKey === "size"} dir={imageSortDir} onClick={() => toggleImageSort("size")} />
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
                            {loading || !loadedSections.docker ? t("ops.loading") : t("ops.dockerImgEmpty")}
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                </div>
              )}
            </>
          )}
        </div>
      )}

      {section === "systemd" && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex min-w-[200px] flex-1 items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
              <Search className="h-3.5 w-3.5 text-zinc-500" />
              <input
                value={unitQuery}
                onChange={(e) => setUnitQuery(e.target.value)}
                placeholder={t("ops.sysSearch")}
                className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
              />
            </div>
            <div className="flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-950 p-1 text-xs">
              {(
                [
                  ["all", t("ops.sysFilterAll")],
                  ["active", t("ops.sysFilterActive")],
                  ["failed", t("ops.sysFilterFailed")],
                  ["inactive", t("ops.sysFilterInactive")],
                ] as const
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  onClick={() => setUnitFilter(key)}
                  className={`rounded px-2 py-0.5 transition ${
                    unitFilter === key ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {pendingSystemdConfirm && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-xs text-amber-200">
              <div className="flex items-center gap-2">
                <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                <span>
                  {t("ops.sysLockoutWarn", {
                    unit: pendingSystemdConfirm.unit,
                    action: pendingSystemdConfirm.action,
                  })}
                </span>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() =>
                    void handleSystemdAction(pendingSystemdConfirm.unit, pendingSystemdConfirm.action, true)
                  }
                  className="rounded bg-amber-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-amber-500"
                >
                  {t("ops.sysConfirmAction")}
                </button>
                <button
                  type="button"
                  onClick={() => setPendingSystemdConfirm(null)}
                  className="rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-800"
                >
                  {t("ops.cancel")}
                </button>
              </div>
            </div>
          )}

          {selectedLogs && (
            <div className="rounded-lg border border-zinc-700 bg-zinc-950 p-3">
              <div className="mb-2 flex items-center justify-between">
                <span className="font-mono text-xs font-medium text-emerald-300">
                  {t("ops.sysLogsTitle", { unit: selectedLogs.unit })}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setLogWrap((w) => !w)}
                    className={`flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
                      logWrap ? "border-emerald-500/40 text-emerald-300" : "border-zinc-800 text-zinc-400"
                    }`}
                  >
                    <WrapText className="h-3 w-3" />
                    {t("ops.logWrap")}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard.writeText(selectedLogs.logs);
                      pushToast({ kind: "info", title: t("common.copied"), nodeName });
                    }}
                    className="flex items-center gap-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800"
                  >
                    <Copy className="h-3 w-3" />
                    {t("common.copy")}
                  </button>
                  <button
                    type="button"
                    onClick={() => void openUnitLogs(selectedLogs.unit)}
                    disabled={loadingLogs}
                    className="rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800"
                  >
                    {t("common.refresh")}
                  </button>
                  <button
                    type="button"
                    onClick={() => setSelectedLogs(null)}
                    className="rounded p-0.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
              <pre
                className={`selectable max-h-64 overflow-auto rounded bg-zinc-900/60 p-2.5 font-mono text-[11px] leading-relaxed text-zinc-300 ${
                  logWrap ? "whitespace-pre-wrap" : "whitespace-pre"
                }`}
              >
                {selectedLogs.logs || "—"}
              </pre>
            </div>
          )}

          <div className="divide-y divide-zinc-800/80 rounded-lg border border-zinc-800 bg-zinc-900/40">
            {filteredUnits.map((unit) => {
              const badgeStyle =
                unit.active_state === "active"
                  ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                  : unit.active_state === "failed"
                    ? "bg-red-500/15 text-red-300 border-red-500/30"
                    : "bg-zinc-800 text-zinc-400 border-zinc-700";
              return (
                <div
                  key={unit.name}
                  className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5 hover:bg-zinc-900/60"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="font-mono text-xs font-medium text-zinc-100">{unit.name}</span>
                      <span className={`rounded border px-1.5 py-0.2 text-[10px] ${badgeStyle}`}>
                        {unit.active_state} ({unit.sub_state})
                      </span>
                    </div>
                    {unit.description && (
                      <p className="mt-0.5 truncate text-xs text-zinc-400">{unit.description}</p>
                    )}
                  </div>

                  <div className="flex items-center gap-1.5 text-xs">
                    {canOperate && (
                      <>
                        {unit.active_state !== "active" && (
                          <button
                            type="button"
                            disabled={isBusy(`sys-${nodeId}-${unit.name}-start`)}
                            onClick={() => void handleSystemdAction(unit.name, "start")}
                            className="flex items-center gap-1 rounded border border-emerald-500/30 bg-emerald-500/10 px-2 py-1 text-[11px] text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-60"
                          >
                            {isBusy(`sys-${nodeId}-${unit.name}-start`) ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Play className="h-3 w-3" />
                            )}
                            {t("ops.sysStart")}
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={isBusy(`sys-${nodeId}-${unit.name}-restart`)}
                          onClick={() => void handleSystemdAction(unit.name, "restart")}
                          className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-60"
                        >
                          {isBusy(`sys-${nodeId}-${unit.name}-restart`) ? (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          ) : (
                            <RotateCw className="h-3 w-3" />
                          )}
                          {t("ops.sysRestart")}
                        </button>
                        {unit.active_state === "active" && (
                          <button
                            type="button"
                            disabled={isBusy(`sys-${nodeId}-${unit.name}-stop`)}
                            onClick={() => void handleSystemdAction(unit.name, "stop")}
                            className="flex items-center gap-1 rounded border border-red-500/30 bg-red-500/10 px-2 py-1 text-[11px] text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                          >
                            {isBusy(`sys-${nodeId}-${unit.name}-stop`) ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Square className="h-3 w-3" />
                            )}
                            {t("ops.sysStop")}
                          </button>
                        )}
                      </>
                    )}
                    <button
                      type="button"
                      disabled={loadingLogs}
                      onClick={() => void openUnitLogs(unit.name)}
                      className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-300 hover:border-zinc-600 hover:text-white disabled:opacity-60"
                    >
                      {loadingLogs ? <Loader2 className="h-3 w-3 animate-spin" /> : <FileText className="h-3 w-3" />}
                      {t("ops.sysLogs")}
                    </button>
                  </div>
                </div>
              );
            })}
            {filteredUnits.length === 0 && (
              <div className="px-4 py-8 text-center text-xs text-zinc-500">
                {loading || !loadedSections.systemd ? t("ops.loading") : t("ops.sysEmpty")}
              </div>
            )}
          </div>
        </div>
      )}

      {section === "ports" && (
        <div className="space-y-3">
          <div className="flex items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5">
            <Search className="h-3.5 w-3.5 text-zinc-500" />
            <input
              value={portQuery}
              onChange={(e) => setPortQuery(e.target.value)}
              placeholder={t("ops.portSearch")}
              className="w-full bg-transparent text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
            />
          </div>

          <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                <tr>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.portColProto")} active={portSortKey === "proto"} dir={portSortDir} onClick={() => togglePortSort("proto")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.portColPort")} active={portSortKey === "port"} dir={portSortDir} onClick={() => togglePortSort("port")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.portColAddr")} active={portSortKey === "local_addr"} dir={portSortDir} onClick={() => togglePortSort("local_addr")} />
                  </th>
                  <th className="px-3 py-2">
                    <SortHeader label={t("ops.portColProc")} active={portSortKey === "process"} dir={portSortDir} onClick={() => togglePortSort("process")} />
                  </th>
                </tr>
              </thead>
              <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                {filteredPorts.map((item, idx) => {
                  const isPublic = item.local_addr === "0.0.0.0" || item.local_addr === "::" || item.local_addr === "*";
                  return (
                    <tr key={`${item.proto}-${item.local_addr}-${item.port}-${idx}`} className="hover:bg-zinc-900/60">
                      <td className="px-3 py-1.5">
                        <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[11px] uppercase text-zinc-200">
                          {item.proto}
                        </span>
                      </td>
                      <td className="px-3 py-1.5 font-semibold text-emerald-300">{item.port}</td>
                      <td className="px-3 py-1.5 text-zinc-300">
                        <span>{item.local_addr}</span>
                        <span
                          className={`ml-2 rounded px-1.5 py-0.2 font-sans text-[10px] ${
                            isPublic ? "bg-amber-500/15 text-amber-300" : "bg-zinc-800 text-zinc-400"
                          }`}
                        >
                          {isPublic ? t("ops.portPublic") : t("ops.portLocal")}
                        </span>
                      </td>
                      <td className="px-3 py-1.5 text-zinc-300">
                        {item.process || "—"}
                        {item.pid ? <span className="ml-2 text-zinc-500">PID {item.pid}</span> : null}
                      </td>
                    </tr>
                  );
                })}
                {filteredPorts.length === 0 && (
                  <tr>
                    <td colSpan={4} className="px-3 py-8 text-center font-sans text-zinc-500">
                      {loading || !loadedSections.ports ? t("ops.loading") : t("ops.portEmpty")}
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {section === "firewall" && (
        <div className="space-y-3">
          {!firewall || firewall.backend === "none" ? (
            <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-400">
              {loading || !loadedSections.firewall ? t("ops.loading") : t("ops.fwNone")}
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5 text-xs">
                <div className="flex items-center gap-2.5">
                  <span className="font-mono font-medium text-zinc-100">
                    {t("ops.fwBackend", { backend: firewall.backend.toUpperCase() })}
                  </span>
                  <span
                    className={`rounded-full px-2 py-0.5 text-[11px] ${
                      firewall.active
                        ? "bg-emerald-500/15 text-emerald-300"
                        : "bg-zinc-800 text-zinc-400"
                    }`}
                  >
                    {firewall.active ? t("ops.fwActive") : t("ops.fwInactive")}
                  </span>
                </div>
                <span className="flex items-center gap-1.5 text-[11px] text-emerald-300/90">
                  <Shield className="h-3.5 w-3.5" />
                  {t("ops.fwGuardNote")}
                </span>
              </div>

              {canOperate && (
                <form
                  onSubmit={(e) => void handleAddFirewallRule(e)}
                  className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/40 p-2.5 text-xs"
                >
                  <input
                    type="number"
                    min={1}
                    max={65535}
                    required
                    value={fwPort}
                    onChange={(e) => setFwPort(e.target.value)}
                    placeholder={t("ops.fwPortPlaceholder")}
                    className="w-36 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
                  />
                  <select
                    value={fwProto}
                    onChange={(e) => setFwProto(e.target.value as "tcp" | "udp")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-200"
                  >
                    <option value="tcp">TCP</option>
                    <option value="udp">UDP</option>
                  </select>
                  <select
                    value={fwAction}
                    onChange={(e) => setFwAction(e.target.value as "allow" | "deny")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-200"
                  >
                    <option value="allow">{t("ops.fwAllow")}</option>
                    <option value="deny">{t("ops.fwDeny")}</option>
                  </select>
                  <button
                    type="submit"
                    disabled={isBusy(`fw-add-${nodeId}`)}
                    className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-60"
                  >
                    {isBusy(`fw-add-${nodeId}`) ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plus className="h-3.5 w-3.5" />}
                    {t("ops.fwAddRule")}
                  </button>
                </form>
              )}

              <div className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-900/40">
                <table className="w-full text-left text-xs">
                  <thead className="border-b border-zinc-800 bg-zinc-900/80 text-zinc-400">
                    <tr>
                      <th className="px-3 py-2">#</th>
                      <th className="px-3 py-2">{t("ops.portColPort")}</th>
                      <th className="px-3 py-2">{t("ops.fwColAction")}</th>
                      <th className="px-3 py-2">{t("ops.fwColSource")}</th>
                      {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                    </tr>
                  </thead>
                  <tbody className="selectable divide-y divide-zinc-800/70 font-mono">
                    {firewall.rules.map((r, idx) => (
                      <tr key={`${r.id}-${idx}`} className="hover:bg-zinc-900/60">
                        <td className="px-3 py-1.5 text-zinc-500">{r.id}</td>
                        <td className="px-3 py-1.5 text-zinc-100">{r.port_proto}</td>
                        <td className="px-3 py-1.5">
                          <span
                            className={`rounded px-1.5 py-0.5 text-[11px] ${
                              r.action.includes("ALLOW")
                                ? "bg-emerald-500/15 text-emerald-300"
                                : "bg-red-500/15 text-red-300"
                            }`}
                          >
                            {r.action || "RULE"}
                          </span>
                        </td>
                        <td className="px-3 py-1.5 text-zinc-400">{r.source || "Anywhere"}</td>
                        {canOperate && (
                          <td className="px-3 py-1.5 text-right font-sans">
                            <button
                              type="button"
                              disabled={isBusy(`fw-del-${nodeId}-${r.id}-${r.port_proto}`)}
                              onClick={() => void handleDeleteFirewallRule(r.id, r.port_proto)}
                              className="rounded border border-red-500/30 bg-red-500/10 p-1 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                              title={t("common.remove")}
                            >
                              {isBusy(`fw-del-${nodeId}-${r.id}-${r.port_proto}`) ? (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              ) : (
                                <Trash2 className="h-3 w-3" />
                              )}
                            </button>
                          </td>
                        )}
                      </tr>
                    ))}
                    {firewall.rules.length === 0 && (
                      <tr>
                        <td colSpan={canOperate ? 5 : 4} className="px-3 py-8 text-center font-sans text-zinc-500">
                          {t("ops.fwEmpty")}
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </div>
      )}

      {section === "cron" && (
        <div className="space-y-3">
          <div className="rounded-lg border border-zinc-800 bg-zinc-900/40 px-3.5 py-2 text-[11px] text-zinc-400">
            {t("ops.cronPathHint")}
          </div>

          {canOperate && (
            <form
              onSubmit={(e) => void handleAddCronJob(e)}
              className="space-y-2.5 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 text-xs"
            >
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-[11px] text-zinc-400">{t("ops.cronPresets")}</span>
                {[
                  ["*/5 * * * *", "*/5m"],
                  ["0 * * * *", "Hourly"],
                  ["0 3 * * *", "03:00 Daily"],
                  ["0 4 * * 0", "Sun 04:00"],
                  ["@reboot", "@reboot"],
                ].map(([expr, label]) => (
                  <button
                    key={expr}
                    type="button"
                    onClick={() => setCronSchedule(expr)}
                    className={`rounded border px-2 py-0.5 font-mono text-[11px] transition ${
                      cronSchedule === expr
                        ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                        : "border-zinc-700 bg-zinc-950 text-zinc-300 hover:border-zinc-600"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div className="flex min-h-[36px] flex-wrap items-center gap-2">
                <input
                  required
                  value={cronSchedule}
                  onChange={(e) => setCronSchedule(e.target.value)}
                  placeholder={t("ops.cronSchedule")}
                  className="w-40 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
                />
                <input
                  required
                  value={cronCmd}
                  onChange={(e) => setCronCmd(e.target.value)}
                  placeholder={t("ops.cronCmdPlaceholder")}
                  className="min-w-[240px] flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
                />
                <button
                  type="submit"
                  disabled={isBusy(`cron-add-${nodeId}`)}
                  className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-60"
                >
                  {isBusy(`cron-add-${nodeId}`) ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plus className="h-3.5 w-3.5" />}
                  {t("ops.cronAdd")}
                </button>
              </div>
              <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-400">
                <input
                  type="checkbox"
                  checked={cronAppendLog}
                  onChange={(e) => setCronAppendLog(e.target.checked)}
                  className="accent-emerald-500"
                />
                {t("ops.cronAppendLog")}
              </label>
            </form>
          )}

          <div className="divide-y divide-zinc-800/80 rounded-lg border border-zinc-800 bg-zinc-900/40">
            {cronJobs.map((job) => (
              <div
                key={job.index}
                className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5 hover:bg-zinc-900/60"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span
                      className={`rounded border px-1.5 py-0.2 text-[10px] ${
                        job.enabled
                          ? "border-emerald-500/30 bg-emerald-500/15 text-emerald-300"
                          : "border-zinc-700 bg-zinc-800 text-zinc-400"
                      }`}
                    >
                      {job.enabled ? t("ops.cronEnabled") : t("ops.cronDisabled")}
                    </span>
                    <span className="font-mono text-xs font-semibold text-amber-300">{job.schedule}</span>
                  </div>
                  <div className="selectable mt-1 truncate font-mono text-xs text-zinc-200" title={job.command}>
                    {job.command}
                  </div>
                </div>
                {canOperate && (
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={isBusy(`cron-toggle-${nodeId}-${job.index}`)}
                      onClick={() => void handleMutateCron("toggle", job.index)}
                      className="rounded border border-zinc-700 bg-zinc-900 p-1.5 text-zinc-300 hover:bg-zinc-800 disabled:opacity-60"
                      title={job.enabled ? t("ops.cronDisabled") : t("ops.cronEnabled")}
                    >
                      {isBusy(`cron-toggle-${nodeId}-${job.index}`) ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : job.enabled ? (
                        <Pause className="h-3 w-3" />
                      ) : (
                        <Play className="h-3 w-3" />
                      )}
                    </button>
                    <button
                      type="button"
                      disabled={isBusy(`cron-delete-${nodeId}-${job.index}`)}
                      onClick={() => void handleMutateCron("delete", job.index)}
                      className="rounded border border-red-500/30 bg-red-500/10 p-1.5 text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                      title={t("common.remove")}
                    >
                      {isBusy(`cron-delete-${nodeId}-${job.index}`) ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <Trash2 className="h-3 w-3" />
                      )}
                    </button>
                  </div>
                )}
              </div>
            ))}
            {cronJobs.length === 0 && (
              <div className="px-4 py-8 text-center text-xs text-zinc-500">
                {loading || !loadedSections.cron ? t("ops.loading") : t("ops.cronEmpty")}
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
