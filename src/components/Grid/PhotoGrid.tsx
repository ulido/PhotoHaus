import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  DndContext,
  DragOverlay,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
  type DragEndEvent,
  type DragStartEvent,
} from "@dnd-kit/core";
import {
  SortableContext,
  arrayMove,
  rectSortingStrategy,
  useSortable,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Check,
  CheckCircle2,
  Film,
  FolderPlus,
  GripVertical,
  Layers,
  Play,
  Plus,
  RotateCw,
  Trash2,
  X,
} from "lucide-react";
import { api, formatDuration, formatTakenAt, thumbUrl } from "../../api";
import { useI18n } from "../../i18n";
import type { AlbumSummary, MediaItem } from "../../types";
import { PicasaTextOverlayLayer } from "../common/PicasaTextOverlay";

interface PhotoGridProps {
  items: MediaItem[];
  thumbSize: number;
  onThumbSizeChange: (size: number) => void;
  reorderable: boolean;
  onReorder: (newOrderedIds: number[]) => void;
  selectedIds: Set<number>;
  onToggleSelect: (id: number, multi: boolean, range: boolean) => void;
  onClearSelection: () => void;
  onSelectAll: () => void;
  onOpenLightbox: (index: number) => void;
  onAddSelectedToAlbum: () => void;
  quickTargetAlbum?: AlbumSummary | null;
  onQuickAddSelectedToAlbum?: (album: AlbumSummary) => void;
  onRemoveSelectedFromAlbum?: () => void;
  onRotateSelected: () => void;
  pickMode?: boolean;
  alreadyInAlbumIds?: Set<number>;
}

interface PhotoCardProps {
  item: MediaItem;
  index: number;
  size: number;
  selected: boolean;
  reorderable: boolean;
  pickMode?: boolean;
  alreadyInAlbum?: boolean;
  onToggleSelect: (e: React.MouseEvent) => void;
  onOpen: () => void;
}

