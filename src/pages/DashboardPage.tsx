import { useState } from "react";
import {
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  GitBranch,
  Globe,
  Lock,
  LogIn,
  Play,
  RefreshCw,
  RotateCw,
  Server,
  ShieldAlert,
  Sparkles,
  Square,
  Wrench,
  X,
} from "lucide-react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FluentCard, InfoBar, StatusPill } from "../components/FluentControls";
import { SetupWizard } from "../components/SetupWizard";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";

export function DashboardPage() {
  const {
    bootInfo,
    loadingBoot,
    serverStatus,
    tunnelStatus,
    agyStatus,
    updateStatus,
    dependencies,
    tailscale,
    diagnosticHint,
    dismissDiagnosticHint,
    taskProgress,
    lastSetupResult,
    dismissSetupResult,
    showFreshSetupWizard,
    setShowFreshSetupWizard,
    setActiveTab,
    startServer,
    stopServer,
    restartServer,
    updateSillytavern,
    startTunnel,
    stopTunnel,
    refreshAgyStatus,
    installPortableDependency,
    refreshAll,
    addToast,
  } = useLauncher();

  const [tunnelWarningOpen, setTunnelWarningOpen] = useState(false);
  const [signingInAgy, setSigningInAgy] = useState(false);

  if (loadingBoot || !bootInfo) {
    return (
      <div className="py-12 text-center text-[var(--text-secondary)]">
        Loading SillyTavern Launcher...
      </div>
    );
  }

  const install = bootInfo.installation;
  const busy = Boolean(taskProgress);
  const isRunning = serverStatus.state === "running";
  const isTransitioning =
    serverStatus.state === "starting" ||
    serverStatus.state === "installing_deps" ||
    serverStatus.state === "stopping";

  const copyText = async (val: string, label: string) => {
    try {
      await navigator.clipboard.writeText(val);
      addToast({ kind: "success", title: `${label} copied` });
    } catch {
      addToast({ kind: "error", title: "Could not copy to clipboard" });
    }
  };

  const handleSignInAgyFromReadyCard = async () => {
    setSigningInAgy(true);
    try {
      const st = await api.loginAgyCli();
      await refreshAgyStatus();
      addToast({
        kind: st.signed_in ? "success" : "info",
        title: st.signed_in ? "Signed in to Antigravity" : "Sign-in flow completed",
        message: st.auth_message,
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Antigravity sign-in failed",
        message: String(err),
      });
    } finally {
      setSigningInAgy(false);
    }
  };

  if (!install.valid || showFreshSetupWizard) {
    return (
      <SetupWizard
        canReturnToDashboard={install.valid}
        onReturnToDashboard={() => setShowFreshSetupWizard(false)}
      />
    );
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="text-[20px] font-semibold m-0">Dashboard</h1>
          <p className="text-[12.5px] text-[var(--text-secondary)] m-0 selectable">
            {install.path}
          </p>
        </div>
        <button
          type="button"
          className="fluent-btn"
          onClick={() => install.path && void api.openFolderPath(install.path)}
        >
          <FolderOpen className="w-3.5 h-3.5" />
          Open Folder
        </button>
      </div>

      {lastSetupResult && (
        <FluentCard className="space-y-3 border-[var(--success)]">
          <div className="flex items-start justify-between gap-3">
            <div className="flex items-start gap-2.5">
              <CheckCircle2 className="w-5 h-5 text-[var(--success)] shrink-0 mt-0.5" />
              <div>
                <h2 className="text-[15px] font-semibold m-0">
                  Setup Complete — Ready to Launch
                </h2>
                <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
                  All selected components were installed and verified. Review the summary below and
                  start whenever you are ready.
                </p>
              </div>
            </div>
            <button
              type="button"
              aria-label="Dismiss setup summary"
              className="fluent-btn !min-h-7 !px-2"
              onClick={dismissSetupResult}
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
            {lastSetupResult.summary_items.map((item) => (
              <div
                key={item.id}
                className="rounded-md px-2.5 py-2 bg-[var(--bg-card-secondary)] border border-[var(--border-hairline)]"
              >
                <div className="flex items-center justify-between gap-2 text-[12px]">
                  <span className="font-semibold">{item.label}</span>
                  <span
                    className={`text-[11px] px-1.5 py-0.5 rounded-full ${
                      item.status === "warning" || item.status === "needs_login"
                        ? "bg-[var(--warning-bg)] text-[var(--warning)]"
                        : "bg-[var(--success-bg)] text-[var(--success)]"
                    }`}
                  >
                    {item.status}
                  </span>
                </div>
                <div
                  className="text-[11.5px] text-[var(--text-secondary)] truncate mt-0.5"
                  title={item.detail}
                >
                  {item.detail}
                </div>
              </div>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-2 pt-1">
            {!isRunning && (
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={isTransitioning || busy}
                onClick={() => {
                  dismissSetupResult();
                  void startServer(false);
                }}
              >
                <Play className="w-4 h-4" />
                Start SillyTavern
              </button>
            )}
            {agyStatus?.installed && !agyStatus.signed_in && (
              <button
                type="button"
                className="fluent-btn"
                disabled={busy || signingInAgy}
                onClick={() => void handleSignInAgyFromReadyCard()}
              >
                <LogIn className="w-4 h-4" />
                {signingInAgy ? "Signing in..." : "Sign in to Antigravity (agy login)"}
              </button>
            )}
            {(lastSetupResult.bridge_profile_created || agyStatus?.installed) && (
              <button
                type="button"
                className="fluent-btn"
                onClick={() => setActiveTab("bridge")}
              >
                <Sparkles className="w-4 h-4" />
                Open Antigravity Bridge
              </button>
            )}
          </div>
        </FluentCard>
      )}

      {diagnosticHint && (
        <InfoBar
          kind="error"
          title={
            diagnosticHint.kind === "port_in_use"
              ? `Port ${diagnosticHint.port ?? install.port} is already in use`
              : "Missing Node.js dependencies detected"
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
                Inspect Port
              </button>
            ) : (
              <button
                type="button"
                className="fluent-btn fluent-btn-primary text-xs"
                disabled={busy}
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
      )}

      {updateStatus?.has_update && (
        <InfoBar
          kind="info"
          title={`SillyTavern update available (${updateStatus.behind_count} new commit${
            updateStatus.behind_count === 1 ? "" : "s"
          } on ${updateStatus.current_branch})`}
          message={updateStatus.commits[0]?.message}
          action={
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="fluent-btn text-xs"
                onClick={() => setActiveTab("updates")}
              >
                View Changes
              </button>
              <button
                type="button"
                className="fluent-btn fluent-btn-primary text-xs"
                disabled={busy}
                onClick={() => void updateSillytavern(true)}
              >
                <RefreshCw className="w-3.5 h-3.5" />
                Update & Start
              </button>
            </div>
          }
        />
      )}

      {dependencies && !dependencies.node_meets_requirement && (
        <InfoBar
          kind="warning"
          title={
            dependencies.node_installed
              ? `Node.js ${dependencies.node_version} is below ${dependencies.required_node}`
              : "Node.js was not found"
          }
          message="Install a SHA-256-verified portable Node.js LTS runtime in 1 click (no admin rights required)."
          action={
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="fluent-btn fluent-btn-primary text-xs"
                disabled={busy}
                onClick={() => void installPortableDependency("node")}
              >
                <Download className="w-3.5 h-3.5" />
                Install Portable Node.js
              </button>
              <button
                type="button"
                className="fluent-btn text-xs"
                onClick={() => setActiveTab("updates")}
              >
                Manage All
              </button>
            </div>
          }
        />
      )}

      {/* Hero Server Control Card */}
      <FluentCard className="space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="space-y-1.5">
            <div className="flex items-center gap-2.5">
              <Server className="w-5 h-5 text-[var(--accent)]" />
              <h2 className="text-[16px] font-semibold m-0">SillyTavern Server</h2>
              <StatusPill status={serverStatus} />
            </div>

            {serverStatus.state === "running" && (
              <div className="text-[13px] text-[var(--text-secondary)]">
                Listening since {serverStatus.started_at} · PID{" "}
                <span className="font-mono">{serverStatus.pid}</span>
              </div>
            )}
            {serverStatus.state === "stopped" && (
              <div className="text-[13px] text-[var(--text-secondary)]">
                Ready to launch silently in the background with live log streaming.
              </div>
            )}
            {serverStatus.state === "error" && (
              <div className="text-[13px] text-[var(--danger)]">{serverStatus.message}</div>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isRunning ? (
              <>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  onClick={() => void api.openStInBrowser()}
                >
                  <ExternalLink className="w-4 h-4" />
                  Open SillyTavern
                </button>
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={busy}
                  onClick={() => void restartServer()}
                >
                  <RotateCw className="w-4 h-4" />
                  Restart
                </button>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger"
                  disabled={busy}
                  onClick={() => void stopServer()}
                >
                  <Square className="w-4 h-4" />
                  Stop
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  disabled={isTransitioning || busy}
                  onClick={() => void startServer(false)}
                >
                  <Play className="w-4 h-4" />
                  {isTransitioning ? "Starting..." : "Start SillyTavern"}
                </button>
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={isTransitioning || busy}
                  onClick={() => void updateSillytavern(true)}
                >
                  <RefreshCw className="w-4 h-4" />
                  Update & Start
                </button>
              </>
            )}
          </div>
        </div>

        {serverStatus.state === "running" && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-md bg-[var(--bg-card-secondary)] border border-[var(--border-hairline)]">
            <div className="flex items-center gap-2 min-w-0">
              <CheckCircle2 className="w-4 h-4 text-[var(--success)] shrink-0" />
              <code className="font-mono text-[13px] truncate selectable">
                {serverStatus.url}
              </code>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                className="fluent-btn !min-h-7 text-[12px]"
                onClick={() => void copyText(serverStatus.url, "Server URL")}
              >
                <Copy className="w-3.5 h-3.5" />
                Copy
              </button>
              <button
                type="button"
                className="fluent-btn !min-h-7 text-[12px]"
                onClick={() => void api.openStInBrowser()}
              >
                <ExternalLink className="w-3.5 h-3.5" />
                Open
              </button>
            </div>
          </div>
        )}
      </FluentCard>

      {/* Quick Status Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
        <FluentCard className="space-y-1">
          <div className="text-[12px] text-[var(--text-secondary)] flex items-center gap-1.5">
            <GitBranch className="w-3.5 h-3.5" />
            Version & Branch
          </div>
          <div className="text-[16px] font-semibold">
            v{install.version ?? "Unknown"}
          </div>
          <div className="text-[12px] text-[var(--text-secondary)]">
            {install.branch ?? "No git"}
            {install.commit_hash ? ` · ${install.commit_hash}` : ""}
          </div>
        </FluentCard>

        <FluentCard className="space-y-1">
          <div className="text-[12px] text-[var(--text-secondary)]">Runtime</div>
          <div className="text-[16px] font-semibold">
            Node {dependencies?.node_version ?? "Missing"}
          </div>
          <div className="text-[12px] text-[var(--text-secondary)]">
            {dependencies?.node_source === "portable"
              ? "Portable"
              : dependencies?.node_source === "system"
              ? "System"
              : "Not installed"}{" "}
            · Requires {install.required_node} ·{" "}
            {install.has_node_modules ? "Deps installed" : "Needs npm install"}
          </div>
        </FluentCard>

        <FluentCard className="space-y-1">
          <div className="text-[12px] text-[var(--text-secondary)] flex items-center gap-1.5">
            <Lock className="w-3.5 h-3.5" />
            SSL / HTTPS
          </div>
          <div className="text-[16px] font-semibold">
            {install.ssl_enabled && install.ssl_cert_exists
              ? "Enabled"
              : install.ssl_cert_exists
              ? "Cert Ready"
              : "Disabled"}
          </div>
          <div className="text-[12px]">
            <button
              type="button"
              className="text-[var(--accent)] hover:underline cursor-pointer bg-transparent border-0 p-0 text-[12px]"
              onClick={() => setActiveTab("config")}
            >
              Manage SSL & Config →
            </button>
          </div>
        </FluentCard>

        <FluentCard className="space-y-1">
          <div className="text-[12px] text-[var(--text-secondary)]">Server Port</div>
          <div className="text-[16px] font-semibold font-mono">{install.port}</div>
          <div className="text-[12px]">
            <button
              type="button"
              className="text-[var(--accent)] hover:underline cursor-pointer bg-transparent border-0 p-0 text-[12px]"
              onClick={() => setActiveTab("diagnostics")}
            >
              Inspect Port →
            </button>
          </div>
        </FluentCard>
      </div>

      {/* Remote Access Card */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              <Globe className="w-4 h-4 text-[var(--accent)]" />
              Remote Access (Cloudflare Tunnel & Tailscale)
            </div>
            <p className="text-[12.5px] text-[var(--text-secondary)] m-0 mt-0.5">
              Access SillyTavern from mobile or remote devices without exposing router ports.
            </p>
          </div>

          {tunnelStatus.state === "running" ||
          tunnelStatus.state === "starting" ||
          tunnelStatus.state === "downloading" ? (
            <button
              type="button"
              className="fluent-btn fluent-btn-danger"
              onClick={() => void stopTunnel()}
            >
              <Square className="w-3.5 h-3.5" />
              Stop Tunnel
            </button>
          ) : (
            <button
              type="button"
              className="fluent-btn"
              onClick={() => setTunnelWarningOpen(true)}
            >
              <Globe className="w-3.5 h-3.5" />
              Start Cloudflare Tunnel
            </button>
          )}
        </div>

        {tunnelStatus.state === "downloading" && (
          <div className="text-[12.5px] text-[var(--info)]">
            Downloading cloudflared.exe ({tunnelStatus.progress}%)...
          </div>
        )}
        {tunnelStatus.state === "starting" && (
          <div className="text-[12.5px] text-[var(--text-secondary)]">
            Waiting for Cloudflare temporary URL...
          </div>
        )}
        {tunnelStatus.state === "error" && (
          <div className="text-[12.5px] text-[var(--danger)]">{tunnelStatus.message}</div>
        )}
        {tunnelStatus.state === "running" && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-md bg-[var(--info-bg)] border border-[var(--border-hairline)]">
            <code className="font-mono text-[13px] selectable">{tunnelStatus.url}</code>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                className="fluent-btn !min-h-7 text-[12px]"
                onClick={() => void copyText(tunnelStatus.url, "Tunnel URL")}
              >
                <Copy className="w-3.5 h-3.5" />
                Copy
              </button>
              <button
                type="button"
                className="fluent-btn !min-h-7 text-[12px]"
                onClick={() => void api.openExternalUrl(tunnelStatus.url)}
              >
                <ExternalLink className="w-3.5 h-3.5" />
                Open
              </button>
            </div>
          </div>
        )}

        {tailscale?.installed && (
          <div className="pt-2 border-t border-[var(--border-hairline)] space-y-1.5">
            <div className="text-[12px] font-semibold text-[var(--text-secondary)]">
              Tailscale ({tailscale.connected ? "Connected" : "Installed, not connected"})
            </div>
            {tailscale.connected && (
              <div className="flex flex-wrap gap-2">
                {[
                  { label: "IPv4", url: tailscale.ipv4_url },
                  { label: "Host", url: tailscale.hostname_url },
                  { label: "MagicDNS", url: tailscale.magic_dns_url },
                ]
                  .filter((x): x is { label: string; url: string } => Boolean(x.url))
                  .map((item) => (
                    <button
                      key={item.label}
                      type="button"
                      className="fluent-btn !min-h-7 text-[12px]"
                      onClick={() => void copyText(item.url, `Tailscale ${item.label} URL`)}
                    >
                      <Copy className="w-3 h-3" />
                      {item.label}: <code className="font-mono">{item.url}</code>
                    </button>
                  ))}
              </div>
            )}
          </div>
        )}
      </FluentCard>

      <ConfirmDialog
        open={tunnelWarningOpen}
        title="Start Cloudflare Remote Tunnel?"
        description="Anyone with the generated trycloudflare.com URL can reach your SillyTavern instance while the tunnel is active. Make sure Basic Auth or User Accounts are enabled in Configuration before sharing or keeping the tunnel open."
        confirmLabel="Start Tunnel"
        onCancel={() => setTunnelWarningOpen(false)}
        onConfirm={() => {
          setTunnelWarningOpen(false);
          void startTunnel();
        }}
        extraContent={
          <div className="flex items-start gap-2 rounded-md p-2.5 bg-[var(--warning-bg)] text-[12px]">
            <ShieldAlert className="w-4 h-4 text-[var(--warning)] shrink-0 mt-0.5" />
            <span>
              Tip: If SillyTavern is stopped, start SillyTavern as well so the tunnel reaches port{" "}
              {install.port}.
            </span>
          </div>
        }
      />
    </div>
  );
}
