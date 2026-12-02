import { useState } from "react";
import { AlertTriangle, Check, Sparkles } from "lucide-react";
import { api, ApiError, type CopilotDiagnosis, type CopilotProposal } from "../api";

interface CopilotViewProps {
  nodeId: string;
}

export function CopilotView({ nodeId }: CopilotViewProps) {
  const [prompt, setPrompt] = useState("Audit host health and security posture");
  const [targetFile, setTargetFile] = useState("");
  const [loading, setLoading] = useState(false);
  const [diagnosis, setDiagnosis] = useState<CopilotDiagnosis | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [applyStatus, setApplyStatus] = useState<Record<string, string>>({});

  const runDiagnosis = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoading(true);
    setError(null);
    setApplyStatus({});
    try {
      const res = await api.copilotDiagnose(nodeId, prompt, targetFile.trim() || undefined);
      setDiagnosis(res);
    } catch (err) {
      setError(err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err));
    } finally {
      setLoading(false);
    }
  };

  const approveAndApply = async (proposal: CopilotProposal) => {
    setApplyStatus((prev) => ({ ...prev, [proposal.target_path]: "Applying…" }));
    try {
      const res = await api.writeFile(
        nodeId,
        proposal.target_path,
        proposal.proposed_content,
        proposal.expected_sha256,
      );
      setApplyStatus((prev) => ({
        ...prev,
        [proposal.target_path]: `Approved & applied atomically (sha256: ${res.new_sha256.slice(0, 12)}…)`,
      }));
    } catch (err) {
      const msg = err instanceof ApiError ? `[${err.code}] ${err.message}` : String(err);
      setApplyStatus((prev) => ({ ...prev, [proposal.target_path]: msg }));
    }
  };

  return (
    <div className="space-y-4">
      <form
        onSubmit={(e) => void runDiagnosis(e)}
        className="space-y-3 rounded-lg border border-zinc-800 bg-zinc-900/60 p-4"
      >
        <div className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
          <Sparkles className="h-4 w-4 text-emerald-400" />
          AI Ops Copilot (Read-Only Diagnosis → Diff → Human Approval)
        </div>
        <p className="text-xs text-zinc-400">
          Runs strictly in the control plane (never inside the agent). Proposals require your
          explicit approval and remain bounded by the node&apos;s local capability mode.
        </p>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-12">
          <input
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            required
            placeholder="Describe what you want diagnosed..."
            className="rounded border border-zinc-700 bg-zinc-950 px-3 py-2 text-xs md:col-span-7"
          />
          <input
            value={targetFile}
            onChange={(e) => setTargetFile(e.target.value)}
            placeholder="Optional file path (e.g. /opt/stacks/web/compose.yaml)"
            className="rounded border border-zinc-700 bg-zinc-950 px-3 py-2 font-mono text-xs md:col-span-3"
          />
          <button
            type="submit"
            disabled={loading}
            className="rounded bg-emerald-600 px-4 py-2 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50 md:col-span-2"
          >
            {loading ? "Diagnosing..." : "Diagnose"}
          </button>
        </div>

        {error && <div className="text-xs text-red-400">{error}</div>}
      </form>

      {diagnosis && (
        <div className="space-y-4">
          <div className="rounded-lg border border-zinc-800 bg-zinc-900/40 p-4 text-xs text-zinc-300">
            <span className="mr-2 rounded bg-zinc-800 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
              {diagnosis.engine}
            </span>
            {diagnosis.summary}
          </div>

          <div className="space-y-2">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500">
              Findings ({diagnosis.findings.length})
            </h3>
            {diagnosis.findings.map((f, i) => (
              <div
                key={i}
                className="flex items-start gap-2.5 rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 text-xs"
              >
                <AlertTriangle
                  className={`mt-0.5 h-4 w-4 shrink-0 ${
                    f.severity === "critical"
                      ? "text-red-400"
                      : f.severity === "warn"
                        ? "text-amber-400"
                        : "text-sky-400"
                  }`}
                />
                <div>
                  <div className="font-medium text-zinc-100">{f.title}</div>
                  <div className="mt-0.5 text-zinc-400">{f.detail}</div>
                </div>
              </div>
            ))}
          </div>

          {diagnosis.proposals.length > 0 && (
            <div className="space-y-3">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500">
                Proposed Changes (Approval Required)
              </h3>
              {diagnosis.proposals.map((p) => (
                <div
                  key={p.target_path}
                  className="overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-800 bg-zinc-900 px-3 py-2 text-xs">
                    <div>
                      <span className="font-semibold text-zinc-100">{p.title}</span>
                      <span className="ml-2 font-mono text-[11px] text-zinc-400">
                        {p.target_path}
                      </span>
                    </div>
                    <button
                      onClick={() => void approveAndApply(p)}
                      className="flex items-center gap-1 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500"
                    >
                      <Check className="h-3.5 w-3.5" />
                      Approve & Apply
                    </button>
                  </div>
                  <pre className="max-h-60 overflow-auto p-3 font-mono text-[11px]">
                    {p.unified_diff.split("\n").map((line, idx) => (
                      <div
                        key={idx}
                        className={
                          line.startsWith("+") && !line.startsWith("+++")
                            ? "bg-emerald-500/15 text-emerald-300"
                            : line.startsWith("-") && !line.startsWith("---")
                              ? "bg-red-500/15 text-red-300"
                              : "text-zinc-400"
                        }
                      >
                        {line}
                      </div>
                    ))}
                  </pre>
                  {applyStatus[p.target_path] && (
                    <div className="border-t border-zinc-800 bg-zinc-900/70 px-3 py-1.5 font-mono text-[11px] text-emerald-300">
                      {applyStatus[p.target_path]}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
