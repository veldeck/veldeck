import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Activity,
  AlertCircle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  Copy,
  FileSearch,
  Info,
  Loader2,
  Trash2,
  X,
} from "lucide-react";
import { api, ApiError, wsUrl, type ServerAsyncTask } from "./api";
import { useI18n, type MessageKey } from "./i18n";

export type TaskStatus = "running" | "success" | "error";

export type TaskCategory =
  | "docker"
  | "process"
  | "systemd"
  | "firewall"
  | "cron"
  | "files"
  | "services"
  | "security";

export interface TaskRecord {
  id: string;
  key: string;
  title: string;
  category: TaskCategory;
  target?: string;
  nodeId?: string;
  nodeName?: string;
  status: TaskStatus;
  summary?: string;
  output?: string;
  error?: string;
  startedAt: string;
  finishedAt?: string;
  durationMs?: number;
  serverBacked?: boolean;
}

export interface TrackServerTaskOptions {
  key?: string;
  title: string;
  category: TaskCategory;
  target?: string;
  nodeId?: string;
  nodeName?: string;
  openDrawer?: boolean;
  onDone?: (ok: boolean) => void;
}

export interface ToastItem {
  id: string;
  taskId?: string;
  kind: "success" | "error" | "info";
  title: string;
  summary?: string;
  nodeName?: string;
  durationMs?: number;
  createdAt: number;
}

export interface RunTaskOptions<T> {
  key: string;
  title: string;
  category: TaskCategory;
  target?: string;
  nodeId?: string;
  nodeName?: string;
  toastOnSuccess?: boolean;
  successResult?: (result: T) => { summary?: string; output?: string };
}

interface TaskContextValue {
  tasks: TaskRecord[];
  toasts: ToastItem[];
  runningCount: number;
  drawerOpen: boolean;
  selectedTaskId: string | null;
  setDrawerOpen: (open: boolean) => void;
  setSelectedTaskId: (id: string | null) => void;
  openTaskCenter: (taskId?: string) => void;
  isBusy: (key: string) => boolean;
  isAnyBusy: (prefix: string) => boolean;
  runTask: <T>(options: RunTaskOptions<T>, fn: () => Promise<T>) => Promise<T | undefined>;
  trackServerTask: (taskId: string, options: TrackServerTaskOptions) => void;
  refreshServerTasks: () => Promise<void>;
  pushToast: (toast: Omit<ToastItem, "id" | "createdAt">) => string;
  dismissToast: (id: string) => void;
  clearCompleted: () => void;
}

const STORAGE_KEY = "veldeck.tasks.v1";
const MAX_TASKS = 100;
const TOAST_TTL_SUCCESS_MS = 4800;
const TOAST_TTL_ERROR_MS = 7500;

const TaskContext = createContext<TaskContextValue | null>(null);

