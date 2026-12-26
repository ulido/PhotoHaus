import { useEffect, useMemo, useState } from "react";
import { FolderPlus, Images, Plus, Search, X } from "lucide-react";
import { thumbUrl } from "../../api";
import { useI18n } from "../../i18n";
import type { AlbumSummary } from "../../types";
import { ModalDialog } from "../common/ModalDialog";

interface AlbumFormModalProps {
  open: boolean;
  editingAlbum: AlbumSummary | null;
  onClose: () => void;
  onSubmit: (
    name: string,
    description: string,
    dateDisplay: string
  ) => Promise<void>;
}

export function AlbumFormModal({
  open,
  editingAlbum,
  onClose,
  onSubmit,
}: AlbumFormModalProps) {
  const { t } = useI18n();
  const [name, setName] = useState("");
  const [dateDisplay, setDateDisplay] = useState("");
  const [description, setDescription] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) {
      setName(editingAlbum?.name ?? "");
      setDateDisplay(editingAlbum?.albumDateDisplay ?? "");
      setDescription(editingAlbum?.description ?? "");
    }
  }, [open, editingAlbum]);

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    setSaving(true);
    try {
      await onSubmit(name.trim(), description.trim(), dateDisplay.trim());
      onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title={editingAlbum ? t.albumModalEditTitle : t.albumModalCreateTitle}
      widthClass="w-[500px]"
    >
      <form onSubmit={(e) => void handleSave(e)} className="space-y-4">
        <div>
          <label
            htmlFor="album-name-input"
            className="block text-sm font-semibold text-ink mb-1.5"
          >
            {t.albumNameLabel}
          </label>
          <input
            id="album-name-input"
            type="text"
            required
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            className="w-full min-h-[44px] rounded-xl border border-line bg-canvas px-3.5 py-2 text-base text-ink"
          />
        </div>

        <div>
          <label
            htmlFor="album-date-input"
            className="block text-sm font-semibold text-ink mb-1.5"
          >
            {t.albumDateLabel}
          </label>
          <input
            id="album-date-input"
            type="text"
            value={dateDisplay}
            onChange={(e) => setDateDisplay(e.target.value)}
            placeholder="z. B. September 2026"
            className="w-full min-h-[44px] rounded-xl border border-line bg-canvas px-3.5 py-2 text-base text-ink"
          />
        </div>

        <div>
          <label
            htmlFor="album-desc-input"
            className="block text-sm font-semibold text-ink mb-1.5"
          >
            {t.albumDescLabel}
          </label>
          <textarea
            id="album-desc-input"
            rows={3}
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            className="w-full rounded-xl border border-line bg-canvas px-3.5 py-2 text-base text-ink"
          />
        </div>

        <div className="flex justify-end gap-2.5 pt-2">
          <button
            type="button"
            onClick={onClose}
            className="rounded-xl border border-line bg-surface hover:bg-subtle px-4 py-2.5 text-sm font-medium text-ink min-h-[44px]"
          >
            {t.cancel}
          </button>
          <button
            type="submit"
            disabled={!name.trim() || saving}
            className="rounded-xl bg-accent hover:bg-accent-hover disabled:opacity-50 px-5 py-2.5 text-sm font-semibold text-white min-h-[44px]"
          >
            {editingAlbum ? t.save : t.create}
          </button>
        </div>
      </form>
    </ModalDialog>
  );
}

interface AddToAlbumModalProps {
  open: boolean;
  albums: AlbumSummary[];
  count: number;
  onClose: () => void;
  onPickAlbum: (albumId: number) => Promise<void>;
  onCreateAndAdd: (newAlbumName: string) => Promise<void>;
}

