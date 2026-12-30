import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AlbumSummary,
  AppSettings,
  BackupInfo,
  DateRangeResult,
  ExportEstimate,
  ExportOptions,
  ExportReport,
  FolderNode,
  LibraryStatus,
  MediaItem,
  PicasaImportPreview,
  PicasaImportReport,
  RemovableDrive,
  ScanSummary,
  SearchResults,
  TimelineMonthBucket,
  UndoResult,
  UndoState,
  UpdateCheckResult,
} from "./types";

export function protocolBase(userAgent?: string): string {
  const ua =
    userAgent ?? (typeof navigator !== "undefined" ? navigator.userAgent : "");
  return /Windows/i.test(ua)
    ? "http://photohaus.localhost"
    : "photohaus://localhost";
}

export function thumbUrl(mediaId: number, rotation = 0): string {
  return `${protocolBase()}/thumb/${mediaId}?r=${rotation}`;
}

export function fullImageUrl(mediaId: number): string {
  return `${protocolBase()}/full/${mediaId}`;
}

export function videoStreamUrl(mediaId: number): string {
  return `${protocolBase()}/video/${mediaId}`;
}

export async function pickDirectory(title: string): Promise<string | null> {
  const result = await open({
    directory: true,
    multiple: false,
    title,
  });
  return typeof result === "string" ? result : null;
}

