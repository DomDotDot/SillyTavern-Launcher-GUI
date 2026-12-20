export type ThemeMode = "system" | "light" | "dark";

export type BridgeEngineMode = "hybrid" | "acp_only" | "cli_only";

export type ReasoningMode = "reasoning_content" | "think_tags" | "hidden";

export type NavTab =
  | "dashboard"
  | "bridge"
  | "console"
  | "updates"
  | "config"
  | "backups"
  | "diagnostics"
  | "settings";

export interface BridgeSettings {
  auto_start_with_st: boolean;
  port: number;
  api_key: string | null;
  engine_mode: BridgeEngineMode;
  sticky_session: boolean;
  default_model: string;
  default_effort: string;
  reasoning_mode: ReasoningMode;
  timeout_seconds: number;
  custom_agent_prompt: string | null;
  agy_path_override: string | null;
}

export interface BridgeSettingsPatch {
  auto_start_with_st?: boolean;
  port?: number;
  api_key?: string | null;
  engine_mode?: BridgeEngineMode;
  sticky_session?: boolean;
  default_model?: string;
  default_effort?: string;
  reasoning_mode?: ReasoningMode;
  timeout_seconds?: number;
  custom_agent_prompt?: string | null;
  agy_path_override?: string | null;
}

export interface LauncherSettings {
  sillytavern_path: string | null;
  backup_dir: string | null;
  auto_open_browser: boolean;
  minimize_to_tray: boolean;
  auto_check_updates: boolean;
  auto_backup_before_update: boolean;
  auto_repair_prompt: boolean;
  theme: ThemeMode;
  gui_update_repo: string | null;
  last_npm_lock_hash: string | null;
  bridge: BridgeSettings;
}

export interface SettingsPatch {
  backup_dir?: string | null;
  auto_open_browser?: boolean;
  minimize_to_tray?: boolean;
  auto_check_updates?: boolean;
  auto_backup_before_update?: boolean;
  auto_repair_prompt?: boolean;
  theme?: ThemeMode;
  gui_update_repo?: string | null;
}

export type ServerStatus =
  | { state: "stopped" }
  | { state: "installing_deps" }
  | { state: "starting" }
  | { state: "running"; url: string; pid: number; started_at: string }
  | { state: "stopping" }
  | { state: "error"; message: string };

export type TunnelStatus =
  | { state: "stopped" }
  | { state: "downloading"; progress: number }
  | { state: "starting" }
  | { state: "running"; url: string; pid: number }
  | { state: "error"; message: string };

export type BridgeStatus =
  | { state: "stopped" }
  | { state: "starting" }
  | {
      state: "running";
      base_url: string;
      port: number;
      engine: string;
      active_requests: number;
    }
  | { state: "error"; message: string };

export interface AgyModelInfo {
  id: string;
  label: string;
  owned_by: string;
}

export interface AgyStatus {
  installed: boolean;
  binary_path: string | null;
  version: string | null;
  signed_in: boolean;
  auth_message: string;
  models: AgyModelInfo[];
  rp_workspace_path: string;
  rp_agent_path: string;
  default_agent_prompt: string;
}

export interface BridgeRequestRecord {
  id: string;
  timestamp: string;
  model: string;
  effort: string;
  engine: string;
  sticky_reused: boolean;
  status: string;
  duration_ms: number;
  input_tokens: number | null;
  output_tokens: number | null;
  thinking_tokens: number | null;
  error: string | null;
}

export interface BridgeTestResult {
  reply: string;
  reasoning: string | null;
  model: string;
  duration_ms: number;
  prompt_tokens: number;
  completion_tokens: number;
}

export interface LogEntry {
  id: number;
  timestamp: string;
  source: "sillytavern" | "bridge" | "tasks" | "tunnel" | string;
  stream: "stdout" | "stderr" | string;
  text: string;
}

export interface TaskProgress {
  task: string;
  step: string;
  percent: number | null;
  done: boolean;
}

export interface DiagnosticHint {
  kind: "module_not_found" | "port_in_use" | string;
  message: string;
  port: number | null;
}

export interface InstallationInfo {
  configured: boolean;
  valid: boolean;
  path: string | null;
  is_portable: boolean;
  version: string | null;
  required_node: string;
  required_node_major: number;
  branch: string | null;
  commit_hash: string | null;
  has_node_modules: boolean;
  port: number;
  ssl_enabled: boolean;
  ssl_cert_exists: boolean;
  path_warning: string | null;
}

export interface AppBootInfo {
  app_version: string;
  settings: LauncherSettings;
  settings_path: string;
  is_portable: boolean;
  backup_dir: string;
  server_status: ServerStatus;
  tunnel_status: TunnelStatus;
  bridge_status: BridgeStatus;
  installation: InstallationInfo;
}

