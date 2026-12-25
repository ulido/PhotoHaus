import { useMemo, useState } from "react";
import {
  ArrowDownWideNarrow,
  BookOpen,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  FolderTree,
  Images,
  Layers,
  Pin,
  Plus,
} from "lucide-react";
import { thumbUrl } from "../../api";
import { useI18n } from "../../i18n";
import type {
  ActiveView,
  AlbumSummary,
  FolderNode,
  LibraryStats,
} from "../../types";

interface SidebarProps {
  albums: AlbumSummary[];
  folders: FolderNode[];
  stats: LibraryStats | null;
  activeView: ActiveView;
  sidebarTab: "albums" | "folders";
  onChangeSidebarTab: (tab: "albums" | "folders") => void;
  albumSort: "date_desc" | "name_asc";
  onToggleAlbumSort: () => void;
  folderViewMode: "flat_date" | "tree_alpha";
  onToggleFolderViewMode: () => void;
  onToggleFolderPin: (folder: FolderNode) => void;
  onSelectView: (view: ActiveView) => void;
  onCreateAlbum: () => void;
}

function formatFolderMonthYear(iso: string | null, lang: "de" | "en"): string {
  if (!iso || iso.length < 7) return "";
  const year = iso.slice(0, 4);
  const monthIdx = Number(iso.slice(5, 7)) - 1;
  const monthsDe = [
    "Jän.",
    "Feb.",
    "März",
    "Apr.",
    "Mai",
    "Juni",
    "Juli",
    "Aug.",
    "Sept.",
    "Okt.",
    "Nov.",
    "Dez.",
  ];
  const monthsEn = [
    "Jan",
    "Feb",
    "Mar",
    "Apr",
    "May",
    "Jun",
    "Jul",
    "Aug",
    "Sep",
    "Oct",
    "Nov",
    "Dec",
  ];
  if (monthIdx >= 0 && monthIdx < 12) {
    return `${(lang === "en" ? monthsEn : monthsDe)[monthIdx]} ${year}`;
  }
  return year;
}