export const api = {
  getLibraryStatus: () => invoke<LibraryStatus>("get_library_status"),
  addLibraryRoot: (path: string, name?: string) =>
    invoke<ScanSummary>("add_library_root", { path, name: name ?? null }),
  removeLibraryRoot: (rootId: number) =>
    invoke<void>("remove_library_root", { rootId }),
  scanLibrary: () => invoke<ScanSummary>("scan_library"),
  deepScanLibrary: () => invoke<ScanSummary>("deep_scan_library"),
  cancelScan: () => invoke<void>("cancel_scan"),

  previewPicasa: (photoRoots: string[], picasaAppdataDir: string | null) =>
    invoke<PicasaImportPreview>("preview_picasa", {
      photoRoots,
      picasaAppdataDir,
    }),
  importPicasa: (photoRoots: string[], picasaAppdataDir: string | null) =>
    invoke<PicasaImportReport>("import_picasa", {
      photoRoots,
      picasaAppdataDir,
    }),

  listAlbums: (sort?: "date_desc" | "name_asc") =>
    invoke<AlbumSummary[]>("list_albums", { sort: sort ?? null }),
  createAlbum: (
    name: string,
    description?: string,
    albumDate?: string | null,
    albumDateDisplay?: string | null
  ) =>
    invoke<AlbumSummary>("create_album", {
      name,
      description: description ?? null,
      albumDate: albumDate ?? null,
      albumDateDisplay: albumDateDisplay ?? null,
    }),
  updateAlbum: (
    albumId: number,
    name: string,
    description: string,
    albumDate: string | null,
    albumDateDisplay: string | null
  ) =>
    invoke<AlbumSummary>("update_album", {
      albumId,
      name,
      description,
      albumDate,
      albumDateDisplay,
    }),
  deleteAlbum: (albumId: number) => invoke<void>("delete_album", { albumId }),

  getAlbumItems: (albumId: number) =>
    invoke<MediaItem[]>("get_album_items", { albumId }),
  reorderAlbumItems: (albumId: number, orderedMediaIds: number[]) =>
    invoke<void>("reorder_album_items", { albumId, orderedMediaIds }),
  addItemsToAlbum: (albumId: number, mediaIds: number[]) =>
    invoke<number>("add_items_to_album", { albumId, mediaIds }),
  removeItemsFromAlbum: (albumId: number, mediaIds: number[]) =>
    invoke<number>("remove_items_from_album", { albumId, mediaIds }),

  getFolderTree: () => invoke<FolderNode[]>("get_folder_tree"),
  toggleFolderPin: (folderId: number) =>
    invoke<boolean>("toggle_folder_pin", { folderId }),
  getFolderItems: (
    folderId: number,
    mediaFilter?: string | null,
    sort?: "newest" | "oldest" | null
  ) =>
    invoke<MediaItem[]>("get_folder_items", {
      folderId,
      mediaFilter: mediaFilter ?? null,
      sort: sort ?? null,
    }),
  listMediaByType: (mediaType?: string | null) =>
    invoke<MediaItem[]>("list_media_by_type", { mediaType: mediaType ?? null }),
  getTimelineBuckets: (mediaFilter?: string | null) =>
    invoke<TimelineMonthBucket[]>("get_timeline_buckets", {
      mediaFilter: mediaFilter ?? null,
    }),
  listMediaByDateRange: (
    dateFrom: string | null,
    dateTo: string | null,
    mediaFilter?: string | null,
    sort?: "newest" | "oldest" | null
  ) =>
    invoke<DateRangeResult>("list_media_by_date_range", {
      dateFrom,
      dateTo,
      mediaFilter: mediaFilter ?? null,
      sort: sort ?? null,
    }),
  searchMedia: (query: string, mediaFilter?: string | null) =>
    invoke<MediaItem[]>("search_media", {
      query,
      mediaFilter: mediaFilter ?? null,
    }),
  searchAll: (query: string, mediaFilter?: string | null) =>
    invoke<SearchResults>("search_all", {
      query,
      mediaFilter: mediaFilter ?? null,
    }),

  rotateMedia: (mediaId: number, deltaDegrees: number) =>
    invoke<number>("rotate_media", { mediaId, deltaDegrees }),
  updateCaption: (mediaId: number, caption: string) =>
    invoke<void>("update_caption", { mediaId, caption }),
  updateMediaDate: (mediaId: number, userTakenAt: string | null) =>
    invoke<string | null>("update_media_date", { mediaId, userTakenAt }),
  prioritizeThumbnails: (mediaIds: number[]) =>
    invoke<void>("prioritize_thumbnails", { mediaIds }),
  getAlbumsForMedia: (mediaId: number) =>
    invoke<number[]>("get_albums_for_media", { mediaId }),

  getUndoState: () => invoke<UndoState>("get_undo_state"),
  undoLastAction: () => invoke<UndoResult>("undo_last_action"),

  getRemovableDrives: () => invoke<RemovableDrive[]>("get_removable_drives"),
  estimateExport: (
    albumId: number,
    destinationDir: string | null,
    quality: "original" | "full_hd",
    includeVideos: boolean
  ) =>
    invoke<ExportEstimate>("estimate_export", {
      albumId,
      destinationDir,
      quality,
      includeVideos,
    }),
  runExportAlbum: (options: ExportOptions) =>
    invoke<ExportReport>("run_export_album", { options }),
  cancelExport: () => invoke<void>("cancel_export"),
  openInFileManager: (path: string) =>
    invoke<void>("open_in_file_manager", { path }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<AppSettings>("save_settings", { settings }),
  runBackupNow: (customDir?: string | null) =>
    invoke<BackupInfo>("run_backup_now", { customDir: customDir ?? null }),
  listBackups: () => invoke<BackupInfo[]>("list_backups"),
  restoreBackup: (backupPath: string) =>
    invoke<void>("restore_backup", { backupPath }),

  checkForUpdate: () => invoke<UpdateCheckResult>("check_for_update"),
  applyUpdate: () => invoke<string>("apply_update"),
  setPresentationMode: (active: boolean) =>
    invoke<void>("set_presentation_mode", { active }),
};

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx++;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[idx]}`;
}

export function formatDuration(ms: number | null): string {
  if (!ms || ms <= 0) return "";
  const totalSec = Math.round(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

/**
 * Formats stored local capture timestamps (`YYYY-MM-DDTHH:MM:SS` or `YYYY-MM-DD`)
 * without timezone conversion so camera wall-clock times never shift.
 */
export function formatTakenAt(
  iso: string | null | undefined,
  lang: "de" | "en" = "de"
): string {
  if (!iso || iso.length < 10) return "";
  const year = iso.slice(0, 4);
  const month = iso.slice(5, 7);
  const day = iso.slice(8, 10);
  const dateStr =
    lang === "en" ? `${year}-${month}-${day}` : `${day}.${month}.${year}`;
  if (iso.length >= 16 && (iso[10] === "T" || iso[10] === " ")) {
    const hhmm = iso.slice(11, 16);
    if (/^\d{2}:\d{2}$/.test(hhmm)) {
      return `${dateStr}, ${hhmm}`;
    }
  }
  return dateStr;
}
