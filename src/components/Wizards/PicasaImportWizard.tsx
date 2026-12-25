import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  CheckCircle2,
  FolderOpen,
  Loader2,
  Plus,
  Trash2,
} from "lucide-react";
import { api, pickDirectory } from "../../api";
import { useI18n } from "../../i18n";
import type {
  ImportProgressEvent,
  PicasaImportPreview,
  PicasaImportReport,
} from "../../types";
import { ModalDialog } from "../common/ModalDialog";

interface PicasaImportWizardProps {
  open: boolean;
  onClose: () => void;
  onImportComplete: () => void;
}

export function PicasaImportWizard({
  open,
  onClose,
  onImportComplete,
}: PicasaImportWizardProps) {
  const { t } = useI18n();
  const [photoRoots, setPhotoRoots] = useState<string[]>([]);
  const [appdataDir, setAppdataDir] = useState<string | null>(null);
  const [preview, setPreview] = useState<PicasaImportPreview | null>(null);
  const [report, setReport] = useState<PicasaImportReport | null>(null);
  const [progress, setProgress] = useState<ImportProgressEvent | null>(null);
  const [busy, setBusy] = useState<"idle" | "preview" | "importing">("idle");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let unlisten: (() => void) | undefined;
    void listen<ImportProgressEvent>("import-progress", (evt) => {
      setProgress(evt.payload);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [open]);

  const handleAddPhotoRoot = async () => {
    const dir = await pickDirectory(t.picasaAddPhotoFolder);
    if (dir && !photoRoots.includes(dir)) {
      setPhotoRoots((prev) => [...prev, dir]);
      setPreview(null);
      setError(null);
    }
  };

  const handleChooseAppdata = async () => {
    const dir = await pickDirectory(t.picasaChooseAppdata);
    if (dir) {
      setAppdataDir(dir);
      setPreview(null);
      setError(null);
    }
  };

  const handlePreview = async () => {
    setBusy("preview");
    setError(null);
    setProgress(null);
    try {
      const res = await api.previewPicasa(photoRoots, appdataDir);
      setPreview(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("idle");
    }
  };

  const handleImport = async () => {
    setBusy("importing");
    setError(null);
    setProgress(null);
    try {
      const res = await api.importPicasa(photoRoots, appdataDir);
      setReport(res);
      onImportComplete();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("idle");
    }
  };

  const resetAndClose = () => {
    setPreview(null);
    setReport(null);
    setProgress(null);
    setError(null);
    onClose();
  };

  return (
    <ModalDialog
      open={open}
      onClose={resetAndClose}
      title={t.picasaTitle}
      widthClass="w-[680px]"
      lightDismiss={busy === "idle"}
    >
      {report ? (
        <div className="space-y-5">
          <div className="flex items-start gap-3 rounded-xl bg-emerald-50 border border-emerald-200 p-4 text-emerald-900">
            <CheckCircle2 className="w-6 h-6 shrink-0 mt-0.5 text-emerald-600" aria-hidden="true" />
            <div>
              <h2 className="text-lg font-bold m-0">{t.picasaDoneTitle}</h2>
              <p className="text-sm mt-1 mb-0">{t.exportReadOnlyNote}</p>
            </div>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            {[
              { label: "Fotos", val: report.photosImported },
              { label: "Videos", val: report.videosImported },
              { label: "Collagen", val: report.collagesImported },
              { label: "Alben", val: report.albumsImported },
            ].map((stat) => (
              <div
                key={stat.label}
                className="rounded-xl border border-line bg-canvas p-3 text-center"
              >
                <div className="text-2xl font-bold text-ink tabular-nums">
                  {stat.val}
                </div>
                <div className="text-xs text-muted mt-0.5">{stat.label}</div>
              </div>
            ))}
          </div>

          {report.warnings.length > 0 && (
            <div className="rounded-xl bg-warn px-4 py-3 text-xs text-warn-ink space-y-1">
              <div className="flex items-center gap-2 font-semibold">
                <AlertTriangle className="w-4 h-4 shrink-0" aria-hidden="true" />
                <span>Hinweise ({report.warnings.length}):</span>
              </div>
              <ul className="list-disc pl-5 m-0 space-y-0.5 max-h-28 overflow-y-auto">
                {report.warnings.slice(0, 10).map((w, idx) => (
                  <li key={idx}>{w}</li>
                ))}
              </ul>
            </div>
          )}

          <div className="flex justify-end pt-2">
            <button
              type="button"
              autoFocus
              onClick={resetAndClose}
              className="rounded-xl bg-accent hover:bg-accent-hover px-6 py-3 text-base font-semibold text-white min-h-[46px]"
            >
              {t.picasaFinishBtn}
            </button>
          </div>
        </div>
      ) : (
        <div className="space-y-6">
          {/* Step 1: Photo Folders */}
          <section className="space-y-2.5">
            <h2 className="text-base font-bold text-ink m-0">{t.picasaStep1}</h2>
            <p className="text-sm text-muted m-0">{t.picasaStep1Hint}</p>

            {photoRoots.length > 0 && (
              <ul role="list" className="space-y-2">
                {photoRoots.map((root) => (
                  <li
                    key={root}
                    className="flex items-center justify-between gap-2 rounded-xl border border-line bg-canvas px-3.5 py-2.5 text-sm"
                  >
                    <span className="truncate font-mono text-ink">{root}</span>
                    <button
                      type="button"
                      onClick={() =>
                        setPhotoRoots((prev) => prev.filter((p) => p !== root))
                      }
                      aria-label={t.delete}
                      className="rounded-lg p-1.5 text-danger hover:bg-subtle"
                    >
                      <Trash2 className="w-4 h-4" aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}

            <button
              type="button"
              onClick={() => void handleAddPhotoRoot()}
              className="inline-flex items-center gap-2 rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-semibold text-accent min-h-[42px]"
            >
              <Plus className="w-4 h-4" aria-hidden="true" />
              <span>{t.picasaAddPhotoFolder}</span>
            </button>
          </section>

          {/* Step 2: Optional Picasa AppData */}
          <section className="space-y-2.5 border-t border-line pt-5">
            <h2 className="text-base font-bold text-ink m-0">{t.picasaStep2}</h2>
            <p className="text-sm text-muted m-0">{t.picasaStep2Hint}</p>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => void handleChooseAppdata()}
                className="inline-flex items-center gap-2 rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-medium text-ink min-h-[42px]"
              >
                <FolderOpen className="w-4 h-4" aria-hidden="true" />
                <span>{t.picasaChooseAppdata}</span>
              </button>
              {appdataDir && (
                <span className="text-sm font-mono text-ink bg-canvas border border-line rounded-lg px-3 py-1.5 truncate max-w-full">
                  {appdataDir}
                </span>
              )}
            </div>
          </section>

          {/* Preview Summary */}
          {preview && (
            <section className="rounded-xl border border-line bg-canvas p-4 space-y-3">
              <h2 className="text-base font-bold text-ink m-0">
                {t.picasaPreviewSummary}
              </h2>
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-center">
                <div className="rounded-lg bg-surface border border-line p-2.5">
                  <div className="text-xl font-bold tabular-nums">{preview.photoCount}</div>
                  <div className="text-xs text-muted">Fotos</div>
                </div>
                <div className="rounded-lg bg-surface border border-line p-2.5">
                  <div className="text-xl font-bold tabular-nums">{preview.videoCount}</div>
                  <div className="text-xs text-muted">Videos</div>
                </div>
                <div className="rounded-lg bg-surface border border-line p-2.5">
                  <div className="text-xl font-bold tabular-nums">{preview.collageCount}</div>
                  <div className="text-xs text-muted">Collagen</div>
                </div>
                <div className="rounded-lg bg-surface border border-line p-2.5">
                  <div className="text-xl font-bold tabular-nums">{preview.albumsFound}</div>
                  <div className="text-xs text-muted">Alben</div>
                </div>
              </div>
              <div className="text-xs text-muted flex flex-wrap gap-x-4 gap-y-1">
                <span>.picasa.ini: {preview.iniFilesFound}</span>
                <span>.pal: {preview.palFilesFound}</span>
                <span>db3: {preview.db3Found ? "Ja" : "Nein"}</span>
                <span>Drehungen: {preview.rotationsFound}</span>
                <span>Beschreibungen: {preview.captionsFound}</span>
              </div>
              {preview.sampleAlbumNames.length > 0 && (
                <div className="text-xs text-ink">
                  <strong>Alben:</strong> {preview.sampleAlbumNames.join(", ")}
                </div>
              )}
              {preview.unmatchedAlbumEntries > 0 && (
                <div className="flex items-start gap-2 rounded-lg bg-warn px-3 py-2 text-xs text-warn-ink">
                  <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" aria-hidden="true" />
                  <span>
                    {preview.unmatchedAlbumEntries} Album-Verknüpfung(en) zeigten auf nicht gefundene Dateien (z. B. {preview.sampleUnmatched.slice(0, 2).join(", ")}).
                  </span>
                </div>
              )}
            </section>
          )}

          {/* Live Progress (shown during both Preview and Import) */}
          {busy !== "idle" && (
            <div className="space-y-2 rounded-xl bg-accent-soft px-4 py-3 text-sm text-accent font-medium">
              <div className="flex items-center gap-3">
                <Loader2 className="w-5 h-5 animate-spin shrink-0" aria-hidden="true" />
                <span className="truncate">
                  {progress?.detail ||
                    (busy === "preview" ? t.picasaChecking : t.picasaImporting)}
                </span>
              </div>
              {progress && progress.total > 0 && (
                <progress
                  value={progress.current}
                  max={progress.total}
                  className="w-full h-2"
                />
              )}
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

          {/* Footer Buttons */}
          <div className="flex items-center justify-end gap-3 border-t border-line pt-4">
            <button
              type="button"
              onClick={resetAndClose}
              disabled={busy === "importing"}
              className="rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-medium text-ink min-h-[44px]"
            >
              {t.cancel}
            </button>

            <button
              type="button"
              onClick={() => void handlePreview()}
              disabled={photoRoots.length === 0 || busy !== "idle"}
              className="rounded-xl border border-line bg-subtle hover:bg-surface disabled:opacity-50 px-4 py-2.5 text-sm font-semibold text-ink min-h-[44px]"
            >
              {busy === "preview" ? t.picasaChecking : t.picasaPreviewBtn}
            </button>

            <button
              type="button"
              onClick={() => void handleImport()}
              disabled={photoRoots.length === 0 || busy !== "idle"}
              className="rounded-xl bg-accent hover:bg-accent-hover disabled:opacity-50 px-5 py-2.5 text-sm font-semibold text-white min-h-[44px]"
            >
              {busy === "importing" ? t.picasaImporting : t.picasaStartImport}
            </button>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}
