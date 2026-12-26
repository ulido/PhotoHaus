import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  X,
} from "lucide-react";
import { api, fullImageUrl, thumbUrl, videoStreamUrl } from "../../api";
import { useI18n } from "../../i18n";
import type { MediaItem } from "../../types";
import { PicasaTextOverlayLayer } from "../common/PicasaTextOverlay";

export interface PresentationConfig {
  title: string;
  subtitle?: string | null;
  description?: string | null;
  coverMediaId?: number | null;
  coverRotation?: number;
  showTitleCard: boolean;
  startIndex: number; // -1 for title card, >= 0 for specific item
}

interface PresentationModeProps {
  config: PresentationConfig | null;
  items: MediaItem[];
  defaultIntervalSec: number;
  onClose: () => void;
}

const SPEED_OPTIONS = [2, 4, 6] as const;

export function PresentationMode({
  config,
  items,
  defaultIntervalSec,
  onClose,
}: PresentationModeProps) {
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hideTimerRef = useRef<number | null>(null);
  const hudHoveredRef = useRef(false);
  const closedRef = useRef(false);

  const [slideIndex, setSlideIndex] = useState<number>(-1);
  const [autoPlay, setAutoPlay] = useState(false);
  const [intervalSec, setIntervalSec] = useState<number>(() =>
    SPEED_OPTIONS.includes(defaultIntervalSec as 2 | 4 | 6)
      ? defaultIntervalSec
      : 4
  );
  const [hudVisible, setHudVisible] = useState(true);
  const [fullFallback, setFullFallback] = useState(false);
  const [videoLoading, setVideoLoading] = useState(false);
  const [videoFailed, setVideoFailed] = useState(false);

  const isOpen = config != null && items.length > 0;
  const isTitleCard = slideIndex === -1;
  const item =
    slideIndex >= 0 && slideIndex < items.length ? items[slideIndex] : null;
  const hasPrev = isTitleCard
    ? false
    : slideIndex > 0 || Boolean(config?.showTitleCard);
  const hasNext = isTitleCard
    ? items.length > 0
    : slideIndex < items.length - 1;
  const isAtEnd = !isTitleCard && slideIndex === items.length - 1;

  const clearHideTimer = useCallback(() => {
    if (hideTimerRef.current != null) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
  }, []);

  const scheduleHudHide = useCallback(() => {
    clearHideTimer();
    hideTimerRef.current = window.setTimeout(() => {
      if (!hudHoveredRef.current) {
        setHudVisible(false);
      }
    }, 2800);
  }, [clearHideTimer]);

  const revealHud = useCallback(
    (autoHide = true) => {
      setHudVisible(true);
      if (autoHide) {
        scheduleHudHide();
      } else {
        clearHideTimer();
      }
    },
    [scheduleHudHide, clearHideTimer]
  );

  // Sync open/close with native <dialog> and macOS fullscreen + sleep prevention
  useEffect(() => {
    const dlg = dialogRef.current;
    if (!isOpen || !config) {
      if (dlg?.open) dlg.close();
      return;
    }
    closedRef.current = false;
    setSlideIndex(config.showTitleCard ? config.startIndex : Math.max(0, config.startIndex));
    setAutoPlay(false);
    setHudVisible(true);
    setFullFallback(false);
    setVideoFailed(false);

    if (dlg && !dlg.open) {
      dlg.showModal();
    }
    void api.setPresentationMode(true).catch(() => {});

    return () => {
      clearHideTimer();
      if (!closedRef.current) {
        closedRef.current = true;
        void api.setPresentationMode(false).catch(() => {});
      }
    };
  }, [isOpen, config, clearHideTimer]);

  // Auto-hide HUD shortly after moving off the title card onto photos
  useEffect(() => {
    if (!isOpen) return;
    if (isTitleCard) {
      setHudVisible(true);
      clearHideTimer();
    } else if (isAtEnd) {
      revealHud(true);
    } else if (hudVisible) {
      scheduleHudHide();
    }
  }, [isOpen, isTitleCard, isAtEnd, clearHideTimer, scheduleHudHide, revealHud]);

  // Reset per-item media state
  useEffect(() => {
    if (!item) return;
    setFullFallback(false);
    setVideoLoading(item.mediaType === "video");
    setVideoFailed(false);
  }, [item?.id]);

  // Preload adjacent full-resolution photos for snappy NAS/SMB stepping
  useEffect(() => {
    if (!isOpen) return;
    const indicesToPreload = [slideIndex + 1, slideIndex + 2, slideIndex - 1];
    const preloaded: HTMLImageElement[] = [];
    for (const idx of indicesToPreload) {
      if (idx >= 0 && idx < items.length) {
        const candidate = items[idx];
        if (candidate.mediaType !== "video") {
          const img = new Image();
          img.src = fullImageUrl(candidate.id);
          preloaded.push(img);
        }
      }
    }
    return () => {
      preloaded.length = 0;
    };
  }, [isOpen, slideIndex, items]);

  const goNext = useCallback(() => {
    setSlideIndex((prev) => {
      if (prev < items.length - 1) return prev + 1;
      return prev;
    });
  }, [items.length]);

  const goPrev = useCallback(() => {
    setSlideIndex((prev) => {
      if (prev > 0) return prev - 1;
      if (prev === 0 && config?.showTitleCard) return -1;
      return prev;
    });
  }, [config?.showTitleCard]);

  const restartPresentation = useCallback(() => {
    setAutoPlay(false);
    setSlideIndex(config?.showTitleCard ? -1 : 0);
  }, [config?.showTitleCard]);

  const exitPresentation = useCallback(() => {
    if (closedRef.current) return;
    closedRef.current = true;
    clearHideTimer();
    setAutoPlay(false);
    void api.setPresentationMode(false).catch(() => {});
    if (dialogRef.current?.open) {
      dialogRef.current.close();
    }
    onClose();
  }, [clearHideTimer, onClose]);

  // Optional auto-play timer (ONLY runs when user explicitly starts Diashow; waits for videos via onEnded)
  useEffect(() => {
    if (!isOpen || !autoPlay || isTitleCard) return;
    if (item?.mediaType === "video") return;
    const timer = window.setTimeout(() => {
      if (slideIndex < items.length - 1) {
        setSlideIndex((prev) => prev + 1);
      } else {
        setAutoPlay(false);
        revealHud(false);
      }
    }, intervalSec * 1000);
    return () => window.clearTimeout(timer);
  }, [isOpen, autoPlay, isTitleCard, item?.mediaType, slideIndex, items.length, intervalSec, revealHud]);

  // Keyboard navigation (couch / wireless keyboard / presenter clicker friendly)
  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowRight" || e.key === "PageDown") {
        e.preventDefault();
        goNext();
      } else if (e.key === "ArrowLeft" || e.key === "PageUp") {
        e.preventDefault();
        goPrev();
      } else if (e.key === "Home") {
        e.preventDefault();
        restartPresentation();
      } else if (e.key === "End") {
        e.preventDefault();
        setSlideIndex(items.length - 1);
      } else if (e.key === "Enter" && isTitleCard) {
        e.preventDefault();
        goNext();
      } else if (e.key === " ") {
        e.preventDefault();
        if (isTitleCard) {
          goNext();
        } else if (item?.mediaType === "video" && videoRef.current) {
          if (videoRef.current.paused) {
            void videoRef.current.play().catch(() => {});
          } else {
            videoRef.current.pause();
          }
        } else {
          setAutoPlay((prev) => !prev);
          revealHud(true);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isOpen, isTitleCard, item?.mediaType, items.length, goNext, goPrev, restartPresentation, revealHud]);

  // Pick a fast local WebP thumbnail for the blurred title-card backdrop
  const coverBackdrop = useMemo(() => {
    if (!config) return null;
    if (config.coverMediaId) {
      return thumbUrl(config.coverMediaId, config.coverRotation ?? 0);
    }
    const firstPhoto = items.find((i) => i.mediaType !== "video") ?? items[0];
    return firstPhoto ? thumbUrl(firstPhoto.id, firstPhoto.userRotation) : null;
  }, [config, items]);

  if (!isOpen || !config) return null;

  const isQuarterTurn =
    item != null && !fullFallback && Math.abs(item.userRotation) % 180 !== 0;

  const handleStageClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (isTitleCard) {
      goNext();
      return;
    }
    if (item?.mediaType === "video") return;
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = (e.clientX - rect.left) / Math.max(rect.width, 1);
    if (relX < 0.28) {
      goPrev();
    } else {
      goNext();
    }
  };

  return (
    <dialog
      ref={dialogRef}
      aria-label={config.title}
      className={`presentation-dialog select-none ${
        !isTitleCard && !hudVisible ? "cursor-none" : "cursor-default"
      }`}
      onMouseMove={() => {
        if (!isTitleCard) {
          revealHud(true);
        }
      }}
      onClose={() => {
        exitPresentation();
      }}
    >
      {/* Main full-bleed stage */}
      <div
        onClick={handleStageClick}
        className="relative w-screen h-screen bg-black flex items-center justify-center overflow-hidden"
      >
        {isTitleCard ? (
          /* Album Title Card */
          <div className="presentation-slide-enter relative w-full h-full flex flex-col items-center justify-center px-10 text-center overflow-hidden">
            {coverBackdrop && (
              <img
                src={coverBackdrop}
                alt=""
                aria-hidden="true"
                className="pointer-events-none absolute inset-0 w-full h-full object-cover blur-3xl opacity-35 scale-110"
              />
            )}
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 bg-gradient-to-b from-black/55 via-black/45 to-black/80"
            />

            <div className="relative z-10 max-w-4xl flex flex-col items-center">
              {config.subtitle && (
                <p className="text-lg sm:text-2xl font-medium tracking-wide text-white/80 mb-3">
                  {config.subtitle}
                </p>
              )}
              <h1 className="text-4xl sm:text-6xl font-bold tracking-tight text-white drop-shadow-lg m-0">
                {config.title}
              </h1>
              {config.description && (
                <p className="mt-5 text-lg sm:text-xl text-white/85 max-w-2xl leading-relaxed">
                  {config.description}
                </p>
              )}
              <p className="mt-4 text-base font-medium text-white/70">
                {t.itemsCount(items.length)}
              </p>

              <button
                type="button"
                autoFocus
                onClick={(e) => {
                  e.stopPropagation();
                  goNext();
                }}
                className="mt-10 inline-flex items-center gap-3 rounded-2xl bg-white text-gray-950 hover:bg-gray-100 px-8 py-4 text-lg font-bold shadow-2xl min-h-[56px] transition-colors"
              >
                <Play className="w-6 h-6 fill-current" aria-hidden="true" />
                <span>{t.presentationTitleStart}</span>
              </button>

              <p className="mt-6 text-sm text-white/60">
                {t.presentationHintKeys}
              </p>
            </div>
          </div>
        ) : item ? (
          /* Fullscreen Photo or Video Slide */
          <div
            key={item.id}
            className="presentation-slide-enter w-full h-full flex items-center justify-center"
          >
            {item.mediaType === "video" ? (
              <div
                onClick={(e) => e.stopPropagation()}
                className="relative flex flex-col items-center justify-center w-full h-full p-2"
              >
                {videoLoading && !videoFailed && (
                  <div className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 inline-flex items-center gap-2 rounded-xl bg-black/75 border border-white/15 px-5 py-3 text-base text-white">
                    <Loader2 className="w-5 h-5 animate-spin" aria-hidden="true" />
                    <span>{t.videoPreparing}</span>
                  </div>
                )}
                {videoFailed ? (
                  <div className="rounded-xl bg-red-950/80 border border-red-400/40 px-6 py-4 text-lg text-red-100">
                    {t.videoError}
                  </div>
                ) : (
                  <video
                    ref={videoRef}
                    key={item.id}
                    src={videoStreamUrl(item.id)}
                    controls={hudVisible}
                    autoPlay
                    playsInline
                    onCanPlay={() => setVideoLoading(false)}
                    onError={() => {
                      setVideoLoading(false);
                      setVideoFailed(true);
                    }}
                    onEnded={() => {
                      if (autoPlay) {
                        if (slideIndex < items.length - 1) {
                          setSlideIndex((prev) => prev + 1);
                        } else {
                          setAutoPlay(false);
                          revealHud(false);
                        }
                      }
                    }}
                    className="max-h-screen max-w-screen w-auto h-auto bg-black"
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
                className="relative inline-flex items-center justify-center"
              >
                <img
                  src={
                    fullFallback
                      ? thumbUrl(item.id, item.userRotation)
                      : fullImageUrl(item.id)
                  }
                  alt={item.caption || item.filename}
                  onError={() => setFullFallback(true)}
                  style={{
                    imageOrientation: "from-image",
                    maxWidth: isQuarterTurn ? "100vh" : "100vw",
                    maxHeight: isQuarterTurn ? "100vw" : "100vh",
                  }}
                  className="block object-contain select-none"
                />
                <PicasaTextOverlayLayer overlays={item.picasaTextOverlays} />
              </div>
            )}

            {/* Clean TV-style caption subtitle (only shown when photo actually has a caption) */}
            {item.caption.trim().length > 0 && (
              <div
                onClick={(e) => e.stopPropagation()}
                className={`pointer-events-none fixed left-1/2 -translate-x-1/2 z-20 max-w-4xl px-6 py-3 rounded-2xl bg-black/70 backdrop-blur-md text-white text-xl sm:text-2xl font-medium text-center shadow-2xl transition-all duration-300 ${
                  hudVisible ? "bottom-24" : "bottom-8"
                }`}
              >
                {item.caption}
              </div>
            )}
          </div>
        ) : null}

        {/* Top-right subtle counter + Exit pill (auto-hides on photo slides) */}
        <div
          onClick={(e) => e.stopPropagation()}
          onMouseEnter={() => {
            hudHoveredRef.current = true;
            clearHideTimer();
          }}
          onMouseLeave={() => {
            hudHoveredRef.current = false;
            if (!isTitleCard) scheduleHudHide();
          }}
          className={`fixed top-5 right-5 z-30 flex items-center gap-3 transition-opacity duration-300 ${
            hudVisible || isTitleCard
              ? "opacity-100"
              : "opacity-0 pointer-events-none"
          }`}
        >
          {!isTitleCard && (
            <div className="rounded-xl bg-black/65 backdrop-blur-md border border-white/15 px-3.5 py-2 text-sm font-medium text-white/90 tabular-nums">
              {isAtEnd ? `${t.presentationEndBadge} • ` : ""}
              {slideIndex + 1} / {items.length}
            </div>
          )}
          <button
            type="button"
            onClick={exitPresentation}
            className="inline-flex items-center gap-2 rounded-xl bg-black/65 hover:bg-black/85 backdrop-blur-md border border-white/20 px-4 py-2 text-sm font-semibold text-white min-h-[44px]"
          >
            <X className="w-5 h-5" aria-hidden="true" />
            <span>{t.presentationExit}</span>
          </button>
        </div>

        {/* Left / Right edge arrows (only on photo slides when HUD is visible) */}
        {!isTitleCard && hasPrev && (
          <button
            type="button"
            aria-label={t.previous}
            onClick={(e) => {
              e.stopPropagation();
              goPrev();
            }}
            onMouseEnter={() => {
              hudHoveredRef.current = true;
              clearHideTimer();
            }}
            onMouseLeave={() => {
              hudHoveredRef.current = false;
              scheduleHudHide();
            }}
            className={`fixed left-5 top-1/2 -translate-y-1/2 z-30 inline-flex items-center justify-center rounded-2xl bg-black/60 hover:bg-black/85 backdrop-blur-md border border-white/20 p-4 text-white shadow-xl transition-opacity duration-300 ${
              hudVisible ? "opacity-100" : "opacity-0 pointer-events-none"
            }`}
          >
            <ChevronLeft className="w-8 h-8" aria-hidden="true" />
          </button>
        )}

        {!isTitleCard && hasNext && (
          <button
            type="button"
            aria-label={t.next}
            onClick={(e) => {
              e.stopPropagation();
              goNext();
            }}
            onMouseEnter={() => {
              hudHoveredRef.current = true;
              clearHideTimer();
            }}
            onMouseLeave={() => {
              hudHoveredRef.current = false;
              scheduleHudHide();
            }}
            className={`fixed right-5 top-1/2 -translate-y-1/2 z-30 inline-flex items-center justify-center rounded-2xl bg-black/60 hover:bg-black/85 backdrop-blur-md border border-white/20 p-4 text-white shadow-xl transition-opacity duration-300 ${
              hudVisible ? "opacity-100" : "opacity-0 pointer-events-none"
            }`}
          >
            <ChevronRight className="w-8 h-8" aria-hidden="true" />
          </button>
        )}

        {/* Bottom minimal floating HUD pill (only on photo/video slides, auto-hides after 2.8s) */}
        {!isTitleCard && (
          <div
            onClick={(e) => e.stopPropagation()}
            onMouseEnter={() => {
              hudHoveredRef.current = true;
              clearHideTimer();
            }}
            onMouseLeave={() => {
              hudHoveredRef.current = false;
              scheduleHudHide();
            }}
            className={`fixed bottom-5 left-1/2 -translate-x-1/2 z-30 flex flex-wrap items-center justify-center gap-2 rounded-2xl bg-black/75 backdrop-blur-md border border-white/15 px-3 py-2 shadow-2xl transition-opacity duration-300 ${
              hudVisible ? "opacity-100" : "opacity-0 pointer-events-none"
            }`}
          >
            <button
              type="button"
              disabled={!hasPrev}
              onClick={goPrev}
              className="inline-flex items-center gap-1.5 rounded-xl bg-white/10 hover:bg-white/20 disabled:opacity-35 px-4 py-2 text-sm font-semibold text-white min-h-[44px]"
            >
              <ChevronLeft className="w-5 h-5" aria-hidden="true" />
              <span>{t.previous}</span>
            </button>

            <button
              type="button"
              onClick={() => setAutoPlay((p) => !p)}
              aria-pressed={autoPlay}
              className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-sm font-semibold min-h-[44px] ${
                autoPlay
                  ? "bg-blue-600 hover:bg-blue-500 text-white"
                  : "bg-white/10 hover:bg-white/20 text-white"
              }`}
            >
              {autoPlay ? (
                <Pause className="w-4 h-4" aria-hidden="true" />
              ) : (
                <Play className="w-4 h-4" aria-hidden="true" />
              )}
              <span>{autoPlay ? t.presentationPause : t.presentationAutoPlay}</span>
            </button>

            {/* Compact speed switcher shown only when automatic slideshow is running */}
            {autoPlay && (
              <div
                role="group"
                aria-label={t.presentationAutoPlay}
                className="flex items-center rounded-xl bg-white/10 p-1 gap-1"
              >
                {SPEED_OPTIONS.map((sec) => {
                  const active = intervalSec === sec;
                  const label =
                    sec === 2
                      ? t.presentationSpeedFast
                      : sec === 4
                        ? t.presentationSpeedMedium
                        : t.presentationSpeedSlow;
                  return (
                    <button
                      key={sec}
                      type="button"
                      onClick={() => setIntervalSec(sec)}
                      aria-pressed={active}
                      className={`rounded-lg px-2.5 py-1.5 text-xs font-semibold min-h-[36px] ${
                        active
                          ? "bg-white text-gray-950"
                          : "text-white/80 hover:bg-white/15"
                      }`}
                    >
                      {label}
                    </button>
                  );
                })}
              </div>
            )}

            {isAtEnd ? (
              <button
                type="button"
                onClick={restartPresentation}
                className="inline-flex items-center gap-1.5 rounded-xl bg-white text-gray-950 hover:bg-gray-100 px-4 py-2 text-sm font-bold min-h-[44px]"
              >
                <RotateCcw className="w-4 h-4" aria-hidden="true" />
                <span>{t.presentationRestart}</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={goNext}
                className="inline-flex items-center gap-1.5 rounded-xl bg-white/10 hover:bg-white/20 px-4 py-2 text-sm font-semibold text-white min-h-[44px]"
              >
                <span>{t.next}</span>
                <ChevronRight className="w-5 h-5" aria-hidden="true" />
              </button>
            )}
          </div>
        )}
      </div>
    </dialog>
  );
}