export interface CommitSummary {
  hash: string;
  author: string;
  date_relative: string;
  message: string;
}

export interface UpdateStatus {
  current_branch: string;
  local_commit: string;
  remote_commit: string | null;
  behind_count: number;
  ahead_count: number;
  has_update: boolean;
  dirty_files: string[];
  commits: CommitSummary[];
  checked_at: string;
}

export interface BranchInfo {
  current: string;
  local: string[];
  remote: string[];
}

export type RuntimeSource = "system" | "portable" | "none";

export interface DependencyStatus {
  node_installed: boolean;
  node_source: RuntimeSource;
  node_path: string | null;
  node_portable_installed: boolean;
  node_version: string | null;
  node_major: number | null;
  node_meets_requirement: boolean;
  required_node: string;
  npm_installed: boolean;
  npm_version: string | null;
  git_installed: boolean;
  git_source: RuntimeSource;
  git_path: string | null;
  git_portable_installed: boolean;
  git_version: string | null;
  cloudflared_installed: boolean;
  cloudflared_path: string | null;
  agy_installed: boolean;
  agy_signed_in: boolean;
  runtimes_dir: string;
  winget_available: boolean;
}

export interface SetupOptions {
  parent_dir: string;
  branch: "release" | "staging";
  repo_url: string | null;
  install_agy_cli: boolean;
  create_bridge_profile: boolean;
  install_cloudflared: boolean;
}

export interface SetupPreflight {
  default_parent_dir: string;
  default_is_portable: boolean;
  official_repo_url: string;
  dependencies: DependencyStatus;
  agy_installed: boolean;
  agy_signed_in: boolean;
  cloudflared_installed: boolean;
}

export type SetupStepStatus =
  | "pending"
  | "running"
  | "done"
  | "skipped"
  | "error"
  | "cancelled";

export interface SetupStepInfo {
  id: string;
  label: string;
  status: SetupStepStatus;
  detail: string;
  percent: number | null;
}

export interface SetupProgressEvent {
  active: boolean;
  current_step: string;
  overall_percent: number;
  detail: string;
  steps: SetupStepInfo[];
}

export interface SetupSummaryItem {
  id: string;
  label: string;
  status: string;
  detail: string;
}

export interface SetupResult {
  installation: InstallationInfo;
  dependencies: DependencyStatus;
  agy_status: AgyStatus;
  cloudflared_installed: boolean;
  bridge_profile_created: boolean;
  summary_items: SetupSummaryItem[];
}

export interface GuiReleaseInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  notes: string;
}

export interface TailscaleInfo {
  installed: boolean;
  connected: boolean;
  ipv4_url: string | null;
  hostname_url: string | null;
  magic_dns_url: string | null;
}

export interface StVisualConfig {
  port: number;
  listen: boolean;
  ipv4: boolean;
  ipv6: boolean;
  whitelist_mode: boolean;
  whitelist: string[];
  basic_auth_mode: boolean;
  basic_auth_username: string;
  basic_auth_password: string;
  ssl_enabled: boolean;
  ssl_cert_path: string;
  ssl_key_path: string;
  request_proxy_enabled: boolean;
  request_proxy_url: string;
  browser_launch_enabled: boolean;
  extensions_enabled: boolean;
  extensions_auto_update: boolean;
  enable_server_plugins: boolean;
  lazy_load_characters: boolean;
  enable_cors_proxy: boolean;
  disable_csrf_protection: boolean;
}

export interface StConfigDocument {
  exists: boolean;
  from_default: boolean;
  config_path: string;
  raw_yaml: string;
  visual: StVisualConfig;
}

export interface SslStatus {
  exists: boolean;
  cert_path: string;
  key_path: string;
  info_path: string;
  expiration_date: string | null;
  config_ssl_enabled: boolean;
}

export interface BackupEntry {
  filename: string;
  format: "zip" | "7z" | string;
  size_bytes: number;
  created_at: string;
  path: string;
}

export interface PortProcessInfo {
  port: number;
  in_use: boolean;
  pid: number | null;
  name: string | null;
  exe_path: string | null;
  is_sillytavern: boolean;
}

export interface VpnInfo {
  detected: boolean;
  adapters: string[];
}

export interface DiagnosticsSummary {
  os_version: string;
  launcher_version: string;
  portable_mode: boolean;
  settings_path: string;
  st_path: string | null;
  st_version: string | null;
  st_branch: string | null;
  dependencies: DependencyStatus;
  port_status: PortProcessInfo;
  vpn: VpnInfo;
  report_text: string;
}
