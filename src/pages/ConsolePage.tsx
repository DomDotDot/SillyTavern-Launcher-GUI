import { Wrench } from "lucide-react";
import { AnsiLogView } from "../components/AnsiLogView";
import { InfoBar } from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";

export function ConsolePage() {
  const {
    diagnosticHint,
    dismissDiagnosticHint,
    taskProgress,
    setActiveTab,
    bootInfo,
    refreshAll,
    addToast,
  } = useLauncher();

  return (
    <div className="flex flex-col h-full gap-3">
      <div className="shrink-0">
        <h1 className="text-[20px] font-semibold m-0">Live Console</h1>
        <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
          Integrated stdout/stderr output for SillyTavern, update tasks, and Cloudflare Tunnel —
          with zero popping command windows.
        </p>
      </div>

      {diagnosticHint && (
        <div className="shrink-0">
          <InfoBar
            kind="error"
            title={
              diagnosticHint.kind === "port_in_use"
                ? `Port ${diagnosticHint.port ?? bootInfo?.installation.port ?? 8000} is busy`
                : "Missing Node.js module detected"
            }
            message={diagnosticHint.message}
            onDismiss={dismissDiagnosticHint}
            action={
              diagnosticHint.kind === "port_in_use" ? (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary text-xs"
                  onClick={() => {
                    dismissDiagnosticHint();
                    setActiveTab("diagnostics");
                  }}
                >
                  Open Port Inspector
                </button>
              ) : (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary text-xs"
                  disabled={Boolean(taskProgress)}
                  onClick={async () => {
                    dismissDiagnosticHint();
                    try {
                      await api.reinstallNodeModules();
                      await refreshAll();
                      addToast({
                        kind: "success",
                        title: "node_modules reinstalled successfully",
                      });
                    } catch (err) {
                      addToast({
                        kind: "error",
                        title: "Reinstall node_modules failed",
                        message: String(err),
                      });
                    }
                  }}
                >
                  <Wrench className="w-3.5 h-3.5" />
                  Reinstall node_modules
                </button>
              )
            }
          />
        </div>
      )}

      <div className="flex-1 min-h-0">
        <AnsiLogView />
      </div>
    </div>
  );
}
