import { useEffect, useState } from "react";
import { ArrowUp, FileText, Folder, RefreshCw, Save } from "lucide-react";
import { api, ApiError, formatBytes, type FileEntry } from "../api";

interface FilesViewProps {
  nodeId: string;
}

export function FilesView({ nodeId }: FilesViewProps) {
  const [cwd, setCwd] = useState("/etc");
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loadingList, setLoadingList] = useState(false);
  const [listError, setListError] = useState<string | null>(null);

  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [content, setContent] = useState("");
  const [originalSha, setOriginalSha] = useState("");
  const [saving, setSaving] = useState(false);
  const [fileStatus, setFileStatus] = useState<{ ok: boolean; text: string } | null>(null);

  const loadDir = async (dirPath: string) => {
    setLoadingList(true);
    setListError(null);
    try {
      const res = await api.listFiles(nodeId, dirPath);
      setCwd(res.path);
      setEntries(res.entries);
    } catch (err) {
      const msg = err instanceof ApiError ? `${err.code}: ${err.message}` : String(err);
      setListError(msg);
      setEntries([]);
    } finally {
      setLoadingList(false);
    }
  };

  useEffect(() => {
    setSelectedPath(null);
    setContent("");
    setOriginalSha("");
    setFileStatus(null);
    void loadDir("/etc");
  }, [nodeId]);

  const openEntry = async (entry: FileEntry) => {
    const fullPath = cwd.endsWith("/") ? `${cwd}${entry.name}` : `${cwd}/${entry.name}`;
    if (entry.is_dir) {
      await loadDir(fullPath);
      return;
    }
    setFileStatus(null);
    try {
      const res = await api.readFile(nodeId, fullPath);
      setSelectedPath(res.path);
      setContent(res.file.content);
      setOriginalSha(res.file.sha256);
    } catch (err) {
      const msg = err instanceof ApiError ? `${err.code}: ${err.message}` : String(err);
      setFileStatus({ ok: false, text: msg });
    }
  };

  const goParent = () => {
    if (cwd === "/") return;
    const parts = cwd.split("/").filter(Boolean);
    parts.pop();
    void loadDir("/" + parts.join("/"));
  };

  const saveFile = async () => {
    if (!selectedPath) return;
    setSaving(true);
    setFileStatus(null);
    try {
      const res = await api.writeFile(nodeId, selectedPath, content, originalSha);
      setOriginalSha(res.new_sha256);
      setFileStatus({ ok: true, text: `Saved atomically (sha256: ${res.new_sha256.slice(0, 12)}…)` });
    } catch (err) {
      const msg = err instanceof ApiError ? `${err.code}: ${err.message}` : String(err);
      setFileStatus({ ok: false, text: msg });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="grid h-full grid-cols-1 gap-4 lg:grid-cols-12">
      <div className="flex flex-col overflow-hidden rounded-lg border border-zinc-800 bg-zinc-900/50 lg:col-span-5">
        <div className="flex items-center gap-2 border-b border-zinc-800 p-2.5">
          <button
            onClick={goParent}
            className="rounded border border-zinc-700 bg-zinc-800 p-1.5 text-zinc-300 hover:bg-zinc-700"
            title="Parent directory"
          >
            <ArrowUp className="h-3.5 w-3.5" />
          </button>
          <input
            value={cwd}
            onChange={(e) => setCwd(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void loadDir(cwd);
            }}
            className="flex-1 rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1 font-mono text-xs text-zinc-100 focus:border-emerald-500 focus:outline-none"
          />
          <button
            onClick={() => void loadDir(cwd)}
            className="rounded border border-zinc-700 bg-zinc-800 p-1.5 text-zinc-300 hover:bg-zinc-700"
            title="Refresh"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loadingList ? "animate-spin" : ""}`} />
          </button>
        </div>

        {listError ? (
          <div className="p-4 text-xs text-red-400">{listError}</div>
        ) : (
          <div className="max-h-[480px] flex-1 divide-y divide-zinc-800/70 overflow-y-auto text-xs">
            {entries.map((entry) => (
              <button
                key={entry.name}
                onClick={() => void openEntry(entry)}
                className="flex w-full items-center justify-between px-3 py-2 text-left hover:bg-zinc-800/70"
              >
                <span className="flex items-center gap-2 truncate font-mono text-zinc-200">
                  {entry.is_dir ? (
                    <Folder className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                  ) : (
                    <FileText className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
                  )}
                  <span className="truncate">{entry.name}</span>
                </span>
                <span className="ml-2 shrink-0 font-mono text-[11px] text-zinc-500">
                  {entry.is_dir ? "dir" : formatBytes(entry.size)}
                </span>
              </button>
            ))}
            {!loadingList && entries.length === 0 && (
              <div className="p-4 text-zinc-500">Directory is empty.</div>
            )}
          </div>
        )}
      </div>

      <div className="flex flex-col overflow-hidden rounded-lg border border-zinc-800 bg-zinc-900/50 lg:col-span-7">
        <div className="flex items-center justify-between border-b border-zinc-800 px-3 py-2">
          <div className="truncate font-mono text-xs text-zinc-300">
            {selectedPath ?? "Select a native config file to inspect or edit"}
          </div>
          {selectedPath && (
            <button
              onClick={() => void saveFile()}
              disabled={saving}
              className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {saving ? "Saving..." : "Atomic Save"}
            </button>
          )}
        </div>
        {fileStatus && (
          <div
            className={`border-b border-zinc-800 px-3 py-1.5 text-xs ${
              fileStatus.ok ? "bg-emerald-950/50 text-emerald-300" : "bg-red-950/50 text-red-300"
            }`}
          >
            {fileStatus.text}
          </div>
        )}
        <textarea
          value={content}
          onChange={(e) => setContent(e.target.value)}
          disabled={!selectedPath}
          spellCheck={false}
          placeholder="Files remain the sole source of truth on the host. Edits use SHA-256 optimistic locking."
          className="min-h-[440px] flex-1 resize-none bg-zinc-950 p-3 font-mono text-xs leading-relaxed text-zinc-100 focus:outline-none disabled:text-zinc-600"
        />
      </div>
    </div>
  );
}
