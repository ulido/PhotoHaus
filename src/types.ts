export interface LibraryRoot {
  id: number;
  name: string;
  path: string;
  lastScanAt: string | null;
  online: boolean;
}

export interface LibraryStats {
  totalItems: number;
  photoCount: number;
  videoCount: number;
  collageCount: number;
  albumCount: number;
  pendingThumbs: number;
}

export interface LibraryStatus {
  roots: LibraryRoot[];
  stats: LibraryStats;
  anyOffline: boolean;
  appVersion: string;
}

export interface AppSettings {
  language: "de" | "en";
  theme: "light" | "dark";
  thumbSize: number;
  albumSort: "date_desc" | "name_asc";
  sidebarTab: "albums" | "folders";
  folderViewMode: "flat_date" | "tree_alpha";
  folderPhotoSort: "newest" | "oldest";
  lastView: string | null;
  backupEnabled: boolean;
  backupDir: string | null;
  updateDir: string | null;
  lastBackupAt: string | null;
  slideshowIntervalSec: number;
}

export interface AlbumSummary {
  id: number;
  name: string;
  description: string;
  albumDate: string | null;
  albumDateDisplay: string | null;
  coverMediaId: number | null;
  coverRotation: number;
  itemCount: number;
  picasaUid: string | null;
  createdAt: string;
  updatedAt: string;
  lastUsedAt: string | null;
}

export interface FolderNode {
  id: number;
  rootId: number;
  parentId: number | null;
  relPath: string;
  name: string;
  directCount: number;
  pinned: boolean;
  newestTakenAt: string | null;
  coverMediaId: number | null;
  coverRotation: number;
}

export interface PicasaTextOverlay {
  text: string;
  fontFamily: string;
  x: number;
  y: number;
  size: number;
  angleRad: number;
  fillColor: string;
  outlineColor: string | null;
  bold: boolean;
  italic: boolean;
}

export interface MediaItem {
  id: number;
  rootId: number;
  folderId: number;
  relPath: string;
  filename: string;
  mediaType: "photo" | "video" | "collage";
  fileSize: number;
  width: number | null;
  height: number | null;
  durationMs: number | null;
  takenAt: string | null;
  userTakenAt: string | null;
  exifOrientation: number;
  userRotation: number;
  caption: string;
  thumbStatus: string;
  missingOnDisk: boolean;
  rootPath: string;
  folderName: string;
  picasaTextOverlays: PicasaTextOverlay[];
  position: number | null;
}

export interface SearchResults {
  albums: AlbumSummary[];
  folders: FolderNode[];
  media: MediaItem[];
}

export interface TimelineMonthBucket {
  year: string;
  month: string;
  count: number;
}

export interface DateRangeResult {
  items: MediaItem[];
  totalCount: number;
  truncated: boolean;
}

export interface UndoState {
  canUndo: boolean;
  labelDe: string | null;
  labelEn: string | null;
  count: number;
}

export interface UndoResult {
  undone: boolean;
  actionType: string | null;
  affectedAlbumId: number | null;
  affectedMediaId: number | null;
  labelDe: string | null;
  labelEn: string | null;
}

export interface ScanSummary {
  rootsScanned: number;
  rootsOffline: string[];
  newFiles: number;
  updatedFiles: number;
  removedFiles: number;
  skippedUnchanged: number;
  foldersChecked: number;
  foldersChanged: number;
  totalSeen: number;
  cancelled: boolean;
}

export interface LibraryUpdatedEvent {
  newFiles: number;
  updatedFiles: number;
  removedFiles: number;
  newMediaIds: number[];
}

export interface PicasaImportPreview {
  photoCount: number;
  videoCount: number;
  collageCount: number;
  iniFilesFound: number;
  palFilesFound: number;
  db3Found: boolean;
  albumsFound: number;
  captionsFound: number;
  rotationsFound: number;
  matchedAlbumEntries: number;
  unmatchedAlbumEntries: number;
  sampleAlbumNames: string[];
  sampleUnmatched: string[];
  warnings: string[];
}

export interface PicasaImportReport {
  photosImported: number;
  videosImported: number;
  collagesImported: number;
  albumsImported: number;
  albumLinksCreated: number;
  captionsApplied: number;
  rotationsApplied: number;
  unmatchedEntries: number;
  warnings: string[];
}

export interface ImportProgressEvent {
  phase: string;
  current: number;
  total: number;
  detail: string;
}

export interface RemovableDrive {
  name: string;
  path: string;
  availableBytes: number;
  totalBytes: number;
}

export interface ExportEstimate {
  albumName: string;
  photoCount: number;
  videoCount: number;
  estimatedBytes: number;
  availableBytes: number | null;
  hasEnoughSpace: boolean;
  missingFiles: number;
}

export interface ExportOptions {
  albumId: number;
  destinationDir: string;
  prefixOrderNumbers: boolean;
  quality: "original" | "full_hd";
  includeVideos: boolean;
  createSubfolder: boolean;
}

export interface ExportProgressEvent {
  current: number;
  total: number;
  currentFilename: string;
}

export interface ExportReport {
  outputDir: string;
  exportedCount: number;
  skippedMissing: number;
  totalBytesWritten: number;
}

export interface BackupInfo {
  filename: string;
  path: string;
  sizeBytes: number;
  createdAt: string;
}

export interface UpdateCheckResult {
  updateAvailable: boolean;
  currentVersion: string;
  latestVersion: string | null;
  notesDe: string | null;
  notesEn: string | null;
  pubDate: string | null;
  archiveFilename: string | null;
  signatureFilename: string | null;
  inlineSignature: string | null;
  signatureVerified: boolean;
}

export type ActiveView =
  | { kind: "all" }
  | { kind: "timeline" }
  | { kind: "collages" }
  | { kind: "album"; albumId: number }
  | { kind: "folder"; folderId: number }
  | { kind: "search"; query: string };

export type MediaFilter = "all" | "video" | "collage";
