import { useMemo, useState } from "react";
import {
  ArrowDownWideNarrow,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  Images,
  Layers,
  Plus,
} from "lucide-react";
import { thumbUrl } from "../../api";
import { useI18n } from "../../i18n";
import type { ActiveView, AlbumSummary, FolderNode, LibraryStats } from "../../types";

interface SidebarProps {
  albums: AlbumSummary[];
  folders: FolderNode[];
  stats: LibraryStats | null;
  activeView: ActiveView;
  albumSort: "date_desc" | "name_asc";
  onToggleAlbumSort: () => void;
  onSelectView: (view: ActiveView) => void;
  onCreateAlbum: () => void;
}

export function Sidebar({
  albums,
  folders,
  stats,
  activeView,
  albumSort,
  onToggleAlbumSort,
  onSelectView,
  onCreateAlbum,
}: SidebarProps) {
  const { t } = useI18n();
  const [expandedFolders, setExpandedFolders] = useState<Set<number>>(new Set());

  const childrenByParent = useMemo(() => {
    const map = new Map<number | null, FolderNode[]>();
    for (const f of folders) {
      const list = map.get(f.parentId) ?? [];
      list.push(f);
      map.set(f.parentId, list);
    }
    for (const list of map.values()) {
      list.sort((a, b) => a.name.localeCompare(b.name, "de", { numeric: true }));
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

  const renderFolderNodes = (parentId: number | null, depth: number) => {
    const nodes = childrenByParent.get(parentId) ?? [];
    if (nodes.length === 0) return null;

    return (
      <ul role="list" className="space-y-0.5">
        {nodes.map((node) => {
          const kids = childrenByParent.get(node.id) ?? [];
          const hasKids = kids.length > 0;
          // Auto-expand root-level folders by default
          const isExpanded =
            depth === 0 ? !expandedFolders.has(node.id) : expandedFolders.has(node.id);
          const isActive =
            activeView.kind === "folder" && activeView.folderId === node.id;

          return (
            <li key={node.id}>
              <div
                className={`flex items-center rounded-xl transition-colors ${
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
                  onClick={() => onSelectView({ kind: "folder", folderId: node.id })}
                  className="flex flex-1 items-center gap-2 py-2 pr-3 text-left text-sm min-h-[38px] min-w-0"
                >
                  {isActive ? (
                    <FolderOpen className="w-4 h-4 shrink-0 text-accent" aria-hidden="true" />
                  ) : (
                    <Folder className="w-4 h-4 shrink-0 text-muted" aria-hidden="true" />
                  )}
                  <span className="truncate flex-1">{node.name}</span>
                  {node.directCount > 0 && (
                    <span className="text-xs text-muted tabular-nums">
                      {node.directCount}
                    </span>
                  )}
                </button>
              </div>
              {hasKids && isExpanded && renderFolderNodes(node.id, depth + 1)}
            </li>
          );
        })}
      </ul>
    );
  };

  return (
    <aside className="w-[300px] shrink-0 border-r border-line bg-surface flex flex-col overflow-hidden">
      <nav aria-label={t.albums} className="flex-1 overflow-y-auto px-3 py-4 space-y-6">
        {/* Quick views: All Photos & Collages */}
        <section className="space-y-1">
          <button
            type="button"
            onClick={() => onSelectView({ kind: "all" })}
            className={`w-full flex items-center gap-2.5 rounded-xl px-3 py-2.5 text-base font-medium min-h-[44px] transition-colors ${
              activeView.kind === "all"
                ? "bg-accent-soft text-accent font-semibold"
                : "text-ink hover:bg-subtle"
            }`}
          >
            <Images className="w-5 h-5 shrink-0" aria-hidden="true" />
            <span className="flex-1 text-left">{t.allPhotos}</span>
            {stats && (
              <span className="text-sm text-muted tabular-nums">
                {stats.totalItems}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => onSelectView({ kind: "collages" })}
            className={`w-full flex items-center gap-2.5 rounded-xl px-3 py-2.5 text-base font-medium min-h-[44px] transition-colors ${
              activeView.kind === "collages"
                ? "bg-accent-soft text-accent font-semibold"
                : "text-ink hover:bg-subtle"
            }`}
          >
            <Layers className="w-5 h-5 shrink-0" aria-hidden="true" />
            <span className="flex-1 text-left">{t.collagesView}</span>
            {stats && (
              <span className="text-sm text-muted tabular-nums">
                {stats.collageCount}
              </span>
            )}
          </button>
        </section>

        {/* Albums section (top, just like Picasa!) */}
        <section>
          <div className="flex items-center justify-between px-2 mb-2">
            <h2 className="text-xs font-bold uppercase tracking-wider text-muted m-0">
              {t.albums} ({albums.length})
            </h2>
            <button
              type="button"
              onClick={onToggleAlbumSort}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium text-muted hover:text-ink hover:bg-subtle"
            >
              <ArrowDownWideNarrow className="w-3.5 h-3.5" aria-hidden="true" />
              <span>{albumSort === "date_desc" ? t.sortNewest : t.sortAlpha}</span>
            </button>
          </div>

          <button
            type="button"
            onClick={onCreateAlbum}
            className="mb-2.5 w-full inline-flex items-center justify-center gap-2 rounded-xl border border-dashed border-line bg-canvas px-3 py-2.5 text-sm font-semibold text-accent hover:bg-accent-soft/60 min-h-[42px] transition-colors"
          >
            <Plus className="w-4 h-4" aria-hidden="true" />
            <span>{t.newAlbum}</span>
          </button>

          <ul role="list" className="space-y-1">
            {albums.map((album) => {
              const isActive =
                activeView.kind === "album" && activeView.albumId === album.id;
              return (
                <li key={album.id}>
                  <button
                    type="button"
                    onClick={() => onSelectView({ kind: "album", albumId: album.id })}
                    className={`w-full flex items-center gap-3 rounded-xl px-2.5 py-2 text-left transition-colors min-h-[56px] ${
                      isActive
                        ? "bg-accent-soft text-accent"
                        : "text-ink hover:bg-subtle"
                    }`}
                  >
                    <div className="h-11 w-11 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
                      {album.coverMediaId ? (
                        <img
                          src={thumbUrl(album.coverMediaId, album.coverRotation)}
                          alt=""
                          loading="lazy"
                          className="h-full w-full object-cover"
                        />
                      ) : (
                        <Images className="w-5 h-5 text-muted" aria-hidden="true" />
                      )}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-semibold leading-snug">
                        {album.name}
                      </div>
                      <div className="flex items-center gap-2 text-xs text-muted mt-0.5">
                        {album.albumDateDisplay && (
                          <span className="truncate">{album.albumDateDisplay}</span>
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
        </section>

        {/* Folders section (below Albums, collapsible tree) */}
        {folders.length > 0 && (
          <section>
            <h2 className="px-2 mb-2 text-xs font-bold uppercase tracking-wider text-muted">
              {t.folders}
            </h2>
            {renderFolderNodes(null, 0)}
          </section>
        )}
      </nav>
    </aside>
  );
}
