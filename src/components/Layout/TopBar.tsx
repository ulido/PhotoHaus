import {
  CalendarRange,
  Film,
  Layers,
  LayoutGrid,
  Loader2,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Undo2,
  X,
} from "lucide-react";
import logoUrl from "../../assets/photohaus-logo.svg";
import { useI18n } from "../../i18n";
import type { MediaFilter, UndoState } from "../../types";

interface TopBarProps {
  searchQuery: string;
  searching?: boolean;
  onSearchChange: (q: string) => void;
  onSearchSubmit?: () => void;
  mediaFilter: MediaFilter;
  onMediaFilterChange: (f: MediaFilter) => void;
  timelineActive?: boolean;
  onOpenTimeline?: () => void;
  undoState: UndoState;
  onUndo: () => void;
  scanning: boolean;
  onScan: () => void;
  onCancelScan: () => void;
  onOpenSettings: () => void;
}

export function TopBar({
  searchQuery,
  searching = false,
  onSearchChange,
  onSearchSubmit,
  mediaFilter,
  onMediaFilterChange,
  timelineActive = false,
  onOpenTimeline,
  undoState,
  onUndo,
  scanning,
  onScan,
  onCancelScan,
  onOpenSettings,
}: TopBarProps) {
  const { lang, t } = useI18n();
  const undoLabel = lang === "en" ? undoState.labelEn : undoState.labelDe;

  return (
    <header className="flex flex-wrap items-center gap-3 border-b border-line bg-surface px-4 py-3 shrink-0">
      {/* Brand + Read-only reassurance badge */}
      <div className="flex items-center gap-2.5 pr-2">
        <img
          src={logoUrl}
          alt=""
          className="h-10 w-10 shrink-0 drop-shadow-sm"
        />
        <div className="leading-tight">
          <div className="text-lg font-bold tracking-tight text-ink">{t.appName}</div>
          <div className="flex items-center gap-1 text-xs text-muted">
            <ShieldCheck className="w-3.5 h-3.5 text-emerald-600" aria-hidden="true" />
            <span>{t.readonlyBadge}</span>
          </div>
        </div>
      </div>

      {/* Search bar */}
      <div className="relative flex-1 min-w-[240px] max-w-[480px]">
        <label htmlFor="global-search" className="visually-hidden">
          {t.searchLabel}
        </label>
        {searching ? (
          <Loader2
            className="pointer-events-none absolute left-3.5 top-1/2 -translate-y-1/2 w-5 h-5 text-accent animate-spin"
            aria-hidden="true"
          />
        ) : (
          <Search
            className="pointer-events-none absolute left-3.5 top-1/2 -translate-y-1/2 w-5 h-5 text-muted"
            aria-hidden="true"
          />
        )}
        <input
          id="global-search"
          type="search"
          value={searchQuery}
          onChange={(e) => onSearchChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") onSearchSubmit?.();
          }}
          placeholder={t.searchPlaceholder}
          className="w-full min-h-[42px] rounded-xl border border-line bg-canvas pl-11 pr-10 py-2 text-base text-ink placeholder:text-muted"
        />
        {searchQuery && (
          <button
            type="button"
            onClick={() => onSearchChange("")}
            aria-label={t.clearSelection}
            className="absolute right-2 top-1/2 -translate-y-1/2 rounded-lg p-1.5 text-muted hover:text-ink hover:bg-subtle"
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        )}
      </div>

      {/* Filter pills: All / Videos / Collages */}
      <div
        role="group"
        aria-label={t.filterAll}
        className="inline-flex rounded-xl border border-line bg-subtle p-1"
      >
        {(
          [
            { id: "all", label: t.filterAll, icon: LayoutGrid },
            { id: "video", label: t.filterVideos, icon: Film },
            { id: "collage", label: t.filterCollages, icon: Layers },
          ] as const
        ).map((item) => {
          const Icon = item.icon;
          const active = mediaFilter === item.id;
          return (
            <button
              key={item.id}
              type="button"
              aria-pressed={active}
              onClick={() => onMediaFilterChange(item.id)}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-sm font-medium min-h-[34px] transition-colors ${
                active
                  ? "bg-surface text-accent shadow-sm"
                  : "text-muted hover:text-ink"
              }`}
            >
              <Icon className="w-4 h-4" aria-hidden="true" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </div>

      {/* All Photos by Date Range ("Zeitraum") shortcut */}
      {onOpenTimeline && (
        <button
          type="button"
          aria-pressed={timelineActive}
          onClick={onOpenTimeline}
          className={`inline-flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-sm font-semibold min-h-[42px] transition-colors ${
            timelineActive
              ? "border-accent bg-accent-soft text-accent shadow-sm"
              : "border-line bg-surface text-ink hover:bg-subtle"
          }`}
        >
          <CalendarRange className="w-4 h-4" aria-hidden="true" />
          <span>{t.timelineButton}</span>
        </button>
      )}

      {/* Right actions: Undo, Scan, Settings — always Icon + Text */}
      <div className="flex items-center gap-2 ml-auto">
        <button
          type="button"
          onClick={onUndo}
          aria-disabled={!undoState.canUndo}
          title={undoLabel ? `${t.undo}: ${undoLabel}` : t.undoNothing}
          className={`inline-flex items-center gap-1.5 rounded-xl border border-line px-3.5 py-2 text-sm font-medium min-h-[42px] transition-colors ${
            undoState.canUndo
              ? "bg-surface text-ink hover:bg-subtle cursor-pointer"
              : "bg-subtle text-muted opacity-60 cursor-not-allowed"
          }`}
        >
          <Undo2 className="w-4 h-4" aria-hidden="true" />
          <span>{t.undo}</span>
        </button>

        <button
          type="button"
          onClick={scanning ? onCancelScan : onScan}
          className={`inline-flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-sm font-medium min-h-[42px] transition-colors ${
            scanning
              ? "border-accent bg-accent-soft text-accent hover:bg-subtle"
              : "border-line bg-surface text-ink hover:bg-subtle"
          }`}
        >
          <RefreshCw
            className={`w-4 h-4 ${scanning ? "animate-spin" : ""}`}
            aria-hidden="true"
          />
          <span>{scanning ? t.cancelScan : t.scanNew}</span>
        </button>

        <button
          type="button"
          onClick={onOpenSettings}
          className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface px-3.5 py-2 text-sm font-medium text-ink hover:bg-subtle min-h-[42px]"
        >
          <Settings className="w-4 h-4" aria-hidden="true" />
          <span>{t.settings}</span>
        </button>
      </div>
    </header>
  );
}