function formatDurationMs(ms?: number): string {
  if (ms === undefined || !Number.isFinite(ms)) return "";
  if (ms < 1000) return `${Math.max(1, Math.round(ms))}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  const mins = Math.floor(ms / 60_000);
  const secs = Math.round((ms % 60_000) / 1000);
  return `${mins}m${secs}s`;
}

function loadPersistedTasks(interruptedLabel: string): TaskRecord[] {
  if (typeof window === "undefined") return [];
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((item): item is TaskRecord => Boolean(item && typeof item.id === "string" && typeof item.title === "string"))
      .slice(0, MAX_TASKS)
      .map((item) =>
        item.status === "running"
          ? {
              ...item,
              status: "error",
              error: item.error || interruptedLabel,
              finishedAt: item.finishedAt || new Date().toISOString(),
            }
          : item,
      );
  } catch {
    return [];
  }
}

export function extractErrorMessage(err: unknown): string {
  if (err instanceof ApiError) return err.message;
  if (err instanceof Error) return err.message;
  if (typeof err === "string") return err;
  return String(err);
}

export function TaskProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const [tasks, setTasks] = useState<TaskRecord[]>(() =>
    loadPersistedTasks("Page reloaded before completion"),
  );
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [busyMap, setBusyMap] = useState<Record<string, number>>({});
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const seqRef = useRef(0);
  const socketsRef = useRef<Record<string, WebSocket>>({});

  useEffect(() => {
    return () => {
      for (const ws of Object.values(socketsRef.current)) {
        try {
          ws.close();
        } catch {
          // ignore close failures
        }
      }
      socketsRef.current = {};
    };
  }, []);

  const toCategory = (raw: string): TaskCategory => {
    switch (raw) {
      case "docker":
      case "process":
      case "systemd":
      case "firewall":
      case "cron":
      case "files":
      case "services":
      case "security":
        return raw;
      default:
        return "docker";
    }
  };

  const serverTaskToRecord = useCallback((srv: ServerAsyncTask): TaskRecord => {
    const durationMs =
      srv.finished_at && srv.finished_at >= srv.created_at
        ? Math.max(1000, (srv.finished_at - srv.created_at) * 1000)
        : undefined;
    return {
      id: srv.id,
      key: `srv-${srv.id}`,
      title: srv.title,
      category: toCategory(srv.category),
      target: srv.target ?? undefined,
      nodeId: srv.node_id ?? undefined,
      status: srv.status,
      summary: srv.summary ?? undefined,
      output: srv.log_text || undefined,
      error: srv.error ?? undefined,
      startedAt: new Date(srv.created_at * 1000).toISOString(),
      finishedAt: srv.finished_at ? new Date(srv.finished_at * 1000).toISOString() : undefined,
      durationMs,
      serverBacked: true,
    };
  }, []);

  const refreshServerTasks = useCallback(async () => {
    try {
      const res = await api.listTasks(undefined, 60);
      const mapped = res.items.map(serverTaskToRecord);
      setTasks((prev) => {
        const map = new Map<string, TaskRecord>();
        for (const item of mapped) map.set(item.id, item);
        for (const local of prev) {
          if (!map.has(local.id)) {
            map.set(local.id, local);
          } else {
            const srv = map.get(local.id)!;
            map.set(local.id, {
              ...srv,
              nodeName: local.nodeName ?? srv.nodeName,
              output:
                (srv.output?.length ?? 0) >= (local.output?.length ?? 0)
                  ? srv.output
                  : local.output,
            });
          }
        }
        return Array.from(map.values())
          .sort((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt))
          .slice(0, MAX_TASKS);
      });
    } catch {
      // Ignore 401 before user authenticates
    }
  }, [serverTaskToRecord]);

  useEffect(() => {
    void refreshServerTasks();
  }, [refreshServerTasks]);

  useEffect(() => {
    if (drawerOpen) {
      void refreshServerTasks();
    }
  }, [drawerOpen, refreshServerTasks]);

  useEffect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(tasks.slice(0, MAX_TASKS)));
    } catch {
      // Ignore storage quota errors
    }
  }, [tasks]);

  const nextId = useCallback((prefix: string) => {
    seqRef.current += 1;
    return `${prefix}-${Date.now()}-${seqRef.current}`;
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const pushToast = useCallback(
    (toast: Omit<ToastItem, "id" | "createdAt">) => {
      const id = nextId("toast");
      setToasts((prev) => [{ ...toast, id, createdAt: Date.now() }, ...prev].slice(0, 5));
      return id;
    },
    [nextId],
  );

  const openTaskCenter = useCallback((taskId?: string) => {
    if (taskId) setSelectedTaskId(taskId);
    setDrawerOpen(true);
  }, []);

  const isBusy = useCallback((key: string) => (busyMap[key] ?? 0) > 0, [busyMap]);

  const isAnyBusy = useCallback(
    (prefix: string) => Object.entries(busyMap).some(([k, v]) => v > 0 && k.startsWith(prefix)),
    [busyMap],
  );

  const runTask = useCallback(
    async <T,>(options: RunTaskOptions<T>, fn: () => Promise<T>): Promise<T | undefined> => {
      const taskId = nextId("task");
      const startMs = Date.now();
      const startedAt = new Date(startMs).toISOString();

      setBusyMap((prev) => ({ ...prev, [options.key]: (prev[options.key] ?? 0) + 1 }));
      setTasks((prev) =>
        [
          {
            id: taskId,
            key: options.key,
            title: options.title,
            category: options.category,
            target: options.target,
            nodeId: options.nodeId,
            nodeName: options.nodeName,
            status: "running" as const,
            startedAt,
          },
          ...prev,
        ].slice(0, MAX_TASKS),
      );

      try {
        const result = await fn();
        const finishedMs = Date.now();
        const durationMs = finishedMs - startMs;
        const resolved = options.successResult ? options.successResult(result) : {};
        const summary = resolved.summary?.trim() || undefined;
        const output = resolved.output?.trim() || undefined;

        setTasks((prev) =>
          prev.map((item) =>
            item.id === taskId
              ? {
                  ...item,
                  status: "success",
                  summary,
                  output,
                  finishedAt: new Date(finishedMs).toISOString(),
                  durationMs,
                }
              : item,
          ),
        );

        if (options.toastOnSuccess !== false) {
          pushToast({
            taskId,
            kind: "success",
            title: options.title,
            summary,
            nodeName: options.nodeName,
            durationMs,
          });
        }
        return result;
      } catch (err) {
        const finishedMs = Date.now();
        const durationMs = finishedMs - startMs;
        const message = extractErrorMessage(err) || t("tasks.interrupted");

        setTasks((prev) =>
          prev.map((item) =>
            item.id === taskId
              ? {
                  ...item,
                  status: "error",
                  error: message,
                  output: message,
                  finishedAt: new Date(finishedMs).toISOString(),
                  durationMs,
                }
              : item,
          ),
        );

        pushToast({
          taskId,
          kind: "error",
          title: options.title,
          summary: message,
          nodeName: options.nodeName,
          durationMs,
        });
        return undefined;
      } finally {
        setBusyMap((prev) => {
          const count = (prev[options.key] ?? 1) - 1;
          if (count <= 0) {
            const copy = { ...prev };
            delete copy[options.key];
            return copy;
          }
          return { ...prev, [options.key]: count };
        });
      }
    },
    [nextId, pushToast, t],
  );

  const trackServerTask = useCallback(
    (taskId: string, options: TrackServerTaskOptions) => {
      const busyKey = options.key ?? `srv-${taskId}`;
      const startMs = Date.now();
      setBusyMap((prev) => ({ ...prev, [busyKey]: (prev[busyKey] ?? 0) + 1 }));
      setTasks((prev) => {
        const entry: TaskRecord = {
          id: taskId,
          key: busyKey,
          title: options.title,
          category: options.category,
          target: options.target,
          nodeId: options.nodeId,
          nodeName: options.nodeName,
          status: "running",
          output: "",
          startedAt: new Date(startMs).toISOString(),
          serverBacked: true,
        };
        return [entry, ...prev.filter((tItem) => tItem.id !== taskId)].slice(0, MAX_TASKS);
      });

      if (options.openDrawer) {
        setSelectedTaskId(taskId);
        setDrawerOpen(true);
      }

      const existingWs = socketsRef.current[taskId];
      if (existingWs) {
        try {
          existingWs.close();
        } catch {
          // ignore
        }
      }

      const ws = new WebSocket(wsUrl(`/api/v1/tasks/${encodeURIComponent(taskId)}/stream`));
      socketsRef.current[taskId] = ws;
      let finished = false;

      const releaseBusy = () => {
        setBusyMap((prev) => {
          const count = (prev[busyKey] ?? 1) - 1;
          if (count <= 0) {
            const copy = { ...prev };
            delete copy[busyKey];
            return copy;
          }
          return { ...prev, [busyKey]: count };
        });
      };

      const finishTask = (
        status: "success" | "error",
        summary?: string | null,
        error?: string | null,
      ) => {
        if (finished) return;
        finished = true;
        delete socketsRef.current[taskId];
        releaseBusy();
        const durationMs = Date.now() - startMs;
        setTasks((prev) =>
          prev.map((item) =>
            item.id === taskId
              ? {
                  ...item,
                  status,
                  summary: summary ?? item.summary,
                  error: error ?? undefined,
                  finishedAt: new Date().toISOString(),
                  durationMs,
                }
              : item,
          ),
        );
        pushToast({
          taskId,
          kind: status === "success" ? "success" : "error",
          title: options.title,
          summary: (status === "success" ? summary : error) ?? undefined,
          nodeName: options.nodeName,
          durationMs,
        });
        options.onDone?.(status === "success");
      };

      ws.onmessage = (evt) => {
        try {
          const msg = JSON.parse(evt.data);
          if (msg.type === "snapshot" && msg.task) {
            const snap = msg.task as ServerAsyncTask;
            setTasks((prev) =>
              prev.map((item) =>
                item.id === taskId
                  ? {
                      ...item,
                      output: snap.log_text || item.output,
                      status: snap.status,
                      summary: snap.summary ?? item.summary,
                      error: snap.error ?? item.error,
                    }
                  : item,
              ),
            );
            if (snap.status !== "running") {
              finishTask(snap.status, snap.summary, snap.error);
              ws.close();
            }
          } else if (msg.type === "log" && typeof msg.chunk === "string") {
            setTasks((prev) =>
              prev.map((item) =>
                item.id === taskId
                  ? { ...item, output: `${item.output ?? ""}${msg.chunk}` }
                  : item,
              ),
            );
          } else if (msg.type === "done") {
            const ok = msg.status === "success";
            finishTask(ok ? "success" : "error", msg.summary, msg.error);
            ws.close();
          }
        } catch {
          // ignore malformed event
        }
      };

      ws.onerror = () => {
        if (!finished) {
          void api
            .getTask(taskId)
            .then((tItem) => {
              if (tItem.status !== "running") {
                finishTask(tItem.status, tItem.summary, tItem.error);
              }
            })
            .catch(() => finishTask("error", null, t("tasks.interrupted")));
        }
      };

      ws.onclose = () => {
        if (!finished) {
          void api
            .getTask(taskId)
            .then((tItem) => {
              finishTask(
                tItem.status === "success" ? "success" : "error",
                tItem.summary,
                tItem.error ?? (tItem.status === "running" ? t("tasks.interrupted") : null),
              );
            })
            .catch(() => finishTask("error", null, t("tasks.interrupted")));
        }
      };
    },
    [pushToast, t],
  );

  const clearCompleted = useCallback(() => {
    setTasks((prev) => prev.filter((item) => item.status === "running"));
    setSelectedTaskId(null);
  }, []);

  const runningCount = useMemo(
    () => tasks.filter((item) => item.status === "running").length,
    [tasks],
  );

  const value = useMemo<TaskContextValue>(
    () => ({
      tasks,
      toasts,
      runningCount,
      drawerOpen,
      selectedTaskId,
      setDrawerOpen,
      setSelectedTaskId,
      openTaskCenter,
      isBusy,
      isAnyBusy,
      runTask,
      trackServerTask,
      refreshServerTasks,
      pushToast,
      dismissToast,
      clearCompleted,
    }),
    [
      tasks,
      toasts,
      runningCount,
      drawerOpen,
      selectedTaskId,
      openTaskCenter,
      isBusy,
      isAnyBusy,
      runTask,
      trackServerTask,
      refreshServerTasks,
      pushToast,
      dismissToast,
      clearCompleted,
    ],
  );

  return <TaskContext.Provider value={value}>{children}</TaskContext.Provider>;
}

export function useTasks(): TaskContextValue {
  const ctx = useContext(TaskContext);
  if (!ctx) throw new Error("useTasks must be used inside TaskProvider");
  return ctx;
}

function ToastCard({ item }: { item: ToastItem }) {
  const { t } = useI18n();
  const { dismissToast, openTaskCenter } = useTasks();
  const [hovered, setHovered] = useState(false);

  useEffect(() => {
    if (hovered) return;
    const ttl = item.kind === "error" ? TOAST_TTL_ERROR_MS : TOAST_TTL_SUCCESS_MS;
    const timer = window.setTimeout(() => dismissToast(item.id), ttl);
    return () => window.clearTimeout(timer);
  }, [dismissToast, hovered, item.id, item.kind]);

  const borderStyle =
    item.kind === "error"
      ? "border-rose-500/45 bg-zinc-950/95 shadow-rose-950/40"
      : item.kind === "success"
        ? "border-emerald-500/40 bg-zinc-950/95 shadow-emerald-950/35"
        : "border-zinc-700 bg-zinc-950/95";

  return (
    <div
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className={`pointer-events-auto rounded-lg border px-3.5 py-2.5 shadow-xl backdrop-blur-md transition-all ${borderStyle}`}
    >
      <div className="flex items-start gap-2.5">
        {item.kind === "error" ? (
          <AlertCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
        ) : item.kind === "success" ? (
          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
        ) : (
          <Info className="w-4 h-4 text-sky-400 shrink-0 mt-0.5" />
        )}
        <div className="min-w-0 flex-1">
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12px] font-medium text-zinc-100 truncate">{item.title}</span>
            <button
              onClick={() => dismissToast(item.id)}
              className="text-zinc-500 hover:text-zinc-200 transition-colors shrink-0"
              aria-label={t("common.close")}
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
          {item.summary && (
            <p className="mt-0.5 text-[11px] text-zinc-300 leading-relaxed line-clamp-3 break-words">
              {item.summary}
            </p>
          )}
          <div className="mt-1.5 flex items-center justify-between gap-2 text-[10px] text-zinc-500">
            <div className="flex items-center gap-1.5 truncate">
              {item.nodeName && (
                <span className="px-1.5 py-0.5 rounded bg-zinc-900 border border-zinc-800 text-zinc-400 font-mono truncate max-w-[140px]">
                  {item.nodeName}
                </span>
              )}
              {item.durationMs !== undefined && (
                <span className="font-mono text-zinc-500">{formatDurationMs(item.durationMs)}</span>
              )}
            </div>
            {item.taskId && (
              <button
                onClick={() => {
                  openTaskCenter(item.taskId);
                  dismissToast(item.id);
                }}
                className="text-emerald-400 hover:text-emerald-300 font-medium shrink-0"
              >
                {t("tasks.viewDetails")} →
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

export function TopRightToastViewport() {
  const { toasts } = useTasks();
  if (toasts.length === 0) return null;

  return (
    <div className="fixed right-4 top-11 z-50 flex flex-col gap-2 w-[360px] max-w-[calc(100vw-2rem)] pointer-events-none">
      {toasts.map((item) => (
        <ToastCard key={item.id} item={item} />
      ))}
    </div>
  );
}

const CATEGORY_KEY: Record<TaskCategory, MessageKey> = {
  docker: "tasks.catDocker",
  process: "tasks.catProcess",
  systemd: "tasks.catSystemd",
  firewall: "tasks.catFirewall",
  cron: "tasks.catCron",
  files: "tasks.catFiles",
  services: "tasks.catServices",
  security: "tasks.catSecurity",
};

export function TaskCenterDrawer({ onOpenAudit }: { onOpenAudit?: () => void }) {
  const { t } = useI18n();
  const {
    tasks,
    drawerOpen,
    setDrawerOpen,
    selectedTaskId,
    setSelectedTaskId,
    clearCompleted,
  } = useTasks();
  const [filter, setFilter] = useState<"all" | TaskStatus>("all");
  const [expandedMap, setExpandedMap] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  useEffect(() => {
    if (selectedTaskId) {
      setExpandedMap((prev) => ({ ...prev, [selectedTaskId]: true }));
    }
  }, [selectedTaskId]);

  if (!drawerOpen) return null;

  const counts = {
    all: tasks.length,
    running: tasks.filter((item) => item.status === "running").length,
    success: tasks.filter((item) => item.status === "success").length,
    error: tasks.filter((item) => item.status === "error").length,
  };

  const visibleTasks =
    filter === "all" ? tasks : tasks.filter((item) => item.status === filter);

  const toggleExpanded = (id: string) => {
    setExpandedMap((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const handleCopyOutput = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((curr) => (curr === id ? null : curr)), 1600);
    } catch {
      // Ignore clipboard failure
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex justify-end bg-black/55 backdrop-blur-[1px]">
      <div
        className="flex-1"
        onClick={() => setDrawerOpen(false)}
      />
      <aside className="w-full max-w-[520px] h-full bg-zinc-950 border-l border-zinc-800 shadow-2xl flex flex-col">
        {/* Header */}
        <div className="px-4 py-3 border-b border-zinc-800 flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <Activity className="w-4 h-4 text-emerald-400 shrink-0" />
              <h2 className="text-sm font-semibold text-zinc-100">{t("tasks.title")}</h2>
              {counts.running > 0 && (
                <span className="inline-flex items-center gap-1 text-[10px] px-2 py-0.5 rounded-full bg-sky-950/70 border border-sky-800/70 text-sky-300">
                  <Loader2 className="w-2.5 h-2.5 animate-spin" />
                  {t("tasks.runningBadge", { count: counts.running })}
                </span>
              )}
            </div>
            <p className="mt-0.5 text-[11px] text-zinc-500">{t("tasks.subtitle")}</p>
          </div>
          <button
            onClick={() => setDrawerOpen(false)}
            className="text-zinc-500 hover:text-zinc-200 p-1 rounded hover:bg-zinc-900"
            aria-label={t("common.close")}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Filter & Actions */}
        <div className="px-4 py-2.5 border-b border-zinc-800/80 flex items-center justify-between gap-2 flex-wrap bg-zinc-900/40">
          <div className="flex items-center gap-1 flex-wrap">
            {(["all", "running", "success", "error"] as const).map((kind) => {
              const labelKey: Record<typeof kind, MessageKey> = {
                all: "tasks.filterAll",
                running: "tasks.filterRunning",
                success: "tasks.filterSuccess",
                error: "tasks.filterError",
              };
              const active = filter === kind;
              return (
                <button
                  key={kind}
                  onClick={() => setFilter(kind)}
                  className={`px-2 py-1 rounded text-[11px] transition-colors ${
                    active
                      ? "bg-zinc-800 text-zinc-100 font-medium border border-zinc-700"
                      : "text-zinc-400 hover:text-zinc-200 border border-transparent"
                  }`}
                >
                  {t(labelKey[kind], { count: counts[kind] })}
                </button>
              );
            })}
          </div>
          <div className="flex items-center gap-2">
            {onOpenAudit && (
              <button
                onClick={() => {
                  setDrawerOpen(false);
                  onOpenAudit();
                }}
                className="inline-flex items-center gap-1 px-2 py-1 rounded border border-zinc-700/80 text-[11px] text-zinc-300 hover:bg-zinc-800"
              >
                <FileSearch className="w-3 h-3 text-emerald-400" />
                {t("tasks.openAudit")}
              </button>
            )}
            {counts.success + counts.error > 0 && (
              <button
                onClick={clearCompleted}
                className="inline-flex items-center gap-1 px-2 py-1 rounded border border-zinc-800 text-[11px] text-zinc-400 hover:text-zinc-200 hover:bg-zinc-900"
              >
                <Trash2 className="w-3 h-3" />
                {t("tasks.clearCompleted")}
              </button>
            )}
          </div>
        </div>

        {/* Task List */}
        <div className="flex-1 overflow-y-auto p-3 space-y-2">
          {visibleTasks.length === 0 ? (
            <div className="h-48 flex flex-col items-center justify-center text-center px-6 text-xs text-zinc-500">
              <Clock className="w-6 h-6 text-zinc-700 mb-2" />
              <p>{t("tasks.empty")}</p>
            </div>
          ) : (
            visibleTasks.map((task) => {
              const isSelected = task.id === selectedTaskId;
              const expanded = Boolean(expandedMap[task.id]);
              const detailText = task.output || task.error || task.summary || "";
              const timeStr = new Date(task.startedAt).toLocaleTimeString([], {
                hour: "2-digit",
                minute: "2-digit",
                second: "2-digit",
              });

              return (
                <div
                  key={task.id}
                  onClick={() => setSelectedTaskId(task.id)}
                  className={`rounded-lg border p-3 transition-colors cursor-pointer ${
                    isSelected
                      ? "border-emerald-500/40 bg-zinc-900/90"
                      : "border-zinc-800/90 bg-zinc-900/45 hover:bg-zinc-900/75"
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-start gap-2 min-w-0">
                      {task.status === "running" ? (
                        <Loader2 className="w-4 h-4 text-sky-400 animate-spin shrink-0 mt-0.5" />
                      ) : task.status === "success" ? (
                        <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                      ) : (
                        <AlertCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
                      )}
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5 flex-wrap">
                          <span className="text-xs font-medium text-zinc-100">{task.title}</span>
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-400 border border-zinc-700/60">
                            {t(CATEGORY_KEY[task.category])}
                          </span>
                          {task.nodeName && (
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-zinc-950 text-zinc-400 border border-zinc-800 font-mono">
                              {task.nodeName}
                            </span>
                          )}
                        </div>
                        {task.target && (
                          <div className="mt-0.5 text-[11px] font-mono text-zinc-500 truncate">
                            {task.target}
                          </div>
                        )}
                      </div>
                    </div>
                    <div className="text-right shrink-0">
                      <div className="text-[10px] font-mono text-zinc-500">{timeStr}</div>
                      {task.durationMs !== undefined ? (
                        <div className="text-[10px] font-mono text-zinc-400">
                          {t("tasks.completedIn", { ms: formatDurationMs(task.durationMs) })}
                        </div>
                      ) : (
                        <div className="text-[10px] text-sky-400">{t("tasks.statusRunning")}</div>
                      )}
                    </div>
                  </div>

                  {task.summary && (
                    <div className="mt-1.5 pl-6 text-[11px] text-zinc-300 break-words">
                      {task.summary}
                    </div>
                  )}
                  {task.error && (
                    <div className="mt-1.5 pl-6 text-[11px] text-rose-300 break-words">
                      {task.error}
                    </div>
                  )}

                  {detailText && (
                    <div className="mt-2 pl-6">
                      <div className="flex items-center gap-2">
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            toggleExpanded(task.id);
                          }}
                          className="inline-flex items-center gap-1 text-[10px] text-zinc-400 hover:text-zinc-200"
                        >
                          {expanded ? (
                            <>
                              <ChevronUp className="w-3 h-3" />
                              {t("tasks.hideOutput")}
                            </>
                          ) : (
                            <>
                              <ChevronDown className="w-3 h-3" />
                              {t("tasks.showOutput")}
                            </>
                          )}
                        </button>
                        {expanded && (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleCopyOutput(task.id, detailText);
                            }}
                            className="inline-flex items-center gap-1 text-[10px] text-zinc-400 hover:text-zinc-200"
                          >
                            {copiedId === task.id ? (
                              <>
                                <Check className="w-3 h-3 text-emerald-400" />
                                {t("common.copied")}
                              </>
                            ) : (
                              <>
                                <Copy className="w-3 h-3" />
                                {t("common.copy")}
                              </>
                            )}
                          </button>
                        )}
                      </div>
                      {expanded && (
                        <pre className="mt-1.5 p-2 rounded bg-zinc-950 border border-zinc-800 text-[10px] font-mono text-zinc-300 whitespace-pre-wrap break-all max-h-48 overflow-y-auto">
                          {detailText}
                        </pre>
                      )}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>
      </aside>
    </div>
  );
}