function PhotoCardInner({
  item,
  size,
  selected,
  reorderable,
  pickMode = false,
  alreadyInAlbum = false,
  onToggleSelect,
  onOpen,
  dragHandleProps,
}: Omit<PhotoCardProps, "index"> & {
  dragHandleProps?: Record<string, unknown>;
}) {
  const { lang, t } = useI18n();
  const [imgError, setImgError] = useState(false);

  const handleCardActivate = (e: React.MouseEvent) => {
    if (pickMode) {
      if (!alreadyInAlbum) {
        onToggleSelect(e);
      }
      return;
    }
    onOpen();
  };

  return (
    <div
      style={{ width: size }}
      className={`group relative flex flex-col rounded-xl overflow-hidden bg-surface border-2 transition-shadow select-none ${
        alreadyInAlbum
          ? "border-emerald-500/70 opacity-80"
          : selected
            ? "border-accent ring-2 ring-accent/30 shadow-md"
            : "border-line hover:border-accent/60 hover:shadow-md"
      }`}
    >
      {/* Thumbnail surface */}
      <div
        role="button"
        tabIndex={0}
        onClick={handleCardActivate}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            if (pickMode && !alreadyInAlbum) {
              onToggleSelect(e as unknown as React.MouseEvent);
            } else if (!pickMode) {
              onOpen();
            }
          }
        }}
        onKeyUp={(e) => {
          if (e.key === " ") {
            if (pickMode && !alreadyInAlbum) {
              onToggleSelect(e as unknown as React.MouseEvent);
            } else if (!pickMode) {
              onOpen();
            }
          }
        }}
        aria-label={item.caption || item.filename}
        className={`relative w-full bg-subtle overflow-hidden flex items-center justify-center ${
          alreadyInAlbum ? "cursor-default" : "cursor-pointer"
        }`}
        style={{ height: Math.round(size * 0.78) }}
      >
        {!imgError ? (
          <>
            <img
              src={thumbUrl(item.id, item.userRotation)}
              alt={item.caption || item.filename}
              loading="lazy"
              decoding="async"
              onError={() => setImgError(true)}
              className="h-full w-full object-cover"
            />
            <PicasaTextOverlayLayer overlays={item.picasaTextOverlays} />
          </>
        ) : (
          <div className="flex flex-col items-center justify-center p-3 text-center text-xs text-muted">
            {item.mediaType === "video" ? (
              <Film className="w-8 h-8 mb-1 opacity-60" aria-hidden="true" />
            ) : (
              <Layers className="w-8 h-8 mb-1 opacity-60" aria-hidden="true" />
            )}
            <span className="truncate max-w-full">{item.filename}</span>
          </div>
        )}

        {/* Already in album badge (Pick Mode) OR Selection checkbox */}
        {alreadyInAlbum ? (
          <div className="absolute top-2 left-2 inline-flex items-center gap-1 rounded-lg bg-emerald-600/95 px-2.5 py-1 text-xs font-bold text-white shadow">
            <CheckCircle2 className="w-3.5 h-3.5" aria-hidden="true" />
            <span>{t.alreadyInAlbumBadge}</span>
          </div>
        ) : (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onToggleSelect(e);
            }}
            aria-pressed={selected}
            aria-label={`${item.filename}`}
            className={`absolute top-2 left-2 h-8 w-8 rounded-lg flex items-center justify-center border-2 transition-opacity ${
              selected
                ? "bg-accent border-white text-white opacity-100 shadow"
                : pickMode
                  ? "bg-black/40 border-white/95 text-white opacity-95"
                  : "bg-black/45 border-white/90 text-white opacity-0 group-hover:opacity-100 focus:opacity-100"
            }`}
          >
            {selected && <Check className="w-4 h-4 stroke-[3]" aria-hidden="true" />}
          </button>
        )}

        {/* Drag indicator badge when inside an album */}
        {reorderable && (
          <div
            {...dragHandleProps}
            onClick={(e) => e.stopPropagation()}
            title={t.reorderHint}
            className="absolute top-2 right-2 h-8 w-8 rounded-lg bg-black/45 text-white flex items-center justify-center opacity-0 group-hover:opacity-100 cursor-grab active:cursor-grabbing"
          >
            <GripVertical className="w-4 h-4" aria-hidden="true" />
          </div>
        )}

        {/* Video badge */}
        {item.mediaType === "video" && (
          <div className="absolute bottom-2 left-2 inline-flex items-center gap-1 rounded-md bg-black/75 px-2 py-0.5 text-xs font-semibold text-white">
            <Play className="w-3 h-3 fill-white" aria-hidden="true" />
            <span>{formatDuration(item.durationMs) || "Video"}</span>
          </div>
        )}

        {/* Collage badge */}
        {item.mediaType === "collage" && (
          <div className="absolute bottom-2 left-2 inline-flex items-center gap-1 rounded-md bg-amber-600/90 px-2 py-0.5 text-xs font-semibold text-white">
            <Layers className="w-3 h-3" aria-hidden="true" />
            <span>{t.collageBadge}</span>
          </div>
        )}
      </div>

      {/* Caption / Filename footer */}
      <div className="px-2.5 py-2 bg-surface">
        <div
          className="truncate text-sm font-medium text-ink"
          title={item.caption || item.filename}
        >
          {item.caption || item.filename}
        </div>
        {item.takenAt && (
          <div className="truncate text-xs text-muted mt-0.5 tabular-nums">
            {formatTakenAt(item.takenAt, lang)}
          </div>
        )}
      </div>
    </div>
  );
}

function SortablePhotoCard(props: PhotoCardProps) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: props.item.id });

  const style: React.CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
    opacity: isDragging ? 0.35 : 1,
  };

  return (
    <div ref={setNodeRef} style={style} {...attributes} {...listeners}>
      <PhotoCardInner {...props} />
    </div>
  );
}

