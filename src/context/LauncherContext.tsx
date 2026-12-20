import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api } from "../lib/tauri";
import type {
  AgyStatus,
  AppBootInfo,
  BridgeRequestRecord,
  BridgeSettingsPatch,
  BridgeStatus,
  DependencyStatus,
  DiagnosticHint,
  LogEntry,
  NavTab,
  ServerStatus,
  SettingsPatch,
  SetupOptions,
  SetupProgressEvent,
  SetupResult,
  TailscaleInfo,
  TaskProgress,
  ThemeMode,
  TunnelStatus,
  UpdateStatus,
} from "../types/ipc";

export interface ToastItem {
  id: string;
  kind: "info" | "success" | "warning" | "error";
  title: string;
  message?: string;
}

interface LauncherContextValue {
  bootInfo: AppBootInfo | null;
  loadingBoot: boolean;
  activeTab: NavTab;
  setActiveTab: (tab: NavTab) => void;
  consoleDrawerOpen: boolean;
  setConsoleDrawerOpen: React.Dispatch<React.SetStateAction<boolean>>;
  serverStatus: ServerStatus;
  tunnelStatus: TunnelStatus;
  bridgeStatus: BridgeStatus;
  agyStatus: AgyStatus | null;
  bridgeRequests: BridgeRequestRecord[];
  logs: LogEntry[];
  taskProgress: TaskProgress | null;
  setupProgress: SetupProgressEvent | null;
  lastSetupResult: SetupResult | null;
  dismissSetupResult: () => void;
  showFreshSetupWizard: boolean;
  setShowFreshSetupWizard: (open: boolean) => void;
  updateStatus: UpdateStatus | null;
  checkingUpdates: boolean;
  dependencies: DependencyStatus | null;
  tailscale: TailscaleInfo | null;
  diagnosticHint: DiagnosticHint | null;
  dismissDiagnosticHint: () => void;
  toasts: ToastItem[];
  addToast: (toast: Omit<ToastItem, "id">) => void;
  dismissToast: (id: string) => void;
  systemDark: boolean;
  refreshAll: () => Promise<void>;
  refreshUpdates: (silent?: boolean) => Promise<void>;
  startServer: (forceNpmInstall?: boolean) => Promise<void>;
  stopServer: () => Promise<void>;
  restartServer: () => Promise<void>;
  updateSillytavern: (startAfter: boolean) => Promise<void>;
  startTunnel: () => Promise<void>;
  stopTunnel: () => Promise<void>;
  refreshAgyStatus: () => Promise<AgyStatus | null>;
  startBridge: () => Promise<void>;
  stopBridge: () => Promise<void>;
  patchBridgeSettings: (patch: BridgeSettingsPatch) => Promise<void>;
  clearBridgeRequests: () => Promise<void>;
  selectExistingFolder: () => Promise<boolean>;
  installFresh: (parentDir: string, branch: string) => Promise<boolean>;
  runGuidedSetup: (options: SetupOptions) => Promise<SetupResult | null>;
  cancelGuidedSetup: () => Promise<void>;
  installPortableDependency: (tool: "node" | "git" | "cloudflared") => Promise<void>;
  installMissingDependencies: () => Promise<void>;
  removePortableRuntime: (tool: "node" | "git") => Promise<void>;
  patchSettings: (patch: SettingsPatch) => Promise<void>;
  clearLogs: () => Promise<void>;
}

const LauncherContext = createContext<LauncherContextValue | null>(null);

function applyThemeToDocument(theme: ThemeMode) {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  const content = theme === "system" ? "light dark" : theme;
  if (meta) {
    meta.content = content;
  }
  try {
    if (theme === "system") {
      localStorage.removeItem("color-scheme");
    } else {
      localStorage.setItem("color-scheme", theme);
    }
  } catch {
    // Ignore storage access restrictions
  }
}

