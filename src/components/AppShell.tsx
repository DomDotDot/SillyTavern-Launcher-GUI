import React from "react";
import {
  Activity,
  Archive,
  DownloadCloud,
  ExternalLink,
  Globe,
  Home,
  Play,
  RefreshCw,
  RotateCw,
  Settings,
  Sliders,
  Sparkles,
  Square,
  Terminal,
} from "lucide-react";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type { NavTab } from "../types/ipc";
import { ConsoleDrawer } from "./ConsoleDrawer";
import { ProgressBar, StatusPill } from "./FluentControls";
import { ToastRegion } from "./ToastRegion";

const TOP_NAV: Array<{ id: NavTab; label: string; Icon: React.ComponentType<{ className?: string }> }> = [
  { id: "dashboard", label: "Dashboard", Icon: Home },
  { id: "bridge", label: "Antigravity Bridge", Icon: Sparkles },
  { id: "console", label: "Console", Icon: Terminal },
  { id: "updates", label: "Updates & Git", Icon: DownloadCloud },
  { id: "config", label: "Configuration", Icon: Sliders },
  { id: "backups", label: "Backups", Icon: Archive },
  { id: "diagnostics", label: "Diagnostics", Icon: Activity },
];

export function AppShell({ children }: { children: React.ReactNode }) {
  const {
    bootInfo,
    activeTab,
    setActiveTab,
    consoleDrawerOpen,
    setConsoleDrawerOpen,
    serverStatus,
    tunnelStatus,
    bridgeStatus,
    updateStatus,
    taskProgress,
    startServer,
    stopServer,
    restartServer,
    updateSillytavern,
    addToast,
  } = useLauncher();

  const validInstall = Boolean(bootInfo?.installation.valid);
  const busyTask = Boolean(taskProgress);
  const isRunning = serverStatus.state === "running";
  const isTransitioning =
    serverStatus.state === "starting" ||
    serverStatus.state === "installing_deps" ||
    serverStatus.state === "stopping";

  const handleOpenBrowser = async () => {
    try {
      await api.openStInBrowser();
    } catch (err) {
      addToast({
        kind: "error",
        title: "Cannot open browser",
        message: String(err),
      });
    }
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Windows 11 NavigationView Sidebar */}
      <aside className="w-60 shrink-0 flex flex-col justify-between bg-[var(--bg-mica-sidebar)] border-r border-[var(--border-hairline)] p-2.5">
        <div className="space-y-4">
          <div className="flex items-center gap-2.5 px-2.5 py-2">
            <img
              src="/app-icon.png"
              alt="SillyTavern Launcher"
              className="w-7 h-7 object-contain shrink-0"
            />
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold leading-tight truncate">
                SillyTavern
              </div>
              <div className="text-[11px] text-[var(--text-tertiary)] truncate">
                Launcher GUI
              </div>
            </div>
          </div>

          <nav aria-label="Main navigation" className="space-y-0.5">
            {TOP_NAV.map((item) => {
              const selected = activeTab === item.id;
              const Icon = item.Icon;
              const behind =
                item.id === "updates" && updateStatus?.has_update
                  ? updateStatus.behind_count
                  : 0;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setActiveTab(item.id)}
                  aria-current={selected ? "page" : undefined}
                  className="relative w-full flex items-center justify-between gap-2.5 px-3 py-2 rounded-md text-[13px] font-medium cursor-pointer transition-colors"
                  style={{
                    backgroundColor: selected ? "var(--bg-nav-active)" : "transparent",
                    color: selected ? "var(--text-primary)" : "var(--text-secondary)",
                  }}
                >
                  {selected && (
                    <span
                      aria-hidden="true"
                      className="absolute left-0.5 top-2 bottom-2 w-[3px] rounded-full"
                      style={{ backgroundColor: "var(--accent)" }}
                    />
                  )}
                  <span className="flex items-center gap-2.5 min-w-0">
                    <Icon className="w-4 h-4 shrink-0" />
                    <span className="truncate">{item.label}</span>
                  </span>
                  {behind > 0 && (
                    <span
                      className="px-1.5 py-0.5 text-[11px] font-semibold rounded-full"
                      style={{
                        backgroundColor: "var(--accent)",
                        color: "var(--accent-fg)",
                      }}
                    >
                      {behind}
                    </span>
                  )}
                  {item.id === "bridge" && bridgeStatus.state === "running" && (
                    <span
                      className="h-2 w-2 rounded-full shrink-0"
                      style={{ backgroundColor: "var(--success)" }}
                    />
                  )}
                  {item.id === "console" && isRunning && (
                    <span
                      className="h-2 w-2 rounded-full shrink-0"
                      style={{ backgroundColor: "var(--success)" }}
                    />
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        <div className="space-y-1 pt-2 border-t border-[var(--border-hairline)]">
          <button
            type="button"
            onClick={() => setActiveTab("settings")}
            aria-current={activeTab === "settings" ? "page" : undefined}
            className="relative w-full flex items-center gap-2.5 px-3 py-2 rounded-md text-[13px] font-medium cursor-pointer transition-colors"
            style={{
              backgroundColor:
                activeTab === "settings" ? "var(--bg-nav-active)" : "transparent",
              color:
                activeTab === "settings"
                  ? "var(--text-primary)"
                  : "var(--text-secondary)",
            }}
          >
            {activeTab === "settings" && (
              <span
                aria-hidden="true"
                className="absolute left-0.5 top-2 bottom-2 w-[3px] rounded-full"
                style={{ backgroundColor: "var(--accent)" }}
              />
            )}
            <Settings className="w-4 h-4 shrink-0" />
            <span>Settings</span>
          </button>

          {bootInfo && (
            <div className="px-3 pt-1 pb-0.5 text-[11px] text-[var(--text-tertiary)] flex items-center justify-between">
              <span>v{bootInfo.app_version}</span>
              <span>{bootInfo.is_portable ? "Portable" : "Standard"}</span>
            </div>
          )}
        </div>
      </aside>

      {/* Main Content Area */}
      <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
        {/* Top Persistent Command Bar */}
        <header className="shrink-0 px-5 py-3 bg-[var(--bg-card-secondary)] border-b border-[var(--border-hairline)] flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <StatusPill status={serverStatus} />
            {bootInfo?.installation.valid && (
              <div className="text-[12px] text-[var(--text-secondary)] truncate hidden sm:block">
                <span className="font-medium text-[var(--text-primary)]">
                  v{bootInfo.installation.version ?? "?"}
                </span>
                {bootInfo.installation.branch && (
                  <span> · {bootInfo.installation.branch}</span>
                )}
              </div>
            )}
            {bridgeStatus.state === "running" && (
              <button
                type="button"
                onClick={() => setActiveTab("bridge")}
                className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11.5px] font-medium border-0 cursor-pointer"
                style={{ backgroundColor: "var(--success-bg)", color: "var(--success)" }}
              >
                <Sparkles className="w-3 h-3" />
                AGY :{bridgeStatus.port}
                {bridgeStatus.active_requests > 0 ? " (Busy)" : ""}
              </button>
            )}
            {tunnelStatus.state === "running" && (
              <span
                className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11.5px] font-medium"
                style={{ backgroundColor: "var(--info-bg)", color: "var(--info)" }}
              >
                <Globe className="w-3 h-3" />
                Tunnel Active
              </span>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isRunning ? (
              <>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  onClick={handleOpenBrowser}
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  Open in Browser
                </button>
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={busyTask}
                  onClick={() => void restartServer()}
                >
                  <RotateCw className="w-3.5 h-3.5" />
                  Restart
                </button>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger"
                  disabled={busyTask}
                  onClick={() => void stopServer()}
                >
                  <Square className="w-3.5 h-3.5" />
                  Stop
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  disabled={!validInstall || isTransitioning || busyTask}
                  onClick={() => void startServer(false)}
                >
                  <Play className="w-3.5 h-3.5" />
                  {isTransitioning ? "Working..." : "Start"}
                </button>
                {updateStatus?.has_update && (
                  <button
                    type="button"
                    className="fluent-btn"
                    disabled={!validInstall || isTransitioning || busyTask}
                    onClick={() => void updateSillytavern(true)}
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    Update & Start
                  </button>
                )}
              </>
            )}

            {activeTab !== "console" && (
              <button
                type="button"
                className="fluent-btn"
                onClick={() => setConsoleDrawerOpen((v) => !v)}
              >
                <Terminal className="w-3.5 h-3.5" />
                {consoleDrawerOpen ? "Hide Console" : "Console"}
              </button>
            )}
          </div>
        </header>

        {/* Active Background Task Banner */}
        {taskProgress && (
          <div className="shrink-0 px-5 py-2 bg-[var(--bg-card)] border-b border-[var(--border-hairline)]">
            <ProgressBar
              label={`${taskProgress.task}: ${taskProgress.step}`}
              percent={taskProgress.percent}
            />
          </div>
        )}

        {/* Active Page Body */}
        <main className="fluent-scroll flex-1 min-h-0 overflow-y-auto p-5">
          <div className="max-w-5xl mx-auto h-full">{children}</div>
        </main>

        {/* Collapsible Live Console Drawer */}
        <ConsoleDrawer />
      </div>

      <ToastRegion />
    </div>
  );
}
