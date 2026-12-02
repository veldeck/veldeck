import { useEffect, useState } from "react";
import { CheckCircle2, GitBranch, Play, RefreshCw, RotateCcw, ShieldCheck } from "lucide-react";
import { api, ApiError, type CaddyStatus, type ComposeProject, type GitCommit } from "../api";

interface ServicesViewProps {
  nodeId: string;
}

export function ServicesView({ nodeId }: ServicesViewProps) {
  const [section, setSection] = useState<"compose" | "caddy">("compose");

  // Compose state
  const [projects, setProjects] = useState<ComposeProject[]>([]);
  const [projectDir, setProjectDir] = useState("/opt/stacks/demo");
  const [composeOriginal, setComposeOriginal] = useState("");
  const [composeDraft, setComposeDraft] = useState("");
  const [composeSha, setComposeSha] = useState("");
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [composeLog, setComposeLog] = useState<string>("");

  // Caddy state
  const [caddyPath, setCaddyPath] = useState("/etc/caddy/Caddyfile");
  const [caddyOriginal, setCaddyOriginal] = useState("");
  const [caddyDraft, setCaddyDraft] = useState("");
  const [caddySha, setCaddySha] = useState("");
  const [caddyStatus, setCaddyStatus] = useState<CaddyStatus | null>(null);
  const [caddyLog, setCaddyLog] = useState<string>("");

  const [busy, setBusy] = useState(false);

  const loadProjects = async () => {
    try {
      const res = await api.listComposeProjects(nodeId);
      setProjects(res.projects);
      if (res.projects.length > 0) {
        setProjectDir(res.projects[0].project_dir);
      }
    } catch {
      setProjects([]);
    }
  };

  const loadCaddyStatus = async () => {
    try {
      setCaddyStatus(await api.caddyStatus(nodeId));
    } catch (err) {
      setCaddyLog(err instanceof ApiError ? `${err.code}: ${err.message}` : String(err));
    }
  };

  useEffect(() => {
    void loadProjects();
    void loadCaddyStatus();
  }, [nodeId]);

  const loadComposeFile = async (dir: string) => {
    setBusy(true);
    setComposeLog("");
    try {
      const file = await api.readFile(nodeId, `${dir.replace(/\/+$/, "")}/compose.yaml`);
      setComposeOriginal(file.file.content);
      setComposeDraft(file.file.content);
      setComposeSha(file.file.sha256);
      const hist = await api.gitHistory(nodeId, dir).catch(() => ({ commits: [] }));
      setCommits(hist.commits);
    } catch (err) {
      setComposeLog(err instanceof ApiError ? `${err.code}: ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleComposeApply = async (dryRunOnly: boolean, runUp: boolean) => {
    setBusy(true);
    setComposeLog("");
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
        `[${dryRunOnly ? "DRY-RUN OK" : "APPLIED"}] ${res.git_commit ? `git=${res.git_commit} ` : ""}${res.output}`,
      );
    } catch (err) {
      setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleComposeAction = async (action: string) => {
    setBusy(true);
    setComposeLog("");
    try {
      const res = await api.runComposeAction(nodeId, projectDir, action);
      setComposeLog(`exit=${res.exit_code}\n${res.stdout}${res.stderr}`);
    } catch (err) {
      setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRollback = async (hash: string) => {
    setBusy(true);
    try {
      const res = await api.gitRollback(nodeId, projectDir, hash, false);
      setComposeLog(`Rolled back (${res.git_commit}): ${res.output}`);
      await loadComposeFile(projectDir);
    } catch (err) {
      setComposeLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  const loadCaddyFile = async () => {
    setBusy(true);
    setCaddyLog("");
    try {
      const res = await api.readFile(nodeId, caddyPath);
      setCaddyOriginal(res.file.content);
      setCaddyDraft(res.file.content);
      setCaddySha(res.file.sha256);
    } catch (err) {
      setCaddyLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCaddyApply = async (dryRunOnly: boolean, reload: boolean) => {
    setBusy(true);
    setCaddyLog("");
    try {
      const res = await api.applyCaddyfile(nodeId, {
        caddyfile_path: caddyPath,
        content: caddyDraft,
        expected_sha256: caddySha,
        dry_run_only: dryRunOnly,
        reload,
      });
      if (res.applied) {
        setCaddyOriginal(caddyDraft);
        setCaddySha(res.new_sha256);
      }
      setCaddyLog(
        `[${dryRunOnly ? "VALIDATED" : "APPLIED"}] ${res.git_commit ? `git=${res.git_commit} ` : ""}${res.output}`,
      );
      await loadCaddyStatus();
    } catch (err) {
      setCaddyLog(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <button
          onClick={() => setSection("compose")}
          className={`rounded-md px-3 py-1.5 text-xs font-medium ${
            section === "compose"
              ? "bg-emerald-600 text-white"
              : "border border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-zinc-200"
          }`}
        >
          Docker / Podman Compose
        </button>
        <button
          onClick={() => setSection("caddy")}
          className={`rounded-md px-3 py-1.5 text-xs font-medium ${
            section === "caddy"
              ? "bg-emerald-600 text-white"
              : "border border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-zinc-200"
          }`}
        >
          Caddyfile & Read-Only Status
        </button>
      </div>

      {section === "compose" ? (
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
                onClick={() => void loadComposeFile(projectDir)}
                disabled={busy}
                className="rounded border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-700"
              >
                Load compose.yaml
              </button>
              <button
                onClick={() => void handleComposeApply(true, false)}
                disabled={busy || !composeDraft}
                className="flex items-center gap-1 rounded border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 text-xs text-sky-300 hover:bg-sky-500/20"
              >
                <ShieldCheck className="h-3.5 w-3.5" />
                Validate
              </button>
              <button
                onClick={() => void handleComposeApply(false, true)}
                disabled={busy || !composeDraft}
                className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
              >
                <CheckCircle2 className="h-3.5 w-3.5" />
                Commit & Up
              </button>
            </div>

            {projects.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {projects.map((p) => (
                  <button
                    key={p.project_dir}
                    onClick={() => {
                      setProjectDir(p.project_dir);
                      void loadComposeFile(p.project_dir);
                    }}
                    className="rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1 font-mono text-[11px] text-zinc-300 hover:border-emerald-500/50"
                  >
                    {p.name}
                  </button>
                ))}
              </div>
            )}

            <textarea
              value={composeDraft}
              onChange={(e) => setComposeDraft(e.target.value)}
              rows={14}
              spellCheck={false}
              placeholder="services:&#10;  app:&#10;    image: caddy:2.9&#10;    restart: unless-stopped"
              className="w-full rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />

            {composeDraft !== composeOriginal && (
              <DiffPreview before={composeOriginal} after={composeDraft} />
            )}

            <div className="flex flex-wrap gap-2">
              {(["ps", "logs", "restart", "pull", "down"] as const).map((act) => (
                <button
                  key={act}
                  onClick={() => void handleComposeAction(act)}
                  disabled={busy}
                  className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 font-mono text-xs text-zinc-300 hover:bg-zinc-800"
                >
                  <Play className="h-3 w-3" />
                  compose {act}
                </button>
              ))}
            </div>

            {composeLog && (
              <pre className="max-h-56 overflow-auto rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] whitespace-pre-wrap text-zinc-300">
                {composeLog}
              </pre>
            )}
          </div>

          <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 lg:col-span-4">
            <h3 className="mb-3 flex items-center gap-1.5 text-xs font-semibold text-zinc-300">
              <GitBranch className="h-3.5 w-3.5 text-emerald-400" />
              Git History & Rollback
            </h3>
            <div className="space-y-2">
              {commits.map((c) => (
                <div
                  key={c.hash}
                  className="rounded border border-zinc-800 bg-zinc-950 p-2.5 text-xs"
                >
                  <div className="flex items-center justify-between font-mono text-[11px]">
                    <span className="text-emerald-400">{c.hash.slice(0, 7)}</span>
                    <button
                      onClick={() => void handleRollback(c.hash)}
                      className="flex items-center gap-1 text-zinc-400 hover:text-amber-300"
                    >
                      <RotateCcw className="h-3 w-3" />
                      Rollback
                    </button>
                  </div>
                  <p className="mt-1 text-zinc-200">{c.message}</p>
                  <p className="mt-0.5 text-[10px] text-zinc-500">
                    {new Date(c.timestamp_unix_secs * 1000).toLocaleString()}
                  </p>
                </div>
              ))}
              {commits.length === 0 && (
                <p className="text-xs text-zinc-500">
                  Load a stack or apply a change to create Git history snapshots.
                </p>
              )}
            </div>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <div className="space-y-3 lg:col-span-8">
            <div className="flex flex-wrap items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
              <input
                value={caddyPath}
                onChange={(e) => setCaddyPath(e.target.value)}
                className="flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs"
              />
              <button
                onClick={() => void loadCaddyFile()}
                disabled={busy}
                className="rounded border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-700"
              >
                Load Caddyfile
              </button>
              <button
                onClick={() => void handleCaddyApply(true, false)}
                disabled={busy || !caddyDraft}
                className="rounded border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 text-xs text-sky-300 hover:bg-sky-500/20"
              >
                Validate
              </button>
              <button
                onClick={() => void handleCaddyApply(false, true)}
                disabled={busy || !caddyDraft}
                className="rounded bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500"
              >
                Commit & Reload
              </button>
            </div>

            <textarea
              value={caddyDraft}
              onChange={(e) => setCaddyDraft(e.target.value)}
              rows={14}
              spellCheck={false}
              placeholder="example.com {&#10;    reverse_proxy 127.0.0.1:8080&#10;}"
              className="w-full rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
            />

            {caddyDraft !== caddyOriginal && (
              <DiffPreview before={caddyOriginal} after={caddyDraft} />
            )}

            {caddyLog && (
              <pre className="rounded-lg border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] whitespace-pre-wrap text-zinc-300">
                {caddyLog}
              </pre>
            )}
          </div>

          <div className="space-y-3 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 lg:col-span-4">
            <div className="flex items-center justify-between">
              <h3 className="text-xs font-semibold text-zinc-300">
                Caddy Admin API (Read-Only)
              </h3>
              <button
                onClick={() => void loadCaddyStatus()}
                className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </button>
            </div>
            {caddyStatus ? (
              <div className="space-y-2 font-mono text-xs">
                <div className="flex justify-between">
                  <span className="text-zinc-500">Endpoint</span>
                  <span className="text-zinc-200">{caddyStatus.admin_addr}</span>
                </div>
                <div className="flex justify-between">
                  <span className="text-zinc-500">Status</span>
                  <span className={caddyStatus.reachable ? "text-emerald-400" : "text-zinc-500"}>
                    {caddyStatus.reachable ? "reachable" : "unreachable"}
                  </span>
                </div>
                <div className="text-[11px] text-zinc-400">{caddyStatus.config_summary}</div>
                <pre className="max-h-60 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 text-[11px] text-zinc-300">
                  {caddyStatus.upstreams_json}
                </pre>
              </div>
            ) : (
              <p className="text-xs text-zinc-500">Checking local Caddy Admin API…</p>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function DiffPreview({ before, after }: { before: string; after: string }) {
  const oldLines = before.split("\n");
  const newLines = after.split("\n");
  const max = Math.max(oldLines.length, newLines.length);
  const rows: { kind: "same" | "del" | "add"; text: string }[] = [];
  for (let i = 0; i < max; i++) {
    const a = oldLines[i];
    const b = newLines[i];
    if (a === b && a !== undefined) {
      rows.push({ kind: "same", text: a });
    } else {
      if (a !== undefined) rows.push({ kind: "del", text: a });
      if (b !== undefined) rows.push({ kind: "add", text: b });
    }
  }
  return (
    <div className="overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950">
      <div className="border-b border-zinc-800 bg-zinc-900 px-3 py-1.5 text-[11px] font-medium text-zinc-400">
        Live Diff Preview
      </div>
      <div className="max-h-48 overflow-auto font-mono text-[11px]">
        {rows.map((r, idx) => (
          <div
            key={idx}
            className={`px-3 py-0.5 whitespace-pre ${
              r.kind === "add"
                ? "bg-emerald-500/15 text-emerald-300"
                : r.kind === "del"
                  ? "bg-red-500/15 text-red-300"
                  : "text-zinc-500"
            }`}
          >
            {r.kind === "add" ? "+ " : r.kind === "del" ? "- " : "  "}
            {r.text}
          </div>
        ))}
      </div>
    </div>
  );
}
