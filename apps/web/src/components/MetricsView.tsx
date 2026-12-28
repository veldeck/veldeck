import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Box,
  CheckCircle2,
  Clock,
  Cpu,
  HardDrive,
  HardDriveDownload,
  History,
  Layers,
  Network,
  PieChart,
  RefreshCw,
  Server,
  ShieldAlert,
  ShieldCheck,
  Terminal as TerminalIcon,
  Waypoints,
  X,
} from "lucide-react";
import {
  api,
  ApiError,
  formatBytes,
  formatBytesPerSec,
  formatUptime,
  wsUrl,
  type DiskUsageItem,
  type HostMetrics,
  type HostOverview,
  type HostSystemInfo,
  type MetricsHistoryPoint,
  type MetricsHistoryRange,
  type NodeItem,
} from "../api";
import { useI18n } from "../i18n";

interface MetricsViewProps {
  node: NodeItem;
  active?: boolean;
  onOpenFilesPath?: (path: string) => void;
}

interface TelemetryPoint {
  tsMs: number;
  cpuPct: number;
  cpuIowaitPct: number;
  memPct: number;
  rxBps: number;
  txBps: number;
  diskReadBps: number;
  diskWriteBps: number;
}

interface ChartSeries {
  label: string;
  values: number[];
  stroke: string;
  fill?: string;
}

function thresholdBarColor(pct: number, normalClass: string): string {
  if (pct >= 85) return "bg-red-500";
  if (pct >= 70) return "bg-amber-500";
  return normalClass;
}

function thresholdTextColor(pct: number, normalClass = "text-zinc-100"): string {
  if (pct >= 85) return "text-red-400";
  if (pct >= 70) return "text-amber-300";
  return normalClass;
}

function formatChartTime(tsMs: number, range: MetricsHistoryRange): string {
  const d = new Date(tsMs);
  if (Number.isNaN(d.getTime())) return "--:--";
  const pad = (n: number) => String(n).padStart(2, "0");
  if (range === "7d" || range === "24h") {
    return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function formatRelativeTime(unixSecs: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSecs);
  if (diff < 60) return `${diff}s`;
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  return `${Math.floor(diff / 86400)}d`;
}

function InteractiveAreaChart({
  timestamps,
  series,
  maxValue,
  formatVal,
  range,
}: {
  timestamps: number[];
  series: ChartSeries[];
  maxValue?: number;
  formatVal: (v: number) => string;
  range: MetricsHistoryRange;
}) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const width = 420;
  const height = 104;
  const padTop = 8;
  const padBottom = 8;
  const innerH = height - padTop - padBottom;
  const len = timestamps.length;

  const peak = useMemo(() => {
    let maxFound = 0;
    for (const s of series) {
      for (const v of s.values) {
        if (v > maxFound) maxFound = v;
      }
    }
    return Math.max(maxValue ?? 0, maxFound, 1);
  }, [series, maxValue]);

  const effectiveIdx = hoverIdx !== null && hoverIdx < len ? hoverIdx : null;

  if (len < 2) {
    return (
      <div className="relative flex h-[104px] w-full items-center justify-center rounded border border-zinc-800/60 bg-zinc-950/40 text-[11px] text-zinc-600">
        <svg viewBox={`0 0 ${width} ${height}`} className="absolute inset-0 h-full w-full">
          <line
            x1={0}
            y1={height / 2}
            x2={width}
            y2={height / 2}
            stroke="#27272a"
            strokeDasharray="3 3"
            strokeWidth="1"
          />
        </svg>
        <span className="relative z-10 font-mono">...</span>
      </div>
    );
  }

  const stepX = width / Math.max(1, len - 1);
  const toY = (v: number) => {
    const norm = Math.min(1, Math.max(0, v / peak));
    return padTop + innerH - norm * innerH;
  };

  const handleMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
    const idx = Math.min(len - 1, Math.max(0, Math.round(ratio * (len - 1))));
    setHoverIdx(idx);
  };

  return (
    <div className="relative w-full">
      {effectiveIdx !== null && (
        <div className="pointer-events-none absolute top-1 right-1 z-10 flex items-center gap-2 rounded border border-zinc-700/80 bg-zinc-950/90 px-2 py-0.5 font-mono text-[10px] text-zinc-200 shadow-sm">
          <span className="text-zinc-400">{formatChartTime(timestamps[effectiveIdx], range)}</span>
          {series.map((s) => (
            <span key={s.label} className="flex items-center gap-1">
              <span
                className="inline-block h-1.5 w-1.5 rounded-full"
                style={{ backgroundColor: s.stroke }}
              />
              <span>
                {s.label} {formatVal(s.values[effectiveIdx] ?? 0)}
              </span>
            </span>
          ))}
        </div>
      )}

      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="h-[104px] w-full cursor-crosshair overflow-visible"
        onMouseMove={handleMouseMove}
        onMouseLeave={() => setHoverIdx(null)}
      >
        {[0, 0.5, 1].map((frac) => {
          const y = padTop + innerH * (1 - frac);
          return (
            <line
              key={frac}
              x1={0}
              y1={y}
              x2={width}
              y2={y}
              stroke="#27272a"
              strokeDasharray="3 3"
              strokeWidth="1"
            />
          );
        })}

        {series.map((s) => {
          const pts = s.values.map((v, i) => `${(i * stepX).toFixed(1)},${toY(v).toFixed(1)}`);
          const linePath = `M ${pts.join(" L ")}`;
          const areaPath = `${linePath} L ${width},${height - padBottom} L 0,${height - padBottom} Z`;
          return (
            <g key={s.label}>
              {s.fill && <path d={areaPath} fill={s.fill} />}
              <path
                d={linePath}
                fill="none"
                stroke={s.stroke}
                strokeWidth="1.75"
                strokeLinejoin="round"
              />
            </g>
          );
        })}

        {effectiveIdx !== null && (
          <g>
            <line
              x1={effectiveIdx * stepX}
              y1={padTop}
              x2={effectiveIdx * stepX}
              y2={height - padBottom}
              stroke="#52525b"
              strokeWidth="1"
            />
            {series.map((s) => (
              <circle
                key={s.label}
                cx={effectiveIdx * stepX}
                cy={toY(s.values[effectiveIdx] ?? 0)}
                r={3}
                fill={s.stroke}
                stroke="#09090b"
                strokeWidth={1.2}
              />
            ))}
          </g>
        )}
      </svg>

      <div className="mt-0.5 flex justify-between font-mono text-[10px] text-zinc-600">
        <span>{formatChartTime(timestamps[0], range)}</span>
        <span>
          {formatVal(peak)} max · {formatChartTime(timestamps[len - 1], range)}
        </span>
      </div>
    </div>
  );
}

