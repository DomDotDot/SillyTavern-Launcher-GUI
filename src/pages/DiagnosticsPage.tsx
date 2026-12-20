import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  Copy,
  ExternalLink,
  GitMerge,
  Network,
  RefreshCw,
  Skull,
  Trash2,
  Wrench,
} from "lucide-react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FluentCard, InfoBar, SettingRow } from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { DiagnosticsSummary, PortProcessInfo } from "../types/ipc";

export function DiagnosticsPage() {
  const { bootInfo, taskProgress, refreshAll, refreshUpdates, addToast } = useLauncher();

  const [summary, setSummary] = useState<DiagnosticsSummary | null>(null);
  const [portInput, setPortInput] = useState<number>(bootInfo?.installation.port ?? 8000);
  const [portInfo, setPortInfo] = useState<PortProcessInfo | null>(null);
  const [checkingPort, setCheckingPort] = useState(false);

  const [killTarget, setKillTarget] = useState<PortProcessInfo | null>(null);
  const [reinstallConfirm, setReinstallConfirm] = useState(false);
  const [gitDialogOpen, setGitDialogOpen] = useState(false);
  const [gitMode, setGitMode] = useState<"stash_and_pull" | "hard_reset">("stash_and_pull");

  const validInstall = Boolean(bootInfo?.installation.valid);
  const busy = Boolean(taskProgress);

  const loadSummary = useCallback(async () => {
    try {
      const s = await api.getDiagnosticsSummary();
      setSummary(s);
      setPortInfo(s.port_status);
      setPortInput(s.port_status.port);
    } catch (err) {
      addToast({ kind: "error", title: "Diagnostics refresh failed", message: String(err) });
    }
  }, [addToast]);

  useEffect(() => {
    void loadSummary();
  }, [loadSummary]);

  const handleInspectPort = async () => {
    setCheckingPort(true);
    try {
      const info = await api.inspectPort(portInput);
      setPortInfo(info);
    } catch (err) {
      addToast({ kind: "error", title: "Port check failed", message: String(err) });
    } finally {
      setCheckingPort(false);
    }
  };

  const handleKillPortProcess = async () => {
    if (!killTarget?.pid) return;
    try {
      await api.killPortProcess(killTarget.pid);
      setKillTarget(null);
      await handleInspectPort();
      await refreshAll();
      addToast({ kind: "success", title: `Terminated PID ${killTarget.pid}` });
    } catch (err) {
      addToast({ kind: "error", title: "Failed terminating process", message: String(err) });
    }
  };

  const handleReinstallModules = async () => {
    setReinstallConfirm(false);
    try {
      await api.reinstallNodeModules();
      await refreshAll();
      addToast({ kind: "success", title: "node_modules reinstalled successfully" });
    } catch (err) {
      addToast({ kind: "error", title: "Reinstall failed", message: String(err) });
    }
  };

  const handleClearNpmCache = async () => {
    try {
      await api.clearNpmCache();
      addToast({ kind: "success", title: "npm cache cleared" });
    } catch (err) {
      addToast({ kind: "error", title: "Failed clearing npm cache", message: String(err) });
    }
  };

  const handleResolveGit = async () => {
    setGitDialogOpen(false);
    try {
      await api.resolveGitConflicts(gitMode);
      await refreshAll();
      await refreshUpdates(true);
      addToast({ kind: "success", title: "Git repository recovered cleanly" });
    } catch (err) {
      addToast({ kind: "error", title: "Git recovery failed", message: String(err) });
    }
  };

  const handleCopyReport = async () => {
    if (!summary) return;
    try {
      await navigator.clipboard.writeText(summary.report_text);
      addToast({ kind: "success", title: "Diagnostics report copied to clipboard" });
    } catch {
      addToast({ kind: "error", title: "Could not copy diagnostics report" });
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[20px] font-semibold m-0">Diagnostics & Repair</h1>
          <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
            Inspect busy ports, repair broken npm dependencies, resolve Git conflicts, and gather
            environment details.
          </p>
        </div>
        <button type="button" className="fluent-btn" onClick={() => void loadSummary()}>
          <RefreshCw className="w-3.5 h-3.5" />
          Refresh
        </button>
      </div>

      {/* Port Inspector */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-[15px] font-semibold">
            <Network className="w-4 h-4 text-[var(--accent)]" />
            Port Inspector
          </div>
          <div className="flex items-center gap-2">
            <input
              type="number"
              min={1}
              max={65535}
              value={portInput}
              onChange={(e) => setPortInput(Number.parseInt(e.target.value, 10) || 8000)}
              aria-label="Port to inspect"
              className="fluent-input w-24 font-mono"
            />
            <button
              type="button"
              className="fluent-btn"
              disabled={checkingPort}
              onClick={() => void handleInspectPort()}
            >
              Inspect Port
            </button>
          </div>
        </div>

        {portInfo && (
          <InfoBar
            kind={portInfo.in_use ? (portInfo.is_sillytavern ? "info" : "warning") : "success"}
            title={
              portInfo.in_use
                ? `Port ${portInfo.port} is in use by ${portInfo.name ?? "Unknown"} (PID ${
                    portInfo.pid ?? "?"
                  })`
                : `Port ${portInfo.port} is free`
            }
            message={portInfo.exe_path ?? undefined}
            action={
              portInfo.in_use && portInfo.pid ? (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger text-xs"
                  onClick={() => setKillTarget(portInfo)}
                >
                  <Skull className="w-3.5 h-3.5" />
                  Terminate Process
                </button>
              ) : undefined
            }
          />
        )}
      </FluentCard>

      {/* Repair Actions */}
      <FluentCard>
        <div className="flex items-center gap-2 text-[15px] font-semibold mb-1">
          <Wrench className="w-4 h-4 text-[var(--accent)]" />
          Maintenance & Repair
        </div>

        <SettingRow
          title="Reinstall node_modules"
          description="Removes SillyTavern/node_modules and runs a clean npm install to fix MODULE_NOT_FOUND errors"
        >
          <button
            type="button"
            className="fluent-btn"
            disabled={!validInstall || busy}
            onClick={() => setReinstallConfirm(true)}
          >
            <Trash2 className="w-3.5 h-3.5" />
            Reinstall Modules
          </button>
        </SettingRow>

        <SettingRow
          title="Clear npm Cache"
          description="Runs `npm cache clean --force` to resolve corrupted cached packages"
        >
          <button
            type="button"
            className="fluent-btn"
            disabled={busy}
            onClick={() => void handleClearNpmCache()}
          >
            Clear Cache
          </button>
        </SettingRow>

        <SettingRow
          title="Resolve Git Conflicts"
          description="Abort stuck merges and either stash local changes safely or hard-reset to remote"
        >
          <button
            type="button"
            className="fluent-btn"
            disabled={!validInstall || busy}
            onClick={() => setGitDialogOpen(true)}
          >
            <GitMerge className="w-3.5 h-3.5" />
            Resolve Conflicts...
          </button>
        </SettingRow>
      </FluentCard>

      {/* Environment & Support */}
      {summary && (
        <FluentCard className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              <Activity className="w-4 h-4 text-[var(--accent)]" />
              Environment Summary
            </div>
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void handleCopyReport()}
            >
              <Copy className="w-3.5 h-3.5" />
              Copy Report
            </button>
          </div>

          <pre className="fluent-console-surface fluent-scroll p-3 rounded-md m-0 text-[12px] overflow-x-auto selectable">
            {summary.report_text}
          </pre>

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void api.openExternalUrl("https://docs.sillytavern.app/")}
            >
              <ExternalLink className="w-3.5 h-3.5" />
              SillyTavern Docs
            </button>
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void api.openExternalUrl("https://discord.gg/sillytavern")}
            >
              <ExternalLink className="w-3.5 h-3.5" />
              Discord Community
            </button>
            <button
              type="button"
              className="fluent-btn"
              onClick={() =>
                void api.openExternalUrl("https://github.com/SillyTavern/SillyTavern")
              }
            >
              <ExternalLink className="w-3.5 h-3.5" />
              SillyTavern GitHub
            </button>
          </div>
        </FluentCard>
      )}

      <ConfirmDialog
        open={Boolean(killTarget)}
        title="Terminate Process?"
        description={`Force terminate ${killTarget?.name ?? "process"} (PID ${
          killTarget?.pid ?? "?"
        }) listening on port ${killTarget?.port ?? ""}?`}
        confirmLabel="Terminate"
        destructive
        onCancel={() => setKillTarget(null)}
        onConfirm={() => void handleKillPortProcess()}
      />

      <ConfirmDialog
        open={reinstallConfirm}
        title="Reinstall node_modules?"
        description="This stops SillyTavern if running, deletes SillyTavern/node_modules, and runs a fresh npm install. Your data/ and config.yaml are untouched."
        confirmLabel="Reinstall"
        destructive
        busy={busy}
        onCancel={() => setReinstallConfirm(false)}
        onConfirm={() => void handleReinstallModules()}
      />

      <ConfirmDialog
        open={gitDialogOpen}
        title="Resolve Git Repository Conflicts"
        description="Choose how to recover SillyTavern's Git working tree. User files in data/ and config.yaml are git-ignored and remain untouched."
        confirmLabel={gitMode === "hard_reset" ? "Hard Reset & Sync" : "Stash & Pull"}
        destructive={gitMode === "hard_reset"}
        busy={busy}
        onCancel={() => setGitDialogOpen(false)}
        onConfirm={() => void handleResolveGit()}
        extraContent={
          <div className="space-y-2 pt-1 text-[13px]">
            <label className="flex items-start gap-2 cursor-pointer">
              <input
                type="radio"
                name="git-mode"
                checked={gitMode === "stash_and_pull"}
                onChange={() => setGitMode("stash_and_pull")}
                className="mt-1"
              />
              <span>
                <strong>Safe Stash & Pull (Recommended):</strong> Saves tracked file edits into git
                stash, then pulls latest upstream changes.
              </span>
            </label>
            <label className="flex items-start gap-2 cursor-pointer">
              <input
                type="radio"
                name="git-mode"
                checked={gitMode === "hard_reset"}
                onChange={() => setGitMode("hard_reset")}
                className="mt-1"
              />
              <span>
                <strong>Hard Reset to Remote:</strong> Discards all tracked source-code edits and
                resets cleanly to origin.
              </span>
            </label>
          </div>
        }
      />
    </div>
  );
}
