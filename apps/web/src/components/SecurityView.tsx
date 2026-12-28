import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Ban,
  Bug,
  CheckCircle2,
  Download,
  Flame,
  FolderSearch,
  Lock,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Unlock,
} from "lucide-react";
import {
  api,
  ApiError,
  formatBytes,
  type ClamAvOverviewResponse,
  type Fail2banConfig,
  type Fail2banStatus,
  type FirewallStatus,
  type SecurityAudit,
  type SecuritySummary,
} from "../api";
import { useI18n } from "../i18n";
import { useTasks } from "../tasks";

export type SecuritySubTab = "audit" | "firewall" | "fail2ban" | "clamav";

interface SecurityViewProps {
  nodeId: string;
  nodeName: string;
  transportMode: "agent" | "ssh";
  canOperate: boolean;
  active: boolean;
  subTab: SecuritySubTab;
  onSubTabChange: (sub: SecuritySubTab) => void;
}

function formatUnixTime(unixSecs?: number | null): string {
  if (!unixSecs) return "—";
  return new Date(unixSecs * 1000).toLocaleString();
}

export function SecurityView({
  nodeId,
  nodeName,
  transportMode,
  canOperate,
  active,
  subTab,
  onSubTabChange,
}: SecurityViewProps) {
  const { t } = useI18n();
  const { runTask, trackServerTask, pushToast } = useTasks();

  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  const [summary, setSummary] = useState<SecuritySummary | null>(null);
  const [audit, setAudit] = useState<SecurityAudit | null>(null);
  const [firewall, setFirewall] = useState<FirewallStatus | null>(null);
  const [fail2ban, setFail2ban] = useState<Fail2banStatus | null>(null);
  const [clamav, setClamav] = useState<ClamAvOverviewResponse | null>(null);

  // Firewall rule form
  const [fwPortSpec, setFwPortSpec] = useState("");
  const [fwProto, setFwProto] = useState<"tcp" | "udp">("tcp");
  const [fwAction, setFwAction] = useState<"allow" | "deny">("allow");
  const [fwSource, setFwSource] = useState("");

  // Fail2ban forms
  const [f2bForm, setF2bForm] = useState<Fail2banConfig>({
    bantime: "1h",
    findtime: "10m",
    maxretry: 5,
    ignoreip: "127.0.0.1/8 ::1",
  });
  const [f2bBanIpInput, setF2bBanIpInput] = useState("");
  const [f2bBanJail, setF2bBanJail] = useState("sshd");

  // ClamAV forms
  const [scanPathInput, setScanPathInput] = useState("/var/www");
  const [confirmShredId, setConfirmShredId] = useState<string | null>(null);

  const loadData = useCallback(
    async (targetTab: SecuritySubTab, silent = false) => {
      if (transportMode !== "ssh") return;
      if (!silent) {
        setLoading(true);
        setError(null);
      }
      try {
        if (targetTab === "audit") {
          const [sumRes, audRes] = await Promise.all([
            api.securitySummary(nodeId),
            api.securityAudit(nodeId),
          ]);
          setSummary(sumRes);
          setAudit(audRes);
        } else if (targetTab === "firewall") {
          const fw = await api.firewallStatus(nodeId);
          setFirewall(fw);
        } else if (targetTab === "fail2ban") {
          const st = await api.fail2banStatus(nodeId);
          setFail2ban(st);
          setF2bForm(st.config);
          if (st.jails.length > 0 && !st.jails.some((j) => j.name === f2bBanJail)) {
            setF2bBanJail(st.jails[0].name);
          }
        } else if (targetTab === "clamav") {
          const ov = await api.clamavOverview(nodeId);
          setClamav(ov);
        }
      } catch (err) {
        setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
      } finally {
        setLoading(false);
      }
    },
    [nodeId, transportMode, f2bBanJail],
  );

  useEffect(() => {
    if (!active || transportMode !== "ssh") return;
    void loadData(subTab);
  }, [active, subTab, nodeId, transportMode, loadData]);

  if (transportMode !== "ssh") {
    return (
      <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-6 text-sm text-zinc-400">
        {t("sec.sshRequired")}
      </div>
    );
  }

  const startStreamingInstall = async (kind: "firewall" | "fail2ban" | "clamav") => {
    const key = `install-${kind}`;
    setBusyKey(key);
    try {
      const res =
        kind === "firewall"
          ? await api.installFirewall(nodeId)
          : kind === "fail2ban"
            ? await api.installFail2ban(nodeId)
            : await api.installClamav(nodeId);
      trackServerTask(res.task_id, {
        title: res.task.title,
        category: "security",
        target: res.task.target ?? kind,
        nodeId,
        nodeName,
        openDrawer: true,
        onDone: (ok) => {
          if (ok) void loadData(subTab, true);
        },
      });
    } catch (err) {
      pushToast({
        kind: "error",
        title: t("sec.installBtn"),
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    } finally {
      setBusyKey(null);
    }
  };

  const handleToggleFirewall = async (enable: boolean) => {
    setBusyKey("fw-toggle");
    try {
      await runTask(
        {
          key: `fw-toggle-${nodeId}`,
          title: enable ? t("sec.fwEnable") : t("sec.fwDisable"),
          category: "firewall",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.toggleFirewall(nodeId, enable),
      );
      await loadData("firewall", true);
    } catch {
      // handled in runTask
    } finally {
      setBusyKey(null);
    }
  };

  const handleAddFirewallRule = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!fwPortSpec.trim()) return;
    setBusyKey("fw-add");
    try {
      await runTask(
        {
          key: `fw-add-${nodeId}-${fwPortSpec}`,
          title: `${fwAction.toUpperCase()} ${fwPortSpec.trim()}/${fwProto}`,
          category: "firewall",
          target: fwSource.trim() || undefined,
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () =>
          api.addFirewallRuleExt(nodeId, {
            port_spec: fwPortSpec.trim(),
            proto: fwProto,
            action: fwAction,
            source: fwSource.trim() || undefined,
          }),
      );
      setFwPortSpec("");
      setFwSource("");
      await loadData("firewall", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleDeleteFirewallRule = async (ruleId: string, portProto: string) => {
    setBusyKey(`fw-del-${ruleId}`);
    try {
      await runTask(
        {
          key: `fw-del-${nodeId}-${ruleId}`,
          title: `Delete rule ${portProto}`,
          category: "firewall",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.deleteFirewallRule(nodeId, ruleId, portProto),
      );
      await loadData("firewall", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleSaveFail2banPolicy = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusyKey("f2b-save");
    try {
      await runTask(
        {
          key: `f2b-save-${nodeId}`,
          title: t("sec.f2bSavePolicy"),
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.updateFail2banConfig(nodeId, f2bForm),
      );
      await loadData("fail2ban", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleBanIp = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!f2bBanIpInput.trim()) return;
    setBusyKey("f2b-ban");
    try {
      await runTask(
        {
          key: `f2b-ban-${nodeId}`,
          title: `Ban ${f2bBanIpInput.trim()} (${f2bBanJail})`,
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.banFail2banIp(nodeId, f2bBanJail, f2bBanIpInput.trim()),
      );
      setF2bBanIpInput("");
      await loadData("fail2ban", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleUnbanIp = async (jail: string, ip: string) => {
    setBusyKey(`f2b-unban-${jail}-${ip}`);
    try {
      await runTask(
        {
          key: `f2b-unban-${jail}-${ip}`,
          title: `Unban ${ip} (${jail})`,
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.unbanFail2banIp(nodeId, jail, ip),
      );
      await loadData("fail2ban", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleUpdateClamDb = async () => {
    setBusyKey("clam-db");
    try {
      const res = await api.updateClamavDb(nodeId);
      trackServerTask(res.task_id, {
        title: res.task.title,
        category: "security",
        target: "freshclam",
        nodeId,
        nodeName,
        openDrawer: true,
        onDone: () => void loadData("clamav", true),
      });
    } catch (err) {
      pushToast({
        kind: "error",
        title: t("sec.clamUpdateDb"),
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    } finally {
      setBusyKey(null);
    }
  };

  const handleStartClamScan = async (e: React.FormEvent) => {
    e.preventDefault();
    const path = scanPathInput.trim();
    if (!path) return;
    setBusyKey("clam-scan");
    try {
      const res = await api.startClamavScan(nodeId, path);
      trackServerTask(res.task_id, {
        title: res.task.title,
        category: "security",
        target: path,
        nodeId,
        nodeName,
        openDrawer: true,
        onDone: () => void loadData("clamav", true),
      });
      await loadData("clamav", true);
    } catch (err) {
      pushToast({
        kind: "error",
        title: t("sec.clamScanNow"),
        summary: err instanceof ApiError ? err.message : String(err),
        nodeName,
      });
    } finally {
      setBusyKey(null);
    }
  };

  const handleQuarantineFile = async (filePath: string, signature: string) => {
    setBusyKey(`quarantine-${filePath}`);
    try {
      await runTask(
        {
          key: `quarantine-${filePath}`,
          title: `${t("sec.clamQuarantineFile")}: ${filePath}`,
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.quarantineClamavFile(nodeId, filePath, signature),
      );
      await loadData("clamav", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleRestoreQuarantine = async (qid: string) => {
    setBusyKey(`restore-${qid}`);
    try {
      await runTask(
        {
          key: `restore-${qid}`,
          title: t("sec.clamRestore"),
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.restoreClamavQuarantine(nodeId, qid),
      );
      await loadData("clamav", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const handleShredQuarantine = async (qid: string) => {
    setBusyKey(`shred-${qid}`);
    try {
      await runTask(
        {
          key: `shred-${qid}`,
          title: t("sec.clamShred"),
          category: "security",
          nodeId,
          nodeName,
          toastOnSuccess: true,
        },
        () => api.deleteClamavQuarantine(nodeId, qid),
      );
      setConfirmShredId(null);
      await loadData("clamav", true);
    } catch {
      // handled
    } finally {
      setBusyKey(null);
    }
  };

  const toolbarRefreshBtn = (
    <button
      type="button"
      disabled={loading}
      onClick={() => void loadData(subTab)}
      className="flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-200 hover:border-zinc-600 hover:bg-zinc-800 disabled:opacity-50"
    >
      <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
      {t("common.refresh")}
    </button>
  );

  return (
    <div className="space-y-4">
      {error && (
        <div className="rounded-lg border border-red-500/40 bg-red-500/10 px-3.5 py-2.5 text-xs text-red-300">
          {error}
        </div>
      )}

      {/* SUBTAB 1: SECURITY AUDIT & ENGINE HUB */}
      {subTab === "audit" && (
        <div className="space-y-4">
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
            {/* Engine 1: System Firewall */}
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
              <div className="flex items-center justify-between">
                <span className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                  <Flame className="h-4 w-4 text-amber-400" />
                  {t("sec.engineFwTitle")}
                </span>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                    summary?.firewall_backend === "none"
                      ? "bg-zinc-800 text-zinc-400"
                      : summary?.firewall_active
                        ? "bg-emerald-500/15 text-emerald-300"
                        : "bg-amber-500/15 text-amber-300"
                  }`}
                >
                  {summary
                    ? summary.firewall_backend === "none"
                      ? t("sec.notInstalled")
                      : summary.firewall_active
                        ? `${summary.firewall_backend} · ${t("sec.installedActive")}`
                        : `${summary.firewall_backend} · ${t("sec.installedInactive")}`
                    : "…"}
                </span>
              </div>
              <div className="mt-3 flex items-center justify-between text-xs text-zinc-400">
                <span>
                  {summary && summary.firewall_backend !== "none"
                    ? `${summary.firewall_rules_count} rules`
                    : t("sec.fwNotInstalledDesc")}
                </span>
              </div>
              <div className="mt-3 flex gap-2">
                {summary?.firewall_backend === "none" && canOperate ? (
                  <button
                    type="button"
                    disabled={busyKey === "install-firewall"}
                    onClick={() => void startStreamingInstall("firewall")}
                    className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    <Download className="h-3.5 w-3.5" />
                    {busyKey === "install-firewall" ? t("sec.installing") : t("sec.installBtn")}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => onSubTabChange("firewall")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1 text-xs text-zinc-200 hover:border-zinc-600"
                  >
                    {t("sec.manageBtn")}
                  </button>
                )}
              </div>
            </div>

            {/* Engine 2: Fail2ban */}
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
              <div className="flex items-center justify-between">
                <span className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                  <Ban className="h-4 w-4 text-sky-400" />
                  {t("sec.engineF2bTitle")}
                </span>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                    !summary?.fail2ban_installed
                      ? "bg-zinc-800 text-zinc-400"
                      : summary.fail2ban_running
                        ? "bg-emerald-500/15 text-emerald-300"
                        : "bg-red-500/15 text-red-300"
                  }`}
                >
                  {summary
                    ? !summary.fail2ban_installed
                      ? t("sec.notInstalled")
                      : summary.fail2ban_running
                        ? t("sec.installedActive")
                        : t("sec.installedInactive")
                    : "…"}
                </span>
              </div>
              <div className="mt-3 text-xs text-zinc-400">
                {summary?.fail2ban_installed ? (
                  <span className="font-mono">
                    {t("sec.f2bBannedNow")}: {summary.fail2ban_banned_now} ·{" "}
                    {t("sec.f2bBannedTotal")}: {summary.fail2ban_banned_total}
                  </span>
                ) : (
                  <span>{t("sec.f2bNotInstalledDesc")}</span>
                )}
              </div>
              <div className="mt-3 flex gap-2">
                {summary && !summary.fail2ban_installed && canOperate ? (
                  <button
                    type="button"
                    disabled={busyKey === "install-fail2ban"}
                    onClick={() => void startStreamingInstall("fail2ban")}
                    className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    <Download className="h-3.5 w-3.5" />
                    {busyKey === "install-fail2ban" ? t("sec.installing") : t("sec.installBtn")}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => onSubTabChange("fail2ban")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1 text-xs text-zinc-200 hover:border-zinc-600"
                  >
                    {t("sec.manageBtn")}
                  </button>
                )}
              </div>
            </div>

            {/* Engine 3: ClamAV */}
            <div className="rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
              <div className="flex items-center justify-between">
                <span className="flex items-center gap-2 text-xs font-semibold text-zinc-100">
                  <Bug className="h-4 w-4 text-rose-400" />
                  {t("sec.engineClamTitle")}
                </span>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                    summary?.clamav_installed
                      ? "bg-emerald-500/15 text-emerald-300"
                      : "bg-zinc-800 text-zinc-400"
                  }`}
                >
                  {summary
                    ? summary.clamav_installed
                      ? t("sec.installedActive")
                      : t("sec.notInstalled")
                    : "…"}
                </span>
              </div>
              <div className="mt-3 text-xs text-zinc-400">
                {summary?.clamav_installed ? (
                  <span className="font-mono">
                    {t("sec.clamDbDate", { date: summary.clamav_db_updated_at || "—" })} ·{" "}
                    {summary.clamav_quarantine_count} quarantined
                  </span>
                ) : (
                  <span>{t("sec.clamNotInstalledDesc")}</span>
                )}
              </div>
              <div className="mt-3 flex gap-2">
                {summary && !summary.clamav_installed && canOperate ? (
                  <button
                    type="button"
                    disabled={busyKey === "install-clamav"}
                    onClick={() => void startStreamingInstall("clamav")}
                    className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    <Download className="h-3.5 w-3.5" />
                    {busyKey === "install-clamav" ? t("sec.installing") : t("sec.installBtn")}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => onSubTabChange("clamav")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-3 py-1 text-xs text-zinc-200 hover:border-zinc-600"
                  >
                    {t("sec.manageBtn")}
                  </button>
                )}
              </div>
            </div>
          </div>

          {/* Baseline Audit */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800 pb-3">
              <div>
                <h3 className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
                  <ShieldCheck className="h-4 w-4 text-emerald-400" />
                  {t("sec.auditTitle")}
                </h3>
                <p className="mt-0.5 text-xs text-zinc-400">{t("sec.auditDesc")}</p>
              </div>
              <div className="flex items-center gap-3">
                {audit && (
                  <div className="flex items-baseline gap-1.5 rounded border border-zinc-800 bg-zinc-950 px-3 py-1">
                    <span className="text-[11px] text-zinc-400">{t("sec.auditScore")}</span>
                    <span
                      className={`font-mono text-base font-bold ${
                        audit.score >= 85
                          ? "text-emerald-400"
                          : audit.score >= 60
                            ? "text-amber-300"
                            : "text-red-400"
                      }`}
                    >
                      {audit.score}
                    </span>
                    <span className="text-[11px] text-zinc-500">/ 100</span>
                  </div>
                )}
                <button
                  type="button"
                  disabled={loading}
                  onClick={() => void loadData("audit")}
                  className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                >
                  <Activity className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
                  {loading ? t("sec.auditRunning") : t("sec.auditRun")}
                </button>
              </div>
            </div>

            {audit && (
              <div className="mt-3 space-y-2">
                {audit.checks.map((item) => (
                  <div
                    key={item.id}
                    className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-zinc-800/80 bg-zinc-950/60 px-3.5 py-2.5"
                  >
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex items-center gap-2">
                        {item.severity === "pass" ? (
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                        ) : item.severity === "warn" ? (
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                        ) : (
                          <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-red-400" />
                        )}
                        <span className="text-xs font-medium text-zinc-100">{item.title}</span>
                      </div>
                      <p className="font-mono text-[11px] text-zinc-400">{item.detail}</p>
                      {item.recommendation && (
                        <p className="text-[11px] text-amber-300/90">{item.recommendation}</p>
                      )}
                    </div>
                    <span
                      className={`shrink-0 rounded px-2 py-0.5 font-mono text-[10px] font-medium ${
                        item.severity === "pass"
                          ? "bg-emerald-500/15 text-emerald-300"
                          : item.severity === "warn"
                            ? "bg-amber-500/15 text-amber-300"
                            : "bg-red-500/15 text-red-300"
                      }`}
                    >
                      {item.severity === "pass"
                        ? t("sec.auditPass")
                        : item.severity === "warn"
                          ? t("sec.auditWarn")
                          : t("sec.auditCritical")}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}

      {/* SUBTAB 2: SYSTEM FIREWALL */}
      {subTab === "firewall" && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
            <div className="flex items-center gap-3">
              <Flame className="h-5 w-5 text-amber-400" />
              <div>
                <div className="flex items-center gap-2">
                  <span className="text-sm font-semibold text-zinc-100">
                    {t("sec.engineFwTitle")}
                  </span>
                  {firewall && (
                    <span
                      className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                        firewall.backend === "none"
                          ? "bg-zinc-800 text-zinc-400"
                          : firewall.active
                            ? "bg-emerald-500/15 text-emerald-300"
                            : "bg-amber-500/15 text-amber-300"
                      }`}
                    >
                      {firewall.backend === "none"
                        ? t("sec.notInstalled")
                        : `${firewall.backend} · ${firewall.active ? t("sec.installedActive") : t("sec.installedInactive")}`}
                    </span>
                  )}
                </div>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {firewall && firewall.backend === "none" && canOperate && (
                <button
                  type="button"
                  disabled={busyKey === "install-firewall"}
                  onClick={() => void startStreamingInstall("firewall")}
                  className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {busyKey === "install-firewall" ? t("sec.installing") : t("sec.installBtn")}
                </button>
              )}
              {firewall && firewall.backend !== "none" && canOperate && (
                <button
                  type="button"
                  disabled={busyKey === "fw-toggle"}
                  onClick={() => void handleToggleFirewall(!firewall.active)}
                  className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs font-medium transition disabled:opacity-50 ${
                    firewall.active
                      ? "border border-amber-500/40 bg-amber-500/15 text-amber-300 hover:bg-amber-500/25"
                      : "bg-emerald-600 text-white hover:bg-emerald-500"
                  }`}
                >
                  {firewall.active ? <Unlock className="h-3.5 w-3.5" /> : <Lock className="h-3.5 w-3.5" />}
                  {busyKey === "fw-toggle"
                    ? t("sec.fwToggling")
                    : firewall.active
                      ? t("sec.fwDisable")
                      : t("sec.fwEnable")}
                </button>
              )}
              {toolbarRefreshBtn}
            </div>
          </div>

          {/* Docker bypass warning */}
          {firewall && (firewall.docker_exposed_ports?.length ?? 0) > 0 && (
            <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 p-3.5 text-xs text-amber-200">
              <div className="flex items-center gap-2 font-semibold text-amber-300">
                <AlertTriangle className="h-4 w-4 shrink-0" />
                {t("sec.fwDockerWarnTitle")}
              </div>
              <p className="mt-1 text-amber-200/80">{t("sec.fwDockerWarnDesc")}</p>
              <div className="mt-2 flex flex-wrap gap-1.5 font-mono text-[11px]">
                {firewall.docker_exposed_ports?.map((entry) => (
                  <span
                    key={entry}
                    className="rounded border border-amber-500/30 bg-zinc-950/70 px-2 py-0.5 text-amber-300"
                  >
                    {entry}
                  </span>
                ))}
              </div>
            </div>
          )}

          {firewall && firewall.backend === "none" ? (
            <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-xs text-zinc-400">
              {t("sec.fwNotInstalledDesc")}
            </div>
          ) : (
            <>
              {canOperate && (
                <form
                  onSubmit={(e) => void handleAddFirewallRule(e)}
                  className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3"
                >
                  <input
                    value={fwPortSpec}
                    onChange={(e) => setFwPortSpec(e.target.value)}
                    placeholder={t("sec.fwPortPlaceholder")}
                    className="w-48 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-emerald-500 focus:outline-none"
                  />
                  <select
                    value={fwProto}
                    onChange={(e) => setFwProto(e.target.value as "tcp" | "udp")}
                    className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200"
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
                  <input
                    value={fwSource}
                    onChange={(e) => setFwSource(e.target.value)}
                    placeholder={t("sec.fwSourcePlaceholder")}
                    className="min-w-[220px] flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-emerald-500 focus:outline-none"
                  />
                  <button
                    type="submit"
                    disabled={busyKey === "fw-add" || !fwPortSpec.trim()}
                    className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    {t("ops.fwAddRule")}
                  </button>
                </form>
              )}

              <div className="overflow-hidden rounded-lg border border-zinc-800">
                <table className="w-full text-left text-xs">
                  <thead className="bg-zinc-900 text-zinc-400">
                    <tr>
                      <th className="px-3 py-2">#</th>
                      <th className="px-3 py-2">{t("ops.portColPort")}</th>
                      <th className="px-3 py-2">{t("ops.fwColAction")}</th>
                      <th className="px-3 py-2">{t("ops.fwColSource")}</th>
                      {canOperate && <th className="px-3 py-2 text-right">{t("ops.procColActions")}</th>}
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-800 font-mono">
                    {firewall?.rules.map((r, idx) => (
                      <tr key={`${r.id}-${idx}`} className="hover:bg-zinc-900/50">
                        <td className="px-3 py-2 text-zinc-500 whitespace-nowrap">{r.id}</td>
                        <td className="px-3 py-2 text-zinc-100 whitespace-nowrap">{r.port_proto}</td>
                        <td className="px-3 py-2 whitespace-nowrap">
                          <span
                            className={`rounded px-1.5 py-0.5 text-[10px] ${
                              r.action.includes("ALLOW")
                                ? "bg-emerald-500/15 text-emerald-300"
                                : "bg-red-500/15 text-red-300"
                            }`}
                          >
                            {r.action || "ALLOW"}
                          </span>
                        </td>
                        <td className="px-3 py-2 text-zinc-400">{r.source || "Anywhere"}</td>
                        {canOperate && (
                          <td className="px-3 py-2 text-right whitespace-nowrap">
                            <button
                              type="button"
                              disabled={busyKey === `fw-del-${r.id}`}
                              onClick={() => void handleDeleteFirewallRule(r.id, r.port_proto)}
                              className="rounded border border-zinc-800 px-2 py-0.5 text-[11px] text-zinc-400 hover:border-red-500/40 hover:text-red-300 disabled:opacity-50"
                            >
                              {t("common.remove")}
                            </button>
                          </td>
                        )}
                      </tr>
                    ))}
                    {(!firewall || firewall.rules.length === 0) && (
                      <tr>
                        <td colSpan={canOperate ? 5 : 4} className="px-3 py-6 text-center text-zinc-500">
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

      {/* SUBTAB 3: FAIL2BAN INTRUSION PREVENTION */}
      {subTab === "fail2ban" && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
            <div className="flex items-center gap-3">
              <Ban className="h-5 w-5 text-sky-400" />
              <div>
                <div className="flex items-center gap-2">
                  <span className="text-sm font-semibold text-zinc-100">
                    {t("sec.engineF2bTitle")}
                  </span>
                  {fail2ban && (
                    <span
                      className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                        !fail2ban.installed
                          ? "bg-zinc-800 text-zinc-400"
                          : fail2ban.running
                            ? "bg-emerald-500/15 text-emerald-300"
                            : "bg-red-500/15 text-red-300"
                      }`}
                    >
                      {!fail2ban.installed
                        ? t("sec.notInstalled")
                        : fail2ban.running
                          ? `${t("sec.installedActive")} · ${fail2ban.version}`
                          : t("sec.installedInactive")}
                    </span>
                  )}
                </div>
              </div>
            </div>
            <div className="flex items-center gap-2">
              {fail2ban && !fail2ban.installed && canOperate && (
                <button
                  type="button"
                  disabled={busyKey === "install-fail2ban"}
                  onClick={() => void startStreamingInstall("fail2ban")}
                  className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {busyKey === "install-fail2ban" ? t("sec.installing") : t("sec.installBtn")}
                </button>
              )}
              {toolbarRefreshBtn}
            </div>
          </div>

          {fail2ban && !fail2ban.installed ? (
            <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-xs text-zinc-400">
              {t("sec.f2bNotInstalledDesc")}
            </div>
          ) : (
            fail2ban && (
              <>
                <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                  <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                    <div className="text-xs text-zinc-400">{t("sec.f2bBannedNow")}</div>
                    <div className="mt-1 font-mono text-2xl font-bold text-amber-300">
                      {fail2ban.currently_banned_all}
                    </div>
                  </div>
                  <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                    <div className="text-xs text-zinc-400">{t("sec.f2bBannedTotal")}</div>
                    <div className="mt-1 font-mono text-2xl font-bold text-emerald-300">
                      {fail2ban.total_banned_all}
                    </div>
                  </div>
                  <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3.5">
                    <div className="text-xs text-zinc-400">{t("sec.f2bActiveJails")}</div>
                    <div className="mt-1 font-mono text-2xl font-bold text-zinc-100">
                      {fail2ban.jails.length}
                    </div>
                  </div>
                </div>

                {/* Policy + Manual Ban */}
                {canOperate && (
                  <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                    <form
                      onSubmit={(e) => void handleSaveFail2banPolicy(e)}
                      className="space-y-3 rounded-lg border border-zinc-800 bg-zinc-900/50 p-4"
                    >
                      <h4 className="text-xs font-semibold text-zinc-200">
                        {t("sec.f2bPolicyTitle")}
                      </h4>
                      <div className="grid grid-cols-3 gap-2">
                        <label className="block text-[11px] text-zinc-400">
                          {t("sec.f2bMaxRetry")}
                          <input
                            type="number"
                            min={1}
                            max={50}
                            value={f2bForm.maxretry}
                            onChange={(e) =>
                              setF2bForm((prev) => ({
                                ...prev,
                                maxretry: Number(e.target.value) || 5,
                              }))
                            }
                            className="mt-1 w-full rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs text-zinc-100"
                          />
                        </label>
                        <label className="block text-[11px] text-zinc-400">
                          {t("sec.f2bFindTime")}
                          <input
                            value={f2bForm.findtime}
                            onChange={(e) =>
                              setF2bForm((prev) => ({ ...prev, findtime: e.target.value }))
                            }
                            className="mt-1 w-full rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs text-zinc-100"
                          />
                        </label>
                        <label className="block text-[11px] text-zinc-400">
                          {t("sec.f2bBanTime")}
                          <input
                            value={f2bForm.bantime}
                            onChange={(e) =>
                              setF2bForm((prev) => ({ ...prev, bantime: e.target.value }))
                            }
                            className="mt-1 w-full rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs text-zinc-100"
                          />
                        </label>
                      </div>
                      <label className="block text-[11px] text-zinc-400">
                        {t("sec.f2bIgnoreIp")}
                        <input
                          value={f2bForm.ignoreip}
                          onChange={(e) =>
                            setF2bForm((prev) => ({ ...prev, ignoreip: e.target.value }))
                          }
                          className="mt-1 w-full rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
                        />
                      </label>
                      <button
                        type="submit"
                        disabled={busyKey === "f2b-save"}
                        className="rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                      >
                        {t("sec.f2bSavePolicy")}
                      </button>
                    </form>

                    <form
                      onSubmit={(e) => void handleBanIp(e)}
                      className="flex flex-col justify-between space-y-3 rounded-lg border border-zinc-800 bg-zinc-900/50 p-4"
                    >
                      <div className="space-y-3">
                        <h4 className="text-xs font-semibold text-zinc-200">{t("sec.f2bBanBtn")}</h4>
                        <div className="flex gap-2">
                          <select
                            value={f2bBanJail}
                            onChange={(e) => setF2bBanJail(e.target.value)}
                            className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-200"
                          >
                            {(fail2ban.jails.length > 0
                              ? fail2ban.jails.map((j) => j.name)
                              : ["sshd"]
                            ).map((name) => (
                              <option key={name} value={name}>
                                {name}
                              </option>
                            ))}
                          </select>
                          <input
                            value={f2bBanIpInput}
                            onChange={(e) => setF2bBanIpInput(e.target.value)}
                            placeholder={t("sec.f2bBanIpPlaceholder")}
                            className="flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100"
                          />
                        </div>
                      </div>
                      <div>
                        <button
                          type="submit"
                          disabled={busyKey === "f2b-ban" || !f2bBanIpInput.trim()}
                          className="rounded bg-red-600/80 px-3 py-1.5 text-xs font-medium text-white hover:bg-red-500 disabled:opacity-50"
                        >
                          {t("sec.f2bBanBtn")}
                        </button>
                      </div>
                    </form>
                  </div>
                )}

                {/* Banned IPs + Recent Logs */}
                <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                  <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                    <h4 className="mb-3 text-xs font-semibold text-zinc-200">
                      {t("sec.f2bBannedList")}
                    </h4>
                    <div className="space-y-2">
                      {fail2ban.jails.flatMap((jail) =>
                        jail.banned_ips.map((ip) => (
                          <div
                            key={`${jail.name}-${ip}`}
                            className="flex items-center justify-between rounded border border-zinc-800 bg-zinc-950/70 px-3 py-1.5 font-mono text-xs"
                          >
                            <div className="flex items-center gap-2">
                              <span className="rounded bg-sky-500/15 px-1.5 py-0.5 text-[10px] text-sky-300">
                                {jail.name}
                              </span>
                              <span className="text-zinc-100">{ip}</span>
                            </div>
                            {canOperate && (
                              <button
                                type="button"
                                disabled={busyKey === `f2b-unban-${jail.name}-${ip}`}
                                onClick={() => void handleUnbanIp(jail.name, ip)}
                                className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-emerald-300 hover:border-emerald-500/40"
                              >
                                {t("sec.f2bUnbanBtn")}
                              </button>
                            )}
                          </div>
                        )),
                      )}
                      {fail2ban.jails.every((j) => j.banned_ips.length === 0) && (
                        <div className="py-6 text-center text-xs text-zinc-500">
                          {t("sec.f2bNoBanned")}
                        </div>
                      )}
                    </div>
                  </div>

                  <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                    <h4 className="mb-3 text-xs font-semibold text-zinc-200">
                      {t("sec.f2bLogsTitle")}
                    </h4>
                    {fail2ban.recent_logs.length === 0 ? (
                      <div className="py-6 text-center text-xs text-zinc-500">
                        {t("sec.f2bNoLogs")}
                      </div>
                    ) : (
                      <pre className="max-h-64 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] leading-relaxed text-zinc-300">
                        {fail2ban.recent_logs.join("\n")}
                      </pre>
                    )}
                  </div>
                </div>
              </>
            )
          )}
        </div>
      )}

      {/* SUBTAB 4: CLAMAV ANTIVIRUS & QUARANTINE */}
      {subTab === "clamav" && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-4">
            <div className="flex items-center gap-3">
              <Bug className="h-5 w-5 text-rose-400" />
              <div>
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-sm font-semibold text-zinc-100">
                    {t("sec.engineClamTitle")}
                  </span>
                  {clamav && (
                    <span
                      className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                        clamav.status.installed
                          ? "bg-emerald-500/15 text-emerald-300"
                          : "bg-zinc-800 text-zinc-400"
                      }`}
                    >
                      {clamav.status.installed
                        ? `${clamav.status.version || "ClamAV"} · ${t("sec.installedActive")}`
                        : t("sec.notInstalled")}
                    </span>
                  )}
                </div>
                {clamav && (
                  <p className="mt-1 font-mono text-[11px] text-zinc-400">
                    {t("sec.clamModeHint", {
                      mem: clamav.status.host_memory_mb,
                      mode:
                        clamav.status.recommended_mode === "daemon"
                          ? t("sec.clamModeDaemon")
                          : t("sec.clamModeOnDemand"),
                    })}
                    {clamav.status.installed &&
                      ` · ${t("sec.clamDbDate", { date: clamav.status.db_updated_at || "—" })}`}
                  </p>
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {clamav && !clamav.status.installed && canOperate && (
                <button
                  type="button"
                  disabled={busyKey === "install-clamav"}
                  onClick={() => void startStreamingInstall("clamav")}
                  className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {busyKey === "install-clamav" ? t("sec.installing") : t("sec.installBtn")}
                </button>
              )}
              {clamav && clamav.status.installed && canOperate && (
                <button
                  type="button"
                  disabled={busyKey === "clam-db"}
                  onClick={() => void handleUpdateClamDb()}
                  className="flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-xs text-zinc-200 hover:border-emerald-500/40 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {t("sec.clamUpdateDb")}
                </button>
              )}
              {toolbarRefreshBtn}
            </div>
          </div>

          {clamav && !clamav.status.installed ? (
            <div className="rounded-lg border border-dashed border-zinc-800 p-8 text-center text-xs text-zinc-400">
              {t("sec.clamNotInstalledDesc")}
            </div>
          ) : (
            clamav && (
              <>
                {canOperate && (
                  <form
                    onSubmit={(e) => void handleStartClamScan(e)}
                    className="space-y-2.5 rounded-lg border border-zinc-800 bg-zinc-900/50 p-4"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      {["/var/www", "/opt", "/tmp", "/home"].map((preset) => (
                        <button
                          key={preset}
                          type="button"
                          onClick={() => setScanPathInput(preset)}
                          className={`rounded border px-2 py-0.5 font-mono text-[11px] transition ${
                            scanPathInput === preset
                              ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                              : "border-zinc-800 bg-zinc-950 text-zinc-400 hover:text-zinc-200"
                          }`}
                        >
                          {preset}
                        </button>
                      ))}
                    </div>
                    <div className="flex flex-wrap gap-2">
                      <input
                        value={scanPathInput}
                        onChange={(e) => setScanPathInput(e.target.value)}
                        placeholder={t("sec.clamScanPathPlaceholder")}
                        className="min-w-[240px] flex-1 rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 font-mono text-xs text-zinc-100"
                      />
                      <button
                        type="submit"
                        disabled={busyKey === "clam-scan" || !scanPathInput.trim()}
                        className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                      >
                        <FolderSearch className="h-3.5 w-3.5" />
                        {t("sec.clamScanNow")}
                      </button>
                    </div>
                  </form>
                )}

                {/* Scan History + Threat Quarantine Actions */}
                <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                  <h4 className="mb-3 text-xs font-semibold text-zinc-200">
                    {t("sec.clamScansTitle")}
                  </h4>
                  {clamav.scans.length === 0 ? (
                    <div className="py-6 text-center text-xs text-zinc-500">
                      {t("sec.clamNoScans")}
                    </div>
                  ) : (
                    <div className="space-y-2.5">
                      {clamav.scans.map((scan) => (
                        <div
                          key={scan.id}
                          className="rounded-lg border border-zinc-800 bg-zinc-950/70 p-3 text-xs"
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-2 font-mono">
                              <span
                                className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                  scan.status === "clean"
                                    ? "bg-emerald-500/15 text-emerald-300"
                                    : scan.status === "infected"
                                      ? "bg-red-500/20 text-red-300"
                                      : scan.status === "running"
                                        ? "bg-sky-500/15 text-sky-300"
                                        : "bg-amber-500/15 text-amber-300"
                                }`}
                              >
                                {scan.status.toUpperCase()}
                              </span>
                              <span className="text-zinc-100">{scan.target_path}</span>
                            </div>
                            <span className="font-mono text-[11px] text-zinc-500">
                              {scan.summary || formatUnixTime(scan.started_at)} ·{" "}
                              {formatUnixTime(scan.started_at)}
                            </span>
                          </div>

                          {scan.threats.length > 0 && (
                            <div className="mt-2 space-y-1.5 border-t border-zinc-800/80 pt-2">
                              {scan.threats.map((th) => (
                                <div
                                  key={`${th.file_path}-${th.signature}`}
                                  className="flex flex-wrap items-center justify-between gap-2 rounded bg-red-500/10 px-2.5 py-1.5 font-mono text-[11px]"
                                >
                                  <div className="min-w-0 flex-1">
                                    <span className="text-red-300">{th.file_path}</span>
                                    <span className="ml-2 text-amber-300">[{th.signature}]</span>
                                  </div>
                                  {canOperate && (
                                    <button
                                      type="button"
                                      disabled={busyKey === `quarantine-${th.file_path}`}
                                      onClick={() =>
                                        void handleQuarantineFile(th.file_path, th.signature)
                                      }
                                      className="rounded border border-red-500/40 bg-red-600/20 px-2 py-0.5 text-[11px] text-red-200 hover:bg-red-600/35"
                                    >
                                      {t("sec.clamQuarantineFile")}
                                    </button>
                                  )}
                                </div>
                              ))}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* Quarantine Vault */}
                <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-4">
                  <h4 className="mb-3 text-xs font-semibold text-zinc-200">
                    {t("sec.clamQuarantineTitle", { count: clamav.quarantine.length })}
                  </h4>
                  {clamav.quarantine.length === 0 ? (
                    <div className="py-5 text-center text-xs text-zinc-500">
                      {t("sec.clamNoQuarantine")}
                    </div>
                  ) : (
                    <div className="overflow-x-auto rounded border border-zinc-800">
                      <table className="w-full text-left text-xs">
                        <thead className="bg-zinc-900 text-zinc-400">
                          <tr>
                            <th className="px-3 py-2">Original Path</th>
                            <th className="px-3 py-2">Signature</th>
                            <th className="px-3 py-2 whitespace-nowrap">Size</th>
                            <th className="px-3 py-2 whitespace-nowrap">Time</th>
                            {canOperate && <th className="px-3 py-2 text-right">Actions</th>}
                          </tr>
                        </thead>
                        <tbody className="divide-y divide-zinc-800 font-mono text-[11px]">
                          {clamav.quarantine.map((q) => (
                            <tr key={q.id} className="hover:bg-zinc-900/50">
                              <td className="px-3 py-2 text-zinc-200">{q.original_path}</td>
                              <td className="px-3 py-2 text-red-300">{q.signature}</td>
                              <td className="px-3 py-2 text-zinc-400 whitespace-nowrap">
                                {formatBytes(q.size_bytes)}
                              </td>
                              <td className="px-3 py-2 text-zinc-500 whitespace-nowrap">
                                {formatUnixTime(q.quarantined_at)}
                              </td>
                              {canOperate && (
                                <td className="px-3 py-2 text-right whitespace-nowrap">
                                  <div className="inline-flex items-center gap-1.5">
                                    <button
                                      type="button"
                                      disabled={busyKey === `restore-${q.id}`}
                                      onClick={() => void handleRestoreQuarantine(q.id)}
                                      className="flex items-center gap-1 rounded border border-zinc-700 px-2 py-0.5 text-emerald-300 hover:border-emerald-500/40"
                                    >
                                      <RotateCcw className="h-3 w-3" />
                                      {t("sec.clamRestore")}
                                    </button>
                                    {confirmShredId === q.id ? (
                                      <button
                                        type="button"
                                        disabled={busyKey === `shred-${q.id}`}
                                        onClick={() => void handleShredQuarantine(q.id)}
                                        className="rounded bg-red-600 px-2 py-0.5 text-white hover:bg-red-500"
                                      >
                                        {t("sec.clamShred")}
                                      </button>
                                    ) : (
                                      <button
                                        type="button"
                                        title={t("sec.clamConfirmShred")}
                                        onClick={() => setConfirmShredId(q.id)}
                                        className="flex items-center gap-1 rounded border border-zinc-800 px-2 py-0.5 text-zinc-400 hover:border-red-500/40 hover:text-red-300"
                                      >
                                        <Trash2 className="h-3 w-3" />
                                      </button>
                                    )}
                                  </div>
                                </td>
                              )}
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </div>
              </>
            )
          )}
        </div>
      )}
    </div>
  );
}
