import { useCallback, useEffect, useState } from "react";
import { Archive, FolderOpen, Plus, RotateCcw, Trash2 } from "lucide-react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FluentCard, InfoBar, SettingRow, ToggleSwitch } from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { BackupEntry } from "../types/ipc";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(2)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

export function BackupsPage() {
  const { bootInfo, taskProgress, patchSettings, refreshAll, addToast } = useLauncher();

  const [accounts, setAccounts] = useState<string[]>([]);
  const [selectedAccount, setSelectedAccount] = useState("default-user");
  const [customName, setCustomName] = useState("");
  const [backups, setBackups] = useState<BackupEntry[]>([]);

  const [restoreTarget, setRestoreTarget] = useState<BackupEntry | null>(null);
  const [restoreAccount, setRestoreAccount] = useState("default-user");
  const [deleteTarget, setDeleteTarget] = useState<BackupEntry | null>(null);

  const validInstall = Boolean(bootInfo?.installation.valid);
  const busy = Boolean(taskProgress);

  const loadData = useCallback(async () => {
    if (!validInstall) return;
    try {
      const [accs, list] = await Promise.all([api.listUserAccounts(), api.listBackups()]);
      setAccounts(accs);
      if (accs.length > 0 && !accs.includes(selectedAccount)) {
        setSelectedAccount(accs[0]);
        setRestoreAccount(accs[0]);
      }
      setBackups(list);
    } catch (err) {
      addToast({ kind: "error", title: "Failed loading backups", message: String(err) });
    }
  }, [addToast, selectedAccount, validInstall]);

  useEffect(() => {
    void loadData();
  }, [loadData]);

  const handleCreate = async () => {
    try {
      const created = await api.createBackup(
        selectedAccount,
        customName.trim() ? customName.trim() : null
      );
      setCustomName("");
      await loadData();
      addToast({
        kind: "success",
        title: "Backup created",
        message: created.filename,
      });
    } catch (err) {
      addToast({ kind: "error", title: "Backup failed", message: String(err) });
    }
  };

  const handleRestore = async () => {
    if (!restoreTarget) return;
    try {
      await api.restoreBackup(restoreTarget.filename, restoreAccount);
      setRestoreTarget(null);
      await refreshAll();
      addToast({ kind: "success", title: `Restored ${restoreTarget.filename}` });
    } catch (err) {
      addToast({ kind: "error", title: "Restore failed", message: String(err) });
    }
  };

  const handleDelete = async () => {
    if (!deleteTarget) return;
    try {
      await api.deleteBackup(deleteTarget.filename);
      setDeleteTarget(null);
      await loadData();
      addToast({ kind: "info", title: "Backup deleted" });
    } catch (err) {
      addToast({ kind: "error", title: "Failed deleting backup", message: String(err) });
    }
  };

  if (!validInstall) {
    return (
      <InfoBar
        kind="warning"
        title="SillyTavern is not configured"
        message="Connect or install SillyTavern on the Dashboard first."
      />
    );
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[20px] font-semibold m-0">Backups</h1>
          <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
            Native ZIP backups stored in{" "}
            <code className="font-mono selectable">{bootInfo?.backup_dir}</code>
          </p>
        </div>
        <button
          type="button"
          className="fluent-btn"
          onClick={() => void api.openBackupsFolder()}
        >
          <FolderOpen className="w-3.5 h-3.5" />
          Open Backups Folder
        </button>
      </div>

      {/* Create Backup */}
      <FluentCard className="space-y-3">
        <div className="flex items-center gap-2 text-[15px] font-semibold">
          <Archive className="w-4 h-4 text-[var(--accent)]" />
          Create Backup
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
          <div>
            <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
              User Account
            </label>
            <select
              aria-label="User Account"
              value={selectedAccount}
              onChange={(e) => setSelectedAccount(e.target.value)}
              disabled={accounts.length === 0 || busy}
              className="fluent-select w-full"
            >
              {accounts.length === 0 ? (
                <option value="">No user accounts found</option>
              ) : (
                accounts.map((acc) => (
                  <option key={acc} value={acc}>
                    {acc}
                  </option>
                ))
              )}
            </select>
          </div>

          <div className="sm:col-span-2">
            <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
              Custom Name (Optional)
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={customName}
                onChange={(e) => setCustomName(e.target.value)}
                placeholder="Default: st_backup_account_DATE_TIME.zip"
                disabled={busy}
                className="fluent-input flex-1 min-w-0"
              />
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={busy || accounts.length === 0}
                onClick={() => void handleCreate()}
              >
                <Plus className="w-4 h-4" />
                Create Backup
              </button>
            </div>
          </div>
        </div>

        {bootInfo && (
          <SettingRow
            title="Auto-backup before updating SillyTavern"
            description="Automatically create a snapshot before applying upstream updates"
          >
            <ToggleSwitch
              label="Auto-backup before updating"
              checked={bootInfo.settings.auto_backup_before_update}
              onChange={(v) => void patchSettings({ auto_backup_before_update: v })}
            />
          </SettingRow>
        )}
      </FluentCard>

      {/* Saved Backups */}
      <FluentCard className="space-y-3">
        <div className="text-[15px] font-semibold">
          Saved Archives ({backups.length})
        </div>

        {backups.length === 0 ? (
          <div className="py-8 text-center text-[13px] text-[var(--text-secondary)]">
            No backups found yet. Create a backup above to safeguard your characters, chats, and
            presets.
          </div>
        ) : (
          <div className="overflow-x-auto border border-[var(--border-hairline)] rounded-md">
            <table className="w-full text-left border-collapse text-[13px]">
              <thead>
                <tr className="bg-[var(--bg-card-secondary)] text-[var(--text-secondary)] border-b border-[var(--border-hairline)]">
                  <th className="py-2 px-3 font-medium">Archive</th>
                  <th className="py-2 px-3 font-medium">Format</th>
                  <th className="py-2 px-3 font-medium">Size</th>
                  <th className="py-2 px-3 font-medium">Modified</th>
                  <th className="py-2 px-3 font-medium text-right">Actions</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--border-hairline)]">
                {backups.map((b) => (
                  <tr key={b.filename} className="hover:bg-[var(--bg-nav-hover)]">
                    <td className="py-2.5 px-3 font-mono text-[12.5px] selectable">
                      {b.filename}
                    </td>
                    <td className="py-2.5 px-3 uppercase text-[11.5px] text-[var(--text-secondary)]">
                      {b.format}
                    </td>
                    <td className="py-2.5 px-3 text-[var(--text-secondary)]">
                      {formatBytes(b.size_bytes)}
                    </td>
                    <td className="py-2.5 px-3 text-[var(--text-secondary)]">{b.created_at}</td>
                    <td className="py-2.5 px-3 text-right">
                      <div className="inline-flex items-center gap-1.5">
                        <button
                          type="button"
                          className="fluent-btn !min-h-7 text-[12px]"
                          disabled={busy}
                          onClick={() => {
                            setRestoreAccount(accounts[0] ?? "default-user");
                            setRestoreTarget(b);
                          }}
                        >
                          <RotateCcw className="w-3.5 h-3.5" />
                          Restore
                        </button>
                        <button
                          type="button"
                          className="fluent-btn fluent-btn-danger !min-h-7 text-[12px]"
                          disabled={busy}
                          onClick={() => setDeleteTarget(b)}
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                          Delete
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </FluentCard>

      <ConfirmDialog
        open={Boolean(restoreTarget)}
        title="Restore Backup?"
        description={`Restoring '${restoreTarget?.filename ?? ""}' will stop SillyTavern if running and overwrite matching files inside the selected account folder.`}
        confirmLabel="Restore Backup"
        busy={busy}
        onCancel={() => setRestoreTarget(null)}
        onConfirm={() => void handleRestore()}
        extraContent={
          <div className="pt-1">
            <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
              Target Account
            </label>
            <select
              value={restoreAccount}
              onChange={(e) => setRestoreAccount(e.target.value)}
              className="fluent-select w-full"
            >
              {(accounts.length > 0 ? accounts : ["default-user"]).map((acc) => (
                <option key={acc} value={acc}>
                  {acc}
                </option>
              ))}
            </select>
          </div>
        }
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="Delete Backup Archive?"
        description={`Permanently delete '${deleteTarget?.filename ?? ""}'? This cannot be undone.`}
        confirmLabel="Delete Archive"
        destructive
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => void handleDelete()}
      />
    </div>
  );
}
