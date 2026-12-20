import { useCallback, useEffect, useState } from "react";
import { Eye, EyeOff, Lock, RotateCw, Save, Shield, Trash2 } from "lucide-react";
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
import type { SslStatus, StConfigDocument, StVisualConfig } from "../types/ipc";

type ConfigTab = "visual" | "raw" | "ssl";

export function ConfigPage() {
  const { bootInfo, serverStatus, restartServer, refreshAll, addToast } = useLauncher();

  const [tab, setTab] = useState<ConfigTab>("visual");
  const [doc, setDoc] = useState<StConfigDocument | null>(null);
  const [visualDraft, setVisualDraft] = useState<StVisualConfig | null>(null);
  const [rawDraft, setRawDraft] = useState("");
  const [sslStatus, setSslStatus] = useState<SslStatus | null>(null);
  const [showPass, setShowPass] = useState(false);
  const [saving, setSaving] = useState(false);
  const [savedNeedsRestart, setSavedNeedsRestart] = useState(false);
  const [deleteSslConfirm, setDeleteSslConfirm] = useState(false);

  const validInstall = Boolean(bootInfo?.installation.valid);

  const loadAll = useCallback(async () => {
    if (!validInstall) return;
    try {
      const [cfg, ssl] = await Promise.all([api.loadConfig(), api.getSslStatus()]);
      setDoc(cfg);
      setVisualDraft(cfg.visual);
      setRawDraft(cfg.raw_yaml);
      setSslStatus(ssl);
    } catch (err) {
      addToast({ kind: "error", title: "Failed loading config.yaml", message: String(err) });
    }
  }, [addToast, validInstall]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const visualDirty =
    Boolean(doc && visualDraft) && JSON.stringify(doc?.visual) !== JSON.stringify(visualDraft);
  const rawDirty = Boolean(doc) && doc?.raw_yaml !== rawDraft;
  const isDirty = tab === "visual" ? visualDirty : tab === "raw" ? rawDirty : false;

  const handleSave = async () => {
    if (!doc) return;
    setSaving(true);
    try {
      const saved =
        tab === "visual" && visualDraft
          ? await api.saveVisualConfig(visualDraft)
          : await api.saveRawConfig(rawDraft);
      setDoc(saved);
      setVisualDraft(saved.visual);
      setRawDraft(saved.raw_yaml);
      await refreshAll();
      setSavedNeedsRestart(serverStatus.state === "running");
      addToast({ kind: "success", title: "Saved config.yaml (backup created)" });
    } catch (err) {
      addToast({ kind: "error", title: "Failed saving config.yaml", message: String(err) });
    } finally {
      setSaving(false);
    }
  };

  const handleDiscard = () => {
    if (!doc) return;
    setVisualDraft(doc.visual);
    setRawDraft(doc.raw_yaml);
  };

  const handleGenerateSsl = async () => {
    setSaving(true);
    try {
      const next = await api.generateSslCert();
      setSslStatus(next);
      await loadAll();
      await refreshAll();
      setSavedNeedsRestart(serverStatus.state === "running");
      addToast({ kind: "success", title: "Self-signed SSL certificate generated" });
    } catch (err) {
      addToast({ kind: "error", title: "SSL generation failed", message: String(err) });
    } finally {
      setSaving(false);
    }
  };

  const handleDeleteSsl = async () => {
    setSaving(true);
    try {
      const next = await api.deleteSslCert();
      setSslStatus(next);
      setDeleteSslConfirm(false);
      await loadAll();
      await refreshAll();
      addToast({ kind: "info", title: "SSL certificates deleted" });
    } catch (err) {
      addToast({ kind: "error", title: "Failed deleting SSL certificates", message: String(err) });
    } finally {
      setSaving(false);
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
          <h1 className="text-[20px] font-semibold m-0">Configuration</h1>
          <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
            Edit SillyTavern <code className="font-mono">config.yaml</code> visually or raw, and
            manage self-signed SSL certificates.
          </p>
        </div>

        <SegmentedControl
          ariaLabel="Configuration view"
          value={tab}
          onChange={setTab}
          options={[
            { value: "visual", label: "Visual" },
            { value: "raw", label: "Raw YAML" },
            { value: "ssl", label: "SSL Certificates" },
          ]}
        />
      </div>

      {doc?.from_default && (
        <InfoBar
          kind="info"
          title="Showing defaults from default/config.yaml"
          message="Saving will create SillyTavern/config.yaml with your settings."
        />
      )}

      {savedNeedsRestart && serverStatus.state === "running" && (
        <InfoBar
          kind="info"
          title="Configuration saved while SillyTavern is running"
          message="Restart SillyTavern for updated config.yaml or SSL settings to take effect."
          onDismiss={() => setSavedNeedsRestart(false)}
          action={
            <button
              type="button"
              className="fluent-btn fluent-btn-primary text-xs"
              onClick={() => {
                setSavedNeedsRestart(false);
                void restartServer();
              }}
            >
              <RotateCw className="w-3.5 h-3.5" />
              Restart SillyTavern
            </button>
          }
        />
      )}

      {isDirty && (
        <InfoBar
          kind="warning"
          title="You have unsaved changes"
          message="A backup copy (config.yaml.bak) is automatically written before saving."
          action={
            <div className="flex items-center gap-2">
              <button type="button" className="fluent-btn text-xs" onClick={handleDiscard}>
                Discard
              </button>
              <button
                type="button"
                className="fluent-btn fluent-btn-primary text-xs"
                disabled={saving}
                onClick={() => void handleSave()}
              >
                <Save className="w-3.5 h-3.5" />
                {saving ? "Saving..." : "Save Changes"}
              </button>
            </div>
          }
        />
      )}

      {tab === "visual" && visualDraft && (
        <div className="space-y-4">
          <FluentCard>
            <div className="text-[14.5px] font-semibold mb-1">Network & Listening</div>
            <SettingRow title="Server Port" description="TCP port used by SillyTavern (default 8000)">
              <input
                type="number"
                min={1}
                max={65535}
                value={visualDraft.port}
                onChange={(e) =>
                  setVisualDraft({
                    ...visualDraft,
                    port: Number.parseInt(e.target.value, 10) || 8000,
                  })
                }
                aria-label="Server Port"
                className="fluent-input w-28 font-mono"
              />
            </SettingRow>
            <SettingRow
              title="Listen on All Network Interfaces"
              description="Allow access from other devices on your LAN (security whitelist still applies)"
            >
              <ToggleSwitch
                label="Listen on all interfaces"
                checked={visualDraft.listen}
                onChange={(v) => setVisualDraft({ ...visualDraft, listen: v })}
              />
            </SettingRow>
            <SettingRow title="Enable IPv4" description="Bind SillyTavern to IPv4">
              <ToggleSwitch
                label="Enable IPv4"
                checked={visualDraft.ipv4}
                onChange={(v) => setVisualDraft({ ...visualDraft, ipv4: v })}
              />
            </SettingRow>
            <SettingRow title="Enable IPv6" description="Bind SillyTavern to IPv6">
              <ToggleSwitch
                label="Enable IPv6"
                checked={visualDraft.ipv6}
                onChange={(v) => setVisualDraft({ ...visualDraft, ipv6: v })}
              />
            </SettingRow>
          </FluentCard>

          <FluentCard>
            <div className="text-[14.5px] font-semibold mb-1 flex items-center gap-2">
              <Shield className="w-4 h-4 text-[var(--accent)]" />
              Security & Access Control
            </div>
            <SettingRow
              title="Whitelist Mode"
              description="Only allow connections from whitelisted IP addresses"
            >
              <ToggleSwitch
                label="Whitelist Mode"
                checked={visualDraft.whitelist_mode}
                onChange={(v) => setVisualDraft({ ...visualDraft, whitelist_mode: v })}
              />
            </SettingRow>
            <SettingRow
              title="Allowed IP Whitelist"
              description="Comma-separated IPs or CIDR ranges (e.g. ::1, 127.0.0.1)"
            >
              <input
                type="text"
                value={visualDraft.whitelist.join(", ")}
                onChange={(e) =>
                  setVisualDraft({
                    ...visualDraft,
                    whitelist: e.target.value
                      .split(",")
                      .map((s) => s.trim())
                      .filter(Boolean),
                  })
                }
                aria-label="IP Whitelist"
                className="fluent-input w-64 font-mono"
              />
            </SettingRow>
            <SettingRow
              title="Basic Authentication"
              description="Require username & password prompt (recommended when using Remote Tunnel)"
            >
              <ToggleSwitch
                label="Basic Authentication"
                checked={visualDraft.basic_auth_mode}
                onChange={(v) => setVisualDraft({ ...visualDraft, basic_auth_mode: v })}
              />
            </SettingRow>
            {visualDraft.basic_auth_mode && (
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 py-3 border-b border-[var(--border-hairline)]">
                <div>
                  <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
                    Username
                  </label>
                  <input
                    type="text"
                    value={visualDraft.basic_auth_username}
                    onChange={(e) =>
                      setVisualDraft({ ...visualDraft, basic_auth_username: e.target.value })
                    }
                    className="fluent-input w-full"
                  />
                </div>
                <div>
                  <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
                    Password
                  </label>
                  <div className="flex gap-1.5">
                    <input
                      type={showPass ? "text" : "password"}
                      value={visualDraft.basic_auth_password}
                      onChange={(e) =>
                        setVisualDraft({ ...visualDraft, basic_auth_password: e.target.value })
                      }
                      className="fluent-input flex-1 min-w-0"
                    />
                    <button
                      type="button"
                      aria-label={showPass ? "Hide password" : "Show password"}
                      className="fluent-btn"
                      onClick={() => setShowPass((s) => !s)}
                    >
                      {showPass ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                    </button>
                  </div>
                </div>
              </div>
            )}
            <SettingRow
              title="Disable CSRF Protection"
              description="Not recommended unless specifically required by an external proxy"
            >
              <ToggleSwitch
                label="Disable CSRF Protection"
                checked={visualDraft.disable_csrf_protection}
                onChange={(v) =>
                  setVisualDraft({ ...visualDraft, disable_csrf_protection: v })
                }
              />
            </SettingRow>
          </FluentCard>

          <FluentCard>
            <div className="text-[14.5px] font-semibold mb-1">Proxy, Extensions & Performance</div>
            <SettingRow
              title="Outgoing Request Proxy"
              description="Route API requests from SillyTavern through an HTTP or SOCKS5 proxy"
            >
              <ToggleSwitch
                label="Outgoing Request Proxy"
                checked={visualDraft.request_proxy_enabled}
                onChange={(v) =>
                  setVisualDraft({ ...visualDraft, request_proxy_enabled: v })
                }
              />
            </SettingRow>
            {visualDraft.request_proxy_enabled && (
              <div className="py-3 border-b border-[var(--border-hairline)]">
                <label className="block text-[12px] text-[var(--text-secondary)] mb-1">
                  Proxy URL
                </label>
                <input
                  type="text"
                  value={visualDraft.request_proxy_url}
                  onChange={(e) =>
                    setVisualDraft({ ...visualDraft, request_proxy_url: e.target.value })
                  }
                  placeholder="socks5://127.0.0.1:1080"
                  className="fluent-input w-full font-mono"
                />
              </div>
            )}
            <SettingRow title="Enable CORS Proxy" description="Built-in CORS proxy middleware">
              <ToggleSwitch
                label="Enable CORS Proxy"
                checked={visualDraft.enable_cors_proxy}
                onChange={(v) => setVisualDraft({ ...visualDraft, enable_cors_proxy: v })}
              />
            </SettingRow>
            <SettingRow title="Extensions Enabled" description="Enable SillyTavern UI extensions">
              <ToggleSwitch
                label="Extensions Enabled"
                checked={visualDraft.extensions_enabled}
                onChange={(v) => setVisualDraft({ ...visualDraft, extensions_enabled: v })}
              />
            </SettingRow>
            <SettingRow
              title="Auto-Update Extensions"
              description="Automatically update installed extensions on server start"
            >
              <ToggleSwitch
                label="Auto-Update Extensions"
                checked={visualDraft.extensions_auto_update}
                onChange={(v) =>
                  setVisualDraft({ ...visualDraft, extensions_auto_update: v })
                }
              />
            </SettingRow>
            <SettingRow
              title="Enable Server Plugins"
              description="Allow SillyTavern server-side Node.js plugins"
            >
              <ToggleSwitch
                label="Enable Server Plugins"
                checked={visualDraft.enable_server_plugins}
                onChange={(v) =>
                  setVisualDraft({ ...visualDraft, enable_server_plugins: v })
                }
              />
            </SettingRow>
            <SettingRow
              title="Lazy Load Characters"
              description="Improve startup speed for large character libraries"
            >
              <ToggleSwitch
                label="Lazy Load Characters"
                checked={visualDraft.lazy_load_characters}
                onChange={(v) =>
                  setVisualDraft({ ...visualDraft, lazy_load_characters: v })
                }
              />
            </SettingRow>
          </FluentCard>
        </div>
      )}

      {tab === "raw" && (
        <FluentCard className="space-y-3">
          <div className="flex items-center justify-between gap-2">
            <span className="text-[13px] font-medium text-[var(--text-secondary)]">
              {doc?.config_path}
            </span>
            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              disabled={!rawDirty || saving}
              onClick={() => void handleSave()}
            >
              <Save className="w-3.5 h-3.5" />
              {saving ? "Saving..." : "Validate & Save YAML"}
            </button>
          </div>
          <textarea
            value={rawDraft}
            onChange={(e) => setRawDraft(e.target.value)}
            spellCheck={false}
            aria-label="Raw config.yaml editor"
            className="fluent-textarea fluent-scroll w-full h-[460px] font-mono text-[12.5px] leading-relaxed"
          />
        </FluentCard>
      )}

      {tab === "ssl" && sslStatus && (
        <FluentCard className="space-y-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="space-y-1">
              <div className="flex items-center gap-2 text-[15px] font-semibold">
                <Lock className="w-4 h-4 text-[var(--accent)]" />
                Self-Signed SSL Certificates
              </div>
              <p className="text-[12.5px] text-[var(--text-secondary)] m-0">
                Generated natively in Rust for <code className="font-mono">127.0.0.1</code> and{" "}
                <code className="font-mono">localhost</code> (valid 825 days) — no OpenSSL binary
                required.
              </p>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={saving}
                onClick={() => void handleGenerateSsl()}
              >
                {sslStatus.exists ? "Regenerate Certificate" : "Generate SSL Certificate"}
              </button>
              {sslStatus.exists && (
                <button
                  type="button"
                  className="fluent-btn fluent-btn-danger"
                  disabled={saving}
                  onClick={() => setDeleteSslConfirm(true)}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  Delete
                </button>
              )}
            </div>
          </div>

          <div className="space-y-1 text-[13px] pt-2 border-t border-[var(--border-hairline)]">
            <div>
              <span className="text-[var(--text-secondary)]">Certificate Files: </span>
              <span className="font-semibold">
                {sslStatus.exists ? "Present" : "Not created"}
              </span>
            </div>
            <div>
              <span className="text-[var(--text-secondary)]">config.yaml ssl.enabled: </span>
              <span className="font-semibold">
                {sslStatus.config_ssl_enabled ? "Enabled" : "Disabled"}
              </span>
            </div>
            {sslStatus.expiration_date && (
              <div>
                <span className="text-[var(--text-secondary)]">Expiration Date: </span>
                <span className="font-mono">{sslStatus.expiration_date}</span>
              </div>
            )}
            <div className="text-[12px] text-[var(--text-tertiary)] font-mono break-all pt-1">
              {sslStatus.cert_path}
            </div>
          </div>
        </FluentCard>
      )}

      <ConfirmDialog
        open={deleteSslConfirm}
        title="Delete SSL Certificates?"
        description="This removes SillyTavern/certs/cert.pem and privkey.pem and disables ssl.enabled in config.yaml."
        confirmLabel="Delete Certificates"
        destructive
        busy={saving}
        onCancel={() => setDeleteSslConfirm(false)}
        onConfirm={() => void handleDeleteSsl()}
      />
    </div>
  );
}
