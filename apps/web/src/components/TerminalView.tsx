import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { wsUrl } from "../api";

interface TerminalViewProps {
  nodeId: string;
  capabilityMode: string;
  transportMode: string;
}

export function TerminalView({ nodeId, capabilityMode, transportMode }: TerminalViewProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [status, setStatus] = useState<"connecting" | "connected" | "closed" | "error">(
    "connecting",
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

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

    setStatus("connecting");
    setErrorMsg(null);

    const cols = Math.max(40, term.cols || 100);
    const rows = Math.max(12, term.rows || 30);
    const ws = new WebSocket(
      wsUrl(`/api/v1/nodes/${encodeURIComponent(nodeId)}/pty?cols=${cols}&rows=${rows}`),
    );
    ws.binaryType = "arraybuffer";

    ws.onopen = () => {
      setStatus("connected");
      term.focus();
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
      setErrorMsg("WebSocket connection failed");
    };

    ws.onclose = () => {
      setStatus((prev) => (prev === "error" ? "error" : "closed"));
    };

    const encoder = new TextEncoder();
    const dataSub = term.onData((data) => {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(encoder.encode(data));
      }
    });

    const handleResize = () => {
      fitAddon.fit();
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: "resize", cols: term.cols, rows: term.rows }));
      }
    };
    window.addEventListener("resize", handleResize);

    return () => {
      window.removeEventListener("resize", handleResize);
      dataSub.dispose();
      ws.close();
      term.dispose();
    };
  }, [nodeId]);

  const badgeColor =
    status === "connected"
      ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
      : status === "error"
        ? "bg-red-500/15 text-red-300 border-red-500/30"
        : "bg-zinc-800 text-zinc-400 border-zinc-700";

  return (
    <div className="flex h-full flex-col gap-3">
      <div className="flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900/70 px-3.5 py-2 text-xs">
        <div className="flex items-center gap-2.5">
          <span className={`rounded border px-2 py-0.5 font-medium uppercase ${badgeColor}`}>
            {status}
          </span>
          <span className="text-zinc-400">
            Transport: <strong className="text-zinc-200">{transportMode}</strong> · Local Mode:{" "}
            <strong className="text-zinc-200">{capabilityMode}</strong>
          </span>
        </div>
        {errorMsg && <span className="text-red-400">{errorMsg}</span>}
      </div>
      <div
        ref={containerRef}
        className="min-h-[420px] flex-1 overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950"
      />
    </div>
  );
}
