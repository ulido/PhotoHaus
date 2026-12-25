import { useEffect, useState } from "react";
import { FolderPlus, Plus } from "lucide-react";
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
  const [newName, setNewName] = useState("");

  useEffect(() => {
    if (open) setNewName("");
  }, [open]);

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title={`${t.addToAlbumTitle} (${t.itemsCount(count)})`}
      widthClass="w-[500px]"
    >
      <div className="space-y-4">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!newName.trim()) return;
            void onCreateAndAdd(newName.trim()).then(onClose);
          }}
          className="flex gap-2"
        >
          <label htmlFor="quick-new-album" className="visually-hidden">
            {t.albumNameLabel}
          </label>
          <input
            id="quick-new-album"
            type="text"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            placeholder={t.newAlbum + "..."}
            className="flex-1 min-h-[44px] rounded-xl border border-line bg-canvas px-3.5 py-2 text-base text-ink"
          />
          <button
            type="submit"
            disabled={!newName.trim()}
            className="inline-flex items-center gap-1.5 rounded-xl bg-accent hover:bg-accent-hover disabled:opacity-50 px-4 py-2 text-sm font-semibold text-white min-h-[44px]"
          >
            <Plus className="w-4 h-4" aria-hidden="true" />
            <span>{t.create}</span>
          </button>
        </form>

        {albums.length > 0 && (
          <ul role="list" className="max-h-[320px] overflow-y-auto space-y-1.5 pr-1">
            {albums.map((alb) => (
              <li key={alb.id}>
                <button
                  type="button"
                  onClick={() => void onPickAlbum(alb.id).then(onClose)}
                  className="w-full flex items-center justify-between gap-3 rounded-xl border border-line bg-canvas hover:bg-accent-soft px-4 py-3 text-left min-h-[48px] transition-colors"
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <FolderPlus className="w-5 h-5 text-accent shrink-0" aria-hidden="true" />
                    <span className="font-semibold text-sm text-ink truncate">
                      {alb.name}
                    </span>
                  </div>
                  <span className="text-xs text-muted shrink-0">
                    {t.itemsCount(alb.itemCount)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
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
