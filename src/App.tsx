import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  ArrowDownUp,
  BookOpen,
  Check,
  Download,
  Edit3,
  Folder,
  FolderOpen,
  HardDriveUpload,
  ImagePlus,
  Images,
  Import,
  Pin,
  Play,
  RefreshCw,
  Search,
  Trash2,
} from "lucide-react";
import { api, pickDirectory, thumbUrl } from "./api";
import { PhotoGrid } from "./components/Grid/PhotoGrid";
import { Sidebar } from "./components/Layout/Sidebar";
import { TopBar } from "./components/Layout/TopBar";
import { Lightbox } from "./components/Lightbox/Lightbox";
import {
  PresentationMode,
  type PresentationConfig,
} from "./components/Presentation/PresentationMode";
import {
  AddToAlbumModal,
  AlbumFormModal,
  ConfirmDeleteAlbumModal,
} from "./components/Wizards/AlbumDialogs";
import { ExportAlbumModal } from "./components/Wizards/ExportAlbumModal";
import { PicasaImportWizard } from "./components/Wizards/PicasaImportWizard";
import { SettingsModal } from "./components/Wizards/SettingsModal";
import { I18nProvider, useI18n } from "./i18n";
import type {
  ActiveView,
  AlbumSummary,
  AppSettings,
  FolderNode,
  LibraryStatus,
  LibraryUpdatedEvent,
  MediaFilter,
  MediaItem,
  SearchResults,
  TimelineMonthBucket,
  UndoState,
  UpdateCheckResult,
} from "./types";

const DEFAULT_SETTINGS: AppSettings = {
  language: "de",
  theme: "light",
  thumbSize: 200,
  albumSort: "date_desc",
  sidebarTab: "albums",
  folderViewMode: "flat_date",
  folderPhotoSort: "newest",
  lastView: null,
  backupEnabled: true,
  backupDir: null,
  updateDir: null,
  lastBackupAt: null,
  slideshowIntervalSec: 4,
};

function serializeView(v: ActiveView): string | null {
  if (v.kind === "album") return `album:${v.albumId}`;
  if (v.kind === "folder") return `folder:${v.folderId}`;
  if (v.kind === "timeline") return "timeline";
  return null;
}

function resolveInitialView(
  savedLastView: string | null,
  albums: AlbumSummary[],
  folders: FolderNode[]
): ActiveView {
  if (savedLastView) {
    if (savedLastView === "timeline") {
      return { kind: "timeline" };
    }
    const [kind, idStr] = savedLastView.split(":");
    const id = Number(idStr);
    if (kind === "album" && albums.some((a) => a.id === id)) {
      return { kind: "album", albumId: id };
    }
    if (kind === "folder" && folders.some((f) => f.id === id)) {
      return { kind: "folder", folderId: id };
    }
  }
  const pinned = folders.find((f) => f.pinned);
  if (pinned) return { kind: "folder", folderId: pinned.id };
  if (albums.length > 0) return { kind: "album", albumId: albums[0].id };
  const newestFolder = folders
    .filter((f) => f.directCount > 0)
    .sort((a, b) => (b.newestTakenAt ?? "").localeCompare(a.newestTakenAt ?? ""))[0];
  if (newestFolder) return { kind: "folder", folderId: newestFolder.id };
  return { kind: "all" };
}