export function LauncherProvider({ children }: { children: React.ReactNode }) {
  const [bootInfo, setBootInfo] = useState<AppBootInfo | null>(null);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [activeTab, setActiveTab] = useState<NavTab>("dashboard");
  const [consoleDrawerOpen, setConsoleDrawerOpen] = useState(false);

  const [serverStatus, setServerStatus] = useState<ServerStatus>({ state: "stopped" });
  const [tunnelStatus, setTunnelStatus] = useState<TunnelStatus>({ state: "stopped" });
  const [bridgeStatus, setBridgeStatus] = useState<BridgeStatus>({ state: "stopped" });
  const [agyStatus, setAgyStatus] = useState<AgyStatus | null>(null);
  const [bridgeRequests, setBridgeRequests] = useState<BridgeRequestRecord[]>([]);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [taskProgress, setTaskProgress] = useState<TaskProgress | null>(null);
  const [setupProgress, setSetupProgress] = useState<SetupProgressEvent | null>(null);
  const [lastSetupResult, setLastSetupResult] = useState<SetupResult | null>(null);
  const [showFreshSetupWizard, setShowFreshSetupWizard] = useState(false);
  const [updateStatus, setUpdateStatus] = useState<UpdateStatus | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [dependencies, setDependencies] = useState<DependencyStatus | null>(null);
  const [tailscale, setTailscale] = useState<TailscaleInfo | null>(null);
  const [diagnosticHint, setDiagnosticHint] = useState<DiagnosticHint | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const [systemDark, setSystemDark] = useState(() =>
    window.matchMedia("(prefers-color-scheme: dark)").matches
  );

  const startupUpdateChecked = useRef(false);

  const addToast = useCallback((toast: Omit<ToastItem, "id">) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-4), { ...toast, id }]);
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const dismissDiagnosticHint = useCallback(() => {
    setDiagnosticHint(null);
  }, []);

  const dismissSetupResult = useCallback(() => {
    setLastSetupResult(null);
  }, []);

  const refreshUpdates = useCallback(
    async (silent = false) => {
      setCheckingUpdates(true);
      try {
        const res = await api.checkStUpdates();
        setUpdateStatus(res);
        if (!silent) {
          addToast({
            kind: res.has_update ? "info" : "success",
            title: res.has_update
              ? `Update available (${res.behind_count} commit${res.behind_count === 1 ? "" : "s"})`
              : "SillyTavern is up to date",
          });
        }
      } catch (err) {
        if (!silent) {
          addToast({
            kind: "error",
            title: "Update check failed",
            message: String(err),
          });
        }
      } finally {
        setCheckingUpdates(false);
      }
    },
    [addToast]
  );

  const refreshAgyStatus = useCallback(async () => {
    try {
      const agy = await api.getAgyStatus();
      setAgyStatus(agy);
      return agy;
    } catch {
      return null;
    }
  }, []);

  const refreshAll = useCallback(async () => {
    try {
      const info = await api.getBootInfo();
      setBootInfo(info);
      setServerStatus(info.server_status);
      setTunnelStatus(info.tunnel_status);
      setBridgeStatus(info.bridge_status);
      applyThemeToDocument(info.settings.theme);

      const [deps, ts, agy, reqs] = await Promise.all([
        api.checkDependencies(),
        api.getTailscaleStatus(),
        api.getAgyStatus().catch(() => null),
        api.getBridgeRequests().catch(() => [] as BridgeRequestRecord[]),
      ]);
      setDependencies(deps);
      setTailscale(ts);
      if (agy) setAgyStatus(agy);
      setBridgeRequests(reqs);
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed loading launcher state",
        message: String(err),
      });
    } finally {
      setLoadingBoot(false);
    }
  }, [addToast]);

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", listener);
    return () => mq.removeEventListener("change", listener);
  }, []);

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === "color-scheme") {
        const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
        if (meta) {
          meta.content = e.newValue === "light" || e.newValue === "dark" ? e.newValue : "light dark";
        }
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  useEffect(() => {
    let active = true;
    (async () => {
      const [existingLogs, info, existingReqs] = await Promise.all([
        api.getConsoleLogs().catch(() => [] as LogEntry[]),
        api.getBootInfo().catch(() => null),
        api.getBridgeRequests().catch(() => [] as BridgeRequestRecord[]),
      ]);
      if (!active) return;

      setLogs(existingLogs);
      setBridgeRequests(existingReqs);
      if (info) {
        setBootInfo(info);
        setServerStatus(info.server_status);
        setTunnelStatus(info.tunnel_status);
        setBridgeStatus(info.bridge_status);
        applyThemeToDocument(info.settings.theme);

        const [deps, ts, agy] = await Promise.all([
          api.checkDependencies().catch(() => null),
          api.getTailscaleStatus().catch(() => null),
          api.getAgyStatus().catch(() => null),
        ]);
        if (!active) return;
        if (deps) setDependencies(deps);
        if (ts) setTailscale(ts);
        if (agy) setAgyStatus(agy);

        if (
          info.installation.valid &&
          info.settings.auto_check_updates &&
          !startupUpdateChecked.current
        ) {
          startupUpdateChecked.current = true;
          refreshUpdates(true);
        }
      }
      setLoadingBoot(false);
    })();

    const unlisteners: Array<() => void> = [];
    listen<LogEntry>("console-log", (ev) => {
      setLogs((prev) => {
        const next = prev.length >= 2000 ? prev.slice(prev.length - 1999) : prev;
        return [...next, ev.payload];
      });
    }).then((fn) => unlisteners.push(fn));

    listen<ServerStatus>("server-status", (ev) => {
      setServerStatus(ev.payload);
    }).then((fn) => unlisteners.push(fn));

    listen<TunnelStatus>("tunnel-status", (ev) => {
      setTunnelStatus(ev.payload);
    }).then((fn) => unlisteners.push(fn));

    listen<BridgeStatus>("bridge-status", (ev) => {
      setBridgeStatus(ev.payload);
    }).then((fn) => unlisteners.push(fn));

    listen<BridgeRequestRecord>("bridge-request", (ev) => {
      setBridgeRequests((prev) => [ev.payload, ...prev].slice(0, 50));
    }).then((fn) => unlisteners.push(fn));

    listen<TaskProgress>("task-progress", (ev) => {
      setTaskProgress(ev.payload.done ? null : ev.payload);
    }).then((fn) => unlisteners.push(fn));

    listen<SetupProgressEvent>("setup-progress", (ev) => {
      setSetupProgress(ev.payload);
    }).then((fn) => unlisteners.push(fn));

    listen<DiagnosticHint>("server-diagnostic-hint", (ev) => {
      setDiagnosticHint(ev.payload);
    }).then((fn) => unlisteners.push(fn));

    return () => {
      active = false;
      unlisteners.forEach((u) => u());
    };
  }, [refreshUpdates]);

  const startServer = useCallback(
    async (forceNpmInstall = false) => {
      setDiagnosticHint(null);
      try {
        await api.startServer(forceNpmInstall);
      } catch (err) {
        addToast({
          kind: "error",
          title: "Could not start SillyTavern",
          message: String(err),
        });
      }
    },
    [addToast]
  );

  const stopServer = useCallback(async () => {
    try {
      await api.stopServer();
      addToast({ kind: "info", title: "SillyTavern stopped" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed stopping SillyTavern",
        message: String(err),
      });
    }
  }, [addToast]);

  const restartServer = useCallback(async () => {
    setDiagnosticHint(null);
    try {
      await api.restartServer();
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed restarting SillyTavern",
        message: String(err),
      });
    }
  }, [addToast]);

  const updateSillytavern = useCallback(
    async (startAfter: boolean) => {
      try {
        const res = await api.updateSillytavern(startAfter);
        setUpdateStatus(res);
        await refreshAll();
        addToast({
          kind: "success",
          title: startAfter ? "Updated and starting SillyTavern" : "SillyTavern updated",
        });
      } catch (err) {
        addToast({
          kind: "error",
          title: "Update failed",
          message: String(err),
        });
      }
    },
    [addToast, refreshAll]
  );

  const startTunnel = useCallback(async () => {
    try {
      await api.startTunnel();
    } catch (err) {
      addToast({
        kind: "error",
        title: "Remote tunnel error",
        message: String(err),
      });
    }
  }, [addToast]);

  const stopTunnel = useCallback(async () => {
    try {
      await api.stopTunnel();
      addToast({ kind: "info", title: "Remote tunnel stopped" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed stopping tunnel",
        message: String(err),
      });
    }
  }, [addToast]);

  const startBridge = useCallback(async () => {
    try {
      await api.startBridge();
      addToast({ kind: "success", title: "Antigravity Bridge started" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Could not start Antigravity Bridge",
        message: String(err),
      });
    }
  }, [addToast]);

  const stopBridge = useCallback(async () => {
    try {
      await api.stopBridge();
      addToast({ kind: "info", title: "Antigravity Bridge stopped" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Failed stopping bridge",
        message: String(err),
      });
    }
  }, [addToast]);

  const patchBridgeSettings = useCallback(
    async (patch: BridgeSettingsPatch) => {
      try {
        const updated = await api.updateBridgeSettings(patch);
        setBootInfo((prev) => (prev ? { ...prev, settings: updated } : prev));
      } catch (err) {
        addToast({
          kind: "error",
          title: "Failed saving bridge settings",
          message: String(err),
        });
      }
    },
    [addToast]
  );

  const clearBridgeRequests = useCallback(async () => {
    await api.clearBridgeRequests();
    setBridgeRequests([]);
  }, []);

  const selectExistingFolder = useCallback(async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select SillyTavern (or SillyTavern-Launcher) Folder",
    });
    if (!selected || typeof selected !== "string") {
      return false;
    }
    try {
      await api.setSillytavernPath(selected);
      await refreshAll();
      await refreshUpdates(true);
      addToast({
        kind: "success",
        title: "SillyTavern directory connected",
      });
      return true;
    } catch (err) {
      addToast({
        kind: "error",
        title: "Invalid folder selected",
        message: String(err),
      });
      return false;
    }
  }, [addToast, refreshAll, refreshUpdates]);

  const installFresh = useCallback(
    async (parentDir: string, branch: string) => {
      try {
        await api.installSillytavern(parentDir, branch);
        await refreshAll();
        await refreshUpdates(true);
        addToast({
          kind: "success",
          title: "SillyTavern installed successfully",
        });
        return true;
      } catch (err) {
        addToast({
          kind: "error",
          title: "Installation failed",
          message: String(err),
        });
        return false;
      }
    },
    [addToast, refreshAll, refreshUpdates]
  );

  const runGuidedSetup = useCallback(
    async (options: SetupOptions) => {
      setSetupProgress(null);
      try {
        const res = await api.runGuidedSetup(options);
        setLastSetupResult(res);
        setShowFreshSetupWizard(false);
        setDependencies(res.dependencies);
        setAgyStatus(res.agy_status);
        await refreshAll();
        await refreshUpdates(true);
        addToast({
          kind: "success",
          title: "SillyTavern setup complete",
          message: "Ready to start from Dashboard.",
        });
        return res;
      } catch (err) {
        const msg = String(err);
        const cancelled = msg.toLowerCase().includes("cancelled");
        addToast({
          kind: cancelled ? "info" : "error",
          title: cancelled ? "Setup cancelled" : "Setup failed",
          message: cancelled ? undefined : msg,
        });
        await refreshAll();
        return null;
      }
    },
    [addToast, refreshAll, refreshUpdates]
  );

  const cancelGuidedSetup = useCallback(async () => {
    try {
      await api.cancelGuidedSetup();
    } catch {
      // Ignore cancellation race
    }
  }, []);

  const installPortableDependency = useCallback(
    async (tool: "node" | "git" | "cloudflared") => {
      try {
        const deps = await api.installPortableDependency(tool);
        setDependencies(deps);
        await refreshAll();
        const label =
          tool === "node"
            ? "Portable Node.js LTS"
            : tool === "git"
            ? "Portable Git (MinGit)"
            : "Cloudflared";
        addToast({ kind: "success", title: `${label} installed` });
      } catch (err) {
        addToast({
          kind: "error",
          title: `Failed installing ${tool}`,
          message: String(err),
        });
      }
    },
    [addToast, refreshAll]
  );

  const installMissingDependencies = useCallback(async () => {
    try {
      const deps = await api.installMissingDependencies();
      setDependencies(deps);
      await refreshAll();
      addToast({ kind: "success", title: "Missing dependencies installed" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Dependency installation failed",
        message: String(err),
      });
    }
  }, [addToast, refreshAll]);

  const removePortableRuntime = useCallback(
    async (tool: "node" | "git") => {
      try {
        const deps = await api.removePortableRuntime(tool);
        setDependencies(deps);
        await refreshAll();
        addToast({
          kind: "info",
          title: `Removed portable ${tool === "node" ? "Node.js" : "Git"} runtime`,
        });
      } catch (err) {
        addToast({
          kind: "error",
          title: `Failed removing portable ${tool}`,
          message: String(err),
        });
      }
    },
    [addToast, refreshAll]
  );

  const patchSettings = useCallback(
    async (patch: SettingsPatch) => {
      try {
        const updated = await api.updateSettings(patch);
        setBootInfo((prev) => (prev ? { ...prev, settings: updated } : prev));
        if (patch.theme) {
          applyThemeToDocument(patch.theme);
        }
      } catch (err) {
        addToast({
          kind: "error",
          title: "Failed saving settings",
          message: String(err),
        });
      }
    },
    [addToast]
  );

  const clearLogs = useCallback(async () => {
    await api.clearConsoleLogs();
    setLogs([]);
  }, []);

  return (
    <LauncherContext.Provider
      value={{
        bootInfo,
        loadingBoot,
        activeTab,
        setActiveTab,
        consoleDrawerOpen,
        setConsoleDrawerOpen,
        serverStatus,
        tunnelStatus,
        bridgeStatus,
        agyStatus,
        bridgeRequests,
        logs,
        taskProgress,
        setupProgress,
        lastSetupResult,
        dismissSetupResult,
        showFreshSetupWizard,
        setShowFreshSetupWizard,
        updateStatus,
        checkingUpdates,
        dependencies,
        tailscale,
        diagnosticHint,
        dismissDiagnosticHint,
        toasts,
        addToast,
        dismissToast,
        systemDark,
        refreshAll,
        refreshUpdates,
        startServer,
        stopServer,
        restartServer,
        updateSillytavern,
        startTunnel,
        stopTunnel,
        refreshAgyStatus,
        startBridge,
        stopBridge,
        patchBridgeSettings,
        clearBridgeRequests,
        selectExistingFolder,
        installFresh,
        runGuidedSetup,
        cancelGuidedSetup,
        installPortableDependency,
        installMissingDependencies,
        removePortableRuntime,
        patchSettings,
        clearLogs,
      }}
    >
      {children}
    </LauncherContext.Provider>
  );
}

export function useLauncher(): LauncherContextValue {
  const ctx = useContext(LauncherContext);
  if (!ctx) {
    throw new Error("useLauncher must be used within LauncherProvider");
  }
  return ctx;
}
