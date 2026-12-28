import { useEffect, useRef, useState } from "react";
import { Bookmark, Eraser, Maximize2, Plus, RefreshCw, Trash2, X } from "lucide-react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { wsUrl } from "../api";
import { useI18n } from "../i18n";

interface TerminalSnippet {
  id: string;
  label: string;
  command: string;
  builtin?: boolean;
}

const CUSTOM_SNIPPETS_KEY = "veldeck_terminal_snippets";

const BUILTIN_SNIPPETS: TerminalSnippet[] = [
  { id: "df", label: "df -h", command: "df -hT", builtin: true },
  {
    id: "du-root",
    label: "Top dirs (/var)",
    command: "du -h --max-depth=1 /var 2>/dev/null | sort -hr | head -n 15",
    builtin: true,
  },
  { id: "ss-summary", label: "ss -s", command: "ss -s", builtin: true },
  {
    id: "journal-err",
    label: "journalctl errors",
    command: "journalctl -p err -n 50 --no-pager",
    builtin: true,
  },
  {
    id: "docker-stats",
    label: "docker stats",
    command: "docker stats --no-stream",
    builtin: true,
  },
  {
    id: "top-mem",
    label: "Top 10 MEM",
    command: "ps aux --sort=-%mem | head -n 11",
    builtin: true,
  },
  {
    id: "big-files",
    label: "Files > 100M",
    command: "find /var /opt -xdev -type f -size +100M -exec ls -lh {} + 2>/dev/null | head -n 20",
    builtin: true,
  },
  {
    id: "ssh-failed",
    label: "Failed SSH logins",
    command: "journalctl -u ssh -u sshd -n 40 --no-pager 2>/dev/null | grep -iE 'fail|invalid' || tail -n 30 /var/log/auth.log 2>/dev/null",
    builtin: true,
  },
];

