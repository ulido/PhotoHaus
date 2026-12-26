import { useEffect, useRef, useState } from "react";
import {
  Calendar,
  Check,
  ChevronLeft,
  ChevronRight,
  FolderPlus,
  Loader2,
  Maximize2,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { formatTakenAt, fullImageUrl, thumbUrl, videoStreamUrl } from "../../api";
import { useI18n } from "../../i18n";
import type { MediaItem } from "../../types";
import { PicasaTextOverlayLayer } from "../common/PicasaTextOverlay";

interface LightboxProps {
  items: MediaItem[];
  currentIndex: number | null;
  slideshowIntervalSec: number;
  onChangeIndex: (index: number) => void;
  onClose: () => void;
  onRotate: (mediaId: number, delta: number) => Promise<void>;
  onSaveCaption: (mediaId: number, caption: string) => Promise<void>;
  onUpdateDate?: (mediaId: number, userTakenAt: string | null) => Promise<void>;
  onAddToAlbum: (mediaId: number) => void;
  onStartPresentation?: (index: number) => void;
}

export function Lightbox({
  items,
  currentIndex,
  slideshowIntervalSec,
  onChangeIndex,
  onClose,
  onRotate,
  onSaveCaption,
  onUpdateDate,
  onAddToAlbum,
  onStartPresentation,
}: LightboxProps) {
  const { lang, t } = useI18n();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [zoomed, setZoomed] = useState(false);
  const [slideshow, setSlideshow] = useState(false);
  const [captionDraft, setCaptionDraft] = useState("");
  const [captionSaved, setCaptionSaved] = useState(false);
  const [editingDate, setEditingDate] = useState(false);
  const [dateDraft, setDateDraft] = useState("");
  const [timeDraft, setTimeDraft] = useState("");
  const [fullFallback, setFullFallback] = useState(false);
  const [videoLoading, setVideoLoading] = useState(false);
  const [videoFailed, setVideoFailed] = useState(false);

  const item =
    currentIndex != null && currentIndex >= 0 && currentIndex < items.length
      ? items[currentIndex]
      : null;

  useEffect(() => {
    const dlg = dialogRef.current;
    if (!dlg) return;
    if (item && !dlg.open) {
      dlg.showModal();
    } else if (!item && dlg.open) {
      dlg.close();
    }
  }, [item]);

  useEffect(() => {
    if (!item) return;
    setCaptionDraft(item.caption);
    setCaptionSaved(false);
    setEditingDate(false);
    setDateDraft(item.takenAt ? item.takenAt.slice(0, 10) : "");
    setTimeDraft(
      item.takenAt && item.takenAt.length >= 16
        ? item.takenAt.slice(11, 16)
        : "12:00"
    );
    setZoomed(false);
    setFullFallback(false);
    setVideoLoading(item.mediaType === "video");
    setVideoFailed(false);
  }, [item?.id]);

  // Keyboard navigation
  useEffect(() => {
    if (!item || currentIndex == null) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) {
        return;
      }
      if (e.key === "ArrowRight") {
        e.preventDefault();
        if (currentIndex < items.length - 1) onChangeIndex(currentIndex + 1);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        if (currentIndex > 0) onChangeIndex(currentIndex - 1);
      } else if (e.key === " ") {
        if (item.mediaType !== "video") {
          e.preventDefault();
          setSlideshow((s) => !s);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [item, currentIndex, items.length, onChangeIndex]);

  // Slideshow timer
  useEffect(() => {
    if (!slideshow || currentIndex == null) return;
    const timer = window.setInterval(() => {
      if (currentIndex < items.length - 1) {
        onChangeIndex(currentIndex + 1);
      } else {
        onChangeIndex(0);
      }
    }, Math.max(2, slideshowIntervalSec) * 1000);
    return () => window.clearInterval(timer);
  }, [slideshow, currentIndex, items.length, slideshowIntervalSec, onChangeIndex]);

  if (!item || currentIndex == null) return null;

  const hasPrev = currentIndex > 0;
  const hasNext = currentIndex < items.length - 1;

  const handleSaveCaption = async () => {
    await onSaveCaption(item.id, captionDraft);
    setCaptionSaved(true);
    window.setTimeout(() => setCaptionSaved(false), 1800);
  };

  return (
    <dialog
      ref={dialogRef}
      aria-label={item.caption || item.filename}
      className="lightbox-dialog"
      onClose={() => {
        setSlideshow(false);
        onClose();
      }}
    >
      {/* Top bar */}
      <div className="flex items-center justify-between px-5 py-3 bg-black/70 border-b border-white/10 shrink-0">
        <div className="min-w-0">
          <div className="text-base font-semibold text-white truncate">
            {item.filename}
          </div>
          <div className="text-xs text-gray-300 tabular-nums">
            {currentIndex + 1} / {items.length}
            {item.takenAt ? ` • ${formatTakenAt(item.takenAt, lang)}` : ""}
            {item.userTakenAt ? ` (${t.dateCustomBadge})` : ""}
            {item.folderName ? ` • ${item.folderName}` : ""}
          </div>
        </div>
        <button
          type="button"
          autoFocus
          onClick={() => dialogRef.current?.close()}
          className="inline-flex items-center gap-2 rounded-xl bg-white/15 hover:bg-white/25 px-4 py-2 text-base font-medium text-white min-h-[44px]"
        >
          <X className="w-5 h-5" aria-hidden="true" />
          <span>{t.close}</span>
        </button>
      </div>

      {/* Main media viewport */}
      <div className="relative flex-1 flex items-center justify-center overflow-auto bg-[#0b0d10] p-4 min-h-0">
        {/* Big Previous button */}
        {hasPrev && (
          <button
            type="button"
            onClick={() => onChangeIndex(currentIndex - 1)}
            aria-label={t.previous}
            className="fixed left-4 top-1/2 -translate-y-1/2 z-10 inline-flex items-center gap-1 rounded-2xl bg-black/65 hover:bg-black/85 border border-white/20 px-4 py-4 text-white shadow-lg"
          >
            <ChevronLeft className="w-7 h-7" aria-hidden="true" />
            <span className="hidden sm:inline text-base font-medium">{t.previous}</span>
          </button>
        )}

        {/* Image or Video */}
        {item.mediaType === "video" ? (
          <div className="relative flex flex-col items-center justify-center max-w-full max-h-full">
            {videoLoading && !videoFailed && (
              <div className="mb-3 inline-flex items-center gap-2 rounded-xl bg-white/10 px-4 py-2 text-sm text-white">
                <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
                <span>{t.videoPreparing}</span>
              </div>
            )}
            {videoFailed ? (
              <div className="rounded-xl bg-red-950/70 border border-red-400/40 px-6 py-4 text-base text-red-100">
                {t.videoError}
              </div>
            ) : (
              <video
                key={item.id}
                src={videoStreamUrl(item.id)}
                controls
                autoPlay
                onCanPlay={() => setVideoLoading(false)}
                onError={() => {
                  setVideoLoading(false);
                  setVideoFailed(true);
                }}
                className="max-h-[72vh] max-w-[88vw] rounded-lg shadow-2xl bg-black"
              />
            )}
          </div>
        ) : (
          <div
            style={{
              transform:
                !fullFallback && item.userRotation !== 0
                  ? `rotate(${item.userRotation}deg)`
                  : undefined,
            }}
            className="relative inline-flex items-center justify-center transition-transform duration-200"
          >
            <img
              key={`${item.id}-${item.userRotation}`}
              src={
                fullFallback
                  ? thumbUrl(item.id, item.userRotation)
                  : fullImageUrl(item.id)
              }
              alt={item.caption || item.filename}
              onError={() => setFullFallback(true)}
              onClick={() => setZoomed((z) => !z)}
              style={{
                imageOrientation: "from-image",
              }}
              className={`block select-none ${
                zoomed
                  ? "max-w-none cursor-zoom-out"
                  : "max-h-[72vh] max-w-[85vw] object-contain cursor-zoom-in"
              }`}
            />
            <PicasaTextOverlayLayer overlays={item.picasaTextOverlays} />
          </div>
        )}

        {/* Big Next button */}
        {hasNext && (
          <button
            type="button"
            onClick={() => onChangeIndex(currentIndex + 1)}
            aria-label={t.next}
            className="fixed right-4 top-1/2 -translate-y-1/2 z-10 inline-flex items-center gap-1 rounded-2xl bg-black/65 hover:bg-black/85 border border-white/20 px-4 py-4 text-white shadow-lg"
          >
            <span className="hidden sm:inline text-base font-medium">{t.next}</span>
            <ChevronRight className="w-7 h-7" aria-hidden="true" />
          </button>
        )}
      </div>

      {/* Caption & Action Toolbar */}
      <div className="bg-black/80 border-t border-white/15 px-5 py-3 space-y-3 shrink-0">
        {/* Always-readable caption bar */}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleSaveCaption();
          }}
          className="flex items-center gap-2 max-w-3xl mx-auto"
        >
          <label htmlFor="lightbox-caption" className="visually-hidden">
            {t.captionLabel}
          </label>
          <input
            id="lightbox-caption"
            type="text"
            value={captionDraft}
            onChange={(e) => setCaptionDraft(e.target.value)}
            placeholder={t.captionPlaceholder}
            className="flex-1 min-h-[42px] rounded-xl border border-white/20 bg-white/10 px-4 py-2 text-base text-white placeholder:text-gray-400"
          />
          <button
            type="submit"
            disabled={captionDraft.trim() === item.caption}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 hover:bg-blue-500 disabled:opacity-40 px-4 py-2 text-sm font-semibold text-white min-h-[42px]"
          >
            {captionSaved ? (
              <>
                <Check className="w-4 h-4" aria-hidden="true" />
                <span>{t.saved}</span>
              </>
            ) : (
              <span>{t.save}</span>
            )}
          </button>
        </form>

        {/* Optional inline Date & Time override bar (SQLite-only, original file stays read-only) */}
        {editingDate && onUpdateDate && (
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              if (!dateDraft) return;
              const hhmm = timeDraft && /^\d{2}:\d{2}$/.test(timeDraft) ? timeDraft : "00:00";
              await onUpdateDate(item.id, `${dateDraft}T${hhmm}:00`);
              setEditingDate(false);
            }}
            className="flex flex-wrap items-center justify-center gap-2.5 max-w-3xl mx-auto rounded-xl border border-white/20 bg-white/10 px-4 py-2.5"
          >
            <label htmlFor="lightbox-edit-date" className="text-sm font-medium text-gray-200">
              {t.dateLabel}:
            </label>
            <input
              id="lightbox-edit-date"
              type="date"
              required
              value={dateDraft}
              onChange={(e) => setDateDraft(e.target.value)}
              className="min-h-[38px] rounded-lg border border-white/25 bg-black/50 px-3 py-1.5 text-sm text-white"
            />
            <label htmlFor="lightbox-edit-time" className="text-sm font-medium text-gray-200">
              {t.timeLabel}:
            </label>
            <input
              id="lightbox-edit-time"
              type="time"
              value={timeDraft}
              onChange={(e) => setTimeDraft(e.target.value)}
              className="min-h-[38px] rounded-lg border border-white/25 bg-black/50 px-3 py-1.5 text-sm text-white"
            />
            <button
              type="submit"
              disabled={!dateDraft}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-40 px-3.5 py-1.5 text-sm font-semibold text-white min-h-[38px]"
            >
              <Check className="w-4 h-4" aria-hidden="true" />
              <span>{t.save}</span>
            </button>
            {item.userTakenAt && (
              <button
                type="button"
                onClick={async () => {
                  await onUpdateDate(item.id, null);
                  setEditingDate(false);
                }}
                className="inline-flex items-center gap-1.5 rounded-lg bg-white/15 hover:bg-white/25 px-3.5 py-1.5 text-sm font-medium text-amber-200 min-h-[38px]"
              >
                <RotateCcw className="w-4 h-4" aria-hidden="true" />
                <span>{t.resetOriginalDate}</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setEditingDate(false)}
              className="rounded-lg bg-white/10 hover:bg-white/20 px-3 py-1.5 text-sm text-gray-200 min-h-[38px]"
            >
              {t.cancel}
            </button>
          </form>
        )}

        {/* Clear Icon + Text controls */}
        <div className="flex flex-wrap items-center justify-center gap-2.5">
          {onStartPresentation && (
            <button
              type="button"
              onClick={() => {
                setSlideshow(false);
                onStartPresentation(currentIndex);
              }}
              className="inline-flex items-center gap-2 rounded-xl bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-semibold text-white min-h-[42px]"
            >
              <Maximize2 className="w-4 h-4" aria-hidden="true" />
              <span>{t.presentationStartBtn}</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setSlideshow((s) => !s)}
            className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-sm font-medium min-h-[42px] ${
              slideshow
                ? "bg-blue-600 text-white"
                : "bg-white/15 hover:bg-white/25 text-white"
            }`}
          >
            {slideshow ? (
              <Pause className="w-4 h-4" aria-hidden="true" />
            ) : (
              <Play className="w-4 h-4" aria-hidden="true" />
            )}
            <span>{slideshow ? t.slideshowStop : t.slideshowStart}</span>
          </button>

          {item.mediaType !== "video" && (
            <>
              <button
                type="button"
                onClick={() => void onRotate(item.id, -90)}
                className="inline-flex items-center gap-2 rounded-xl bg-white/15 hover:bg-white/25 px-4 py-2 text-sm font-medium text-white min-h-[42px]"
              >
                <RotateCcw className="w-4 h-4" aria-hidden="true" />
                <span>{t.rotateLeft}</span>
              </button>

              <button
                type="button"
                onClick={() => void onRotate(item.id, 90)}
                className="inline-flex items-center gap-2 rounded-xl bg-white/15 hover:bg-white/25 px-4 py-2 text-sm font-medium text-white min-h-[42px]"
              >
                <RotateCw className="w-4 h-4" aria-hidden="true" />
                <span>{t.rotateRight}</span>
              </button>

              <button
                type="button"
                onClick={() => setZoomed((z) => !z)}
                className="inline-flex items-center gap-2 rounded-xl bg-white/15 hover:bg-white/25 px-4 py-2 text-sm font-medium text-white min-h-[42px]"
              >
                {zoomed ? (
                  <ZoomOut className="w-4 h-4" aria-hidden="true" />
                ) : (
                  <ZoomIn className="w-4 h-4" aria-hidden="true" />
                )}
                <span>{zoomed ? t.zoomFit : t.zoomIn}</span>
              </button>
            </>
          )}

          <button
            type="button"
            onClick={() => onAddToAlbum(item.id)}
            className="inline-flex items-center gap-2 rounded-xl bg-white/15 hover:bg-white/25 px-4 py-2 text-sm font-medium text-white min-h-[42px]"
          >
            <FolderPlus className="w-4 h-4" aria-hidden="true" />
            <span>{t.addToAlbum}</span>
          </button>

          {onUpdateDate && (
            <button
              type="button"
              aria-pressed={editingDate}
              onClick={() => {
                setDateDraft(item.takenAt ? item.takenAt.slice(0, 10) : "");
                setTimeDraft(
                  item.takenAt && item.takenAt.length >= 16
                    ? item.takenAt.slice(11, 16)
                    : "12:00"
                );
                setEditingDate((v) => !v);
              }}
              className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-sm font-medium min-h-[42px] ${
                editingDate
                  ? "bg-blue-600 text-white"
                  : "bg-white/15 hover:bg-white/25 text-white"
              }`}
            >
              <Calendar className="w-4 h-4" aria-hidden="true" />
              <span>{t.editDate}</span>
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}