function PhotoHausWorkspace({
  settings,
  settingsLoaded,
  onSettingsChanged,
}: {
  settings: AppSettings;
  settingsLoaded: boolean;
  onSettingsChanged: (s: AppSettings) => Promise<void>;
}) {
  const { lang, t } = useI18n();

  const [status, setStatus] = useState<LibraryStatus | null>(null);
  const [albums, setAlbums] = useState<AlbumSummary[]>([]);
  const [folders, setFolders] = useState<FolderNode[]>([]);
  const [activeView, setActiveView] = useState<ActiveView | null>(null);
  const initialViewAppliedRef = useRef(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [debouncedSearch, setDebouncedSearch] = useState("");
  const [searching, setSearching] = useState(false);
  const [searchResults, setSearchResults] = useState<SearchResults | null>(null);
  // All-Photos "Zeitraum" timeline state
  const [timelineBuckets, setTimelineBuckets] = useState<TimelineMonthBucket[]>([]);
  const [timelineYear, setTimelineYear] = useState<string | null>(null);
  const [timelineMonth, setTimelineMonth] = useState<string | null>(null);
  const [timelineFrom, setTimelineFrom] = useState<string>("");
  const [timelineTo, setTimelineTo] = useState<string>("");
  const [timelineTotal, setTimelineTotal] = useState<number>(0);
  const [timelineTruncated, setTimelineTruncated] = useState<boolean>(false);
  const [mediaFilter, setMediaFilter] = useState<MediaFilter>("all");
  const [items, setItems] = useState<MediaItem[]>([]);
  const loadSeqRef = useRef(0);
  const albumSortRef = useRef(settings.albumSort);
  albumSortRef.current = settings.albumSort;
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [lastSelectedId, setLastSelectedId] = useState<number | null>(null);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [undoState, setUndoState] = useState<UndoState>({
    canUndo: false,
    labelDe: null,
    labelEn: null,
    count: 0,
  });

  const [scanning, setScanning] = useState(false);
  const [updatingApp, setUpdatingApp] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);

  // Modals
  const [picasaOpen, setPicasaOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [exportAlbum, setExportAlbum] = useState<AlbumSummary | null>(null);
  const [albumFormOpen, setAlbumFormOpen] = useState(false);
  const [editingAlbum, setEditingAlbum] = useState<AlbumSummary | null>(null);
  const [deleteAlbumTarget, setDeleteAlbumTarget] = useState<AlbumSummary | null>(
    null
  );
  const [addToAlbumMediaIds, setAddToAlbumMediaIds] = useState<number[] | null>(
    null
  );
  // Reverse workflow (Option 3): picking photos directly for an open album
  const [pickingForAlbum, setPickingForAlbum] = useState<AlbumSummary | null>(
    null
  );
  const [alreadyInAlbumIds, setAlreadyInAlbumIds] = useState<Set<number>>(
    new Set()
  );
  const [presentationConfig, setPresentationConfig] =
    useState<PresentationConfig | null>(null);

  const notify = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 4000);
    return () => window.clearTimeout(id);
  }, [toast]);

  const refreshSidebarAndStatus = useCallback(async () => {
    const [st, albs, flds, undo] = await Promise.all([
      api.getLibraryStatus(),
      api.listAlbums(settings.albumSort),
      api.getFolderTree(),
      api.getUndoState(),
    ]);
    setStatus(st);
    setAlbums(albs);
    setFolders(flds);
    setUndoState(undo);
    return { st, albs, flds };
  }, [settings.albumSort]);

  // Restore last used view once settings + initial albums/folders are loaded
  useEffect(() => {
    if (!settingsLoaded || initialViewAppliedRef.current) return;
    if (status == null) return;
    initialViewAppliedRef.current = true;
    const restored = resolveInitialView(settings.lastView, albums, folders);
    setActiveView(restored);
  }, [settingsLoaded, status, settings.lastView, albums, folders]);

  const selectViewAndPersist = useCallback(
    (v: ActiveView) => {
      setSearchQuery("");
      // Clicking the target album itself exits Pick Mode cleanly
      if (
        pickingForAlbum &&
        v.kind === "album" &&
        v.albumId === pickingForAlbum.id
      ) {
        setPickingForAlbum(null);
        setAlreadyInAlbumIds(new Set());
        setSelectedIds(new Set());
      }
      setActiveView(v);
      const serialized = serializeView(v);
      if (serialized && serialized !== settings.lastView) {
        void onSettingsChanged({ ...settings, lastView: serialized });
      }
    },
    [pickingForAlbum, settings, onSettingsChanged]
  );

  // Debounce search input (300ms) and require >= 2 characters so typing a single letter never triggers a 90k scan
  useEffect(() => {
    const trimmed = searchQuery.trim();
    if (trimmed.length === 0) {
      setDebouncedSearch("");
      return;
    }
    if (trimmed.length < 2) {
      return;
    }
    const timer = window.setTimeout(() => {
      setDebouncedSearch(trimmed);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchQuery]);

  const loadCurrentItems = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    const filterParam = mediaFilter === "all" ? null : mediaFilter;
    const isSearching = debouncedSearch.length >= 2;
    if (isSearching) setSearching(true);

    try {
      let loaded: MediaItem[] = [];
      let nextSearchResults: SearchResults | null = null;
      if (isSearching) {
        const res = await api.searchAll(debouncedSearch, filterParam);
        nextSearchResults = res;
        loaded = res.media;
      } else if (!activeView) {
        return;
      } else {
        switch (activeView.kind) {
          case "all":
            loaded = await api.listMediaByType(filterParam);
            break;
          case "timeline": {
            const [buckets, rangeRes] = await Promise.all([
              api.getTimelineBuckets(filterParam),
              api.listMediaByDateRange(
                timelineFrom || null,
                timelineTo || null,
                filterParam,
                settings.folderPhotoSort
              ),
            ]);
            if (seq === loadSeqRef.current) {
              setTimelineBuckets(buckets);
              setTimelineTotal(rangeRes.totalCount);
              setTimelineTruncated(rangeRes.truncated);
            }
            loaded = rangeRes.items;
            break;
          }
          case "collages":
            loaded = await api.listMediaByType("collage");
            break;
          case "album": {
            const allAlbumItems = await api.getAlbumItems(activeView.albumId);
            loaded = filterParam
              ? allAlbumItems.filter((i) => i.mediaType === filterParam)
              : allAlbumItems;
            // Refresh album metadata so lastUsedAt stays up-to-date for Quick Add
            void api.listAlbums(albumSortRef.current).then(setAlbums).catch(() => {});
            break;
          }
          case "folder":
            loaded = await api.getFolderItems(
              activeView.folderId,
              filterParam,
              settings.folderPhotoSort
            );
            break;
          case "search": {
            const res = await api.searchAll(activeView.query, filterParam);
            nextSearchResults = res;
            loaded = res.media;
            break;
          }
        }
      }
      // Discard stale responses if the user navigated or kept typing
      if (seq === loadSeqRef.current) {
        setSearchResults(nextSearchResults);
        setItems(loaded);
      }
    } finally {
      if (seq === loadSeqRef.current) {
        setSearching(false);
      }
    }
  }, [
    activeView,
    mediaFilter,
    debouncedSearch,
    settings.folderPhotoSort,
    timelineFrom,
    timelineTo,
  ]);

  // Initial load + non-blocking NAS update check
  useEffect(() => {
    void refreshSidebarAndStatus();
    void api
      .checkForUpdate()
      .then((res) => {
        if (res.updateAvailable) setUpdateInfo(res);
      })
      .catch(() => {});
  }, [refreshSidebarAndStatus]);

  // Listen for live background watcher updates (e.g., new iPhone photos synced to NAS!)
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<LibraryUpdatedEvent>("library-updated", (evt) => {
      void Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
      if (evt.payload.newFiles > 0 && evt.payload.removedFiles === 0) {
        notify(t.statusLiveNewFiles(evt.payload.newFiles));
      } else if (evt.payload.newFiles > 0 || evt.payload.removedFiles > 0) {
        notify(t.statusScanComplete(evt.payload.newFiles, evt.payload.removedFiles));
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [refreshSidebarAndStatus, loadCurrentItems, notify, t]);

  // Listen for background capture-date backfill updates (quietly refreshes displayed timestamps)
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<number>("library-dates-updated", () => {
      void Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [refreshSidebarAndStatus, loadCurrentItems]);

  useEffect(() => {
    void loadCurrentItems();
    setSelectedIds(new Set());
  }, [loadCurrentItems]);

  const currentAlbum = useMemo(() => {
    if (activeView?.kind !== "album") return null;
    return albums.find((a) => a.id === activeView.albumId) ?? null;
  }, [activeView, albums]);

  const currentFolder = useMemo(() => {
    if (activeView?.kind !== "folder") return null;
    return folders.find((f) => f.id === activeView.folderId) ?? null;
  }, [activeView, folders]);

  // Most recently used/viewed album (excluding current album when inside it) for 1-click Quick Add
  const quickTargetAlbum = useMemo(() => {
    const excludeId = currentAlbum?.id ?? null;
    return (
      [...albums]
        .filter((a) => Boolean(a.lastUsedAt) && a.id !== excludeId)
        .sort((a, b) => (b.lastUsedAt ?? "").localeCompare(a.lastUsedAt ?? ""))[0] ??
      null
    );
  }, [albums, currentAlbum?.id]);

  const canReorderHere =
    !pickingForAlbum &&
    activeView?.kind === "album" &&
    mediaFilter === "all" &&
    debouncedSearch.length === 0;

  const handleReorder = async (orderedIds: number[]) => {
    if (activeView?.kind !== "album") return;
    // Optimistic immediate UI update
    const byId = new Map(items.map((i) => [i.id, i]));
    const nextItems = orderedIds
      .map((id) => byId.get(id))
      .filter((i): i is MediaItem => Boolean(i));
    setItems(nextItems);

    await api.reorderAlbumItems(activeView.albumId, orderedIds);
    await refreshSidebarAndStatus();
  };

  const handleToggleSelect = (id: number, _multi: boolean, range: boolean) => {
    if (pickingForAlbum && alreadyInAlbumIds.has(id)) return;
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (range && lastSelectedId != null) {
        const a = items.findIndex((i) => i.id === lastSelectedId);
        const b = items.findIndex((i) => i.id === id);
        if (a >= 0 && b >= 0) {
          const [start, end] = a < b ? [a, b] : [b, a];
          for (let i = start; i <= end; i++) {
            const candidateId = items[i].id;
            if (!pickingForAlbum || !alreadyInAlbumIds.has(candidateId)) {
              next.add(candidateId);
            }
          }
          return next;
        }
      }
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    setLastSelectedId(id);
  };

  const handleUndo = async () => {
    if (!undoState.canUndo) return;
    const res = await api.undoLastAction();
    if (res.undone) {
      const label = lang === "en" ? res.labelEn : res.labelDe;
      notify(t.statusUndone(label ?? ""));
      await Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
    }
  };

  const handleScan = async () => {
    setScanning(true);
    try {
      const summary = await api.scanLibrary();
      await Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
      notify(
        summary.cancelled
          ? t.statusScanCancelled
          : t.statusScanComplete(summary.newFiles, summary.removedFiles)
      );
    } catch (e) {
      notify(String(e));
    } finally {
      setScanning(false);
    }
  };

  const handleCancelScan = () => {
    void api.cancelScan();
  };

  const handleRotate = async (mediaId: number, delta: number) => {
    const newRot = await api.rotateMedia(mediaId, delta);
    setItems((prev) =>
      prev.map((it) =>
        it.id === mediaId ? { ...it, userRotation: newRot } : it
      )
    );
    await refreshSidebarAndStatus();
  };

  const handleRotateSelected = async () => {
    const ids = Array.from(selectedIds);
    for (const id of ids) {
      await handleRotate(id, 90);
    }
  };

  const handleSaveCaption = async (mediaId: number, caption: string) => {
    await api.updateCaption(mediaId, caption);
    setItems((prev) =>
      prev.map((it) => (it.id === mediaId ? { ...it, caption } : it))
    );
    await refreshSidebarAndStatus();
  };

  const handleUpdateMediaDate = async (
    mediaId: number,
    userTakenAt: string | null
  ) => {
    const effective = await api.updateMediaDate(mediaId, userTakenAt);
    setItems((prev) =>
      prev.map((it) =>
        it.id === mediaId
          ? { ...it, takenAt: effective, userTakenAt }
          : it
      )
    );
    await refreshSidebarAndStatus();
    notify(userTakenAt ? t.statusDateUpdated : t.statusDateReset);
  };

  const handleRemoveSelectedFromAlbum = async () => {
    if (activeView?.kind !== "album" || selectedIds.size === 0) return;
    const ids = Array.from(selectedIds);
    const removed = await api.removeItemsFromAlbum(activeView.albumId, ids);
    setSelectedIds(new Set());
    await Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
    notify(t.statusRemovedFromAlbum(removed));
  };

  const handleToggleFolderPin = async (folder: FolderNode) => {
    const pinned = await api.toggleFolderPin(folder.id);
    await refreshSidebarAndStatus();
    notify(
      pinned
        ? t.statusFolderPinned(folder.name)
        : t.statusFolderUnpinned(folder.name)
    );
  };

  const handleStartPickForAlbum = async (album: AlbumSummary) => {
    const existing = await api.getAlbumItems(album.id);
    setAlreadyInAlbumIds(new Set(existing.map((i) => i.id)));
    setPickingForAlbum(album);
    setSelectedIds(new Set());
    // Switch sidebar to Folders and jump straight to the first pinned folder (e.g. iPhone sync) or newest photo folder
    if (settings.sidebarTab !== "folders") {
      void onSettingsChanged({ ...settings, sidebarTab: "folders" });
    }
    const pinned = folders.find((f) => f.pinned);
    const newest = folders
      .filter((f) => f.directCount > 0)
      .sort((a, b) => (b.newestTakenAt ?? "").localeCompare(a.newestTakenAt ?? ""))[0];
    const targetFolder = pinned ?? newest;
    if (targetFolder) {
      setSearchQuery("");
      setActiveView({ kind: "folder", folderId: targetFolder.id });
    }
  };

  const handleConfirmPickedPhotos = async (finishAfter: boolean) => {
    if (!pickingForAlbum) return;
    const targetAlbum = pickingForAlbum;
    const idsToAdd = Array.from(selectedIds).filter(
      (id) => !alreadyInAlbumIds.has(id)
    );
    if (idsToAdd.length > 0) {
      const added = await api.addItemsToAlbum(targetAlbum.id, idsToAdd);
      setAlreadyInAlbumIds((prev) => {
        const next = new Set(prev);
        for (const id of idsToAdd) next.add(id);
        return next;
      });
      setSelectedIds(new Set());
      await refreshSidebarAndStatus();
      notify(t.statusAddedToAlbum(added, targetAlbum.name));
    }
    if (finishAfter) {
      setPickingForAlbum(null);
      setAlreadyInAlbumIds(new Set());
      setSelectedIds(new Set());
      const serialized = serializeView({ kind: "album", albumId: targetAlbum.id });
      setSearchQuery("");
      setActiveView({ kind: "album", albumId: targetAlbum.id });
      if (settings.sidebarTab !== "albums" || serialized !== settings.lastView) {
        void onSettingsChanged({
          ...settings,
          sidebarTab: "albums",
          lastView: serialized ?? settings.lastView,
        });
      }
    }
  };

  const handleQuickAddSelectedToAlbum = async (album: AlbumSummary) => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    const added = await api.addItemsToAlbum(album.id, ids);
    setSelectedIds(new Set());
    await refreshSidebarAndStatus();
    notify(t.statusAddedToAlbum(added, album.name));
  };

  const handleStartAlbumPresentation = (album: AlbumSummary) => {
    if (items.length === 0) return;
    setLightboxIndex(null);
    setPresentationConfig({
      title: album.name,
      subtitle: album.albumDateDisplay,
      description: album.description || null,
      coverMediaId: album.coverMediaId,
      coverRotation: album.coverRotation,
      showTitleCard: true,
      startIndex: -1,
    });
  };

  const handleStartPresentationFromLightbox = (index: number) => {
    if (items.length === 0) return;
    setLightboxIndex(null);
    setPresentationConfig({
      title: viewTitle,
      subtitle: currentAlbum?.albumDateDisplay ?? null,
      description: currentAlbum?.description || null,
      coverMediaId: currentAlbum?.coverMediaId ?? null,
      coverRotation: currentAlbum?.coverRotation ?? 0,
      showTitleCard: Boolean(currentAlbum),
      startIndex: index,
    });
  };

  const handleQuickAddDirectFolder = async () => {
    const dir = await pickDirectory(t.welcomeAddFolder);
    if (!dir) return;
    setScanning(true);
    try {
      await api.addLibraryRoot(dir);
      await Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
    } finally {
      setScanning(false);
    }
  };

  const timelineYears = useMemo(() => {
    const map = new Map<string, number>();
    for (const b of timelineBuckets) {
      map.set(b.year, (map.get(b.year) ?? 0) + b.count);
    }
    return Array.from(map.entries())
      .sort((a, b) => b[0].localeCompare(a[0]))
      .map(([year, count]) => ({ year, count }));
  }, [timelineBuckets]);

  const timelineMonthsForYear = useMemo(() => {
    if (!timelineYear) return [];
    return timelineBuckets
      .filter((b) => b.year === timelineYear)
      .sort((a, b) => a.month.localeCompare(b.month));
  }, [timelineBuckets, timelineYear]);

  const monthShortNames = useMemo(
    () =>
      lang === "en"
        ? ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        : ["Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
    [lang]
  );

  const selectTimelineYear = (year: string | null) => {
    setTimelineYear(year);
    setTimelineMonth(null);
    if (year) {
      setTimelineFrom(`${year}-01-01`);
      setTimelineTo(`${year}-12-31`);
    } else {
      setTimelineFrom("");
      setTimelineTo("");
    }
  };

  const selectTimelineMonth = (year: string, month: string | null) => {
    setTimelineYear(year);
    setTimelineMonth(month);
    if (!month) {
      setTimelineFrom(`${year}-01-01`);
      setTimelineTo(`${year}-12-31`);
      return;
    }
    const yNum = Number(year);
    const mNum = Number(month);
    const lastDay = new Date(yNum, mNum, 0).getDate();
    setTimelineFrom(`${year}-${month}-01`);
    setTimelineTo(`${year}-${month}-${String(lastDay).padStart(2, "0")}`);
  };

  const showWelcome =
    status != null && status.roots.length === 0 && albums.length === 0;

  const viewTitle = (() => {
    if (debouncedSearch.length >= 2) return `„${debouncedSearch}“`;
    if (currentAlbum) return currentAlbum.name;
    if (currentFolder) return currentFolder.name;
    if (activeView?.kind === "timeline") return t.timelineTitle;
    if (activeView?.kind === "collages") return t.collagesView;
    return t.allPhotos;
  })();

  return (
    <div className="h-full flex flex-col bg-canvas text-ink">
      <TopBar
        searchQuery={searchQuery}
        searching={searching}
        onSearchChange={setSearchQuery}
        onSearchSubmit={() => {
          const trimmed = searchQuery.trim();
          if (trimmed.length > 0) setDebouncedSearch(trimmed);
        }}
        mediaFilter={mediaFilter}
        onMediaFilterChange={setMediaFilter}
        timelineActive={activeView?.kind === "timeline" && !searchResults}
        onOpenTimeline={() => {
          selectViewAndPersist({ kind: "timeline" });
        }}
        undoState={undoState}
        onUndo={() => void handleUndo()}
        scanning={scanning}
        onScan={() => void handleScan()}
        onCancelScan={handleCancelScan}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      {/* Offline NAS friendly banner */}
      {status?.anyOffline && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-3 bg-warn text-warn-ink px-5 py-2.5 border-b border-amber-300 text-sm shrink-0"
        >
          <div className="flex items-center gap-2.5">
            <AlertTriangle className="w-5 h-5 shrink-0" aria-hidden="true" />
            <div>
              <strong className="mr-2">{t.offlineBannerTitle}</strong>
              <span>{t.offlineBannerBody}</span>
            </div>
          </div>
          <button
            type="button"
            onClick={() => void refreshSidebarAndStatus()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-white/80 hover:bg-white px-3 py-1.5 font-semibold text-amber-900 min-h-[36px]"
          >
            <RefreshCw className="w-4 h-4" aria-hidden="true" />
            <span>{t.checkAgain}</span>
          </button>
        </div>
      )}

      {/* GitHub Release Update Available Banner */}
      {updateInfo?.updateAvailable && updateInfo.latestVersion && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-3 bg-accent-soft text-accent px-5 py-2.5 border-b border-blue-200 text-sm shrink-0"
        >
          <span className="font-semibold">
            {t.updateAvailableTitle(updateInfo.latestVersion)}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={updatingApp}
              onClick={async () => {
                setUpdatingApp(true);
                try {
                  await api.applyUpdate();
                } catch (e) {
                  notify(String(e));
                  setUpdatingApp(false);
                }
              }}
              className="inline-flex items-center gap-1.5 rounded-lg bg-accent hover:bg-accent-hover disabled:opacity-60 px-3.5 py-1.5 font-semibold text-white min-h-[36px]"
            >
              <Download className="w-4 h-4" aria-hidden="true" />
              <span>{updatingApp ? t.updatingNow : t.updateNow}</span>
            </button>
            <button
              type="button"
              disabled={updatingApp}
              onClick={() => setUpdateInfo(null)}
              className="rounded-lg px-3 py-1.5 font-medium hover:bg-white/60 min-h-[36px]"
            >
              {t.later}
            </button>
          </div>
        </div>
      )}

      {/* Pick Mode Sticky Banner (Reverse Workflow: adding photos directly into an album) */}
      {pickingForAlbum && (
        <div
          role="region"
          aria-label={t.addPhotosToAlbum}
          className="flex flex-wrap items-center justify-between gap-3 bg-accent text-white px-5 py-3 shadow-md shrink-0"
        >
          <div className="flex items-center gap-2.5 text-base font-semibold">
            <ImagePlus className="w-5 h-5 shrink-0" aria-hidden="true" />
            <span>{t.pickModeBanner(pickingForAlbum.name)}</span>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {selectedIds.size > 0 && (
              <button
                type="button"
                onClick={() => void handleConfirmPickedPhotos(false)}
                className="inline-flex items-center gap-1.5 rounded-xl bg-white text-accent hover:bg-blue-50 px-4 py-2 text-sm font-bold min-h-[40px] shadow-sm"
              >
                <Check className="w-4 h-4 stroke-[3]" aria-hidden="true" />
                <span>{t.pickModeConfirm(selectedIds.size)}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => void handleConfirmPickedPhotos(true)}
              className="inline-flex items-center gap-1.5 rounded-xl border border-white/40 bg-white/15 hover:bg-white/25 px-4 py-2 text-sm font-semibold text-white min-h-[40px]"
            >
              <span>{t.pickModeDone}</span>
            </button>
          </div>
        </div>
      )}

      <div className="flex-1 flex min-h-0">
        {!showWelcome && (
          <Sidebar
            albums={albums}
            folders={folders}
            activeView={activeView ?? { kind: "all" }}
            sidebarTab={settings.sidebarTab}
            onChangeSidebarTab={(tab) => {
              void onSettingsChanged({ ...settings, sidebarTab: tab });
            }}
            albumSort={settings.albumSort}
            onToggleAlbumSort={() => {
              const nextSort =
                settings.albumSort === "date_desc" ? "name_asc" : "date_desc";
              void onSettingsChanged({ ...settings, albumSort: nextSort });
            }}
            folderViewMode={settings.folderViewMode}
            onToggleFolderViewMode={() => {
              const nextMode =
                settings.folderViewMode === "flat_date"
                  ? "tree_alpha"
                  : "flat_date";
              void onSettingsChanged({ ...settings, folderViewMode: nextMode });
            }}
            onToggleFolderPin={(folder) => void handleToggleFolderPin(folder)}
            onSelectView={selectViewAndPersist}
            onCreateAlbum={() => {
              setEditingAlbum(null);
              setAlbumFormOpen(true);
            }}
          />
        )}

        <main className="flex-1 flex flex-col min-w-0 min-h-0">
          {showWelcome ? (
            <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
              <h1 className="text-3xl font-bold text-ink mb-2">
                {t.welcomeTitle}
              </h1>
              <p className="text-lg text-muted max-w-xl mb-8">
                {t.welcomeSubtitle}
              </p>

              <div className="grid grid-cols-1 md:grid-cols-2 gap-5 max-w-3xl w-full">
                <button
                  type="button"
                  onClick={() => setPicasaOpen(true)}
                  className="flex flex-col items-start text-left rounded-2xl border-2 border-accent bg-surface hover:bg-accent-soft/40 p-6 shadow-sm transition-colors"
                >
                  <div className="h-12 w-12 rounded-xl bg-accent text-white flex items-center justify-center mb-4">
                    <Import className="w-6 h-6" aria-hidden="true" />
                  </div>
                  <div className="text-xl font-bold text-ink mb-1.5">
                    {t.welcomeImportPicasa}
                  </div>
                  <div className="text-sm text-muted">
                    {t.welcomeImportPicasaDesc}
                  </div>
                </button>

                <button
                  type="button"
                  onClick={() => void handleQuickAddDirectFolder()}
                  className="flex flex-col items-start text-left rounded-2xl border-2 border-line bg-surface hover:border-accent/60 p-6 shadow-sm transition-colors"
                >
                  <div className="h-12 w-12 rounded-xl bg-subtle text-ink flex items-center justify-center mb-4">
                    <FolderOpen className="w-6 h-6" aria-hidden="true" />
                  </div>
                  <div className="text-xl font-bold text-ink mb-1.5">
                    {t.welcomeAddFolder}
                  </div>
                  <div className="text-sm text-muted">
                    {t.welcomeAddFolderDesc}
                  </div>
                </button>
              </div>
            </div>
          ) : (
            <>
              {/* Current view header */}
              <div className="flex flex-wrap items-center justify-between gap-3 border-b border-line bg-surface/80 px-6 py-3.5 shrink-0">
                <div className="min-w-0">
                  <div className="flex items-baseline gap-3">
                    <h1 className="text-2xl font-bold text-ink m-0 truncate">
                      {viewTitle}
                    </h1>
                    {currentAlbum?.albumDateDisplay && (
                      <span className="text-sm font-medium text-muted shrink-0">
                        {currentAlbum.albumDateDisplay}
                      </span>
                    )}
                  </div>
                  {currentAlbum?.description && (
                    <p className="text-sm text-muted mt-1 mb-0">
                      {currentAlbum.description}
                    </p>
                  )}
                </div>

                {currentFolder && !searchResults && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void handleToggleFolderPin(currentFolder)}
                      aria-pressed={currentFolder.pinned}
                      className={`inline-flex items-center gap-1.5 rounded-xl border px-3.5 py-2.5 text-sm font-semibold min-h-[42px] transition-colors ${
                        currentFolder.pinned
                          ? "border-amber-400 bg-warn text-warn-ink"
                          : "border-line bg-surface hover:bg-subtle text-ink"
                      }`}
                    >
                      <Pin
                        className={`w-4 h-4 ${currentFolder.pinned ? "fill-amber-500" : ""}`}
                        aria-hidden="true"
                      />
                      <span>
                        {currentFolder.pinned ? t.unpinFolder : t.pinFolder}
                      </span>
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        const nextSort =
                          settings.folderPhotoSort === "newest"
                            ? "oldest"
                            : "newest";
                        void onSettingsChanged({
                          ...settings,
                          folderPhotoSort: nextSort,
                        });
                      }}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2.5 text-sm font-medium text-ink min-h-[42px]"
                    >
                      <ArrowDownUp className="w-4 h-4" aria-hidden="true" />
                      <span>
                        {settings.folderPhotoSort === "newest"
                          ? t.sortNewestPhotos
                          : t.sortOldestPhotos}
                      </span>
                    </button>
                  </div>
                )}

                {activeView?.kind === "timeline" && !searchResults && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        const nextSort =
                          settings.folderPhotoSort === "newest"
                            ? "oldest"
                            : "newest";
                        void onSettingsChanged({
                          ...settings,
                          folderPhotoSort: nextSort,
                        });
                      }}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2.5 text-sm font-medium text-ink min-h-[42px]"
                    >
                      <ArrowDownUp className="w-4 h-4" aria-hidden="true" />
                      <span>
                        {settings.folderPhotoSort === "newest"
                          ? t.sortNewestPhotos
                          : t.sortOldestPhotos}
                      </span>
                    </button>
                  </div>
                )}

                {currentAlbum && !pickingForAlbum && !searchResults && (
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={items.length === 0}
                      onClick={() => handleStartAlbumPresentation(currentAlbum)}
                      className="inline-flex items-center gap-2 rounded-xl bg-accent hover:bg-accent-hover disabled:opacity-45 px-4 py-2.5 text-sm font-semibold text-white shadow-sm min-h-[42px]"
                    >
                      <Play className="w-4 h-4 fill-current" aria-hidden="true" />
                      <span>{t.presentationStartBtn}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleStartPickForAlbum(currentAlbum)}
                      className="inline-flex items-center gap-2 rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-semibold text-ink min-h-[42px]"
                    >
                      <ImagePlus className="w-4 h-4" aria-hidden="true" />
                      <span>{t.addPhotosToAlbum}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setExportAlbum(currentAlbum)}
                      className="inline-flex items-center gap-2 rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-semibold text-ink min-h-[42px]"
                    >
                      <HardDriveUpload className="w-4 h-4" aria-hidden="true" />
                      <span>{t.exportAlbum}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setEditingAlbum(currentAlbum);
                        setAlbumFormOpen(true);
                      }}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2.5 text-sm font-medium text-ink min-h-[42px]"
                    >
                      <Edit3 className="w-4 h-4" aria-hidden="true" />
                      <span>{t.editAlbum}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleteAlbumTarget(currentAlbum)}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2.5 text-sm font-medium text-danger min-h-[42px]"
                    >
                      <Trash2 className="w-4 h-4" aria-hidden="true" />
                      <span>{t.deleteAlbum}</span>
                    </button>
                  </div>
                )}
              </div>

              {/* All-Photos Zeitraum Filter Bar (Year/Month chips + exact Von/Bis inputs) */}
              {activeView?.kind === "timeline" && !searchResults && (
                <div className="border-b border-line bg-canvas/80 px-6 py-3.5 space-y-2.5 shrink-0">
                  {/* Year quick-select chips */}
                  {timelineYears.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5">
                      <button
                        type="button"
                        aria-pressed={!timelineYear && !timelineFrom && !timelineTo}
                        onClick={() => selectTimelineYear(null)}
                        className={`rounded-xl px-3 py-1.5 text-sm font-semibold min-h-[36px] transition-colors ${
                          !timelineYear && !timelineFrom && !timelineTo
                            ? "bg-accent text-white shadow-sm"
                            : "border border-line bg-surface text-ink hover:bg-subtle"
                        }`}
                      >
                        {t.timelineAllYears}
                      </button>
                      {timelineYears.map(({ year, count }) => {
                        const active = timelineYear === year;
                        return (
                          <button
                            key={year}
                            type="button"
                            aria-pressed={active}
                            onClick={() => selectTimelineYear(year)}
                            className={`rounded-xl px-3 py-1.5 text-sm font-semibold min-h-[36px] tabular-nums transition-colors ${
                              active
                                ? "bg-accent text-white shadow-sm"
                                : "border border-line bg-surface text-ink hover:bg-subtle"
                            }`}
                          >
                            {year}{" "}
                            <span className={active ? "text-white/80 font-normal" : "text-muted font-normal"}>
                              ({count.toLocaleString(lang === "en" ? "en-US" : "de-DE")})
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  )}

                  {/* Month quick-select chips when a Year is selected */}
                  {timelineYear && timelineMonthsForYear.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5">
                      <button
                        type="button"
                        aria-pressed={timelineMonth === null}
                        onClick={() => selectTimelineMonth(timelineYear, null)}
                        className={`rounded-lg px-2.5 py-1 text-xs font-semibold min-h-[32px] transition-colors ${
                          timelineMonth === null
                            ? "bg-accent-soft text-accent border border-accent/40"
                            : "border border-line bg-surface text-muted hover:text-ink hover:bg-subtle"
                        }`}
                      >
                        {t.timelineWholeYear}
                      </button>
                      {timelineMonthsForYear.map((b) => {
                        const mIdx = Number(b.month) - 1;
                        const label =
                          mIdx >= 0 && mIdx < 12 ? monthShortNames[mIdx] : b.month;
                        const active = timelineMonth === b.month;
                        return (
                          <button
                            key={b.month}
                            type="button"
                            aria-pressed={active}
                            onClick={() => selectTimelineMonth(timelineYear, b.month)}
                            className={`rounded-lg px-2.5 py-1 text-xs font-semibold min-h-[32px] tabular-nums transition-colors ${
                              active
                                ? "bg-accent-soft text-accent border border-accent/40"
                                : "border border-line bg-surface text-muted hover:text-ink hover:bg-subtle"
                            }`}
                          >
                            {label} ({b.count})
                          </button>
                        );
                      })}
                    </div>
                  )}

                  {/* Exact Von / Bis date inputs */}
                  <div className="flex flex-wrap items-center gap-3 pt-0.5">
                    <div className="flex items-center gap-2">
                      <label htmlFor="timeline-from" className="text-sm font-semibold text-ink">
                        {t.timelineFrom}:
                      </label>
                      <input
                        id="timeline-from"
                        type="date"
                        value={timelineFrom}
                        onChange={(e) => {
                          setTimelineYear(null);
                          setTimelineMonth(null);
                          setTimelineFrom(e.target.value);
                        }}
                        className="min-h-[38px] rounded-xl border border-line bg-surface px-3 py-1.5 text-sm text-ink"
                      />
                    </div>
                    <div className="flex items-center gap-2">
                      <label htmlFor="timeline-to" className="text-sm font-semibold text-ink">
                        {t.timelineTo}:
                      </label>
                      <input
                        id="timeline-to"
                        type="date"
                        value={timelineTo}
                        onChange={(e) => {
                          setTimelineYear(null);
                          setTimelineMonth(null);
                          setTimelineTo(e.target.value);
                        }}
                        className="min-h-[38px] rounded-xl border border-line bg-surface px-3 py-1.5 text-sm text-ink"
                      />
                    </div>
                    {(timelineFrom || timelineTo) && (
                      <button
                        type="button"
                        onClick={() => selectTimelineYear(null)}
                        className="rounded-xl border border-line bg-surface hover:bg-subtle px-3 py-1.5 text-sm font-medium text-ink min-h-[38px]"
                      >
                        {t.timelineReset}
                      </button>
                    )}
                    {timelineTruncated && (
                      <span className="text-xs text-muted">
                        {t.timelineTruncatedHint(items.length, timelineTotal)}
                      </span>
                    )}
                  </div>
                </div>
              )}

              {/* Categorized Search Results: Matching Albums & Folders above matching Photos */}
              {searchResults && (
                <div className="border-b border-line bg-canvas/70 px-6 py-4 space-y-4 max-h-[42vh] overflow-y-auto shrink-0">
                  {searchResults.albums.length === 0 &&
                  searchResults.folders.length === 0 &&
                  searchResults.media.length === 0 ? (
                    <div className="flex items-center justify-center gap-2.5 py-6 text-muted">
                      <Search className="w-5 h-5 opacity-60" aria-hidden="true" />
                      <span className="text-base font-medium">
                        {t.searchNoResults(debouncedSearch)}
                      </span>
                    </div>
                  ) : (
                    <>
                      {searchResults.albums.length > 0 && (
                        <section className="space-y-2">
                          <h2 className="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-muted m-0">
                            <BookOpen className="w-4 h-4" aria-hidden="true" />
                            <span>{t.searchMatchingAlbums(searchResults.albums.length)}</span>
                          </h2>
                          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-2.5">
                            {searchResults.albums.map((alb) => (
                              <button
                                key={alb.id}
                                type="button"
                                onClick={() => {
                                  if (settings.sidebarTab !== "albums") {
                                    void onSettingsChanged({
                                      ...settings,
                                      sidebarTab: "albums",
                                      lastView: `album:${alb.id}`,
                                    });
                                  }
                                  selectViewAndPersist({
                                    kind: "album",
                                    albumId: alb.id,
                                  });
                                }}
                                className="flex items-center gap-3 rounded-xl border border-line bg-surface hover:border-accent hover:bg-accent-soft/40 p-2.5 text-left transition-colors min-h-[62px]"
                              >
                                <div className="h-12 w-12 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
                                  {alb.coverMediaId ? (
                                    <img
                                      src={thumbUrl(alb.coverMediaId, alb.coverRotation)}
                                      alt=""
                                      loading="lazy"
                                      className="h-full w-full object-cover"
                                    />
                                  ) : (
                                    <Images className="w-5 h-5 text-muted" aria-hidden="true" />
                                  )}
                                </div>
                                <div className="min-w-0 flex-1">
                                  <div className="truncate text-sm font-semibold text-ink">
                                    {alb.name}
                                  </div>
                                  <div className="text-xs text-muted truncate mt-0.5 tabular-nums">
                                    {alb.albumDateDisplay ? `${alb.albumDateDisplay} • ` : ""}
                                    {t.itemsCount(alb.itemCount)}
                                  </div>
                                </div>
                              </button>
                            ))}
                          </div>
                        </section>
                      )}

                      {searchResults.folders.length > 0 && (
                        <section className="space-y-2">
                          <h2 className="flex items-center gap-2 text-xs font-bold uppercase tracking-wider text-muted m-0">
                            <Folder className="w-4 h-4" aria-hidden="true" />
                            <span>{t.searchMatchingFolders(searchResults.folders.length)}</span>
                          </h2>
                          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-2.5">
                            {searchResults.folders.map((fld) => (
                              <button
                                key={fld.id}
                                type="button"
                                onClick={() => {
                                  if (settings.sidebarTab !== "folders") {
                                    void onSettingsChanged({
                                      ...settings,
                                      sidebarTab: "folders",
                                      lastView: `folder:${fld.id}`,
                                    });
                                  }
                                  selectViewAndPersist({
                                    kind: "folder",
                                    folderId: fld.id,
                                  });
                                }}
                                className="flex items-center gap-3 rounded-xl border border-line bg-surface hover:border-accent hover:bg-accent-soft/40 p-2.5 text-left transition-colors min-h-[62px]"
                              >
                                <div className="h-12 w-12 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
                                  {fld.coverMediaId ? (
                                    <img
                                      src={thumbUrl(fld.coverMediaId, fld.coverRotation)}
                                      alt=""
                                      loading="lazy"
                                      className="h-full w-full object-cover"
                                    />
                                  ) : (
                                    <Folder className="w-5 h-5 text-muted" aria-hidden="true" />
                                  )}
                                </div>
                                <div className="min-w-0 flex-1">
                                  <div className="truncate text-sm font-semibold text-ink">
                                    {fld.name}
                                  </div>
                                  <div className="text-xs text-muted truncate mt-0.5 tabular-nums">
                                    {t.itemsCount(fld.directCount)}
                                  </div>
                                </div>
                              </button>
                            ))}
                          </div>
                        </section>
                      )}

                      {searchResults.media.length > 0 && (
                        <h2 className="text-xs font-bold uppercase tracking-wider text-muted m-0 pt-1">
                          {t.searchMatchingPhotos(searchResults.media.length)}
                        </h2>
                      )}
                    </>
                  )}
                </div>
              )}

              {(!searchResults || searchResults.media.length > 0) && (
                <PhotoGrid
                  items={items}
                  thumbSize={settings.thumbSize}
                  onThumbSizeChange={(size) => {
                    void onSettingsChanged({ ...settings, thumbSize: size });
                  }}
                  reorderable={canReorderHere}
                  onReorder={(ids) => void handleReorder(ids)}
                  selectedIds={selectedIds}
                  onToggleSelect={handleToggleSelect}
                  onClearSelection={() => setSelectedIds(new Set())}
                  onSelectAll={() =>
                    setSelectedIds(
                      new Set(
                        items
                          .map((i) => i.id)
                          .filter(
                            (id) => !pickingForAlbum || !alreadyInAlbumIds.has(id)
                          )
                      )
                    )
                  }
                  onOpenLightbox={(idx) => setLightboxIndex(idx)}
                  onAddSelectedToAlbum={() =>
                    setAddToAlbumMediaIds(Array.from(selectedIds))
                  }
                  quickTargetAlbum={quickTargetAlbum}
                  onQuickAddSelectedToAlbum={(alb) =>
                    void handleQuickAddSelectedToAlbum(alb)
                  }
                  onRemoveSelectedFromAlbum={
                    activeView?.kind === "album" && !searchResults
                      ? () => void handleRemoveSelectedFromAlbum()
                      : undefined
                  }
                  onRotateSelected={() => void handleRotateSelected()}
                  pickMode={Boolean(pickingForAlbum)}
                  alreadyInAlbumIds={alreadyInAlbumIds}
                />
              )}
            </>
          )}
        </main>
      </div>

      {/* Live status toast */}
      <div
        aria-live="polite"
        className="fixed bottom-16 right-6 z-40 pointer-events-none"
      >
        {toast && (
          <div className="rounded-xl bg-ink text-surface px-4 py-3 text-sm font-medium shadow-xl">
            {toast}
          </div>
        )}
      </div>

      {/* Lightbox */}
      <Lightbox
        items={items}
        currentIndex={lightboxIndex}
        slideshowIntervalSec={settings.slideshowIntervalSec}
        onChangeIndex={setLightboxIndex}
        onClose={() => setLightboxIndex(null)}
        onRotate={handleRotate}
        onSaveCaption={handleSaveCaption}
        onUpdateDate={handleUpdateMediaDate}
        onAddToAlbum={(mid) => setAddToAlbumMediaIds([mid])}
        onStartPresentation={handleStartPresentationFromLightbox}
      />

      {/* Fullscreen TV Presentation Mode */}
      <PresentationMode
        config={presentationConfig}
        items={items}
        defaultIntervalSec={settings.slideshowIntervalSec}
        onClose={() => setPresentationConfig(null)}
      />

      {/* Modals */}
      <PicasaImportWizard
        open={picasaOpen}
        onClose={() => setPicasaOpen(false)}
        onImportComplete={() => {
          void Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
        }}
      />

      <ExportAlbumModal
        album={exportAlbum}
        onClose={() => setExportAlbum(null)}
      />

      <AlbumFormModal
        open={albumFormOpen}
        editingAlbum={editingAlbum}
        onClose={() => {
          setAlbumFormOpen(false);
          setEditingAlbum(null);
        }}
        onSubmit={async (name, description, dateDisplay) => {
          if (editingAlbum) {
            await api.updateAlbum(
              editingAlbum.id,
              name,
              description,
              editingAlbum.albumDate,
              dateDisplay || null
            );
          } else {
            const created = await api.createAlbum(
              name,
              description,
              null,
              dateDisplay || null
            );
            selectViewAndPersist({ kind: "album", albumId: created.id });
          }
          await refreshSidebarAndStatus();
        }}
      />

      <AddToAlbumModal
        open={addToAlbumMediaIds != null && addToAlbumMediaIds.length > 0}
        albums={albums}
        count={addToAlbumMediaIds?.length ?? 0}
        onClose={() => setAddToAlbumMediaIds(null)}
        onPickAlbum={async (albumId) => {
          if (!addToAlbumMediaIds) return;
          const added = await api.addItemsToAlbum(albumId, addToAlbumMediaIds);
          const alb = albums.find((a) => a.id === albumId);
          setSelectedIds(new Set());
          await refreshSidebarAndStatus();
          notify(t.statusAddedToAlbum(added, alb?.name ?? ""));
        }}
        onCreateAndAdd={async (newAlbumName) => {
          if (!addToAlbumMediaIds) return;
          const created = await api.createAlbum(newAlbumName);
          const added = await api.addItemsToAlbum(
            created.id,
            addToAlbumMediaIds
          );
          setSelectedIds(new Set());
          await refreshSidebarAndStatus();
          notify(t.statusAddedToAlbum(added, created.name));
        }}
      />

      <ConfirmDeleteAlbumModal
        album={deleteAlbumTarget}
        onClose={() => setDeleteAlbumTarget(null)}
        onConfirm={async (albumId) => {
          await api.deleteAlbum(albumId);
          const { albs, flds } = await refreshSidebarAndStatus();
          if (activeView?.kind === "album" && activeView.albumId === albumId) {
            selectViewAndPersist(resolveInitialView(null, albs, flds));
          }
        }}
      />

      <SettingsModal
        open={settingsOpen}
        settings={settings}
        roots={status?.roots ?? []}
        appVersion={status?.appVersion ?? "0.1.0"}
        onClose={() => setSettingsOpen(false)}
        onSaveSettings={onSettingsChanged}
        onRootsChanged={async () => {
          await Promise.all([refreshSidebarAndStatus(), loadCurrentItems()]);
        }}
        onOpenPicasaImport={() => setPicasaOpen(true)}
        onNotify={notify}
      />
    </div>
  );
}

export default function App() {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [settingsLoaded, setSettingsLoaded] = useState(false);

  useEffect(() => {
    void api
      .getSettings()
      .then((loaded) => {
        setSettings(loaded);
        setSettingsLoaded(true);
      })
      .catch(() => {
        setSettingsLoaded(true);
      });
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", settings.theme);
  }, [settings.theme]);

  const handleSaveSettings = useCallback(async (next: AppSettings) => {
    setSettings(next);
    try {
      const saved = await api.saveSettings(next);
      setSettings(saved);
    } catch {
      // Keep UI responsive in dev preview
    }
  }, []);

  return (
    <I18nProvider lang={settings.language}>
      <PhotoHausWorkspace
        settings={settings}
        settingsLoaded={settingsLoaded}
        onSettingsChanged={handleSaveSettings}
      />
    </I18nProvider>
  );
}
