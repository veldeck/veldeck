import { useEffect, useState } from "react";
import { Copy, Minus, PanelLeft, Search, Server, Square, X } from "lucide-react";
import { desktopWindowControl } from "../api";
import { useI18n } from "../i18n";

interface TitleBarProps {
  mode: "local" | "remote";
  authenticated: boolean;
  sidebarOpen?: boolean;
  onToggleSidebar?: () => void;
  onOpenPalette?: () => void;
}

export function TitleBar({
  mode,
  authenticated,
  sidebarOpen,
  onToggleSidebar,
  onOpenPalette,
}: TitleBarProps) {
  const { t } = useI18n();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    void desktopWindowControl("is_maximized")
      .then(setMaximized)
      .catch(() => {});
  }, []);

  const handleMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button, input, a")) return;
    if (e.detail === 2) {
      void desktopWindowControl("toggle_maximize").then(setMaximized);
    } else {
      void desktopWindowControl("start_dragging");
    }
  };

  return (
    <div
      onMouseDown={handleMouseDown}
      className="flex h-9 shrink-0 items-center justify-between border-b border-zinc-800/90 bg-zinc-950 pl-3 select-none"
    >
      {/* Left: Brand, Mode & Sidebar Toggle */}
      <div className="flex items-center gap-2">
        <div className="flex items-center gap-2 pointer-events-none">
          <div className="flex h-5 w-5 items-center justify-center rounded bg-emerald-500/15 text-emerald-400">
            <Server className="h-3.5 w-3.5" />
          </div>
          <span className="text-xs font-semibold tracking-tight text-zinc-200">Veldeck</span>
          <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400">
            {mode === "local" ? t("titlebar.local") : t("titlebar.remote")}
          </span>
        </div>
        {authenticated && onToggleSidebar && (
          <button
            type="button"
            onClick={onToggleSidebar}
            title={t("rail.toggleSidebar")}
            className={`ml-1 flex h-6 w-6 items-center justify-center rounded transition ${
              sidebarOpen
                ? "bg-zinc-800/80 text-zinc-200 hover:bg-zinc-800"
                : "text-zinc-400 hover:bg-zinc-800/70 hover:text-zinc-100"
            }`}
          >
            <PanelLeft className="h-3.5 w-3.5" />
          </button>
        )}
      </div>

      {/* Center: Command Palette trigger */}
      <div className="flex flex-1 items-center justify-center px-4">
        {authenticated && onOpenPalette && (
          <button
            type="button"
            onClick={onOpenPalette}
            className="flex h-6 w-full max-w-sm items-center justify-between rounded-md border border-zinc-800 bg-zinc-900/70 px-2.5 text-[11px] text-zinc-400 transition hover:border-zinc-700 hover:bg-zinc-900 hover:text-zinc-200"
          >
            <span className="flex items-center gap-1.5 truncate">
              <Search className="h-3 w-3 text-zinc-500" />
              <span>{t("titlebar.searchPlaceholder")}</span>
            </span>
            <kbd className="rounded border border-zinc-700 bg-zinc-950 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400">
              Ctrl K
            </kbd>
          </button>
        )}
      </div>

      {/* Right: Windows 11-proportioned Window Controls */}
      <div className="flex h-full items-center">
        <button
          type="button"
          onClick={() => void desktopWindowControl("minimize")}
          title={t("titlebar.minimize")}
          className="flex h-full w-11 items-center justify-center text-zinc-400 transition hover:bg-zinc-800/80 hover:text-zinc-100"
        >
          <Minus className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => void desktopWindowControl("toggle_maximize").then(setMaximized)}
          title={maximized ? t("titlebar.restore") : t("titlebar.maximize")}
          className="flex h-full w-11 items-center justify-center text-zinc-400 transition hover:bg-zinc-800/80 hover:text-zinc-100"
        >
          {maximized ? <Copy className="h-3 w-3" /> : <Square className="h-3 w-3" />}
        </button>
        <button
          type="button"
          onClick={() => void desktopWindowControl("close")}
          title={t("titlebar.close")}
          className="flex h-full w-11 items-center justify-center text-zinc-400 transition hover:bg-red-600 hover:text-white"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