export function MetricsView({ node, active = true, onOpenFilesPath }: MetricsViewProps) {
  const { t } = useI18n();
  const [metrics, setMetrics] = useState<HostMetrics | null>(null);
  const [sysInfo, setSysInfo] = useState<HostSystemInfo | null>(null);
  const [overview, setOverview] = useState<HostOverview | null>(null);
  const [overviewLoading, setOverviewLoading] = useState(false);

  const [liveSeries, setLiveSeries] = useState<TelemetryPoint[]>([]);
  const [timeRange, setTimeRange] = useState<MetricsHistoryRange>("live");
  const [dbHistory, setDbHistory] = useState<MetricsHistoryPoint[]>([]);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [streamState, setStreamState] = useState<"connecting" | "live" | "offline">("connecting");

  const [topKind, setTopKind] = useState<"processes" | "containers">("processes");
  const [topSort, setTopSort] = useState<"cpu" | "mem">("cpu");

  const prevCountersRef = useRef<{
    ts: number;
    rx: number;
    tx: number;
    diskR: number;
    diskW: number;
  } | null>(null);

  const [diskScanMount, setDiskScanMount] = useState<string | null>(null);
  const [diskScanLoading, setDiskScanLoading] = useState(false);
  const [diskScanItems, setDiskScanItems] = useState<DiskUsageItem[]>([]);
  const [diskScanError, setDiskScanError] = useState<string | null>(null);

  const pushSample = useCallback((snap: HostMetrics) => {
    setMetrics(snap);
    let rxBps = 0;
    let txBps = 0;
    let diskReadBps = 0;
    let diskWriteBps = 0;
    const snapDiskR = snap.disk_read_bytes ?? 0;
    const snapDiskW = snap.disk_write_bytes ?? 0;
    const prev = prevCountersRef.current;

    if (prev && snap.timestamp_unix_ms > prev.ts) {
      const dtSec = (snap.timestamp_unix_ms - prev.ts) / 1000;
      if (dtSec > 0) {
        rxBps = snap.net_rx_bytes >= prev.rx ? (snap.net_rx_bytes - prev.rx) / dtSec : 0;
        txBps = snap.net_tx_bytes >= prev.tx ? (snap.net_tx_bytes - prev.tx) / dtSec : 0;
        diskReadBps = snapDiskR >= prev.diskR ? (snapDiskR - prev.diskR) / dtSec : 0;
        diskWriteBps = snapDiskW >= prev.diskW ? (snapDiskW - prev.diskW) / dtSec : 0;
      }
    }
    prevCountersRef.current = {
      ts: snap.timestamp_unix_ms,
      rx: snap.net_rx_bytes,
      tx: snap.net_tx_bytes,
      diskR: snapDiskR,
      diskW: snapDiskW,
    };

    const memPct =
      snap.memory_total_bytes > 0
        ? (snap.memory_used_bytes / snap.memory_total_bytes) * 100
        : 0;

    setLiveSeries((prevHist) => [
      ...prevHist.slice(-59),
      {
        tsMs: snap.timestamp_unix_ms,
        cpuPct: snap.cpu_usage_percent,
        cpuIowaitPct: snap.cpu_iowait_percent ?? 0,
        memPct,
        rxBps,
        txBps,
        diskReadBps,
        diskWriteBps,
      },
    ]);
  }, []);

  const fetchOverview = useCallback(async () => {
    if (node.status !== "online") return;
    setOverviewLoading(true);
    try {
      const ov = await api.hostOverview(node.id);
      setOverview(ov);
    } catch {
      // Keep previous overview snapshot on transient failure
    } finally {
      setOverviewLoading(false);
    }
  }, [node.id, node.status]);

  useEffect(() => {
    setMetrics(null);
    setSysInfo(null);
    setOverview(null);
    setLiveSeries([]);
    setDbHistory([]);
    setTimeRange("live");
    setDiskScanMount(null);
    setDiskScanItems([]);
    setDiskScanError(null);
    prevCountersRef.current = null;

    if (node.status !== "online") {
      setStreamState("offline");
      return;
    }

    setStreamState("connecting");
    if (node.transport_mode === "ssh") {
      void api
        .systemInfo(node.id)
        .then((info) => setSysInfo(info))
        .catch(() => {});
    }

    void api
      .nodeMetrics(node.id)
      .then((snap) => pushSample(snap))
      .catch(() => {});

    const ws = new WebSocket(
      wsUrl(`/api/v1/nodes/${encodeURIComponent(node.id)}/metrics/stream?interval_ms=2000`),
    );

    ws.onopen = () => setStreamState("live");
    ws.onmessage = (evt) => {
      try {
        pushSample(JSON.parse(evt.data) as HostMetrics);
      } catch {
        // ignore malformed frames
      }
    };
    ws.onclose = () => setStreamState("offline");
    ws.onerror = () => setStreamState("offline");

    return () => ws.close();
  }, [node.id, node.status, node.transport_mode, pushSample]);

  useEffect(() => {
    if (!active || node.status !== "online") return;
    void fetchOverview();
    const timer = window.setInterval(() => {
      void fetchOverview();
    }, 10_000);
    return () => window.clearInterval(timer);
  }, [active, node.status, fetchOverview]);

  const loadDbHistory = useCallback(
    async (range: Exclude<MetricsHistoryRange, "live">) => {
      setHistoryLoading(true);
      try {
        const res = await api.metricsHistory(node.id, range);
        setDbHistory(res.items);
      } catch {
        setDbHistory([]);
      } finally {
        setHistoryLoading(false);
      }
    },
    [node.id],
  );

  useEffect(() => {
    if (timeRange === "live") return;
    void loadDbHistory(timeRange);
    if (!active || node.status !== "online") return;
    const timer = window.setInterval(() => {
      void loadDbHistory(timeRange);
    }, 15_000);
    return () => window.clearInterval(timer);
  }, [timeRange, active, node.status, loadDbHistory]);

  const analyzeMount = async (mountPoint: string) => {
    setDiskScanMount(mountPoint);
    setDiskScanLoading(true);
    setDiskScanError(null);
    try {
      const res = await api.diskUsage(node.id, mountPoint);
      setDiskScanItems(res.items);
    } catch (err) {
      setDiskScanError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
      setDiskScanItems([]);
    } finally {
      setDiskScanLoading(false);
    }
  };

  const activeSeries: TelemetryPoint[] = useMemo(() => {
    if (timeRange === "live") return liveSeries;
    return dbHistory.map((p) => ({
      tsMs: p.ts_ms,
      cpuPct: p.cpu_pct,
      cpuIowaitPct: p.cpu_iowait_pct,
      memPct: p.mem_pct,
      rxBps: p.net_rx_bps,
      txBps: p.net_tx_bps,
      diskReadBps: p.disk_read_bps,
      diskWriteBps: p.disk_write_bps,
    }));
  }, [timeRange, liveSeries, dbHistory]);

  const timestamps = useMemo(() => activeSeries.map((p) => p.tsMs), [activeSeries]);

  const memTotal = metrics?.memory_total_bytes ?? 0;
  const memUsed = metrics?.memory_used_bytes ?? 0;
  const memCached = metrics?.memory_cached_bytes ?? 0;
  const memAvail = metrics?.memory_available_bytes ?? Math.max(0, memTotal - memUsed);
  const memPct = memTotal > 0 ? Math.round((memUsed / memTotal) * 100) : 0;
  const memUsedBarPct = memTotal > 0 ? Math.min(100, (memUsed / memTotal) * 100) : 0;
  const memCachedBarPct =
    memTotal > 0 ? Math.min(100 - memUsedBarPct, (memCached / memTotal) * 100) : 0;

  const cpuUserPct = metrics?.cpu_user_percent ?? 0;
  const cpuSysPct = metrics?.cpu_sys_percent ?? 0;
  const cpuIowaitPct = metrics?.cpu_iowait_percent ?? 0;

  const latestLive = liveSeries[liveSeries.length - 1];
  const cores = Math.max(1, sysInfo?.cpu_cores ?? 1);
  const loadRatio = metrics ? metrics.load_avg_1m / cores : 0;
  const loadStatus =
    loadRatio >= 2.0
      ? { label: t("metrics.loadOverload"), cls: "bg-red-500/15 text-red-300 border-red-500/30" }
      : loadRatio >= 1.2
        ? {
            label: t("metrics.loadElevated"),
            cls: "bg-amber-500/15 text-amber-300 border-amber-500/30",
          }
        : loadRatio >= 0.7
          ? { label: t("metrics.loadNormal"), cls: "bg-sky-500/15 text-sky-300 border-sky-500/30" }
          : {
              label: t("metrics.loadSmooth"),
              cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
            };

  const maxDiskPct = metrics?.disks.reduce(
    (acc, d) =>
      Math.max(
        acc,
        d.total_bytes > 0 ? (d.used_bytes / d.total_bytes) * 100 : 0,
        d.inode_used_percent ?? 0,
      ),
    0,
  ) ?? 0;
  const highResourceAlert =
    Boolean(metrics && (metrics.cpu_usage_percent >= 85 || memPct >= 85 || maxDiskPct >= 85));

  const sortedTopProcesses = useMemo(() => {
    if (!overview) return [];
    return topSort === "cpu" ? overview.top_processes_cpu : overview.top_processes_mem;
  }, [overview, topSort]);

  const sortedTopContainers = useMemo(() => {
    if (!overview) return [];
    const copy = [...overview.top_containers];
    copy.sort((a, b) =>
      topSort === "cpu" ? b.cpu_percent - a.cpu_percent : b.mem_percent - a.mem_percent,
    );
    return copy.slice(0, 5);
  }, [overview, topSort]);

  const maxScanBytes = Math.max(1, ...diskScanItems.map((i) => i.size_bytes));
  const hasAnyAnomaly =
    Boolean(overview && (overview.systemd_failed > 0 || overview.containers_unhealthy > 0)) ||
    highResourceAlert;

  return (
    <div className="space-y-4">
      {/* Layer 1: Host Identity, Hardware Info & Health Diagnostic Signals */}
      <div className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-base font-semibold text-zinc-100">{node.name}</h2>
              <span
                className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                  node.status === "online"
                    ? "bg-emerald-500/15 text-emerald-300"
                    : "bg-zinc-800 text-zinc-400"
                }`}
              >
                {node.status === "online" ? t("common.online") : t("common.offline")}
              </span>
              <span className="rounded bg-zinc-800 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                {node.transport_mode} · {node.capability_mode}
              </span>
              {node.tags.map((tag) => (
                <span
                  key={tag}
                  className="rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 font-mono text-[10px] text-sky-300"
                >
                  {tag}
                </span>
              ))}
            </div>
            <p className="mt-1 font-mono text-xs text-zinc-400">
              {node.ssh_host
                ? `${node.ssh_user}@${node.ssh_host}:${node.ssh_port ?? 22}`
                : (node.os_info ?? t("metrics.hostFallback"))}
              {node.agent_version ? ` · agent v${node.agent_version}` : ""}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {/* Health Signals */}
            {overview && (
              <div className="flex flex-wrap items-center gap-1.5">
                {!hasAnyAnomaly ? (
                  <span className="flex items-center gap-1 rounded-full border border-emerald-500/30 bg-emerald-500/10 px-2.5 py-0.5 text-[11px] font-medium text-emerald-300">
                    <CheckCircle2 className="h-3 w-3" />
                    {t("metrics.healthOk")}
                  </span>
                ) : (
                  <>
                    {overview.systemd_failed > 0 && (
                      <span
                        title={overview.failed_units.join(", ")}
                        className="flex items-center gap-1 rounded-full border border-red-500/40 bg-red-500/15 px-2.5 py-0.5 text-[11px] font-medium text-red-300"
                      >
                        <AlertTriangle className="h-3 w-3" />
                        {t("metrics.healthFailedUnits", { count: overview.systemd_failed })}
                      </span>
                    )}
                    {overview.containers_unhealthy > 0 && (
                      <span className="flex items-center gap-1 rounded-full border border-red-500/40 bg-red-500/15 px-2.5 py-0.5 text-[11px] font-medium text-red-300">
                        <AlertTriangle className="h-3 w-3" />
                        {t("metrics.healthUnhealthyContainers", {
                          count: overview.containers_unhealthy,
                        })}
                      </span>
                    )}
                    {highResourceAlert && (
                      <span className="flex items-center gap-1 rounded-full border border-amber-500/40 bg-amber-500/15 px-2.5 py-0.5 text-[11px] font-medium text-amber-300">
                        <AlertTriangle className="h-3 w-3" />
                        {t("metrics.healthHighResource")}
                      </span>
                    )}
                  </>
                )}

                {overview.containers_stopped > 0 && (
                  <span className="rounded-full border border-zinc-700 bg-zinc-800/80 px-2 py-0.5 text-[11px] text-zinc-300">
                    {t("metrics.healthStoppedContainers", { count: overview.containers_stopped })}
                  </span>
                )}

                <span
                  className={`flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] ${
                    overview.firewall_active
                      ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300"
                      : "border-amber-500/30 bg-amber-500/10 text-amber-300"
                  }`}
                >
                  {overview.firewall_active ? (
                    <ShieldCheck className="h-3 w-3" />
                  ) : (
                    <ShieldAlert className="h-3 w-3" />
                  )}
                  {overview.firewall_active
                    ? t("metrics.healthFirewallOn", { backend: overview.firewall_backend })
                    : t("metrics.healthFirewallOff")}
                </span>
              </div>
            )}

            <span className="flex items-center gap-1.5 rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs text-zinc-400">
              <Activity
                className={`h-3.5 w-3.5 ${streamState === "live" ? "text-emerald-400" : "text-zinc-600"}`}
              />
              {streamState === "live"
                ? t("common.liveStream")
                : streamState === "connecting"
                  ? t("common.connecting")
                  : t("common.offline")}
            </span>

            {node.status === "online" && (
              <button
                type="button"
                disabled={overviewLoading}
                onClick={() => {
                  void fetchOverview();
                  if (timeRange !== "live") {
                    void loadDbHistory(timeRange);
                  }
                }}
                title={t("metrics.refreshOverview")}
                className="flex items-center gap-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-1 text-xs text-zinc-300 transition hover:border-zinc-700 hover:text-zinc-100 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${overviewLoading ? "animate-spin" : ""}`} />
              </button>
            )}
          </div>
        </div>

        {(sysInfo || metrics) && (
          <div className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1.5 border-t border-zinc-800/80 pt-2.5 text-xs text-zinc-300">
            {sysInfo && (
              <>
                <span className="flex items-center gap-1.5 font-medium text-zinc-100">
                  <Server className="h-3.5 w-3.5 text-emerald-400" />
                  {sysInfo.hostname}
                </span>
                <span className="text-zinc-400">{sysInfo.os_name}</span>
                {sysInfo.kernel && (
                  <span className="font-mono text-[11px] text-zinc-400">
                    {sysInfo.kernel} ({sysInfo.arch || "linux"})
                  </span>
                )}
                <span className="text-zinc-400">
                  {t("metrics.sysCores", { cores: sysInfo.cpu_cores })}
                  {sysInfo.cpu_model ? ` · ${sysInfo.cpu_model}` : ""}
                </span>
                {sysInfo.primary_ip && (
                  <span className="font-mono text-[11px] text-zinc-400">
                    IP {sysInfo.primary_ip}
                  </span>
                )}
              </>
            )}
            {metrics && (
              <span className="ml-auto flex items-center gap-1 font-mono text-[11px] text-zinc-400">
                <Clock className="h-3 w-3 text-zinc-500" />
                {t("metrics.uptime", { uptime: formatUptime(metrics.uptime_secs) })}
              </span>
            )}
          </div>
        )}
      </div>

      {/* Layer 2: Workload Asset Summary Cards */}
      {node.status === "online" && (
        <div className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetContainers")}</span>
              <Box className="h-3.5 w-3.5 text-emerald-400" />
            </div>
            <div className="mt-1 font-mono text-lg font-semibold text-zinc-100">
              {overview ? (overview.docker_available ? overview.containers_running : "—") : "…"}
              {overview?.docker_available && (
                <span className="ml-1 text-xs font-normal text-zinc-500">
                  / {overview.containers_total}
                </span>
              )}
            </div>
            <div className="mt-0.5 text-[11px] text-zinc-500">
              {overview
                ? overview.docker_available
                  ? t("metrics.assetContainersSub", {
                      running: overview.containers_running,
                      total: overview.containers_total,
                    })
                  : t("metrics.assetDockerUnavailable")
                : "…"}
            </div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetImages")}</span>
              <Layers className="h-3.5 w-3.5 text-sky-400" />
            </div>
            <div className="mt-1 font-mono text-lg font-semibold text-zinc-100">
              {overview ? (overview.docker_available ? overview.images_total : "—") : "…"}
            </div>
            <div className="mt-0.5 font-mono text-[11px] text-zinc-500">
              {overview?.docker_available ? formatBytes(overview.images_total_bytes) : "—"}
            </div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetServices")}</span>
              <Activity
                className={`h-3.5 w-3.5 ${
                  overview && overview.systemd_failed > 0 ? "text-red-400" : "text-emerald-400"
                }`}
              />
            </div>
            <div className="mt-1 flex items-baseline gap-1.5 font-mono text-lg font-semibold text-zinc-100">
              <span>{overview ? overview.systemd_active : "…"}</span>
              {overview && overview.systemd_failed > 0 && (
                <span className="rounded bg-red-500/20 px-1.5 py-0.5 text-[10px] font-medium text-red-300">
                  {overview.systemd_failed} failed
                </span>
              )}
            </div>
            <div className="mt-0.5 text-[11px] text-zinc-500">
              {overview
                ? t("metrics.assetServicesSub", {
                    active: overview.systemd_active,
                    failed: overview.systemd_failed,
                  })
                : "…"}
            </div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetPorts")}</span>
              <Waypoints className="h-3.5 w-3.5 text-violet-400" />
            </div>
            <div className="mt-1 font-mono text-lg font-semibold text-zinc-100">
              {overview ? overview.ports_public : "…"}
              {overview && (
                <span className="ml-1 text-xs font-normal text-zinc-500">
                  / {overview.ports_total}
                </span>
              )}
            </div>
            <div className="mt-0.5 text-[11px] text-zinc-500">
              {overview
                ? t("metrics.assetPortsSub", {
                    public: overview.ports_public,
                    total: overview.ports_total,
                  })
                : "…"}
            </div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetCron")}</span>
              <Clock className="h-3.5 w-3.5 text-amber-400" />
            </div>
            <div className="mt-1 font-mono text-lg font-semibold text-zinc-100">
              {overview ? overview.cron_total : "…"}
            </div>
            <div className="mt-0.5 text-[11px] text-zinc-500">{t("metrics.assetCronSub")}</div>
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 px-3.5 py-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>{t("metrics.assetLoad")}</span>
              <span
                className={`rounded border px-1.5 py-0.2 text-[10px] font-medium ${loadStatus.cls}`}
              >
                {metrics ? loadStatus.label : "…"}
              </span>
            </div>
            <div className="mt-1 font-mono text-lg font-semibold text-zinc-100">
              {metrics ? metrics.load_avg_1m.toFixed(2) : "…"}
              <span className="ml-1 text-xs font-normal text-zinc-500">/ {cores}c</span>
            </div>
            <div className="mt-0.5 font-mono text-[11px] text-zinc-500">
              {metrics
                ? `${metrics.load_avg_1m.toFixed(2)} · ${metrics.load_avg_5m.toFixed(2)} · ${metrics.load_avg_15m.toFixed(2)}`
                : "…"}
            </div>
          </div>
        </div>
      )}

      {!metrics ? (
        <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-500">
          {node.status === "online" ? t("metrics.waiting") : t("metrics.nodeOffline")}
        </div>
      ) : (
        <>
          {/* Layer 3: 2x2 Telemetry Charts + Historical Time-Range Selector */}
          <div className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="inline-flex items-center rounded-lg border border-zinc-800 bg-zinc-900/70 p-0.5 text-xs">
                {(["live", "1h", "6h", "24h", "7d"] as MetricsHistoryRange[]).map((r) => (
                  <button
                    key={r}
                    type="button"
                    onClick={() => setTimeRange(r)}
                    className={`rounded-md px-2.5 py-1 font-mono text-[11px] transition ${
                      timeRange === r
                        ? "bg-emerald-500/20 font-medium text-emerald-300"
                        : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {r === "live" ? t("metrics.rangeLive") : r}
                  </button>
                ))}
              </div>

              {timeRange !== "live" && (
                <div className="flex items-center gap-1.5 text-[11px] text-zinc-500">
                  <History className="h-3.5 w-3.5 text-zinc-500" />
                  {historyLoading ? (
                    <span>{t("common.loading")}</span>
                  ) : (
                    <span>{t("metrics.historyHint")}</span>
                  )}
                </div>
              )}
            </div>

            <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
              {/* CPU & Load */}
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                <div className="flex items-center justify-between text-xs text-zinc-400">
                  <span className="flex items-center gap-1.5 font-medium text-zinc-200">
                    <Cpu className="h-3.5 w-3.5 text-emerald-400" />
                    {t("metrics.cpuLoad")}
                  </span>
                  <span className={`font-mono text-sm font-semibold ${thresholdTextColor(metrics.cpu_usage_percent)}`}>
                    {metrics.cpu_usage_percent.toFixed(1)}%
                  </span>
                </div>
                <div className="mt-2.5">
                  <InteractiveAreaChart
                    timestamps={timestamps}
                    maxValue={100}
                    range={timeRange}
                    formatVal={(v) => `${v.toFixed(1)}%`}
                    series={[
                      {
                        label: "CPU",
                        values: activeSeries.map((p) => p.cpuPct),
                        stroke:
                          metrics.cpu_usage_percent >= 85
                            ? "#ef4444"
                            : metrics.cpu_usage_percent >= 70
                              ? "#f59e0b"
                              : "#10b981",
                        fill:
                          metrics.cpu_usage_percent >= 85
                            ? "rgba(239, 68, 68, 0.14)"
                            : metrics.cpu_usage_percent >= 70
                              ? "rgba(245, 158, 11, 0.14)"
                              : "rgba(16, 185, 129, 0.14)",
                      },
                      {
                        label: "IOWait",
                        values: activeSeries.map((p) => p.cpuIowaitPct),
                        stroke: "#f43f5e",
                      },
                    ]}
                  />
                </div>
                <div className="mt-2 flex h-1.5 overflow-hidden rounded-full bg-zinc-800">
                  <div
                    className="h-full bg-emerald-500 transition-all"
                    style={{ width: `${Math.min(100, cpuUserPct)}%` }}
                  />
                  <div
                    className="h-full bg-amber-400 transition-all"
                    style={{ width: `${Math.min(100 - cpuUserPct, cpuSysPct)}%` }}
                  />
                  <div
                    className="h-full bg-rose-500 transition-all"
                    style={{
                      width: `${Math.min(Math.max(0, 100 - cpuUserPct - cpuSysPct), cpuIowaitPct)}%`,
                    }}
                  />
                </div>
                <div className="mt-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-zinc-400">
                  <span>
                    {t("metrics.cpuBreakdown", {
                      user: cpuUserPct.toFixed(1),
                      sys: cpuSysPct.toFixed(1),
                      iowait: cpuIowaitPct.toFixed(1),
                    })}
                  </span>
                  <span>
                    {t("metrics.load")}: {metrics.load_avg_1m.toFixed(2)} /{" "}
                    {metrics.load_avg_5m.toFixed(2)} / {metrics.load_avg_15m.toFixed(2)}
                  </span>
                </div>
              </div>

              {/* Memory & Swap */}
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                <div className="flex items-center justify-between text-xs text-zinc-400">
                  <span className="font-medium text-zinc-200">{t("metrics.memory")}</span>
                  <span className={`font-mono text-sm font-semibold ${thresholdTextColor(memPct)}`}>
                    {memPct}%
                  </span>
                </div>
                <div className="mt-2.5">
                  <InteractiveAreaChart
                    timestamps={timestamps}
                    maxValue={100}
                    range={timeRange}
                    formatVal={(v) => `${v.toFixed(1)}%`}
                    series={[
                      {
                        label: "MEM",
                        values: activeSeries.map((p) => p.memPct),
                        stroke: memPct >= 85 ? "#ef4444" : memPct >= 70 ? "#f59e0b" : "#0ea5e9",
                        fill:
                          memPct >= 85
                            ? "rgba(239, 68, 68, 0.14)"
                            : memPct >= 70
                              ? "rgba(245, 158, 11, 0.14)"
                              : "rgba(14, 165, 233, 0.14)",
                      },
                    ]}
                  />
                </div>
                <div className="mt-2 flex h-1.5 overflow-hidden rounded-full bg-zinc-800">
                  <div
                    className={`h-full transition-all ${thresholdBarColor(memPct, "bg-sky-500")}`}
                    style={{ width: `${memUsedBarPct}%` }}
                  />
                  <div
                    className="h-full bg-violet-400/70 transition-all"
                    style={{ width: `${memCachedBarPct}%` }}
                  />
                </div>
                <div className="mt-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-zinc-400">
                  <span>
                    {t("metrics.memUsedLabel", { used: formatBytes(memUsed) })} ·{" "}
                    {t("metrics.memCachedLabel", { cached: formatBytes(memCached) })} ·{" "}
                    {t("metrics.memAvailLabel", { avail: formatBytes(memAvail) })}
                  </span>
                  <span>
                    Swap: {formatBytes(metrics.swap_used_bytes)} /{" "}
                    {formatBytes(metrics.swap_total_bytes)}
                  </span>
                </div>
              </div>

              {/* Disk I/O */}
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                <div className="flex items-center justify-between text-xs text-zinc-400">
                  <span className="flex items-center gap-1.5 font-medium text-zinc-200">
                    <HardDriveDownload className="h-3.5 w-3.5 text-amber-400" />
                    {t("metrics.diskIo")}
                  </span>
                  <span className="font-mono text-[11px] text-zinc-300">
                    <span className="text-emerald-300">
                      {t("metrics.diskIoRead", {
                        rate: formatBytesPerSec(latestLive?.diskReadBps ?? 0),
                      })}
                    </span>
                    {" · "}
                    <span className="text-amber-300">
                      {t("metrics.diskIoWrite", {
                        rate: formatBytesPerSec(latestLive?.diskWriteBps ?? 0),
                      })}
                    </span>
                  </span>
                </div>
                <div className="mt-2.5">
                  <InteractiveAreaChart
                    timestamps={timestamps}
                    range={timeRange}
                    formatVal={formatBytesPerSec}
                    series={[
                      {
                        label: "Read",
                        values: activeSeries.map((p) => p.diskReadBps),
                        stroke: "#10b981",
                        fill: "rgba(16, 185, 129, 0.12)",
                      },
                      {
                        label: "Write",
                        values: activeSeries.map((p) => p.diskWriteBps),
                        stroke: "#f59e0b",
                        fill: "rgba(245, 158, 11, 0.10)",
                      },
                    ]}
                  />
                </div>
                <div className="mt-2 flex items-center justify-between font-mono text-[11px] text-zinc-400">
                  <span>
                    {t("metrics.diskIoTotals", {
                      read: formatBytes(metrics.disk_read_bytes ?? 0),
                      write: formatBytes(metrics.disk_write_bytes ?? 0),
                    })}
                  </span>
                </div>
              </div>

              {/* Network Throughput */}
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                <div className="flex items-center justify-between text-xs text-zinc-400">
                  <span className="flex items-center gap-1.5 font-medium text-zinc-200">
                    <Network className="h-3.5 w-3.5 text-violet-400" />
                    {t("metrics.networkTotals")}
                  </span>
                  <span className="font-mono text-[11px] text-zinc-300">
                    <span className="text-violet-300">
                      ↓ {formatBytesPerSec(latestLive?.rxBps ?? 0)}
                    </span>
                    {" · "}
                    <span className="text-cyan-300">
                      ↑ {formatBytesPerSec(latestLive?.txBps ?? 0)}
                    </span>
                  </span>
                </div>
                <div className="mt-2.5">
                  <InteractiveAreaChart
                    timestamps={timestamps}
                    range={timeRange}
                    formatVal={formatBytesPerSec}
                    series={[
                      {
                        label: "RX",
                        values: activeSeries.map((p) => p.rxBps),
                        stroke: "#8b5cf6",
                        fill: "rgba(139, 92, 246, 0.14)",
                      },
                      {
                        label: "TX",
                        values: activeSeries.map((p) => p.txBps),
                        stroke: "#06b6d4",
                        fill: "rgba(6, 182, 212, 0.10)",
                      },
                    ]}
                  />
                </div>
                <div className="mt-2 flex items-center justify-between font-mono text-[11px] text-zinc-400">
                  <span>
                    {t("metrics.netTotalsLine", {
                      rx: formatBytes(metrics.net_rx_bytes),
                      tx: formatBytes(metrics.net_tx_bytes),
                    })}
                  </span>
                  <span>
                    {t("metrics.tcpEstablished", { count: metrics.tcp_established ?? 0 })}
                  </span>
                </div>
              </div>
            </div>
          </div>

          {/* Layer 4: Top Resource Consumers (Left 7 cols) & Filesystems + Recent Activity (Right 5 cols) */}
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
            {/* Left: Top 5 Resource Consumers */}
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4 lg:col-span-7">
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <h3 className="flex items-center gap-1.5 text-xs font-medium text-zinc-200">
                  <TerminalIcon className="h-3.5 w-3.5 text-emerald-400" />
                  {t("metrics.topConsumersTitle")}
                </h3>

                <div className="flex flex-wrap items-center gap-2">
                  <div className="inline-flex rounded border border-zinc-800 bg-zinc-950 p-0.5 text-[11px]">
                    <button
                      type="button"
                      onClick={() => setTopKind("processes")}
                      className={`rounded px-2 py-0.5 transition ${
                        topKind === "processes"
                          ? "bg-zinc-800 font-medium text-zinc-100"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {t("metrics.topTabProcesses")}
                    </button>
                    <button
                      type="button"
                      onClick={() => setTopKind("containers")}
                      className={`rounded px-2 py-0.5 transition ${
                        topKind === "containers"
                          ? "bg-zinc-800 font-medium text-zinc-100"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {t("metrics.topTabContainers")}
                    </button>
                  </div>

                  <div className="inline-flex rounded border border-zinc-800 bg-zinc-950 p-0.5 text-[11px]">
                    <button
                      type="button"
                      onClick={() => setTopSort("cpu")}
                      className={`rounded px-2 py-0.5 transition ${
                        topSort === "cpu"
                          ? "bg-emerald-500/20 font-medium text-emerald-300"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {t("metrics.sortByCpu")}
                    </button>
                    <button
                      type="button"
                      onClick={() => setTopSort("mem")}
                      className={`rounded px-2 py-0.5 transition ${
                        topSort === "mem"
                          ? "bg-sky-500/20 font-medium text-sky-300"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {t("metrics.sortByMem")}
                    </button>
                  </div>
                </div>
              </div>

              {topKind === "processes" ? (
                sortedTopProcesses.length === 0 ? (
                  <div className="py-8 text-center text-xs text-zinc-500">
                    {t("metrics.topEmptyProcesses")}
                  </div>
                ) : (
                  <div className="overflow-x-auto">
                    <table className="w-full text-left text-xs">
                      <thead className="border-b border-zinc-800 text-[11px] text-zinc-500">
                        <tr>
                          <th className="py-1.5 pr-2 font-medium">PID</th>
                          <th className="py-1.5 pr-2 font-medium">{t("ops.procColUser")}</th>
                          <th className="py-1.5 pr-3 font-medium">{t("ops.procColCmd")}</th>
                          <th className="py-1.5 pr-3 text-right font-medium whitespace-nowrap">
                            CPU%
                          </th>
                          <th className="py-1.5 text-right font-medium whitespace-nowrap">MEM</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-zinc-800/70 font-mono text-[11px]">
                        {sortedTopProcesses.map((p) => {
                          const barPct =
                            topSort === "cpu"
                              ? Math.min(100, p.cpu_percent)
                              : Math.min(100, p.mem_percent);
                          return (
                            <tr key={p.pid} className="hover:bg-zinc-900/60">
                              <td className="py-2 pr-2 text-zinc-400 whitespace-nowrap">{p.pid}</td>
                              <td className="py-2 pr-2 text-zinc-400 whitespace-nowrap">
                                {p.user}
                              </td>
                              <td className="max-w-[240px] py-2 pr-3 text-zinc-200">
                                <div className="truncate" title={p.command}>
                                  {p.command}
                                </div>
                                <div className="mt-1 h-1 overflow-hidden rounded-full bg-zinc-800">
                                  <div
                                    className={`h-full ${
                                      topSort === "cpu" ? "bg-emerald-500/80" : "bg-sky-500/80"
                                    }`}
                                    style={{ width: `${Math.max(2, barPct)}%` }}
                                  />
                                </div>
                              </td>
                              <td className="py-2 pr-3 text-right text-emerald-300 whitespace-nowrap">
                                {p.cpu_percent.toFixed(1)}%
                              </td>
                              <td className="py-2 text-right text-sky-300 whitespace-nowrap">
                                {p.mem_percent.toFixed(1)}% ({formatBytes(p.rss_bytes)})
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                )
              ) : sortedTopContainers.length === 0 ? (
                <div className="py-8 text-center text-xs text-zinc-500">
                  {t("metrics.topEmptyContainers")}
                </div>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full text-left text-xs">
                    <thead className="border-b border-zinc-800 text-[11px] text-zinc-500">
                      <tr>
                        <th className="py-1.5 pr-2 font-medium">{t("ops.dockerColName")}</th>
                        <th className="py-1.5 pr-2 font-medium">{t("ops.dockerColImage")}</th>
                        <th className="py-1.5 pr-3 text-right font-medium whitespace-nowrap">
                          CPU%
                        </th>
                        <th className="py-1.5 text-right font-medium whitespace-nowrap">
                          {t("ops.dockerColMem")}
                        </th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-zinc-800/70 font-mono text-[11px]">
                      {sortedTopContainers.map((c) => {
                        const barPct =
                          topSort === "cpu"
                            ? Math.min(100, c.cpu_percent)
                            : Math.min(100, c.mem_percent);
                        return (
                          <tr key={c.id} className="hover:bg-zinc-900/60">
                            <td className="py-2 pr-2 font-medium text-zinc-100 whitespace-nowrap">
                              {c.name}
                            </td>
                            <td className="max-w-[210px] py-2 pr-3 text-zinc-400">
                              <div className="truncate" title={c.image}>
                                {c.image}
                              </div>
                              <div className="mt-1 h-1 overflow-hidden rounded-full bg-zinc-800">
                                <div
                                  className={`h-full ${
                                    topSort === "cpu" ? "bg-emerald-500/80" : "bg-sky-500/80"
                                  }`}
                                  style={{ width: `${Math.max(2, barPct)}%` }}
                                />
                              </div>
                            </td>
                            <td className="py-2 pr-3 text-right text-emerald-300 whitespace-nowrap">
                              {c.cpu_percent.toFixed(2)}%
                            </td>
                            <td className="py-2 text-right text-sky-300 whitespace-nowrap">
                              {c.mem_usage}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </div>

            {/* Right: Filesystems + Recent Host Activity */}
            <div className="space-y-4 lg:col-span-5">
              {metrics.disks.length > 0 && (
                <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                  <h3 className="mb-3 flex items-center gap-1.5 text-xs font-medium text-zinc-200">
                    <HardDrive className="h-3.5 w-3.5 text-amber-400" />
                    {t("metrics.filesystems")}
                  </h3>
                  <div className="space-y-3">
                    {metrics.disks.map((d) => {
                      const pct =
                        d.total_bytes > 0 ? Math.round((d.used_bytes / d.total_bytes) * 100) : 0;
                      const inodePct = Math.round(d.inode_used_percent ?? 0);
                      return (
                        <div key={d.mount_point} className="space-y-1.5">
                          <div className="flex items-center justify-between gap-2">
                            <button
                              type="button"
                              onClick={() => onOpenFilesPath?.(d.mount_point)}
                              className="flex flex-1 items-center justify-between gap-2 rounded px-1 py-0.5 text-left font-mono text-xs transition hover:bg-zinc-800/50"
                            >
                              <span className="truncate text-zinc-200 hover:text-emerald-300">
                                {d.mount_point}
                              </span>
                              <span className="flex items-center gap-2 text-zinc-400 whitespace-nowrap">
                                <span>
                                  {formatBytes(d.used_bytes)} / {formatBytes(d.total_bytes)} ({pct}
                                  %)
                                </span>
                                {(d.inode_total ?? 0) > 0 && (
                                  <span
                                    className={`rounded px-1.5 py-0.2 text-[10px] ${
                                      inodePct >= 85
                                        ? "bg-red-500/20 text-red-300"
                                        : inodePct >= 70
                                          ? "bg-amber-500/20 text-amber-300"
                                          : "bg-zinc-800 text-zinc-400"
                                    }`}
                                  >
                                    {t("metrics.inodeLabel", { pct: inodePct })}
                                  </span>
                                )}
                              </span>
                            </button>
                            {node.transport_mode === "ssh" && (
                              <button
                                type="button"
                                onClick={() => void analyzeMount(d.mount_point)}
                                className="flex shrink-0 items-center gap-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-0.5 text-[11px] text-zinc-300 hover:border-amber-500/40 hover:text-amber-300"
                              >
                                <PieChart className="h-3 w-3" />
                                {diskScanLoading && diskScanMount === d.mount_point
                                  ? t("metrics.analyzingDisk")
                                  : t("metrics.analyzeDisk")}
                              </button>
                            )}
                          </div>
                          <div className="h-1.5 overflow-hidden rounded-full bg-zinc-800">
                            <div
                              className={`h-full transition-all ${thresholdBarColor(pct, "bg-emerald-500")}`}
                              style={{ width: `${pct}%` }}
                            />
                          </div>
                        </div>
                      );
                    })}
                  </div>

                  {diskScanMount && (
                    <div className="mt-4 rounded-lg border border-zinc-800 bg-zinc-950/80 p-3">
                      <div className="mb-2 flex items-center justify-between">
                        <span className="font-mono text-xs font-medium text-amber-300">
                          {t("metrics.diskUsageTitle", { path: diskScanMount })}
                        </span>
                        <button
                          type="button"
                          onClick={() => setDiskScanMount(null)}
                          className="rounded p-0.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                        >
                          <X className="h-3.5 w-3.5" />
                        </button>
                      </div>
                      {diskScanError ? (
                        <div className="text-xs text-red-400">{diskScanError}</div>
                      ) : diskScanLoading ? (
                        <div className="py-3 text-xs text-zinc-500">
                          {t("metrics.analyzingDisk")}
                        </div>
                      ) : diskScanItems.length === 0 ? (
                        <div className="py-2 text-xs text-zinc-500">
                          {t("metrics.diskUsageEmpty")}
                        </div>
                      ) : (
                        <div className="space-y-1.5">
                          {diskScanItems.map((item) => {
                            const w = Math.max(
                              2,
                              Math.round((item.size_bytes / maxScanBytes) * 100),
                            );
                            return (
                              <button
                                key={item.path}
                                type="button"
                                onClick={() => onOpenFilesPath?.(item.path)}
                                className="block w-full rounded px-1.5 py-1 text-left transition hover:bg-zinc-900"
                              >
                                <div className="flex justify-between font-mono text-[11px]">
                                  <span className="truncate text-zinc-200">{item.path}</span>
                                  <span className="ml-2 shrink-0 text-amber-300">
                                    {formatBytes(item.size_bytes)}
                                  </span>
                                </div>
                                <div className="mt-1 h-1 overflow-hidden rounded bg-zinc-800">
                                  <div
                                    className="h-full bg-amber-500/80"
                                    style={{ width: `${w}%` }}
                                  />
                                </div>
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* Recent Host Activity */}
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                <h3 className="mb-3 flex items-center gap-1.5 text-xs font-medium text-zinc-200">
                  <History className="h-3.5 w-3.5 text-sky-400" />
                  {t("metrics.recentActivityTitle")}
                </h3>
                {!overview || overview.recent_tasks.length === 0 ? (
                  <div className="py-4 text-center text-xs text-zinc-500">
                    {t("metrics.recentActivityEmpty")}
                  </div>
                ) : (
                  <div className="space-y-2">
                    {overview.recent_tasks.slice(0, 5).map((task) => (
                      <div
                        key={task.id}
                        className="flex items-start justify-between gap-2 rounded border border-zinc-800/70 bg-zinc-950/60 px-2.5 py-2 text-xs"
                      >
                        <div className="flex min-w-0 items-start gap-2">
                          <span
                            className={`mt-1 h-2 w-2 shrink-0 rounded-full ${
                              task.status === "success"
                                ? "bg-emerald-400"
                                : task.status === "error"
                                  ? "bg-red-400"
                                  : "animate-pulse bg-sky-400"
                            }`}
                          />
                          <div className="min-w-0">
                            <div className="truncate font-medium text-zinc-200">{task.title}</div>
                            {(task.summary || task.error || task.target) && (
                              <div className="truncate font-mono text-[11px] text-zinc-500">
                                {task.error ?? task.summary ?? task.target}
                              </div>
                            )}
                          </div>
                        </div>
                        <span className="shrink-0 font-mono text-[10px] text-zinc-500">
                          {formatRelativeTime(task.created_at)}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
