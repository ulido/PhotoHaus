import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  CheckCircle2,
  FolderOpen,
  HardDrive,
  Loader2,
  ShieldCheck,
} from "lucide-react";
import { api, formatBytes, pickDirectory } from "../../api";
import { useI18n } from "../../i18n";
import type {
  AlbumSummary,
  ExportEstimate,
  ExportProgressEvent,
  ExportReport,
  RemovableDrive,
} from "../../types";
import { ModalDialog } from "../common/ModalDialog";

interface ExportAlbumModalProps {
  album: AlbumSummary | null;
  onClose: () => void;
}

export function ExportAlbumModal({ album, onClose }: ExportAlbumModalProps) {
  const { t } = useI18n();
  const [drives, setDrives] = useState<RemovableDrive[]>([]);
  const [destinationDir, setDestinationDir] = useState<string>("");
  const [prefixOrder, setPrefixOrder] = useState(true);
  const [createSubfolder, setCreateSubfolder] = useState(true);
  const [includeVideos, setIncludeVideos] = useState(true);
  const [quality, setQuality] = useState<"original" | "full_hd">("original");
  const [estimate, setEstimate] = useState<ExportEstimate | null>(null);
  const [exporting, setExporting] = useState(false);
  const [progress, setProgress] = useState<ExportProgressEvent | null>(null);
  const [report, setReport] = useState<ExportReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!album) return;
    setReport(null);
    setProgress(null);
    setError(null);
    void api.getRemovableDrives().then(setDrives).catch(() => setDrives([]));
  }, [album?.id]);

  useEffect(() => {
    if (!album) return;
    void api
      .estimateExport(
        album.id,
        destinationDir || null,
        quality,
        includeVideos
      )
      .then(setEstimate)
      .catch(() => {});
  }, [album?.id, destinationDir, quality, includeVideos]);

  useEffect(() => {
    if (!album) return;
    let unlisten: (() => void) | undefined;
    void listen<ExportProgressEvent>("export-progress", (evt) => {
      setProgress(evt.payload);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [album?.id]);

  if (!album) return null;

  const handlePickFolder = async () => {
    const picked = await pickDirectory(t.exportChooseFolder);
    if (picked) {
      setDestinationDir(picked);
      setError(null);
    }
  };

  const handleStartExport = async () => {
    if (!destinationDir) return;
    setExporting(true);
    setError(null);
    setProgress(null);
    try {
      const res = await api.runExportAlbum({
        albumId: album.id,
        destinationDir,
        prefixOrderNumbers: prefixOrder,
        quality,
        includeVideos,
        createSubfolder,
      });
      setReport(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setExporting(false);
    }
  };

  return (
    <ModalDialog
      open={true}
      onClose={() => {
        if (!exporting) onClose();
      }}
      title={`${t.exportTitle}: ${album.name}`}
      widthClass="w-[640px]"
      lightDismiss={!exporting}
    >
      {report ? (
        <div className="space-y-5">
          <div className="flex items-start gap-3 rounded-xl bg-emerald-50 border border-emerald-200 p-4 text-emerald-900">
            <CheckCircle2 className="w-6 h-6 shrink-0 mt-0.5 text-emerald-600" aria-hidden="true" />
            <div>
              <h2 className="text-lg font-bold m-0">
                {t.exportDone(report.exportedCount)}
              </h2>
              <p className="text-sm mt-1 mb-0 font-mono break-all">
                {report.outputDir}
              </p>
              <p className="text-xs mt-1 mb-0">
                {formatBytes(report.totalBytesWritten)} • {t.exportReadOnlyNote}
              </p>
            </div>
          </div>

          <div className="flex justify-end gap-3">
            <button
              type="button"
              onClick={() => void api.openInFileManager(report.outputDir)}
              className="inline-flex items-center gap-2 rounded-xl bg-accent hover:bg-accent-hover px-5 py-2.5 text-base font-semibold text-white min-h-[44px]"
            >
              <FolderOpen className="w-5 h-5" aria-hidden="true" />
              <span>{t.openFolder}</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-xl border border-line bg-surface hover:bg-subtle px-5 py-2.5 text-base font-medium text-ink min-h-[44px]"
            >
              {t.close}
            </button>
          </div>
        </div>
      ) : (
        <div className="space-y-5">
          {/* Destination selector */}
          <section className="space-y-2.5">
            <h2 className="text-base font-bold text-ink m-0">
              {t.exportDestLabel}
            </h2>

            {drives.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-xs font-semibold uppercase tracking-wider text-muted">
                  {t.exportUsbDetected}
                </div>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {drives.map((d) => {
                    const active = destinationDir === d.path;
                    return (
                      <button
                        key={d.path}
                        type="button"
                        onClick={() => setDestinationDir(d.path)}
                        className={`flex items-center gap-3 rounded-xl border-2 p-3 text-left transition-colors ${
                          active
                            ? "border-accent bg-accent-soft"
                            : "border-line bg-canvas hover:bg-subtle"
                        }`}
                      >
                        <HardDrive
                          className="w-6 h-6 shrink-0 text-accent"
                          aria-hidden="true"
                        />
                        <div className="min-w-0">
                          <div className="font-semibold text-sm text-ink truncate">
                            {d.name}
                          </div>
                          <div className="text-xs text-muted">
                            {t.exportDriveFree(formatBytes(d.availableBytes))}
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center gap-2.5">
              <button
                type="button"
                onClick={() => void handlePickFolder()}
                className="inline-flex items-center gap-2 rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-semibold text-ink min-h-[42px]"
              >
                <FolderOpen className="w-4 h-4" aria-hidden="true" />
                <span>{t.exportChooseFolder}</span>
              </button>
              {destinationDir && (
                <span className="text-sm font-mono text-ink bg-canvas border border-line rounded-lg px-3 py-1.5 truncate max-w-full">
                  {destinationDir}
                </span>
              )}
            </div>
          </section>

          {/* Export options */}
          <section className="space-y-3 border-t border-line pt-4">
            <h2 className="text-base font-bold text-ink m-0">
              {t.exportOptionsLabel}
            </h2>

            <label className="flex items-start gap-3 cursor-pointer">
              <input
                type="checkbox"
                checked={prefixOrder}
                onChange={(e) => setPrefixOrder(e.target.checked)}
                className="mt-1 h-5 w-5 rounded accent-blue-600"
              />
              <span>
                <span className="block text-sm font-semibold text-ink">
                  {t.exportKeepOrder}
                </span>
                <span className="block text-xs text-muted">
                  {t.exportKeepOrderHint}
                </span>
              </span>
            </label>

            <label className="flex items-center gap-3 cursor-pointer">
              <input
                type="checkbox"
                checked={createSubfolder}
                onChange={(e) => setCreateSubfolder(e.target.checked)}
                className="h-5 w-5 rounded accent-blue-600"
              />
              <span className="text-sm font-medium text-ink">
                {t.exportCreateSubfolder}
              </span>
            </label>

            <label className="flex items-center gap-3 cursor-pointer">
              <input
                type="checkbox"
                checked={includeVideos}
                onChange={(e) => setIncludeVideos(e.target.checked)}
                className="h-5 w-5 rounded accent-blue-600"
              />
              <span className="text-sm font-medium text-ink">
                {t.exportIncludeVideos}
              </span>
            </label>

            <fieldset className="space-y-2 pt-2">
              <legend className="text-sm font-bold text-ink mb-1">
                {t.exportQualityLabel}
              </legend>

              <label
                className={`flex items-start gap-3 rounded-xl border-2 p-3 cursor-pointer ${
                  quality === "original"
                    ? "border-accent bg-accent-soft/50"
                    : "border-line bg-canvas"
                }`}
              >
                <input
                  type="radio"
                  name="export-quality"
                  checked={quality === "original"}
                  onChange={() => setQuality("original")}
                  className="mt-1 h-4 w-4 accent-blue-600"
                />
                <span>
                  <span className="block text-sm font-semibold text-ink">
                    {t.exportQualityOriginal}
                  </span>
                  <span className="block text-xs text-muted">
                    {t.exportQualityOriginalHint}
                  </span>
                </span>
              </label>

              <label
                className={`flex items-start gap-3 rounded-xl border-2 p-3 cursor-pointer ${
                  quality === "full_hd"
                    ? "border-accent bg-accent-soft/50"
                    : "border-line bg-canvas"
                }`}
              >
                <input
                  type="radio"
                  name="export-quality"
                  checked={quality === "full_hd"}
                  onChange={() => setQuality("full_hd")}
                  className="mt-1 h-4 w-4 accent-blue-600"
                />
                <span>
                  <span className="block text-sm font-semibold text-ink">
                    {t.exportQualityFullHd}
                  </span>
                  <span className="block text-xs text-muted">
                    {t.exportQualityFullHdHint}
                  </span>
                </span>
              </label>
            </fieldset>
          </section>

          {/* Space estimate */}
          {estimate && (
            <div className="rounded-xl bg-canvas border border-line px-4 py-3 text-sm space-y-1">
              <div className="flex justify-between">
                <span className="text-muted">
                  {t.exportPhotosVideosSummary(
                    estimate.photoCount,
                    estimate.videoCount
                  )}
                </span>
                <span className="font-semibold text-ink">
                  ≈ {formatBytes(estimate.estimatedBytes)}
                </span>
              </div>
              {estimate.availableBytes != null && (
                <div className="text-xs text-muted">
                  {t.exportAvailableOnDest(formatBytes(estimate.availableBytes))}
                </div>
              )}
              {!estimate.hasEnoughSpace && (
                <div className="flex items-center gap-2 text-xs font-semibold text-danger pt-1">
                  <AlertTriangle className="w-4 h-4 shrink-0" aria-hidden="true" />
                  <span>{t.exportSpaceWarning}</span>
                </div>
              )}
            </div>
          )}

          {/* Progress */}
          {exporting && (
            <div className="space-y-2 rounded-xl bg-accent-soft p-4">
              <div className="flex items-center gap-2 text-sm font-semibold text-accent">
                <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
                <span>
                  {progress
                    ? `${progress.current} / ${progress.total}: ${progress.currentFilename}`
                    : "..."}
                </span>
              </div>
              <progress
                value={progress?.current ?? 0}
                max={progress?.total ?? 1}
                className="w-full h-2.5"
              />
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="rounded-xl bg-red-50 border border-red-200 px-4 py-3 text-sm text-red-800"
            >
              {error}
            </div>
          )}

          <div className="flex items-center justify-between gap-3 border-t border-line pt-4">
            <span className="inline-flex items-center gap-1.5 text-xs text-muted">
              <ShieldCheck className="w-4 h-4 text-emerald-600" aria-hidden="true" />
              <span>{t.exportReadOnlyNote}</span>
            </span>
            <div className="flex items-center gap-2.5">
              {exporting ? (
                <button
                  type="button"
                  onClick={() => void api.cancelExport()}
                  className="rounded-xl border border-danger px-4 py-2.5 text-sm font-semibold text-danger min-h-[44px]"
                >
                  {t.cancel}
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    onClick={onClose}
                    className="rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-medium text-ink min-h-[44px]"
                  >
                    {t.cancel}
                  </button>
                  <button
                    type="button"
                    disabled={!destinationDir || (estimate != null && !estimate.hasEnoughSpace)}
                    onClick={() => void handleStartExport()}
                    className="rounded-xl bg-accent hover:bg-accent-hover disabled:opacity-50 px-5 py-2.5 text-sm font-semibold text-white min-h-[44px]"
                  >
                    {t.exportStart}
                  </button>
                </>
              )}
            </div>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}
