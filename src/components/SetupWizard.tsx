import { useEffect, useId, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertCircle,
  ArrowLeft,
  CheckCircle2,
  Circle,
  FolderOpen,
  HardDriveDownload,
  Loader2,
  RefreshCw,
  RotateCcw,
  Terminal,
  XCircle,
} from "lucide-react";
import { FluentCard, InfoBar } from "./FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { RuntimeSource, SetupPreflight, SetupStepStatus } from "../types/ipc";

const OFFICIAL_REPO_URL = "https://github.com/SillyTavern/SillyTavern.git";

interface SetupWizardProps {
  canReturnToDashboard?: boolean;
  onReturnToDashboard?: () => void;
}

function sourceBadge(
  installed: boolean,
  source: RuntimeSource,
  version: string | null,
  meetsReq = true
): { label: string; tone: "ok" | "auto" } {
  if (installed && meetsReq) {
    const tag = source === "portable" ? "Portable" : "System";
    return {
      label: version ? `${tag} ${version}` : tag,
      tone: "ok",
    };
  }
  if (installed && !meetsReq) {
    return {
      label: `${version ?? "Outdated"} → Auto-install Portable`,
      tone: "auto",
    };
  }
  return { label: "Auto-install Portable", tone: "auto" };
}

function StepIcon({ status }: { status: SetupStepStatus }) {
  switch (status) {
    case "running":
      return <Loader2 className="w-4 h-4 text-[var(--accent)] animate-spin shrink-0" />;
    case "done":
    case "skipped":
      return <CheckCircle2 className="w-4 h-4 text-[var(--success)] shrink-0" />;
    case "error":
      return <AlertCircle className="w-4 h-4 text-[var(--danger)] shrink-0" />;
    case "cancelled":
      return <XCircle className="w-4 h-4 text-[var(--warning)] shrink-0" />;
    default:
      return <Circle className="w-4 h-4 text-[var(--text-tertiary)] shrink-0" />;
  }
}

