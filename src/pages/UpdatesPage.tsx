import { useCallback, useEffect, useState } from "react";
import {
  CheckCircle2,
  Download,
  DownloadCloud,
  ExternalLink,
  GitBranch,
  LogIn,
  Package,
  RefreshCw,
  Sparkles,
  Trash2,
} from "lucide-react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FluentCard, InfoBar, SettingRow } from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { BranchInfo, GuiReleaseInfo } from "../types/ipc";

export function UpdatesPage() {
  const {
    bootInfo,
    updateStatus,
    checkingUpdates,
    dependencies,
    agyStatus,
    taskProgress,
    refreshUpdates,
    refreshAll,
    refreshAgyStatus,
    updateSillytavern,
    installPortableDependency,
    installMissingDependencies,
    removePortableRuntime,
    setActiveTab,
    addToast,
  } = useLauncher();

  const [branches, setBranches] = useState<BranchInfo | null>(null);
  const [customBranch, setCustomBranch] = useState("");
  const [pendingDirtyBranch, setPendingDirtyBranch] = useState<string | null>(null);
  const [switchingBranch, setSwitchingBranch] = useState(false);

  const [guiRelease, setGuiRelease] = useState<GuiReleaseInfo | null>(null);
  const [checkingGui, setCheckingGui] = useState(false);

  const validInstall = Boolean(bootInfo?.installation.valid);
  const busy = Boolean(taskProgress) || switchingBranch;

  const loadBranches = useCallback(async () => {
    if (!validInstall) return;
    try {
      const b = await api.listBranches();
      setBranches(b);
      setCustomBranch(b.current || "release");
    } catch {
      setBranches(null);
    }
  }, [validInstall]);

  useEffect(() => {
    void loadBranches();
  }, [loadBranches]);

  const handleSwitchBranch = async (branch: string, stashIfDirty: boolean) => {
    if (!branch.trim()) return;
    setSwitchingBranch(true);
    try {
      await api.switchBranch(branch.trim(), stashIfDirty);
      setPendingDirtyBranch(null);
      await refreshAll();
      await refreshUpdates(true);
      await loadBranches();
      addToast({ kind: "success", title: `Switched to branch '${branch.trim()}'` });
    } catch (err) {
      const msg = String(err);
      if (msg.includes("DIRTY_WORKING_TREE")) {
        setPendingDirtyBranch(branch.trim());
      } else {
        addToast({ kind: "error", title: "Branch switch failed", message: msg });
      }
    } finally {
      setSwitchingBranch(false);
    }
  };

  const handleUpgradeDep = async (tool: "node" | "git") => {
    try {
      await api.installOrUpgradeDependency(tool);
      await refreshAll();
      addToast({
        kind: "success",
        title: `${tool === "node" ? "Node.js" : "Git"} check/upgrade finished`,
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: `Failed updating ${tool}`,
        message: String(err),
      });
    }
  };

  const handleCheckGuiRelease = async () => {
    const repo = bootInfo?.settings.gui_update_repo?.trim();
    if (!repo) return;
    setCheckingGui(true);
    try {
      const rel = await api.checkGuiRelease(repo);
      setGuiRelease(rel);
      addToast({
        kind: rel.update_available ? "info" : "success",
        title: rel.update_available
          ? `Launcher v${rel.latest_version} is available`
          : "Launcher GUI is up to date",
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Could not check Launcher release",
        message: String(err),
      });
    } finally {
      setCheckingGui(false);
    }
  };

  const handleInstallAgy = async () => {
    try {
      await api.installAgyCli();
      await refreshAgyStatus();
      await refreshAll();
      addToast({ kind: "success", title: "Antigravity CLI installer finished" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed installing Antigravity CLI",
        message: String(err),
      });
    }
  };

  const handleLoginAgy = async () => {
    try {
      const st = await api.loginAgyCli();
      await refreshAgyStatus();
      await refreshAll();
      addToast({
        kind: st.signed_in ? "success" : "info",
        title: st.signed_in ? "Signed in to Antigravity" : "Sign-in flow finished",
        message: st.auth_message,
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Antigravity sign-in failed",
        message: String(err),
      });
    }
  };

  const needsCoreDeps = Boolean(
    dependencies && (!dependencies.node_meets_requirement || !dependencies.git_installed)
  );

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-[20px] font-semibold m-0">Updates & Git</h1>
        <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
          Update SillyTavern safely, switch between release and staging branches, and keep Node.js
          and Git current.
        </p>
      </div>

      {/* SillyTavern Updates */}
      <FluentCard className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5">
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              <DownloadCloud className="w-4 h-4 text-[var(--accent)]" />
              SillyTavern Repository
            </div>
            <div className="text-[12.5px] text-[var(--text-secondary)]">
              {updateStatus ? (
                <>
                  Branch <code className="font-mono">{updateStatus.current_branch}</code> · Local{" "}
                  <code className="font-mono">{updateStatus.local_commit}</code>
                  {updateStatus.remote_commit && (
                    <>
                      {" "}
                      → Remote <code className="font-mono">{updateStatus.remote_commit}</code>
                    </>
                  )}{" "}
                  · Checked at {updateStatus.checked_at}
                </>
              ) : (
                "Check for upstream SillyTavern commits."
              )}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              className="fluent-btn"
              disabled={!validInstall || checkingUpdates || busy}
              onClick={() => void refreshUpdates(false)}
            >
              <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdates ? "animate-spin" : ""}`} />
              {checkingUpdates ? "Checking..." : "Check Now"}
            </button>
            <button
              type="button"
              className="fluent-btn"
              disabled={!validInstall || busy}
              onClick={() => void updateSillytavern(false)}
            >
              Update Only
            </button>
            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              disabled={!validInstall || busy}
              onClick={() => void updateSillytavern(true)}
            >
              Update & Start
            </button>
          </div>
        </div>

        {updateStatus && updateStatus.dirty_files.length > 0 && (
          <InfoBar
            kind="warning"
            title={`Local modifications detected (${updateStatus.dirty_files.length} files)`}
            message="If updating encounters a merge conflict, use Diagnostics → Resolve Git Conflicts."
            action={
              <button
                type="button"
                className="fluent-btn text-xs"
                onClick={() => setActiveTab("diagnostics")}
              >
                Open Diagnostics
              </button>
            }
          />
        )}

        {updateStatus && !updateStatus.has_update && (
          <div className="flex items-center gap-2 text-[13px] text-[var(--success)]">
            <CheckCircle2 className="w-4 h-4" />
            SillyTavern is up to date on branch <code className="font-mono">{updateStatus.current_branch}</code>.
          </div>
        )}

        {updateStatus && updateStatus.commits.length > 0 && (
          <div className="space-y-1.5">
            <div className="text-[12.5px] font-semibold text-[var(--text-secondary)]">
              Incoming Commits ({updateStatus.behind_count})
            </div>
            <div className="fluent-scroll max-h-60 overflow-y-auto border border-[var(--border-hairline)] rounded-md divide-y divide-[var(--border-hairline)]">
              {updateStatus.commits.map((c) => (
                <div key={c.hash} className="px-3 py-2 flex items-baseline justify-between gap-3">
                  <div className="min-w-0">
                    <span className="font-mono text-[12px] text-[var(--accent)] mr-2">
                      {c.hash}
                    </span>
                    <span className="text-[13px] text-[var(--text-primary)]">{c.message}</span>
                  </div>
                  <div className="text-[11.5px] text-[var(--text-tertiary)] shrink-0">
                    {c.author} · {c.date_relative}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </FluentCard>

      {/* Branch Switcher */}
      <FluentCard className="space-y-3">
        <div className="flex items-center gap-2 text-[15px] font-semibold">
          <GitBranch className="w-4 h-4 text-[var(--accent)]" />
          Branch Switcher
        </div>
        <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
          Switch between <code className="font-mono">release</code> (stable) and{" "}
          <code className="font-mono">staging</code> (latest updates), or select any remote branch.
        </p>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            className={`fluent-btn ${
              branches?.current === "release" ? "fluent-btn-primary" : ""
            }`}
            disabled={!validInstall || busy || branches?.current === "release"}
            onClick={() => void handleSwitchBranch("release", false)}
          >
            release (Stable)
          </button>
          <button
            type="button"
            className={`fluent-btn ${
              branches?.current === "staging" ? "fluent-btn-primary" : ""
            }`}
            disabled={!validInstall || busy || branches?.current === "staging"}
            onClick={() => void handleSwitchBranch("staging", false)}
          >
            staging (Beta)
          </button>

          <div className="flex items-center gap-2 ml-auto">
            <select
              aria-label="Remote branch"
              value={customBranch}
              onChange={(e) => setCustomBranch(e.target.value)}
              disabled={!validInstall || busy || !branches}
              className="fluent-select max-w-56"
            >
              {(branches?.remote ?? ["release", "staging"]).map((b) => (
                <option key={b} value={b}>
                  {b}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="fluent-btn"
              disabled={!validInstall || busy || !customBranch || customBranch === branches?.current}
              onClick={() => void handleSwitchBranch(customBranch, false)}
            >
              Switch
            </button>
          </div>
        </div>
      </FluentCard>

      {/* Core & Connection Dependencies */}
      <FluentCard>
        <div className="flex flex-wrap items-center justify-between gap-2 mb-1">
          <div className="flex items-center gap-2 text-[15px] font-semibold">
            <Package className="w-4 h-4 text-[var(--accent)]" />
            Runtime &amp; Connection Dependencies
          </div>
          {needsCoreDeps && (
            <button
              type="button"
              className="fluent-btn fluent-btn-primary text-[12.5px]"
              disabled={busy}
              onClick={() => void installMissingDependencies()}
            >
              <Download className="w-3.5 h-3.5" />
              Install All Missing (Portable)
            </button>
          )}
        </div>

        <SettingRow
          title={
            <span className="inline-flex items-center gap-2">
              Node.js
              <span
                className={`text-[11px] font-medium px-2 py-0.5 rounded-full ${
                  dependencies?.node_meets_requirement
                    ? "bg-[var(--success-bg)] text-[var(--success)]"
                    : "bg-[var(--warning-bg)] text-[var(--warning)]"
                }`}
              >
                {dependencies?.node_source === "portable"
                  ? "Portable"
                  : dependencies?.node_source === "system"
                  ? dependencies.node_meets_requirement
                    ? "System"
                    : "System (Outdated)"
                  : "Missing"}
              </span>
            </span>
          }
          description={
            dependencies?.node_installed
              ? `${dependencies.node_version} · Requires ${dependencies.required_node}${
                  dependencies.node_path ? ` · ${dependencies.node_path}` : ""
                }`
              : `Not found (Requires ${dependencies?.required_node ?? ">= 20"})`
          }
        >
          <button
            type="button"
            className={`fluent-btn ${
              dependencies && !dependencies.node_meets_requirement ? "fluent-btn-primary" : ""
            }`}
            disabled={busy}
            onClick={() => void installPortableDependency("node")}
          >
            <Download className="w-3.5 h-3.5" />
            {dependencies?.node_portable_installed ? "Reinstall Portable" : "Install Portable"}
          </button>
          {dependencies?.winget_available && (
            <button
              type="button"
              className="fluent-btn"
              disabled={busy}
              onClick={() => void handleUpgradeDep("node")}
            >
              {dependencies.node_source === "system" ? "Update via winget" : "System (winget)"}
            </button>
          )}
          {dependencies?.node_portable_installed && (
            <button
              type="button"
              className="fluent-btn"
              title="Remove managed portable Node.js"
              disabled={busy}
              onClick={() => void removePortableRuntime("node")}
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </SettingRow>

        <SettingRow
          title={
            <span className="inline-flex items-center gap-2">
              Git
              <span
                className={`text-[11px] font-medium px-2 py-0.5 rounded-full ${
                  dependencies?.git_installed
                    ? "bg-[var(--success-bg)] text-[var(--success)]"
                    : "bg-[var(--warning-bg)] text-[var(--warning)]"
                }`}
              >
                {dependencies?.git_source === "portable"
                  ? "Portable MinGit"
                  : dependencies?.git_source === "system"
                  ? "System"
                  : "Missing"}
              </span>
            </span>
          }
          description={
            dependencies?.git_installed
              ? `${dependencies.git_version ?? "Installed"}${
                  dependencies.git_path ? ` · ${dependencies.git_path}` : ""
                }`
              : "Git was not found (required for cloning and updates)"
          }
        >
          <button
            type="button"
            className={`fluent-btn ${
              dependencies && !dependencies.git_installed ? "fluent-btn-primary" : ""
            }`}
            disabled={busy}
            onClick={() => void installPortableDependency("git")}
          >
            <Download className="w-3.5 h-3.5" />
            {dependencies?.git_portable_installed ? "Reinstall MinGit" : "Install Portable"}
          </button>
          {dependencies?.winget_available && (
            <button
              type="button"
              className="fluent-btn"
              disabled={busy}
              onClick={() => void handleUpgradeDep("git")}
            >
              {dependencies.git_source === "system" ? "Update via winget" : "System (winget)"}
            </button>
          )}
          {dependencies?.git_portable_installed && (
            <button
              type="button"
              className="fluent-btn"
              title="Remove managed portable MinGit"
              disabled={busy}
              onClick={() => void removePortableRuntime("git")}
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </SettingRow>

        <SettingRow
          title={
            <span className="inline-flex items-center gap-2">
              Cloudflared Tunnel
              <span
                className={`text-[11px] font-medium px-2 py-0.5 rounded-full ${
                  dependencies?.cloudflared_installed
                    ? "bg-[var(--success-bg)] text-[var(--success)]"
                    : "bg-[var(--bg-control-hover)] text-[var(--text-secondary)]"
                }`}
              >
                {dependencies?.cloudflared_installed ? "Ready" : "Optional"}
              </span>
            </span>
          }
          description={
            dependencies?.cloudflared_installed
              ? dependencies.cloudflared_path ?? "Installed"
              : "Optional binary for remote mobile/HTTPS access via Cloudflare Tunnel"
          }
        >
          <button
            type="button"
            className="fluent-btn"
            disabled={busy || Boolean(dependencies?.cloudflared_installed)}
            onClick={() => void installPortableDependency("cloudflared")}
          >
            <Download className="w-3.5 h-3.5" />
            {dependencies?.cloudflared_installed ? "Installed" : "Download"}
          </button>
        </SettingRow>

        <SettingRow
          title={
            <span className="inline-flex items-center gap-2">
              Antigravity CLI (agy)
              <span
                className={`text-[11px] font-medium px-2 py-0.5 rounded-full ${
                  agyStatus?.signed_in
                    ? "bg-[var(--success-bg)] text-[var(--success)]"
                    : agyStatus?.installed
                    ? "bg-[var(--warning-bg)] text-[var(--warning)]"
                    : "bg-[var(--bg-control-hover)] text-[var(--text-secondary)]"
                }`}
              >
                {agyStatus?.signed_in
                  ? "Ready"
                  : agyStatus?.installed
                  ? "Sign-in Required"
                  : "Optional"}
              </span>
            </span>
          }
          description={
            agyStatus?.installed
              ? `${agyStatus.version ?? "Installed"} · ${agyStatus.auth_message}`
              : "Official Google CLI powering the embedded Antigravity Bridge"
          }
        >
          {!agyStatus?.installed ? (
            <button
              type="button"
              className="fluent-btn"
              disabled={busy}
              onClick={() => void handleInstallAgy()}
            >
              <Download className="w-3.5 h-3.5" />
              Install CLI
            </button>
          ) : !agyStatus.signed_in ? (
            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              disabled={busy}
              onClick={() => void handleLoginAgy()}
            >
              <LogIn className="w-3.5 h-3.5" />
              Sign In
            </button>
          ) : null}
          <button
            type="button"
            className="fluent-btn"
            onClick={() => setActiveTab("bridge")}
          >
            <Sparkles className="w-3.5 h-3.5" />
            Bridge Tab
          </button>
        </SettingRow>
      </FluentCard>

      {/* Optional Launcher GUI Release Check */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <div className="text-[15px] font-semibold">Launcher GUI Release Check</div>
            <div className="text-[12.5px] text-[var(--text-secondary)]">
              Current version: v{bootInfo?.app_version ?? "0.1.0"} · Repo:{" "}
              {bootInfo?.settings.gui_update_repo || "Not configured"}
            </div>
          </div>

          <div className="flex items-center gap-2">
            {!bootInfo?.settings.gui_update_repo ? (
              <button
                type="button"
                className="fluent-btn"
                onClick={() => setActiveTab("settings")}
              >
                Configure Repo in Settings
              </button>
            ) : (
              <button
                type="button"
                className="fluent-btn"
                disabled={checkingGui}
                onClick={() => void handleCheckGuiRelease()}
              >
                <RefreshCw className={`w-3.5 h-3.5 ${checkingGui ? "animate-spin" : ""}`} />
                Check GUI Release
              </button>
            )}
          </div>
        </div>

        {guiRelease && (
          <InfoBar
            kind={guiRelease.update_available ? "info" : "success"}
            title={
              guiRelease.update_available
                ? `New GUI release v${guiRelease.latest_version} available`
                : `You are running the latest GUI release (v${guiRelease.current_version})`
            }
            message={guiRelease.notes.slice(0, 220) || undefined}
            action={
              guiRelease.release_url ? (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary text-xs"
                  onClick={() => void api.openExternalUrl(guiRelease.release_url)}
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  Open Release
                </button>
              ) : undefined
            }
          />
        )}
      </FluentCard>

      <ConfirmDialog
        open={Boolean(pendingDirtyBranch)}
        title="Uncommitted Local Changes Detected"
        description={`Your SillyTavern folder has uncommitted local edits. To switch safely to '${pendingDirtyBranch}', the launcher can stash those edits before switching branches.`}
        confirmLabel="Stash & Switch Branch"
        busy={switchingBranch}
        onCancel={() => setPendingDirtyBranch(null)}
        onConfirm={() => {
          if (pendingDirtyBranch) {
            void handleSwitchBranch(pendingDirtyBranch, true);
          }
        }}
      />
    </div>
  );
}
