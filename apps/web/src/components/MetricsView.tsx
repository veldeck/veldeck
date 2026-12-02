import { useEffect, useState } from "react";
import { Activity, Cpu, HardDrive, Network, Trash2 } from "lucide-react";
import { api, formatBytes, formatUptime, wsUrl, type HostMetrics, type NodeItem } from "../api";

interface MetricsViewProps {
  node: NodeItem;
  isAdmin: boolean;
  onDelete: (id: string) => Promise<void>;
}

export function MetricsView({ node, isAdmin, onDelete }: MetricsViewProps) {
  const [metrics, setMetrics] = useState<HostMetrics | null>(null);
  const [streamState, setStreamState] = useState<"connecting" | "live" | "offline">("connecting");

  useEffect(() => {
    setMetrics(null);
    if (node.status !== "online") {
      setStreamState("offline");
      return;
    }

    setStreamState("connecting");
    void api
      .nodeMetrics(node.id)
      .then((snap) => setMetrics(snap))
      .catch(() => {});

    const ws = new WebSocket(
      wsUrl(`/api/v1/nodes/${encodeURIComponent(node.id)}/metrics/stream?interval_ms=2000`),
    );

    ws.onopen = () => setStreamState("live");
    ws.onmessage = (evt) => {
      try {
        setMetrics(JSON.parse(evt.data) as HostMetrics);
      } catch {
        // ignore malformed frames
      }
    };
    ws.onclose = () => setStreamState("offline");
    ws.onerror = () => setStreamState("offline");

    return () => ws.close();
  }, [node.id, node.status]);

  const memPct =
    metrics && metrics.memory_total_bytes > 0
      ? Math.round((metrics.memory_used_bytes / metrics.memory_total_bytes) * 100)
      : 0;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h2 className="text-base font-semibold text-zinc-100">{node.name}</h2>
            <span
              className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                node.status === "online"
                  ? "bg-emerald-500/15 text-emerald-300"
                  : "bg-zinc-800 text-zinc-400"
              }`}
            >
              {node.status}
            </span>
            <span className="rounded bg-zinc-800 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
              {node.transport_mode} · {node.capability_mode}
            </span>
          </div>
          <p className="mt-1 font-mono text-xs text-zinc-400">
            {node.os_info ?? (node.ssh_host ? `${node.ssh_user}@${node.ssh_host}:${node.ssh_port ?? 22}` : "Linux host")}
            {node.agent_version ? ` · agent v${node.agent_version}` : ""}
          </p>
        </div>

        <div className="flex items-center gap-2">
          <span className="flex items-center gap-1.5 rounded border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs text-zinc-400">
            <Activity
              className={`h-3.5 w-3.5 ${streamState === "live" ? "text-emerald-400" : "text-zinc-600"}`}
            />
            {streamState === "live" ? "Live stream (2s)" : streamState}
          </span>
          {isAdmin && (
            <button
              onClick={() => void onDelete(node.id)}
              className="flex items-center gap-1.5 rounded border border-red-500/30 bg-red-500/10 px-2.5 py-1 text-xs text-red-300 hover:bg-red-500/20"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Remove
            </button>
          )}
        </div>
      </div>

      {!metrics ? (
        <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-sm text-zinc-500">
          {node.status === "online"
            ? "Waiting for live telemetry snapshot..."
            : "Node is currently offline."}
        </div>
      ) : (
        <>
          <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span className="flex items-center gap-1.5">
                  <Cpu className="h-3.5 w-3.5 text-emerald-400" />
                  CPU & Load
                </span>
                <span className="font-mono text-sm font-semibold text-zinc-100">
                  {metrics.cpu_usage_percent.toFixed(1)}%
                </span>
              </div>
              <div className="mt-2.5 h-2 overflow-hidden rounded-full bg-zinc-800">
                <div
                  className="h-full bg-emerald-500 transition-all"
                  style={{ width: `${Math.min(100, metrics.cpu_usage_percent)}%` }}
                />
              </div>
              <div className="mt-3 flex justify-between font-mono text-[11px] text-zinc-400">
                <span>
                  Load: {metrics.load_avg_1m.toFixed(2)} / {metrics.load_avg_5m.toFixed(2)} /{" "}
                  {metrics.load_avg_15m.toFixed(2)}
                </span>
                <span>Up {formatUptime(metrics.uptime_secs)}</span>
              </div>
            </div>

            <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span>Memory</span>
                <span className="font-mono text-sm font-semibold text-zinc-100">{memPct}%</span>
              </div>
              <div className="mt-2.5 h-2 overflow-hidden rounded-full bg-zinc-800">
                <div
                  className="h-full bg-sky-500 transition-all"
                  style={{ width: `${Math.min(100, memPct)}%` }}
                />
              </div>
              <div className="mt-3 flex justify-between font-mono text-[11px] text-zinc-400">
                <span>
                  {formatBytes(metrics.memory_used_bytes)} / {formatBytes(metrics.memory_total_bytes)}
                </span>
                <span>Swap: {formatBytes(metrics.swap_used_bytes)}</span>
              </div>
            </div>

            <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span className="flex items-center gap-1.5">
                  <Network className="h-3.5 w-3.5 text-violet-400" />
                  Network Totals
                </span>
              </div>
              <div className="mt-3 space-y-1.5 font-mono text-xs">
                <div className="flex justify-between">
                  <span className="text-zinc-500">RX</span>
                  <span className="text-zinc-200">{formatBytes(metrics.net_rx_bytes)}</span>
                </div>
                <div className="flex justify-between">
                  <span className="text-zinc-500">TX</span>
                  <span className="text-zinc-200">{formatBytes(metrics.net_tx_bytes)}</span>
                </div>
              </div>
            </div>
          </div>

          {metrics.disks.length > 0 && (
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
              <h3 className="mb-3 flex items-center gap-1.5 text-xs font-medium text-zinc-400">
                <HardDrive className="h-3.5 w-3.5 text-amber-400" />
                Filesystems
              </h3>
              <div className="space-y-3">
                {metrics.disks.map((d) => {
                  const pct =
                    d.total_bytes > 0 ? Math.round((d.used_bytes / d.total_bytes) * 100) : 0;
                  return (
                    <div key={d.mount_point} className="space-y-1">
                      <div className="flex justify-between font-mono text-xs">
                        <span className="text-zinc-200">{d.mount_point}</span>
                        <span className="text-zinc-400">
                          {formatBytes(d.used_bytes)} / {formatBytes(d.total_bytes)} ({pct}%)
                        </span>
                      </div>
                      <div className="h-1.5 overflow-hidden rounded-full bg-zinc-800">
                        <div className="h-full bg-amber-500" style={{ width: `${pct}%` }} />
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}