function parentSubtitle(relPath: string): string {
  const idx = relPath.lastIndexOf("/");
  if (idx <= 0) return "";
  return relPath.slice(0, idx).replace(/\//g, " / ");
}

export function Sidebar({
  albums,
  folders,
  stats,
  activeView,
  sidebarTab,
  onChangeSidebarTab,
  albumSort,
  onToggleAlbumSort,
  folderViewMode,
  onToggleFolderViewMode,
  onToggleFolderPin,
  onSelectView,
  onCreateAlbum,
}: SidebarProps) {
  const { lang, t } = useI18n();
  const [expandedFolders, setExpandedFolders] = useState<Set<number>>(new Set());

  // Photo-bearing folders (hides pure empty wrapper directories in flat mode)
  const photoFolders = useMemo(
    () => folders.filter((f) => f.directCount > 0 || f.pinned),
    [folders]
  );

  const pinnedFolders = useMemo(
    () =>
      folders
        .filter((f) => f.pinned)
        .sort((a, b) =>
          (b.newestTakenAt ?? "").localeCompare(a.newestTakenAt ?? "") ||
          a.name.localeCompare(b.name, "de", { numeric: true })
        ),
    [folders]
  );

  const flatDateFolders = useMemo(() => {
    const unpinned = photoFolders.filter((f) => !f.pinned);
    unpinned.sort((a, b) => {
      const dateCmp = (b.newestTakenAt ?? "").localeCompare(
        a.newestTakenAt ?? ""
      );
      if (dateCmp !== 0) return dateCmp;
      return a.name.localeCompare(b.name, "de", { numeric: true });
    });
    return unpinned;
  }, [photoFolders]);

  const childrenByParent = useMemo(() => {
    const map = new Map<number | null, FolderNode[]>();
    for (const f of folders) {
      const list = map.get(f.parentId) ?? [];
      list.push(f);
      map.set(f.parentId, list);
    }
    for (const list of map.values()) {
      list.sort((a, b) => {
        if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
        return a.name.localeCompare(b.name, "de", { numeric: true });
      });
    }
    return map;
  }, [folders]);

  const toggleExpand = (id: number) => {
    setExpandedFolders((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const renderFlatFolderCard = (folder: FolderNode) => {
    const isActive =
      activeView.kind === "folder" && activeView.folderId === folder.id;
    const sub = parentSubtitle(folder.relPath);
    const dateLabel = formatFolderMonthYear(folder.newestTakenAt, lang);

    return (
      <li key={folder.id} className="group relative flex items-center">
        <button
          type="button"
          onClick={() => onSelectView({ kind: "folder", folderId: folder.id })}
          className={`w-full flex items-center gap-3 rounded-xl px-2.5 py-2 pr-10 text-left transition-colors min-h-[58px] ${
            isActive
              ? "bg-accent-soft text-accent"
              : "text-ink hover:bg-subtle"
          }`}
        >
          <div className="h-11 w-11 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
            {folder.coverMediaId ? (
              <img
                src={thumbUrl(folder.coverMediaId, folder.coverRotation)}
                alt=""
                loading="lazy"
                className="h-full w-full object-cover"
              />
            ) : (
              <Folder className="w-5 h-5 text-muted" aria-hidden="true" />
            )}
          </div>
          <div className="min-w-0 flex-1">
            <div className="truncate text-sm font-semibold leading-snug">
              {folder.name}
            </div>
            {sub && (
              <div className="truncate text-xs text-muted/90">{sub}</div>
            )}
            <div className="flex items-center gap-1.5 text-xs text-muted mt-0.5">
              {dateLabel && <span className="truncate">{dateLabel}</span>}
              <span className="tabular-nums shrink-0">
                {dateLabel ? "• " : ""}
                {folder.directCount}
              </span>
            </div>
          </div>
        </button>

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onToggleFolderPin(folder);
          }}
          aria-pressed={folder.pinned}
          aria-label={
            folder.pinned
              ? `${t.unpinFolder}: ${folder.name}`
              : `${t.pinFolder}: ${folder.name}`
          }
          title={folder.pinned ? t.unpinFolder : t.pinFolder}
          className={`absolute right-2 rounded-lg p-1.5 transition-opacity ${
            folder.pinned
              ? "text-amber-600 opacity-100 hover:bg-surface"
              : "text-muted opacity-0 group-hover:opacity-100 focus:opacity-100 hover:text-ink hover:bg-surface"
          }`}
        >
          <Pin
            className={`w-4 h-4 ${folder.pinned ? "fill-amber-500" : ""}`}
            aria-hidden="true"
          />
        </button>
      </li>
    );
  };

  const renderFolderTreeNodes = (parentId: number | null, depth: number) => {
    const nodes = childrenByParent.get(parentId) ?? [];
    if (nodes.length === 0) return null;

    return (
      <ul role="list" className="space-y-0.5">
        {nodes.map((node) => {
          const kids = childrenByParent.get(node.id) ?? [];
          const hasKids = kids.length > 0;
          const isExpanded =
            depth === 0
              ? !expandedFolders.has(node.id)
              : expandedFolders.has(node.id);
          const isActive =
            activeView.kind === "folder" && activeView.folderId === node.id;

          return (
            <li key={node.id}>
              <div
                className={`group flex items-center rounded-xl transition-colors ${
                  isActive
                    ? "bg-accent-soft text-accent font-semibold"
                    : "text-ink hover:bg-subtle"
                }`}
                style={{ paddingLeft: `${depth * 14 + 6}px` }}
              >
                {hasKids ? (
                  <button
                    type="button"
                    onClick={() => toggleExpand(node.id)}
                    aria-expanded={isExpanded}
                    aria-label={node.name}
                    className="p-1.5 rounded-lg hover:bg-surface/60 text-muted"
                  >
                    {isExpanded ? (
                      <ChevronDown className="w-4 h-4" aria-hidden="true" />
                    ) : (
                      <ChevronRight className="w-4 h-4" aria-hidden="true" />
                    )}
                  </button>
                ) : (
                  <span className="w-7 shrink-0" />
                )}
                <button
                  type="button"
                  onClick={() =>
                    onSelectView({ kind: "folder", folderId: node.id })
                  }
                  className="flex flex-1 items-center gap-2 py-2 pr-1 text-left text-sm min-h-[38px] min-w-0"
                >
                  {isActive ? (
                    <FolderOpen
                      className="w-4 h-4 shrink-0 text-accent"
                      aria-hidden="true"
                    />
                  ) : (
                    <Folder
                      className="w-4 h-4 shrink-0 text-muted"
                      aria-hidden="true"
                    />
                  )}
                  <span className="truncate flex-1">{node.name}</span>
                  {node.directCount > 0 && (
                    <span className="text-xs text-muted tabular-nums">
                      {node.directCount}
                    </span>
                  )}
                </button>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleFolderPin(node);
                  }}
                  aria-pressed={node.pinned}
                  aria-label={
                    node.pinned
                      ? `${t.unpinFolder}: ${node.name}`
                      : `${t.pinFolder}: ${node.name}`
                  }
                  className={`mr-1 rounded-lg p-1.5 transition-opacity ${
                    node.pinned
                      ? "text-amber-600 opacity-100"
                      : "text-muted opacity-0 group-hover:opacity-100 focus:opacity-100 hover:text-ink"
                  }`}
                >
                  <Pin
                    className={`w-3.5 h-3.5 ${node.pinned ? "fill-amber-500" : ""}`}
                    aria-hidden="true"
                  />
                </button>
              </div>
              {hasKids &&
                isExpanded &&
                renderFolderTreeNodes(node.id, depth + 1)}
            </li>
          );
        })}
      </ul>
    );
  };

  return (
    <aside className="w-[310px] shrink-0 border-r border-line bg-surface flex flex-col overflow-hidden">
      {/* Top fixed quick-access zone: All Photos, Collages, and Pinned Folder shortcuts */}
      <div className="px-3 pt-3 pb-2.5 border-b border-line space-y-1 shrink-0">
        <button
          type="button"
          onClick={() => onSelectView({ kind: "all" })}
          className={`w-full flex items-center gap-2.5 rounded-xl px-3 py-2 text-sm font-medium min-h-[40px] transition-colors ${
            activeView.kind === "all"
              ? "bg-accent-soft text-accent font-semibold"
              : "text-ink hover:bg-subtle"
          }`}
        >
          <Images className="w-4 h-4 shrink-0" aria-hidden="true" />
          <span className="flex-1 text-left">{t.allPhotos}</span>
          {stats && (
            <span className="text-xs text-muted tabular-nums">
              {stats.totalItems}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => onSelectView({ kind: "collages" })}
          className={`w-full flex items-center gap-2.5 rounded-xl px-3 py-2 text-sm font-medium min-h-[40px] transition-colors ${
            activeView.kind === "collages"
              ? "bg-accent-soft text-accent font-semibold"
              : "text-ink hover:bg-subtle"
          }`}
        >
          <Layers className="w-4 h-4 shrink-0" aria-hidden="true" />
          <span className="flex-1 text-left">{t.collagesView}</span>
          {stats && (
            <span className="text-xs text-muted tabular-nums">
              {stats.collageCount}
            </span>
          )}
        </button>

        {/* Always-accessible 1-click shortcuts for Pinned Folders (e.g. current year iPhone sync folder) */}
        {pinnedFolders.length > 0 && (
          <div className="pt-1.5 space-y-1">
            <div className="px-2 text-[11px] font-bold uppercase tracking-wider text-amber-700 dark:text-amber-400">
              {t.pinnedFolders}
            </div>
            {pinnedFolders.map((pf) => {
              const isActive =
                activeView.kind === "folder" && activeView.folderId === pf.id;
              return (
                <button
                  key={pf.id}
                  type="button"
                  onClick={() =>
                    onSelectView({ kind: "folder", folderId: pf.id })
                  }
                  className={`w-full flex items-center gap-2.5 rounded-xl px-2.5 py-2 text-sm font-semibold min-h-[42px] transition-colors ${
                    isActive
                      ? "bg-accent-soft text-accent"
                      : "bg-subtle/70 text-ink hover:bg-subtle"
                  }`}
                >
                  <Pin
                    className="w-4 h-4 shrink-0 text-amber-600 fill-amber-500"
                    aria-hidden="true"
                  />
                  <span className="flex-1 text-left truncate">{pf.name}</span>
                  <span className="text-xs text-muted tabular-nums shrink-0">
                    {pf.directCount}
                  </span>
                </button>
              );
            })}
          </div>
        )}

        {/* Prominent 2-Tab Switcher: [ Alben ] | [ Ordner ] */}
        <div
          role="tablist"
          aria-label={`${t.albums} / ${t.folders}`}
          className="grid grid-cols-2 gap-1 rounded-xl border border-line bg-subtle p-1 mt-2"
        >
          <button
            type="button"
            role="tab"
            aria-selected={sidebarTab === "albums"}
            onClick={() => onChangeSidebarTab("albums")}
            className={`inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-2 text-sm font-semibold min-h-[40px] transition-colors ${
              sidebarTab === "albums"
                ? "bg-surface text-accent shadow-sm"
                : "text-muted hover:text-ink"
            }`}
          >
            <BookOpen className="w-4 h-4 shrink-0" aria-hidden="true" />
            <span>{t.albums}</span>
            <span className="text-xs opacity-75 tabular-nums">
              ({albums.length})
            </span>
          </button>

          <button
            type="button"
            role="tab"
            aria-selected={sidebarTab === "folders"}
            onClick={() => onChangeSidebarTab("folders")}
            className={`inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-2 text-sm font-semibold min-h-[40px] transition-colors ${
              sidebarTab === "folders"
                ? "bg-surface text-accent shadow-sm"
                : "text-muted hover:text-ink"
            }`}
          >
            <Folder className="w-4 h-4 shrink-0" aria-hidden="true" />
            <span>{t.folders}</span>
            <span className="text-xs opacity-75 tabular-nums">
              ({photoFolders.length})
            </span>
          </button>
        </div>
      </div>

      {/* Scrollable active tab body */}
      <nav
        aria-label={sidebarTab === "albums" ? t.albums : t.folders}
        className="flex-1 overflow-y-auto px-3 py-3"
      >
        {sidebarTab === "albums" ? (
          <div>
            <div className="flex items-center justify-between gap-2 mb-2.5">
              <button
                type="button"
                onClick={onCreateAlbum}
                className="flex-1 inline-flex items-center justify-center gap-1.5 rounded-xl border border-dashed border-line bg-canvas px-3 py-2 text-sm font-semibold text-accent hover:bg-accent-soft/60 min-h-[40px] transition-colors"
              >
                <Plus className="w-4 h-4" aria-hidden="true" />
                <span>{t.newAlbum}</span>
              </button>

              <button
                type="button"
                onClick={onToggleAlbumSort}
                className="inline-flex items-center gap-1 rounded-xl border border-line bg-surface hover:bg-subtle px-2.5 py-2 text-xs font-semibold text-ink min-h-[40px] shrink-0"
              >
                <ArrowDownWideNarrow className="w-3.5 h-3.5" aria-hidden="true" />
                <span>
                  {albumSort === "date_desc" ? t.sortNewest : t.sortAlpha}
                </span>
              </button>
            </div>

            <ul role="list" className="space-y-1">
              {albums.map((album) => {
                const isActive =
                  activeView.kind === "album" && activeView.albumId === album.id;
                return (
                  <li key={album.id}>
                    <button
                      type="button"
                      onClick={() =>
                        onSelectView({ kind: "album", albumId: album.id })
                      }
                      className={`w-full flex items-center gap-3 rounded-xl px-2.5 py-2 text-left transition-colors min-h-[56px] ${
                        isActive
                          ? "bg-accent-soft text-accent"
                          : "text-ink hover:bg-subtle"
                      }`}
                    >
                      <div className="h-11 w-11 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
                        {album.coverMediaId ? (
                          <img
                            src={thumbUrl(
                              album.coverMediaId,
                              album.coverRotation
                            )}
                            alt=""
                            loading="lazy"
                            className="h-full w-full object-cover"
                          />
                        ) : (
                          <Images
                            className="w-5 h-5 text-muted"
                            aria-hidden="true"
                          />
                        )}
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm font-semibold leading-snug">
                          {album.name}
                        </div>
                        <div className="flex items-center gap-2 text-xs text-muted mt-0.5">
                          {album.albumDateDisplay && (
                            <span className="truncate">
                              {album.albumDateDisplay}
                            </span>
                          )}
                          <span className="tabular-nums shrink-0">
                            • {album.itemCount}
                          </span>
                        </div>
                      </div>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ) : (
          <div className="space-y-3">
            {/* Folder view mode toggle: Flat Date-Sorted (default) vs Folder Tree */}
            <div className="flex items-center justify-between px-1">
              <span className="text-xs font-bold uppercase tracking-wider text-muted">
                {folderViewMode === "flat_date"
                  ? t.folderFlatDate
                  : t.folderTreeAlpha}
              </span>
              <button
                type="button"
                onClick={onToggleFolderViewMode}
                className="inline-flex items-center gap-1.5 rounded-lg border border-line bg-surface hover:bg-subtle px-2.5 py-1.5 text-xs font-semibold text-ink min-h-[34px]"
              >
                {folderViewMode === "flat_date" ? (
                  <>
                    <FolderTree className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>{t.folderTreeAlpha}</span>
                  </>
                ) : (
                  <>
                    <ArrowDownWideNarrow
                      className="w-3.5 h-3.5"
                      aria-hidden="true"
                    />
                    <span>{t.folderFlatDate}</span>
                  </>
                )}
              </button>
            </div>

            {folderViewMode === "flat_date" ? (
              <div className="space-y-3">
                {pinnedFolders.length > 0 && (
                  <div>
                    <div className="px-2 mb-1 text-[11px] font-bold uppercase tracking-wider text-amber-700 dark:text-amber-400">
                      {t.pinnedFolders}
                    </div>
                    <ul role="list" className="space-y-1">
                      {pinnedFolders.map(renderFlatFolderCard)}
                    </ul>
                  </div>
                )}
                <ul role="list" className="space-y-1">
                  {flatDateFolders.map(renderFlatFolderCard)}
                </ul>
              </div>
            ) : (
              renderFolderTreeNodes(null, 0)
            )}
          </div>
        )}
      </nav>
    </aside>
  );
}