export function SetupWizard({
  canReturnToDashboard = false,
  onReturnToDashboard,
}: SetupWizardProps) {
  const {
    bootInfo,
    taskProgress,
    setupProgress,
    selectExistingFolder,
    runGuidedSetup,
    cancelGuidedSetup,
    setConsoleDrawerOpen,
    addToast,
  } = useLauncher();

  const [preflight, setPreflight] = useState<SetupPreflight | null>(null);
  const [loadingPreflight, setLoadingPreflight] = useState(true);
  const [parentDir, setParentDir] = useState("");
  const [branch, setBranch] = useState<"release" | "staging">("release");
  const [customRepoUrl, setCustomRepoUrl] = useState(OFFICIAL_REPO_URL);
  const [installAgyCli, setInstallAgyCli] = useState(true);
  const [createBridgeProfile, setCreateBridgeProfile] = useState(true);
  const [installCloudflared, setInstallCloudflared] = useState(false);
  const [runningSetup, setRunningSetup] = useState(false);

  const destInputId = useId();
  const branchSelectId = useId();
  const repoInputId = useId();
  const agyCheckId = useId();
  const profileCheckId = useId();
  const cfCheckId = useId();

  const loadPreflight = async () => {
    setLoadingPreflight(true);
    try {
      const pf = await api.getSetupPreflight();
      setPreflight(pf);
      setParentDir((prev) => (prev.trim() ? prev : pf.default_parent_dir));
    } catch (err) {
      addToast({
        kind: "error",
        title: "Could not inspect system prerequisites",
        message: String(err),
      });
    } finally {
      setLoadingPreflight(false);
    }
  };

  useEffect(() => {
    void loadPreflight();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const busy = Boolean(taskProgress) || runningSetup;
  const activeSetup = Boolean(setupProgress?.active) || runningSetup;

  const targetPreview = parentDir.trim()
    ? `${parentDir.trim().replace(/[\\/]+$/, "")}\\SillyTavern`
    : "Choose a destination folder";

  const handleBrowseParent = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Parent Folder for Official SillyTavern Installation",
    });
    if (selected && typeof selected === "string") {
      setParentDir(selected);
    }
  };

  const handleStartSetup = async () => {
    const trimmedParent = parentDir.trim();
    if (!trimmedParent) {
      addToast({ kind: "warning", title: "Choose a destination folder first" });
      return;
    }

    const trimmedRepo = customRepoUrl.trim();
    const repoOverride =
      trimmedRepo && trimmedRepo !== OFFICIAL_REPO_URL ? trimmedRepo : null;

    setRunningSetup(true);
    try {
      await runGuidedSetup({
        parent_dir: trimmedParent,
        branch,
        repo_url: repoOverride,
        install_agy_cli: installAgyCli,
        create_bridge_profile: installAgyCli && createBridgeProfile,
        install_cloudflared: installCloudflared,
      });
    } finally {
      setRunningSetup(false);
    }
  };

  const deps = preflight?.dependencies;
  const gitBadge = deps
    ? sourceBadge(deps.git_installed, deps.git_source, deps.git_version)
    : null;
  const nodeBadge = deps
    ? sourceBadge(
        deps.node_installed,
        deps.node_source,
        deps.node_version,
        deps.node_meets_requirement
      )
    : null;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <img src="/app-icon.png" alt="SillyTavern" className="w-10 h-10 object-contain" />
          <div>
            <h1 className="text-[20px] font-semibold m-0">
              {canReturnToDashboard
                ? "Install a Fresh Copy of SillyTavern"
                : "Welcome to SillyTavern Launcher"}
            </h1>
            <p className="text-[13px] text-[var(--text-secondary)] m-0">
              Automatically downloads official SillyTavern and any missing runtimes (Node.js LTS,
              Git) with zero console popups and no admin rights required.
            </p>
          </div>
        </div>

        {canReturnToDashboard && onReturnToDashboard && (
          <button
            type="button"
            className="fluent-btn"
            disabled={activeSetup}
            onClick={onReturnToDashboard}
          >
            <ArrowLeft className="w-4 h-4" />
            Back to Dashboard
          </button>
        )}
      </div>

      {bootInfo?.installation.path_warning && !canReturnToDashboard && (
        <InfoBar
          kind="warning"
          title="Configured Path Issue"
          message={bootInfo.installation.path_warning}
        />
      )}

      {/* Live Preflight Prerequisites Card */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="text-[14px] font-semibold">System Preflight Check</div>
            <div className="text-[12px] text-[var(--text-secondary)]">
              Valid system tools are reused automatically; missing or outdated runtimes download as
              SHA-256-verified portable builds.
            </div>
          </div>
          <button
            type="button"
            className="fluent-btn !min-h-7 text-[12px]"
            disabled={loadingPreflight || activeSetup}
            onClick={() => void loadPreflight()}
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loadingPreflight ? "animate-spin" : ""}`} />
            Recheck
          </button>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
          {[
            {
              name: "Node.js LTS (>= 20)",
              badge: nodeBadge ?? { label: "Checking...", tone: "auto" as const },
            },
            {
              name: "Git",
              badge: gitBadge ?? { label: "Checking...", tone: "auto" as const },
            },
            {
              name: "Antigravity CLI (agy)",
              badge: preflight
                ? preflight.agy_installed
                  ? {
                      label: preflight.agy_signed_in ? "Installed & Signed In" : "Installed (Sign-in needed)",
                      tone: "ok" as const,
                    }
                  : { label: "Optional Auto-install", tone: "auto" as const }
                : { label: "Checking...", tone: "auto" as const },
            },
            {
              name: "Cloudflared Tunnel",
              badge: preflight
                ? preflight.cloudflared_installed
                  ? { label: "Installed", tone: "ok" as const }
                  : { label: "Optional Auto-download", tone: "auto" as const }
                : { label: "Checking...", tone: "auto" as const },
            },
          ].map((item) => (
            <div
              key={item.name}
              className="rounded-md px-3 py-2 bg-[var(--bg-card-secondary)] border border-[var(--border-hairline)] space-y-1"
            >
              <div className="text-[12px] font-semibold">{item.name}</div>
              <div
                className={`text-[11.5px] font-medium truncate ${
                  item.badge.tone === "ok"
                    ? "text-[var(--success)]"
                    : "text-[var(--accent)]"
                }`}
                title={item.badge.label}
              >
                {item.badge.label}
              </div>
            </div>
          ))}
        </div>
      </FluentCard>

      {/* Main 1-Click Installer + Connect Existing */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
        <FluentCard className="lg:col-span-2 flex flex-col justify-between space-y-4">
          <div className="space-y-4">
            <div className="flex items-center gap-2 text-[15.5px] font-semibold">
              <HardDriveDownload className="w-4 h-4 text-[var(--accent)]" />
              Automatic Official SillyTavern Setup (1-Click)
            </div>

            {/* Destination + Branch */}
            <div className="space-y-2.5">
              <div className="space-y-1">
                <label
                  htmlFor={destInputId}
                  className="block text-[12.5px] font-medium text-[var(--text-secondary)]"
                >
                  Installation Parent Folder{" "}
                  {preflight?.default_is_portable &&
                    parentDir === preflight.default_parent_dir && (
                      <span className="text-[var(--accent)]">(Portable folder next to launcher)</span>
                    )}
                </label>
                <div className="flex gap-2">
                  <input
                    id={destInputId}
                    type="text"
                    value={parentDir}
                    disabled={activeSetup}
                    onChange={(e) => setParentDir(e.target.value)}
                    placeholder="Destination parent folder..."
                    className="fluent-input flex-1 min-w-0 font-mono text-[12.5px]"
                  />
                  <button
                    type="button"
                    className="fluent-btn"
                    disabled={activeSetup}
                    onClick={() => void handleBrowseParent()}
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                    Change...
                  </button>
                </div>
                <div className="text-[11.5px] text-[var(--text-tertiary)] selectable">
                  Will clone into <code className="font-mono">{targetPreview}</code>
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-3">
                <label
                  htmlFor={branchSelectId}
                  className="text-[12.5px] font-medium text-[var(--text-secondary)]"
                >
                  SillyTavern Branch:
                </label>
                <select
                  id={branchSelectId}
                  value={branch}
                  disabled={activeSetup}
                  onChange={(e) => setBranch(e.target.value as "release" | "staging")}
                  className="fluent-select"
                >
                  <option value="release">release (Stable — Recommended)</option>
                  <option value="staging">staging (Latest features)</option>
                </select>
              </div>
            </div>

            {/* Optional Ecosystem Dependencies */}
            <fieldset className="border border-[var(--border-hairline)] rounded-md p-3 space-y-2.5 m-0">
              <legend className="text-[12px] font-semibold text-[var(--text-secondary)] px-1">
                Optional Connection &amp; Ecosystem Tools
              </legend>

              <label
                htmlFor={agyCheckId}
                className="flex items-start gap-2.5 cursor-pointer text-[13px]"
              >
                <input
                  id={agyCheckId}
                  type="checkbox"
                  className="fluent-checkbox mt-0.5"
                  checked={installAgyCli}
                  disabled={activeSetup}
                  onChange={(e) => setInstallAgyCli(e.target.checked)}
                />
                <span>
                  <span className="font-medium block">Antigravity CLI (agy)</span>
                  <span className="text-[12px] text-[var(--text-secondary)] block">
                    Installs Google&apos;s official CLI for direct Antigravity Bridge RP without
                    third-party proxies.
                  </span>
                </span>
              </label>

              {installAgyCli && (
                <label
                  htmlFor={profileCheckId}
                  className="flex items-start gap-2.5 pl-6 cursor-pointer text-[12.5px]"
                >
                  <input
                    id={profileCheckId}
                    type="checkbox"
                    className="fluent-checkbox mt-0.5"
                    checked={createBridgeProfile}
                    disabled={activeSetup}
                    onChange={(e) => setCreateBridgeProfile(e.target.checked)}
                  />
                  <span>
                    <span className="font-medium block">
                      Pre-create &ldquo;Antigravity Bridge&rdquo; Connection Profile in SillyTavern
                    </span>
                    <span className="text-[11.5px] text-[var(--text-secondary)] block">
                      Seeds <code className="font-mono">data/default-user/settings.json</code> and
                      registers <code className="font-mono">http://127.0.0.1:8045/v1</code>.
                    </span>
                  </span>
                </label>
              )}

              <label
                htmlFor={cfCheckId}
                className="flex items-start gap-2.5 cursor-pointer text-[13px]"
              >
                <input
                  id={cfCheckId}
                  type="checkbox"
                  className="fluent-checkbox mt-0.5"
                  checked={installCloudflared}
                  disabled={activeSetup}
                  onChange={(e) => setInstallCloudflared(e.target.checked)}
                />
                <span>
                  <span className="font-medium block">Cloudflared Remote Tunnel</span>
                  <span className="text-[12px] text-[var(--text-secondary)] block">
                    Pre-downloads <code className="font-mono">cloudflared.exe</code> for instant
                    mobile/remote HTTPS access.
                  </span>
                </span>
              </label>
            </fieldset>

            {/* Collapsible Advanced Repository URL */}
            <details className="fluent-details">
              <summary>Advanced Repository Options (Official GitHub / Custom Fork)</summary>
              <div className="px-3 pb-3 pt-1 space-y-2 border-t border-[var(--border-hairline)]">
                <label
                  htmlFor={repoInputId}
                  className="block text-[12px] text-[var(--text-secondary)]"
                >
                  Git Repository URL (<code className="font-mono">https://</code> only):
                </label>
                <div className="flex gap-2">
                  <input
                    id={repoInputId}
                    type="url"
                    value={customRepoUrl}
                    disabled={activeSetup}
                    onChange={(e) => setCustomRepoUrl(e.target.value)}
                    placeholder={OFFICIAL_REPO_URL}
                    className="fluent-input flex-1 min-w-0 font-mono text-[12px]"
                  />
                  <button
                    type="button"
                    className="fluent-btn !min-h-7 text-[12px]"
                    disabled={activeSetup || customRepoUrl === OFFICIAL_REPO_URL}
                    onClick={() => setCustomRepoUrl(OFFICIAL_REPO_URL)}
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                    Official Default
                  </button>
                </div>
              </div>
            </details>

            {/* Live Multi-Step Progress View */}
            {setupProgress && (setupProgress.active || setupProgress.steps.length > 0) && (
              <div className="rounded-md p-3 bg-[var(--bg-card-secondary)] border border-[var(--border-hairline)] space-y-2.5">
                <div className="flex items-center justify-between gap-2 text-[12.5px]">
                  <span className="font-semibold">{setupProgress.current_step}</span>
                  <span className="font-mono text-[12px] text-[var(--text-secondary)]">
                    {setupProgress.overall_percent}%
                  </span>
                </div>
                <progress
                  className="fluent-progress"
                  max={100}
                  value={setupProgress.overall_percent}
                  aria-label="Overall SillyTavern setup progress"
                />
                <div
                  role="status"
                  aria-live="polite"
                  className="text-[12px] text-[var(--text-secondary)] truncate"
                >
                  {setupProgress.detail}
                </div>
                <div className="space-y-1.5 pt-1">
                  {setupProgress.steps.map((step) => (
                    <div
                      key={step.id}
                      className="flex items-center justify-between gap-2 text-[12px]"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <StepIcon status={step.status} />
                        <span className="font-medium shrink-0">{step.label}</span>
                      </div>
                      <span
                        className="text-[var(--text-secondary)] truncate text-right"
                        title={step.detail}
                      >
                        {step.detail}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-[var(--border-hairline)]">
            <button
              type="button"
              className="fluent-btn text-[12.5px]"
              onClick={() => setConsoleDrawerOpen(true)}
            >
              <Terminal className="w-3.5 h-3.5" />
              View Live Console
            </button>

            <div className="flex items-center gap-2">
              {activeSetup ? (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger"
                  onClick={() => void cancelGuidedSetup()}
                >
                  Cancel Setup
                </button>
              ) : (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  disabled={busy || !parentDir.trim()}
                  onClick={() => void handleStartSetup()}
                >
                  <HardDriveDownload className="w-4 h-4" />
                  Install Everything
                </button>
              )}
            </div>
          </div>
        </FluentCard>

        {/* Secondary Card — Connect Existing Installation */}
        <FluentCard className="flex flex-col justify-between space-y-4">
          <div className="space-y-2.5">
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              <FolderOpen className="w-4 h-4 text-[var(--accent)]" />
              Connect Existing Installation
            </div>
            <p className="text-[13px] text-[var(--text-secondary)] m-0">
              Already have SillyTavern on disk? Select your{" "}
              <code className="font-mono">SillyTavern</code> folder or an existing{" "}
              <code className="font-mono">SillyTavern-Launcher</code> parent folder.
            </p>
            <p className="text-[12.5px] text-[var(--text-tertiary)] m-0">
              Your chats, characters, personas, extensions, and settings remain completely
              untouched. Missing Node.js or Git runtimes can still be installed later in 1 click.
            </p>
          </div>
          <div>
            <button
              type="button"
              className="fluent-btn w-full"
              disabled={busy}
              onClick={() => void selectExistingFolder()}
            >
              <FolderOpen className="w-4 h-4" />
              Select SillyTavern Folder...
            </button>
          </div>
        </FluentCard>
      </div>
    </div>
  );
}
