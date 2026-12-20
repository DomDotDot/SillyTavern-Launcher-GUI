import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, HardDriveDownload, RotateCcw, Save } from "lucide-react";
import { FluentCard, SegmentedControl, SettingRow, ToggleSwitch } from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { ThemeMode } from "../types/ipc";

export function SettingsPage() {
  const {
    bootInfo,
    dependencies,
    systemDark,
    selectExistingFolder,
    setShowFreshSetupWizard,
    setActiveTab,
    patchSettings,
    refreshAll,
    addToast,
  } = useLauncher();

  const [repoInput, setRepoInput] = useState("");

  useEffect(() => {
    setRepoInput(bootInfo?.settings.gui_update_repo ?? "");
  }, [bootInfo?.settings.gui_update_repo]);

  if (!bootInfo) return null;
  const s = bootInfo.settings;

  const handleResetStPath = async () => {
    try {
      await api.resetSillytavernPath();
      await refreshAll();
      addToast({ kind: "info", title: "SillyTavern path reset to auto-detect" });
    } catch (err) {
      addToast({ kind: "error", title: "Failed resetting path", message: String(err) });
    }
  };

  const handleChooseBackupDir = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Custom Backups Folder",
    });
    if (selected && typeof selected === "string") {
      await patchSettings({ backup_dir: selected });
      await refreshAll();
      addToast({ kind: "success", title: "Backup directory updated" });
    }
  };

  const handleResetBackupDir = async () => {
    await patchSettings({ backup_dir: null });
    await refreshAll();
    addToast({ kind: "info", title: "Backup directory reset to default" });
  };

  const handleSaveRepo = async () => {
    const clean = repoInput.trim();
    await patchSettings({ gui_update_repo: clean || null });
    addToast({ kind: "success", title: "GUI release repository saved" });
  };

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-[20px] font-semibold m-0">Settings</h1>
        <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
          Configure SillyTavern folder discovery, launcher behavior, system tray, and appearance.
        </p>
      </div>

      {/* Paths & Portable Mode */}
      <FluentCard>
        <div className="text-[14.5px] font-semibold mb-1">Paths & Storage</div>
        <SettingRow
          title="SillyTavern Directory"
          description={bootInfo.installation.path ?? "Not configured"}
        >
          <button
            type="button"
            className="fluent-btn"
            onClick={() => void selectExistingFolder()}
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Change...
          </button>
          <button
            type="button"
            className="fluent-btn"
            onClick={() => {
              setShowFreshSetupWizard(true);
              setActiveTab("dashboard");
            }}
          >
            <HardDriveDownload className="w-3.5 h-3.5" />
            New Fresh Install...
          </button>
          <button
            type="button"
            className="fluent-btn"
            onClick={() => void handleResetStPath()}
          >
            <RotateCcw className="w-3.5 h-3.5" />
            Auto-Detect
          </button>
        </SettingRow>

        {dependencies?.runtimes_dir && (
          <SettingRow
            title="Managed Portable Runtimes"
            description={dependencies.runtimes_dir}
          >
            <button
              type="button"
              className="fluent-btn"
              onClick={() =>
                void api.openFolderPath(dependencies.runtimes_dir).catch(() =>
                  addToast({
                    kind: "info",
                    title: "Runtimes folder not created yet",
                    message: "It is created automatically when a portable runtime is downloaded.",
                  })
                )
              }
            >
              <FolderOpen className="w-3.5 h-3.5" />
              Open Folder
            </button>
          </SettingRow>
        )}

        <SettingRow
          title="Backups Directory"
          description={bootInfo.backup_dir}
        >
          <button
            type="button"
            className="fluent-btn"
            onClick={() => void handleChooseBackupDir()}
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Change...
          </button>
          {s.backup_dir && (
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void handleResetBackupDir()}
            >
              Default
            </button>
          )}
        </SettingRow>

        <SettingRow
          title={bootInfo.is_portable ? "Portable Mode Active" : "Standard AppData Mode"}
          description={bootInfo.settings_path}
        >
          <span className="text-[12px] px-2.5 py-0.5 rounded-full bg-[var(--bg-control-hover)] text-[var(--text-secondary)]">
            {bootInfo.is_portable ? "Portable" : "Standard"}
          </span>
        </SettingRow>
      </FluentCard>

      {/* Behavior */}
      <FluentCard>
        <div className="text-[14.5px] font-semibold mb-1">Behavior & System Tray</div>
        <SettingRow
          title="Auto-open SillyTavern in system browser"
          description="Opens the listening URL once when SillyTavern finishes starting"
        >
          <ToggleSwitch
            label="Auto-open browser"
            checked={s.auto_open_browser}
            onChange={(v) => void patchSettings({ auto_open_browser: v })}
          />
        </SettingRow>

        <SettingRow
          title="Minimize to system tray while running"
          description="Closing the window hides the launcher to the tray instead of killing SillyTavern"
        >
          <ToggleSwitch
            label="Minimize to tray"
            checked={s.minimize_to_tray}
            onChange={(v) => void patchSettings({ minimize_to_tray: v })}
          />
        </SettingRow>

        <SettingRow
          title="Check for SillyTavern updates on startup"
          description="Runs a silent background git fetch when the launcher opens"
        >
          <ToggleSwitch
            label="Auto-check updates"
            checked={s.auto_check_updates}
            onChange={(v) => void patchSettings({ auto_check_updates: v })}
          />
        </SettingRow>

        <SettingRow
          title="Auto-backup before updating SillyTavern"
          description="Creates a ZIP snapshot of your primary user folder before pulling commits"
        >
          <ToggleSwitch
            label="Auto-backup before update"
            checked={s.auto_backup_before_update}
            onChange={(v) => void patchSettings({ auto_backup_before_update: v })}
          />
        </SettingRow>

        <SettingRow
          title="Show auto-repair hints on errors"
          description="Surfaces 1-click repair prompts when MODULE_NOT_FOUND or port conflicts occur"
        >
          <ToggleSwitch
            label="Show auto-repair hints"
            checked={s.auto_repair_prompt}
            onChange={(v) => void patchSettings({ auto_repair_prompt: v })}
          />
        </SettingRow>
      </FluentCard>

      {/* Appearance */}
      <FluentCard>
        <div className="text-[14.5px] font-semibold mb-1">Appearance</div>
        <SettingRow
          title="Color Theme"
          description="Follows Windows light/dark mode automatically unless overridden"
        >
          <SegmentedControl<ThemeMode>
            ariaLabel="Color Theme"
            value={s.theme}
            onChange={(theme) => void patchSettings({ theme })}
            options={[
              {
                value: "system",
                label: `System (${systemDark ? "Currently Dark" : "Currently Light"})`,
              },
              { value: "light", label: "Light" },
              { value: "dark", label: "Dark" },
            ]}
          />
        </SettingRow>
      </FluentCard>

      {/* Optional GUI Releases */}
      <FluentCard>
        <div className="text-[14.5px] font-semibold mb-1">Optional Launcher GUI Updates</div>
        <SettingRow
          title="GitHub Releases Repository"
          description="Optional `owner/repo` slug used to check for newer builds of this GUI .exe"
        >
          <input
            type="text"
            value={repoInput}
            onChange={(e) => setRepoInput(e.target.value)}
            placeholder="owner/SillyTavern-Launcher-GUI"
            aria-label="GitHub repository"
            className="fluent-input w-64 font-mono"
          />
          <button
            type="button"
            className="fluent-btn fluent-btn-primary"
            onClick={() => void handleSaveRepo()}
          >
            <Save className="w-3.5 h-3.5" />
            Save
          </button>
        </SettingRow>
      </FluentCard>
    </div>
  );
}
