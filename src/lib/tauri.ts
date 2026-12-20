import { invoke } from "@tauri-apps/api/core";
import type {
  AgyStatus,
  AppBootInfo,
  BackupEntry,
  BranchInfo,
  BridgeRequestRecord,
  BridgeSettingsPatch,
  BridgeStatus,
  BridgeTestResult,
  DependencyStatus,
  DiagnosticsSummary,
  GuiReleaseInfo,
  InstallationInfo,
  LauncherSettings,
  LogEntry,
  PortProcessInfo,
  SettingsPatch,
  SetupOptions,
  SetupPreflight,
  SetupResult,
  SslStatus,
  StConfigDocument,
  StVisualConfig,
  TailscaleInfo,
  UpdateStatus,
} from "../types/ipc";

export const api = {
  getBootInfo: () => invoke<AppBootInfo>("get_boot_info"),
  updateSettings: (patch: SettingsPatch) =>
    invoke<LauncherSettings>("update_settings", { patch }),
  updateBridgeSettings: (patch: BridgeSettingsPatch) =>
    invoke<LauncherSettings>("update_bridge_settings", { patch }),
  setSillytavernPath: (chosenPath: string) =>
    invoke<InstallationInfo>("set_sillytavern_path", { chosenPath }),
  resetSillytavernPath: () =>
    invoke<InstallationInfo>("reset_sillytavern_path"),
  inspectInstallation: () => invoke<InstallationInfo>("inspect_installation"),
  installSillytavern: (parentDir: string, branch: string) =>
    invoke<InstallationInfo>("install_sillytavern", { parentDir, branch }),

  startServer: (forceNpmInstall = false) =>
    invoke<void>("start_server", { forceNpmInstall }),
  stopServer: () => invoke<void>("stop_server"),
  restartServer: () => invoke<void>("restart_server"),
  openStInBrowser: () => invoke<void>("open_st_in_browser"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  openFolderPath: (path: string) => invoke<void>("open_folder_path", { path }),

  getConsoleLogs: () => invoke<LogEntry[]>("get_console_logs"),
  clearConsoleLogs: () => invoke<void>("clear_console_logs"),

  checkStUpdates: () => invoke<UpdateStatus>("check_st_updates"),
  updateSillytavern: (startAfter: boolean) =>
    invoke<UpdateStatus>("update_sillytavern", { startAfter }),
  listBranches: () => invoke<BranchInfo>("list_branches"),
  switchBranch: (branch: string, stashIfDirty: boolean) =>
    invoke<UpdateStatus>("switch_branch", { branch, stashIfDirty }),
  resolveGitConflicts: (mode: "stash_and_pull" | "hard_reset") =>
    invoke<UpdateStatus>("resolve_git_conflicts", { mode }),
  checkDependencies: () => invoke<DependencyStatus>("check_dependencies"),
  installOrUpgradeDependency: (tool: "node" | "git") =>
    invoke<DependencyStatus>("install_or_upgrade_dependency", { tool }),
  checkGuiRelease: (repo: string) =>
    invoke<GuiReleaseInfo>("check_gui_release", { repo }),

  startTunnel: () => invoke<void>("start_tunnel"),
  stopTunnel: () => invoke<void>("stop_tunnel"),
  getTailscaleStatus: () => invoke<TailscaleInfo>("get_tailscale_status"),

  loadConfig: () => invoke<StConfigDocument>("load_config"),
  saveVisualConfig: (visual: StVisualConfig) =>
    invoke<StConfigDocument>("save_visual_config", { visual }),
  saveRawConfig: (rawYaml: string) =>
    invoke<StConfigDocument>("save_raw_config", { rawYaml }),

  getSslStatus: () => invoke<SslStatus>("get_ssl_status"),
  generateSslCert: () => invoke<SslStatus>("generate_ssl_cert"),
  deleteSslCert: () => invoke<SslStatus>("delete_ssl_cert"),

  listUserAccounts: () => invoke<string[]>("list_user_accounts"),
  listBackups: () => invoke<BackupEntry[]>("list_backups"),
  createBackup: (account: string, customName: string | null) =>
    invoke<BackupEntry>("create_backup", { account, customName }),
  restoreBackup: (filename: string, targetAccount: string) =>
    invoke<void>("restore_backup", { filename, targetAccount }),
  deleteBackup: (filename: string) =>
    invoke<void>("delete_backup", { filename }),
  openBackupsFolder: () => invoke<void>("open_backups_folder"),

  inspectPort: (port: number) => invoke<PortProcessInfo>("inspect_port", { port }),
  killPortProcess: (pid: number) => invoke<void>("kill_port_process", { pid }),
  reinstallNodeModules: () => invoke<void>("reinstall_node_modules"),
  clearNpmCache: () => invoke<void>("clear_npm_cache"),
  getDiagnosticsSummary: () =>
    invoke<DiagnosticsSummary>("get_diagnostics_summary"),
  getAgyStatus: () => invoke<AgyStatus>("get_agy_status"),
  installAgyCli: () => invoke<AgyStatus>("install_agy_cli"),
  loginAgyCli: () => invoke<AgyStatus>("login_agy_cli"),
  startBridge: () => invoke<BridgeStatus>("start_bridge"),
  stopBridge: () => invoke<void>("stop_bridge"),
  testBridgeCompletion: () =>
    invoke<BridgeTestResult>("test_bridge_completion"),
  cancelBridgeGeneration: () => invoke<void>("cancel_bridge_generation"),
  getBridgeRequests: () =>
    invoke<BridgeRequestRecord[]>("get_bridge_requests"),
  clearBridgeRequests: () => invoke<void>("clear_bridge_requests"),
  addStConnectionProfile: (account: string) =>
    invoke<string>("add_st_connection_profile", { account }),
  getSetupPreflight: () => invoke<SetupPreflight>("get_setup_preflight"),
  runGuidedSetup: (options: SetupOptions) =>
    invoke<SetupResult>("run_guided_setup", { options }),
  cancelGuidedSetup: () => invoke<void>("cancel_guided_setup"),
  installPortableDependency: (tool: "node" | "git" | "cloudflared") =>
    invoke<DependencyStatus>("install_portable_dependency", { tool }),
  installMissingDependencies: () =>
    invoke<DependencyStatus>("install_missing_dependencies"),
  removePortableRuntime: (tool: "node" | "git") =>
    invoke<DependencyStatus>("remove_portable_runtime", { tool }),
  quitApplication: () => invoke<void>("quit_application"),
};
