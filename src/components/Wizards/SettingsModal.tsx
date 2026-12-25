import { useEffect, useState } from "react";
import {
  Download,
  FolderOpen,
  HardDrive,
  History,
  Plus,
  RefreshCw,
  Save,
  Trash2,
} from "lucide-react";
import { api, formatBytes, pickDirectory } from "../../api";
import { useI18n } from "../../i18n";
import type {
  AppSettings,
  BackupInfo,
  LibraryRoot,
  UpdateCheckResult,
} from "../../types";
import { ModalDialog } from "../common/ModalDialog";

interface SettingsModalProps {
  open: boolean;
  settings: AppSettings;
  roots: LibraryRoot[];
  appVersion: string;
  onClose: () => void;
  onSaveSettings: (s: AppSettings) => Promise<void>;
  onRootsChanged: () => Promise<void>;
  onOpenPicasaImport: () => void;
  onNotify: (msg: string) => void;
}

export function SettingsModal({
  open,
  settings,
  roots,
  appVersion,
  onClose,
  onSaveSettings,
  onRootsChanged,
  onOpenPicasaImport,
  onNotify,
}: SettingsModalProps) {
  const { t } = useI18n();
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [backups, setBackups] = useState<BackupInfo[]>([]);
  const [updateCheck, setUpdateCheck] = useState<UpdateCheckResult | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setDraft(settings);
    setUpdateCheck(null);
    void api.listBackups().then(setBackups).catch(() => setBackups([]));
  }, [open, settings]);

  const handleSave = async () => {
    await onSaveSettings(draft);
    onClose();
  };

  const handleAddRoot = async () => {
    const dir = await pickDirectory(t.picasaAddPhotoFolder);
    if (!dir) return;
    setBusy(true);
    try {
      await api.addLibraryRoot(dir);
      await onRootsChanged();
    } finally {
      setBusy(false);
    }
  };

  const handleBackupNow = async () => {
    setBusy(true);
    try {
      await api.saveSettings(draft);
      await api.runBackupNow(draft.backupDir);
      const list = await api.listBackups();
      setBackups(list);
      onNotify(t.backupCreated);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async (path: string) => {
    setBusy(true);
    try {
      await api.restoreBackup(path);
      await onRootsChanged();
      onNotify(t.backupRestored);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleCheckUpdate = async () => {
    setBusy(true);
    try {
      await api.saveSettings(draft);
      const res = await api.checkForUpdate();
      setUpdateCheck(res);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title={`${t.settingsTitle} (v${appVersion})`}
      widthClass="w-[680px]"
    >
      <div className="space-y-6">
        {/* Language & Theme */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
          <div>
            <label
              htmlFor="settings-lang"
              className="block text-sm font-bold text-ink mb-1.5"
            >
              {t.settingsLanguage}
            </label>
            <select
              id="settings-lang"
              value={draft.language}
              onChange={(e) =>
                setDraft({ ...draft, language: e.target.value as "de" | "en" })
              }
              className="w-full min-h-[42px] rounded-xl border border-line bg-canvas px-3 text-base text-ink"
            >
              <option value="de">Deutsch</option>
              <option value="en">English</option>
            </select>
          </div>

          <div>
            <label
              htmlFor="settings-theme"
              className="block text-sm font-bold text-ink mb-1.5"
            >
              {t.settingsTheme}
            </label>
            <select
              id="settings-theme"
              value={draft.theme}
              onChange={(e) =>
                setDraft({ ...draft, theme: e.target.value as "light" | "dark" })
              }
              className="w-full min-h-[42px] rounded-xl border border-line bg-canvas px-3 text-base text-ink"
            >
              <option value="light">{t.settingsThemeLight}</option>
              <option value="dark">{t.settingsThemeDark}</option>
            </select>
          </div>
        </div>

        {/* Library Roots */}
        <section className="space-y-2.5 border-t border-line pt-5">
          <div className="flex items-center justify-between">
            <h2 className="text-base font-bold text-ink m-0">{t.settingsRoots}</h2>
            <div className="flex flex-wrap gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const summary = await api.deepScanLibrary();
                    await onRootsChanged();
                    onNotify(
                      summary.cancelled
                        ? t.statusScanCancelled
                        : t.statusScanComplete(summary.newFiles, summary.removedFiles)
                    );
                  } catch (e) {
                    onNotify(String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
                className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3 py-1.5 text-sm font-medium text-ink min-h-[38px]"
              >
                <RefreshCw className={`w-4 h-4 ${busy ? "animate-spin" : ""}`} aria-hidden="true" />
                <span>{t.settingsDeepScan}</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  onClose();
                  onOpenPicasaImport();
                }}
                className="rounded-xl border border-line bg-subtle hover:bg-surface px-3 py-1.5 text-sm font-medium text-ink min-h-[38px]"
              >
                {t.settingsPicasaReimport}
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleAddRoot()}
                className="inline-flex items-center gap-1.5 rounded-xl bg-accent hover:bg-accent-hover px-3 py-1.5 text-sm font-semibold text-white min-h-[38px]"
              >
                <Plus className="w-4 h-4" aria-hidden="true" />
                <span>{t.picasaAddPhotoFolder}</span>
              </button>
            </div>
          </div>

          <ul role="list" className="space-y-1.5">
            {roots.map((r) => (
              <li
                key={r.id}
                className="flex items-center justify-between gap-2 rounded-xl border border-line bg-canvas px-3.5 py-2.5 text-sm"
              >
                <div className="flex items-center gap-2 min-w-0">
                  <HardDrive className="w-4 h-4 text-muted shrink-0" aria-hidden="true" />
                  <span className="font-mono truncate">{r.path}</span>
                  <span
                    className={`rounded-full px-2 py-0.5 text-xs font-semibold ${
                      r.online
                        ? "bg-emerald-100 text-emerald-800"
                        : "bg-warn text-warn-ink"
                    }`}
                  >
                    {r.online ? "Online" : "Offline"}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    void api.removeLibraryRoot(r.id).then(onRootsChanged)
                  }
                  aria-label={t.delete}
                  className="rounded-lg p-1.5 text-danger hover:bg-subtle"
                >
                  <Trash2 className="w-4 h-4" aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
        </section>

        {/* Automatic Backup */}
        <section className="space-y-3 border-t border-line pt-5">
          <h2 className="text-base font-bold text-ink m-0">{t.settingsBackup}</h2>
          <p className="text-sm text-muted m-0">{t.settingsBackupDesc}</p>

          <label className="flex items-center gap-3 cursor-pointer">
            <input
              type="checkbox"
              checked={draft.backupEnabled}
              onChange={(e) =>
                setDraft({ ...draft, backupEnabled: e.target.checked })
              }
              className="h-5 w-5 rounded accent-blue-600"
            />
            <span className="text-sm font-semibold text-ink">
              {t.settingsBackupEnable}
            </span>
          </label>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={async () => {
                const picked = await pickDirectory(t.settingsBackupFolder);
                if (picked) setDraft({ ...draft, backupDir: picked });
              }}
              className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2 text-sm font-medium text-ink min-h-[40px]"
            >
              <FolderOpen className="w-4 h-4" aria-hidden="true" />
              <span>{t.exportChooseFolder}</span>
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleBackupNow()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-subtle hover:bg-accent-soft border border-line px-3.5 py-2 text-sm font-semibold text-ink min-h-[40px]"
            >
              <Save className="w-4 h-4" aria-hidden="true" />
              <span>{t.settingsBackupNow}</span>
            </button>
          </div>
          {draft.backupDir && (
            <div className="text-xs font-mono text-muted">{draft.backupDir}</div>
          )}

          {backups.length > 0 && (
            <ul role="list" className="space-y-1.5 max-h-[140px] overflow-y-auto">
              {backups.slice(0, 5).map((b) => (
                <li
                  key={b.path}
                  className="flex items-center justify-between rounded-xl border border-line bg-canvas px-3 py-2 text-xs"
                >
                  <span className="font-mono truncate">
                    {b.filename} ({formatBytes(b.sizeBytes)})
                  </span>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleRestore(b.path)}
                    className="inline-flex items-center gap-1 rounded-lg border border-line bg-surface hover:bg-subtle px-2.5 py-1 font-semibold text-ink"
                  >
                    <History className="w-3.5 h-3.5" aria-hidden="true" />
                    <span>{t.settingsRestore}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>

        {/* NAS Updates */}
        <section className="space-y-2.5 border-t border-line pt-5">
          <h2 className="text-base font-bold text-ink m-0">{t.settingsUpdates}</h2>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={async () => {
                const picked = await pickDirectory(t.settingsUpdates);
                if (picked) setDraft({ ...draft, updateDir: picked });
              }}
              className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface hover:bg-subtle px-3.5 py-2 text-sm font-medium text-ink min-h-[40px]"
            >
              <FolderOpen className="w-4 h-4" aria-hidden="true" />
              <span>{t.exportChooseFolder}</span>
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleCheckUpdate()}
              className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-subtle hover:bg-surface px-3.5 py-2 text-sm font-semibold text-ink min-h-[40px]"
            >
              <RefreshCw className="w-4 h-4" aria-hidden="true" />
              <span>{t.settingsUpdateCheck}</span>
            </button>
          </div>
          {draft.updateDir && (
            <div className="text-xs font-mono text-muted">{draft.updateDir}</div>
          )}
          {updateCheck && (
            <div className="rounded-xl border border-line bg-canvas p-3 text-sm">
              {updateCheck.updateAvailable && updateCheck.latestVersion ? (
                <div className="flex items-center justify-between gap-3">
                  <span className="font-semibold text-accent">
                    {t.updateAvailableTitle(updateCheck.latestVersion)}
                  </span>
                  <button
                    type="button"
                    onClick={() => void api.applyNasUpdate()}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-accent px-4 py-2 text-sm font-semibold text-white"
                  >
                    <Download className="w-4 h-4" aria-hidden="true" />
                    <span>{t.updateNow}</span>
                  </button>
                </div>
              ) : (
                <span className="text-muted">{t.settingsNoUpdate}</span>
              )}
            </div>
          )}
        </section>

        <div className="flex justify-end gap-2.5 border-t border-line pt-4">
          <button
            type="button"
            onClick={onClose}
            className="rounded-xl border border-line bg-surface hover:bg-subtle px-5 py-2.5 text-sm font-medium text-ink min-h-[44px]"
          >
            {t.cancel}
          </button>
          <button
            type="button"
            onClick={() => void handleSave()}
            className="rounded-xl bg-accent hover:bg-accent-hover px-5 py-2.5 text-sm font-semibold text-white min-h-[44px]"
          >
            {t.save}
          </button>
        </div>
      </div>
    </ModalDialog>
  );
}