export function AddToAlbumModal({
  open,
  albums,
  count,
  onClose,
  onPickAlbum,
  onCreateAndAdd,
}: AddToAlbumModalProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");

  useEffect(() => {
    if (open) setQuery("");
  }, [open]);

  const trimmed = query.trim();
  const qLower = trimmed.toLowerCase();

  const recentAlbums = useMemo(() => {
    return [...albums]
      .filter((a) => Boolean(a.lastUsedAt))
      .sort((a, b) => (b.lastUsedAt ?? "").localeCompare(a.lastUsedAt ?? ""))
      .slice(0, 5);
  }, [albums]);

  const recentIds = useMemo(
    () => new Set(recentAlbums.map((a) => a.id)),
    [recentAlbums]
  );

  const filteredAlbums = useMemo(() => {
    if (!qLower) {
      return albums.filter((a) => !recentIds.has(a.id));
    }
    return albums.filter(
      (a) =>
        a.name.toLowerCase().includes(qLower) ||
        (a.albumDateDisplay ?? "").toLowerCase().includes(qLower) ||
        a.description.toLowerCase().includes(qLower)
    );
  }, [albums, qLower, recentIds]);

  const exactMatchExists = useMemo(
    () => albums.some((a) => a.name.trim().toLowerCase() === qLower),
    [albums, qLower]
  );

  const renderAlbumRow = (alb: AlbumSummary) => (
    <li key={alb.id}>
      <button
        type="button"
        onClick={() => void onPickAlbum(alb.id).then(onClose)}
        className="w-full flex items-center gap-3 rounded-xl border border-line bg-canvas hover:bg-accent-soft px-3 py-2 text-left min-h-[56px] transition-colors"
      >
        <div className="h-11 w-11 rounded-lg overflow-hidden bg-subtle border border-line shrink-0 flex items-center justify-center">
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
          <div className="font-semibold text-sm text-ink truncate">
            {alb.name}
          </div>
          <div className="text-xs text-muted mt-0.5 flex items-center gap-1.5">
            {alb.albumDateDisplay && (
              <span className="truncate">{alb.albumDateDisplay}</span>
            )}
            <span className="tabular-nums shrink-0">
              {alb.albumDateDisplay ? "• " : ""}
              {t.itemsCount(alb.itemCount)}
            </span>
          </div>
        </div>
        <FolderPlus className="w-5 h-5 text-accent shrink-0" aria-hidden="true" />
      </button>
    </li>
  );

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title={`${t.addToAlbumTitle} (${t.itemsCount(count)})`}
      widthClass="w-[540px]"
    >
      <div className="space-y-4">
        {/* Unified live search & quick-create input */}
        <div className="relative">
          <label htmlFor="album-picker-search" className="visually-hidden">
            {t.albumSearchLabel}
          </label>
          <Search
            className="pointer-events-none absolute left-3.5 top-1/2 -translate-y-1/2 w-5 h-5 text-muted"
            aria-hidden="true"
          />
          <input
            id="album-picker-search"
            type="search"
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && trimmed) {
                e.preventDefault();
                if (filteredAlbums.length === 1) {
                  void onPickAlbum(filteredAlbums[0].id).then(onClose);
                } else if (!exactMatchExists) {
                  void onCreateAndAdd(trimmed).then(onClose);
                }
              }
            }}
            placeholder={t.albumSearchPlaceholder}
            className="w-full min-h-[46px] rounded-xl border border-line bg-canvas pl-11 pr-10 py-2 text-base text-ink placeholder:text-muted"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label={t.clearSelection}
              className="absolute right-2 top-1/2 -translate-y-1/2 rounded-lg p-1.5 text-muted hover:text-ink hover:bg-subtle"
            >
              <X className="w-4 h-4" aria-hidden="true" />
            </button>
          )}
        </div>

        {/* Create new album button whenever user typed a new name */}
        {trimmed.length > 0 && !exactMatchExists && (
          <button
            type="button"
            onClick={() => void onCreateAndAdd(trimmed).then(onClose)}
            className="w-full inline-flex items-center justify-center gap-2 rounded-xl bg-accent hover:bg-accent-hover px-4 py-3 text-sm font-semibold text-white min-h-[46px] shadow-sm"
          >
            <Plus className="w-5 h-5 shrink-0" aria-hidden="true" />
            <span className="truncate">{t.createAlbumAndAdd(trimmed)}</span>
          </button>
        )}

        <div className="max-h-[380px] overflow-y-auto space-y-4 pr-1">
          {/* Recently Used section (shown when not actively searching) */}
          {!qLower && recentAlbums.length > 0 && (
            <section className="space-y-1.5">
              <h2 className="text-xs font-bold uppercase tracking-wider text-muted px-1 m-0">
                {t.recentAlbums}
              </h2>
              <ul role="list" className="space-y-1.5">
                {recentAlbums.map(renderAlbumRow)}
              </ul>
            </section>
          )}

          {/* All / Filtered Albums */}
          {filteredAlbums.length > 0 ? (
            <section className="space-y-1.5">
              {!qLower && recentAlbums.length > 0 && (
                <h2 className="text-xs font-bold uppercase tracking-wider text-muted px-1 m-0">
                  {t.allAlbums}
                </h2>
              )}
              <ul role="list" className="space-y-1.5">
                {filteredAlbums.map(renderAlbumRow)}
              </ul>
            </section>
          ) : (
            qLower && (
              <p className="text-sm text-muted text-center py-4 m-0">
                {t.noMatchingAlbums}
              </p>
            )
          )}
        </div>
      </div>
    </ModalDialog>
  );
}

interface ConfirmDeleteAlbumModalProps {
  album: AlbumSummary | null;
  onClose: () => void;
  onConfirm: (albumId: number) => Promise<void>;
}

export function ConfirmDeleteAlbumModal({
  album,
  onClose,
  onConfirm,
}: ConfirmDeleteAlbumModalProps) {
  const { t } = useI18n();
  if (!album) return null;

  return (
    <ModalDialog
      open={true}
      onClose={onClose}
      title={t.deleteAlbum}
      widthClass="w-[460px]"
    >
      <div className="space-y-5">
        <p className="text-base text-ink m-0">
          {t.deleteAlbumConfirm(album.name)}
        </p>
        <div className="flex justify-end gap-2.5">
          {/* Focus safe action by default (Modern Web Guidance) */}
          <button
            type="button"
            autoFocus
            onClick={onClose}
            className="rounded-xl border border-line bg-surface hover:bg-subtle px-5 py-2.5 text-sm font-semibold text-ink min-h-[44px]"
          >
            {t.cancel}
          </button>
          <button
            type="button"
            onClick={() => void onConfirm(album.id).then(onClose)}
            className="rounded-xl bg-danger hover:opacity-90 px-5 py-2.5 text-sm font-semibold text-white min-h-[44px]"
          >
            {t.delete}
          </button>
        </div>
      </div>
    </ModalDialog>
  );
}