export function PhotoGrid({
  items,
  thumbSize,
  onThumbSizeChange,
  reorderable,
  onReorder,
  selectedIds,
  onToggleSelect,
  onClearSelection,
  onSelectAll,
  onOpenLightbox,
  onAddSelectedToAlbum,
  quickTargetAlbum = null,
  onQuickAddSelectedToAlbum,
  onRemoveSelectedFromAlbum,
  onRotateSelected,
  pickMode = false,
  alreadyInAlbumIds,
}: PhotoGridProps) {
  const { t } = useI18n();
  const scrollRef = useRef<HTMLDivElement>(null);
  const [containerWidth, setContainerWidth] = useState(960);
  const [activeDragId, setActiveDragId] = useState<number | null>(null);

  // Generous 12px drag activation distance so casual clicks by a retired user NEVER accidentally reorder!
  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: {
        distance: 12,
      },
    })
  );

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.width > 0) {
          setContainerWidth(entry.contentRect.width);
        }
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const gap = 16;
  const paddingX = 24;
  const usableWidth = Math.max(containerWidth - paddingX * 2, thumbSize);
  const columns = Math.max(1, Math.floor((usableWidth + gap) / (thumbSize + gap)));
  const cardWidth = Math.floor((usableWidth - gap * (columns - 1)) / columns);
  const rowHeight = Math.round(cardWidth * 0.78) + 64 + gap;
  const rowCount = Math.ceil(items.length / columns);

  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 3,
  });

  // Prioritize visible thumbnails in Rust background worker as the user scrolls
  const virtualRows = rowVirtualizer.getVirtualItems();
  useEffect(() => {
    if (virtualRows.length === 0 || items.length === 0) return;
    const firstIdx = virtualRows[0].index * columns;
    const lastIdx = Math.min(
      items.length,
      (virtualRows[virtualRows.length - 1].index + 1) * columns
    );
    const visiblePending = items
      .slice(firstIdx, lastIdx)
      .filter((i) => i.thumbStatus === "pending")
      .map((i) => i.id);
    if (visiblePending.length > 0) {
      void api.prioritizeThumbnails(visiblePending);
    }
  }, [virtualRows, items, columns]);

  const itemIds = useMemo(() => items.map((i) => i.id), [items]);
  const draggedItem = useMemo(
    () => (activeDragId != null ? items.find((i) => i.id === activeDragId) ?? null : null),
    [activeDragId, items]
  );

  const handleDragStart = (event: DragStartEvent) => {
    setActiveDragId(Number(event.active.id));
  };

  const handleDragEnd = (event: DragEndEvent) => {
    setActiveDragId(null);
    const { active, over } = event;
    if (!over || active.id === over.id) return;
    const oldIndex = items.findIndex((i) => i.id === Number(active.id));
    const newIndex = items.findIndex((i) => i.id === Number(over.id));
    if (oldIndex < 0 || newIndex < 0) return;
    const moved = arrayMove(items, oldIndex, newIndex);
    onReorder(moved.map((i) => i.id));
  };

  if (items.length === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center p-10 text-center text-muted">
        <Layers className="w-14 h-14 mb-4 opacity-40" aria-hidden="true" />
        <p className="text-xl font-semibold text-ink mb-2">{t.noItemsTitle}</p>
        <p className="text-base max-w-md">{t.noItemsHint}</p>
      </div>
    );
  }

  // Inside an album (typically tens to hundreds of photos), render full sortable grid so drag-and-drop
  // across any scroll position works seamlessly; for massive folders (thousands+), use virtualized rows!
  const useVirtualized = !reorderable || items.length > 800;

  return (
    <div className="relative flex-1 flex flex-col min-h-0">
      <div ref={scrollRef} className="flex-1 overflow-y-auto px-6 py-5">
        {reorderable && !useVirtualized ? (
          <DndContext
            sensors={sensors}
            collisionDetection={closestCenter}
            onDragStart={handleDragStart}
            onDragEnd={handleDragEnd}
          >
            <SortableContext items={itemIds} strategy={rectSortingStrategy}>
              <div
                className="grid gap-4 pb-24"
                style={{
                  gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                }}
              >
                {items.map((item, idx) => (
                  <SortablePhotoCard
                    key={item.id}
                    item={item}
                    index={idx}
                    size={cardWidth}
                    selected={selectedIds.has(item.id)}
                    reorderable={true}
                    onToggleSelect={(e) =>
                      onToggleSelect(item.id, e.metaKey || e.ctrlKey || true, e.shiftKey)
                    }
                    onOpen={() => onOpenLightbox(idx)}
                  />
                ))}
              </div>
            </SortableContext>
            <DragOverlay>
              {draggedItem ? (
                <div className="rotate-1 scale-105 shadow-2xl">
                  <PhotoCardInner
                    item={draggedItem}
                    size={cardWidth}
                    selected={selectedIds.has(draggedItem.id)}
                    reorderable={true}
                    onToggleSelect={() => {}}
                    onOpen={() => {}}
                  />
                </div>
              ) : null}
            </DragOverlay>
          </DndContext>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize() + 80}px`,
              width: "100%",
              position: "relative",
            }}
          >
            {virtualRows.map((virtualRow) => {
              const startIdx = virtualRow.index * columns;
              const rowItems = items.slice(startIdx, startIdx + columns);
              return (
                <div
                  key={virtualRow.key}
                  style={{
                    position: "absolute",
                    top: 0,
                    left: 0,
                    width: "100%",
                    transform: `translateY(${virtualRow.start}px)`,
                    display: "grid",
                    gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                    gap: `${gap}px`,
                  }}
                >
                  {rowItems.map((item, colIdx) => {
                    const globalIdx = startIdx + colIdx;
                    return (
                      <PhotoCardInner
                        key={item.id}
                        item={item}
                        size={cardWidth}
                        selected={selectedIds.has(item.id)}
                        reorderable={false}
                        pickMode={pickMode}
                        alreadyInAlbum={Boolean(
                          pickMode && alreadyInAlbumIds?.has(item.id)
                        )}
                        onToggleSelect={(e) =>
                          onToggleSelect(item.id, e.metaKey || e.ctrlKey || true, e.shiftKey)
                        }
                        onOpen={() => onOpenLightbox(globalIdx)}
                      />
                    );
                  })}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Floating selection action bar (hidden in Pick Mode because the sticky top banner owns confirmation) */}
      {!pickMode && selectedIds.size > 0 && (
        <div className="absolute bottom-14 left-1/2 -translate-x-1/2 z-20 flex flex-wrap items-center gap-2 rounded-2xl border border-line bg-surface px-4 py-2.5 shadow-xl max-w-[92%]">
          <span className="text-sm font-bold text-ink px-2">
            {t.selectedCount(selectedIds.size)}
          </span>
          {quickTargetAlbum && onQuickAddSelectedToAlbum && (
            <button
              type="button"
              onClick={() => onQuickAddSelectedToAlbum(quickTargetAlbum)}
              className="inline-flex items-center gap-1.5 rounded-xl bg-accent px-3.5 py-2 text-sm font-semibold text-white hover:bg-accent-hover min-h-[40px] max-w-[260px]"
            >
              <Plus className="w-4 h-4 shrink-0" aria-hidden="true" />
              <span className="truncate">
                {t.quickAddToAlbum(quickTargetAlbum.name)}
              </span>
            </button>
          )}
          <button
            type="button"
            onClick={onAddSelectedToAlbum}
            className={`inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-sm font-semibold min-h-[40px] ${
              quickTargetAlbum && onQuickAddSelectedToAlbum
                ? "border border-line bg-surface text-ink hover:bg-subtle"
                : "bg-accent text-white hover:bg-accent-hover"
            }`}
          >
            <FolderPlus className="w-4 h-4" aria-hidden="true" />
            <span>
              {quickTargetAlbum && onQuickAddSelectedToAlbum
                ? t.otherAlbum
                : t.addToAlbum}
            </span>
          </button>
          {onRemoveSelectedFromAlbum && (
            <button
              type="button"
              onClick={onRemoveSelectedFromAlbum}
              className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface px-3.5 py-2 text-sm font-medium text-danger hover:bg-subtle min-h-[40px]"
            >
              <Trash2 className="w-4 h-4" aria-hidden="true" />
              <span>{t.removeFromAlbum}</span>
            </button>
          )}
          <button
            type="button"
            onClick={onRotateSelected}
            className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface px-3.5 py-2 text-sm font-medium text-ink hover:bg-subtle min-h-[40px]"
          >
            <RotateCw className="w-4 h-4" aria-hidden="true" />
            <span>{t.rotateRight}</span>
          </button>
          <button
            type="button"
            onClick={onSelectAll}
            className="inline-flex items-center gap-1 rounded-xl border border-line bg-surface px-3 py-2 text-sm font-medium text-ink hover:bg-subtle min-h-[40px]"
          >
            <span>{t.selectAll}</span>
          </button>
          <button
            type="button"
            onClick={onClearSelection}
            className="inline-flex items-center gap-1 rounded-xl border border-line bg-subtle px-3 py-2 text-sm font-medium text-ink hover:bg-surface min-h-[40px]"
          >
            <X className="w-4 h-4" aria-hidden="true" />
            <span>{t.clearSelection}</span>
          </button>
        </div>
      )}

      {/* Iconic Picasa bottom status bar + Thumbnail Size Slider */}
      <footer className="flex items-center justify-between border-t border-line bg-surface px-5 py-2 text-sm text-muted shrink-0">
        <div>
          <span className="font-medium text-ink">{t.itemsCount(items.length)}</span>
          {reorderable && (
            <span className="ml-3 hidden md:inline">{t.reorderHint}</span>
          )}
        </div>
        <div className="flex items-center gap-3">
          <label htmlFor="thumb-size-slider" className="text-sm font-medium text-ink">
            {t.thumbSizeLabel}:
          </label>
          <span className="text-xs">{t.thumbSmall}</span>
          <input
            id="thumb-size-slider"
            type="range"
            min={130}
            max={340}
            step={10}
            value={thumbSize}
            onChange={(e) => onThumbSizeChange(Number(e.target.value))}
            className="w-36 accent-blue-600 cursor-pointer"
          />
          <span className="text-xs">{t.thumbLarge}</span>
        </div>
      </footer>
    </div>
  );
}