function loadCustomSnippets(): TerminalSnippet[] {
  try {
    const raw = window.localStorage.getItem(CUSTOM_SNIPPETS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

interface TerminalViewProps {
  nodeId: string;
  capabilityMode: string;
  transportMode: string;
  active?: boolean;
  compact?: boolean;
  onMaximize?: () => void;
  onClose?: () => void;
  pendingCommand?: { id: number; command: string } | null;
  onCommandConsumed?: () => void;
}

export function TerminalView({
  nodeId,
  capabilityMode,
  transportMode,
  active = true,
  compact = false,
  onMaximize,
  onClose,
  pendingCommand,
  onCommandConsumed,
}: TerminalViewProps) {
  const { t } = useI18n();
  const containerRef = useRef<HTMLDivElement | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const handleResizeRef = useRef<(() => void) | null>(null);
  const encoderRef = useRef(new TextEncoder());
  const pendingCmdRef = useRef<{ id: number; command: string } | null>(null);
  pendingCmdRef.current = pendingCommand ?? null;

  const [sessionNonce, setSessionNonce] = useState(0);
  const [status, setStatus] = useState<"connecting" | "connected" | "closed" | "error">(
    "connecting",
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [snippetsOpen, setSnippetsOpen] = useState(false);
  const [customSnippets, setCustomSnippets] = useState<TerminalSnippet[]>(loadCustomSnippets);
  const [newLabel, setNewLabel] = useState("");
  const [newCmd, setNewCmd] = useState("");

  const sendCommandText = (cmd: string) => {
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      const payload = cmd.endsWith("\n") ? cmd : `${cmd}\n`;
      ws.send(encoderRef.current.encode(payload));
      termRef.current?.focus();
      return true;
    }
    return false;
  };

  useEffect(() => {
    if (!containerRef.current) return;

    const term = new Terminal({
      cursorBlink: true,
      fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, Menlo, monospace",
      fontSize: 13,
      theme: {
        background: "#09090b",
        foreground: "#e4e4e7",
        cursor: "#34d399",
        selectionBackground: "#10b98140",
      },
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(containerRef.current);
    fitAddon.fit();
    fitAddonRef.current = fitAddon;
    termRef.current = term;

    setStatus("connecting");
    setErrorMsg(null);

    const cols = Math.max(40, term.cols || 100);
    const rows = Math.max(12, term.rows || 30);
    const ws = new WebSocket(
      wsUrl(`/api/v1/nodes/${encodeURIComponent(nodeId)}/pty?cols=${cols}&rows=${rows}`),
    );
    ws.binaryType = "arraybuffer";
    wsRef.current = ws;

    ws.onopen = () => {
      setStatus("connected");
      term.focus();
      if (pendingCmdRef.current) {
        const cmd = pendingCmdRef.current.command;
        const payload = cmd.endsWith("\n") ? cmd : `${cmd}\n`;
        ws.send(encoderRef.current.encode(payload));
        onCommandConsumed?.();
      }
    };

    ws.onmessage = (evt) => {
      if (evt.data instanceof ArrayBuffer) {
        term.write(new Uint8Array(evt.data));
      } else if (typeof evt.data === "string") {
        try {
          const parsed = JSON.parse(evt.data);
          if (parsed.type === "error") {
            setStatus("error");
            setErrorMsg(`${parsed.code}: ${parsed.message}`);
            term.writeln(`\r\n\x1b[31m[${parsed.code}] ${parsed.message}\x1b[0m`);
          } else if (parsed.type === "exit") {
            setStatus("closed");
            term.writeln(`\r\n\x1b[90m[session exited with code ${parsed.code}]\x1b[0m`);
          }
        } catch {
          term.write(evt.data);
        }
      }
    };

    ws.onerror = () => {
      setStatus("error");
      setErrorMsg(t("term.wsFailed"));
    };

    ws.onclose = () => {
      setStatus((prev) => (prev === "error" ? "error" : "closed"));
    };

    const dataSub = term.onData((data) => {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(encoderRef.current.encode(data));
      }
    });

    const handleResize = () => {
      const el = containerRef.current;
      if (!el || el.offsetWidth === 0 || el.offsetHeight === 0) {
        return;
      }
      try {
        fitAddon.fit();
        if (ws.readyState === WebSocket.OPEN) {
          ws.send(JSON.stringify({ type: "resize", cols: term.cols, rows: term.rows }));
        }
      } catch {
        // ignore transient layout zero-size measurements
      }
    };
    handleResizeRef.current = handleResize;
    window.addEventListener("resize", handleResize);

    let rafId = 0;
    const ro = new ResizeObserver(() => {
      window.cancelAnimationFrame(rafId);
      rafId = window.requestAnimationFrame(handleResize);
    });
    ro.observe(containerRef.current);

    return () => {
      window.cancelAnimationFrame(rafId);
      ro.disconnect();
      window.removeEventListener("resize", handleResize);
      dataSub.dispose();
      ws.close();
      wsRef.current = null;
      fitAddonRef.current = null;
      handleResizeRef.current = null;
      termRef.current = null;
      term.dispose();
    };
  }, [nodeId, sessionNonce]);

  useEffect(() => {
    if (!active) return;
    const raf = window.requestAnimationFrame(() => {
      handleResizeRef.current?.();
      termRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(raf);
  }, [active]);

  useEffect(() => {
    if (!pendingCommand) return;
    if (sendCommandText(pendingCommand.command)) {
      onCommandConsumed?.();
    }
  }, [pendingCommand?.id]);

  const addSnippet = (e: React.FormEvent) => {
    e.preventDefault();
    const label = newLabel.trim();
    const command = newCmd.trim();
    if (!label || !command) return;
    const next = [...customSnippets, { id: `custom-${Date.now()}`, label, command }];
    setCustomSnippets(next);
    window.localStorage.setItem(CUSTOM_SNIPPETS_KEY, JSON.stringify(next));
    setNewLabel("");
    setNewCmd("");
  };

  const removeCustomSnippet = (id: string) => {
    const next = customSnippets.filter((s) => s.id !== id);
    setCustomSnippets(next);
    window.localStorage.setItem(CUSTOM_SNIPPETS_KEY, JSON.stringify(next));
  };

  const badgeColor =
    status === "connected"
      ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
      : status === "error"
        ? "bg-red-500/15 text-red-300 border-red-500/30"
        : "bg-zinc-800 text-zinc-400 border-zinc-700";

  const statusText =
    status === "connected"
      ? t("term.statusConnected")
      : status === "error"
        ? t("term.statusError")
        : status === "closed"
          ? t("term.statusClosed")
          : t("term.statusConnecting");

  const allSnippets = [...BUILTIN_SNIPPETS, ...customSnippets];

  return (
    <div className={`relative flex h-full flex-col ${compact ? "gap-0" : "gap-3"}`}>
      <div
        className={`flex flex-wrap items-center justify-between gap-2 border border-zinc-800 bg-zinc-900/70 px-3 text-xs ${
          compact ? "border-x-0 border-t-0 py-1.5" : "rounded-lg py-2"
        }`}
      >
        <div className="flex items-center gap-2.5">
          <span className={`rounded border px-2 py-0.5 font-medium ${badgeColor}`}>
            {statusText}
          </span>
          <span className="hidden sm:inline text-zinc-400">
            {t("term.transport")}: <strong className="text-zinc-200">{transportMode}</strong> ·{" "}
            {t("term.localMode")}: <strong className="text-zinc-200">{capabilityMode}</strong>
          </span>
          {errorMsg && <span className="text-red-400">{errorMsg}</span>}
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setSnippetsOpen((v) => !v)}
            className={`flex items-center gap-1 rounded border px-2 py-1 text-[11px] transition ${
              snippetsOpen
                ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                : "border-zinc-700 bg-zinc-900 text-zinc-300 hover:bg-zinc-800"
            }`}
          >
            <Bookmark className="h-3 w-3" />
            {t("term.snippets")}
          </button>
          <button
            type="button"
            onClick={() => termRef.current?.clear()}
            title={t("term.clear")}
            className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
          >
            <Eraser className="h-3 w-3" />
            <span className="hidden md:inline">{t("term.clear")}</span>
          </button>
          <button
            type="button"
            onClick={() => setSessionNonce((n) => n + 1)}
            className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
          >
            <RefreshCw className="h-3 w-3" />
            {t("term.reconnect")}
          </button>
          {onMaximize && (
            <button
              type="button"
              onClick={onMaximize}
              title={t("drawer.maximize")}
              className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
            >
              <Maximize2 className="h-3.5 w-3.5" />
            </button>
          )}
          {onClose && (
            <button
              type="button"
              onClick={onClose}
              title={t("drawer.close")}
              className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      {snippetsOpen && (
        <div className="z-20 border-b border-zinc-800 bg-zinc-900/95 p-3 text-xs shadow-xl">
          <div className="mb-2 flex items-center justify-between">
            <span className="font-medium text-zinc-200">{t("term.snippetsTitle")}</span>
            <button
              type="button"
              onClick={() => setSnippetsOpen(false)}
              className="text-zinc-400 hover:text-zinc-100"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {allSnippets.map((snip) => (
              <div key={snip.id} className="inline-flex items-center rounded border border-zinc-700 bg-zinc-950">
                <button
                  type="button"
                  title={snip.command}
                  onClick={() => {
                    sendCommandText(snip.command);
                    setSnippetsOpen(false);
                  }}
                  className="px-2 py-1 font-mono text-[11px] text-zinc-200 hover:bg-zinc-800 hover:text-emerald-300"
                >
                  {snip.label}
                </button>
                {!snip.builtin && (
                  <button
                    type="button"
                    onClick={() => removeCustomSnippet(snip.id)}
                    className="border-l border-zinc-800 px-1.5 py-1 text-zinc-500 hover:text-red-400"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                )}
              </div>
            ))}
          </div>
          <form onSubmit={addSnippet} className="mt-2.5 flex flex-wrap gap-1.5">
            <input
              value={newLabel}
              onChange={(e) => setNewLabel(e.target.value)}
              placeholder={t("term.snippetNamePlaceholder")}
              className="w-40 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-100"
            />
            <input
              value={newCmd}
              onChange={(e) => setNewCmd(e.target.value)}
              placeholder={t("term.snippetCmdPlaceholder")}
              className="min-w-[200px] flex-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-100"
            />
            <button
              type="submit"
              className="flex items-center gap-1 rounded bg-emerald-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-emerald-500"
            >
              <Plus className="h-3 w-3" />
              {t("term.snippetAdd")}
            </button>
          </form>
        </div>
      )}

      <div
        ref={containerRef}
        className={`flex-1 overflow-hidden bg-zinc-950 ${
          compact
            ? "min-h-[120px] px-1 pt-1"
            : "min-h-[420px] rounded-lg border border-zinc-800"
        }`}
      />
    </div>
  );
}
