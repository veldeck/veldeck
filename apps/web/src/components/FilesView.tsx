import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  Check,
  ChevronRight,
  Copy,
  Download,
  Edit3,
  FileText,
  Folder,
  FolderPlus,
  Loader2,
  Lock,
  RefreshCw,
  Save,
  Search,
  Terminal as TerminalIcon,
  Trash2,
  Upload,
} from "lucide-react";
import { api, ApiError, formatBytes, type FileEntry } from "../api";
import { useI18n } from "../i18n";
import { useTasks } from "../tasks";

interface FilesViewProps {
  nodeId: string;
  nodeName?: string;
  initialPath?: string;
  transportMode?: "agent" | "ssh";
  canOperate?: boolean;
  onOpenTerminalAtPath?: (path: string) => void;
}

type FileSortKey = "name" | "size" | "modified";

function arrayBufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

export function FilesView({
  nodeId,
  nodeName,
  initialPath,
  transportMode = "ssh",
  canOperate = true,
  onOpenTerminalAtPath,
}: FilesViewProps) {
  const { t } = useI18n();
  const { runTask, isBusy } = useTasks();
  const [cwd, setCwd] = useState(initialPath || "/etc");
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loadingList, setLoadingList] = useState(false);
  const [listError, setListError] = useState<string | null>(null);

  const [filterQuery, setFilterQuery] = useState("");
  const [showHidden, setShowHidden] = useState(false);
  const [sortKey, setSortKey] = useState<FileSortKey>("name");
  const [sortDir, setSortDir] = useState<"asc" | "desc">("asc");

  const [creatingDir, setCreatingDir] = useState(false);
  const [newDirName, setNewDirName] = useState("");
  const [renamingEntry, setRenamingEntry] = useState<string | null>(null);
  const [renameTarget, setRenameTarget] = useState("");
  const [chmodEntry, setChmodEntry] = useState<string | null>(null);
  const [chmodTarget, setChmodTarget] = useState("0644");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState(initialPath || "/etc");
  const uploadInputRef = useRef<HTMLInputElement | null>(null);

  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [content, setContent] = useState("");
  const [savedContent, setSavedContent] = useState("");
  const [originalSha, setOriginalSha] = useState("");
  const [saving, setSaving] = useState(false);
  const [copiedPath, setCopiedPath] = useState(false);
  const [fileStatus, setFileStatus] = useState<{ ok: boolean; text: string } | null>(null);

  const isSsh = transportMode === "ssh";

  const joinPath = (dir: string, name: string) =>
    dir.endsWith("/") ? `${dir}${name}` : `${dir}/${name}`;

  const loadDir = async (dirPath: string) => {
    setLoadingList(true);
    setListError(null);
    setConfirmDelete(null);
    setRenamingEntry(null);
    setChmodEntry(null);
    setEditingPath(false);
    try {
      const res = await api.listFiles(nodeId, dirPath);
      setCwd(res.path);
      setPathDraft(res.path);
      setEntries(res.entries);
    } catch (err) {
      const msg = err instanceof ApiError ? `${err.code}: ${err.message}` : String(err);
      setListError(msg);
      setEntries([]);
    } finally {
      setLoadingList(false);
    }
  };

  const prevInitialPathRef = useRef<string | undefined>(initialPath);

  useEffect(() => {
    setSelectedPath(null);
    setContent("");
    setSavedContent("");
    setOriginalSha("");
    setFileStatus(null);
    prevInitialPathRef.current = initialPath;
    void loadDir(initialPath || "/etc");
  }, [nodeId]);

  useEffect(() => {
    if (!initialPath || initialPath === prevInitialPathRef.current) return;
    prevInitialPathRef.current = initialPath;
    if (initialPath !== cwd) {
      void loadDir(initialPath);
    }
  }, [initialPath]);

  const openEntry = async (entry: FileEntry) => {
    const fullPath = joinPath(cwd, entry.name);
    if (entry.is_dir) {
      await loadDir(fullPath);
      return;
    }
    setFileStatus(null);
    try {
      const res = await api.readFile(nodeId, fullPath);
      setSelectedPath(res.path);
      setContent(res.file.content);
      setSavedContent(res.file.content);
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
    const targetPath = selectedPath;
    setSaving(true);
    setFileStatus(null);
    await runTask(
      {
        key: `file-save-${nodeId}-${targetPath}`,
        title: `${t("files.atomicSave")} · ${targetPath.split("/").pop() || targetPath}`,
        category: "files",
        target: targetPath,
        nodeId,
        nodeName,
        successResult: (res) => ({
          summary: t("files.savedToast", { sha: res.new_sha256.slice(0, 12) }),
          output: `SHA-256: ${res.new_sha256}`,
        }),
      },
      async () => {
        try {
          const res = await api.writeFile(nodeId, targetPath, content, originalSha);
          setOriginalSha(res.new_sha256);
          setSavedContent(content);
          void loadDir(cwd);
          return res;
        } catch (err) {
          const msg = err instanceof ApiError ? `${err.code}: ${err.message}` : String(err);
          setFileStatus({ ok: false, text: msg });
          throw err;
        } finally {
          setSaving(false);
        }
      },
    );
  };

  const handleDownload = async (fullPath: string) => {
    const fileName = fullPath.split("/").pop() || fullPath;
    await runTask(
      {
        key: `file-dl-${nodeId}-${fullPath}`,
        title: t("files.downloadStarted", { name: fileName }),
        category: "files",
        target: fullPath,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: fullPath,
        }),
      },
      async () => {
        await api.downloadFile(nodeId, fullPath);
      },
    );
  };

  const handleChmod = async (entryName: string, modeVal?: string) => {
    const mode = (modeVal ?? chmodTarget).trim();
    if (!mode || !isSsh || !canOperate) return;
    setListError(null);
    const target = joinPath(cwd, entryName);
    await runTask(
      {
        key: `file-chmod-${nodeId}-${target}`,
        title: `${t("files.chmodDone", { mode })} · ${entryName}`,
        category: "files",
        target,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: `chmod ${mode} ${target}`,
        }),
      },
      async () => {
        await api.fileOp(nodeId, "chmod", target, mode);
        setChmodEntry(null);
        await loadDir(cwd);
      },
    );
  };

  const handleUploadFiles = async (files: FileList | null) => {
    if (!files || files.length === 0 || !isSsh || !canOperate) return;
    const list = Array.from(files);
    setUploading(true);
    setListError(null);
    await runTask(
      {
        key: `file-upload-${nodeId}-${cwd}`,
        title: `${t("files.upload")} (${list.length})`,
        category: "files",
        target: cwd,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: t("files.opDone", { detail: list.map((f) => f.name).join(", ") }),
          output: list.map((f) => joinPath(cwd, f.name)).join("\n"),
        }),
      },
      async () => {
        try {
          for (const file of list) {
            const buf = await file.arrayBuffer();
            const b64 = arrayBufferToBase64(buf);
            const dest = joinPath(cwd, file.name);
            await api.uploadFile(nodeId, dest, b64);
          }
          await loadDir(cwd);
        } finally {
          setUploading(false);
          if (uploadInputRef.current) uploadInputRef.current.value = "";
        }
      },
    );
  };

  const handleCreateDir = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = newDirName.trim();
    if (!name || !isSsh || !canOperate) return;
    setListError(null);
    const target = joinPath(cwd, name);
    await runTask(
      {
        key: `file-mkdir-${nodeId}-${target}`,
        title: `${t("files.newFolder")} · ${name}`,
        category: "files",
        target,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: t("files.opDone", { detail: target }),
        }),
      },
      async () => {
        await api.fileOp(nodeId, "mkdir", target);
        setCreatingDir(false);
        setNewDirName("");
        await loadDir(cwd);
      },
    );
  };

  const handleRename = async (entryName: string) => {
    const nextName = renameTarget.trim();
    if (!nextName || nextName === entryName || !isSsh || !canOperate) {
      setRenamingEntry(null);
      return;
    }
    setListError(null);
    const fromPath = joinPath(cwd, entryName);
    const toPath = joinPath(cwd, nextName);
    await runTask(
      {
        key: `file-rename-${nodeId}-${fromPath}`,
        title: `${t("files.rename")} · ${entryName} → ${nextName}`,
        category: "files",
        target: fromPath,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: `${fromPath} → ${toPath}`,
        }),
      },
      async () => {
        await api.fileOp(nodeId, "rename", fromPath, toPath);
        setRenamingEntry(null);
        await loadDir(cwd);
      },
    );
  };

  const handleDelete = async (entryName: string) => {
    if (!isSsh || !canOperate) return;
    setListError(null);
    const target = joinPath(cwd, entryName);
    await runTask(
      {
        key: `file-del-${nodeId}-${target}`,
        title: `${t("files.delete")} · ${entryName}`,
        category: "files",
        target,
        nodeId,
        nodeName,
        successResult: () => ({
          summary: t("files.opDone", { detail: target }),
        }),
      },
      async () => {
        await api.fileOp(nodeId, "delete", target);
        if (selectedPath === target) {
          setSelectedPath(null);
          setContent("");
        }
        setConfirmDelete(null);
        await loadDir(cwd);
      },
    );
  };

  const toggleSort = (key: FileSortKey) => {
    if (sortKey === key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir(key === "name" ? "asc" : "desc");
    }
  };

  const visibleEntries = useMemo(() => {
    const q = filterQuery.trim().toLowerCase();
    const list = entries.filter((e) => {
      if (!showHidden && e.name.startsWith(".")) return false;
      if (q && !e.name.toLowerCase().includes(q)) return false;
      return true;
    });
    const factor = sortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      let cmp = 0;
      if (sortKey === "size") cmp = a.size - b.size;
      else if (sortKey === "modified") cmp = a.modified_unix_secs - b.modified_unix_secs;
      else cmp = a.name.localeCompare(b.name);
      return cmp * factor;
    });
    return list;
  }, [entries, filterQuery, showHidden, sortKey, sortDir]);

  const sortArrow = (key: FileSortKey) => {
    if (sortKey !== key) return <ArrowUpDown className="h-3 w-3 opacity-35" />;
    return sortDir === "asc" ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />;
  };

  return (
    <div className="grid h-full grid-cols-1 gap-4 lg:grid-cols-12">
      <div
        onDragOver={(e) => {
          if (isSsh && canOperate) {
            e.preventDefault();
            setDragOver(true);
          }
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragOver(false);
          void handleUploadFiles(e.dataTransfer.files);
        }}
        className={`flex flex-col overflow-hidden rounded-lg border bg-zinc-900/50 lg:col-span-5 ${
          dragOver ? "border-emerald-500 ring-1 ring-emerald-500/40" : "border-zinc-800"
        }`}
      >
        <div className="flex items-center gap-1.5 border-b border-zinc-800 p-2.5">
          <button
            onClick={goParent}
            className="rounded border border-zinc-700 bg-zinc-800 p-1.5 text-zinc-300 hover:bg-zinc-700"
            title={t("files.parentDir")}
          >
            <ArrowUp className="h-3.5 w-3.5" />
          </button>
          {editingPath ? (
            <input
              value={pathDraft}
              autoFocus
              onChange={(e) => setPathDraft(e.target.value)}
              onBlur={() => setEditingPath(false)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void loadDir(pathDraft);
                if (e.key === "Escape") setEditingPath(false);
              }}
              className="min-w-0 flex-1 rounded border border-emerald-500 bg-zinc-950 px-2.5 py-1 font-mono text-xs text-zinc-100 focus:outline-none"
            />
          ) : (
            <div className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono text-xs">
              <button
                type="button"
                onClick={() => void loadDir("/")}
                className="shrink-0 rounded px-1 text-zinc-300 hover:bg-zinc-800 hover:text-emerald-300"
              >
                /
              </button>
              {cwd
                .split("/")
                .filter(Boolean)
                .map((seg, i, arr) => {
                  const segPath = "/" + arr.slice(0, i + 1).join("/");
                  return (
                    <span key={segPath} className="inline-flex shrink-0 items-center">
                      <ChevronRight className="h-3 w-3 text-zinc-600" />
                      <button
                        type="button"
                        onClick={() => void loadDir(segPath)}
                        className="rounded px-1 text-zinc-200 hover:bg-zinc-800 hover:text-emerald-300"
                      >
                        {seg}
                      </button>
                    </span>
                  );
                })}
              <button
                type="button"
                onClick={() => {
                  setPathDraft(cwd);
                  setEditingPath(true);
                }}
                title={t("files.editPath")}
                className="ml-auto shrink-0 rounded px-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
              >
                <Edit3 className="h-3 w-3" />
              </button>
            </div>
          )}
          <button
            onClick={() => void loadDir(cwd)}
            className="rounded border border-zinc-700 bg-zinc-800 p-1.5 text-zinc-300 hover:bg-zinc-700"
            title={t("common.refresh")}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loadingList ? "animate-spin" : ""}`} />
          </button>
          {onOpenTerminalAtPath && (
            <button
              type="button"
              onClick={() => onOpenTerminalAtPath(cwd)}
              title={t("files.openTerminalHere")}
              className="rounded border border-zinc-700 bg-zinc-800 p-1.5 text-emerald-300 hover:bg-zinc-700"
            >
              <TerminalIcon className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1 border-b border-zinc-800/70 bg-zinc-950/50 px-2.5 py-1.5">
          {["/etc", "/var/log", "/opt", "/data", "/root"].map((qp) => (
            <button
              key={qp}
              type="button"
              onClick={() => void loadDir(qp)}
              className={`rounded border px-1.5 py-0.5 font-mono text-[10px] transition ${
                cwd === qp
                  ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                  : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-zinc-200"
              }`}
            >
              {qp}
            </button>
          ))}
        </div>

        {/* SFTP Action & Search Toolbar */}
        <div className="flex flex-wrap items-center gap-1.5 border-b border-zinc-800/80 px-2.5 py-2 text-xs">
          <div className="flex min-w-[120px] flex-1 items-center gap-1.5 rounded border border-zinc-800 bg-zinc-950 px-2 py-1">
            <Search className="h-3 w-3 text-zinc-500" />
            <input
              value={filterQuery}
              onChange={(e) => setFilterQuery(e.target.value)}
              placeholder={t("files.filterPlaceholder")}
              className="w-full bg-transparent text-[11px] text-zinc-100 placeholder:text-zinc-600 focus:outline-none"
            />
          </div>
          <label className="flex cursor-pointer items-center gap-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400">
            <input
              type="checkbox"
              checked={showHidden}
              onChange={(e) => setShowHidden(e.target.checked)}
              className="accent-emerald-500"
            />
            {t("files.showHidden")}
          </label>
          {isSsh && canOperate && (
            <>
              <button
                type="button"
                onClick={() => setCreatingDir((v) => !v)}
                className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800"
              >
                <FolderPlus className="h-3 w-3" />
                {t("files.newFolder")}
              </button>
              <input
                ref={uploadInputRef}
                type="file"
                multiple
                className="hidden"
                onChange={(e) => void handleUploadFiles(e.target.files)}
              />
              <button
                type="button"
                onClick={() => uploadInputRef.current?.click()}
                disabled={uploading}
                className="flex items-center gap-1 rounded bg-emerald-600/20 px-2 py-1 text-[11px] text-emerald-300 hover:bg-emerald-600/30 disabled:opacity-50"
              >
                {uploading ? <Loader2 className="h-3 w-3 animate-spin" /> : <Upload className="h-3 w-3" />}
                {uploading ? t("files.uploading") : t("files.upload")}
              </button>
            </>
          )}
        </div>

        {creatingDir && (
          <form onSubmit={(e) => void handleCreateDir(e)} className="flex gap-1.5 border-b border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <input
              value={newDirName}
              onChange={(e) => setNewDirName(e.target.value)}
              placeholder={t("files.newFolderPrompt")}
              autoFocus
              className="flex-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 font-mono text-xs text-zinc-100"
            />
            <button
              type="submit"
              className="rounded bg-emerald-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-emerald-500"
            >
              OK
            </button>
          </form>
        )}

        {/* Column Sort Bar */}
        <div className="flex items-center justify-between border-b border-zinc-800/80 bg-zinc-900/70 px-3 py-1.5 text-[11px] text-zinc-400">
          <button
            type="button"
            onClick={() => toggleSort("name")}
            className={`inline-flex items-center gap-1 hover:text-zinc-100 ${sortKey === "name" ? "text-emerald-300" : ""}`}
          >
            {t("files.colName")}
            {sortArrow("name")}
          </button>
          <div className="flex items-center gap-4">
            <button
              type="button"
              onClick={() => toggleSort("size")}
              className={`inline-flex items-center gap-1 hover:text-zinc-100 ${sortKey === "size" ? "text-emerald-300" : ""}`}
            >
              {t("files.colSize")}
              {sortArrow("size")}
            </button>
            <button
              type="button"
              onClick={() => toggleSort("modified")}
              className={`inline-flex items-center gap-1 hover:text-zinc-100 ${sortKey === "modified" ? "text-emerald-300" : ""}`}
            >
              {t("files.colModified")}
              {sortArrow("modified")}
            </button>
          </div>
        </div>

        {listError ? (
          <div className="p-4 text-xs text-red-400">{listError}</div>
        ) : (
          <div className="max-h-[430px] flex-1 divide-y divide-zinc-800/70 overflow-y-auto text-xs">
            {visibleEntries.map((entry) => {
              const isRenaming = renamingEntry === entry.name;
              const isDeleting = confirmDelete === entry.name;
              const fullPath = joinPath(cwd, entry.name);
              return (
                <div
                  key={entry.name}
                  className="group flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-zinc-800/60"
                >
                  {isRenaming ? (
                    <form
                      onSubmit={(e) => {
                        e.preventDefault();
                        void handleRename(entry.name);
                      }}
                      className="flex flex-1 items-center gap-1"
                    >
                      <input
                        value={renameTarget}
                        onChange={(e) => setRenameTarget(e.target.value)}
                        autoFocus
                        onKeyDown={(e) => {
                          if (e.key === "Escape") setRenamingEntry(null);
                        }}
                        className="flex-1 rounded border border-zinc-600 bg-zinc-950 px-2 py-0.5 font-mono text-xs text-zinc-100"
                      />
                      <button type="submit" className="rounded bg-emerald-600 px-2 py-0.5 text-[11px] text-white">
                        OK
                      </button>
                    </form>
                  ) : (
                    <button
                      type="button"
                      onClick={() => void openEntry(entry)}
                      className="flex min-w-0 flex-1 items-center gap-2 text-left font-mono text-zinc-200"
                    >
                      {entry.is_dir ? (
                        <Folder className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                      ) : (
                        <FileText className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
                      )}
                      <span className="truncate">{entry.name}</span>
                    </button>
                  )}

                  <div className="flex shrink-0 items-center gap-1.5">
                    {isSsh && (
                      <div className="hidden items-center gap-1 group-hover:flex">
                        {!entry.is_dir && (
                          <button
                            type="button"
                            disabled={isBusy(`file-dl-${nodeId}-${fullPath}`)}
                            onClick={() => void handleDownload(fullPath)}
                            title={t("files.download")}
                            className="rounded p-1 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100 disabled:opacity-60"
                          >
                            {isBusy(`file-dl-${nodeId}-${fullPath}`) ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Download className="h-3 w-3" />
                            )}
                          </button>
                        )}
                        {canOperate && (
                          <>
                            <button
                              type="button"
                              onClick={() => {
                                setChmodEntry(chmodEntry === entry.name ? null : entry.name);
                                setChmodTarget("0644");
                              }}
                              title={t("files.chmod")}
                              className="rounded p-1 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100"
                            >
                              <Lock className="h-3 w-3" />
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setRenamingEntry(entry.name);
                                setRenameTarget(entry.name);
                              }}
                              title={t("files.rename")}
                              className="rounded p-1 text-zinc-400 hover:bg-zinc-700 hover:text-zinc-100"
                            >
                              <Edit3 className="h-3 w-3" />
                            </button>
                            {isDeleting ? (
                              <button
                                type="button"
                                onClick={() => void handleDelete(entry.name)}
                                className="rounded bg-red-600 px-1.5 py-0.5 text-[10px] font-medium text-white hover:bg-red-500"
                              >
                                {t("files.confirmDelete")}
                              </button>
                            ) : (
                              <button
                                type="button"
                                onClick={() => setConfirmDelete(entry.name)}
                                title={t("files.delete")}
                                className="rounded p-1 text-zinc-400 hover:bg-red-500/20 hover:text-red-300"
                              >
                                <Trash2 className="h-3 w-3" />
                              </button>
                            )}
                          </>
                        )}
                      </div>
                    )}
                    <span className="font-mono text-[11px] text-zinc-500">
                      {entry.is_dir ? "dir" : formatBytes(entry.size)}
                    </span>
                  </div>
                </div>
              );
            })}
            {chmodEntry && (
              <div className="flex flex-wrap items-center gap-1.5 bg-zinc-950/90 px-3 py-2 text-[11px]">
                <span className="font-mono text-zinc-300">chmod {chmodEntry}:</span>
                {["0644", "0755", "0600"].map((m) => (
                  <button
                    key={m}
                    type="button"
                    onClick={() => void handleChmod(chmodEntry, m)}
                    className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 font-mono text-zinc-200 hover:border-emerald-500/50 hover:text-emerald-300"
                  >
                    {m}
                  </button>
                ))}
                <input
                  value={chmodTarget}
                  onChange={(e) => setChmodTarget(e.target.value)}
                  placeholder={t("files.chmodPrompt")}
                  className="w-16 rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 font-mono text-zinc-100"
                />
                <button
                  type="button"
                  onClick={() => void handleChmod(chmodEntry)}
                  className="rounded bg-emerald-600 px-2 py-0.5 text-white hover:bg-emerald-500"
                >
                  OK
                </button>
              </div>
            )}
            {!loadingList && visibleEntries.length === 0 && (
              <div className="p-4 text-zinc-500">{t("files.emptyDir")}</div>
            )}
          </div>
        )}
        {isSsh && canOperate && (
          <div className="border-t border-zinc-800/80 bg-zinc-950/60 px-3 py-1.5 text-[10px] text-zinc-500">
            {t("files.dropHint")}
          </div>
        )}
      </div>

      <div className="flex flex-col overflow-hidden rounded-lg border border-zinc-800 bg-zinc-900/50 lg:col-span-7">
        <div className="flex items-center justify-between gap-2 border-b border-zinc-800 px-3 py-2">
          <div className="flex min-w-0 items-center gap-2 font-mono text-xs text-zinc-300">
            <span className="truncate">{selectedPath ?? t("files.selectPrompt")}</span>
            {selectedPath && content !== savedContent && (
              <span className="shrink-0 rounded bg-amber-500/20 px-1.5 py-0.2 font-sans text-[10px] text-amber-300">
                ● {t("files.unsaved")}
              </span>
            )}
          </div>
          {selectedPath && (
            <div className="flex shrink-0 items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard.writeText(selectedPath);
                  setCopiedPath(true);
                  window.setTimeout(() => setCopiedPath(false), 1200);
                }}
                title={t("files.copyPath")}
                className="rounded border border-zinc-700 bg-zinc-900 p-1.5 text-zinc-300 hover:bg-zinc-800"
              >
                {copiedPath ? <Check className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
              </button>
              {isSsh && (
                <button
                  type="button"
                  disabled={isBusy(`file-dl-${nodeId}-${selectedPath}`)}
                  onClick={() => void handleDownload(selectedPath)}
                  className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-60"
                >
                  {isBusy(`file-dl-${nodeId}-${selectedPath}`) ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Download className="h-3.5 w-3.5" />
                  )}
                  {isBusy(`file-dl-${nodeId}-${selectedPath}`) ? t("files.downloading") : t("files.download")}
                </button>
              )}
              <button
                onClick={() => void saveFile()}
                disabled={saving}
                className="flex items-center gap-1.5 rounded bg-emerald-600 px-3 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
              >
                {saving ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Save className="h-3.5 w-3.5" />}
                {saving ? t("files.saving") : t("files.atomicSave")}
              </button>
            </div>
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
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && selectedPath && !saving) {
              e.preventDefault();
              void saveFile();
            }
          }}
          disabled={!selectedPath}
          spellCheck={false}
          placeholder={t("files.placeholder")}
          className="min-h-[420px] flex-1 resize-none bg-zinc-950 p-3 font-mono text-xs leading-relaxed text-zinc-100 focus:outline-none disabled:text-zinc-600"
        />
        {selectedPath && (
          <div className="flex items-center justify-between border-t border-zinc-800/80 bg-zinc-950/70 px-3 py-1 font-mono text-[10px] text-zinc-500">
            <span>{content.split("\n").length} lines · {content.length} chars</span>
            <span>SHA-256: {originalSha.slice(0, 12) || "—"}</span>
          </div>
        )}
      </div>
    </div>
  );
}
