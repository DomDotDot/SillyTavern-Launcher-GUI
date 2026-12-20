import { useCallback, useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Copy,
  Download,
  Eye,
  EyeOff,
  FileCode2,
  FolderOpen,
  LogIn,
  Play,
  Plug,
  RefreshCw,
  RotateCcw,
  Save,
  Send,
  ShieldCheck,
  Sparkles,
  Square,
  StopCircle,
  Trash2,
} from "lucide-react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import {
  FluentCard,
  InfoBar,
  SegmentedControl,
  SettingRow,
  ToggleSwitch,
} from "../components/FluentControls";
import { useLauncher } from "../context/LauncherContext";
import { api } from "../lib/tauri";
import type {
  BridgeEngineMode,
  BridgeTestResult,
  ReasoningMode,
} from "../types/ipc";

export function BridgePage() {
  const {
    bootInfo,
    serverStatus,
    bridgeStatus,
    agyStatus,
    bridgeRequests,
    taskProgress,
    refreshAgyStatus,
    startBridge,
    stopBridge,
    patchBridgeSettings,
    clearBridgeRequests,
    addToast,
  } = useLauncher();

  const cfg = bootInfo?.settings.bridge;

  const [portDraft, setPortDraft] = useState(8045);
  const [apiKeyDraft, setApiKeyDraft] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [timeoutDraft, setTimeoutDraft] = useState(180);
  const [promptDraft, setPromptDraft] = useState("");
  const [checkingAgy, setCheckingAgy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<BridgeTestResult | null>(null);

  const [accounts, setAccounts] = useState<string[]>([]);
  const [profileDialogOpen, setProfileDialogOpen] = useState(false);
  const [selectedAccount, setSelectedAccount] = useState("default-user");
  const [savingProfile, setSavingProfile] = useState(false);

  useEffect(() => {
    if (!cfg) return;
    setPortDraft(cfg.port);
    setApiKeyDraft(cfg.api_key ?? "");
    setTimeoutDraft(cfg.timeout_seconds);
    setPromptDraft(cfg.custom_agent_prompt ?? agyStatus?.default_agent_prompt ?? "");
  }, [
    cfg?.port,
    cfg?.api_key,
    cfg?.timeout_seconds,
    cfg?.custom_agent_prompt,
    agyStatus?.default_agent_prompt,
  ]);

  const loadAccounts = useCallback(async () => {
    if (!bootInfo?.installation.valid) return;
    try {
      const list = await api.listUserAccounts();
      setAccounts(list);
      if (list.length > 0 && !list.includes(selectedAccount)) {
        setSelectedAccount(list[0]);
      }
    } catch {
      setAccounts([]);
    }
  }, [bootInfo?.installation.valid, selectedAccount]);

  useEffect(() => {
    void loadAccounts();
  }, [loadAccounts]);

  if (!bootInfo || !cfg) return null;

  const busyTask = Boolean(taskProgress);
  const isRunning = bridgeStatus.state === "running";
  const isStarting = bridgeStatus.state === "starting";
  const baseUrl = `http://127.0.0.1:${cfg.port}/v1`;
  const models = agyStatus?.models ?? [
    { id: "gemini-4-neon", label: "Gemini 4 Neon", owned_by: "google-antigravity" },
    { id: "gemini-4-carbon", label: "Gemini 4 Carbon", owned_by: "google-antigravity" },
    { id: "gemini-4-hydrogen", label: "Gemini 4 Hydrogen", owned_by: "google-antigravity" },
  ];

  const copyText = async (val: string, label: string) => {
    try {
      await navigator.clipboard.writeText(val);
      addToast({ kind: "success", title: `${label} copied` });
    } catch {
      addToast({ kind: "error", title: "Could not copy to clipboard" });
    }
  };

  const handleRecheck = async () => {
    setCheckingAgy(true);
    try {
      await refreshAgyStatus();
    } finally {
      setCheckingAgy(false);
    }
  };

  const handleInstallAgy = async () => {
    try {
      await api.installAgyCli();
      await refreshAgyStatus();
      addToast({ kind: "success", title: "Antigravity CLI install completed" });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Antigravity CLI install failed",
        message: String(err),
      });
    }
  };

  const handleLoginAgy = async () => {
    try {
      const status = await api.loginAgyCli();
      await refreshAgyStatus();
      addToast({
        kind: status.signed_in ? "success" : "info",
        title: status.signed_in
          ? "Signed in to Google Antigravity"
          : "Sign-in command finished",
        message: status.auth_message,
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Sign-in did not complete",
        message: String(err),
      });
    }
  };

  const handlePickAgyExe = async () => {
    const selected = await open({
      multiple: false,
      directory: false,
      title: "Select agy.exe Binary",
      filters: [{ name: "Executable", extensions: ["exe", "cmd", "bat"] }],
    });
    if (selected && typeof selected === "string") {
      await patchBridgeSettings({ agy_path_override: selected });
      await refreshAgyStatus();
      addToast({ kind: "success", title: "Custom agy path saved" });
    }
  };

  const handleSaveNetworkSettings = async () => {
    const cleanPort = Number.isFinite(portDraft) && portDraft > 0 && portDraft <= 65535 ? portDraft : 8045;
    const cleanTimeout = Math.max(15, Math.min(900, timeoutDraft || 180));
    const portChanged = cleanPort !== cfg.port;
    await patchBridgeSettings({
      port: cleanPort,
      api_key: apiKeyDraft.trim() ? apiKeyDraft.trim() : null,
      timeout_seconds: cleanTimeout,
    });
    if (isRunning && portChanged) {
      await stopBridge();
      await startBridge();
      addToast({ kind: "success", title: `Bridge restarted on port ${cleanPort}` });
    } else {
      addToast({ kind: "success", title: "Bridge network settings saved" });
    }
  };

  const handleSaveAgentPrompt = async () => {
    await patchBridgeSettings({
      custom_agent_prompt: promptDraft.trim() ? promptDraft.trim() : null,
    });
    addToast({ kind: "success", title: "Isolated RP agent (sillytavern-rp.md) updated" });
  };

  const handleResetAgentPrompt = async () => {
    await patchBridgeSettings({ custom_agent_prompt: null });
    if (agyStatus?.default_agent_prompt) {
      setPromptDraft(agyStatus.default_agent_prompt);
    }
    addToast({ kind: "info", title: "RP agent prompt reset to default" });
  };

  const handleTestCompletion = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await api.testBridgeCompletion();
      setTestResult(res);
      addToast({
        kind: "success",
        title: `Test completion succeeded (${(res.duration_ms / 1000).toFixed(1)}s)`,
      });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Test completion failed",
        message: String(err),
      });
    } finally {
      setTesting(false);
    }
  };

  const handleCancelGeneration = async () => {
    try {
      await api.cancelBridgeGeneration();
      addToast({ kind: "info", title: "Sent cancellation signal to active generation" });
    } catch (err) {
      addToast({ kind: "warning", title: String(err) });
    }
  };

  const handleAddProfile = async () => {
    setSavingProfile(true);
    try {
      const msg = await api.addStConnectionProfile(selectedAccount);
      setProfileDialogOpen(false);
      addToast({ kind: "success", title: msg });
    } catch (err) {
      addToast({
        kind: "error",
        title: "Could not add Connection Profile",
        message: String(err),
      });
    } finally {
      setSavingProfile(false);
    }
  };

  const activeRequests = bridgeStatus.state === "running" ? bridgeStatus.active_requests : 0;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[20px] font-semibold m-0">Antigravity Bridge</h1>
          <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
            Local OpenAI-compatible bridge for SillyTavern RP powered by official Google Antigravity
            CLI — no Google AI Studio API key and no third-party OAuth.
          </p>
        </div>

        <button
          type="button"
          className="fluent-btn"
          disabled={checkingAgy || busyTask}
          onClick={() => void handleRecheck()}
        >
          <RefreshCw className={`w-3.5 h-3.5 ${checkingAgy ? "animate-spin" : ""}`} />
          Refresh Status
        </button>
      </div>

      {/* First-Party Setup & Auth Card */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-[15px] font-semibold">
            <ShieldCheck className="w-4 h-4 text-[var(--accent)]" />
            Official Antigravity CLI & First-Party Auth
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {!agyStatus?.installed ? (
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={busyTask}
                onClick={() => void handleInstallAgy()}
              >
                <Download className="w-3.5 h-3.5" />
                Install Antigravity CLI
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className={`fluent-btn ${!agyStatus.signed_in ? "fluent-btn-primary" : ""}`}
                  disabled={busyTask}
                  onClick={() => void handleLoginAgy()}
                >
                  <LogIn className="w-3.5 h-3.5" />
                  {agyStatus.signed_in ? "Re-authenticate (`agy login`)" : "Sign In with Google"}
                </button>
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={busyTask}
                  onClick={() => void handleInstallAgy()}
                >
                  <Download className="w-3.5 h-3.5" />
                  Update CLI
                </button>
              </>
            )}
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void handlePickAgyExe()}
            >
              <FolderOpen className="w-3.5 h-3.5" />
              Locate agy.exe
            </button>
          </div>
        </div>

        <InfoBar
          kind={
            !agyStatus?.installed
              ? "warning"
              : agyStatus.signed_in
              ? "success"
              : "info"
          }
          title={
            !agyStatus?.installed
              ? "Antigravity CLI (`agy`) not detected"
              : agyStatus.signed_in
              ? `Ready · ${agyStatus.version ?? "Antigravity CLI"}`
              : `Installed (${agyStatus.version ?? "agy"}) · Sign-in needed`
          }
          message={agyStatus?.auth_message ?? "Checking Antigravity CLI availability..."}
        />

        {agyStatus?.binary_path && (
          <div className="text-[12px] text-[var(--text-tertiary)] font-mono selectable">
            Binary: {agyStatus.binary_path}
          </div>
        )}
      </FluentCard>

      {/* Bridge Control & SillyTavern Quick Connect */}
      <FluentCard className="space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1">
            <div className="flex items-center gap-2.5">
              <Sparkles className="w-4 h-4 text-[var(--accent)]" />
              <h2 className="text-[15.5px] font-semibold m-0">Local OpenAI Bridge</h2>
              <span
                className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[12px] font-medium"
                style={{
                  backgroundColor: isRunning
                    ? "var(--success-bg)"
                    : bridgeStatus.state === "error"
                    ? "var(--danger-bg)"
                    : "var(--bg-control-hover)",
                  color: isRunning
                    ? "var(--success)"
                    : bridgeStatus.state === "error"
                    ? "var(--danger)"
                    : "var(--text-secondary)",
                }}
              >
                <span
                  className="h-2 w-2 rounded-full"
                  style={{
                    backgroundColor: isRunning
                      ? "var(--success)"
                      : bridgeStatus.state === "error"
                      ? "var(--danger)"
                      : "var(--text-secondary)",
                  }}
                />
                {isRunning
                  ? `Running (${bridgeStatus.engine})`
                  : isStarting
                  ? "Starting..."
                  : bridgeStatus.state === "error"
                  ? "Error"
                  : "Stopped"}
              </span>
            </div>
            <div className="text-[12.5px] text-[var(--text-secondary)]">
              Bound strictly to <code className="font-mono">127.0.0.1</code> loopback for local
              SillyTavern Custom (OpenAI-compatible) connections.
            </div>
            {bridgeStatus.state === "error" && (
              <div className="text-[12.5px] text-[var(--danger)]">{bridgeStatus.message}</div>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isRunning ? (
              <>
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={testing}
                  onClick={() => void handleTestCompletion()}
                >
                  <Send className="w-3.5 h-3.5" />
                  {testing ? "Testing..." : "Test Completion"}
                </button>
                {activeRequests > 0 && (
                  <button
                    type="button"
                    className="fluent-btn fluent-btn-danger"
                    onClick={() => void handleCancelGeneration()}
                  >
                    <StopCircle className="w-3.5 h-3.5" />
                    Cancel Generation
                  </button>
                )}
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger"
                  onClick={() => void stopBridge()}
                >
                  <Square className="w-3.5 h-3.5" />
                  Stop Bridge
                </button>
              </>
            ) : (
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={!agyStatus?.installed || isStarting || busyTask}
                onClick={() => void startBridge()}
              >
                <Play className="w-3.5 h-3.5" />
                {isStarting ? "Starting..." : "Start Bridge"}
              </button>
            )}
          </div>
        </div>

        {/* Copyable Endpoint & Profile Helper */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 rounded-md bg-[var(--bg-card-secondary)] border border-[var(--border-hairline)]">
          <div className="flex items-center gap-2 min-w-0">
            <CheckCircle2
              className="w-4 h-4 shrink-0"
              style={{ color: isRunning ? "var(--success)" : "var(--text-tertiary)" }}
            />
            <span className="text-[12px] text-[var(--text-secondary)]">Base URL:</span>
            <code className="font-mono text-[13px] truncate selectable">{baseUrl}</code>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              className="fluent-btn !min-h-7 text-[12px]"
              onClick={() => void copyText(baseUrl, "Bridge Base URL")}
            >
              <Copy className="w-3.5 h-3.5" />
              Copy URL
            </button>
            {cfg.api_key && (
              <button
                type="button"
                className="fluent-btn !min-h-7 text-[12px]"
                onClick={() => void copyText(cfg.api_key ?? "", "Local API Key")}
              >
                <Copy className="w-3.5 h-3.5" />
                Copy Key
              </button>
            )}
            <button
              type="button"
              className="fluent-btn !min-h-7 text-[12px]"
              disabled={!bootInfo.installation.valid}
              onClick={() => setProfileDialogOpen(true)}
            >
              <Plug className="w-3.5 h-3.5" />
              Add SillyTavern Connection Profile
            </button>
          </div>
        </div>

        <div className="text-[12px] text-[var(--text-secondary)]">
          <strong>Manual SillyTavern Setup:</strong> API Connections →{" "}
          <code className="font-mono">Chat Completion</code> →{" "}
          <code className="font-mono">Custom (OpenAI-compatible)</code> → paste{" "}
          <code className="font-mono">{baseUrl}</code> → select a model (e.g.{" "}
          <code className="font-mono">{cfg.default_model}</code> or{" "}
          <code className="font-mono">{cfg.default_model}:high</code>).
        </div>

        {testResult && (
          <div className="rounded-md p-3 bg-[var(--success-bg)] border border-[var(--border-hairline)] space-y-1.5 text-[13px]">
            <div className="flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
              <span>
                Model: <code className="font-mono">{testResult.model}</code> ·{" "}
                {(testResult.duration_ms / 1000).toFixed(2)}s
              </span>
              <span>
                Tokens: {testResult.prompt_tokens} in / {testResult.completion_tokens} out
              </span>
            </div>
            <div className="selectable text-[var(--text-primary)] whitespace-pre-wrap">
              {testResult.reply}
            </div>
            {testResult.reasoning && (
              <details className="text-[12px] text-[var(--text-secondary)]">
                <summary className="cursor-pointer">Reasoning excerpt</summary>
                <div className="mt-1 whitespace-pre-wrap selectable">{testResult.reasoning}</div>
              </details>
            )}
          </div>
        )}
      </FluentCard>

      {/* Engine, Model & RP Settings */}
      <FluentCard>
        <div className="text-[14.5px] font-semibold mb-1">Engine, Models & RP Behavior</div>

        <SettingRow
          title="Auto-start Bridge with SillyTavern"
          description="Automatically starts the Antigravity Bridge whenever SillyTavern launches (when agy is installed)"
        >
          <ToggleSwitch
            label="Auto-start Bridge with SillyTavern"
            checked={cfg.auto_start_with_st}
            onChange={(v) => void patchBridgeSettings({ auto_start_with_st: v })}
          />
        </SettingRow>

        <SettingRow
          title="Transport Engine"
          description="Hybrid uses warm `agy acp` live streaming with automatic fallback to `agy -p`"
        >
          <SegmentedControl<BridgeEngineMode>
            ariaLabel="Bridge Transport Engine"
            value={cfg.engine_mode}
            onChange={(engine_mode) => void patchBridgeSettings({ engine_mode })}
            options={[
              { value: "hybrid", label: "Hybrid (ACP + CLI)" },
              { value: "acp_only", label: "ACP Only" },
              { value: "cli_only", label: "CLI Only" },
            ]}
          />
        </SettingRow>

        <SettingRow
          title="Smart Sticky Session (Experimental)"
          description="Off = Stateless `session/new` per turn (100% accurate for swipes, edits & Lorebooks). On = Reuse ACP session when messages strictly append."
        >
          <ToggleSwitch
            label="Smart Sticky Session"
            checked={cfg.sticky_session}
            onChange={(v) => void patchBridgeSettings({ sticky_session: v })}
          />
        </SettingRow>

        <SettingRow
          title="Default Model & Reasoning Effort"
          description="Used when SillyTavern omits model or reasoning_effort; you can also append `:low`/`:medium`/`:high`/`:xhigh` to any model ID"
        >
          <select
            aria-label="Default Antigravity Model"
            value={cfg.default_model}
            onChange={(e) => void patchBridgeSettings({ default_model: e.target.value })}
            className="fluent-select"
          >
            {models.map((m) => (
              <option key={m.id} value={m.id}>
                {m.id}
              </option>
            ))}
          </select>
          <select
            aria-label="Default Reasoning Effort"
            value={cfg.default_effort}
            onChange={(e) => void patchBridgeSettings({ default_effort: e.target.value })}
            className="fluent-select"
          >
            <option value="low">low</option>
            <option value="medium">medium</option>
            <option value="high">high</option>
            <option value="xhigh">xhigh</option>
          </select>
        </SettingRow>

        <SettingRow
          title="Thinking / Reasoning Output"
          description="Forward model thoughts to SillyTavern's native Reasoning block (`reasoning_content`), wrap in `<think>`, or hide completely"
        >
          <SegmentedControl<ReasoningMode>
            ariaLabel="Reasoning Output Mode"
            value={cfg.reasoning_mode}
            onChange={(reasoning_mode) => void patchBridgeSettings({ reasoning_mode })}
            options={[
              { value: "reasoning_content", label: "ST Reasoning" },
              { value: "think_tags", label: "<think> Tags" },
              { value: "hidden", label: "Hidden" },
            ]}
          />
        </SettingRow>

        <SettingRow
          title="Loopback Port, Optional Local API Key & Timeout"
          description="Server binds strictly to 127.0.0.1; leave API key blank for keyless local SillyTavern access"
        >
          <input
            type="number"
            min={1}
            max={65535}
            value={portDraft}
            onChange={(e) => setPortDraft(Number.parseInt(e.target.value, 10) || 8045)}
            aria-label="Bridge Port"
            className="fluent-input w-20 font-mono"
          />
          <div className="flex items-center gap-1">
            <input
              type={showKey ? "text" : "password"}
              value={apiKeyDraft}
              onChange={(e) => setApiKeyDraft(e.target.value)}
              placeholder="Optional local key"
              aria-label="Optional local API key"
              className="fluent-input w-40 font-mono"
            />
            <button
              type="button"
              aria-label={showKey ? "Hide API key" : "Show API key"}
              className="fluent-btn !px-2"
              onClick={() => setShowKey((s) => !s)}
            >
              {showKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
            </button>
          </div>
          <input
            type="number"
            min={15}
            max={900}
            value={timeoutDraft}
            onChange={(e) => setTimeoutDraft(Number.parseInt(e.target.value, 10) || 180)}
            aria-label="Timeout in seconds"
            title="Request timeout (seconds)"
            className="fluent-input w-20 font-mono"
          />
          <button
            type="button"
            className="fluent-btn fluent-btn-primary"
            onClick={() => void handleSaveNetworkSettings()}
          >
            <Save className="w-3.5 h-3.5" />
            Save
          </button>
        </SettingRow>
      </FluentCard>

      {/* Isolated RP Custom Agent Card */}
      <FluentCard className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="flex items-center gap-2 text-[14.5px] font-semibold">
              <FileCode2 className="w-4 h-4 text-[var(--accent)]" />
              Isolated RP Custom Agent (`sillytavern-rp.md`)
            </div>
            <p className="text-[12px] text-[var(--text-secondary)] m-0 mt-0.5">
              Enforced safety frontmatter:{" "}
              <code className="font-mono">tools: []</code> ·{" "}
              <code className="font-mono">commandExecutionPolicy: off</code> ·{" "}
              <code className="font-mono">excludeDefaultComponents: true</code>
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              className="fluent-btn"
              onClick={() => void handleResetAgentPrompt()}
            >
              <RotateCcw className="w-3.5 h-3.5" />
              Reset Default
            </button>
            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              onClick={() => void handleSaveAgentPrompt()}
            >
              <Save className="w-3.5 h-3.5" />
              Save Agent
            </button>
          </div>
        </div>

        <textarea
          value={promptDraft}
          onChange={(e) => setPromptDraft(e.target.value)}
          rows={6}
          aria-label="RP Custom Agent system directive"
          className="fluent-textarea fluent-scroll w-full font-mono text-[12.5px] leading-relaxed"
        />

        {agyStatus?.rp_agent_path && (
          <div className="text-[11.5px] text-[var(--text-tertiary)] font-mono selectable">
            Agent file: {agyStatus.rp_agent_path}
          </div>
        )}
      </FluentCard>

      {/* Live Request & Token Monitor */}
      <FluentCard className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <div className="text-[14.5px] font-semibold">
            Recent Completions ({bridgeRequests.length})
          </div>
          {bridgeRequests.length > 0 && (
            <button
              type="button"
              className="fluent-btn !min-h-7 text-[12px]"
              onClick={() => void clearBridgeRequests()}
            >
              <Trash2 className="w-3.5 h-3.5" />
              Clear History
            </button>
          )}
        </div>

        {bridgeRequests.length === 0 ? (
          <div className="py-6 text-center text-[12.5px] text-[var(--text-secondary)]">
            No bridge completions recorded yet. Start the bridge and click Test Completion or send a
            message from SillyTavern.
          </div>
        ) : (
          <div className="overflow-x-auto border border-[var(--border-hairline)] rounded-md">
            <table className="w-full text-left border-collapse text-[12.5px]">
              <thead>
                <tr className="bg-[var(--bg-card-secondary)] text-[var(--text-secondary)] border-b border-[var(--border-hairline)]">
                  <th className="py-2 px-3 font-medium">Time</th>
                  <th className="py-2 px-3 font-medium">Model / Effort</th>
                  <th className="py-2 px-3 font-medium">Engine</th>
                  <th className="py-2 px-3 font-medium">Duration</th>
                  <th className="py-2 px-3 font-medium">Tokens (In / Out / Think)</th>
                  <th className="py-2 px-3 font-medium">Status</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--border-hairline)]">
                {bridgeRequests.map((r) => (
                  <tr key={r.id} className="hover:bg-[var(--bg-nav-hover)]">
                    <td className="py-2 px-3 font-mono text-[var(--text-secondary)]">
                      {r.timestamp}
                    </td>
                    <td className="py-2 px-3 font-mono">
                      {r.model} <span className="text-[var(--text-tertiary)]">({r.effort})</span>
                    </td>
                    <td className="py-2 px-3">
                      <span>{r.engine}</span>
                      {r.sticky_reused && (
                        <span
                          className="ml-1.5 px-1.5 py-0.5 text-[10.5px] rounded"
                          style={{
                            backgroundColor: "var(--info-bg)",
                            color: "var(--info)",
                          }}
                        >
                          sticky
                        </span>
                      )}
                    </td>
                    <td className="py-2 px-3 font-mono text-[var(--text-secondary)]">
                      {(r.duration_ms / 1000).toFixed(2)}s
                    </td>
                    <td className="py-2 px-3 font-mono text-[var(--text-secondary)]">
                      {r.input_tokens ?? "—"} / {r.output_tokens ?? "—"} /{" "}
                      {r.thinking_tokens ?? "—"}
                    </td>
                    <td className="py-2 px-3" title={r.error ?? undefined}>
                      <span
                        className="font-medium"
                        style={{
                          color:
                            r.status === "ok"
                              ? "var(--success)"
                              : r.status === "cancelled"
                              ? "var(--warning)"
                              : "var(--danger)",
                        }}
                      >
                        {r.status}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </FluentCard>

      <ConfirmDialog
        open={profileDialogOpen}
        title="Add 'Antigravity Bridge' Profile to SillyTavern?"
        description="This writes a Connection Manager profile pointing to your local Antigravity Bridge inside SillyTavern/data/<account>/settings.json. A backup (settings.json.bak) is created first, and all existing profiles remain untouched."
        confirmLabel="Add Connection Profile"
        busy={savingProfile}
        onCancel={() => setProfileDialogOpen(false)}
        onConfirm={() => void handleAddProfile()}
        extraContent={
          <div className="space-y-2 pt-1">
            {serverStatus.state === "running" && (
              <InfoBar
                kind="warning"
                title="SillyTavern is currently running"
                message="Stop SillyTavern before adding the profile so SillyTavern does not overwrite settings.json."
              />
            )}
            <div>
              <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
                SillyTavern Account
              </label>
              <select
                value={selectedAccount}
                onChange={(e) => setSelectedAccount(e.target.value)}
                className="fluent-select w-full"
              >
                {(accounts.length > 0 ? accounts : ["default-user"]).map((acc) => (
                  <option key={acc} value={acc}>
                    {acc}
                  </option>
                ))}
              </select>
            </div>
          </div>
        }
      />
    </div>
  );
}
